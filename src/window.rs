//! The window: shows the renderer's picture, passes on keys, and looks for changed files.

use crate::audio::{Mixer, load};
use crate::describe::stopped;
use crate::edit::Editor;
use crate::live::Live;
use crate::live::Touch;
use crate::pad::{Pad, Pads};
use crate::picture::thing_at;
use crate::render::{Extra, Renderer, instance, open};
use crate::sim::{Event, What, World};
use crate::speaker;
use crate::world::{Game, plain};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};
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

pub type Keep = Box<dyn Fn(&str, bool)>;

/// Writes a file of the game: its name, and what is in it.
pub type Write = Box<dyn Fn(&str, &str) -> Result<(), String>>;

/// Opens the game in a window and returns when it is closed. With `load`, it takes over changed files.
/// `keep` is given what the player has reached, whenever that changes, and the keys of their own, with a yes. With `write`, F2 lets one change the level.
pub fn run(live: Live, load: Option<Load>, keep: Option<Keep>, write: Option<Write>) -> Result<(), Vec<String>> {
    let mut app = App::new(live, load, keep, write)?;
    app.load_sounds();
    app.pads = Some(Pads::default());
    let events = EventLoop::new().map_err(|e| vec![format!("cannot open a window: {e}")])?;
    events.run_app(&mut app).map_err(|e| vec![format!("the window stopped: {e}")])?;
    app.failed.map_or(Ok(()), |e| Err(vec![e]))
}

struct Screen {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
    /// Seconds that the last picture took, without waiting for the screen.
    took: f64,
}

/// The moment of the game, the size, whether there are labels, and how long the alarm is: it comes without a tick.
/// Last, where the time goes, if somebody wants to know.
type Drawn = (u32, (u32, u32), bool, usize, String);

/// Seconds since the first call.
fn clock() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// Where the time of the last seconds went.
#[derive(Default)]
struct Times {
    /// From one picture to the next, rules, physics, and the work for the picture, all in seconds.
    frames: VecDeque<[f64; 4]>,
    /// Seconds since `text` was new.
    old: f64,
    text: String,
}

impl Times {
    fn add(&mut self, frame: [f64; 4]) {
        self.frames.push_back(frame);
        let all = |f: &VecDeque<[f64; 4]>| f.iter().map(|f| f[0]).sum::<f64>();
        while self.frames.len() > 1 && all(&self.frames) > 3.0 {
            self.frames.pop_front();
        }
        self.old += frame[0];
        // Nobody can read numbers that change with every picture.
        if self.text.is_empty() || self.old > 0.5 {
            self.old = 0.0;
            let part = |i: usize| {
                let worst = self.frames.iter().map(|f| f[i]).fold(0.0, f64::max);
                let usual = self.frames.iter().map(|f| f[i]).sum::<f64>() / self.frames.len() as f64;
                format!("{:.1} ms, worst {:.1}", usual * 1000.0, worst * 1000.0)
            };
            self.text = format!("frame {}\nrules {}\nphysics {}\npicture {}", part(0), part(1), part(2), part(3));
        }
    }
}

struct App {
    live: Live,
    load: Option<Load>,
    keep: Option<Keep>,
    /// The keys that were kept last.
    keys: String,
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
    /// Where the time goes, after F3.
    times: Option<Times>,
    /// What the last picture was made of. Fast screens ask for more pictures than there are ticks.
    drawn: Option<Drawn>,
    screen: Option<Screen>,
    failed: Option<String>,
    mixer: Arc<Mutex<Mixer>>,
    /// What tells of gamepads, and what a gamepad does. Only a window in front gets its keys, like those of a keyboard.
    pads: Option<Pads>,
    pad: Pad,
    front: bool,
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
        Ok(Self { window, surface, config, renderer, took: 0.0 })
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
        let began = clock();
        if new {
            self.renderer.draw(game, world, (self.config.width, self.config.height), &extra());
        }
        self.took = clock() - began;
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
            keys: live.own_keys(),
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
            times: None,
            drawn: None,
            screen: None,
            failed: None,
            mixer,
            pads: None,
            pad: Pad::default(),
            front: true,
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
            if let Some(editor) = self.editor.as_mut().filter(|e| (self.files.0 != mine || e.differs(&mine)) && self.left != mine)
            {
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
        // The ground may have another form then.
        let ground = editor.brushing() || !editor.unwritten().is_empty();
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
            Ok(_) => {
                // First those that game.json may name now.
                let one = |name: &str, text: &str| write(name, text).map_err(|e| format!("cannot write {name}: {e}"));
                let done = editor.unwritten().iter().try_for_each(|(name, text)| one(name, text));
                match done.and_then(|()| one("game.json", editor.json())) {
                    Ok(()) => {
                        self.files.0 = editor.json().to_string();
                        editor.written_all();
                    }
                    Err(e) => editor.say(e),
                }
            }
            Err(e) => editor.say(format!("nothing was written: {}", e.join(" "))),
        }
        if let Some(s) = &mut self.screen {
            if ground { s.renderer.load(&editor.game) } else { s.renderer.moved() }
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
                event: KeyEvent { physical_key: PhysicalKey::Code(code), state, text, repeat, .. },
                ..
            } => {
                let (down, typing) = (*state == ElementState::Pressed, editor.typed.is_some());
                let changed = (typing || !repeat) && editor.key(&name(*code), down);
                if let Some(text) = text.as_ref().filter(|_| down && typing) {
                    editor.write(text);
                }
                changed
            }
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
        // The loudspeakers must not wait for this.
        let sounds = load(&self.live.game, speaker::RATE);
        if let Ok(mut m) = self.mixer.lock() {
            m.take(sounds);
        }
    }

    /// Takes over the files if they changed.
    fn keep(&mut self) {
        let Some(keep) = &self.keep else { return };
        if let Some(saved) = self.live.saved() {
            keep(&saved, false);
        }
        let keys = self.live.own_keys();
        if keys != self.keys {
            keep(&keys, true);
            self.keys = keys;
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
        // Asked in any case: this also stops what shakes, and empties what Linux has to tell.
        let down = self.pads.as_mut().and_then(Pads::read).filter(|_| self.front && self.editor.is_none());
        self.pad.play(&mut self.live, down.as_ref(), seconds as f32);
        let well = self.live.mistake.is_empty();
        self.live.sim.shared.clock.set(self.times.is_some().then_some(clock));
        let began = clock();
        let walks = self.live.lines.is_some();
        let events = self.live.advance(seconds);
        // For an agent that reads the terminal.
        if let Some(lines) = self.live.lines.as_ref().filter(|_| !walks) {
            println!("{}", plain(lines));
        }
        if let Some(times) = &mut self.times {
            let (all, physics) = (clock() - began, self.live.sim.shared.physics.take());
            times.add([seconds, (all - physics).max(0.0), physics, self.screen.as_ref().map_or(0.0, |s| s.took)]);
        }
        let mut shakes = [0.0; 2];
        for Event { tick, what } in &events {
            match what {
                What::Print(text) => println!("tick {tick}: {}", plain(text)),
                What::Rumble(how, player) if *player == self.live.player() && how[0] >= shakes[0] => shakes = *how,
                _ => {}
            }
        }
        if let Some(pads) = self.pads.as_mut().filter(|_| shakes[1] > 0.0) {
            pads.shake(shakes[0], shakes[1]);
        }
        if let Ok(mut m) = self.mixer.lock() {
            m.hear(&self.live.heard(&events), self.live.quiet());
            m.room = self.live.room();
        }
        if well && !self.live.mistake.is_empty() {
            eprintln!("{}", plain(&self.live.mistake));
        }
    }

    /// The values of a game whose time stands still, and the thing under the pointer.
    fn stopped(&self, size: (u32, u32)) -> (String, Option<usize>) {
        let (live, w) = (&self.live, self.live.sim.world());
        let marked = thing_at(&live.game, &live.sim.shared.shapes, &w, (live.player(), live.looked()), (self.mouse, size));
        let text = stopped(&live.game, &w, marked, live.remembers());
        let keys = text.lines().next().unwrap_or_default();
        (live.lines.as_ref().map_or(text.clone(), |lines| format!("{keys}\n{lines}")), marked)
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
        let mut caption = self.times.as_ref().map_or_else(String::new, |t| t.text.clone());
        let size = self.screen.as_ref().map(|s| (s.config.width, s.config.height));
        let marked = match size {
            Some(size) if self.live.steps.is_some() && self.editor.is_none() => {
                let (values, marked) = self.stopped(size);
                caption = format!("{caption}\n{values}").trim_start().to_string();
                marked
            }
            _ => None,
        };
        let now = size.map(|size| (moment, size, self.labels, alarm, caption.clone()));
        let new = now != self.drawn;
        let (live, labels) = (&self.live, self.labels);
        let shown = self.screen.as_mut().is_some_and(|s| match &self.editor {
            Some(e) => s.draw(&e.game, &e.world, || Extra { labels, edit: Some(e.view()), ..Extra::default() }, new),
            None => {
                let (hands, pause) = live.hands();
                let extra = || Extra {
                    labels,
                    alarm: live.alarm(),
                    paused: live.paused,
                    after: live.after,
                    note: live.note.clone(),
                    player: live.player(),
                    look: live.looked(),
                    hands,
                    pause,
                    caption,
                    marked,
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
        if let WindowEvent::Focused(front) = event {
            self.front = front;
        }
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
            WindowEvent::KeyboardInput {
                event: KeyEvent { physical_key: PhysicalKey::Code(KeyCode::F3), state: ElementState::Pressed, repeat: false, .. },
                ..
            } => self.times = if self.times.is_some() { None } else { Some(Times::default()) },
            // Held down, it goes on slowly.
            WindowEvent::KeyboardInput {
                event: KeyEvent { physical_key: PhysicalKey::Code(KeyCode::F4), state: ElementState::Pressed, .. },
                ..
            } if self.editor.is_none() => self.live.step(),
            WindowEvent::KeyboardInput {
                event: KeyEvent { physical_key: PhysicalKey::Code(KeyCode::F7), state: ElementState::Pressed, .. },
                ..
            } if self.editor.is_none() => self.live.back(),
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(key @ (KeyCode::F8 | KeyCode::F9)), state: ElementState::Pressed, ..
                    },
                ..
            } if self.editor.is_none() => self.live.line(key == KeyCode::F9),
            // The rest is for the game.
            _ if self.editor.is_some() => {}
            WindowEvent::Focused(false) => {
                self.live.let_go();
                self.catch(false);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.mouse = (position.x as f32, position.y as f32);
                if let Some(s) = &self.screen {
                    let size = (s.config.width, s.config.height);
                    self.live.point(self.mouse, size);
                    self.live.finger(0, Touch::Move, self.mouse, size);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let lines = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y * 3.0,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / -12.0,
                };
                if let Some(s) = &self.screen {
                    self.live.wheel(lines, self.mouse, (s.config.width, s.config.height));
                }
            }
            WindowEvent::MouseInput { state, button: MouseButton::Right, .. } => {
                self.live.key("MouseRight", state == ElementState::Pressed);
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                let what = if state == ElementState::Pressed { Touch::Down } else { Touch::Up };
                let free = self.screen.as_ref().filter(|_| what == Touch::Up || !self.caught);
                let size = free.map(|s| (s.config.width, s.config.height));
                if !size.is_some_and(|size| self.live.finger(0, what, self.mouse, size)) {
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
                    KeyCode::F6 if down => self.live.steps = None,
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
        let write: Write = Box::new(move |_, new| {
            written.borrow_mut().replace_range(.., new);
            Ok(())
        });
        (App::new(Live::new(ONE, "", None).unwrap(), Some(load), None, Some(write)).unwrap(), disk)
    }

    /// F3: every part of a picture's time is counted, and the text stays long enough to be read.
    #[test]
    fn says_where_the_time_goes() {
        let mut times = Times::default();
        for i in 0..300 {
            times.add([0.02, 0.001, if i == 250 { 0.009 } else { 0.002 }, 0.0]);
        }
        assert!((149..=150).contains(&times.frames.len()), "the last three seconds");
        let says = "frame 20.0 ms, worst 20.0\nrules 1.0 ms, worst 1.0\nphysics 2.0 ms, worst 9.0\npicture 0.0 ms, worst 0.0";
        assert_eq!(times.text, says);
        let (mut app, _) = app();
        app.times = Some(Times::default());
        for _ in 0..3 {
            std::thread::sleep(Duration::from_millis(20));
            app.pass();
        }
        let all = app.times.unwrap().frames;
        assert!(
            all.iter().all(|f| f[0] >= 0.02 && f[1] + f[2] < f[0]) && all.iter().any(|f| f[1] > 0.0 && f[2] > 0.0),
            "{all:?}"
        );
    }

    /// F4: the time stands still, and one reads the values of the game and of what is under the pointer.
    #[test]
    fn shows_values_while_the_time_stands_still() {
        let (mut app, _) = app();
        let json = ONE
            .replace("\"kinds\"", "\"game\": { \"score\": 7 }, \"kinds\"")
            .replace("\"body\"", "\"fields\": { \"hp\": 3 }, \"body\"");
        app.live = Live::new(&json, "fn one_tick(g, me) { me.hp += 1; }", None).unwrap();
        app.live.step();
        app.live.step();
        app.before -= Duration::from_secs(1);
        app.pass();
        app.mouse = (160.0, 90.0);
        let (says, marked) = app.stopped((320, 180));
        assert_eq!((says.as_str(), marked), ("tick 1. F4: one tick, F6: go on\ngame: score 7\none: at (0, 0, 0), hp 4", Some(0)));
        app.mouse = (2.0, 2.0);
        assert!(app.stopped((320, 180)).0.ends_with("Point at a thing to see its values"));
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
        app.write = Some(Box::new(|_, _| Err("the disk is full".into())));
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

    /// The brush writes a file of its own before game.json names it. When that fails, it says so.
    #[test]
    fn a_stroke_is_written_into_its_file() {
        let json = r#"{ "smolengine": 1, "name": "T", "look": { "camera": [0, 90, 60], "follow": "land" },
            "kinds": { "land": { "shape": "hills 300 8 300 4", "body": "fixed" } }, "levels": { "a": [{ "kind": "land", "at": [0, 0, 0] }] } }"#;
        let disk = std::rc::Rc::new(std::cell::RefCell::new(std::collections::BTreeMap::from([(
            "game.json".to_string(),
            json.to_string(),
        )])));
        let (one, two, three) = (disk.clone(), disk.clone(), disk.clone());
        let files =
            std::rc::Rc::new(move |f: &str| one.borrow().get(f).map(|t| t.clone().into_bytes()).ok_or("none".to_string()));
        let load: Load =
            Box::new(move || Ok((two.borrow()["game.json"].clone(), String::new(), format!("{}", two.borrow().len()))));
        let write: Write = Box::new(move |name, text| {
            three.borrow_mut().insert(name.to_string(), text.to_string());
            Ok(())
        });
        let live = Live::open(json, "", None, files).unwrap();
        let mut app = App::new(live, Some(load), None, Some(write)).unwrap();
        let device_id = DeviceId::dummy();
        let drag = |app: &mut App| {
            app.editor.as_mut().unwrap().key("B", true);
            let button = |state| WindowEvent::MouseInput { device_id, state, button: MouseButton::Left };
            let to = |x: f64| WindowEvent::CursorMoved { device_id, position: (x, 270.0).into() };
            for e in [to(480.0), button(ElementState::Pressed), to(540.0), button(ElementState::Released)] {
                app.edit(&e);
            }
            app.editor.as_ref().unwrap().view().lines[0].clone()
        };
        app.toggle_editor();
        let said = drag(&mut app);
        assert!(disk.borrow()["game.json"].contains("levels/land-shape.json"), "{said}");
        assert!(disk.borrow()["levels/land-shape.json"].contains("through") && app.files.0 == disk.borrow()["game.json"]);
        // The window sees its own file, and the way back stays.
        app.looked = Instant::now().checked_sub(LOOK).unwrap();
        app.look();
        assert!(app.editor.as_mut().unwrap().key("Z", true));
        app.changed(true);
        assert!(disk.borrow()["game.json"] == json && disk.borrow()["levels/land-shape.json"] == "[]\n");
        app.editor.as_mut().unwrap().key("Shift", true);
        assert!(app.editor.as_mut().unwrap().key("Z", true));
        app.changed(true);
        app.editor.as_mut().unwrap().key("B", false);
        // Only the file of the strokes cannot be written now: game.json would be as before.
        app.write = Some(Box::new(|name, _| if name == "game.json" { Ok(()) } else { Err("the disk is full".into()) }));
        app.toggle_editor();
        app.toggle_editor();
        assert!(drag(&mut app).contains("cannot write levels/land-shape.json: the disk is full"));
        app.toggle_editor();
        assert!(app.editor.as_ref().unwrap().view().lines[0].contains("F2 again plays without"));
        app.toggle_editor();
        assert!(app.editor.is_none());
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
