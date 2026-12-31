//! The window: shows the renderer's picture, passes on keys, and looks for changed files.

use crate::audio::Mixer;
use crate::live::{Files, Live};
use crate::render::{Extra, Renderer, button_at, instance, open};
use crate::sim::What;
use crate::speaker;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wgpu::CurrentSurfaceTexture::{Lost, Occluded, Outdated, Suboptimal, Success, Timeout, Validation};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

/// How often the files are read to see whether they changed.
const LOOK: Duration = Duration::from_millis(250);

/// game.json, game.rhai, and something that differs when a model or sound was changed.
pub type Texts = (String, String, String);

/// Gives them, or why they cannot be read.
type Load = Box<dyn Fn() -> Result<Texts, Vec<String>>>;

/// Opens the game in a window and returns when it is closed.
pub fn run(
    load: impl Fn() -> Result<Texts, Vec<String>> + 'static,
    files_of: Files,
    level: Option<&str>,
) -> Result<(), Vec<String>> {
    let files = load()?;
    let live = Live::open(&files.0, &files.1, level, files_of)?;
    // Again, because only now it is known which models and sounds there are.
    let files = load()?;
    let mixer = Arc::new(Mutex::new(Mixer::default()));
    let now = Instant::now();
    let mut app = App {
        live,
        load: Box::new(load),
        files,
        looked: now,
        before: now,
        labels: false,
        screen: None,
        failed: None,
        mixer,
        speaking: false,
        mouse: (0.0, 0.0),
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

struct App {
    live: Live,
    load: Load,
    files: Texts,
    looked: Instant,
    before: Instant,
    labels: bool,
    screen: Option<Screen>,
    failed: Option<String>,
    mixer: Arc<Mutex<Mixer>>,
    /// Whether the loudspeakers were asked for.
    speaking: bool,
    mouse: (f32, f32),
}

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

    /// Whether the picture could be shown.
    fn draw(&mut self, live: &Live, labels: bool) -> bool {
        let frame = match self.surface.get_current_texture() {
            Success(frame) | Suboptimal(frame) => frame,
            Outdated | Lost => {
                self.resize();
                return true;
            }
            Timeout | Occluded | Validation => return false,
        };
        let extra = Extra { labels, alarm: live.mistake.clone(), banner: true, after: live.after, ..Extra::default() };
        self.renderer.draw(&live.game, &live.sim.world(), (self.config.width, self.config.height), &extra);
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
    fn look(&mut self) {
        if self.looked.elapsed() < LOOK {
            return;
        }
        self.looked = Instant::now();
        // An editor may be writing at this moment. If the files are really gone, the game simply goes on.
        let Ok(files) = (self.load)() else { return };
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

    fn frame(&mut self, events: &ActiveEventLoop) {
        self.look();
        let seconds = self.before.elapsed().as_secs_f64();
        self.before = Instant::now();
        let well = self.live.mistake.is_empty();
        for e in self.live.advance(seconds) {
            match e.what {
                What::Print(text) => println!("tick {}: {text}", e.tick),
                What::Sound(name) => {
                    let which = self.live.game.sounds.iter().position(|s| s.0 == name);
                    if let (Some(which), Ok(mut m)) = (which, self.mixer.lock()) {
                        m.play(which);
                    }
                }
                _ => {}
            }
        }
        if well && !self.live.mistake.is_empty() {
            eprintln!("{}", self.live.mistake);
        }
        let shown = self.screen.as_mut().is_some_and(|s| s.draw(&self.live, self.labels));
        // Showing a picture waits for the screen. When nothing is shown, this waits instead, or it would run flat out.
        events.set_control_flow(if shown {
            ControlFlow::Poll
        } else {
            ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(15))
        });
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
            WindowEvent::Focused(false) => self.live.let_go(),
            WindowEvent::CursorMoved { position, .. } => self.mouse = (position.x as f32, position.y as f32),
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                let down = self.screen.as_ref().filter(|_| state == ElementState::Pressed);
                let hit = down.and_then(|s| {
                    let size = (s.config.width, s.config.height);
                    button_at(&self.live.game, &self.live.sim.world(), size, self.mouse)
                });
                self.live.click(hit);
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
                    _ => self.live.key(&name(code), down),
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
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
