use std::ffi::{c_int, c_void};

use anyhow::{Result, ensure};
use libc::ucontext_t;

use super::{Relocation, THUNK_SIZE};

pub const NAME: &str = "ARM64";
pub const ANDROID_ABI: &str = "arm64-v8a";
pub const ELF_MACHINE: u16 = 183;
pub const LIBRARY_ENTRY: &str = "lib/arm64-v8a/libroblox.so";
pub const MANIFEST_URL: &str = "https://manifest.quadrahq.org/roblox/apk?arch=arm64";
pub const RELEASE_ASSET: &str = "tetra-aarch64-linux";
pub const CHECKSUM_ASSET: &str = "tetra-aarch64-linux.sha256";
pub const SUPPORTS_VR: bool = false;

const LDR_X0_ARGUMENT: u32 = 0x5800_0080;
const LDR_X16_HANDLER: u32 = 0x5800_00b0;
const BR_X16: u32 = 0xd61f_0200;
const BRK: u32 = 0xd420_0000;
const SMALLEST_CACHE_LINE: usize = 16;

const RESOLVER_ARGUMENT_FOLLOWS: u64 = 1 << 62;

const FIRST_SLOT: usize = 0x10;
const STACK_GUARD_SLOT: usize = 0x28;
const RESERVED_MARK: u64 = u64::from_le_bytes(*b"tetraTLS");

std::arch::global_asm!(
    ".pushsection .android_thread_slots, \"awT\", %progbits",
    ".balign 8",
    ".ascii \"tetraTLS\"",
    ".zero 40",
    ".popsection",
);

#[repr(C)]
struct ResolverArgument {
    size: u64,
    hwcap: u64,
    hwcap2: u64,
}

pub fn relocation(kind: u32) -> Option<Relocation> {
    Some(match kind {
        0 | 256 => Relocation::None,
        257 | 1025 | 1026 => Relocation::SymbolPlusAddend,
        1027 => Relocation::Relative,
        1032 => Relocation::IndirectRelative,
        _ => return None,
    })
}

pub unsafe fn call_resolver(resolver: usize) -> usize {
    let resolver: extern "C" fn(u64, *const ResolverArgument) -> usize = unsafe { std::mem::transmute(resolver) };
    let (hwcap, hwcap2) = unsafe { (libc::getauxval(libc::AT_HWCAP), libc::getauxval(libc::AT_HWCAP2)) };
    let argument = ResolverArgument { size: size_of::<ResolverArgument>() as u64, hwcap, hwcap2 };
    resolver(hwcap | RESOLVER_ARGUMENT_FOLLOWS, &argument)
}

fn thread_pointer() -> usize {
    let pointer: usize;
    unsafe { std::arch::asm!("mrs {}, tpidr_el0", out(reg) pointer) };
    pointer
}

pub fn stack_guard() -> u64 {
    unsafe { ((thread_pointer() + STACK_GUARD_SLOT) as *const u64).read_volatile() }
}

pub fn check_stack_guard() -> Result<()> {
    let mark = unsafe { ((thread_pointer() + FIRST_SLOT) as *const u64).read_volatile() };
    ensure!(mark == RESERVED_MARK, "this copy of Tetra was linked without the thread memory Roblox needs");
    Ok(())
}

unsafe extern "C" fn find_thread_image(program: *mut libc::dl_phdr_info, _size: usize, image: *mut c_void) -> c_int {
    let program = unsafe { &*program };
    let headers = unsafe { std::slice::from_raw_parts(program.dlpi_phdr, program.dlpi_phnum as usize) };
    if let Some(header) = headers.iter().find(|header| header.p_type == libc::PT_TLS) {
        unsafe { *image.cast::<usize>() = program.dlpi_addr as usize + header.p_vaddr as usize };
    }
    1
}

pub fn randomize_stack_guard() -> Result<()> {
    check_stack_guard()?;
    let mut image = 0usize;
    unsafe { libc::dl_iterate_phdr(Some(find_thread_image), (&raw mut image).cast()) };
    ensure!(image != 0 && unsafe { *(image as *const u64) } == RESERVED_MARK, "the thread memory Roblox needs was not found");
    let mut random = [0u8; 8];
    ensure!(unsafe { libc::getrandom(random.as_mut_ptr().cast(), random.len(), 0) } == 8, "the system gave no random numbers");
    random[0] = 0;
    let guard = u64::from_ne_bytes(random);
    let slot = image + STACK_GUARD_SLOT - FIRST_SLOT;
    let page = slot & !(super::page_size() - 1);
    unsafe {
        ensure!(libc::mprotect(page as *mut c_void, super::page_size(), libc::PROT_READ | libc::PROT_WRITE) == 0, "could not prepare thread memory");
        (slot as *mut u64).write_volatile(guard);
        libc::mprotect(page as *mut c_void, super::page_size(), libc::PROT_READ);
        ((thread_pointer() + STACK_GUARD_SLOT) as *mut u64).write_volatile(guard);
    }
    Ok(())
}

pub fn thunk_code(handler: usize, argument: usize) -> [u8; THUNK_SIZE] {
    let mut code = [0; THUNK_SIZE];
    for (at, instruction) in [LDR_X0_ARGUMENT, LDR_X16_HANDLER, BR_X16, BRK].into_iter().enumerate() {
        code[at * 4..at * 4 + 4].copy_from_slice(&instruction.to_le_bytes());
    }
    code[16..24].copy_from_slice(&(argument as u64).to_le_bytes());
    code[24..32].copy_from_slice(&(handler as u64).to_le_bytes());
    code
}

pub unsafe fn publish_code(start: usize, length: usize) {
    use std::arch::asm;
    let lines = || (start & !(SMALLEST_CACHE_LINE - 1)..start + length).step_by(SMALLEST_CACHE_LINE);
    unsafe {
        lines().for_each(|line| asm!("dc cvau, {}", in(reg) line));
        asm!("dsb ish");
        lines().for_each(|line| asm!("ic ivau, {}", in(reg) line));
        asm!("dsb ish", "isb");
    }
}

pub fn program_counter(context: &ucontext_t) -> usize {
    context.uc_mcontext.pc as usize
}

pub fn stack_pointer(context: &ucontext_t) -> usize {
    context.uc_mcontext.sp as usize
}
