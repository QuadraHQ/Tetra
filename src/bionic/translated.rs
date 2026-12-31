use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_int, c_long, c_ulong, c_void};
use std::sync::OnceLock;

use microlift::arch::aarch64::context::Aarch64RegisterContext;

use super::register;
use crate::log;
use crate::translation::conventions::{self, Convention};
use crate::translation::{self, CAPABILITIES};

mod system_calls;

pub use system_calls::raw_system_call;

fn result(value: c_long) -> c_long {
    if (-4095..0).contains(&value) {
        unsafe { *libc::__errno_location() = -value as c_int };
        return -1;
    }
    value
}

const OPEN_FLAGS: [(c_int, c_int); 4] = [
    (0o40000, libc::O_DIRECTORY),
    (0o100000, libc::O_NOFOLLOW),
    (0o200000, libc::O_DIRECT),
    (0o400000, 0o100000),
];

fn exchange_flags(flags: c_int, pairs: impl Iterator<Item = (c_int, c_int)> + Clone) -> c_int {
    let moved = pairs.clone().fold(0, |bits, (from, _)| bits | from);
    pairs.filter(|(from, _)| flags & from != 0).fold(flags & !moved, |bits, (_, to)| bits | to)
}

fn host_open_flags(flags: c_int) -> c_int {
    exchange_flags(flags, OPEN_FLAGS.into_iter())
}

fn guest_open_flags(flags: c_int) -> c_int {
    exchange_flags(flags, OPEN_FLAGS.into_iter().map(|(guest, host)| (host, guest)))
}

unsafe extern "C" fn open(path: *const c_char, flags: c_int, mode: libc::mode_t) -> c_int {
    unsafe { libc::open(path, host_open_flags(flags), mode) }
}

unsafe extern "C" fn fcntl(fd: c_int, command: c_int, argument: usize) -> c_int {
    match command {
        libc::F_SETFL => unsafe { libc::fcntl(fd, command, host_open_flags(argument as c_int)) },
        libc::F_GETFL => match unsafe { libc::fcntl(fd, command) } {
            -1 => -1,
            flags => guest_open_flags(flags),
        },
        _ => unsafe { libc::fcntl(fd, command, argument) },
    }
}

#[repr(C)]
struct GuestStat {
    device: u64,
    inode: u64,
    mode: u32,
    links: u32,
    user: u32,
    group: u32,
    special_device: u64,
    padding: u64,
    size: i64,
    block_size: i32,
    more_padding: i32,
    blocks: i64,
    times: [i64; 6],
    unused: [u32; 2],
}

fn write_stat(status: c_int, host: &libc::stat, out: *mut GuestStat) -> c_int {
    if status == 0 {
        let guest = GuestStat {
            device: host.st_dev,
            inode: host.st_ino,
            mode: host.st_mode,
            links: host.st_nlink as u32,
            user: host.st_uid,
            group: host.st_gid,
            special_device: host.st_rdev,
            padding: 0,
            size: host.st_size,
            block_size: host.st_blksize as i32,
            more_padding: 0,
            blocks: host.st_blocks,
            times: [host.st_atime, host.st_atime_nsec, host.st_mtime, host.st_mtime_nsec, host.st_ctime, host.st_ctime_nsec],
            unused: [0; 2],
        };
        unsafe { out.write(guest) };
    }
    status
}

unsafe extern "C" fn stat(path: *const c_char, out: *mut GuestStat) -> c_int {
    let mut host: libc::stat = unsafe { std::mem::zeroed() };
    write_stat(unsafe { libc::stat(path, &mut host) }, &host, out)
}

unsafe extern "C" fn lstat(path: *const c_char, out: *mut GuestStat) -> c_int {
    let mut host: libc::stat = unsafe { std::mem::zeroed() };
    write_stat(unsafe { libc::lstat(path, &mut host) }, &host, out)
}

unsafe extern "C" fn fstat(fd: c_int, out: *mut GuestStat) -> c_int {
    let mut host: libc::stat = unsafe { std::mem::zeroed() };
    write_stat(unsafe { libc::fstat(fd, &mut host) }, &host, out)
}

unsafe extern "C" fn fstatat(directory: c_int, path: *const c_char, out: *mut GuestStat, flags: c_int) -> c_int {
    let mut host: libc::stat = unsafe { std::mem::zeroed() };
    write_stat(unsafe { libc::fstatat(directory, path, &mut host, flags) }, &host, out)
}

#[repr(C)]
#[derive(Clone, Copy)]
struct GuestEpollEvent {
    events: u32,
    data: u64,
}

const EVENTS_PER_WAIT: usize = 256;

unsafe extern "C" fn epoll_ctl(epoll: c_int, operation: c_int, fd: c_int, event: *const GuestEpollEvent) -> c_int {
    let mut host = unsafe { event.as_ref() }.map(|event| libc::epoll_event { events: event.events, u64: event.data });
    unsafe { libc::epoll_ctl(epoll, operation, fd, host.as_mut().map_or(std::ptr::null_mut(), |event| event)) }
}

unsafe extern "C" fn epoll_wait(epoll: c_int, events: *mut GuestEpollEvent, most: c_int, timeout: c_int) -> c_int {
    let mut host = [libc::epoll_event { events: 0, u64: 0 }; EVENTS_PER_WAIT];
    let ready = unsafe { libc::epoll_wait(epoll, host.as_mut_ptr(), most.min(EVENTS_PER_WAIT as c_int), timeout) };
    for (index, event) in host.iter().take(ready.max(0) as usize).enumerate() {
        unsafe { events.add(index).write(GuestEpollEvent { events: event.events, data: event.u64 }) };
    }
    ready
}

unsafe extern "C" fn getauxval(kind: c_ulong) -> c_ulong {
    match kind {
        libc::AT_HWCAP => CAPABILITIES,
        libc::AT_HWCAP2 => 0,
        libc::AT_PLATFORM => c"aarch64".as_ptr() as c_ulong,
        _ => unsafe { libc::getauxval(kind) },
    }
}

unsafe extern "C" fn uname(name: *mut libc::utsname) -> c_int {
    let status = unsafe { libc::uname(name) };
    if status == 0 {
        for (to, from) in unsafe { &mut (*name).machine }.iter_mut().zip(c"aarch64".to_bytes_with_nul()) {
            *to = *from as c_char;
        }
    }
    status
}

unsafe extern "C" fn syscall(number: c_long, a: u64, b: u64, c: u64, d: u64, e: u64, f: u64) -> c_long {
    result(unsafe { raw_system_call(number as u64, [a, b, c, d, e, f]) })
}

unsafe extern "C" fn attributes_of(thread: libc::pthread_t, attributes: *mut libc::pthread_attr_t) -> c_int {
    if unsafe { libc::pthread_equal(thread, libc::pthread_self()) } == 0 {
        return unsafe { super::threads::attributes_of(thread, attributes.cast()) };
    }
    let stack = translation::current_stack();
    let status = unsafe { super::threads::attributes_of(thread, attributes.cast()) };
    if status != 0 {
        return status;
    }
    unsafe { libc::pthread_attr_setstack(attributes, stack.start as *mut c_void, stack.len()) }
}

unsafe extern "C" fn keep_alternate_stack(_new: *const libc::stack_t, old: *mut libc::stack_t) -> c_int {
    match unsafe { old.as_mut() } {
        Some(old) => unsafe { libc::sigaltstack(std::ptr::null(), old) },
        None => 0,
    }
}

unsafe extern "C" fn mmap(address: *mut c_void, length: usize, protection: c_int, flags: c_int, fd: c_int, offset: libc::off_t) -> *mut c_void {
    let mapped = unsafe { libc::mmap(address, length, protection & !libc::PROT_EXEC, flags, fd, offset) };
    if protection & libc::PROT_EXEC != 0 && mapped != libc::MAP_FAILED {
        report_generated_code(mapped as usize, length);
    }
    mapped
}

unsafe extern "C" fn mprotect(address: *mut c_void, length: usize, protection: c_int) -> c_int {
    let status = unsafe { libc::mprotect(address, length, protection & (libc::PROT_READ | libc::PROT_WRITE)) };
    if protection & libc::PROT_EXEC != 0 && status == 0 && !translation::contains(address as u64) {
        report_generated_code(address as usize, length);
    }
    status
}

fn report_generated_code(address: usize, length: usize) {
    log!("translation: ARM64 code generated while running at {address:#x}, {length:#x} bytes");
    translation::add_code(address..address + length, None);
}

const SAVED_GENERAL: usize = 12;
const SAVED_VECTORS: usize = 8;
const FIRST_SAVED_GENERAL: usize = 19;
const FIRST_SAVED_VECTOR: usize = 8;
const RETURN_ADDRESS: usize = 30;

#[repr(C)]
struct JumpBuffer {
    general: [u64; SAVED_GENERAL],
    stack: u64,
    vectors: [u64; SAVED_VECTORS],
}

const SAVED_REGISTERS: std::ops::Range<usize> = FIRST_SAVED_GENERAL..FIRST_SAVED_GENERAL + SAVED_GENERAL;

unsafe fn set_jump(registers: &mut Aarch64RegisterContext) {
    let buffer = JumpBuffer {
        general: registers.x[SAVED_REGISTERS].try_into().unwrap(),
        stack: registers.sp,
        vectors: std::array::from_fn(|index| registers.v[FIRST_SAVED_VECTOR + index][0]),
    };
    unsafe { (registers.x[0] as *mut JumpBuffer).write(buffer) };
    registers.x[0] = 0;
}

unsafe fn long_jump(registers: &mut Aarch64RegisterContext) {
    let buffer = unsafe { &*(registers.x[0] as *const JumpBuffer) };
    registers.x[SAVED_REGISTERS].copy_from_slice(&buffer.general);
    registers.sp = buffer.stack;
    for (register, saved) in registers.v[FIRST_SAVED_VECTOR..].iter_mut().zip(buffer.vectors) {
        register[0] = saved;
    }
    registers.x[0] = (registers.x[1] as u32).max(1) as u64;
    registers.pc = registers.x[RETURN_ADDRESS];
}

unsafe fn exit_thread(registers: &mut Aarch64RegisterContext) {
    translation::end_current(registers.x[0]);
}

type RegisterFunction = unsafe fn(&mut Aarch64RegisterContext);

const REGISTER_FUNCTIONS: [(&str, &CStr, RegisterFunction); 7] = [
    ("setjmp", c"setjmp", set_jump),
    ("_setjmp", c"_setjmp", set_jump),
    ("sigsetjmp", c"sigsetjmp", set_jump),
    ("longjmp", c"longjmp", long_jump),
    ("_longjmp", c"_longjmp", long_jump),
    ("siglongjmp", c"siglongjmp", long_jump),
    ("pthread_exit", c"pthread_exit", exit_thread),
];

const VARIADIC_LISTS: [(&str, usize); 11] = [
    ("vprintf", 1),
    ("vfprintf", 2),
    ("vsprintf", 2),
    ("vsnprintf", 3),
    ("vasprintf", 2),
    ("vsscanf", 2),
    ("vfscanf", 2),
    ("__vsprintf_chk", 4),
    ("__vsnprintf_chk", 5),
    ("vsyslog", 2),
    ("__android_log_vprint", 3),
];

const INDIRECT_RESULTS: [&str; 1] = ["mallinfo"];

fn replacements() -> &'static HashMap<&'static str, usize> {
    static TABLE: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = HashMap::new();
        register!(table,
            "open" => open,
            "__open_2" => open,
            "fcntl" => fcntl,
            "stat" => stat,
            "lstat" => lstat,
            "fstat" => fstat,
            "fstatat" => fstatat,
            "epoll_ctl" => epoll_ctl,
            "epoll_wait" => epoll_wait,
            "getauxval" => getauxval,
            "uname" => uname,
            "syscall" => syscall,
            "pthread_getattr_np" => attributes_of,
            "sigaltstack" => keep_alternate_stack,
            "mmap" => mmap,
            "mprotect" => mprotect,
        );
        for (name, symbol, function) in REGISTER_FUNCTIONS {
            let address = super::missing_import(&symbol.to_string_lossy());
            conventions::declare([(address, Convention::GuestRegisters(function))]);
            table.insert(name, address);
        }
        table
    })
}

pub fn resolve(name: &str, native: impl FnOnce(&str) -> Option<usize>) -> Option<usize> {
    if let Some(&address) = replacements().get(name) {
        return Some(address);
    }
    let address = native(name)?;
    if let Some(&(_, argument)) = VARIADIC_LISTS.iter().find(|(function, _)| *function == name) {
        conventions::declare([(address, Convention::VariadicList { argument })]);
    }
    if INDIRECT_RESULTS.contains(&name) {
        conventions::declare([(address, Convention::IndirectResult)]);
    }
    Some(address)
}
