mod code;
mod compiler;
pub mod conventions;
mod exclusive_pairs;
mod frames;
mod history;
mod instructions;
mod thread;
mod variadic;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{LazyLock, Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering};

pub use code::contains;
pub use instructions::CAPABILITIES;
pub use thread::{backtrace, current_stack, end_current};

static ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

pub fn add_code(addresses: Range<usize>, unwind_header: Option<usize>) {
    ACTIVE.store(true, Ordering::Relaxed);
    let functions = unwind_header.and_then(|header| unsafe { code::FunctionTable::at(header) });
    code::add(code::Segment { addresses: addresses.start as u64..addresses.end as u64, functions });
}

pub fn add_library(name: &str, addresses: Range<usize>, unwind_header: Option<usize>) {
    add_code(addresses.clone(), unwind_header);
    compiler::shared().expect(history::recall(name, addresses.start as u64..addresses.end as u64));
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
