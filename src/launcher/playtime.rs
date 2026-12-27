use std::fs;
use std::path::PathBuf;
use std::sync::Once;
use std::time::Duration;

use anyhow::Result;

const COUNT_INTERVAL: Duration = Duration::from_secs(20);

fn path() -> PathBuf {
    super::settings::config_dir().join("playtime.json")
}

pub(super) fn total() -> Duration {
    let seconds = fs::read(path()).ok().and_then(|stored| serde_json::from_slice(&stored).ok());
    Duration::from_secs(seconds.unwrap_or_default())
}

pub(super) fn count_while_running() {
    static COUNTING: Once = Once::new();
    COUNTING.call_once(|| {
        std::thread::spawn(|| {
            loop {
                std::thread::sleep(COUNT_INTERVAL);
                if let Err(error) = add(COUNT_INTERVAL) {
                    crate::log!("warning: could not save the playtime ({error:#})");
                    return;
                }
            }
        });
    });
}

fn add(session: Duration) -> Result<()> {
    super::settings::replace_file(&path(), &(total() + session).as_secs().to_string())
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
