use std::collections::HashMap;
use std::ffi::c_int;
use std::mem::MaybeUninit;

use super::register;

const BIONIC_MUTEX_SIZE: usize = 40;
const BIONIC_ATTRIBUTES_SIZE: usize = 56;

unsafe fn initialize_within<T>(target: *mut u8, bionic_size: usize, initialize: impl FnOnce(*mut T) -> c_int) -> c_int {
    let mut host = MaybeUninit::<T>::zeroed();
    let result = initialize(host.as_mut_ptr());
    if result == 0 {
        unsafe { std::ptr::copy_nonoverlapping(host.as_ptr().cast(), target, bionic_size.min(size_of::<T>())) };
    }
    result
}

unsafe extern "C" fn mutex_init(mutex: *mut u8, attributes: *const libc::pthread_mutexattr_t) -> c_int {
    unsafe { initialize_within(mutex, BIONIC_MUTEX_SIZE, |host| libc::pthread_mutex_init(host, attributes)) }
}

unsafe extern "C" fn attributes_init(attributes: *mut u8) -> c_int {
    unsafe { initialize_within(attributes, BIONIC_ATTRIBUTES_SIZE, |host| libc::pthread_attr_init(host)) }
}

pub unsafe extern "C" fn attributes_of(thread: libc::pthread_t, attributes: *mut u8) -> c_int {
    unsafe { initialize_within(attributes, BIONIC_ATTRIBUTES_SIZE, |host| libc::pthread_getattr_np(thread, host)) }
}

pub fn register(table: &mut HashMap<&'static str, usize>) {
    register!(table,
        "pthread_mutex_init" => mutex_init,
        "pthread_attr_init" => attributes_init,
        "pthread_getattr_np" => attributes_of,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thread_objects_stay_inside_androids_smaller_sizes_and_still_work() {
        let mut mutex = [0xa5u64; 6];
        assert_eq!(unsafe { mutex_init(mutex.as_mut_ptr().cast(), std::ptr::null()) }, 0);
        assert_eq!(mutex[5], 0xa5);
        let lock = mutex.as_mut_ptr().cast();
        assert_eq!(unsafe { (libc::pthread_mutex_lock(lock), libc::pthread_mutex_trylock(lock), libc::pthread_mutex_unlock(lock)) }, (0, libc::EBUSY, 0));

        let mut attributes = [0xa5u64; 8];
        assert_eq!(unsafe { attributes_of(libc::pthread_self(), attributes.as_mut_ptr().cast()) }, 0);
        assert_eq!(attributes[7], 0xa5);
        let (mut start, mut size) = (std::ptr::null_mut(), 0);
        unsafe { libc::pthread_attr_getstack(attributes.as_ptr().cast(), &mut start, &mut size) };
        let here = &raw const attributes as usize;
        assert!((start as usize..start as usize + size).contains(&here));
        unsafe { libc::pthread_attr_destroy(attributes.as_mut_ptr().cast()) };
    }
}
