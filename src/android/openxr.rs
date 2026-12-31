use std::ffi::{CStr, c_char, c_void};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use openxr::sys::{self, Result as XrResult};

use crate::log;

const ANDROID_INSTANCE: &CStr = c"XR_KHR_android_create_instance";
const ANDROID_INSTANCE_VERSION: u32 = 3;
const HOST_LOADER: &CStr = c"libopenxr_loader.so.1";

static IMPORTED: AtomicBool = AtomicBool::new(false);

pub fn driven_by_roblox() -> bool {
    IMPORTED.load(Ordering::Relaxed)
}

struct Host {
    library: usize,
    get_instance_proc_addr: sys::pfn::GetInstanceProcAddr,
}

impl Host {
    fn open() -> Option<Host> {
        let library = unsafe { libc::dlopen(HOST_LOADER.as_ptr(), libc::RTLD_NOW) } as usize;
        if library == 0 {
            log!("openxr: {} is not installed", HOST_LOADER.to_string_lossy());
            return None;
        }
        let found = unsafe { libc::dlsym(library as *mut c_void, c"xrGetInstanceProcAddr".as_ptr()) };
        (!found.is_null()).then(|| Host { library, get_instance_proc_addr: unsafe { std::mem::transmute::<*mut c_void, sys::pfn::GetInstanceProcAddr>(found) } })
    }

    fn symbol(&self, name: &CStr) -> Option<usize> {
        let address = unsafe { libc::dlsym(self.library as *mut c_void, name.as_ptr()) } as usize;
        (address != 0).then_some(address)
    }

    fn extensions(&self) -> Vec<sys::ExtensionProperties> {
        let Some(address) = self.symbol(c"xrEnumerateInstanceExtensionProperties") else { return Vec::new() };
        let enumerate: sys::pfn::EnumerateInstanceExtensionProperties = unsafe { std::mem::transmute(address) };
        let mut count = 0;
        unsafe { enumerate(std::ptr::null(), 0, &mut count, std::ptr::null_mut()) };
        let empty = sys::ExtensionProperties { ty: sys::ExtensionProperties::TYPE, next: std::ptr::null_mut(), extension_name: [0; sys::MAX_EXTENSION_NAME_SIZE], extension_version: 0 };
        let mut found = vec![empty; count as usize];
        let result = unsafe { enumerate(std::ptr::null(), count, &mut count, found.as_mut_ptr()) };
        found.truncate(if result == XrResult::SUCCESS { count as usize } else { 0 });
        found
    }
}

fn host() -> Option<&'static Host> {
    static HOST: OnceLock<Option<Host>> = OnceLock::new();
    HOST.get_or_init(Host::open).as_ref()
}

fn name_of(extension: &sys::ExtensionProperties) -> &CStr {
    unsafe { CStr::from_ptr(extension.extension_name.as_ptr()) }
}

unsafe extern "system" fn initialize_loader(_info: *const c_void) -> XrResult {
    XrResult::SUCCESS
}

fn described(mut extension: sys::ExtensionProperties, name: &CStr, version: u32) -> sys::ExtensionProperties {
    extension.extension_name.iter_mut().zip(name.to_bytes_with_nul()).for_each(|(slot, &byte)| *slot = byte as c_char);
    extension.extension_version = version;
    extension
}

unsafe extern "system" fn enumerate_extensions(layer: *const c_char, capacity: u32, count: *mut u32, out: *mut sys::ExtensionProperties) -> XrResult {
    let mut extensions = if layer.is_null() { host().map(Host::extensions).unwrap_or_default() } else { Vec::new() };
    if let Some(&first) = extensions.first() {
        extensions.push(described(first, ANDROID_INSTANCE, ANDROID_INSTANCE_VERSION));
    }
    unsafe { *count = extensions.len() as u32 };
    if capacity == 0 {
        return XrResult::SUCCESS;
    }
    if (capacity as usize) < extensions.len() {
        return XrResult::ERROR_SIZE_INSUFFICIENT;
    }
    for (index, extension) in extensions.iter().enumerate() {
        unsafe {
            let slot = &mut *out.add(index);
            slot.extension_name = extension.extension_name;
            slot.extension_version = extension.extension_version;
        }
    }
    XrResult::SUCCESS
}

unsafe fn without_android_details(mut next: *const c_void) -> *const c_void {
    while let Some(link) = unsafe { (next as *const sys::BaseInStructure).as_ref() } {
        if link.ty != sys::StructureType::INSTANCE_CREATE_INFO_ANDROID_KHR {
            break;
        }
        next = link.next.cast();
    }
    next
}

fn supported_names(requested: &[&'static CStr], supported: &[sys::ExtensionProperties]) -> Vec<*const c_char> {
    let (kept, dropped): (Vec<&CStr>, Vec<&CStr>) =
        requested.iter().filter(|&&name| name != ANDROID_INSTANCE).partition(|&&name| supported.iter().any(|extension| name_of(extension) == name));
    for name in dropped {
        log!("openxr: dropping extension {} that the runtime lacks", name.to_string_lossy());
    }
    kept.into_iter().map(CStr::as_ptr).collect()
}

unsafe extern "system" fn create_instance(info: *const sys::InstanceCreateInfo, instance: *mut sys::Instance) -> XrResult {
    let Some(host) = host() else { return XrResult::ERROR_RUNTIME_UNAVAILABLE };
    let Some(create) = host.symbol(c"xrCreateInstance") else { return XrResult::ERROR_RUNTIME_UNAVAILABLE };
    let create: sys::pfn::CreateInstance = unsafe { std::mem::transmute(create) };
    let mut info = unsafe { *info };
    let requested: Vec<&'static CStr> = match info.enabled_extension_count {
        0 => Vec::new(),
        count => unsafe { std::slice::from_raw_parts(info.enabled_extension_names, count as usize) }.iter().map(|&name| unsafe { CStr::from_ptr(name) }).collect(),
    };
    let names = supported_names(&requested, &host.extensions());
    info.enabled_extension_names = names.as_ptr();
    info.enabled_extension_count = names.len() as u32;
    info.next = unsafe { without_android_details(info.next) };
    let result = unsafe { create(&info, instance) };
    log!("openxr: Roblox created an instance with {} extensions: {result:?}", names.len());
    result
}

unsafe extern "system" fn get_instance_proc_addr(instance: sys::Instance, name: *const c_char, function: *mut Option<sys::pfn::VoidFunction>) -> XrResult {
    let replacement = unsafe { CStr::from_ptr(name) }.to_str().ok().and_then(replacement);
    if let Some(address) = replacement {
        unsafe { *function = Some(std::mem::transmute::<usize, sys::pfn::VoidFunction>(address)) };
        return XrResult::SUCCESS;
    }
    match host() {
        Some(host) => unsafe { (host.get_instance_proc_addr)(instance, name, function) },
        None => XrResult::ERROR_RUNTIME_UNAVAILABLE,
    }
}

fn replacement(name: &str) -> Option<usize> {
    Some(match name {
        "xrInitializeLoaderKHR" => initialize_loader as *const () as usize,
        "xrEnumerateInstanceExtensionProperties" => enumerate_extensions as *const () as usize,
        "xrCreateInstance" => create_instance as *const () as usize,
        "xrGetInstanceProcAddr" => get_instance_proc_addr as *const () as usize,
        _ => return None,
    })
}

pub fn resolve(name: &str) -> Option<usize> {
    if !name.starts_with("xr") {
        return None;
    }
    let address = replacement(name).or_else(|| host()?.symbol(&std::ffi::CString::new(name).ok()?))?;
    IMPORTED.store(true, Ordering::Relaxed);
    Some(address)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extension(name: &CStr) -> sys::ExtensionProperties {
        let empty = sys::ExtensionProperties { ty: sys::ExtensionProperties::TYPE, next: std::ptr::null_mut(), extension_name: [0; sys::MAX_EXTENSION_NAME_SIZE], extension_version: 0 };
        described(empty, name, 1)
    }

    #[test]
    fn only_extensions_the_runtime_has_are_passed_on() {
        let supported = [extension(c"XR_KHR_vulkan_enable2"), extension(c"XR_KHR_composition_layer_depth")];
        let requested = [ANDROID_INSTANCE, c"XR_KHR_vulkan_enable2", c"XR_FB_space_warp"];
        let names = supported_names(&requested, &supported);
        assert_eq!(names.iter().map(|&name| unsafe { CStr::from_ptr(name) }).collect::<Vec<_>>(), [c"XR_KHR_vulkan_enable2"]);
    }

    #[test]
    fn android_details_are_removed_from_the_front_of_the_chain() {
        let other = sys::BaseInStructure { ty: sys::StructureType::DEBUG_UTILS_MESSENGER_CREATE_INFO_EXT, next: std::ptr::null() };
        let android = sys::BaseInStructure { ty: sys::StructureType::INSTANCE_CREATE_INFO_ANDROID_KHR, next: &other };
        assert_eq!(unsafe { without_android_details((&raw const android).cast()) }, (&raw const other).cast());
        assert!(unsafe { without_android_details(std::ptr::null()) }.is_null());
    }

    #[test]
    fn only_openxr_functions_are_resolved() {
        assert!(resolve("vkCreateInstance").is_none());
        assert_eq!(resolve("xrInitializeLoaderKHR"), Some(initialize_loader as *const () as usize));
    }
}
