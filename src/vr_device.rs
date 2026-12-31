use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use anyhow::{Context, Result, bail};

use crate::loader::LoadedLibrary;
use crate::log;

mod discovery;
pub mod menu;

use discovery::Image;

const STATE_SIZE: usize = 0x138;
const STATE_OFFSET_IN_DEVICE: usize = 0x14;
const POSE_RECORD_VALID: usize = 0x00;
const POSE_RECORD_POSITION: usize = 0x04;
const POSE_RECORD_ORIENTATION: usize = 0x10;
const HEAD_RECORD: usize = 0x00;
const EYE_FRAMEBUFFERS: usize = 0x150;
const EYE_TEXTURES: usize = 0x170;
const EYE_SLOT_STRIDE: usize = 0x10;
const EYE_WIDTH: usize = 0x190;
const EYE_HEIGHT: usize = 0x194;
const GRAPHICS_DEVICE: usize = 0x198;
const EMULATED_EYE_SIZE: (u32, u32) = (1024, 1024);

struct Hooks {
    device: discovery::Device,
    motor_intensity_reader: Option<usize>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Pose {
    pub position: [f32; 3],
    pub orientation: [f32; 4],
}

static INSTALLED: OnceLock<Hooks> = OnceLock::new();

fn head_pose() -> Pose {
    Pose { position: [0.0, 1.7, 0.0], orientation: [0.0, 0.0, 0.0, 1.0] }
}

fn write_pose(state: *mut u8, record: usize, pose: Pose) {
    unsafe {
        state.add(record + POSE_RECORD_VALID).write(1);
        std::ptr::copy_nonoverlapping(pose.position.as_ptr().cast::<u8>(), state.add(record + POSE_RECORD_POSITION), 12);
        std::ptr::copy_nonoverlapping(pose.orientation.as_ptr().cast::<u8>(), state.add(record + POSE_RECORD_ORIENTATION), 16);
    }
}

static PRESENTING_THREAD: AtomicU64 = AtomicU64::new(0);
static EYES_REQUESTED_FOR: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn thread_id() -> u64 {
    unsafe { libc::gettid() as u64 }
}

pub fn note_presenting_thread() {
    PRESENTING_THREAD.store(thread_id(), Ordering::Relaxed);
}

fn eye_resources(device: *const u8) -> [usize; 4] {
    let read = |offset: usize| unsafe { (device.add(offset) as *const usize).read_unaligned() };
    [read(EYE_FRAMEBUFFERS), read(EYE_FRAMEBUFFERS + EYE_SLOT_STRIDE), read(EYE_TEXTURES), read(EYE_TEXTURES + EYE_SLOT_STRIDE)]
}

fn initialize_eyes(device: *mut u8) {
    let Some(hooks) = INSTALLED.get() else { return };
    if eye_resources(device) != [0; 4] || PRESENTING_THREAD.load(Ordering::Relaxed) != thread_id() {
        return;
    }
    if EYES_REQUESTED_FOR.swap(device as usize, Ordering::Relaxed) == device as usize {
        return;
    }
    let graphics = unsafe { (device.add(GRAPHICS_DEVICE) as *const usize).read_unaligned() };
    if graphics == 0 {
        EYES_REQUESTED_FOR.store(0, Ordering::Relaxed);
        return;
    }
    let (width, height) = eye_size();
    unsafe {
        (device.add(EYE_WIDTH) as *mut u32).write_unaligned(width);
        (device.add(EYE_HEIGHT) as *mut u32).write_unaligned(height);
    }
    let initializer: extern "C" fn(*mut u8, usize) = unsafe { std::mem::transmute(hooks.device.eye_initializer) };
    crate::xr::begin_eye_creation();
    initializer(device, graphics);
    let images = crate::xr::end_eye_creation();
    let created = eye_resources(device).iter().all(|&r| r != 0);
    log!("vr: eye framebuffers {} at {width}x{height} ({images} colour images)", if created { "created" } else { "were not created" });
}

fn eye_size() -> (u32, u32) {
    crate::xr::recommended_eye_size().unwrap_or(EMULATED_EYE_SIZE)
}

const CONTROLLERS_CONNECTED: usize = 0x80;
const CONTROLLERS_CHANGED: usize = 0x84;
const CONTROLLER_CHANNELS: usize = 0x88;
const CONTROLLERS_PRESENT: usize = 0x132;
const EXTRA_RECORD: usize = 0x20;
const LEFT_HAND_RECORD: usize = 0x40;
const RIGHT_HAND_RECORD: usize = 0x60;
const EYE_OFFSETS: usize = 0xf8;
const EYE_TANGENTS: usize = 0x110;

fn write_floats(state: *mut u8, offset: usize, values: &[f32]) {
    unsafe { std::ptr::copy_nonoverlapping(values.as_ptr().cast::<u8>(), state.add(offset), values.len() * 4) };
}

fn write_tracked_pose(state: *mut u8, pose: &crate::xr::TrackedPose) {
    let controllers = pose.controllers.as_ref().filter(|c| c.connected);
    let connected = controllers.is_some();
    unsafe {
        state.add(CONTROLLERS_CONNECTED).write(connected as u8);
        state.add(CONTROLLERS_PRESENT).write(connected as u8);
        (state.add(CONTROLLERS_CHANGED) as *mut u32).write_unaligned(0x0fff_ffff);
        for record in [EXTRA_RECORD, LEFT_HAND_RECORD, RIGHT_HAND_RECORD] {
            state.add(record + POSE_RECORD_VALID).write(0);
        }
    }
    if let Some(floor) = pose.floor {
        write_pose(state, EXTRA_RECORD, Pose { position: floor.position, orientation: floor.orientation });
    }
    if let Some(controllers) = controllers {
        let channels = controllers.channels.map(|v| if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 });
        write_floats(state, CONTROLLER_CHANNELS, &channels);
        for (hand, record) in [LEFT_HAND_RECORD, RIGHT_HAND_RECORD].into_iter().enumerate() {
            if let Some(hand_pose) = controllers.hands[hand] {
                write_pose(state, record, Pose { position: hand_pose.position, orientation: hand_pose.orientation });
            }
        }
    } else {
        write_floats(state, CONTROLLER_CHANNELS, &[0.0; crate::xr_controls::CHANNELS]);
    }
    write_floats(state, HEAD_RECORD + POSE_RECORD_POSITION, &pose.head_position);
    write_floats(state, HEAD_RECORD + POSE_RECORD_ORIENTATION, &pose.head_orientation);
    for eye in 0..2 {
        write_floats(state, EYE_OFFSETS + eye * 12, &pose.eye_offsets[eye]);
        let [left, right, up, down] = pose.eye_fov[eye];
        write_floats(state, EYE_TANGENTS + eye * 16, &[up.tan(), -down.tan(), -left.tan(), right.tan()]);
    }
    unsafe { state.add(HEAD_RECORD + POSE_RECORD_VALID).write(1) };
}

extern "C" fn tracked_state(out: *mut u8, device: *const u8) -> *mut u8 {
    initialize_eyes(device as *mut u8);
    unsafe { std::ptr::copy_nonoverlapping(device.add(STATE_OFFSET_IN_DEVICE), out, STATE_SIZE) };
    match crate::xr::published_pose() {
        Some(pose) => write_tracked_pose(out, &pose),
        None if !crate::xr::active() => write_pose(out, HEAD_RECORD, head_pose()),
        None => {}
    }
    out
}

fn write_protected(address: usize, value: usize) -> Result<()> {
    let page = address & !(crate::arch::page_size() - 1);
    let span = (address + 8 - page).next_multiple_of(crate::arch::page_size());
    unsafe {
        if libc::mprotect(page as *mut libc::c_void, span, libc::PROT_READ | libc::PROT_WRITE) != 0 {
            bail!("could not unprotect {address:#x}");
        }
        std::ptr::write_volatile(address as *mut usize, value);
        libc::mprotect(page as *mut libc::c_void, span, libc::PROT_READ);
    }
    Ok(())
}

pub fn install(library: &LoadedLibrary) -> Result<()> {
    let version = &crate::device::get().app_version;
    let image = Image::of(library)?;
    let device = image.device().with_context(|| format!("VR does not support Roblox {version} yet"))?;
    let motor_intensity_reader = image.motor_intensity_reader().inspect_err(|error| log!("vr: no hand vibration ({error})")).ok();
    let slot = device.state_getter_slot;
    let _ = INSTALLED.set(Hooks { device, motor_intensity_reader });
    write_protected(slot, tracked_state as *const () as usize)?;
    enable_emulator_flag();
    log!("vr: VR device hooked for Roblox {version}");
    Ok(())
}

const ACTIVITY_CLASS: &str = "com/roblox/client/ActivityNativeMain";

pub const SPATIAL_UI_FLAGS: [&str; 4] = [
    "FFlagLuaAppIECVREnabled8",
    "FFlagEnableUIManagerPackgify8",
    "FFlagSpatialUIEnableDrag",
    "FFlagSpatialUIEnableMovePanelToCenter8",
];

extern "C" fn is_vr_app_build(_service: *const u8) -> bool {
    true
}

pub fn active() -> bool {
    INSTALLED.get().is_some() || (crate::options::vr() && crate::android::openxr::driven_by_roblox())
}

pub fn activity() -> crate::jni::heap::Handle {
    static ACTIVITY: OnceLock<crate::jni::heap::Handle> = OnceLock::new();
    *ACTIVITY.get_or_init(|| crate::jni::keep_forever(crate::jni::record(ACTIVITY_CLASS, &[])))
}

pub fn mark_vr_app_build(library: &LoadedLibrary) {
    static MARKED: AtomicBool = AtomicBool::new(false);
    let Some(hooks) = INSTALLED.get() else { return };
    let Ok(image) = Image::of(library) else { return };
    route_hand_haptics(&image, hooks);
    if MARKED.load(Ordering::Relaxed) {
        return;
    }
    match image.script_method("IsVRAppBuild") {
        Some(method) if image.returns_false(method.function) => {
            unsafe { std::ptr::write_volatile(method.slot as *mut usize, is_vr_app_build as *const () as usize) };
            MARKED.store(true, Ordering::Relaxed);
            log!("vr: VRService reports a VR app build");
        }
        Some(_) => log!("vr: VRService.IsVRAppBuild works differently in this Roblox version"),
        None => log!("vr: VRService.IsVRAppBuild is not registered yet"),
    }
}

const GAMEPAD1: i32 = 12;
const LEFT_HAND_MOTOR: i32 = 4;
const RIGHT_HAND_MOTOR: i32 = 5;

static ORIGINAL_SET_MOTOR: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static MOTOR_READER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn tuple_has_values(values: *const usize) -> bool {
    if values.is_null() {
        return false;
    }
    let tuple = unsafe { *values } as *const usize;
    if tuple.is_null() {
        return false;
    }
    let (begin, end) = unsafe { (*tuple, *tuple.add(1)) };
    begin != 0 && begin != end
}

extern "C" fn set_motor(service: usize, input_type: i32, motor: i32, values: *const usize) {
    let original = ORIGINAL_SET_MOTOR.load(Ordering::Acquire);
    if original != 0 {
        let call: extern "C" fn(usize, i32, i32, *const usize) = unsafe { std::mem::transmute(original) };
        call(service, input_type, motor, values);
    }
    if input_type != GAMEPAD1 || !(motor == LEFT_HAND_MOTOR || motor == RIGHT_HAND_MOTOR) || !tuple_has_values(values) {
        return;
    }
    let reader = MOTOR_READER.load(Ordering::Acquire);
    if reader == 0 {
        return;
    }
    let read: extern "C" fn(*const usize) -> f32 = unsafe { std::mem::transmute(reader) };
    let intensity = read(values);
    crate::xr_controls::request_haptics((motor - LEFT_HAND_MOTOR) as usize, if intensity.is_finite() { intensity } else { 0.0 });
}

fn route_hand_haptics(image: &Image, hooks: &Hooks) {
    let Some(reader) = hooks.motor_intensity_reader else { return };
    if ORIGINAL_SET_MOTOR.load(Ordering::Acquire) != 0 {
        return;
    }
    if let Some(method) = image.script_method("SetMotor") {
        MOTOR_READER.store(reader, Ordering::Release);
        ORIGINAL_SET_MOTOR.store(method.function, Ordering::Release);
        unsafe { std::ptr::write_volatile(method.slot as *mut usize, set_motor as *const () as usize) };
        log!("vr: HapticService hand motors go to the controllers");
    }
}

const UNCAPPED_FRAME_RATE: &str = "9999";
const ROBLOX_FRAME_RATE: &str = "-1";

fn with_frame_rate_cap(text: &str, uncapped: bool) -> String {
    const OPENING: &str = "<int name=\"FramerateCap\">";
    let Some(start) = text.find(OPENING).map(|at| at + OPENING.len()) else {
        let added = format!("{OPENING}{UNCAPPED_FRAME_RATE}</int>\n</Properties>");
        return if uncapped { text.replacen("</Properties>", &added, 1) } else { text.to_owned() };
    };
    let Some(length) = text[start..].find('<') else { return text.to_owned() };
    let current = &text[start..start + length];
    let wanted = match (uncapped, current) {
        (true, _) => UNCAPPED_FRAME_RATE,
        (false, UNCAPPED_FRAME_RATE) => ROBLOX_FRAME_RATE,
        (false, chosen_in_roblox) => chosen_in_roblox,
    };
    format!("{}{wanted}{}", &text[..start], &text[start + length..])
}

pub fn apply_frame_rate_cap(app_data: &Path, uncapped: bool) {
    let file = crate::user_settings::file(app_data);
    let Ok(text) = std::fs::read_to_string(&file) else { return };
    let changed = with_frame_rate_cap(&text, uncapped);
    if changed != text && std::fs::write(&file, changed).is_ok() {
        log!("settings: Roblox's own frame rate cap is {}", if uncapped { "off" } else { "back to its default" });
    }
}

pub fn enable_vr_in_user_settings(app_data: &Path) {
    let file = crate::user_settings::file(app_data);
    let Ok(mut text) = std::fs::read_to_string(&file) else { return };
    let original = text.clone();
    for name in ["VREnabled", "HasEverUsedVR"] {
        let off = format!("<bool name=\"{name}\">false</bool>");
        let on = format!("<bool name=\"{name}\">true</bool>");
        if text.contains(&off) {
            text = text.replace(&off, &on);
        } else if !text.contains(&on)
            && let Some(at) = text.find("</Properties>")
        {
            text.insert_str(at, &format!("{on}\n"));
        }
    }
    if text != original && std::fs::write(&file, text).is_ok() {
        log!("vr: turned VR on in Roblox's user settings");
    }
}

pub fn enable_emulator_flag() {
    let Some(hooks) = INSTALLED.get() else { return };
    unsafe { std::ptr::write_volatile(hooks.device.flag_value as *mut u8, 1) };
}

#[cfg(test)]
mod tests {
    use super::with_frame_rate_cap;

    #[test]
    fn uncapping_is_undone_later_without_touching_a_cap_chosen_in_roblox() {
        let file = |cap: &str| format!("<Properties>\n<int name=\"FramerateCap\">{cap}</int>\n<bool name=\"A\">true</bool>\n</Properties>");
        assert_eq!(with_frame_rate_cap(&file("60"), true), file("9999"));
        assert_eq!(with_frame_rate_cap(&file("9999"), false), file("-1"));
        assert_eq!(with_frame_rate_cap(&file("144"), false), file("144"));
        let missing = "<Properties>\n</Properties>";
        assert_eq!(with_frame_rate_cap(missing, false), missing);
        assert_eq!(with_frame_rate_cap(missing, true), "<Properties>\n<int name=\"FramerateCap\">9999</int>\n</Properties>");
    }
}
