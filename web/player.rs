//! The engine for a browser, as plain functions that web/player.js calls. No package stands between the two:
//! texts and files go in through `room`, and everything that comes out is an address and a length.

use smolengine::audio::Mixer;
use smolengine::live::Live;
use smolengine::picture::{Extra, Globals, Picture, Shapes, button_at};
use smolengine::{pack, sim::What};
use std::cell::RefCell;
use std::rc::Rc;

/// Samples for each second of sound.
const RATE: u32 = 48_000;
/// The same as in src/net.rs: a game may come from a stranger.
const LARGEST_TEXT: usize = 1 << 20;

struct Player {
    live: Live,
    shapes: Shapes,
    picture: Option<Picture>,
    mixer: Mixer,
    labels: bool,
}

thread_local! {
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTPUT: RefCell<String> = const { RefCell::new(String::new()) };
    static LISTS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    static PLAYER: RefCell<Option<Player>> = const { RefCell::new(None) };
}

fn input() -> Vec<u8> {
    INPUT.with_borrow_mut(std::mem::take)
}

fn with<T: Default>(f: impl FnOnce(&mut Player) -> T) -> T {
    PLAYER.with_borrow_mut(|p| p.as_mut().map(f).unwrap_or_default())
}

/// Keeps a list of numbers for the browser: how many, and where.
fn list(numbers: Vec<usize>) -> *const usize {
    LISTS.with_borrow_mut(|l| {
        *l = std::iter::once(numbers.len()).chain(numbers).collect();
        l.as_ptr()
    })
}

fn at<T>(all: &[T]) -> [usize; 2] {
    [all.as_ptr() as usize, all.len()]
}

/// Room for what the next call reads.
#[unsafe(no_mangle)]
pub extern "C" fn room(bytes: usize) -> *mut u8 {
    INPUT.with_borrow_mut(|i| {
        *i = vec![0; bytes];
        i.as_mut_ptr()
    })
}

/// Opens the packed game in the room. The text is then what the page needs to know, or what is wrong.
#[unsafe(no_mangle)]
pub extern "C" fn start(seed: u32) -> bool {
    let opened = pack::unpack(&input()).and_then(|files| {
        let text = |name: &str| {
            let file = files.get(name).filter(|f| f.len() <= LARGEST_TEXT).ok_or(format!("{name} is missing or too large"))?;
            String::from_utf8(file.clone()).map_err(|_| format!("{name} is not text"))
        };
        let (json, rules) = (text("game.json")?, text("game.rhai")?);
        let load = move |path: &str| files.get(path).cloned().ok_or(format!("there is no {path}"));
        let mut live = Live::open(&json, &rules, None, Rc::new(load)).map_err(|e| e.join("\n"))?;
        live.new_game(u64::from(seed));
        Ok(live)
    });
    let (ok, text) = match opened {
        Err(e) => (false, e),
        Ok(live) => {
            let g = &live.game;
            let buttons: Vec<_> = g.hud.iter().filter_map(|h| h.button).map(|b| &g.controls[b].0).collect();
            let text = serde_json::json!({ "name": g.name, "controls": g.controls, "buttons": buttons }).to_string();
            let mut mixer = Mixer::default();
            mixer.load(g, RATE);
            let shapes = Shapes::new(g);
            PLAYER.set(Some(Player { live, shapes, picture: None, mixer, labels: false }));
            (true, text)
        }
    };
    OUTPUT.set(text);
    ok
}

/// The last text, as an address and a length.
#[unsafe(no_mangle)]
pub extern "C" fn text() -> *const usize {
    list(OUTPUT.with_borrow(|t| at(t.as_bytes())).to_vec())
}

/// The corners and triangles of all shapes.
#[unsafe(no_mangle)]
pub extern "C" fn shapes() -> *const usize {
    list(with(|p| [at(&p.shapes.corners), at(&p.shapes.indices)].concat()))
}

/// The samples of a sound.
#[unsafe(no_mangle)]
pub extern "C" fn sound(which: usize) -> *const usize {
    list(with(|p| p.mixer.sounds.get(which).map(|s| at(s).to_vec()).unwrap_or_default()))
}

/// Lets time pass, and gives the sounds that begin in it.
#[unsafe(no_mangle)]
pub extern "C" fn advance(seconds: f64) -> *const usize {
    list(with(|p| {
        let events = p.live.advance(seconds);
        let named = |n: &str| p.live.game.sounds.iter().position(|s| s.0 == n);
        events.iter().filter_map(|e| if let What::Sound(n) = &e.what { named(n) } else { None }).collect()
    }))
}

/// Works out the picture: where the globals, things and rectangles are, then the first and the number of the
/// indices and things for each draw.
#[unsafe(no_mangle)]
pub extern "C" fn draw(wide: u32, high: u32) -> *const usize {
    list(with(|p| {
        let l = &p.live;
        let extra = Extra { labels: p.labels, alarm: l.mistake.clone(), banner: l.banner(), after: l.after, ..Extra::default() };
        let new = Picture::new(&l.game, &p.shapes, &l.sim.world(), (wide, high), &extra);
        let picture = p.picture.insert(new);
        let globals = [&raw const picture.globals as usize, size_of::<Globals>() / 4];
        let mut out = [globals, at(&picture.things), at(&picture.rects)].concat();
        for (mesh, things) in &picture.draws {
            let mesh = &p.shapes.meshes[*mesh];
            out.extend([mesh.start, mesh.end, things.start, things.end].map(|n| n as usize));
        }
        out
    }))
}

/// The key in the room went down or up. True when the game uses it.
#[unsafe(no_mangle)]
pub extern "C" fn key(down: bool) -> bool {
    let name = String::from_utf8(input()).unwrap_or_default();
    with(|p| {
        let shows = name == "F1" && down;
        p.labels ^= shows;
        p.live.key(&name, down) || shows
    })
}

/// The mouse or a finger went down or up at a pixel. True when a button of the game is there.
#[unsafe(no_mangle)]
pub extern "C" fn click(down: bool, x: f32, y: f32, wide: u32, high: u32) -> bool {
    with(|p| {
        let hit = down.then(|| button_at(&p.live.game, &p.live.sim.world(), (wide, high), (x, y))).flatten();
        p.live.click(hit);
        hit.is_some()
    })
}

/// The buttons of the page. They are no keys, because a game may use every key for itself.
#[unsafe(no_mangle)]
pub extern "C" fn pause() {
    with(|p| p.live.toggle_pause());
}

#[unsafe(no_mangle)]
pub extern "C" fn mute() {
    with(|p| p.live.muted = !p.live.muted);
}

#[unsafe(no_mangle)]
pub extern "C" fn again() {
    with(|p| p.live.again());
}

/// The page is not in front any more.
#[unsafe(no_mangle)]
pub extern "C" fn leave() {
    with(|p| {
        p.live.let_go();
        p.live.pause();
    });
}

/// Changes whenever there is something new to draw.
#[unsafe(no_mangle)]
pub extern "C" fn moment() -> u32 {
    with(|p| p.live.moment())
}

/// 1 when paused, 2 when muted, 4 when the game is over: their sum.
#[unsafe(no_mangle)]
pub extern "C" fn state() -> u32 {
    with(|p| u32::from(p.live.paused) + 2 * u32::from(p.live.muted) + 4 * u32::from(p.live.sim.world().over.is_some()))
}

/// Plays the play in the room, and gives the hash of the world at its end. For tests: every system must agree.
#[unsafe(no_mangle)]
pub extern "C" fn replay() -> u64 {
    let play = smolengine::run::Play::parse("test", &String::from_utf8(input()).unwrap_or_default());
    with(|p| play.ok().and_then(|play| smolengine::run::play(&p.live.game, &play).ok()).map_or(0, |r| r.hash))
}
