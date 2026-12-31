use std::ffi::c_long;

use super::{GuestStat, epoll_ctl, fstat, fstatat, host_open_flags};
use crate::log;

const EPOLL_CTL: u64 = 21;
const OPENAT: u64 = 56;
const NEWFSTATAT: u64 = 79;
const FSTAT: u64 = 80;

const GUEST_TO_HOST: &[(u64, c_long)] = &[
    (17, libc::SYS_getcwd),
    (19, libc::SYS_eventfd2),
    (20, libc::SYS_epoll_create1),
    (23, libc::SYS_dup),
    (24, libc::SYS_dup3),
    (26, libc::SYS_inotify_init1),
    (27, libc::SYS_inotify_add_watch),
    (28, libc::SYS_inotify_rm_watch),
    (29, libc::SYS_ioctl),
    (32, libc::SYS_flock),
    (34, libc::SYS_mkdirat),
    (35, libc::SYS_unlinkat),
    (43, libc::SYS_statfs),
    (44, libc::SYS_fstatfs),
    (46, libc::SYS_ftruncate),
    (47, libc::SYS_fallocate),
    (48, libc::SYS_faccessat),
    (49, libc::SYS_chdir),
    (52, libc::SYS_fchmod),
    (55, libc::SYS_fchown),
    (57, libc::SYS_close),
    (59, libc::SYS_pipe2),
    (61, libc::SYS_getdents64),
    (62, libc::SYS_lseek),
    (63, libc::SYS_read),
    (64, libc::SYS_write),
    (65, libc::SYS_readv),
    (66, libc::SYS_writev),
    (67, libc::SYS_pread64),
    (68, libc::SYS_pwrite64),
    (71, libc::SYS_sendfile),
    (73, libc::SYS_ppoll),
    (78, libc::SYS_readlinkat),
    (82, libc::SYS_fsync),
    (83, libc::SYS_fdatasync),
    (85, libc::SYS_timerfd_create),
    (86, libc::SYS_timerfd_settime),
    (87, libc::SYS_timerfd_gettime),
    (93, libc::SYS_exit),
    (94, libc::SYS_exit_group),
    (96, libc::SYS_set_tid_address),
    (98, libc::SYS_futex),
    (101, libc::SYS_nanosleep),
    (113, libc::SYS_clock_gettime),
    (114, libc::SYS_clock_getres),
    (115, libc::SYS_clock_nanosleep),
    (117, libc::SYS_ptrace),
    (118, libc::SYS_sched_setparam),
    (119, libc::SYS_sched_setscheduler),
    (120, libc::SYS_sched_getscheduler),
    (121, libc::SYS_sched_getparam),
    (122, libc::SYS_sched_setaffinity),
    (123, libc::SYS_sched_getaffinity),
    (124, libc::SYS_sched_yield),
    (129, libc::SYS_kill),
    (130, libc::SYS_tkill),
    (131, libc::SYS_tgkill),
    (140, libc::SYS_setpriority),
    (141, libc::SYS_getpriority),
    (163, libc::SYS_getrlimit),
    (165, libc::SYS_getrusage),
    (167, libc::SYS_prctl),
    (168, libc::SYS_getcpu),
    (169, libc::SYS_gettimeofday),
    (172, libc::SYS_getpid),
    (173, libc::SYS_getppid),
    (174, libc::SYS_getuid),
    (175, libc::SYS_geteuid),
    (176, libc::SYS_getgid),
    (177, libc::SYS_getegid),
    (178, libc::SYS_gettid),
    (179, libc::SYS_sysinfo),
    (198, libc::SYS_socket),
    (199, libc::SYS_socketpair),
    (200, libc::SYS_bind),
    (201, libc::SYS_listen),
    (203, libc::SYS_connect),
    (204, libc::SYS_getsockname),
    (205, libc::SYS_getpeername),
    (206, libc::SYS_sendto),
    (207, libc::SYS_recvfrom),
    (208, libc::SYS_setsockopt),
    (209, libc::SYS_getsockopt),
    (210, libc::SYS_shutdown),
    (211, libc::SYS_sendmsg),
    (212, libc::SYS_recvmsg),
    (214, libc::SYS_brk),
    (215, libc::SYS_munmap),
    (216, libc::SYS_mremap),
    (222, libc::SYS_mmap),
    (226, libc::SYS_mprotect),
    (227, libc::SYS_msync),
    (232, libc::SYS_mincore),
    (233, libc::SYS_madvise),
    (242, libc::SYS_accept4),
    (243, libc::SYS_recvmmsg),
    (261, libc::SYS_prlimit64),
    (269, libc::SYS_sendmmsg),
    (270, libc::SYS_process_vm_readv),
    (278, libc::SYS_getrandom),
    (279, libc::SYS_memfd_create),
    (283, libc::SYS_membarrier),
    (291, libc::SYS_statx),
    (434, libc::SYS_pidfd_open),
];

fn or_error(status: i32) -> c_long {
    if status < 0 { -(unsafe { *libc::__errno_location() }) as c_long } else { status as c_long }
}

unsafe fn host_system_call(number: c_long, [a, b, c, d, e, f]: [u64; 6]) -> c_long {
    let result: c_long;
    unsafe {
        std::arch::asm!(
            "syscall",
            inlateout("rax") number => result,
            in("rdi") a, in("rsi") b, in("rdx") c, in("r10") d, in("r8") e, in("r9") f,
            lateout("rcx") _, lateout("r11") _,
            options(nostack),
        );
    }
    result
}

pub unsafe fn raw_system_call(number: u64, mut arguments: [u64; 6]) -> c_long {
    let [a, b, c, d, ..] = arguments;
    unsafe {
        match number {
            EPOLL_CTL => return or_error(epoll_ctl(a as i32, b as i32, c as i32, d as *const _)),
            NEWFSTATAT => return or_error(fstatat(a as i32, b as *const _, c as *mut GuestStat, d as i32)),
            FSTAT => return or_error(fstat(a as i32, b as *mut GuestStat)),
            OPENAT => {
                arguments[2] = host_open_flags(c as i32) as u64;
                return host_system_call(libc::SYS_openat, arguments);
            }
            _ => {}
        }
        match GUEST_TO_HOST.iter().find(|(guest, _)| *guest == number) {
            Some(&(_, host)) => host_system_call(host, arguments),
            None => {
                log!("translation: ARM64 system call {number} is not mapped");
                -libc::ENOSYS as c_long
            }
        }
    }
}
