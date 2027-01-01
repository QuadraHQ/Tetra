#![feature(f128)]

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
compile_error!("Tetra runs on x86_64 and ARM64 only");

mod account;
mod android;
mod arch;
mod bionic;
mod checks;
mod cookie_store;
mod crash;
mod desktop_entry;
mod device;
mod directories;
mod discord;
mod gamemode;
mod inspect;
mod install;
mod jni;
mod launcher;
mod loading_screen;
mod loader;
mod log;
mod metrics;
mod mods;
mod options;
mod overlay;
mod runtime;
mod settings;
mod splash;
mod stubs;
#[cfg(all(feature = "arm64-translation", target_arch = "x86_64"))]
mod translation;
mod ui_font;
mod update;
mod user_settings;
mod vr_device;
mod window;
mod xr;
mod xr_controls;

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::splash::Splash;

const USAGE: &str = "Usage:
  tetra tui [libroblox.so]   open the terminal launcher (also the default in a terminal)
  tetra gui                  the launcher in a window
  tetra shortcut             add tetra to your app menu
  tetra install              download Roblox, or update it, from Google Play
  tetra install <apk>...     use your own APKs: files, a folder, or an .xapk, .apkm or .apks bundle
  tetra run [libroblox.so]   start the installed Roblox, or an unpacked APK (assets/ beside the library)
      --fps <n|display|unlimited>  frame rate limit (default: the monitor's or headset's rate)
      --vr                         play in a VR headset instead of on the desktop
      --place <id>                 join this place once Roblox is ready
  tetra open <link>          open a Roblox link in the launcher and join its place
  tetra inspect <lib.so>      list a library's imports and JNI entry points
  tetra update [--check]      install the latest release (--check only reports it)
  tetra splash [seconds]      show the loading screen (default 10 s)
  tetra splash --error <text> preview the failure screen
  tetra splash --frames <n>   print n still frames of one turn, no color
  tetra --help               show this help
  tetra --version            show the runtime version";

fn limit_cpu_cores(most: usize) {
    unsafe {
        let mut allowed: libc::cpu_set_t = std::mem::zeroed();
        if libc::sched_getaffinity(0, size_of::<libc::cpu_set_t>(), &mut allowed) != 0 {
            return;
        }
        let mut chosen: libc::cpu_set_t = std::mem::zeroed();
        for core in (0..libc::CPU_SETSIZE as usize).filter(|&core| libc::CPU_ISSET(core, &allowed)).take(most) {
            libc::CPU_SET(core, &mut chosen);
        }
        if libc::sched_setaffinity(0, size_of::<libc::cpu_set_t>(), &chosen) == 0 {
            log!("settings: using at most {most} processor cores");
        }
    }
}

fn launch(library: &Path, check_headset: bool) -> Result<()> {
    if let Some(most) = launcher::live().most_cpu_cores() {
        limit_cpu_cores(most);
    }
    arch::randomize_stack_guard()?;
    let splash = Splash::start("starting Roblox Android");
    if launcher::is_child() && update::at_launch(&splash) {
        drop(splash);
        return update::restart();
    }
    let prepared = || -> Result<_> {
        let data_lock = launcher::lock_data(false)?;
        let library = library.canonicalize().with_context(|| format!("could not open {}", library.display()))?;
        checks::run(&splash, check_headset)?;
        Ok((library, data_lock))
    };
    match prepared() {
        Ok((library, _data_lock)) => {
            discord::start();
            window::run(library, splash)
        }
        Err(error) => {
            splash.fail(&format!("{error:#}"));
            Err(error)
        }
    }
}

fn main() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), None | Some("tui" | "gui" | "shortcut" | "run" | "install" | "open" | "launcher-clear-data" | "launcher-clear-cache")) {
        directories::adopt_quadra_vr()?;
    }
    match args.as_slice() {
        [] if (launcher::available() || launcher::gui::available()) && std::env::var_os("TETRA_NO_SPLASH").is_none() => return launcher::open(),
        [command] if command == "shortcut" => return launcher::add_shortcut(),
        [command] if command == "tui" => return launcher::run(None, launcher::Start::Menu),
        [command, library] if command == "tui" && library != "--returning" => return launcher::run(Some(Path::new(library).to_path_buf()), launcher::Start::Menu),
        [command, link] if command == "open" => return launcher::run(None, launcher::Start::Roblox(desktop_entry::place_in_link(link))),
        [command, returning] if command == "tui" && returning == "--returning" => return launcher::run(None, launcher::Start::Returning),
        [command] if command == "reopen" => return launcher::reopen_when_roblox_closes(false),
        [command, window] if command == "reopen" && window == "window" => return launcher::reopen_when_roblox_closes(true),
        [command] if command == "gui" => return launcher::gui::run(None, launcher::Start::Menu),
        [command, returning] if command == "gui" && returning == "--returning" => return launcher::gui::run(None, launcher::Start::Returning),
        [command, open, link] if command == "gui" && open == "open" => return launcher::gui::run(None, launcher::Start::Roblox(desktop_entry::place_in_link(link))),
        [command, library] if command == "gui" => return launcher::gui::run(Some(Path::new(library).to_path_buf()), launcher::Start::Menu),
        [command] if command == "launcher-clear-data" => return launcher::clear(launcher::ALL_DATA),
        [command] if command == "launcher-clear-cache" => return launcher::clear(launcher::CACHE),
        _ => {}
    }
    if let Some(at) = args.iter().position(|a| a == "--fps" || a.starts_with("--fps=")) {
        let value = match args[at].strip_prefix("--fps=") {
            Some(value) => value.to_string(),
            None if at + 1 < args.len() => args.remove(at + 1),
            None => bail!("--fps needs a value\n{USAGE}"),
        };
        args.remove(at);
        options::set_fps_limit(options::FpsLimit::parse(&value)?);
    }
    let vr = options::take_vr_choice(&mut args, std::env::var_os("QUADRAHQ_VR_LAUNCHER_CHILD").is_some())?;
    if vr && !arch::SUPPORTS_VR {
        log!("vr: warning: VR does not work on {} yet; starting on the desktop", arch::NAME);
    }
    let vr = vr && arch::SUPPORTS_VR;
    options::set_vr(vr);
    if vr {
        log!("vr: {}", launcher::VR_WARNING);
    }
    if let Some(at) = args.iter().position(|a| a == "--place") {
        let Some(value) = args.get(at + 1).cloned() else { bail!("--place needs a place id\n{USAGE}") };
        let place: i64 = value.parse().ok().filter(|id| *id > 0).with_context(|| format!("{value} is not a place id"))?;
        args.drain(at..at + 2);
        options::set_place(place);
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["run", path] => launch(Path::new(path), vr),
        ["run"] => {
            let installed = install::chosen(launcher::live().use_previous_roblox()).context("Roblox is not installed; run tetra install first")?;
            launch(&installed.library, vr)
        }
        ["install", sources @ ..] => install::run_command(&sources.iter().map(PathBuf::from).collect::<Vec<_>>()),
        ["inspect", path] => inspect::run(Path::new(path)),
        ["-h" | "--help" | "help"] => {
            println!("{USAGE}");
            Ok(())
        }
        ["-V" | "--version"] => {
            println!("tetra {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        ["update"] => update::run_command(false),
        ["update", "--check"] => update::run_command(true),
        ["splash", "--frames", n] => {
            let n: usize = n.parse()?;
            for i in 0..n {
                let angle = i as f32 / n as f32 * std::f32::consts::TAU;
                println!("--- frame {i} ({:.0} deg) ---", angle.to_degrees());
                for line in splash::frame(angle, "loading libroblox.so", 80, false) {
                    println!("{}", line.trim_end());
                }
            }
            Ok(())
        }
        ["splash", "--error", message] => {
            let splash = Splash::start("checking memory and disk space");
            std::thread::sleep(Duration::from_secs(2));
            splash.fail(message);
            Ok(())
        }
        ["splash", rest @ ..] => {
            let secs: f32 = rest.first().map(|s| s.parse()).transpose()?.unwrap_or(10.0);
            let splash = Splash::start("loading libroblox.so");
            for step in 0..=50 {
                splash.set_progress(step as f32 / 50.0);
                if step == 25 {
                    splash.set_status("starting the Roblox engine");
                }
                std::thread::sleep(Duration::from_secs_f32(secs / 50.0));
            }
            splash.finish();
            Ok(())
        }
        _ => bail!("{USAGE}"),
    }
}
