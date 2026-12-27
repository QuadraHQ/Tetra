use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{Context, Result};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::platform::x11::EventLoopBuilderExtX11;
use winit::platform::scancode::PhysicalKeyExtScancode;
use winit::window::{CursorGrabMode, Fullscreen, Window, WindowId};

use crate::log;

#[derive(Clone, Copy, Debug)]
pub enum SurfaceKind {
    Xlib { display: usize, window: u64 },
    Xcb { connection: usize, window: u32 },
    Wayland { display: usize, surface: usize },
}

pub struct NativeSurface {
    pub kind: SurfaceKind,
    width: AtomicU32,
    height: AtomicU32,
    scale_bits: AtomicU32,
    refresh_millihertz: AtomicU32,
}

impl NativeSurface {
    pub fn size(&self) -> (u32, u32) {
        (self.width.load(Ordering::Relaxed), self.height.load(Ordering::Relaxed))
    }

    pub fn refresh_rate(&self) -> f32 {
        self.refresh_millihertz.load(Ordering::Relaxed) as f32 / 1000.0
    }

    pub fn scale(&self) -> f32 {
        f32::from_bits(self.scale_bits.load(Ordering::Relaxed))
    }

    fn resize(&self, width: u32, height: u32) {
        self.width.store(width, Ordering::Relaxed);
        self.height.store(height, Ordering::Relaxed);
    }
}

#[derive(Clone, Debug)]
pub enum InputEvent {
    Resized { width: u32, height: u32 },
    MouseMove { x: f32, y: f32, dx: f32, dy: f32 },
    MouseButton { x: f32, y: f32, pressed: bool, button: i32 },
    MouseWheel { x: f32, y: f32, delta: f32 },
    Key { pressed: bool, scancode: i32, keycode: i32, repeat: bool },
    DismissVrSettingsMenu,
    Text(String),
    LaunchGame(String),
    ExperienceEnded(Option<i32>),
    Task(fn() -> anyhow::Result<()>),
    Closed,
}

const DEFAULT_REFRESH_MILLIHERTZ: u32 = 60_000;

static SURFACE: OnceLock<Arc<NativeSurface>> = OnceLock::new();
static QUEUE: Mutex<VecDeque<InputEvent>> = Mutex::new(VecDeque::new());
static FOCUSED: AtomicBool = AtomicBool::new(false);
static ROBLOX_LOCKS_MOUSE: AtomicBool = AtomicBool::new(false);
const RIGHT_BUTTON: i32 = 1;
static WAKE_FD: OnceLock<i32> = OnceLock::new();

pub fn surface() -> Option<Arc<NativeSurface>> {
    SURFACE.get().cloned()
}

pub fn wake_fd() -> i32 {
    *WAKE_FD.get_or_init(|| unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) })
}

pub fn focused() -> bool {
    FOCUSED.load(Ordering::Relaxed)
}

pub fn set_mouse_lock(locked: bool) {
    if ROBLOX_LOCKS_MOUSE.swap(locked, Ordering::Relaxed) != locked {
        crate::loading_screen::wake();
    }
}

fn enqueue(queue: &mut VecDeque<InputEvent>, event: InputEvent) -> bool {
    if let InputEvent::MouseMove { x, y, dx, dy } = event
        && let Some(InputEvent::MouseMove { x: last_x, y: last_y, dx: total_x, dy: total_y }) = queue.back_mut()
    {
        (*last_x, *last_y) = (x, y);
        *total_x += dx;
        *total_y += dy;
        return false;
    }
    queue.push_back(event);
    queue.len() == 1
}

fn push(event: InputEvent) {
    if !enqueue(&mut QUEUE.lock().unwrap_or_else(|e| e.into_inner()), event) {
        return;
    }
    let one: u64 = 1;
    unsafe { libc::write(wake_fd(), (&one as *const u64).cast(), 8) };
}

pub fn run_on_ui_thread(task: fn() -> anyhow::Result<()>) {
    push(InputEvent::Task(task));
}

pub fn dismiss_vr_settings_menu() {
    push(InputEvent::DismissVrSettingsMenu);
}

pub fn launch_game(payload: String) {
    push(InputEvent::LaunchGame(payload));
}

pub fn experience_ended(error: Option<i32>) {
    push(InputEvent::ExperienceEnded(error));
}

pub fn drain() -> Vec<InputEvent> {
    let mut counter = 0u64;
    unsafe { libc::read(wake_fd(), (&mut counter as *mut u64).cast(), 8) };
    QUEUE.lock().unwrap_or_else(|e| e.into_inner()).drain(..).collect()
}

fn surface_kind(window: &Window) -> Result<SurfaceKind> {
    let display = window.display_handle()?.as_raw();
    let handle = window.window_handle()?.as_raw();
    Ok(match (display, handle) {
        (RawDisplayHandle::Wayland(d), RawWindowHandle::Wayland(w)) => {
            SurfaceKind::Wayland { display: d.display.as_ptr() as usize, surface: w.surface.as_ptr() as usize }
        }
        (RawDisplayHandle::Xlib(d), RawWindowHandle::Xlib(w)) => {
            SurfaceKind::Xlib { display: d.display.map_or(0, |p| p.as_ptr() as usize), window: w.window }
        }
        (RawDisplayHandle::Xcb(d), RawWindowHandle::Xcb(w)) => {
            SurfaceKind::Xcb { connection: d.connection.map_or(0, |p| p.as_ptr() as usize), window: w.window.get() }
        }
        other => anyhow::bail!("unsupported window system {other:?}"),
    })
}

struct App {
    library: PathBuf,
    splash: Option<crate::splash::Splash>,
    window: Option<Arc<Window>>,
    loading_screen: Option<crate::loading_screen::LoadingScreen>,
    cursor: PhysicalPosition<f64>,
    startup_error: Option<anyhow::Error>,
    held: Held,
    grabbed: bool,
}

#[derive(Default)]
struct Held {
    keys: Vec<(i32, i32)>,
    buttons: Vec<i32>,
}

impl Held {
    fn key(&mut self, pressed: bool, scancode: i32, keycode: i32) {
        self.keys.retain(|&(_, held)| held != keycode);
        if pressed {
            self.keys.push((scancode, keycode));
        }
    }

    fn button(&mut self, pressed: bool, button: i32) {
        self.buttons.retain(|&held| held != button);
        if pressed {
            self.buttons.push(button);
        }
    }

    fn releases(&mut self, x: f32, y: f32) -> Vec<InputEvent> {
        let keys = self.keys.drain(..).map(|(scancode, keycode)| InputEvent::Key { pressed: false, scancode, keycode, repeat: false });
        let buttons = self.buttons.drain(..).map(|button| InputEvent::MouseButton { x, y, pressed: false, button });
        keys.chain(buttons).collect()
    }
}

impl App {
    fn cursor(&self) -> (f32, f32) {
        (self.cursor.x as f32, self.cursor.y as f32)
    }

    fn pointer(&self) -> (f32, f32) {
        match &self.window {
            Some(window) if ROBLOX_LOCKS_MOUSE.load(Ordering::Relaxed) => {
                let size = window.inner_size();
                (size.width as f32 / 2.0, size.height as f32 / 2.0)
            }
            _ => self.cursor(),
        }
    }

    fn update_grab(&mut self) {
        let Some(window) = &self.window else { return };
        let turning = ROBLOX_LOCKS_MOUSE.load(Ordering::Relaxed) || self.held.buttons.contains(&RIGHT_BUTTON);
        let wanted = turning && focused() && self.loading_screen.is_none();
        if wanted == self.grabbed {
            return;
        }
        let outcome = if wanted {
            window.set_cursor_grab(CursorGrabMode::Locked).or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined))
        } else {
            window.set_cursor_grab(CursorGrabMode::None)
        };
        match outcome {
            Ok(()) => self.grabbed = wanted,
            Err(error) => log!("window: could not lock the mouse ({error})"),
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let settings = crate::launcher::live();
        let (width, height) = settings.window_size();
        let attributes = Window::default_attributes().with_title("Tetra").with_visible(!hidden()).with_inner_size(LogicalSize::new(width, height)).with_fullscreen(settings.fullscreen.then_some(Fullscreen::Borderless(None)));
        let window = match event_loop.create_window(attributes) {
            Ok(window) => Arc::new(window),
            Err(error) => {
                self.startup_error = Some(anyhow::Error::new(error).context("could not open the Roblox window"));
                event_loop.exit();
                return;
            }
        };
        let kind = match surface_kind(&window) {
            Ok(kind) => kind,
            Err(error) => {
                self.startup_error = Some(error);
                event_loop.exit();
                return;
            }
        };
        let size = window.inner_size();
        log!("window: {}x{} on {kind:?}", size.width, size.height);
        let _ = SURFACE.set(Arc::new(NativeSurface {
            kind,
            width: AtomicU32::new(size.width),
            height: AtomicU32::new(size.height),
            scale_bits: AtomicU32::new((window.scale_factor() as f32).to_bits()),
            refresh_millihertz: AtomicU32::new(
                window.current_monitor().and_then(|m| m.refresh_rate_millihertz()).unwrap_or(DEFAULT_REFRESH_MILLIHERTZ),
            ),
        }));
        let library = self.library.clone();
        let splash = self.splash.take().unwrap_or_else(|| crate::splash::Splash::start("loading libroblox.so"));
        let started = std::thread::Builder::new()
            .name("AndroidUI".into())
            .spawn(move || {
                if let Err(error) = crate::runtime::run(&library, splash) {
                    log!("runtime: {error:#}");
                    std::process::exit(1);
                }
            });
        if let Err(error) = started {
            self.startup_error = Some(anyhow::Error::new(error).context("could not start the Roblox runtime thread"));
            event_loop.exit();
            return;
        }
        self.loading_screen = crate::loading_screen::LoadingScreen::new(window.clone());
        window.set_cursor_visible(self.loading_screen.is_some());
        window.request_redraw();
        self.window = Some(window);
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, _event: ()) {
        if !crate::loading_screen::showing() && self.loading_screen.take().is_some() {
            log!("loading screen: handing the window to Roblox");
            if let Some(window) = &self.window {
                window.set_cursor_visible(false);
            }
        }
        crate::loading_screen::confirm_released();
        self.update_grab();
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event
            && self.grabbed
        {
            let (x, y) = self.pointer();
            push(InputEvent::MouseMove { x, y, dx: dx as f32, dy: dy as f32 });
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.loading_screen.is_some() {
            if let Some(window) = &self.window {
                window.request_redraw();
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(std::time::Instant::now() + crate::loading_screen::FRAME_INTERVAL));
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }

    fn window_event(&mut self, _event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested if crate::loading_screen::showing() => {
                log!("runtime: window closed while loading");
                crate::launcher::report_closed();
                unsafe { libc::_exit(0) };
            }
            WindowEvent::CloseRequested => push(InputEvent::Closed),
            WindowEvent::RedrawRequested => {
                if let Some(screen) = self.loading_screen.as_mut() {
                    screen.draw();
                }
            }
            WindowEvent::Resized(size) => {
                if let Some(surface) = SURFACE.get() {
                    surface.resize(size.width, size.height);
                }
                push(InputEvent::Resized { width: size.width, height: size.height });
            }
            WindowEvent::Focused(focused) => {
                FOCUSED.store(focused, Ordering::Relaxed);
                if !focused {
                    let (x, y) = self.cursor();
                    self.held.releases(x, y).into_iter().for_each(push);
                }
                self.update_grab();
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(surface) = SURFACE.get() {
                    surface.scale_bits.store((scale_factor as f32).to_bits(), Ordering::Relaxed);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let (old_x, old_y) = self.cursor();
                self.cursor = position;
                let (x, y) = self.cursor();
                if !self.grabbed {
                    push(InputEvent::MouseMove { x, y, dx: x - old_x, dy: y - old_y });
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => 1,
                    MouseButton::Right => 2,
                    MouseButton::Middle => 4,
                    _ => return,
                };
                let (x, y) = self.pointer();
                self.held.button(state == ElementState::Pressed, button - 1);
                push(InputEvent::MouseButton { x, y, pressed: state == ElementState::Pressed, button: button - 1 });
                self.update_grab();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let delta = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => (p.y / 40.0) as f32,
                };
                let (x, y) = self.pointer();
                push(InputEvent::MouseWheel { x, y, delta });
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let Some(keycode) = crate::android::keycodes::from_winit(event.physical_key) {
                    let scancode = event.physical_key.to_scancode().unwrap_or(0) as i32;
                    let pressed = event.state == ElementState::Pressed;
                    self.held.key(pressed, scancode, keycode);
                    push(InputEvent::Key { pressed, scancode, keycode, repeat: event.repeat });
                }
                if event.state == ElementState::Pressed
                    && let Some(text) = event.text.as_ref().filter(|t| t.chars().all(|c| !c.is_control()))
                {
                    push(InputEvent::Text(text.to_string()));
                }
            }
            _ => {}
        }
    }
}

fn hidden() -> bool {
    std::env::var_os("TETRA_HIDDEN").is_some()
}

fn event_loop() -> Result<EventLoop<()>> {
    let mut builder = EventLoop::builder();
    if hidden() {
        builder.with_x11();
    }
    builder.build().context("could not connect to Wayland or X11")
}

pub fn run(library: PathBuf, splash: crate::splash::Splash) -> Result<()> {
    let event_loop = event_loop()?;
    crate::loading_screen::set_waker(event_loop.create_proxy());
    let mut app = App { library, splash: Some(splash), window: None, loading_screen: None, cursor: PhysicalPosition::new(0.0, 0.0), startup_error: None, held: Held::default(), grabbed: false };
    event_loop.run_app(&mut app)?;
    app.startup_error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn losing_focus_releases_only_what_is_still_held() {
        let mut held = Held::default();
        held.key(true, 17, 51);
        held.key(true, 17, 51);
        held.key(true, 30, 29);
        held.key(false, 30, 29);
        held.button(true, 1);
        let releases = held.releases(2.0, 3.0);
        assert!(matches!(releases[..], [InputEvent::Key { pressed: false, keycode: 51, .. }, InputEvent::MouseButton { pressed: false, button: 1, .. }]));
        assert!(held.releases(2.0, 3.0).is_empty());
    }

    #[test]
    fn mouse_motion_is_merged_but_never_across_a_click() {
        let mut queue = VecDeque::new();
        let motion = |x| InputEvent::MouseMove { x, y: 1.0, dx: 2.0, dy: -1.0 };
        let click = InputEvent::MouseButton { x: 5.0, y: 1.0, pressed: true, button: 0 };
        assert!(enqueue(&mut queue, motion(3.0)));
        assert!(!enqueue(&mut queue, motion(5.0)));
        assert!(!enqueue(&mut queue, click));
        assert!(!enqueue(&mut queue, motion(7.0)));
        assert_eq!(queue.len(), 3);
        assert!(matches!(queue[0], InputEvent::MouseMove { x: 5.0, dx: 4.0, dy: -2.0, .. }));
        assert!(matches!(queue[2], InputEvent::MouseMove { x: 7.0, dx: 2.0, .. }));
    }
}
