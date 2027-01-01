mod code;
mod compiler;
pub mod conventions;
mod digest;
mod exclusive_pairs;
mod frames;
mod history;
mod instructions;
mod placement;
mod saved;
mod thread;
mod variadic;

use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::sync::{LazyLock, Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use saved::{SavedCode, Shelf};

pub use code::contains;
pub use instructions::CAPABILITIES;
pub use thread::{backtrace, current_stack, end_current};

static ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

fn add_segment(addresses: Range<usize>, unwind_header: Option<usize>, saved: Option<SavedCode>) {
    ACTIVE.store(true, Ordering::Relaxed);
    let functions = unwind_header.and_then(|header| unsafe { code::FunctionTable::at(header) });
    code::add(code::Segment { addresses: addresses.start as u64..addresses.end as u64, functions, saved });
}

pub fn add_code(addresses: Range<usize>) {
    add_segment(addresses, None, None);
}

pub fn add_library(name: &str, addresses: Range<usize>, unwind_header: Option<usize>) {
    let cache = crate::directories::cache_home().join(crate::directories::NAME).join("translation");
    add_library_saved_in(&cache.join(name), addresses, unwind_header, saved::FIRST_SAVE_AFTER);
}

fn add_library_saved_in(directory: &Path, addresses: Range<usize>, unwind_header: Option<usize>, first_save_after: Duration) {
    let contents = digest::of(unsafe { std::slice::from_raw_parts(addresses.start as *const u8, addresses.len()) });
    let identity = compiler::shared().identity(&contents);
    let opened = saved::folder_for(directory, &contents).and_then(|folder| Ok((SavedCode::open(Shelf::new(&folder, identity), code::slide(addresses.start as u64), first_save_after)?, folder)));
    let (saved, needed) = match opened {
        Ok((saved, folder)) => {
            let mut needed = history::recall(&folder.join("needed"), addresses.start as u64..addresses.end as u64);
            needed.retain(|&address| !saved.holds(address));
            crate::log!("translation: {} compiled regions are saved, {} are still to be compiled", saved.regions(), needed.len());
            (Some(saved), needed)
        }
        Err(error) => {
            crate::log!("translation: compiled code will not be saved ({error:#})");
            (None, Vec::new())
        }
    };
    add_segment(addresses, unwind_header, saved);
    compiler::shared().expect(needed);
}

pub fn recover(context: &mut libc::ucontext_t) -> bool {
    let registers = &mut context.uc_mcontext.gregs;
    let target = registers[libc::REG_RIP as usize];
    if let Some(next) = frames::after_reading_past_the_stack(target as usize) {
        registers[libc::REG_RIP as usize] = next as i64;
        return true;
    }
    if !contains(target as u64) {
        return false;
    }
    registers[libc::REG_R11 as usize] = target;
    registers[libc::REG_RIP as usize] = frames::guest_entry() as i64;
    true
}

const RESOLVER_ARGUMENT_FOLLOWS: u64 = 1 << 62;

#[repr(C)]
struct ResolverArgument {
    size: u64,
    capabilities: u64,
    more_capabilities: u64,
}

pub unsafe fn call_resolver(resolver: usize) -> usize {
    let resolver: extern "C" fn(u64, *const ResolverArgument) -> usize = unsafe { std::mem::transmute(resolver) };
    let argument = ResolverArgument { size: size_of::<ResolverArgument>() as u64, capabilities: CAPABILITIES, more_capabilities: 0 };
    resolver(CAPABILITIES | RESOLVER_ARGUMENT_FOLLOWS, &argument)
}

fn trace(target: u64) {
    static WANTED: OnceLock<Option<String>> = OnceLock::new();
    let Some(wanted) = WANTED.get_or_init(|| std::env::var("TETRA_TRACE_CALLS").ok()) else { return };
    static TRACED: LazyLock<Mutex<HashMap<u64, Option<String>>>> = LazyLock::new(Mutex::default);
    let mut traced = TRACED.lock().unwrap_or_else(|e| e.into_inner());
    let description = traced.entry(target).or_insert_with(|| Some(crate::crash::describe(target as usize)).filter(|name| name.contains(wanted)));
    if let Some(description) = description {
        crate::log!("translation: {} calls {description}", unsafe { libc::gettid() });
    }
}

fn fail(message: &str) -> ! {
    crate::log::ECHO.store(true, Ordering::Relaxed);
    crate::log!("translation: {message}");
    for address in backtrace() {
        crate::log!("  {}", crate::crash::describe(address));
    }
    std::process::abort()
}

#[cfg(test)]
mod tests;
