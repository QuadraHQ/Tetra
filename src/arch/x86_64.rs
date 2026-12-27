use anyhow::Result;
use libc::ucontext_t;

use super::{Relocation, THUNK_SIZE};

pub const NAME: &str = "x86_64";
pub const ANDROID_ABI: &str = "x86_64";
pub const ELF_MACHINE: u16 = 62;
pub const LIBRARY_ENTRY: &str = "lib/x86_64/libroblox.so";
pub const MANIFEST_URL: &str = "https://manifest.quadrahq.org/roblox/apk?arch=x86_64";
pub const RELEASE_ASSET: &str = "tetra-x86_64-linux";
pub const CHECKSUM_ASSET: &str = "tetra-x86_64-linux.sha256";
pub const SUPPORTS_VR: bool = true;

const MOV_RDI_IMM64: [u8; 2] = [0x48, 0xbf];
const MOV_RAX_IMM64: [u8; 2] = [0x48, 0xb8];
const JMP_RAX: [u8; 2] = [0xff, 0xe0];
const INT3: u8 = 0xcc;

pub fn relocation(kind: u32) -> Option<Relocation> {
    Some(match kind {
        0 => Relocation::None,
        1 | 6 | 7 => Relocation::SymbolPlusAddend,
        8 => Relocation::Relative,
        37 => Relocation::IndirectRelative,
        _ => return None,
    })
}

pub unsafe fn call_resolver(resolver: usize) -> usize {
    let resolver: extern "C" fn() -> usize = unsafe { std::mem::transmute(resolver) };
    resolver()
}

pub fn stack_guard() -> u64 {
    let guard: u64;
    unsafe { std::arch::asm!("mov {}, fs:0x28", out(reg) guard) };
    guard
}

pub fn check_stack_guard() -> Result<()> {
    Ok(())
}

pub fn randomize_stack_guard() -> Result<()> {
    Ok(())
}

pub fn thunk_code(handler: usize, argument: usize) -> [u8; THUNK_SIZE] {
    let mut code = [INT3; THUNK_SIZE];
    code[0..2].copy_from_slice(&MOV_RDI_IMM64);
    code[2..10].copy_from_slice(&(argument as u64).to_le_bytes());
    code[10..12].copy_from_slice(&MOV_RAX_IMM64);
    code[12..20].copy_from_slice(&(handler as u64).to_le_bytes());
    code[20..22].copy_from_slice(&JMP_RAX);
    code
}

pub unsafe fn publish_code(_start: usize, _length: usize) {}

pub fn program_counter(context: &ucontext_t) -> usize {
    context.uc_mcontext.gregs[libc::REG_RIP as usize] as usize
}

pub fn stack_pointer(context: &ucontext_t) -> usize {
    context.uc_mcontext.gregs[libc::REG_RSP as usize] as usize
}
