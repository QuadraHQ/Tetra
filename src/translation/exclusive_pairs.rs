use std::arch::asm;
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

use microlift::arch::aarch64::context::Aarch64RegisterContext;

const PAIR: u32 = 0x8820_0000;
const PAIR_MASK: u32 = 0xbfa0_0000;
const LOADS: u32 = 1 << 22;
const HOLDS_DOUBLE_WORDS: u32 = 1 << 30;
const STACK_POINTER_OR_ZERO: usize = 31;
const STORED: u64 = 0;
const LOST: u64 = 1;

thread_local! {
    static HIGH_HALF: Cell<u64> = const { Cell::new(0) };
}

struct Pair {
    first: usize,
    second: usize,
    status: usize,
    address: u64,
    size: u64,
    loads: bool,
}

impl Pair {
    fn decode(instruction: u32, registers: &Aarch64RegisterContext) -> Option<Pair> {
        let field = |shift: u32| (instruction >> shift & 31) as usize;
        let base = field(5);
        (instruction & PAIR_MASK == PAIR).then(|| Pair {
            first: field(0),
            second: field(10),
            status: field(16),
            address: if base == STACK_POINTER_OR_ZERO { registers.sp } else { registers.x[base] },
            size: if instruction & HOLDS_DOUBLE_WORDS == 0 { 8 } else { 16 },
            loads: instruction & LOADS != 0,
        })
    }

    unsafe fn exchange(&self, expected: [u64; 2], replacement: [u64; 2]) -> [u64; 2] {
        if self.size == 8 {
            let memory = unsafe { AtomicU64::from_ptr(self.address as *mut u64) };
            let found = memory.compare_exchange(join(expected), join(replacement), Ordering::SeqCst, Ordering::SeqCst);
            let (Ok(found) | Err(found)) = found;
            return [found & u32::MAX as u64, found >> 32];
        }
        let ([replacement_low, replacement_high], [mut low, mut high]) = (replacement, expected);
        unsafe {
            asm!(
                "xchg rbx, {replacement}",
                "lock cmpxchg16b [{address}]",
                "mov rbx, {replacement}",
                replacement = inout(reg) replacement_low => _,
                address = in(reg) self.address,
                in("rcx") replacement_high,
                inout("rax") low,
                inout("rdx") high,
                options(nostack),
            )
        };
        [low, high]
    }

    unsafe fn load(&self, registers: &mut Aarch64RegisterContext) {
        let found = unsafe { self.exchange([0; 2], [0; 2]) };
        registers.exclusive_address = self.address;
        registers.exclusive_size = self.size;
        registers.exclusive_value = found[0];
        HIGH_HALF.set(found[1]);
        write(registers, self.first, found[0]);
        write(registers, self.second, found[1]);
    }

    unsafe fn store(&self, registers: &mut Aarch64RegisterContext) {
        let reserved = registers.exclusive_address == self.address && registers.exclusive_size == self.size;
        let expected = [registers.exclusive_value, HIGH_HALF.get()];
        let replacement = [read(registers, self.first), read(registers, self.second)];
        registers.exclusive_size = 0;
        let stored = reserved && unsafe { self.exchange(expected, replacement) } == expected;
        write(registers, self.status, if stored { STORED } else { LOST });
    }
}

fn join([low, high]: [u64; 2]) -> u64 {
    low & u32::MAX as u64 | high << 32
}

fn read(registers: &Aarch64RegisterContext, register: usize) -> u64 {
    registers.x.get(register).copied().unwrap_or(0)
}

fn write(registers: &mut Aarch64RegisterContext, register: usize, value: u64) {
    if let Some(slot) = registers.x.get_mut(register) {
        *slot = value;
    }
}

pub unsafe fn interpret(instruction: u32, registers: &mut Aarch64RegisterContext) -> bool {
    let Some(pair) = Pair::decode(instruction, registers) else { return false };
    unsafe { if pair.loads { pair.load(registers) } else { pair.store(registers) } };
    true
}
