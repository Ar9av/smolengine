//! The window: shows the renderer's picture, passes on keys, and looks for changed files.

use crate::audio::Mixer;
use crate::live::Live;
use crate::render::{Extra, Renderer, button_at, instance, open};
use crate::sim::What;
use crate::speaker;
use crate::world::plain;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wgpu::CurrentSurfaceTexture::{Lost, Occluded, Outdated, Suboptimal, Success, Timeout, Validation};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

/// How often the files are read to see whether they changed.
const LOOK: Duration = Duration::from_millis(250);

/// game.json, game.rhai, and something that differs when a model or sound was changed.
pub type Texts = (String, String, String);

/// Gives them, or why they cannot be read.
pub type Load = Box<dyn Fn() -> Result<Texts, Vec<String>>>;

pub type Keep = Box<dyn Fn(&str)>;

/// Opens the game in a window and returns when it is closed. With `load`, it takes over changed files.
/// `keep` is given what the player has reached, whenever that changes.
pub fn run(live: Live, load: Option<Load>, keep: Option<Keep>) -> Result<(), Vec<String>> {
    let files = load.as_ref().map(|l| l()).transpose()?.unwrap_or_default();
    let mixer = Arc::new(Mutex::new(Mixer::default()));
    let now = Instant::now();
    let mut app = App {
        live,
        load,
        keep,
        files,
        looked: now,
        before: now,
        rest: now,
        labels: false,
        drawn: None,
        screen: None,
        failed: None,
        mixer,
        speaking: false,
        mouse: (0.0, 0.0),
        caught: false,
    };
    app.load_sounds();
    let events = EventLoop::new().map_err(|e| vec![format!("cannot open a window: {e}")])?;
    events.run_app(&mut app).map_err(|e| vec![format!("the window stopped: {e}")])?;
    app.failed.map_or(Ok(()), |e| Err(vec![e]))
}

struct Screen {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
}

/// The moment of the game, the size, whether there are labels, and how long the alarm is: it comes without a tick.
type Drawn = (u32, (u32, u32), bool, usize);

struct App {
    live: Live,
    load: Option<Load>,
    keep: Option<Keep>,
    files: Texts,
    looked: Instant,
    before: Instant,
    /// No picture before this. Without it, a window that is covered would run flat out.
    rest: Instant,
    labels: bool,
    /// What the last picture was made of. Fast screens ask for more pictures than there are ticks.
    drawn: Option<Drawn>,
    screen: Option<Screen>,
    failed: Option<String>,
    mixer: Arc<Mutex<Mixer>>,
    /// Whether the loudspeakers were asked for.
    speaking: bool,
    mouse: (f32, f32),
    /// The mouse turns the player, and the pointer is hidden.
    caught: bool,
}

/// How far one turns when the mouse moves by one dot, in degrees.
const TURN: f32 = 0.12;

/// The names of `controls` in game.json: `KeyA` is `A`, `ArrowLeft` is `Left`, and both shift keys are `Shift`.
fn name(code: KeyCode) -> String {
    let name = format!("{code:?}");
    for before in ["Key", "Digit", "Arrow"] {
        if let Some(rest) = name.strip_prefix(before) {
            return rest.to_string();
        }
    }
    let both = ["Shift", "Control", "Alt"].into_iter().find(|k| name == format!("{k}Left") || name == format!("{k}Right"));
    both.map_or(name, str::to_string)
}

impl Screen {
    fn open(events: &ActiveEventLoop, live: &Live) -> Result<Self, String> {
        let size = winit::dpi::LogicalSize::new(960.0, 540.0);
        let wish = Window::default_attributes().with_title(&live.game.name).with_inner_size(size);
        let window = Arc::new(events.create_window(wish).map_err(|e| format!("cannot open a window: {e}"))?);
        let instance = instance();
        let surface = instance.create_surface(window.clone()).map_err(|e| format!("cannot draw in the window: {e}"))?;
        let (adapter, device, queue) = pollster::block_on(open(&instance, Some(&surface)))?;
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("this graphics card cannot draw in the window")?;
        // The picture is already in the form that screens want, so the window must not convert it again.
        let formats = surface.get_capabilities(&adapter).formats;
        let plain = [wgpu::TextureFormat::Bgra8Unorm, wgpu::TextureFormat::Rgba8Unorm];
        config.format = plain.into_iter().find(|f| formats.contains(f)).unwrap_or(config.format);
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(&device, &config);
        let renderer = Renderer::new(device, queue, config.format, &live.game);
        Ok(Self { window, surface, config, renderer })
    }

    fn resize(&mut self) {
        let size = self.window.inner_size();
        // A minimized window has no size.
        if size.width > 0 && size.height > 0 {
            (self.config.width, self.config.height) = (size.width, size.height);
            self.surface.configure(&self.renderer.device, &self.config);
        }
    }

    /// Whether the picture could be shown. Without anything new, the last one is shown again: that waits for the screen too.
    fn draw(&mut self, live: &Live, labels: bool, new: bool) -> bool {
        let frame = match self.surface.get_current_texture() {
            Success(frame) | Suboptimal(frame) => frame,
            Outdated | Lost => {
                self.resize();
                return false;
            }
            Timeout | Occluded | Validation => return false,
        };
        if new {
            let extra = Extra {
                labels,
                alarm: live.alarm(),
                paused: live.paused,
                after: live.after,
                note: live.note.clone(),
                player: live.player(),
                look: live.looked(),
                ..Extra::default()
            };
            self.renderer.draw(&live.game, &live.sim.world(), (self.config.width, self.config.height), &extra);
        }
        self.renderer.show(&frame.texture.create_view(&Default::default()));
        self.window.pre_present_notify();
        self.renderer.queue.present(frame);
        true
    }
}

impl App {
    fn load_sounds(&mut self) {
        if !self.speaking && !self.live.game.sounds.is_empty() {
            self.speaking = true;
            if let Err(e) = speaker::open(self.mixer.clone()) {
                eprintln!("{e}");
            }
        }
        if let Ok(mut m) = self.mixer.lock() {
            m.load(&self.live.game, speaker::RATE);
        }
    }

    /// Takes over the files if they changed.
    fn keep(&mut self) {
        if let (Some(keep), Some(saved)) = (&self.keep, self.live.saved()) {
            keep(&saved);
        }
    }

    fn look(&mut self) {
        if self.looked.elapsed() < LOOK {
            return;
        }
        self.looked = Instant::now();
        self.keep();
        // An editor may be writing at this moment. If the files are really gone, the game simply goes on.
        let Some(Ok(files)) = self.load.as_ref().map(|l| l()) else { return };
        if files == self.files {
            return;
        }
        self.files = files;
        self.live.edit(&self.files.0, &self.files.1);
        if self.live.mistake.is_empty() {
            println!("reloaded");
            self.load_sounds();
            if let Some(s) = &mut self.screen {
                s.renderer.load(&self.live.game);
                s.window.set_title(&self.live.game.name);
            }
        } else {
            eprintln!("{}", self.live.mistake);
        }
    }

    /// Lets the time pass since the last call.
    fn pass(&mut self) {
        let seconds = self.before.elapsed().as_secs_f64();
        self.before = Instant::now();
        let well = self.live.mistake.is_empty();
        for e in self.live.advance(seconds) {
            match e.what {
                What::Print(text) => println!("tick {}: {}", e.tick, plain(&text)),
                What::Sound(name) => {
                    let which = self.live.game.sounds.iter().position(|s| s.0 == name);
                    if let (Some(which), Ok(mut m), false) = (which, self.mixer.lock(), self.live.muted) {
                        m.play(which);
                    }
                }
                _ => {}
            }
        }
        if well && !self.live.mistake.is_empty() {
            eprintln!("{}", plain(&self.live.mistake));
        }
    }

    /// Hides the pointer and keeps it in the window while the mouse turns the player, or gives it back.
    fn catch(&mut self, wanted: bool) {
        let (Some(s), wanted) = (&self.screen, wanted && self.live.steers()) else { return };
        if wanted == self.caught {
            return;
        }
        // Each system can do only one of the two.
        let held =
            || s.window.set_cursor_grab(CursorGrabMode::Locked).or_else(|_| s.window.set_cursor_grab(CursorGrabMode::Confined));
        self.caught = wanted && held().is_ok();
        if !self.caught {
            let _ = s.window.set_cursor_grab(CursorGrabMode::None);
        }
        s.window.set_cursor_visible(!self.caught);
    }

    fn frame(&mut self, events: &ActiveEventLoop) {
        self.look();
        self.pass();
        // After the end and in a pause, the pointer is free.
        self.catch(self.caught);
        let alarm = self.live.alarm().len();
        let now = self.screen.as_ref().map(|s| (self.live.moment(), (s.config.width, s.config.height), self.labels, alarm));
        let new = now != self.drawn;
        let shown = self.screen.as_mut().is_some_and(|s| s.draw(&self.live, self.labels, new));
        self.drawn = now.filter(|_| shown);
        // Showing a picture waits for the screen. When nothing is shown, `rest` waits instead.
        if shown {
            events.set_control_flow(ControlFlow::Poll);
        } else {
            self.rest = Instant::now() + Duration::from_millis(15);
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.screen.is_none() {
            match Screen::open(events, &self.live) {
                Ok(screen) => self.screen = Some(screen),
                Err(e) => {
                    self.failed = Some(e);
                    events.exit();
                }
            }
            self.before = Instant::now();
        }
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::Resized(_) => self.screen.iter_mut().for_each(Screen::resize),
            WindowEvent::Focused(false) => {
                self.live.let_go();
                self.catch(false);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = (position.x as f32, position.y as f32);
                if let Some(s) = &self.screen {
                    self.live.point(self.mouse, (s.config.width, s.config.height));
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Right, .. } => {
                self.live.key("MouseRight", state == ElementState::Pressed);
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                let down = self.screen.as_ref().filter(|_| state == ElementState::Pressed && !self.caught);
                let hit = down.and_then(|s| {
                    let size = (s.config.width, s.config.height);
                    button_at(&self.live.game, &self.live.sim.world(), size, self.mouse)
                });
                self.live.click(0, hit);
                if hit.is_none() {
                    // What ends a pause does not fire.
                    if state == ElementState::Pressed && self.live.paused {
                        self.live.toggle_pause();
                    } else {
                        self.live.key("Mouse", state == ElementState::Pressed);
                    }
                    self.catch(state == ElementState::Pressed || self.caught);
                }
            }
            WindowEvent::RedrawRequested => self.frame(events),
            WindowEvent::KeyboardInput {
                event: KeyEvent { physical_key: PhysicalKey::Code(code), state, repeat: false, .. },
                ..
            } => {
                let down = state == ElementState::Pressed;
                match code {
                    KeyCode::F1 if down => self.labels = !self.labels,
                    KeyCode::F5 if down => self.live.restart(),
                    _ => {
                        self.live.key(&name(code), down);
                    }
                }
            }
            _ => {}
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.keep();
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let (DeviceEvent::MouseMotion { delta: (x, y) }, true) = (event, self.caught) {
            self.live.steer(x as f32 * TURN, -y as f32 * TURN);
        }
    }

    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        // Some systems do not ask a hidden window for pictures, and the other player would wait.
        let others = self.live.link.is_some() || self.live.door.is_some();
        if others && self.before.elapsed() > Duration::from_millis(50) {
            self.pass();
            self.rest = Instant::now() + Duration::from_millis(15);
        }
        if Instant::now() < self.rest {
            events.set_control_flow(ControlFlow::WaitUntil(self.rest));
            return;
        }
        if let Some(s) = &self.screen {
            s.window.request_redraw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_the_names_of_game_json() {
        for (code, want) in [
            (KeyCode::KeyA, "A"),
            (KeyCode::Digit7, "7"),
            (KeyCode::ArrowLeft, "Left"),
            (KeyCode::ShiftRight, "Shift"),
            (KeyCode::ControlLeft, "Control"),
            (KeyCode::AltLeft, "Alt"),
            (KeyCode::Space, "Space"),
            (KeyCode::Enter, "Enter"),
            (KeyCode::Tab, "Tab"),
            (KeyCode::Escape, "Escape"),
        ] {
            assert_eq!(name(code), want);
        }
    }
}
