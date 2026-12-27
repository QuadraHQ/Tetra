use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Context, Result};

use super::process::find_program;
use super::session::Session;

const WAIT_INTERVAL: Duration = Duration::from_secs(1);
const TERMINALS: [(&str, &[&str]); 10] = [
    ("xdg-terminal-exec", &[]),
    ("kitty", &[]),
    ("foot", &[]),
    ("alacritty", &["-e"]),
    ("ghostty", &["-e"]),
    ("wezterm", &["start", "--"]),
    ("konsole", &["-e"]),
    ("gnome-terminal", &["--"]),
    ("ptyxis", &["--"]),
    ("xterm", &["-e"]),
];

fn lock_file() -> Result<File> {
    let directory = crate::log::state_dir();
    fs::create_dir_all(&directory).with_context(|| format!("creating {}", directory.display()))?;
    let path = directory.join("launcher.lock");
    File::options().create(true).truncate(false).write(true).open(&path).with_context(|| format!("opening {}", path.display()))
}

pub(super) fn mark_open() -> Result<File> {
    let file = lock_file()?;
    file.lock_shared().context("marking the launcher as open")?;
    Ok(file)
}

fn terminal(chosen: Option<OsString>, find: impl Fn(&str) -> Option<PathBuf>) -> Option<(PathBuf, &'static [&'static str])> {
    let chosen = chosen.and_then(|chosen| {
        let name = Path::new(&chosen).file_name()?.to_str()?.to_owned();
        let arguments = TERMINALS.iter().find(|(known, _)| *known == name).map_or(&["-e"][..], |(_, arguments)| arguments);
        Some((find(chosen.to_str()?)?, arguments))
    });
    chosen.or_else(|| TERMINALS.iter().find_map(|&(name, arguments)| Some((find(name)?, arguments))))
}

fn installed_terminal() -> Option<(PathBuf, &'static [&'static str])> {
    terminal(std::env::var_os("TERMINAL"), find_program)
}

pub(super) fn watch_for_the_end(windowed: bool) -> Result<()> {
    if !windowed {
        installed_terminal().context("found no terminal to reopen in; set TERMINAL to yours")?;
    }
    let mut command = Command::new(crate::directories::executable()?);
    command.arg("reopen").args(windowed.then_some("window")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    unsafe { command.pre_exec(|| if libc::setsid() < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }) };
    command.spawn().context("starting the watcher that reopens the launcher")?;
    Ok(())
}

pub fn reopen_when_roblox_closes(windowed: bool) -> Result<()> {
    while Session::running().is_some() {
        std::thread::sleep(WAIT_INTERVAL);
    }
    if lock_file()?.try_lock().is_err() {
        return Ok(());
    }
    if windowed {
        Command::new(crate::directories::executable()?).args(["gui", "--returning"]).spawn().context("reopening the launcher")?;
        return Ok(());
    }
    let (program, arguments) = installed_terminal().context("found no terminal to reopen in")?;
    Command::new(program).args(arguments).arg(crate::directories::executable()?).args(["tui", "--returning"]).spawn().context("reopening the launcher")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chosen_terminal_comes_before_the_installed_ones() {
        let installed = |name: &str| ["kitty", "xterm", "/opt/mine"].contains(&name).then(|| PathBuf::from(name));
        let found = |chosen: Option<&str>| terminal(chosen.map(OsString::from), installed).unwrap();
        assert_eq!(found(None), (PathBuf::from("kitty"), &[][..]));
        assert_eq!(found(Some("xterm")), (PathBuf::from("xterm"), &["-e"][..]));
        assert_eq!(found(Some("/opt/mine")), (PathBuf::from("/opt/mine"), &["-e"][..]));
        assert_eq!(found(Some("missing")), (PathBuf::from("kitty"), &[][..]));
        assert_eq!(terminal(None, |_| None), None);
    }
}
