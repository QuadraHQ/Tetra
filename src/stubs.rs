use std::sync::Mutex;

use crate::arch::{self, THUNK_SIZE};

const CHUNK: usize = 1 << 20;

struct Pool {
    cursor: usize,
    end: usize,
}

static POOL: Mutex<Pool> = Mutex::new(Pool { cursor: 0, end: 0 });

pub fn thunk(handler: usize, arg: usize) -> usize {
    let mut pool = POOL.lock().unwrap();
    if pool.cursor + THUNK_SIZE > pool.end {
        let mem = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                CHUNK,
                libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        assert!(mem != libc::MAP_FAILED, "mapping thunk memory");
        pool.cursor = mem as usize;
        pool.end = pool.cursor + CHUNK;
    }
    let at = pool.cursor;
    pool.cursor += THUNK_SIZE;
    let code = arch::thunk_code(handler, arg);
    unsafe {
        std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, THUNK_SIZE);
        arch::publish_code(at, THUNK_SIZE);
    }
    at
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_thunk_calls_its_handler_with_its_argument() {
        extern "C" fn double(value: usize) -> usize {
            value * 2
        }
        for value in [21, 1 << 40] {
            let thunk: extern "C" fn(usize) -> usize = unsafe { std::mem::transmute(super::thunk(double as *const () as usize, value)) };
            assert_eq!(thunk(7), value * 2);
        }
    }
}
