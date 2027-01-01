use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicPtr, Ordering};

use microlift::arch::aarch64::context::Aarch64RegisterContext;

#[derive(Clone, Copy)]
pub enum Convention {
    VariadicList { argument: usize },
    IndirectResult,
    GuestRegisters(unsafe fn(&mut Aarch64RegisterContext)),
}

type Table = HashMap<u64, Convention>;

static EXCEPTIONS: AtomicPtr<Table> = AtomicPtr::new(std::ptr::null_mut());
static CHANGES: Mutex<()> = Mutex::new(());

fn current() -> Option<&'static Table> {
    unsafe { EXCEPTIONS.load(Ordering::Acquire).as_ref() }
}

pub fn declare(functions: impl IntoIterator<Item = (usize, Convention)>) {
    let _changing = CHANGES.lock().unwrap_or_else(|e| e.into_inner());
    let mut table = current().cloned().unwrap_or_default();
    table.extend(functions.into_iter().map(|(address, convention)| (address as u64, convention)));
    EXCEPTIONS.store(Box::into_raw(Box::new(table)), Ordering::Release);
}

pub fn of(function: u64) -> Option<Convention> {
    current()?.get(&function).copied()
}
