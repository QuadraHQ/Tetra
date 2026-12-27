use std::sync::{Mutex, OnceLock};

use super::discovery::{Hook, Image};
use crate::loader::LoadedLibrary;

const RENDERED_SURFACE: usize = 0x1a0;

struct Hooks {
    set_rendering: Hook,
    set_capture: Hook,
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum SettingsCapture {
    #[default]
    Closed,
    Open,
    PanelHidden,
    DismissQueued,
}

impl SettingsCapture {
    fn hide_panel(&mut self) {
        if *self == Self::Open {
            *self = Self::PanelHidden;
        }
    }

    fn show_panel(&mut self) {
        if matches!(self, Self::PanelHidden | Self::DismissQueued) {
            *self = Self::Open;
        }
    }

    fn close_experience_menu(&mut self) -> bool {
        if *self != Self::PanelHidden {
            return false;
        }
        *self = Self::DismissQueued;
        true
    }

    fn take_dismissal(&mut self) -> bool {
        if *self != Self::DismissQueued {
            return false;
        }
        *self = Self::Open;
        true
    }
}

static CAPTURE: Mutex<SettingsCapture> = Mutex::new(SettingsCapture::Closed);

pub fn reset() {
    *CAPTURE.lock().unwrap_or_else(|error| error.into_inner()) = SettingsCapture::Closed;
}

pub fn take_dismissal() -> bool {
    CAPTURE.lock().unwrap_or_else(|error| error.into_inner()).take_dismissal()
}

fn find_hooks(library: &LoadedLibrary) -> anyhow::Result<Hooks> {
    let image = Image::of(library)?;
    Ok(Hooks { set_rendering: image.set_rendering()?, set_capture: image.set_capture()? })
}

pub fn install(library: &LoadedLibrary) {
    if !super::active() {
        return;
    }
    match find_hooks(library) {
        Ok(found) => {
            let hooks = HOOKS.get_or_init(|| found);
            unsafe {
                (hooks.set_rendering.slot as *mut usize).write(set_rendering as *const () as usize);
                (hooks.set_capture.slot as *mut usize).write(set_capture as *const () as usize);
            }
            crate::log!("vr: menu callbacks hooked");
        }
        Err(error) => crate::log!("vr: the menu will not follow the headset's settings panel ({error:#})"),
    }
}

extern "C" fn set_rendering(service: usize, enabled: bool, surface: *const usize, face: i32, distance: f32) {
    let hooks = HOOKS.get().expect("VR menu hooks are installed");
    let previous = unsafe { ((service + RENDERED_SURFACE) as *const usize).read() };
    let next = unsafe { surface.read() };
    {
        let mut capture = CAPTURE.lock().unwrap_or_else(|error| error.into_inner());
        if enabled && previous != 0 && next == 0 {
            capture.hide_panel();
        } else if next != 0 || !enabled {
            capture.show_panel();
        }
    }
    let original: extern "C" fn(usize, bool, *const usize, i32, f32) =
        unsafe { std::mem::transmute(hooks.set_rendering.function) };
    original(service, enabled, surface, face, distance);
}

extern "C" fn set_capture(service: usize, open: bool, name: *const u8) {
    let hooks = HOOKS.get().expect("VR menu hooks are installed");
    let short_string_tag = unsafe { name.read() };
    let matches_name = |expected: &[u8]| {
        short_string_tag as usize == expected.len() * 2
            && unsafe { std::slice::from_raw_parts(name.add(1), expected.len()) } == expected
    };
    let mut dismiss = false;
    if matches_name(b"SettingsHub") {
        *CAPTURE.lock().unwrap_or_else(|error| error.into_inner()) =
            if open { SettingsCapture::Open } else { SettingsCapture::Closed };
    } else if !open && matches_name(b"InGameMenu") {
        dismiss = CAPTURE.lock().unwrap_or_else(|error| error.into_inner()).close_experience_menu();
    }
    let original: extern "C" fn(usize, bool, *const u8) =
        unsafe { std::mem::transmute(hooks.set_capture.function) };
    original(service, open, name);
    if dismiss {
        crate::window::dismiss_vr_settings_menu();
    }
}

#[cfg(test)]
mod tests {
    use super::SettingsCapture;

    #[test]
    fn hiding_the_panel_then_closing_the_experience_menu_dismisses_settings_once() {
        let mut capture = SettingsCapture::Open;
        assert!(!capture.close_experience_menu());
        capture.hide_panel();
        assert!(capture.close_experience_menu());
        assert!(!capture.close_experience_menu());
        assert!(capture.take_dismissal());
        assert!(!capture.take_dismissal());
    }

    #[test]
    fn showing_the_panel_again_cancels_a_queued_dismissal() {
        let mut capture = SettingsCapture::Open;
        capture.hide_panel();
        assert!(capture.close_experience_menu());
        capture.show_panel();
        assert!(!capture.take_dismissal());
        assert!(!capture.close_experience_menu());
    }
}
