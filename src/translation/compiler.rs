use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::sync::{Arc, Condvar, LazyLock, Mutex, RwLock};

use anyhow::{Context, Result, anyhow};
use microlift::arch::aarch64::Aarch64;
use microlift::backend::{CraneliftBackend, isa_fingerprint};
use microlift::core::link::{BlockLinkConfig, LinkSite};
use microlift::core::pin::{PinnedAbi, PinnedReg};
use microlift::core::specialize::Specialization;
use microlift::core::split::SplitConfig;
use microlift::core::{AddressMode, Atomic128Mode, LifterConfig, lift_to_code};
use microlift::cranelift_codegen::isa::TargetIsa;
use microlift::cranelift_codegen::settings::{self, Configurable, Flags};
use microlift::image::compile::PicCompiler;
use microlift::runtime::jit::JitRegion;
use microlift::runtime::{CodeCache, Translation};

use super::code::{self, Segment};
use super::digest::{self, Digest};
use super::history;
use super::placement::Placement;
use super::saved::NewRegion;
use super::thread::RETURN_TO_HOST;

const LINK_ROWS: u32 = 1 << 16;
const LINK_WAYS: u32 = 4;
const REGISTERS_KEPT_ACROSS_LINKS: [PinnedReg; 2] = [PinnedReg::gpr(0), PinnedReg::gpr(1)];
const MOST_INSTRUCTIONS_COPIED_PER_ENTRY: u32 = 8;
const CODE_GENERATION: [(&str, &str); 4] = [("is_pic", "true"), ("opt_level", "speed"), ("enable_verifier", "false"), ("preserve_frame_pointers", "true")];
const THREADS_LEFT_FOR_THE_GAME: usize = 4;
const MOST_WAITING: usize = 1 << 10;
const WORKER_STACK: usize = 64 << 20;
const LARGEST_REGION: u64 = 16 << 10;
const LARGEST_UNDESCRIBED_REGION: u64 = 1 << 10;
const DEPENDENCIES: &str = include_str!("../../Cargo.lock");
const SAVED_FORMAT: &[u8] = b"microlift image, sources, seal";
const TRANSLATOR_SOURCE: &str = "github.com/microlift/";

struct Requests {
    waiting: VecDeque<u64>,
    expected: VecDeque<u64>,
    in_progress: HashSet<u64>,
    failures: HashMap<u64, String>,
}

pub struct Compiler {
    compiler: PicCompiler,
    placement: Placement,
    specialization: Specialization,
    cache: RwLock<CodeCache>,
    requests: Mutex<Requests>,
    requested: Condvar,
    finished: Condvar,
}

pub fn links() -> BlockLinkConfig {
    BlockLinkConfig::new(LINK_ROWS).with_ways(LINK_WAYS).pinned(PinnedAbi::new().with_all(REGISTERS_KEPT_ACROSS_LINKS))
}

pub fn translator_packages() -> String {
    DEPENDENCIES.split("[[package]]").filter(|package| package.contains(TRANSLATOR_SOURCE)).collect()
}

fn processor(code_generation: &[(&str, &str)]) -> Result<Arc<dyn TargetIsa>> {
    let mut flags = settings::builder();
    for (name, value) in code_generation {
        flags.set(name, value)?;
    }
    CraneliftBackend::native_isa(Flags::new(flags), &[]).map_err(|error| anyhow!("{error}"))
}

fn identity_of(processor: &dyn TargetIsa, lifting: &LifterConfig, contents: &Digest) -> Digest {
    let settings = [isa_fingerprint(processor), lifting.codegen_fingerprint()];
    digest::of_parts(&[SAVED_FORMAT, contents, translator_packages().as_bytes(), settings.map(u64::to_le_bytes).as_flattened()])
}

fn build() -> Result<Compiler> {
    let isa = processor(&CODE_GENERATION)?;
    Ok(Compiler {
        specialization: Specialization::for_isa(&*isa),
        compiler: PicCompiler::new(isa).map_err(|error| anyhow!("{error}"))?,
        placement: Placement::default(),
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
    pub fn identity(&self, contents: &Digest) -> Digest {
        identity_of(self.compiler.isa(), &self.lifting(0, Vec::new()), contents)
    }

    pub fn translation(&self, address: u64) -> Result<Arc<Translation>> {
        if let Some(found) = self.find(address) {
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

    fn find(&self, address: u64) -> Option<Arc<Translation>> {
        self.lookup(address).or_else(|| {
            let saved = code::segment_containing(address)?.saved.as_ref()?.load(address)?;
            let mut cache = self.cache.write().unwrap_or_else(|e| e.into_inner());
            Some(cache.peek(address).cloned().unwrap_or_else(|| cache.insert(saved)))
        })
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

    fn is_compiled(&self, segment: &Segment, address: u64) -> bool {
        self.lookup(address).is_some() || segment.is_saved(address)
    }

    fn region_around(&self, segment: &Segment, address: u64) -> Range<u64> {
        let Some(function) = segment.function_containing(address) else {
            return address..segment.end_of_undescribed_code(address).min(address + LARGEST_UNDESCRIBED_REGION);
        };
        let whole = function.end - function.start <= LARGEST_REGION && (address == function.start || !self.is_compiled(segment, function.start));
        if whole { function } else { address..function.end.min(address + LARGEST_REGION) }
    }

    fn lifting(&self, slide: u64, resume_points: Vec<u64>) -> LifterConfig {
        LifterConfig {
            address_mode: AddressMode::Relocated,
            guest_slide: slide,
            interpreter_fallback: true,
            use_vector_xmm: true,
            specialization: self.specialization,
            atomic128: Atomic128Mode::Native,
            exit_trampoline_address: Some(RETURN_TO_HOST),
            emit_source_locs: false,
            eliminate_dead_flags: true,
            strict_resume: true,
            block_link: Some(links()),
            link_cells: true,
            resume_points,
            direct_entries: Some(SplitConfig { max_shared: MOST_INSTRUCTIONS_COPIED_PER_ENTRY }),
            ..Default::default()
        }
    }

    fn compile(&self, address: u64) -> Result<Vec<u64>> {
        if self.find(address).is_some() {
            return Ok(Vec::new());
        }
        let segment = code::segment_containing(address).with_context(|| format!("{address:#x} holds no ARM64 code"))?;
        let slide = segment.slide();
        let region = self.region_around(segment, address);
        let bytes = unsafe { std::slice::from_raw_parts(region.start as *const u8, (region.end - region.start) as usize) }.to_vec();
        let lifted = lift_to_code::<Aarch64>(&bytes, region.start - slide, self.lifting(slide, vec![address - slide])).map_err(|error| anyhow!("lifting {address:#x}: {error}"))?;
        let compiled = self.compiler.compile(lifted).map_err(|error| anyhow!("compiling {address:#x}: {error}"))?;
        let link_sites: Vec<_> = compiled.meta.link_sites.iter().map(|site| LinkSite { target: site.target.wrapping_add(slide), kind: site.kind }).collect();
        let targets = link_sites.iter().map(|site| site.target).filter(|&target| code::segment_containing(target).is_some_and(|segment| !self.is_compiled(segment, target))).collect();
        let translation = Translation::from_owned(
            self.placement.place(&compiled, slide)?,
            region.start,
            compiled.meta.resume_points.iter().map(|point| point + slide).collect(),
            compiled.meta.covered.clone(),
            compiled.meta.data_dependencies.clone(),
            link_sites,
            JitRegion::owner(),
        );
        self.cache.write().unwrap_or_else(|e| e.into_inner()).insert(translation);
        history::remember(address);
        if let Some(saved) = &segment.saved {
            saved.add(NewRegion::new(compiled, &bytes));
        }
        Ok(targets)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_compiled_with_other_settings_is_not_mistaken_for_ours() {
        let compiler = shared();
        let ours = compiler.identity(&[7; 32]);
        let others = [
            LifterConfig { block_link: Some(BlockLinkConfig::new(LINK_ROWS).with_ways(LINK_WAYS)), ..compiler.lifting(0, Vec::new()) },
            LifterConfig { block_link: Some(links().pinned(PinnedAbi::new().with_all(REGISTERS_KEPT_ACROSS_LINKS.into_iter().rev()))), ..compiler.lifting(0, Vec::new()) },
            LifterConfig { direct_entries: None, ..compiler.lifting(0, Vec::new()) },
            LifterConfig { direct_entries: Some(SplitConfig { max_shared: MOST_INSTRUCTIONS_COPIED_PER_ENTRY + 1 }), ..compiler.lifting(0, Vec::new()) },
        ];
        assert_eq!(identity_of(compiler.compiler.isa(), &compiler.lifting(1 << 20, vec![4]), &[7; 32]), ours);
        assert!(others.iter().all(|lifting| identity_of(compiler.compiler.isa(), lifting, &[7; 32]) != ours));
        let without_frame_pointers = processor(&CODE_GENERATION[..CODE_GENERATION.len() - 1]).unwrap();
        assert_ne!(identity_of(&*without_frame_pointers, &compiler.lifting(0, Vec::new()), &[7; 32]), ours);
    }
}
