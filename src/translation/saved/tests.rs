use std::os::unix::fs::MetadataExt;
use std::sync::atomic::{AtomicUsize, Ordering};

use microlift::image::file::View;

use super::*;
use crate::translation::{add_library_saved_in, code, compiler};

const RETURN: u32 = 0xd65f_03c0;
const OWN_ADDRESS: [u32; 2] = [0x1000_0000, RETURN];
const FUNCTION_SPACING: usize = 1 << 12;
const LIBRARY_SIZE: usize = 32 * FUNCTION_SPACING;

const fn returns(value: u16) -> [u32; 2] {
    [0xd280_0000 | (value as u32) << 5, RETURN]
}

pub struct Cache(PathBuf);

impl Cache {
    pub fn new() -> Cache {
        static CREATED: AtomicUsize = AtomicUsize::new(0);
        let directory = std::env::temp_dir().join(format!("tetra-saved-{}-{}", std::process::id(), CREATED.fetch_add(1, Ordering::Relaxed)));
        Cache(directory)
    }

    pub fn load(&self, start: usize, size: usize, first_save_after: Duration) {
        crate::crash::install();
        add_library_saved_in(&self.0, start..start + size, None, first_save_after);
    }

    fn launch(&self, functions: &[[u32; 2]]) -> Library {
        self.launch_saving_after(functions, Duration::ZERO)
    }

    fn launch_saving_after(&self, functions: &[[u32; 2]], first_save_after: Duration) -> Library {
        let start = map(LIBRARY_SIZE);
        for (index, function) in functions.iter().enumerate() {
            unsafe { *((start + index * FUNCTION_SPACING) as *mut [u32; 2]) = *function };
        }
        self.load(start, LIBRARY_SIZE, first_save_after);
        Library(start)
    }

    fn images(&self) -> Vec<PathBuf> {
        let entries = |directory: PathBuf| fs::read_dir(directory).into_iter().flatten().flatten().map(|entry| entry.path());
        let mut images: Vec<_> = entries(self.0.clone()).flat_map(|version| entries(version.join("code"))).collect();
        images.sort();
        images
    }

    fn holds(&self, offset: usize) -> bool {
        let address = code::slide(0).wrapping_neg() + offset as u64;
        self.images().iter().filter_map(|image| fs::read(image).ok()).any(|image| View::parse(&image).is_ok_and(|image| image.lookup(address).is_some()))
    }

    pub fn wait_until_saved(&self, offsets: &[usize]) {
        wait_until(|| offsets.iter().all(|&offset| self.holds(offset)));
    }

    fn wait_for_images(&self, count: usize) -> Vec<PathBuf> {
        wait_until(|| self.images().len() >= count);
        self.images()
    }
}

impl Drop for Cache {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn wait_until(mut done: impl FnMut() -> bool) {
    let give_up = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < give_up, "compiled code was not saved in time");
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub fn map(size: usize) -> usize {
    let flags = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE;
    let start = unsafe { libc::mmap(std::ptr::null_mut(), size, libc::PROT_READ | libc::PROT_WRITE, flags, -1, 0) };
    assert_ne!(start, libc::MAP_FAILED);
    start as usize
}

pub fn runs_from_an_image(address: usize) -> bool {
    let compiled = compiler::shared().translation(address as u64).unwrap().link_target as usize;
    let maps = fs::read_to_string("/proc/self/maps").unwrap();
    let mapping = maps.lines().find(|line| {
        let (start, end) = line.split_once(' ').unwrap().0.split_once('-').unwrap();
        (usize::from_str_radix(start, 16).unwrap()..usize::from_str_radix(end, 16).unwrap()).contains(&compiled)
    });
    mapping.unwrap().contains("/tetra-saved-")
}

struct Library(usize);

impl Library {
    fn address(&self, function: usize) -> usize {
        self.0 + function * FUNCTION_SPACING
    }

    fn call(&self, function: usize) -> usize {
        unsafe { std::mem::transmute::<usize, extern "C" fn() -> usize>(self.address(function))() }
    }

    fn call_from_image(&self, function: usize) -> (usize, bool) {
        (self.call(function), runs_from_an_image(self.address(function)))
    }
}

#[test]
fn the_next_launch_runs_saved_code_wherever_the_library_is_loaded() {
    let cache = Cache::new();
    let first = cache.launch(&[OWN_ADDRESS]);
    assert_eq!(first.call_from_image(0), (first.address(0), false));
    cache.wait_for_images(1);
    let second = cache.launch(&[OWN_ADDRESS]);
    assert_ne!(first.address(0), second.address(0));
    assert_eq!(second.call_from_image(0), (second.address(0), true));
}

#[test]
fn code_that_no_image_holds_is_compiled_and_joins_them() {
    let cache = Cache::new();
    let functions = [returns(7), returns(8)];
    assert_eq!(cache.launch(&functions).call_from_image(0), (7, false));
    cache.wait_for_images(1);
    let second = cache.launch(&functions);
    assert_eq!([0, 1].map(|function| second.call_from_image(function)), [(7, true), (8, false)]);
    cache.wait_for_images(2);
    let third = cache.launch(&functions);
    assert_eq!([0, 1].map(|function| third.call_from_image(function)), [(7, true), (8, true)]);
}

#[test]
fn damaged_images_are_compiled_again() {
    let undamaged = {
        let cache = Cache::new();
        cache.launch(&[returns(9)]).call(0);
        fs::read(&cache.wait_for_images(1)[0]).unwrap()
    };
    let length = undamaged.len();
    let flipped = |at: usize| {
        let mut bytes = undamaged.clone();
        bytes[at] ^= 1;
        bytes
    };
    let code = microlift::image::file::PAGE as usize;
    let damaged = [
        Vec::new(),
        undamaged[..20].to_vec(),
        undamaged[..length / 2].to_vec(),
        undamaged[..length - 1].to_vec(),
        [undamaged.as_slice(), b"more"].concat(),
        vec![0; length],
        flipped(0),
        flipped(8),
        flipped(code),
        flipped(length - 33),
        flipped(length - 1),
    ];
    for (which, contents) in damaged.iter().enumerate() {
        let cache = Cache::new();
        cache.launch(&[returns(9)]).call(0);
        let image = cache.wait_for_images(1).remove(0);
        fs::write(&image, contents).unwrap();
        assert_eq!(cache.launch(&[returns(9)]).call_from_image(0), (9, false), "damage {which}");
        cache.wait_for_images(1);
        assert_eq!(cache.launch(&[returns(9)]).call_from_image(0), (9, true), "after damage {which}");
    }
}

#[test]
fn an_image_made_for_something_else_is_refused_even_under_the_right_name() {
    let (other, cache) = (Cache::new(), Cache::new());
    let [other_functions, functions] = [[returns(1), returns(5)], [returns(1), returns(6)]];
    other.launch(&other_functions).call(0);
    cache.launch(&functions).call(0);
    fs::copy(&other.wait_for_images(1)[0], &cache.wait_for_images(1)[0]).unwrap();
    assert_eq!(cache.launch(&functions).call_from_image(0), (1, false));
}

#[test]
fn an_image_that_others_can_change_is_refused() {
    let cache = Cache::new();
    cache.launch(&[returns(3)]).call(0);
    let image = cache.wait_for_images(1).remove(0);
    fs::set_permissions(&image, Permissions::from_mode(0o620)).unwrap();
    assert_eq!(cache.launch(&[returns(3)]).call_from_image(0), (3, false));
}

#[test]
fn code_that_changed_after_loading_does_not_run_what_was_saved() {
    let cache = Cache::new();
    cache.launch(&[returns(4)]).call(0);
    cache.wait_for_images(1);
    let library = cache.launch(&[returns(4)]);
    unsafe { *(library.address(0) as *mut [u32; 2]) = returns(5) };
    assert_eq!(library.call_from_image(0), (5, false));
}

#[test]
fn only_this_user_can_reach_saved_code() {
    let cache = Cache::new();
    fs::create_dir_all(&cache.0).unwrap();
    fs::set_permissions(&cache.0, Permissions::from_mode(0o777)).unwrap();
    cache.launch(&[returns(6)]).call(0);
    let image = cache.wait_for_images(1).remove(0);
    let mode = |path: &Path| fs::metadata(path).unwrap().mode() & 0o777;
    assert_eq!(mode(&image), 0o600);
    assert!(image.ancestors().skip(1).take(3).all(|directory| mode(directory) == 0o700));
}

#[test]
fn code_of_other_versions_and_other_translators_is_removed() {
    let cache = Cache::new();
    cache.launch(&[returns(10)]).call(0);
    let old = cache.wait_for_images(1).remove(0);
    cache.launch(&[returns(11)]).call(0);
    let new = cache.wait_for_images(1).remove(0);
    assert!(!old.exists() && new.exists());
    let from_another_translator = new.with_file_name("0123456789abcdef.0");
    fs::rename(&new, &from_another_translator).unwrap();
    assert_eq!(cache.launch(&[returns(11)]).call_from_image(0), (11, false));
    assert!(!from_another_translator.exists());
}

#[test]
fn launches_that_find_new_code_do_not_pile_up_images() {
    let cache = Cache::new();
    let functions: Vec<_> = (0..MOST_IMAGES as u16 + 4).map(returns).collect();
    for function in 0..functions.len() {
        let library = cache.launch_saving_after(&functions, Duration::from_millis(100));
        assert_eq!(library.call(function), function);
        cache.wait_until_saved(&(0..=function).map(|function| function * FUNCTION_SPACING).collect::<Vec<_>>());
    }
    assert!(cache.images().len() <= MOST_IMAGES);
}

#[test]
fn two_launches_at_once_leave_images_that_work() {
    let cache = Cache::new();
    let functions = [returns(12), returns(13)];
    let [first, second] = [0; 2].map(|_| cache.launch(&functions));
    assert_eq!([first.call(0), second.call(1)], [12, 13]);
    cache.wait_for_images(1);
    std::thread::sleep(Duration::from_millis(50));
    let third = cache.launch(&functions);
    assert_eq!([0, 1].map(|function| third.call(function)), [12, 13]);
    assert!([0, 1].iter().any(|&function| runs_from_an_image(third.address(function))));
}

#[test]
fn saved_code_is_tied_to_the_exact_translator() {
    let packages = compiler::translator_packages();
    for name in ["microlift", "cranelift-codegen", "cranelift-frontend", "regalloc2"] {
        let package = packages.split("\n\n").find(|package| package.contains(&format!("name = \"{name}\"\n"))).unwrap_or_else(|| panic!("{name} is missing"));
        assert!(package.contains("source = \"git+") && package.contains('#'), "{name} has no exact revision");
    }
}
