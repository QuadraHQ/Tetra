use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};

use crate::launcher::Settings;
use crate::log;

const CLIENT_SETTINGS_URL: &str = "https://clientsettingscdn.roblox.com/v2/settings/application/GoogleAndroidApp";
pub const APPLICATION_NAME: &str = "GoogleAndroidApp";

pub fn cache_dir() -> PathBuf {
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache"));
    cache.join("tetra")
}

fn fetch() -> Result<String> {
    let agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).build().new_agent();
    let body = agent.get(CLIENT_SETTINGS_URL).call()?.body_mut().read_to_string()?;
    serde_check(&body)?;
    Ok(body)
}

fn serde_check(body: &str) -> Result<()> {
    if body.trim_start().starts_with('{') { Ok(()) } else { anyhow::bail!("client settings are not a JSON object") }
}

const RUNTIME_OVERRIDES: &[(&str, &str)] = &[("FFlagDisableAndroidLogInReleaseBuilds_IXP", "False")];

const DEBUG_LOG_CHANNELS: &[&str] = &["FLogSingleSurfaceApp", "FLogJNIAppBridge", "FLogSurfaceController", "FLogAndroidGLView", "FLogGraphics", "FLogAppBridge", "FLogLuaApp"];
const DEBUG_LOG_LEVEL: &str = "7";

fn target_fps_override() -> Option<u32> {
    match crate::options::fps_limit() {
        crate::options::FpsLimit::Display => None,
        limit => Some(limit.target(0.0) as u32),
    }
}

const FLAG_PREFIXES: [&str; 7] = ["FFlag", "FInt", "FString", "FLog", "DFFlag", "DFInt", "DFString"];
const USAGE_STATISTICS: [&str; 5] = [
    "DFIntHttpInfluxHundredthsPercentage",
    "DFIntClientNetworkInfluxHundredthsPercentage",
    "DFIntHttpGAFailureReportPercent",
    "DFIntHttpStatsErrorInfluxReportsPerMillion",
    "DFIntHttp2StatsHundredthsPercent",
];

const MODEL_DETAIL_DISTANCES: [&str; 4] = [
    "DFIntCSGLevelOfDetailSwitchingDistance",
    "DFIntCSGLevelOfDetailSwitchingDistanceL12",
    "DFIntCSGLevelOfDetailSwitchingDistanceL23",
    "DFIntCSGLevelOfDetailSwitchingDistanceL34",
];

pub fn is_flag_name(name: &str) -> bool {
    FLAG_PREFIXES.iter().any(|prefix| name.len() > prefix.len() && name.starts_with(prefix))
}

fn chosen_flags(settings: Settings) -> Vec<(&'static str, String)> {
    let mut flags = Vec::new();
    let mut set = |name, value: &dyn std::fmt::Display| flags.push((name, value.to_string()));
    if settings.fps_counter {
        set("FFlagDebugDisplayFPS", &"True");
    }
    if settings.background_saver {
        set("DFFlagReduceCPUWhenBG", &"True");
    }
    if !settings.menu_blur {
        set("FIntRobloxGuiBlurIntensity", &0);
    }
    if !settings.grass {
        set("FIntFRMMinGrassDistance", &0);
        set("FIntFRMMaxGrassDistance", &0);
    }
    if !settings.dynamic_resolution {
        set("FFlagDebugDisableDRS", &"True");
    }
    if let Some(samples) = settings.antialiasing_samples() {
        set("FIntDebugForceMSAASamples", &samples);
    }
    if settings.skipped_texture_levels() > 0 {
        set("FIntDebugTextureManagerSkipMips", &settings.skipped_texture_levels());
    }
    if let Some(distances) = settings.model_detail_distances() {
        for (name, distance) in MODEL_DETAIL_DISTANCES.into_iter().zip(distances) {
            set(name, &distance);
        }
    }
    if let Some(level) = settings.fixed_quality() {
        set("DFIntDebugFRMQualityLevelOverride", &level);
    }
    if !settings.lighting_updates {
        set("DFFlagDebugPauseVoxelizer", &"True");
    }
    if settings.gray_sky {
        set("FFlagDebugSkyGray", &"True");
    }
    if !settings.system_scaling {
        set("DFFlagDisableDPIScale", &"True");
    }
    if !settings.usage_stats {
        set("DFFlagDisableFastLogTelemetry", &"True");
        for name in USAGE_STATISTICS {
            set(name, &0);
        }
    }
    flags
}

fn parse_flags(text: &str) -> Result<Vec<(String, String)>> {
    let parsed: serde_json::Value = serde_json::from_str(text)?;
    let flags = parsed.as_object().context("expected an object of flag names and values")?;
    flags
        .iter()
        .map(|(name, value)| {
            anyhow::ensure!(is_flag_name(name), "{name} is not a Roblox flag name");
            let value = match value {
                serde_json::Value::Bool(true) => "True".to_owned(),
                serde_json::Value::Bool(false) => "False".to_owned(),
                serde_json::Value::String(text) => text.clone(),
                serde_json::Value::Number(number) if number.is_i64() => number.to_string(),
                _ => anyhow::bail!("{name} needs true, false, a whole number or text"),
            };
            Ok((name.clone(), value))
        })
        .collect()
}

fn flags_file() -> Vec<(String, String)> {
    let path = crate::launcher::flags_path();
    let Ok(text) = std::fs::read_to_string(&path) else { return Vec::new() };
    match parse_flags(&text) {
        Ok(flags) => {
            log!("settings: {} flags from {}", flags.len(), path.display());
            flags
        }
        Err(error) => {
            log!("settings: warning: ignoring {} ({error:#})", path.display());
            Vec::new()
        }
    }
}

fn custom_flags() -> Vec<(String, String)> {
    let mut flags = crate::launcher::Advanced::load().fast_flags();
    flags.extend(flags_file());
    flags
}

pub fn local_overrides(vr_active: bool) -> String {
    overrides(vr_active, crate::launcher::live(), if cfg!(test) { Vec::new() } else { custom_flags() })
}

fn overrides(vr_active: bool, settings: Settings, custom: Vec<(String, String)>) -> String {
    let mut overrides = serde_json::Map::new();
    for (name, value) in RUNTIME_OVERRIDES {
        overrides.insert(name.to_string(), serde_json::Value::String(value.to_string()));
    }
    for (name, value) in chosen_flags(settings) {
        overrides.insert(name.to_string(), serde_json::Value::String(value));
    }
    if vr_active && settings.floating_menu {
        for name in crate::vr_device::SPATIAL_UI_FLAGS {
            overrides.insert(name.to_string(), serde_json::Value::String("True".to_string()));
        }
    }
    if let Some(target) = target_fps_override() {
        overrides.insert("DFIntTaskSchedulerTargetFps".to_string(), serde_json::Value::String(target.to_string()));
    }
    if std::env::var_os("TETRA_ROBLOX_LOGS").is_some() {
        for channel in DEBUG_LOG_CHANNELS {
            overrides.insert(channel.to_string(), serde_json::Value::String(DEBUG_LOG_LEVEL.to_string()));
        }
    }
    for (name, value) in custom {
        overrides.insert(name, serde_json::Value::String(value));
    }
    serde_json::Value::Object(overrides).to_string()
}

pub fn client_settings() -> Result<String> {
    let cached = cache_dir().join("client-settings.json");
    match fetch() {
        Ok(body) => {
            std::fs::create_dir_all(cache_dir())?;
            let partial = cached.with_extension(format!("{}.new", std::process::id()));
            std::fs::write(&partial, &body)?;
            std::fs::rename(&partial, &cached)?;
            log!("settings: fetched {} bytes of client settings", body.len());
            Ok(body)
        }
        Err(error) => {
            log!("settings: fetching client settings failed ({error}); using the cached copy");
            std::fs::read_to_string(&cached).context("no cached client settings either")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_send_no_graphics_flags() {
        assert!(chosen_flags(Settings::default()).is_empty());
    }

    #[test]
    fn a_flag_file_wins_over_settings_and_mistakes_are_named() {
        let mut settings = Settings::default();
        settings.menu_blur = false;
        settings.grass = false;
        let custom = parse_flags(r#"{"FIntRobloxGuiBlurIntensity": 5, "FFlagExample": true, "FStringExample": "a"}"#).unwrap();
        let sent: serde_json::Value = serde_json::from_str(&overrides(false, settings, custom)).unwrap();
        assert_eq!(sent["FIntRobloxGuiBlurIntensity"], "5");
        assert_eq!(sent["FIntFRMMaxGrassDistance"], "0");
        assert_eq!(sent["FFlagExample"], "True");
        for wrong in [r#"{"DFInt": 1}"#, r#"{"NotAFlag": 1}"#, r#"{"DFIntHalf": 0.5}"#, "[]", "{"] {
            assert!(parse_flags(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn centered_spatial_menu_override_is_vr_only() {
        let flag = "FFlagSpatialUIEnableMovePanelToCenter8";
        let vr: serde_json::Value = serde_json::from_str(&super::local_overrides(true)).unwrap();
        let flat: serde_json::Value = serde_json::from_str(&super::local_overrides(false)).unwrap();
        assert_eq!(vr[flag], "True");
        assert!(flat.get(flag).is_none());
    }
}
