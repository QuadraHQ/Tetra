use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

const MENU: &str = "org.quadrahq.Tetra.desktop";
const LINKS: &str = "org.quadrahq.Tetra.links.desktop";
pub const ICON_PNG: &[u8] = include_bytes!("../data/icons/quadra.png");
const ICON_FILE: &str = "icons/hicolor/256x256/apps/org.quadrahq.Tetra.png";
const LINK_TYPES: [&str; 2] = ["x-scheme-handler/roblox", "x-scheme-handler/roblox-player"];

fn icon() -> PathBuf {
    crate::directories::data_home().join(ICON_FILE)
}

fn install_icon() -> Result<()> {
    let path = icon();
    let write = || fs::create_dir_all(path.parent().unwrap_or(&path)).and_then(|()| fs::write(&path, ICON_PNG));
    write().with_context(|| format!("writing {}", path.display()))
}

fn directory() -> PathBuf {
    crate::directories::data_home().join("applications")
}

fn quoted(path: &Path) -> String {
    let escaped = path.to_string_lossy().replace('\\', "\\\\\\\\").replace('"', "\\\\\"").replace('`', "\\\\`").replace('$', "\\\\$").replace('%', "%%");
    format!("\"{escaped}\"")
}

fn entry(executable: &Path, arguments: &str, terminal: bool, extra: &str) -> String {
    format!("[Desktop Entry]\nType=Application\nName=tetra\nComment=Play Roblox for Android on Linux\nExec={}{arguments}\nIcon={}\nTerminal={terminal}\nCategories=Game;\n{extra}", quoted(executable), icon().display())
}

fn write_or_remove(name: &str, wanted: Option<String>) -> Result<()> {
    let path = directory().join(name);
    let outcome = match wanted {
        Some(contents) => fs::create_dir_all(directory()).and_then(|()| fs::write(&path, contents)),
        None => fs::remove_file(&path).or_else(|error| if error.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(error) }),
    };
    outcome.with_context(|| format!("changing {}", path.display()))
}

pub fn set_menu_entry(enabled: bool, window: bool) -> Result<()> {
    let executable = crate::directories::executable()?;
    if enabled {
        install_icon()?;
    }
    write_or_remove(MENU, enabled.then(|| entry(&executable, if window { " gui" } else { " tui" }, !window, "")))
}

pub fn set_link_handler(enabled: bool, window: bool) -> Result<()> {
    let executable = crate::directories::executable()?;
    let extra = format!("NoDisplay=true\nMimeType={};\n", LINK_TYPES.join(";"));
    if enabled {
        install_icon()?;
    }
    write_or_remove(LINKS, enabled.then(|| entry(&executable, if window { " gui open %u" } else { " open %u" }, !window, &extra)))?;
    if enabled {
        let status = Command::new("xdg-mime").arg("default").arg(LINKS).args(LINK_TYPES).stdout(Stdio::null()).stderr(Stdio::null()).status();
        if !status.is_ok_and(|status| status.success()) {
            write_or_remove(LINKS, None)?;
            bail!("could not open Roblox links with Tetra; install xdg-utils");
        }
    }
    Ok(())
}

pub fn place_in_link(link: &str) -> Option<i64> {
    let decoded = link.replace("%3D", "=").replace("%3d", "=").replace("%26", "&").replace("%3F", "?").replace("%3f", "?").replace("%2F", "/").replace("%2f", "/").to_ascii_lowercase();
    ["placeid=", "/games/"].iter().find_map(|mark| {
        let digits: String = decoded.split_once(mark)?.1.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok().filter(|place| *place > 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_name_their_place() {
        for link in [
            "roblox://experiences/start?placeId=1818",
            "roblox://placeId=1818&launchData=a",
            "roblox-player:1+launchmode:play+gameinfo:x+placelauncherurl:https%3A%2F%2Fwww.roblox.com%2FGame%2FPlaceLauncher.ashx%3Frequest%3DRequestGame%26placeId%3D1818%26isPlayTogetherGame%3Dfalse",
            "https://www.roblox.com/games/1818/Crossroads",
        ] {
            assert_eq!(place_in_link(link), Some(1818), "{link}");
        }
        assert_eq!(place_in_link("roblox://navigation/home"), None);
        assert_eq!(place_in_link("roblox://placeId=0"), None);
    }

    #[test]
    fn the_command_survives_an_awkward_path() {
        assert!(entry(Path::new("/home/a b/tetra"), " tui", true, "").contains("Exec=\"/home/a b/tetra\" tui\n"));
        assert_eq!(quoted(Path::new("/50%")), "\"/50%%\"");
    }
}
