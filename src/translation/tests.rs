use std::ffi::{CStr, c_char, c_int, c_long};
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use super::saved::tests::{Cache, map, runs_from_an_image};
use super::{compiler, history};
use crate::loader::{self, LoadedLibrary};

const LIBRARY_FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/translation/testdata/boundary.so");

fn library() -> &'static LoadedLibrary {
    static LIBRARY: OnceLock<LoadedLibrary> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        crate::crash::install();
        let library = loader::load(Path::new(LIBRARY_FILE), &crate::bionic::resolve).unwrap();
        library.run_constructors(|_, _| {});
        library
    })
}

fn function<T: Copy>(name: &str) -> T {
    let address = library().symbol(name).unwrap_or_else(|| panic!("the test library has no {name}"));
    assert_eq!(size_of::<T>(), size_of::<usize>());
    unsafe { std::mem::transmute_copy(&address) }
}

type TenIntegers = extern "C" fn(c_long, c_long, c_long, c_long, c_long, c_long, c_long, c_long, c_long, c_long) -> c_long;
type EightFloats = extern "C" fn(f64, f64, f64, f64, f64, f64, f64, f64) -> f64;

#[repr(C)]
#[derive(Debug, PartialEq)]
struct Pair {
    first: c_long,
    second: c_long,
}

#[test]
fn constructors_run_before_anything_else() {
    assert_eq!(function::<extern "C" fn() -> c_int>("constructor_result")(), 42);
}

#[test]
fn integers_reach_arm64_code_in_registers_and_on_the_stack() {
    let expected = (1..=10).map(|n| n * n * 1_000_000_007).sum::<c_long>();
    let [a, b, c, d, e, f, g, h, i, j] = std::array::from_fn(|n| (n as c_long + 1) * 1_000_000_007);
    assert_eq!(function::<TenIntegers>("weigh_integers")(a, b, c, d, e, f, g, h, i, j), expected);
}

#[test]
fn floats_reach_arm64_code_in_registers() {
    let sum = function::<EightFloats>("weigh_floats")(0.5, 1.5, 2.5, 3.5, 4.5, 5.5, 6.5, 7.5);
    assert_eq!(sum, (1..=8).map(|n| n as f64 * (n as f64 - 0.5)).sum::<f64>());
}

#[test]
fn mixed_arguments_and_paired_results_keep_their_places() {
    let mix: extern "C" fn(c_int, f32, c_long, f64, u8) -> f32 = function("mix");
    assert_eq!(mix(-3, 1.5, 1 << 20, 0.25, 200), -4.5 + 262_144.0 + 200.0);
    let interleave: extern "C" fn(c_long, f64, c_long, f64, c_long, f64, c_long, f64, c_long, f64, c_long, f64, c_long, f64, c_long, f64, c_long) -> f64 = function("interleave");
    assert_eq!(interleave(1, 1.5, 2, 2.5, 3, 3.5, 4, 4.5, 5, 5.5, 6, 6.5, 7, 7.5, 8, 8.5, 9), 1.5 + 5.0 + 10.5 + 18.0 + 27.5 + 39.0 + 52.5 + 68.0 + 9.0);
    let swap: extern "C" fn(c_long, c_long) -> Pair = function("swap");
    assert_eq!(swap(c_long::MIN, 9), Pair { first: 9, second: c_long::MIN });
}

#[test]
fn arm64_code_calls_back_into_native_code() {
    extern "C" fn weigh(a: c_long, b: c_long, c: c_long, d: c_long, e: c_long, f: c_long, g: c_long, h: c_long, i: c_long, j: c_long) -> c_long {
        [a, b, c, d, e, f, g, h, i, j].iter().zip(1..).map(|(value, weight)| value * weight).sum()
    }
    extern "C" fn blend(a: c_int, b: f64, c: c_int, d: f64) -> f64 {
        a as f64 * b + c as f64 * d
    }
    assert_eq!(function::<extern "C" fn(TenIntegers) -> c_long>("call_with_ten_integers")(weigh), 386);
    let call: extern "C" fn(extern "C" fn(c_int, f64, c_int, f64) -> f64, f64) -> f64 = function("call_with_floats");
    assert_eq!(call(blend, 2.0), 32.0);
}

#[test]
fn native_code_calls_arm64_callbacks_while_serving_arm64_code() {
    let sort: extern "C" fn(*mut c_int, usize) = function("sort_descending");
    let mut values: Vec<c_int> = (0..500).map(|n| n * 7919 % 1009).collect();
    let mut expected = values.clone();
    expected.sort_by(|a, b| b.cmp(a));
    sort(values.as_mut_ptr(), values.len());
    assert_eq!(values, expected);
}

#[test]
fn variadic_calls_and_lists_survive_the_boundary() {
    for name in ["format_directly", "format_through_list"] {
        let mut text = [0u8; 128];
        let format: extern "C" fn(*mut c_char, usize) -> c_int = function(name);
        let written = format(text.as_mut_ptr().cast(), text.len());
        let text = CStr::from_bytes_until_nul(&text).unwrap().to_str().unwrap();
        let start = if name == "format_directly" { "1 two 3.25 4 5 6 7 " } else { "two 3.25 4 5 6 7 8 " };
        assert_eq!(text, format!("{start}8.5 9 1099511627776 x"), "{name}");
        assert_eq!(written as usize, text.len());
    }
}

#[test]
fn each_thread_has_its_own_storage_and_result() {
    assert_eq!(function::<extern "C" fn() -> c_int>("threads_keep_their_own_storage")(), 1);
    assert_eq!(function::<extern "C" fn() -> c_long>("value_of_a_thread_that_exits_early")(), 100);
    let workers: Vec<_> = (0..8)
        .map(|_| std::thread::spawn(|| (0..50).all(|_| function::<extern "C" fn() -> c_int>("threads_keep_their_own_storage")() == 1)))
        .collect();
    assert!(workers.into_iter().all(|worker| worker.join().unwrap()));
}

#[test]
fn long_jumps_restore_the_frame_that_set_them() {
    assert_eq!(function::<extern "C" fn(c_int) -> c_int>("jumps_out_of_nested_calls")(23), 523);
}

#[test]
fn structures_and_system_calls_use_the_arm64_layout() {
    let path = std::env::temp_dir().join(format!("tetra-translation-{}", std::process::id()));
    std::fs::write(&path, [7u8; 12345]).unwrap();
    let text = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    let size = function::<extern "C" fn(*const c_char) -> c_long>("size_of_file")(text.as_ptr());
    std::fs::remove_file(&path).unwrap();
    assert_eq!(size, 12345);
    assert_eq!(function::<extern "C" fn() -> c_long>("raw_and_wrapped_thread_ids_agree")(), 1);
    assert_eq!(function::<extern "C" fn() -> u64>("waits_for_an_event")(), 0x1234_5678_90ab_cdef);
}

#[test]
fn processor_features_and_counters_look_like_arm64() {
    assert_eq!(function::<extern "C" fn() -> c_int>("has_atomics")(), 1);
    assert_eq!(function::<extern "C" fn() -> c_int>("counter_moves_forward")(), 1);
}

#[test]
fn vector_loops_and_jump_tables_compute_the_same_results() {
    let values: Vec<f32> = (0..37).map(|n| n as f32 * 0.5).collect();
    let sum: extern "C" fn(*const f32, c_int) -> f32 = function("sum_of_squares");
    assert_eq!(sum(values.as_ptr(), 37), values.iter().map(|v| v * v).sum::<f32>());
    let pick: extern "C" fn(c_int) -> c_int = function("pick");
    assert_eq!((0..8).map(pick).collect::<Vec<_>>(), [17, 73, -4, 1764, 128, 958, 8, 0]);
}

fn handle_signal(signal: c_int, handler: usize) {
    let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
    action.sa_sigaction = handler;
    unsafe { libc::sigaction(signal, &action, std::ptr::null_mut()) };
}

#[test]
fn a_native_signal_handler_written_in_arm64_code_does_not_disturb_what_it_interrupts() {
    let weigh: TenIntegers = function("weigh_integers");
    handle_signal(libc::SIGUSR2, library().symbol("pick").unwrap());
    let thread = unsafe { libc::pthread_self() } as usize;
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                unsafe { libc::pthread_kill(thread as libc::pthread_t, libc::SIGUSR2) };
                std::thread::sleep(std::time::Duration::from_micros(50));
            }
        });
        let steady = (0..200_000).all(|n| weigh(n, 1, 1, 1, 1, 1, 1, 1, 1, n) == 11 * n + 44);
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(steady);
    });
}

const SIGNALS_PER_HANDLER: u32 = 500;
const COUNT_CALLS: [u32; 5] = [0x1000_00a1, 0xb940_0022, 0x1100_0440, 0xb900_0020, 0xd65f_03c0];
const JUMPS_PER_CALL: u64 = 1000;
const JUMP_AWAY_UNTIL_DONE: [u32; 5] = [0xd100_0442, 0xb400_0042, 0xd61f_0020, 0xaa03_03e0, 0xd65f_03c0];
const COUNT_AND_JUMP_BACK: [u32; 2] = [0x9100_0463, 0xd61f_0000];

struct CallCounter(usize);

fn write_code<const LENGTH: usize>(address: usize, code: [u32; LENGTH]) {
    unsafe { *(address as *mut [u32; LENGTH]) = code };
}

fn with_new_and_with_saved_code(count: usize, write_more_code: impl Fn(&[usize]), exercise: impl Fn(&[CallCounter])) {
    let cache = Cache::new();
    let spacing = compiler::links().span() as usize;
    let offsets: Vec<_> = (0..count).map(|index| index * spacing).collect();
    for is_saved in [false, true] {
        let start = map(count * spacing);
        let addresses: Vec<_> = offsets.iter().map(|offset| start + offset).collect();
        addresses.iter().for_each(|&address| write_code(address, COUNT_CALLS));
        write_more_code(&addresses);
        cache.load(start, count * spacing, Duration::from_millis(100));
        exercise(&addresses.iter().copied().map(CallCounter).collect::<Vec<_>>());
        assert!(addresses.iter().all(|&address| runs_from_an_image(address) == is_saved));
        cache.wait_until_saved(&offsets);
    }
}

impl CallCounter {
    fn call(&self) -> u32 {
        unsafe { std::mem::transmute::<usize, extern "C" fn() -> u32>(self.0)() }
    }

    fn calls(&self) -> u32 {
        unsafe { AtomicU32::from_ptr((self.0 as *mut u32).add(COUNT_CALLS.len())) }.load(Ordering::Relaxed)
    }
}

fn write_jumps_between(away: usize, back: usize) {
    write_code(away, JUMP_AWAY_UNTIL_DONE);
    write_code(back, COUNT_AND_JUMP_BACK);
}

fn jump_between(away: usize, back: usize) -> u64 {
    unsafe { std::mem::transmute::<usize, extern "C" fn(usize, usize, u64, u64) -> u64>(away)(away, back, JUMPS_PER_CALL + 1, 0) }
}

fn work_interrupted_by(handlers: &[CallCounter], signal: c_int, mut work: impl FnMut()) {
    let thread = unsafe { libc::pthread_self() } as usize;
    std::thread::scope(|scope| {
        let sender = scope.spawn(|| {
            for round in 1..=SIGNALS_PER_HANDLER {
                for handler in handlers {
                    handle_signal(signal, handler.0);
                    unsafe { libc::pthread_kill(thread as libc::pthread_t, signal) };
                    while handler.calls() < round {
                        std::thread::yield_now();
                    }
                }
            }
        });
        while !sender.is_finished() {
            work();
        }
    });
    assert!(handlers.iter().all(|handler| handler.calls() == SIGNALS_PER_HANDLER));
}

#[test]
fn signal_handlers_written_in_arm64_code_run_while_their_thread_resolves_addresses() {
    with_new_and_with_saved_code(24, |_| {}, |counters| {
        let (handlers, called) = counters.split_at(8);
        let mut round = 0;
        work_interrupted_by(handlers, libc::SIGUSR1, || {
            round += 1;
            assert!(called.iter().all(|counter| counter.call() == round));
        });
    });
}

#[test]
fn signal_handlers_written_in_arm64_code_run_while_their_thread_follows_links() {
    with_new_and_with_saved_code(10, |addresses| write_jumps_between(addresses[8], addresses[9]), |counters| {
        let (handlers, [away, back]) = counters.split_at(8) else { unreachable!() };
        work_interrupted_by(handlers, libc::SIGURG, || assert_eq!(jump_between(away.0, back.0), JUMPS_PER_CALL));
    });
}

const COUNT_BEFORE_AND_AFTER_USING_THE_STACK: [u32; 13] = [
    0x1000_01a1, 0xb940_0022, 0x1100_0442, 0xb900_0022, 0xf81f_0fe1, 0xd29f_ffe3, 0xd100_0463, 0xb5ff_ffe3, 0xf841_07e1, 0xb940_0422, 0x1100_0442, 0xb900_0422,
    0xd65f_03c0,
];

#[test]
fn signal_handlers_written_in_arm64_code_keep_their_stack_when_another_interrupts_them() {
    let write_more_code = |addresses: &[usize]| {
        addresses[..2].iter().for_each(|&handler| write_code(handler, COUNT_BEFORE_AND_AFTER_USING_THE_STACK));
        write_jumps_between(addresses[2], addresses[3]);
    };
    with_new_and_with_saved_code(4, write_more_code, |counters| handlers_interrupting_each_other([0, 1, 2, 3].map(|index| counters[index].0)));
}

fn handlers_interrupting_each_other([first, second, away, back]: [usize; 4]) {
    const ROUNDS: u32 = 200;
    let install = |signal: c_int, handler: usize| {
        handle_signal(signal, handler);
        [0, 1].map(|index| unsafe { AtomicU32::from_ptr((handler as *mut u32).add(COUNT_BEFORE_AND_AFTER_USING_THE_STACK.len() + index)) })
    };
    let [first_started, first_finished] = install(libc::SIGPROF, first);
    let [_, second_finished] = install(libc::SIGVTALRM, second);
    let finished = || [first_finished, second_finished].map(|count| count.load(Ordering::Relaxed));
    let thread = unsafe { libc::pthread_self() } as usize;
    std::thread::scope(|scope| {
        let sender = scope.spawn(|| {
            for round in 1..=ROUNDS {
                unsafe { libc::pthread_kill(thread as libc::pthread_t, libc::SIGPROF) };
                while first_started.load(Ordering::Relaxed) < round {
                    std::hint::spin_loop();
                }
                unsafe { libc::pthread_kill(thread as libc::pthread_t, libc::SIGVTALRM) };
                while finished().iter().sum::<u32>() < 2 * round {
                    std::thread::yield_now();
                }
            }
        });
        while !sender.is_finished() {
            assert_eq!(jump_between(away, back), JUMPS_PER_CALL);
        }
    });
    assert_eq!(finished(), [ROUNDS; 2]);
}

fn function_at<T: Copy>(address: usize) -> T {
    assert_eq!(size_of::<T>(), size_of::<usize>());
    unsafe { std::mem::transmute_copy(&address) }
}

fn with_new_and_with_saved_copies_of_the_library(exercise: impl Fn(&dyn Fn(&str) -> usize)) {
    let library = library();
    let code = library.executable_segment().unwrap();
    let data = library.data_segments();
    let end = data.iter().map(|segment| segment.as_ptr_range().end as usize).max().unwrap();
    let file = std::fs::read(LIBRARY_FILE).unwrap();
    let cache = Cache::new();
    for is_saved in [false, true] {
        let copy = map(end - library.base);
        let in_copy = |address: usize| address - library.base + copy;
        let start = in_copy(code.as_ptr() as usize);
        unsafe {
            file.as_ptr().copy_to(copy as *mut u8, file.len());
            code.as_ptr().copy_to(start as *mut u8, code.len());
            data.iter().for_each(|segment| segment.as_ptr().copy_to(in_copy(segment.as_ptr() as usize) as *mut usize, segment.len()));
        }
        cache.load(start, code.len(), Duration::from_millis(100));
        let address = |name: &str| in_copy(library.symbol(name).unwrap_or_else(|| panic!("the test library has no {name}")));
        exercise(&address);
        let checked = address("registers_lost_by_calling");
        assert_eq!(runs_from_an_image(checked), is_saved);
        cache.wait_until_saved(&[checked - start]);
    }
}

type RegistersLostByCalling = extern "C" fn(called: usize, times: c_long, only_those_every_call_keeps: c_int) -> c_int;

const CALLS: c_long = 200;

#[unsafe(naked)]
extern "C" fn changes_every_register_that_native_calls_may_change() {
    std::arch::naked_asm!(
        "mov rax, -1", "mov rcx, -1", "mov rdx, -1", "mov rsi, -1", "mov rdi, -1", "mov r8, -1", "mov r9, -1", "mov r10, -1", "mov r11, -1",
        "pcmpeqd xmm0, xmm0", "pcmpeqd xmm1, xmm1", "pcmpeqd xmm2, xmm2", "pcmpeqd xmm3, xmm3", "pcmpeqd xmm4, xmm4", "pcmpeqd xmm5, xmm5", "pcmpeqd xmm6, xmm6", "pcmpeqd xmm7, xmm7",
        "pcmpeqd xmm8, xmm8", "pcmpeqd xmm9, xmm9", "pcmpeqd xmm10, xmm10", "pcmpeqd xmm11, xmm11", "pcmpeqd xmm12, xmm12", "pcmpeqd xmm13, xmm13", "pcmpeqd xmm14, xmm14", "pcmpeqd xmm15, xmm15",
        "ret",
    )
}

fn assert_no_register_is_lost(address: &dyn Fn(&str) -> usize) {
    let registers_lost: RegistersLostByCalling = function_at(address("registers_lost_by_calling"));
    for called in ["does_nothing", "reads_the_counter", "asks_the_kernel"] {
        assert_eq!(registers_lost(address(called), CALLS, 0), 0, "{called}");
    }
    let native = changes_every_register_that_native_calls_may_change as *const () as usize;
    for called in [address("jumps_back_after_changing_every_register"), native] {
        assert_eq!(registers_lost(called, CALLS, 1), 0);
    }
}

#[test]
fn arm64_registers_keep_their_values_across_calls_jumps_and_the_kernel() {
    with_new_and_with_saved_copies_of_the_library(assert_no_register_is_lost);
}

#[test]
fn arm64_registers_keep_their_values_when_handlers_interrupt_them_and_each_other() {
    const ROUNDS: c_int = 2000;
    with_new_and_with_saved_copies_of_the_library(|address| {
        let report = |name: &str| function_at::<extern "C" fn() -> c_int>(address(name))();
        let thread = unsafe { libc::pthread_self() } as usize;
        handle_signal(libc::SIGIO, address("first_handler"));
        handle_signal(libc::SIGPWR, address("second_handler"));
        std::thread::scope(|scope| {
            let senders = [(libc::SIGIO, address("times_first_handler_ran")), (libc::SIGPWR, address("times_second_handler_ran"))].map(|(signal, times_run)| {
                scope.spawn(move || {
                    for round in 1..=ROUNDS {
                        unsafe { libc::pthread_kill(thread as libc::pthread_t, signal) };
                        while function_at::<extern "C" fn() -> c_int>(times_run)() < round {
                            std::hint::spin_loop();
                        }
                    }
                })
            });
            while !senders.iter().all(|sender| sender.is_finished()) {
                assert_no_register_is_lost(address);
            }
        });
        assert_eq!(report("values_lost_inside_handlers"), 0);
        assert_eq!(report("most_handlers_running_at_once"), 2);
    });
}

#[unsafe(naked)]
extern "C" fn native_registers_lost_by_calling(function: usize) -> u64 {
    std::arch::naked_asm!(
        "push rbp", "push rbx", "push r12", "push r13", "push r14", "push r15", "sub rsp, 8",
        "mov rbp, 1", "mov rbx, 2", "mov r12, 3", "mov r13, 4", "mov r14, 5", "mov r15, 6",
        "call rdi",
        "xor rbp, 1", "xor rbx, 2", "xor r12, 3", "xor r13, 4", "xor r14, 5", "xor r15, 6",
        "mov rax, rbp", "or rax, rbx", "or rax, r12", "or rax, r13", "or rax, r14", "or rax, r15",
        "add rsp, 8", "pop r15", "pop r14", "pop r13", "pop r12", "pop rbx", "pop rbp",
        "ret",
    )
}

#[test]
fn native_registers_keep_their_values_when_native_code_calls_arm64_code() {
    with_new_and_with_saved_copies_of_the_library(|address| {
        for called in ["does_nothing", "asks_the_kernel", "jumps_back_after_changing_every_register", "first_handler"] {
            assert_eq!(native_registers_lost_by_calling(address(called)), 0, "{called}");
        }
        assert_no_register_is_lost(address);
    });
}

#[test]
fn what_an_earlier_launch_remembered_is_not_written_again() {
    let list = std::env::temp_dir().join(format!("tetra-remembered-{}", std::process::id()));
    let launch = |needed: &[u64]| {
        let start = [0u32; 16].to_vec().leak().as_ptr() as u64;
        let recalled: Vec<_> = history::recall(&list, start..start + 64).iter().map(|address| address - start).collect();
        needed.iter().for_each(|offset| history::remember(start + offset));
        recalled
    };
    assert_eq!(launch(&[0, 8, 8]), [0; 0]);
    assert_eq!(launch(&[8, 0, 12]), [0, 8]);
    assert_eq!(launch(&[12, 8, 0]), [0, 8, 12]);
    let written = std::fs::read(&list).unwrap();
    std::fs::remove_file(list).unwrap();
    assert_eq!(written, [0u32, 8, 12].map(u32::to_le_bytes).concat());
}

#[test]
fn exclusive_pairs_are_atomic_across_threads() {
    #[repr(align(16))]
    struct Words([u64; 2]);
    let mut shared = Words([0, u64::MAX]);
    let (address, add) = (&raw mut shared as usize, function::<extern "C" fn(usize, c_int)>("add_repeatedly"));
    std::thread::scope(|scope| {
        (0..4).for_each(|_| {
            scope.spawn(move || add(address, 10_000));
        })
    });
    assert_eq!(shared.0, [120_000, u64::MAX - 120_000]);
    let mut halves = 0x1111_1111_2222_2222u64;
    assert_eq!(function::<extern "C" fn(*mut u64) -> c_long>("add_to_half_words")(&mut halves), 1);
    assert_eq!(halves, 0x2222_2222_1111_1111);
}

#[test]
fn code_without_unwind_entries_continues_across_regions() {
    let count: extern "C" fn(c_long) -> c_long = function("runs_past_a_region_without_unwind_entries");
    assert_eq!(count(5), 1005);
}

#[test]
fn calls_from_the_very_top_of_a_small_stack_reach_native_code() {
    extern "C" fn add(a: c_long, b: c_long) -> c_long {
        a + b
    }
    const PAGE: usize = 4096;
    let stack = unsafe { libc::mmap(std::ptr::null_mut(), 2 * PAGE, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANONYMOUS, -1, 0) };
    assert_eq!(unsafe { libc::mprotect(stack.byte_add(PAGE), PAGE, libc::PROT_NONE) }, 0);
    let call: extern "C" fn(extern "C" fn(c_long, c_long) -> c_long, *mut libc::c_void) -> c_long = function("call_on_stack");
    assert_eq!(call(add, unsafe { stack.byte_add(PAGE) }), 42);
    unsafe { libc::munmap(stack, 2 * PAGE) };
}
