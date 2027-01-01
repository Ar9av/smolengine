//! The window: shows the renderer's picture, passes on keys, and looks for changed files.

use crate::audio::Mixer;
use crate::edit::Editor;
use crate::live::Live;
use crate::render::{Extra, Renderer, button_at, instance, open};
use crate::sim::{What, World};
use crate::speaker;
use crate::world::{Game, plain};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wgpu::CurrentSurfaceTexture::{Lost, Occluded, Outdated, Suboptimal, Success, Timeout, Validation};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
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

/// Writes game.json.
pub type Write = Box<dyn Fn(&str) -> Result<(), String>>;

/// Opens the game in a window and returns when it is closed. With `load`, it takes over changed files.
/// `keep` is given what the player has reached, whenever that changes. With `write`, F2 lets one change the level.
pub fn run(live: Live, load: Option<Load>, keep: Option<Keep>, write: Option<Write>) -> Result<(), Vec<String>> {
    let mut app = App::new(live, load, keep, write)?;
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
    write: Option<Write>,
    /// The level is being changed, and the game stands still.
    editor: Option<Editor>,
    /// The right button is down, and the mouse turns the eye of the editor.
    turning: bool,
    files: Texts,
    /// game.json as it could not be written when the editor was left.
    left: String,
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
    fn draw(&mut self, game: &Game, world: &World, extra: impl FnOnce() -> Extra, new: bool) -> bool {
        let frame = match self.surface.get_current_texture() {
            Success(frame) | Suboptimal(frame) => frame,
            Outdated | Lost => {
                self.resize();
                return false;
            }
            Timeout | Occluded | Validation => return false,
        };
        if new {
            self.renderer.draw(game, world, (self.config.width, self.config.height), &extra());
        }
        self.renderer.show(&frame.texture.create_view(&Default::default()));
        self.window.pre_present_notify();
        self.renderer.queue.present(frame);
        true
    }
}

impl App {
    fn new(live: Live, load: Option<Load>, keep: Option<Keep>, write: Option<Write>) -> Result<Self, Vec<String>> {
        let files = load.as_ref().map(|l| l()).transpose()?.unwrap_or_default();
        let mixer = Arc::new(Mutex::new(Mixer::default()));
        let now = Instant::now();
        Ok(Self {
            left: String::new(),
            live,
            load,
            keep,
            write,
            editor: None,
            turning: false,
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
        })
    }

    /// The size of the picture.
    fn size(&self) -> (u32, u32) {
        self.screen.as_ref().map_or((960, 540), |s| (s.config.width, s.config.height))
    }

    /// Begins to change the level, or plays it.
    fn toggle_editor(&mut self) {
        self.drawn = None;
        self.turning = false;
        if self.editor.as_ref().is_some_and(|e| e.differs(&self.files.0)) {
            // It could not be written before. The second time it is left behind.
            let mine = self.editor.as_ref().map(|e| e.json().to_string()).unwrap_or_default();
            self.changed(true);
            if let Some(editor) = self.editor.as_mut().filter(|_| self.files.0 != mine && self.left != mine) {
                editor.say(format!("{}. F2 again plays without this change", editor.view().lines[0]));
                self.left = mine;
                return;
            }
        }
        if self.editor.take().is_some() {
            self.take_over();
            return;
        }
        // Not while another computer plays along, and not in a game that was exported.
        let alone = self.write.is_some() && self.live.link.is_none();
        if !alone {
            return;
        }
        self.live.let_go();
        self.catch(false);
        let level = self.live.sim.world().level;
        match Editor::new(&self.files.0, &self.files.1, level, self.live.files()) {
            Ok(mut editor) => {
                editor.point(self.mouse, self.size());
                self.editor = Some(editor);
            }
            // The game shows what is wrong.
            Err(e) => eprintln!("{}", e.join("\n")),
        }
    }

    /// After a change in the editor: writes it, unless somebody else has changed the file since. Then that counts.
    fn changed(&mut self, yes: bool) {
        let (true, Some(editor), Some(load), Some(write)) = (yes, &mut self.editor, &self.load, &self.write) else { return };
        match load() {
            Ok(now) if now.0 != self.files.0 => {
                self.take_in(now);
                if let Some(editor) = &mut self.editor {
                    editor.say(
                        "Another program changed game.json at the same time. That is here now, and your last change is not"
                            .into(),
                    );
                }
                return;
            }
            Ok(_) => match write(editor.json()) {
                Ok(()) => self.files.0 = editor.json().to_string(),
                Err(e) => editor.say(format!("cannot write game.json: {e}")),
            },
            Err(e) => editor.say(format!("nothing was written: {}", e.join(" "))),
        }
        if let Some(s) = &mut self.screen {
            s.renderer.moved();
        }
    }

    /// What the window hears while the level is being changed.
    fn edit(&mut self, event: &WindowEvent) {
        let size = self.size();
        let Some(editor) = &mut self.editor else { return };
        let changed = match event {
            WindowEvent::CursorMoved { position, .. } => {
                let (to, from) = ((position.x as f32, position.y as f32), self.mouse);
                self.mouse = to;
                if self.turning {
                    let dot = self.screen.as_ref().map_or(1.0, |s| s.window.scale_factor() as f32);
                    editor.turn((to.0 - from.0) / dot, (to.1 - from.1) / dot);
                }
                editor.point(to, size);
                false
            }
            WindowEvent::MouseInput { state, button: MouseButton::Right, .. } => {
                self.turning = *state == ElementState::Pressed;
                false
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                editor.press();
                false
            }
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. } => editor.release(),
            WindowEvent::MouseWheel { delta, .. } => {
                editor.wheel(match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y,
                    MouseScrollDelta::PixelDelta(by) => by.y as f32 / 40.0,
                });
                false
            }
            WindowEvent::Focused(false) => {
                editor.let_go();
                false
            }
            WindowEvent::KeyboardInput {
                event: KeyEvent { physical_key: PhysicalKey::Code(code), state, repeat: false, .. },
                ..
            } => editor.key(&name(*code), *state == ElementState::Pressed),
            _ => false,
        };
        self.changed(changed);
    }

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
        self.take_in(files);
    }

    /// Somebody else has written these files.
    fn take_in(&mut self, files: Texts) {
        self.files = files;
        let Some(editor) = &mut self.editor else { return self.take_over() };
        if !editor.changed(&self.files.0, &self.files.1) {
            eprintln!("{}", editor.view().lines[0]);
        }
        if let Some(s) = &mut self.screen {
            // There may be other kinds now.
            s.renderer.load(&editor.game);
        }
    }

    /// Plays what is in the files now.
    fn take_over(&mut self) {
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
        if let Some(editor) = &mut self.editor {
            editor.fly(self.before.elapsed().as_secs_f32());
            self.before = Instant::now();
        } else {
            self.pass();
        }
        // After the end and in a pause, the pointer is free.
        self.catch(self.caught);
        let alarm = self.live.alarm().len();
        let moment = self.editor.as_ref().map_or_else(|| self.live.moment(), Editor::moment);
        let now = self.screen.as_ref().map(|s| (moment, (s.config.width, s.config.height), self.labels, alarm));
        let new = now != self.drawn;
        let (live, labels) = (&self.live, self.labels);
        let shown = self.screen.as_mut().is_some_and(|s| match &self.editor {
            Some(e) => s.draw(&e.game, &e.world, || Extra { labels, edit: Some(e.view()), ..Extra::default() }, new),
            None => {
                let extra = || Extra {
                    labels,
                    alarm: live.alarm(),
                    paused: live.paused,
                    after: live.after,
                    note: live.note.clone(),
                    player: live.player(),
                    look: live.looked(),
                    ..Extra::default()
                };
                s.draw(&live.game, &live.sim.world(), extra, new)
            }
        });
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
        if self.editor.is_some() {
            self.edit(&event);
        }
        match event {
            WindowEvent::CloseRequested => events.exit(),
            WindowEvent::Resized(_) => self.screen.iter_mut().for_each(Screen::resize),
            WindowEvent::RedrawRequested => self.frame(events),
            WindowEvent::KeyboardInput {
                event: KeyEvent { physical_key: PhysicalKey::Code(KeyCode::F2), state: ElementState::Pressed, repeat: false, .. },
                ..
            } => self.toggle_editor(),
            WindowEvent::KeyboardInput {
                event: KeyEvent { physical_key: PhysicalKey::Code(KeyCode::F1), state: ElementState::Pressed, repeat: false, .. },
                ..
            } => self.labels = !self.labels,
            // The rest is for the game.
            _ if self.editor.is_some() => {}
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
            WindowEvent::KeyboardInput {
                event: KeyEvent { physical_key: PhysicalKey::Code(code), state, repeat: false, .. },
                ..
            } => {
                let down = state == ElementState::Pressed;
                match code {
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

    const ONE: &str = r#"{ "smolengine": 1, "name": "T", "look": { "camera": [0, 0, 10] },
            "kinds": { "one": { "shape": "box 2 2 2", "body": "fixed" } }, "levels": { "a": [{ "kind": "one", "at": [0, 0, 0] }] } }"#;

    /// A game whose file is only here.
    fn app() -> (App, std::rc::Rc<std::cell::RefCell<String>>) {
        let disk = std::rc::Rc::new(std::cell::RefCell::new(ONE.to_string()));
        let (read, written) = (disk.clone(), disk.clone());
        let load: Load = Box::new(move || {
            let text = read.borrow().clone();
            if text.is_empty() { Err(vec!["it is gone".into()]) } else { Ok((text, String::new(), String::new())) }
        });
        let write: Write = Box::new(move |new| {
            written.borrow_mut().replace_range(.., new);
            Ok(())
        });
        (App::new(Live::new(ONE, "", None).unwrap(), Some(load), None, Some(write)).unwrap(), disk)
    }

    #[test]
    fn a_change_is_written_unless_somebody_else_was_faster() {
        let (mut app, disk) = app();
        app.toggle_editor();
        let press = |app: &mut App, key: &str| {
            let yes = app.editor.as_mut().unwrap().key(key, true);
            app.changed(yes);
            app.editor.as_ref().unwrap().view().lines[0].clone()
        };
        press(&mut app, "N");
        assert!(disk.borrow().len() > ONE.len() && *disk.borrow() == app.files.0);
        // The other program is faster.
        let other = ONE.replace("[0, 0, 0]", "[7, 0, 0]");
        disk.borrow_mut().clone_from(&other);
        assert!(press(&mut app, "N").contains("Another program"));
        assert!(*disk.borrow() == other && app.editor.as_ref().unwrap().json() == other && app.files.0 == other);
        // What it writes has a mistake. That stays as it is, whether it was seen before the next change or not.
        for seen in [false, true] {
            press(&mut app, "N");
            let bad = other.replace("fixed", "fixxed");
            disk.borrow_mut().clone_from(&bad);
            if seen {
                app.looked = Instant::now().checked_sub(LOOK).unwrap();
                app.look();
            }
            for key in ["N", "Z", "N"] {
                let said = press(&mut app, key);
                assert!(said.contains("fixxed") && *disk.borrow() == bad, "{seen} {key}: {said}");
            }
            // Repaired, also with new kinds, it goes on.
            let more = other.replace(r#""kinds": {"#, r#""kinds": { "a": { "body": "none" },"#);
            disk.borrow_mut().clone_from(&more);
            app.looked = Instant::now().checked_sub(LOOK).unwrap();
            app.look();
            assert!(press(&mut app, "N").contains("one at") && disk.borrow().len() > more.len());
            disk.borrow_mut().clone_from(&other);
            app.looked = Instant::now().checked_sub(LOOK).unwrap();
            app.look();
        }
        disk.borrow_mut().clear();
        assert!(press(&mut app, "N").contains("it is gone") && disk.borrow().is_empty());
        disk.borrow_mut().clone_from(&other);
        app.write = Some(Box::new(|_| Err("the disk is full".into())));
        assert!(press(&mut app, "N").contains("the disk is full") && app.files.0 == other);
        // Leaving tells once more, and the second time the change is gone.
        app.toggle_editor();
        assert!(app.editor.as_ref().unwrap().view().lines[0].contains("F2 again plays without"));
        app.toggle_editor();
        assert!(app.editor.is_none() && *disk.borrow() == other);
        // A mistake of somebody else does not keep anybody here, and stays.
        app.toggle_editor();
        disk.borrow_mut().clone_from(&"{".to_string());
        app.looked = Instant::now().checked_sub(LOOK).unwrap();
        app.look();
        app.toggle_editor();
        assert!(app.editor.is_none() && *disk.borrow() == "{");
    }

    /// The same events as from a real mouse.
    #[test]
    fn a_dragged_thing_ends_in_the_file_and_then_in_the_game() {
        let (mut app, disk) = app();
        let device_id = DeviceId::dummy();
        let to = |x: f64, y: f64| WindowEvent::CursorMoved { device_id, position: (x, y).into() };
        let button = |state, button| WindowEvent::MouseInput { device_id, state, button };
        let (down, up) = (ElementState::Pressed, ElementState::Released);
        app.edit(&button(down, MouseButton::Left));
        assert!(app.editor.is_none(), "only after F2");
        app.toggle_editor();
        let drag = |app: &mut App, x: f64| {
            for e in [to(480.0, 270.0), button(down, MouseButton::Left), to(x, 270.0), button(up, MouseButton::Left)] {
                app.edit(&e);
            }
        };
        drag(&mut app, 482.0);
        assert_eq!(*disk.borrow(), ONE, "less than four pixels is a hand that shakes");
        app.edit(&WindowEvent::MouseWheel {
            device_id,
            delta: MouseScrollDelta::LineDelta(0.0, -5.0),
            phase: winit::event::TouchPhase::Moved,
        });
        app.editor.as_mut().unwrap().key("Shift", true);
        drag(&mut app, 480.0);
        for e in [button(down, MouseButton::Left), to(480.0, 200.0), button(up, MouseButton::Left)] {
            app.edit(&e);
        }
        app.editor.as_mut().unwrap().key("Shift", false);
        let text = disk.borrow().clone();
        assert!(text != ONE && text.contains(r#""at": [0, 1."#) && text.ends_with(", 0] }] } }"), "{text}");
        // The right button turns the eye, so the same pixel shows something else.
        let before = app.editor.as_ref().unwrap().view().target;
        for e in [button(down, MouseButton::Right), to(680.0, 200.0), button(up, MouseButton::Right), to(480.0, 200.0)] {
            app.edit(&e);
        }
        let after = app.editor.as_ref().unwrap().view().target;
        assert!(after.x > before.x + 1.0, "{before} {after}");
        app.toggle_editor();
        app.toggle_editor();
        assert!(app.editor.as_mut().unwrap().key("N", true));
        app.changed(true);
        assert_eq!(disk.borrow().matches("one").count(), 3);
        app.toggle_editor();
        assert_eq!(app.live.sim.world().things.len(), 2, "the game has it now");
    }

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
