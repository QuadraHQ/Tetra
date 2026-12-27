use std::sync::OnceLock;

use anyhow::{Result, bail};

const UNLIMITED_TARGET_FPS: u32 = 1000;
const LOWEST_TARGET_FPS: u32 = 15;
const HIGHEST_SCHEDULER_FPS: u32 = 240;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FpsLimit {
    Display,
    Cap(u32),
    Unlimited,
}

impl FpsLimit {
    pub fn parse(text: &str) -> Result<FpsLimit> {
        match text {
            "display" | "vsync" => Ok(FpsLimit::Display),
            "unlimited" | "0" => Ok(FpsLimit::Unlimited),
            number => match number.parse::<u32>() {
                Ok(fps) if fps >= LOWEST_TARGET_FPS => Ok(FpsLimit::Cap(fps)),
                Ok(_) => bail!("--fps needs at least {LOWEST_TARGET_FPS}"),
                Err(_) => bail!("--fps takes a number, \"display\" or \"unlimited\""),
            },
        }
    }

    pub fn target(self, display_rate: f32) -> f32 {
        match self {
            FpsLimit::Display => display_rate,
            FpsLimit::Cap(fps) => fps as f32,
            FpsLimit::Unlimited => UNLIMITED_TARGET_FPS as f32,
        }
    }

    pub fn needs_uncapped_roblox(self) -> bool {
        match self {
            FpsLimit::Display => false,
            FpsLimit::Cap(fps) => fps > HIGHEST_SCHEDULER_FPS,
            FpsLimit::Unlimited => true,
        }
    }

    fn for_headset(self, headset: bool) -> FpsLimit {
        if headset && self == FpsLimit::Display { FpsLimit::Unlimited } else { self }
    }

    pub fn exceeds(self, display_rate: f32) -> bool {
        self.target(display_rate) > display_rate + 0.5
    }
}

static FPS_LIMIT: OnceLock<FpsLimit> = OnceLock::new();
static PLACE: OnceLock<i64> = OnceLock::new();
static VR: OnceLock<bool> = OnceLock::new();

pub fn set_vr(enabled: bool) {
    let _ = VR.set(enabled);
}

pub fn take_vr_choice(args: &mut Vec<String>, started_by_quadra_vr: bool) -> Result<bool> {
    let mut take = |name: &str| args.iter().position(|arg| arg == name).map(|at| args.remove(at)).is_some();
    match (take("--vr"), take("--flat")) {
        (true, true) => bail!("choose either --vr or --flat"),
        (vr, flat) => Ok(vr || (started_by_quadra_vr && !flat)),
    }
}

pub fn vr() -> bool {
    *VR.get().unwrap_or(&false) || std::env::var_os("TETRA_EMULATE").is_some()
}
static PLACE_JOINED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_place(place_id: i64) {
    let _ = PLACE.set(place_id);
}

pub fn take_place_to_join() -> Option<i64> {
    let place = *PLACE.get()?;
    (!PLACE_JOINED.swap(true, std::sync::atomic::Ordering::Relaxed)).then_some(place)
}

pub fn set_fps_limit(limit: FpsLimit) {
    let _ = FPS_LIMIT.set(limit);
}

pub fn fps_limit() -> FpsLimit {
    FPS_LIMIT.get().copied().unwrap_or(FpsLimit::Display).for_headset(crate::xr::active())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_refresh_rate_never_limits_the_headset() {
        assert_eq!(FpsLimit::Display.for_headset(true), FpsLimit::Unlimited);
        assert_eq!(FpsLimit::Display.for_headset(false), FpsLimit::Display);
        assert_eq!(FpsLimit::Cap(72).for_headset(true), FpsLimit::Cap(72));
        assert!(FpsLimit::Cap(300).needs_uncapped_roblox() && !FpsLimit::Cap(240).needs_uncapped_roblox());
    }

    #[test]
    fn flat_screen_is_the_default_and_an_old_launcher_keeps_its_meaning() {
        let choose = |args: &[&str], old| take_vr_choice(&mut args.iter().map(|arg| arg.to_string()).collect(), old);
        assert!(!choose(&["run", "lib"], false).unwrap());
        assert!(!choose(&["run", "lib", "--flat"], false).unwrap());
        assert!(choose(&["run", "--vr", "lib"], false).unwrap());
        assert!(choose(&["run", "lib"], true).unwrap());
        assert!(!choose(&["run", "lib", "--flat"], true).unwrap());
        assert!(choose(&["run", "--vr", "--flat"], false).is_err());
    }

    #[test]
    fn parses_fps_limits() {
        assert_eq!(FpsLimit::parse("144").unwrap(), FpsLimit::Cap(144));
        assert_eq!(FpsLimit::parse("unlimited").unwrap(), FpsLimit::Unlimited);
        assert_eq!(FpsLimit::parse("display").unwrap(), FpsLimit::Display);
        assert!(FpsLimit::parse("5").is_err());
        assert!(FpsLimit::parse("fast").is_err());
        assert!(FpsLimit::Cap(144).exceeds(60.0));
        assert!(!FpsLimit::Cap(60).exceeds(60.0));
        assert!(!FpsLimit::Display.exceeds(60.0));
    }
}
