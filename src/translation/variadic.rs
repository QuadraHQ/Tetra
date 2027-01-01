use super::frames::{COPIED_STACK_WORDS, REGISTER_INTEGERS, VECTORS, Vector};

const GUEST_INTEGERS: usize = 8;
const GUEST_INTEGERS_ON_HOST_STACK: usize = GUEST_INTEGERS - REGISTER_INTEGERS;
const INTEGER_AREA: usize = REGISTER_INTEGERS * 8;
const REGISTER_AREA: usize = INTEGER_AREA + VECTORS * 16;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GuestList {
    pub stack: *const u64,
    pub integers_end: *const u8,
    pub vectors_end: *const u8,
    pub integers_offset: i32,
    pub vectors_offset: i32,
}

#[repr(C)]
struct HostListHeader {
    integers_offset: u32,
    vectors_offset: u32,
    overflow: *const u64,
    registers: *const u8,
}

#[repr(C, align(16))]
pub struct HostList {
    header: HostListHeader,
    integers: [u64; REGISTER_INTEGERS],
    vectors: [Vector; VECTORS],
    overflow: [u64; GUEST_INTEGERS_ON_HOST_STACK + COPIED_STACK_WORDS],
}

unsafe fn remaining<T: Copy>(end: *const u8, offset: i32) -> &'static [T] {
    let bytes = offset.min(0).unsigned_abs() as usize;
    if bytes == 0 {
        return &[];
    }
    unsafe { std::slice::from_raw_parts(end.sub(bytes).cast(), bytes / size_of::<T>()) }
}

impl HostList {
    pub unsafe fn from_guest(guest: &GuestList) -> Box<HostList> {
        let integers = unsafe { remaining::<u64>(guest.integers_end, guest.integers_offset) };
        let vectors = unsafe { remaining::<Vector>(guest.vectors_end, guest.vectors_offset) };
        let (in_registers, spilled) = integers.split_at(integers.len().min(REGISTER_INTEGERS));
        let stack = unsafe { std::slice::from_raw_parts(guest.stack, COPIED_STACK_WORDS) };
        let mut list = Box::new(HostList {
            header: HostListHeader {
                integers_offset: (INTEGER_AREA - in_registers.len() * 8) as u32,
                vectors_offset: (REGISTER_AREA - vectors.len() * 16) as u32,
                overflow: std::ptr::null(),
                registers: std::ptr::null(),
            },
            integers: [0; REGISTER_INTEGERS],
            vectors: [[0; 2]; VECTORS],
            overflow: [0; GUEST_INTEGERS_ON_HOST_STACK + COPIED_STACK_WORDS],
        });
        list.integers[REGISTER_INTEGERS - in_registers.len()..].copy_from_slice(in_registers);
        list.vectors[VECTORS - vectors.len()..].copy_from_slice(vectors);
        list.overflow[..spilled.len()].copy_from_slice(spilled);
        list.overflow[spilled.len()..spilled.len() + stack.len()].copy_from_slice(stack);
        list.header.overflow = list.overflow.as_ptr();
        list.header.registers = list.integers.as_ptr().cast();
        list
    }

    pub fn as_argument(&self) -> u64 {
        &raw const self.header as u64
    }
}
