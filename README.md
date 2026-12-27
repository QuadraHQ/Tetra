# Tetra

Tetra, formerly Quadra VR, is Quadra's Android runtime. It runs Roblox's x86_64
Android client in a Linux window, or in a VR headset through OpenXR with WiVRn,
SteamVR, or ALVR. Flat screen is the default; choose VR with `--vr` or by turning
off **flat screen** in the launcher. Headset output is still in development.

It is written from scratch. Other Android-on-Linux projects are used only as
black boxes to compare behaviour against, never as source.

## Quick start

Use x86_64 Linux with Vulkan drivers and a Wayland or X11 session. To build
from this checkout, install Rust nightly, a C compiler, CMake, pkg-config,
and the SDL3 development package (`SDL3-devel` on Void Linux or
`libsdl3-dev` on Debian).

```sh
cargo +nightly install --locked --path .
tetra tui /path/to/libroblox.so
```

You can also start the terminal launcher from the checkout with
`cargo +nightly run --locked -- tui /path/to/libroblox.so`. Select **Launch** to start Roblox. The launcher
stays open with logs, CPU usage across threads, and resident memory. While
Roblox runs, **Launch** becomes **Stop**. Press `e` to show only problems in the
logs.

Settings are grouped in the sidebar. The selected row explains itself, `•` marks
a changed value, and `r` restores the default.

| Page | Settings |
|---|---|
| Presets | Roblox default, performance, quality |
| Display | Flat screen, frame rate, vsync, fullscreen, window size, background fps |
| Performance | GameMode, memory limit, background saver, texture detail, grass, menu blur, dynamic resolution, antialiasing, MangoHud |
| VR | Render scale, desktop mirror, vibration, stick deadzone, hand direction, floating menu |
| Roblox | Theme, fps counter, usage stats, close on leave |
| Launcher | Update check, transparency |

Vsync, background fps, desktop mirror, vibration, stick deadzone, hand direction,
and close on leave apply while Roblox runs. The rest apply at the next launch.
The **display** frame rate follows the monitor on a flat screen and the headset
in VR.

To send other Roblox flags, put them in
`$XDG_CONFIG_HOME/tetra/flags.json`, or `~/.config/tetra/flags.json`.
They win over the settings above. A file with a mistake is ignored and the log
says why.

```json
{ "FFlagDebugDisplayFPS": true }
```

Open **Overlay** in the sidebar to choose which stats appear in the headset.
You can show fps, average and p99 frame time, process CPU and RAM, GPU load,
VRAM, GPU temperature, headset refresh, and per-eye resolution. The fps and
frame time graphs can show the last 10, 30, or 60 seconds. P99 frame time
summarizes the last five seconds of frame intervals.

GPU stats use NVIDIA NVML or AMD's driver counters when available. Intel i915,
Intel Xe, and other drivers that expose Linux DRM client counters can show
process GPU load and estimated resident process VRAM. GPU temperature requires
a driver sensor. Integrated GPUs that only use shared system memory have no
dedicated VRAM reading.

Overlay settings apply while VR is running. Look down to fade in the pinned
panel, or use **visibility** to keep it in view. You can also adjust the look
angle, horizontal position, size, background transparency, and Quadra logo.

**Clear Data** removes local Roblox app data after confirmation.

Use `tetra run /path/to/libroblox.so` for direct launch from a script or
another launcher. Running `tetra` in a terminal opens the launcher
without a library, so **Launch** is unavailable there.

The runtime does not download Roblox. Quadra installs it and passes the
library path. To run it yourself, unpack Roblox Android: the `libroblox.so` from
the x86_64 split APK, with the base APK's `assets/` folder beside it.

Tetra finds the places it hooks for VR when Roblox loads, so it is not tied to one
Roblox version. 2.748.1527, 2.749.1427 and 2.750.2046 are known to start. If a
later version changes something VR needs, Roblox starts on the flat screen and the
log says what was missing.

Quadra reuses an existing Quadra sign-in when available. Open an experience
and click **Play**. To switch experiences, use Roblox's **Leave** option to
return to the app. Game audio is still in development.

## Updates

Tagged releases are built by GitHub Actions and published on the
[Releases page](https://github.com/QuadraHQ/QuadraVR-Android/releases) with a
SHA-256 checksum. On every launch from the terminal launcher, Tetra
checks for a newer release, and if there is one it downloads it, verifies the
checksum, replaces itself and restarts. A failed check never stops the launch. Set `TETRA_NO_UPDATE=1`
to skip the check, or run `tetra update --check` or `tetra update`
yourself.

Version 0.4.0 renamed Quadra VR to Tetra. The first start moves settings and game
data from the `quadrahq-vr` folders to `tetra`, and environment variables now start
with `TETRA_`. Releases still carry the binary under its old name too, so 0.3
installs can update themselves.

To publish a release, bump `version` in `Cargo.toml`, then push a matching tag
such as `v0.4.0`.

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
tetra run /path/to/libroblox.so
tetra inspect /path/to/libroblox.so
tetra splash
```

The library path must have an `assets/` directory beside `libroblox.so`.
The window uses Wayland when
`WAYLAND_DISPLAY` is set and X11 otherwise.

`TETRA_NO_SPLASH=1` prints plain status lines. `TETRA_HIDDEN=1` runs without
showing a window, through X11.
`TETRA_TRACE_JNI=1` traces Java calls, and `TETRA_GDB=1` stops
with `SIGTRAP` immediately after mapping `libroblox.so`.

## License

MIT, like Quadra.
