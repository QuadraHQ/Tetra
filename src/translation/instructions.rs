use microlift::arch::aarch64::context::Aarch64RegisterContext;

use super::exclusive_pairs;
use crate::bionic::translated::raw_system_call;

pub const CAPABILITIES: u64 = FLOATING_POINT | ADVANCED_SIMD | AES | POLYNOMIAL_MULTIPLY | SHA1 | SHA2 | CRC32 | ATOMICS;
const FLOATING_POINT: u64 = 1 << 0;
const ADVANCED_SIMD: u64 = 1 << 1;
const AES: u64 = 1 << 3;
const POLYNOMIAL_MULTIPLY: u64 = 1 << 4;
const SHA1: u64 = 1 << 5;
const SHA2: u64 = 1 << 6;
const CRC32: u64 = 1 << 7;
const ATOMICS: u64 = 1 << 8;

const READ_SYSTEM_REGISTER: u32 = 0xd530_0000;
const READ_SYSTEM_REGISTER_MASK: u32 = 0xfff0_0000;
const CACHE_MAINTENANCE: u32 = 0xd508_7000;
const CACHE_MAINTENANCE_MASK: u32 = 0xfff8_f000;
const ZERO_REGISTER: usize = 31;
const SYSTEM_CALL_NUMBER: usize = 8;
const COUNTER_TICKS_PER_SECOND: u64 = 1_000_000_000;
const CACHE_TYPE_64_BYTE_LINES: u64 = 0x8444_c004;
const BLOCK_ZEROING_PROHIBITED: u64 = 1 << 4;

const fn system_register(group: u32, major: u32, minor: u32, operation: u32) -> u32 {
    1 << 14 | group << 11 | major << 7 | minor << 3 | operation
}

const COUNTER_FREQUENCY: u32 = system_register(3, 14, 0, 0);
const PHYSICAL_COUNTER: u32 = system_register(3, 14, 0, 1);
const VIRTUAL_COUNTER: u32 = system_register(3, 14, 0, 2);
const CACHE_TYPE: u32 = system_register(3, 0, 0, 1);
const BLOCK_ZEROING: u32 = system_register(3, 0, 0, 7);

fn nanoseconds() -> u64 {
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) };
    now.tv_sec as u64 * COUNTER_TICKS_PER_SECOND + now.tv_nsec as u64
}

fn read_system_register(register: u32) -> Option<u64> {
    Some(match register {
        COUNTER_FREQUENCY => COUNTER_TICKS_PER_SECOND,
        PHYSICAL_COUNTER | VIRTUAL_COUNTER => nanoseconds(),
        CACHE_TYPE => CACHE_TYPE_64_BYTE_LINES,
        BLOCK_ZEROING => BLOCK_ZEROING_PROHIBITED,
        _ => return None,
    })
}

pub unsafe extern "C" fn interpret(registers: *mut Aarch64RegisterContext, count: u64) {
    let registers = unsafe { &mut *registers };
    for _ in 0..count {
        let instruction = unsafe { *(registers.pc as *const u32) };
        let target = (instruction & 31) as usize;
        let value = (instruction & READ_SYSTEM_REGISTER_MASK == READ_SYSTEM_REGISTER).then(|| read_system_register(instruction >> 5 & 0x7fff)).flatten();
        match value {
            Some(value) if target != ZERO_REGISTER => registers.x[target] = value,
            Some(_) => {}
            None if unsafe { exclusive_pairs::interpret(instruction, registers) } => {}
            None if instruction & CACHE_MAINTENANCE_MASK == CACHE_MAINTENANCE => {}
            None => super::fail(&format!("ARM64 instruction {instruction:#010x} at {} is not supported", crate::crash::describe(registers.pc as usize))),
        }
        registers.pc += 4;
    }
}

pub unsafe extern "C" fn system_call(registers: *mut Aarch64RegisterContext) {
    let registers = unsafe { &mut *registers };
    let arguments: [u64; 6] = registers.x[..6].try_into().unwrap();
    registers.x[0] = unsafe { raw_system_call(registers.x[SYSTEM_CALL_NUMBER], arguments) } as u64;
}
