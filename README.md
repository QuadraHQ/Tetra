# Tetra

Tetra, formerly Quadra VR, is Quadra's Android runtime. It runs Roblox's
Android client on x86_64 and ARM64 Linux, in a Linux window, or in a VR headset through OpenXR with WiVRn,
SteamVR, or ALVR. It plays on the desktop by default; choose VR with `--vr` or by turning
on **vr** on the launcher's VR page, which asks you to confirm first. VR is experimental and may be buggy.

It is written from scratch. Other Android-on-Linux projects are used only as
black boxes to compare behaviour against, never as source.

## Quick start

Use x86_64 or ARM64 Linux with Vulkan drivers, SDL3 and a Wayland or X11 session. Install
the newest release with:

```sh
curl -fsSL https://raw.githubusercontent.com/QuadraHQ/Tetra/main/install.sh | bash
```

It checks the download, puts `tetra` in `~/.local/bin` and asks whether to install
[Quadra](https://github.com/QuadraHQ/Quadra) as well, using Quadra's own installer. Answer ahead of
time with `--quadra` or `--no-quadra` after `bash -s --`. Run it again to update.

ARM64 support is new and has only been tested in emulation. It plays on the desktop;
VR needs an x86_64 computer for now.

To build from this checkout, install Rust nightly, a C compiler, CMake, pkg-config,
and the SDL3 development package (`SDL3-devel` on Void Linux or
`libsdl3-dev` on Debian).

```sh
cargo +nightly install --locked --path .
tetra
```

You can also start the terminal launcher from the checkout with
`cargo +nightly run --locked`. Select **Install Roblox** once, then **Launch**. The launcher
stays open with logs, CPU usage across threads, and resident memory. While
Roblox runs, **Launch** becomes **Stop**. Press `e` to show only problems in the
logs.

Once Roblox has started you can press `q` or close the terminal, and Roblox keeps
running. Open `tetra` again to see its status, logs and session time, or to stop it.

Tetra opens its launcher in a window. The installer adds it to your app menu on a
first install, unless you pass `--no-shortcut`; `tetra shortcut` adds it later.
To use the terminal launcher instead, set **opens as** to `terminal` on the
launcher page, or run `tetra tui`. Without a display, Tetra uses the terminal.

The window can be resized, and **interface size** (or ctrl plus, minus and 0)
makes everything in it bigger or smaller.

The **while playing** setting on the launcher page can do this for you: `close`
quits the launcher once Roblox is running, and `reopen after` also opens it again
in a new terminal window when Roblox closes. It uses `$TERMINAL` if set.

Settings are grouped in the sidebar. The selected row explains itself, `•` marks
a changed value, and `r` restores the default.

| Page | Settings |
|---|---|
| Presets | Roblox default, performance, quality |
| Display | Frame rate, vsync, fullscreen, window size, background fps, graphics card, system scaling |
| Performance | GameMode, memory limit, background saver, processor cores, MangoHud |
| Graphics | Texture detail, grass, menu blur, dynamic resolution, antialiasing, model detail, fixed quality, lighting updates, gray sky |
| In game | Roblox's own settings: graphics quality, volume, camera, movement, sensitivity, chat, player list, text size, VR comfort and more |
| Overlay | The performance panel on the desktop and in the headset |
| VR | VR on or off, render scale, desktop mirror, vibration, stick deadzone, hand direction, floating menu |
| Roblox | Version, theme, fps counter, usage stats, block telemetry, Discord status, close on leave |
| Mods | Cursor, font, mods folder |
| Launcher | Start Roblox on open, app menu entry, Roblox links, accent, animation, logo, borders, compact, update check, transparency |
| Advanced | Launch wrapper, environment variables, fast flags, custom cursor and font files |

Vsync, background fps, desktop mirror, vibration, stick deadzone, hand direction,
close on leave, block telemetry and the overlay apply while Roblox runs. The rest apply at the next launch.
The **display** frame rate follows the monitor on a flat screen and the headset
in VR.

**In game** settings start as `in roblox`, which leaves your choice in Roblox alone.
Anything else is written to Roblox's settings file at every launch, so it wins over
what you change inside Roblox. Going back to `in roblox` keeps the last value until
you change it in Roblox.

**Mods** never touch the installed Roblox. Tetra starts it from a linked copy of its
files with yours in place. The mods folder is `~/.config/tetra/mods` and mirrors
Roblox's `content` folder, for example `textures/Cursors/KeyboardMouse/ArrowCursor.png`.
Name a file like `sky_Delete.png` to remove Roblox's `sky.png`.

The launch wrapper and environment variables on **Advanced** apply when Roblox is
started from the launcher, not with `tetra run`.

To send Roblox flags, type them under **Advanced** or put them in
`$XDG_CONFIG_HOME/tetra/flags.json`, or `~/.config/tetra/flags.json`.
They win over the settings above. A file with a mistake is ignored and the log
says why.

```json
{ "FFlagDebugDisplayFPS": true }
```

Open **Overlay** in the sidebar to choose which stats the performance panel shows.
You can show fps, average and p99 frame time, process CPU and RAM, GPU load,
VRAM, GPU temperature, refresh rate, and resolution. The fps and
frame time graphs can show the last 10, 30, or 60 seconds. P99 frame time
summarizes the last five seconds of frame intervals.

GPU stats use NVIDIA NVML or AMD's driver counters when available. Intel i915,
Intel Xe, and other drivers that expose Linux DRM client counters can show
process GPU load and estimated resident process VRAM. GPU temperature requires
a driver sensor. Integrated GPUs that only use shared system memory have no
dedicated VRAM reading.

On the desktop the panel sits at the bottom left of the window. Use **desktop edge**
and **position** to move it, or turn **overlay** off. In the headset, look down to
fade in the pinned panel, or use **visibility** to keep it in view, and adjust the
look angle. Size, background transparency, and the Quadra logo apply to both.

**Clear Cache** removes only files Roblox can download again. **Clear Data** removes local Roblox app data after confirmation.

## Getting Roblox

Choose **Install Roblox** in the launcher, or use the command line:

| Source | Command |
|---|---|
| Download the latest from Google Play | `tetra install` |
| Your own APKs | `tetra install Roblox.xapk`, `tetra install base.apk config.x86_64.apk`, or `tetra install folder/` |

Downloads use links from [Quadra's manifest server](https://github.com/QuadraHQ/manifest).
Your own files can be a single `.apk`, the main APK with the split for your processor, a folder
holding them, or an `.xapk`, `.apkm` or `.apks` bundle. They must match your
processor: `x86_64`, or `arm64-v8a` on ARM64 and in the
[ARM64 translation build](#arm64-roblox-on-x86_64). Both kinds must carry
Roblox's own signature, so modified APKs are refused.

The version installed last is used and the one before it is kept. If an update causes
trouble, set **version** to `previous` on the Roblox page. The launcher says when a
newer Roblox is available but never installs it by itself.

`tetra run` starts the installed Roblox without the launcher. To use files you unpacked
yourself, pass the library with its `assets/` folder beside it: `tetra run
/path/to/libroblox.so` or `tetra tui /path/to/libroblox.so`.

Tetra finds the places it hooks for VR when Roblox loads, so it is not tied to one
Roblox version. 2.748.1527, 2.749.1427 and 2.750.2046 are known to start. If a
later version changes something VR needs, Roblox starts on the flat screen and the
log says what was missing.

Quadra reuses an existing Quadra sign-in when available. Open an experience
and click **Play**. To switch experiences, use Roblox's **Leave** option to
return to the app. Game audio is still in development.

## Updates

Tagged releases are built by GitHub Actions and published on the
[Releases page](https://github.com/QuadraHQ/Tetra/releases) with a
SHA-256 checksum. On every launch from the terminal launcher, Tetra
checks for a newer release, and if there is one it downloads it, verifies the
checksum, replaces itself and restarts. A failed check never stops the launch. Set `TETRA_NO_UPDATE=1`
to skip the check, or run `tetra update --check` or `tetra update`
yourself.

Version 0.4.0 renamed Quadra VR to Tetra. The first start moves settings and game
data from the `quadrahq-vr` folders to `tetra`, and environment variables now start
with `TETRA_`. Since 0.4.1, releases carry only the `tetra` binary, so 0.3 installs
cannot update themselves and need a fresh download.

To publish a release, bump `version` in `Cargo.toml`, then push a matching tag
such as `v0.4.2`.

## ARM64 Roblox on x86_64

An optional build runs ARM64 Android libraries, such as the Meta Quest build of Roblox, on an
x86_64 computer. It translates them with [Microlift](https://github.com/microlift/microlift) and is
experimental. Releases after 0.4.5 carry it as `tetra-x86_64-linux-arm64-translation`, and it updates
itself to the same kind of build. To build it yourself:

```sh
cargo +nightly build --release --locked --features arm64-translation
target/release/tetra install <Quest APK>
target/release/tetra run --vr
```

The Quest APK holds its own ARM64 library, so it needs no split. It is kept beside the build from
Google Play, even when both have the same version number, and the one installed last is used. Run
`tetra install` to go back to Google Play's.

The first start takes over a minute while Tetra translates the code it needs. It saves the result in
`$XDG_CACHE_HOME/tetra/translation`, about 450 MB, so later starts take seconds. The next start or
two may still translate a little more. You can delete that folder at any time; Tetra makes it again.
Set `TETRA_TRACE_CALLS` to part of a name, such as `!xr`, to log matching calls out of the
translated code.

Microlift is GPL-3.0, so a program built with this feature is covered by the GPL. The default build
does not include it.

## Troubleshooting

- Runtime logs are in `$XDG_STATE_HOME/tetra/logs/latest.log`, or
  `~/.local/state/tetra/logs/latest.log`. Set
  `TETRA_ROBLOX_LOGS=1` to enable Roblox's engine log channels. Those logs
  are under `$XDG_DATA_HOME/tetra/files/appData/logs/`, or under
  `~/.local/share/tetra/files/appData/logs/`.
- When testing a join, look for `submitted the game launch` and check that
  the experience renders and responds to input. Run
  `cargo +nightly test --locked` to check the runtime from the checkout.

## Stages

| Stage | Goal | Done when |
|---|---|---|
| 0 | Scaffold, APK fetch/unpack, import-surface inspection | The bionic/NDK surface is known (`docs/surface/`) |
| 1 | Android ELF loader and bionic libc/libm/libdl/liblog shims | `JNI_OnLoad` in `libroblox.so` returns |
| 2 | Minimal JNI VM and the Java classes Roblox calls back into | The engine initialises and logs |
| 3 | Window, input, Vulkan through `VK_KHR_android_surface` | The Roblox app renders flat |
| 4 | Audio, sign-in (Quadra's saved cookie), joining games | A game is playable flat |
| 5 | OpenXR output and controller input | Playable in a headset |
| 6 | Quadra launcher integration | Shipped behind Quadra's VR switch |

## Progress

- Stage 0: done.
- Stage 1: done. `JNI_OnLoad` returns JNI 1.6.
- Stage 2: done. Client settings apply, the task scheduler and engine start, and the data model is created.
- Stage 3: the Roblox app renders in a window on Wayland and X11 through Vulkan. Mouse, keyboard, and text input are forwarded.
- Stage 4: saved sign-in and the JNI game handoff are implemented. Audio support is still in development.
- Stage 5: Roblox VR runs in the headset through OpenXR (tested with WiVRn and a Quest 2): head tracking, both eyes, controllers, buttons, hand haptics, and a desktop mirror of the left eye. `--vr` turns it on; `TETRA_EMULATE=1` runs the VR device without a headset.

## Tools

```sh
tetra --help
tetra --version
tetra install
tetra run
tetra open "roblox://placeId=1818"
tetra inspect /path/to/libroblox.so
tetra splash
```

The window uses Wayland when
`WAYLAND_DISPLAY` is set and X11 otherwise.

`TETRA_NO_SPLASH=1` prints plain status lines. `TETRA_HIDDEN=1` runs without
showing a window, through X11.
`TETRA_TRACE_JNI=1` traces Java calls, and `TETRA_GDB=1` stops
with `SIGTRAP` immediately after mapping `libroblox.so`.

## License

See [LICENSE.md](LICENSE.md).
