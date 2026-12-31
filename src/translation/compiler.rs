use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::sync::{Arc, Condvar, LazyLock, Mutex, RwLock};

use anyhow::{Context, Result, anyhow};
use microlift::arch::aarch64::Aarch64;
use microlift::backend::CraneliftBackend;
use microlift::core::link::BlockLinkConfig;
use microlift::core::specialize::Specialization;
use microlift::core::{AddressMode, Atomic128Mode, LifterConfig, lift_to_code};
use microlift::cranelift_codegen::settings::{self, Configurable, Flags};
use microlift::runtime::jit::{JitCompiler, JitRegion};
use microlift::runtime::{CodeCache, Translation};

use super::{code, history};
use super::thread::RETURN_TO_HOST;

const LINK_ROWS: u32 = 1 << 16;
const LINK_WAYS: u32 = 4;
const THREADS_LEFT_FOR_THE_GAME: usize = 4;
const MOST_WAITING: usize = 1 << 10;
const WORKER_STACK: usize = 64 << 20;
const LARGEST_REGION: u64 = 16 << 10;
const LARGEST_UNDESCRIBED_REGION: u64 = 1 << 10;

struct Requests {
    waiting: VecDeque<u64>,
    expected: VecDeque<u64>,
    in_progress: HashSet<u64>,
    failures: HashMap<u64, String>,
}

pub struct Compiler {
    jit: JitCompiler,
    specialization: Specialization,
    cache: RwLock<CodeCache>,
    requests: Mutex<Requests>,
    requested: Condvar,
    finished: Condvar,
}

pub fn links() -> BlockLinkConfig {
    BlockLinkConfig::new(LINK_ROWS).with_ways(LINK_WAYS)
}

fn build() -> Result<Compiler> {
    let mut flags = settings::builder();
    for (name, value) in [("is_pic", "true"), ("opt_level", "speed"), ("enable_verifier", "false")] {
        flags.set(name, value)?;
    }
    let isa = CraneliftBackend::native_isa(Flags::new(flags), &[]).map_err(|error| anyhow!("{error}"))?;
    Ok(Compiler {
        specialization: Specialization::for_isa(&*isa),
        jit: JitCompiler::new(isa).map_err(|error| anyhow!("{error}"))?,
        cache: RwLock::new(CodeCache::new()),
        requests: Mutex::new(Requests { waiting: VecDeque::with_capacity(MOST_WAITING), expected: VecDeque::new(), in_progress: HashSet::new(), failures: HashMap::new() }),
        requested: Condvar::new(),
        finished: Condvar::new(),
    })
}

pub fn shared() -> &'static Compiler {
    static COMPILER: LazyLock<Compiler> = LazyLock::new(|| build().expect("this processor can run translated code"));
    static WORKERS: LazyLock<()> = LazyLock::new(|| {
        let workers = std::thread::available_parallelism().map_or(4, |count| count.get().saturating_sub(THREADS_LEFT_FOR_THE_GAME).max(1));
        for index in 0..workers {
            std::thread::Builder::new()
                .name(format!("translate-{index}"))
                .stack_size(WORKER_STACK)
                .spawn(|| COMPILER.work())
                .expect("starting a translation worker");
        }
    });
    LazyLock::force(&WORKERS);
    &COMPILER
}

impl Compiler {
    pub fn translation(&self, address: u64) -> Result<Arc<Translation>> {
        if let Some(found) = self.lookup(address) {
            return Ok(found);
        }
        let mut requests = self.requests.lock().unwrap_or_else(|e| e.into_inner());
        requests.waiting.push_front(address);
        self.requested.notify_one();
        loop {
            if let Some(found) = self.lookup(address) {
                return Ok(found);
            }
            if let Some(reason) = requests.failures.get(&address) {
                return Err(anyhow!("{reason}"));
            }
            requests = self.finished.wait(requests).unwrap_or_else(|e| e.into_inner());
        }
    }

    pub fn expect(&self, addresses: Vec<u64>) {
        self.requests.lock().unwrap_or_else(|e| e.into_inner()).expected.extend(addresses);
        self.requested.notify_all();
    }

    fn lookup(&self, address: u64) -> Option<Arc<Translation>> {
        self.cache.read().unwrap_or_else(|e| e.into_inner()).lookup(address)
    }

    fn work(&self) {
        loop {
            let mut requests = self.requests.lock().unwrap_or_else(|e| e.into_inner());
            let (address, needed) = loop {
                let waiting = requests.waiting.pop_front();
                match waiting.or_else(|| requests.expected.pop_front()) {
                    Some(address) if requests.in_progress.insert(address) => break (address, waiting.is_some()),
                    Some(_) => {}
                    None => requests = self.requested.wait(requests).unwrap_or_else(|e| e.into_inner()),
                }
            };
            drop(requests);
            let outcome = self.compile(address);
            let mut requests = self.requests.lock().unwrap_or_else(|e| e.into_inner());
            match outcome {
                Ok(targets) if needed => {
                    requests.expected.extend(targets);
                    self.requested.notify_all();
                }
                Err(error) => {
                    requests.failures.insert(address, format!("{error:#}"));
                }
                _ => {}
            }
            requests.in_progress.remove(&address);
            self.finished.notify_all();
        }
    }

    fn region_around(&self, address: u64) -> Result<Range<u64>> {
        let segment = code::segment_containing(address).with_context(|| format!("{address:#x} holds no ARM64 code"))?;
        let Some(function) = segment.function_containing(address) else {
            return Ok(address..segment.end_of_undescribed_code(address).min(address + LARGEST_UNDESCRIBED_REGION));
        };
        let whole = function.end - function.start <= LARGEST_REGION && (address == function.start || self.lookup(function.start).is_none());
        Ok(if whole { function } else { address..function.end.min(address + LARGEST_REGION) })
    }

    fn lifting(&self, entry: u64) -> LifterConfig {
        LifterConfig {
            address_mode: AddressMode::Direct,
            interpreter_fallback: true,
            use_vector_xmm: true,
            specialization: self.specialization,
            atomic128: Atomic128Mode::Native,
            exit_trampoline_address: Some(RETURN_TO_HOST),
            eliminate_dead_flags: true,
            strict_resume: true,
            block_link: Some(links()),
            link_cells: true,
            resume_points: vec![entry],
            ..Default::default()
        }
    }

    fn compile(&self, address: u64) -> Result<Vec<u64>> {
        if self.lookup(address).is_some() {
            return Ok(Vec::new());
        }
        let region = self.region_around(address)?;
        let bytes = unsafe { std::slice::from_raw_parts(region.start as *const u8, (region.end - region.start) as usize) };
        let config = self.lifting(address);
        let lifted = lift_to_code::<Aarch64>(bytes, region.start, config).map_err(|error| anyhow!("lifting {address:#x}: {error}"))?;
        let compiled = self.jit.compile(lifted).map_err(|error| anyhow!("compiling {address:#x}: {error}"))?;
        let targets = compiled.link_sites.iter().map(|site| site.target).filter(|&target| self.lookup(target).is_none() && code::contains(target)).collect();
        let translation = Translation::from_owned(
            compiled.region,
            region.start,
            compiled.resume_points,
            compiled.covered,
            compiled.data_dependencies,
            compiled.link_sites,
            JitRegion::owner(),
        );
        self.cache.write().unwrap_or_else(|e| e.into_inner()).insert(translation);
        history::remember(address);
        Ok(targets)
    }
}
