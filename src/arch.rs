#[cfg(target_arch = "aarch64")]
mod arm64;
#[cfg(target_arch = "x86_64")]
mod x86_64;

#[cfg(target_arch = "aarch64")]
pub use arm64::*;
#[cfg(target_arch = "x86_64")]
pub use x86_64::*;

pub enum Relocation {
    None,
    Relative,
    SymbolPlusAddend,
    IndirectRelative,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstructionSet {
    X86_64,
    Arm64,
}

impl InstructionSet {
    const NATIVE_FIRST: [InstructionSet; 2] = [InstructionSet::X86_64, InstructionSet::Arm64];

    pub fn all_that_run_here() -> impl Iterator<Item = InstructionSet> {
        InstructionSet::NATIVE_FIRST.into_iter().filter(|instructions| instructions.runs_here())
    }

    pub fn of_elf_machine(machine: u16) -> Option<InstructionSet> {
        match machine {
            62 => Some(InstructionSet::X86_64),
            183 => Some(InstructionSet::Arm64),
            _ => None,
        }
    }

    pub fn is_native(self) -> bool {
        self == NATIVE
    }

    #[cfg(all(feature = "arm64-translation", target_arch = "x86_64"))]
    pub fn runs_here(self) -> bool {
        self.is_native() || self == InstructionSet::Arm64
    }

    #[cfg(not(all(feature = "arm64-translation", target_arch = "x86_64")))]
    pub fn runs_here(self) -> bool {
        self.is_native()
    }

    pub unsafe fn call_resolver(self, resolver: usize) -> usize {
        #[cfg(all(feature = "arm64-translation", target_arch = "x86_64"))]
        if !self.is_native() {
            return unsafe { crate::translation::call_resolver(resolver) };
        }
        unsafe { call_resolver(resolver) }
    }

    pub fn android_abi(self) -> &'static str {
        match self {
            InstructionSet::X86_64 => "x86_64",
            InstructionSet::Arm64 => "arm64-v8a",
        }
    }

    pub fn relocation(self, kind: u32) -> Option<Relocation> {
        Some(match (self, kind) {
            (_, 0) | (InstructionSet::Arm64, 256) => Relocation::None,
            (InstructionSet::X86_64, 1 | 6 | 7) | (InstructionSet::Arm64, 257 | 1025 | 1026) => Relocation::SymbolPlusAddend,
            (InstructionSet::X86_64, 8) | (InstructionSet::Arm64, 1027) => Relocation::Relative,
            (InstructionSet::X86_64, 37) | (InstructionSet::Arm64, 1032) => Relocation::IndirectRelative,
            _ => return None,
        })
    }
}

pub const THUNK_SIZE: usize = 32;

pub fn page_size() -> usize {
    static SIZE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *SIZE.get_or_init(|| unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as usize)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_stack_guard_never_changes_while_a_thread_runs() {
        super::randomize_stack_guard().unwrap();
        let threads: Vec<_> = (0..8)
            .map(|_| {
                std::thread::spawn(|| {
                    let first = super::stack_guard();
                    let steady = (0..1000).all(|step| {
                        let _ = format!("{step}").parse::<usize>();
                        std::thread::yield_now();
                        super::stack_guard() == first
                    });
                    (first, steady)
                })
            })
            .collect();
        for thread in threads {
            let (guard, steady) = thread.join().unwrap();
            assert!(steady && guard != 0);
        }
    }
}
