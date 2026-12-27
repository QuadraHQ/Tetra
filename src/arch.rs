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
