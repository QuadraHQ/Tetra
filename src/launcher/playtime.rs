use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;

fn path() -> PathBuf {
    super::settings::config_dir().join("playtime.json")
}

pub(super) fn total() -> Duration {
    let seconds = fs::read(path()).ok().and_then(|stored| serde_json::from_slice(&stored).ok());
    Duration::from_secs(seconds.unwrap_or_default())
}

pub(super) fn add(session: Duration) -> Result<Duration> {
    let played = total() + session;
    super::settings::replace_file(&path(), &played.as_secs().to_string())?;
    Ok(played)
}

pub(super) fn describe(played: Duration) -> String {
    let minutes = played.as_secs() / 60;
    format!("played {}h {:02}m in total", minutes / 60, minutes % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_totals_stay_in_hours() {
        assert_eq!(describe(Duration::from_secs(59)), "played 0h 00m in total");
        assert_eq!(describe(Duration::from_secs(100 * 3600 + 5 * 60)), "played 100h 05m in total");
    }
}
