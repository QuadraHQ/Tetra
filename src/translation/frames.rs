use std::arch::global_asm;

pub const REGISTER_INTEGERS: usize = 6;
pub const VECTORS: usize = 8;
pub const COPIED_STACK_WORDS: usize = 64;

pub type Vector = [u64; 2];

#[repr(C, align(16))]
pub struct CallToHost {
    pub integers: [u64; REGISTER_INTEGERS],
    pub target: u64,
    pub stack: *const u64,
    pub overflow: [u64; 2],
    pub results: [u64; 2],
    pub vectors: [Vector; VECTORS],
}

#[repr(C, align(16))]
pub struct CallFromHost {
    pub integers: [u64; REGISTER_INTEGERS],
    pub target: u64,
    pub stack: *const u64,
    pub vectors: [Vector; VECTORS],
}

unsafe extern "C" {
    pub fn tetra_call_host(call: *mut CallToHost);
    fn tetra_enter_guest();
    fn tetra_copy_guest_stack();
    fn tetra_guest_stack_copied();
}

pub fn guest_entry() -> usize {
    tetra_enter_guest as *const () as usize
}

pub fn after_reading_past_the_stack(program_counter: usize) -> Option<usize> {
    (program_counter == tetra_copy_guest_stack as *const () as usize).then_some(tetra_guest_stack_copied as *const () as usize)
}

global_asm!(
    ".pushsection .text.tetra_translation_frames, \"ax\", @progbits",
    ".globl tetra_call_host, tetra_enter_guest, tetra_copy_guest_stack, tetra_guest_stack_copied",
    ".hidden tetra_call_host, tetra_enter_guest, tetra_copy_guest_stack, tetra_guest_stack_copied",
    ".balign 16",
    "tetra_call_host:",
    "push rbp",
    "mov rbp, rsp",
    "push rbx",
    "sub rsp, 8 * {stack_words} + 8",
    "mov rbx, rdi",
    "mov rsi, [rbx + {stack}]",
    "mov rdi, rsp",
    "mov ecx, {stack_words}",
    "tetra_copy_guest_stack:",
    "rep movsq",
    "tetra_guest_stack_copied:",
    "push qword ptr [rbx + {overflow} + 8]",
    "push qword ptr [rbx + {overflow}]",
    "movaps xmm0, [rbx + {to_vectors}]",
    "movaps xmm1, [rbx + {to_vectors} + 16]",
    "movaps xmm2, [rbx + {to_vectors} + 32]",
    "movaps xmm3, [rbx + {to_vectors} + 48]",
    "movaps xmm4, [rbx + {to_vectors} + 64]",
    "movaps xmm5, [rbx + {to_vectors} + 80]",
    "movaps xmm6, [rbx + {to_vectors} + 96]",
    "movaps xmm7, [rbx + {to_vectors} + 112]",
    "mov rdi, [rbx]",
    "mov rsi, [rbx + 8]",
    "mov rdx, [rbx + 16]",
    "mov rcx, [rbx + 24]",
    "mov r8, [rbx + 32]",
    "mov r9, [rbx + 40]",
    "mov eax, {vectors}",
    "call qword ptr [rbx + {to_target}]",
    "mov [rbx + {results}], rax",
    "mov [rbx + {results} + 8], rdx",
    "movaps [rbx + {to_vectors}], xmm0",
    "movaps [rbx + {to_vectors} + 16], xmm1",
    "mov rbx, [rbp - 8]",
    "leave",
    "ret",
    ".balign 16",
    "tetra_enter_guest:",
    "push rbp",
    "mov rbp, rsp",
    "sub rsp, {from_size}",
    "mov [rsp], rdi",
    "mov [rsp + 8], rsi",
    "mov [rsp + 16], rdx",
    "mov [rsp + 24], rcx",
    "mov [rsp + 32], r8",
    "mov [rsp + 40], r9",
    "mov [rsp + {from_target}], r11",
    "lea rax, [rbp + 16]",
    "mov [rsp + {from_stack}], rax",
    "movaps [rsp + {from_vectors}], xmm0",
    "movaps [rsp + {from_vectors} + 16], xmm1",
    "movaps [rsp + {from_vectors} + 32], xmm2",
    "movaps [rsp + {from_vectors} + 48], xmm3",
    "movaps [rsp + {from_vectors} + 64], xmm4",
    "movaps [rsp + {from_vectors} + 80], xmm5",
    "movaps [rsp + {from_vectors} + 96], xmm6",
    "movaps [rsp + {from_vectors} + 112], xmm7",
    "mov rdi, rsp",
    "call {serve}",
    "mov rax, [rsp]",
    "mov rdx, [rsp + 8]",
    "movaps xmm0, [rsp + {from_vectors}]",
    "movaps xmm1, [rsp + {from_vectors} + 16]",
    "leave",
    "ret",
    ".popsection",
    stack_words = const COPIED_STACK_WORDS,
    vectors = const VECTORS,
    stack = const std::mem::offset_of!(CallToHost, stack),
    overflow = const std::mem::offset_of!(CallToHost, overflow),
    results = const std::mem::offset_of!(CallToHost, results),
    to_target = const std::mem::offset_of!(CallToHost, target),
    to_vectors = const std::mem::offset_of!(CallToHost, vectors),
    from_size = const size_of::<CallFromHost>(),
    from_target = const std::mem::offset_of!(CallFromHost, target),
    from_stack = const std::mem::offset_of!(CallFromHost, stack),
    from_vectors = const std::mem::offset_of!(CallFromHost, vectors),
    serve = sym super::thread::serve_call_from_host,
);
