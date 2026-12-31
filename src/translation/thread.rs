use std::cell::Cell;
use std::ffi::c_void;
use std::ops::Range;
use std::sync::OnceLock;
use std::sync::atomic::{Ordering, compiler_fence};

use microlift::arch::aarch64::context::{Aarch64Callbacks, Aarch64RegisterContext};
use microlift::core::exit::ExitReason;
use microlift::core::link::BlockLinkEntry;
use microlift::runtime::{LinkTable, ThreadLinks, Translation};

use super::conventions::{self, Convention};
use super::frames::{CallFromHost, CallToHost, REGISTER_INTEGERS, VECTORS, tetra_call_host};
use super::variadic::{GuestList, HostList};
use super::{code, compiler, instructions};

pub const RETURN_TO_HOST: u64 = 0xffff_ffff_7e7a_0000;

const STACK_SIZE: usize = 8 << 20;
const STACK_GUARD: usize = 64 << 10;
const SIGNAL_STACK: usize = 256 << 10;
const SIGNAL_STACK_PER_HANDLER: u64 = 64 << 10;
const STACK_HEADROOM: usize = 4 << 10;
const THREAD_BLOCK: usize = 4 << 10;
const THREAD_POINTER_AT: usize = 1 << 10;
const STACK_GUARD_SLOT: usize = 0x28;
const STACK_ARGUMENTS: usize = 24;
const REGISTER_ARGUMENTS: usize = 8;
const INDIRECT_RESULT: usize = 8;
const FRAME_POINTER: usize = 29;
const LINK_REGISTER: usize = 30;
const ROUNDS_KEPT_FOR_OTHER_CLEANUP: usize = 3;
const DEEPEST_BACKTRACE: usize = 48;

pub struct GuestThread {
    pub registers: Aarch64RegisterContext,
    links: LinkTable,
    memory: usize,
    inside_guest_code: bool,
    calls: usize,
    cleanup_rounds_left: usize,
    exit_value: Option<u64>,
}

thread_local! {
    static CURRENT: Cell<*mut GuestThread> = const { Cell::new(std::ptr::null_mut()) };
}

fn map_memory() -> usize {
    let size = STACK_GUARD + SIGNAL_STACK + STACK_SIZE + THREAD_BLOCK;
    let flags = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE;
    unsafe {
        let memory = libc::mmap(std::ptr::null_mut(), size, libc::PROT_READ | libc::PROT_WRITE, flags, -1, 0);
        assert!(memory != libc::MAP_FAILED, "mapping a translated thread's stack");
        libc::mprotect(memory, STACK_GUARD, libc::PROT_NONE);
        memory as usize
    }
}

unsafe extern "C" fn free_thread(thread: *mut c_void) {
    let thread: *mut GuestThread = thread.cast();
    unsafe {
        if (*thread).cleanup_rounds_left > 0 {
            (*thread).cleanup_rounds_left -= 1;
            libc::pthread_setspecific(cleanup_key(), thread.cast());
            return;
        }
        CURRENT.set(std::ptr::null_mut());
        let thread = Box::from_raw(thread);
        libc::munmap(thread.memory as *mut c_void, STACK_GUARD + SIGNAL_STACK + STACK_SIZE + THREAD_BLOCK);
    }
}

fn holding_signals<T>(work: impl FnOnce() -> T) -> T {
    unsafe {
        let mut held: libc::sigset_t = std::mem::zeroed();
        let mut before: libc::sigset_t = std::mem::zeroed();
        libc::sigfillset(&mut held);
        crate::crash::FATAL_SIGNALS.iter().for_each(|&signal| {
            libc::sigdelset(&mut held, signal);
        });
        libc::pthread_sigmask(libc::SIG_BLOCK, &held, &mut before);
        let outcome = work();
        libc::pthread_sigmask(libc::SIG_SETMASK, &before, std::ptr::null_mut());
        outcome
    }
}

fn cleanup_key() -> libc::pthread_key_t {
    static KEY: OnceLock<libc::pthread_key_t> = OnceLock::new();
    *KEY.get_or_init(|| {
        let mut key = 0;
        assert_eq!(unsafe { libc::pthread_key_create(&mut key, Some(free_thread)) }, 0);
        key
    })
}

impl GuestThread {
    fn start() -> *mut GuestThread {
        let memory = map_memory();
        let thread_pointer = memory + STACK_GUARD + SIGNAL_STACK + STACK_SIZE + THREAD_POINTER_AT;
        unsafe { *((thread_pointer + STACK_GUARD_SLOT) as *mut u64) = crate::arch::stack_guard() };
        let mut thread = Box::new(GuestThread {
            registers: Aarch64RegisterContext {
                sp: (memory + STACK_GUARD + SIGNAL_STACK + STACK_SIZE - STACK_HEADROOM) as u64,
                tpidr_el0: thread_pointer as u64,
                callbacks: Aarch64Callbacks { handle_syscall: instructions::system_call, interpreter_fallback: instructions::interpret },
                ..Default::default()
            },
            links: LinkTable::new(compiler::links()),
            memory,
            inside_guest_code: false,
            calls: 0,
            cleanup_rounds_left: ROUNDS_KEPT_FOR_OTHER_CLEANUP,
            exit_value: None,
        });
        let GuestThread { registers, links, .. } = &mut *thread;
        registers.link_table = links.as_mut_ptr();
        let thread = Box::into_raw(thread);
        unsafe { libc::pthread_setspecific(cleanup_key(), thread.cast()) };
        thread
    }

    fn current() -> *mut GuestThread {
        if CURRENT.get().is_null() {
            holding_signals(|| CURRENT.set(GuestThread::start()));
        }
        CURRENT.get()
    }

    fn stack_for_handler(&self) -> u64 {
        let top = (self.memory + STACK_GUARD + SIGNAL_STACK) as u64;
        let interrupted = self.registers.sp;
        if (self.memory as u64..top).contains(&interrupted) { interrupted - SIGNAL_STACK_PER_HANDLER } else { top }
    }

    fn set_inside_guest_code(&mut self, inside: bool) {
        compiler_fence(Ordering::SeqCst);
        self.inside_guest_code = inside;
        compiler_fence(Ordering::SeqCst);
    }
}

pub fn current_stack() -> Range<usize> {
    let start = unsafe { (*GuestThread::current()).memory } + STACK_GUARD + SIGNAL_STACK;
    start..start + STACK_SIZE
}

pub fn end_current(value: u64) {
    unsafe { (*GuestThread::current()).exit_value = Some(value) };
}

pub fn backtrace() -> Vec<usize> {
    let Some(registers) = (unsafe { CURRENT.get().as_ref() }).map(|thread| &thread.registers) else { return Vec::new() };
    let mut addresses = vec![registers.pc as usize, registers.x[LINK_REGISTER] as usize];
    let stack = current_stack();
    let mut frame = registers.x[FRAME_POINTER] as usize;
    while stack.contains(&frame) && frame.is_multiple_of(8) && addresses.len() < DEEPEST_BACKTRACE {
        let [next, return_address] = unsafe { *(frame as *const [usize; 2]) };
        addresses.push(return_address);
        if next <= frame {
            break;
        }
        frame = next;
    }
    addresses.retain(|&address| code::contains(address as u64));
    addresses
}

pub unsafe extern "C" fn serve_call_from_host(call: *mut CallFromHost) {
    let thread = GuestThread::current();
    let (saved, interrupted) = unsafe { ((*thread).registers, (*thread).inside_guest_code) };
    let stack = if interrupted { unsafe { (*thread).stack_for_handler() } } else { saved.sp };
    let registers = unsafe { &mut (*thread).registers };
    if interrupted {
        ThreadLinks::detach(registers);
    }
    unsafe { place_arguments(registers, &*call, stack) };
    unsafe { run(thread) };
    let GuestThread { registers, calls, exit_value, .. } = unsafe { &mut *thread };
    let call = unsafe { &mut *call };
    call.integers[..2].copy_from_slice(&registers.x[..2]);
    call.vectors[..2].copy_from_slice(&registers.v[..2]);
    *registers = saved;
    if *calls == 0
        && let Some(value) = exit_value.take()
    {
        call.integers[0] = value;
    }
    unsafe { (*thread).set_inside_guest_code(interrupted) };
}

unsafe fn place_arguments(registers: &mut Aarch64RegisterContext, call: &CallFromHost, stack: u64) {
    registers.x[..REGISTER_INTEGERS].copy_from_slice(&call.integers);
    let overflow = unsafe { std::slice::from_raw_parts(call.stack, REGISTER_ARGUMENTS - REGISTER_INTEGERS + STACK_ARGUMENTS) };
    let (in_registers, on_stack) = overflow.split_at(REGISTER_ARGUMENTS - REGISTER_INTEGERS);
    registers.x[REGISTER_INTEGERS..REGISTER_ARGUMENTS].copy_from_slice(in_registers);
    registers.sp = (stack & !15) - size_of_val(on_stack) as u64;
    unsafe { std::ptr::copy_nonoverlapping(on_stack.as_ptr(), registers.sp as *mut u64, on_stack.len()) };
    registers.v[..VECTORS].copy_from_slice(&call.vectors);
    registers.x[LINK_REGISTER] = RETURN_TO_HOST;
    registers.pc = call.target;
}

unsafe fn run(thread: *mut GuestThread) {
    unsafe {
        (*thread).calls += 1;
        (*thread).set_inside_guest_code(true);
        while (*thread).registers.pc != RETURN_TO_HOST && (*thread).exit_value.is_none() {
            match find_code(thread) {
                Some(code) => enter(thread, code),
                None => {
                    (*thread).set_inside_guest_code(false);
                    call_host(thread);
                    (*thread).set_inside_guest_code(true);
                }
            }
        }
        (*thread).calls -= 1;
    }
}

fn row_with_entry_from_host(translation: &Translation, address: u64) -> BlockLinkEntry {
    BlockLinkEntry { reserved: translation.entry as u64, ..translation.row(address) }
}

fn entry_from_host(row: &BlockLinkEntry) -> u64 {
    row.reserved
}

unsafe fn find_code(thread: *mut GuestThread) -> Option<u64> {
    let GuestThread { registers, links, .. } = unsafe { &mut *thread };
    let address = registers.pc;
    let linked = !registers.link_table.is_null();
    if linked && let Some(row) = links.get(address) {
        return Some(entry_from_host(row));
    }
    if !code::contains(address) {
        return None;
    }
    match holding_signals(|| compiler::shared().translation(address)) {
        Ok(translation) => {
            let row = row_with_entry_from_host(&translation, address);
            if linked {
                links.publish(row);
            }
            Some(entry_from_host(&row))
        }
        Err(error) => super::fail(&format!("could not translate ARM64 code at {}: {error:#}", crate::crash::describe(address as usize))),
    }
}

unsafe fn enter(thread: *mut GuestThread, code: u64) {
    let entry = unsafe { (*thread).registers.pc };
    let exit = unsafe {
        let code: unsafe extern "C" fn(*mut Aarch64RegisterContext) = std::mem::transmute(code);
        let registers = &raw mut (*thread).registers;
        (*registers).control.exit_reason = ExitReason::None as u32;
        code(registers);
        ExitReason::try_from((*registers).control.exit_reason).unwrap_or(ExitReason::None)
    };
    let registers = unsafe { &mut (*thread).registers };
    match exit {
        ExitReason::Return | ExitReason::UnknownJump => {}
        ExitReason::None if registers.pc != entry => {}
        ExitReason::IndirectCall => registers.pc = registers.control.imported_function_va,
        other => super::fail(&format!("ARM64 code stopped with {other} at {}", crate::crash::describe(registers.pc as usize))),
    }
}

unsafe fn call_host(thread: *mut GuestThread) {
    let registers = unsafe { &mut (*thread).registers };
    let target = registers.pc;
    super::trace(target);
    registers.pc = registers.x[LINK_REGISTER];
    let mut call = CallToHost {
        integers: registers.x[..REGISTER_INTEGERS].try_into().unwrap(),
        target,
        stack: registers.sp as *const u64,
        overflow: [registers.x[6], registers.x[7]],
        results: [0; 2],
        vectors: registers.v[..VECTORS].try_into().unwrap(),
    };
    let mut list = None;
    match conventions::of(target) {
        None => {}
        Some(Convention::VariadicList { argument }) => {
            let list = list.insert(unsafe { HostList::from_guest(&*(call.integers[argument] as *const GuestList)) });
            call.integers[argument] = list.as_argument();
        }
        Some(Convention::IndirectResult) => {
            call.integers.rotate_right(1);
            call.integers[0] = registers.x[INDIRECT_RESULT];
        }
        Some(Convention::GuestRegisters(function)) => return unsafe { function(registers) },
    }
    unsafe { tetra_call_host(&mut call) };
    let registers = unsafe { &mut (*thread).registers };
    registers.x[..2].copy_from_slice(&call.results);
    registers.v[..2].copy_from_slice(&call.vectors[..2]);
}
