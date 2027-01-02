//! The engine for a browser, as plain functions that web/player.js calls. No package stands between the two:
//! texts and files go in through `room`, and everything that comes out is an address and a length.
#![cfg(target_family = "wasm")]

use smolengine::bounce::Mirror;
use smolengine::link::{DELAY, Link, NOW, Wire, version};
use smolengine::live::{Live, Touch};
use smolengine::picture::{Extra, Globals, Picture, Shapes};
use smolengine::sim::What;
use smolengine::texture::Layers;
use smolengine::{audio, pack, world::View};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::rc::Rc;

/// Samples for each second of sound.
const RATE: u32 = 48_000;
/// The same as in src/net.rs: a game may come from a stranger.
const LARGEST_TEXT: usize = 1 << 20;

struct Player {
    live: Live,
    shapes: Shapes,
    picture: Option<Picture>,
    sounds: Vec<Vec<f32>>,
    /// The pictures of the HUD.
    icons: Layers,
    /// How strongly a gamepad shakes from now on, and for how many milliseconds.
    rumble: [f32; 2],
    labels: bool,
    touch: bool,
    mail: Rc<RefCell<Mail>>,
    said: Vec<u8>,
}

thread_local! {
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTPUT: RefCell<String> = const { RefCell::new(String::new()) };
    static LISTS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    static SEED: RefCell<(u64, Option<String>, String)> = const { RefCell::new((1, None, String::new())) };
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

/// The way to the other computer. The page takes what is written, and brings what comes.
#[derive(Default)]
struct Mail {
    come: VecDeque<u8>,
    go: Vec<u8>,
    shut: bool,
}

struct Post(Rc<RefCell<Mail>>);

impl Read for Post {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        let mut mail = self.0.borrow_mut();
        if mail.come.is_empty() && !mail.shut { Err(ErrorKind::WouldBlock.into()) } else { mail.come.read(to) }
    }
}

impl Write for Post {
    fn write(&mut self, from: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().go.write(from)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Wire for Post {}

/// Reads what a host says first, which is in the room, and starts its level. The text then says what is wrong, if anything.
#[unsafe(no_mangle)]
pub extern "C" fn join() -> bool {
    let list: serde_json::Value = serde_json::from_slice(&input()).unwrap_or_default();
    let wrong = match (list["error"].as_str(), list["version"].as_str()) {
        (Some(why), _) => why.to_string(),
        (_, Some(v)) if v == version() => String::new(),
        _ => "The player for browsers is older than the game there: run web/build.sh on that computer again.".into(),
    };
    let ok = wrong.is_empty();
    if ok {
        let text = |name: &str| list[name].as_str().map(str::to_string);
        SEED.set((list["seed"].as_u64().unwrap_or(1), text("level"), text("saved").unwrap_or_default()));
    }
    OUTPUT.set(wrong);
    ok
}

/// The first tick with the other computer comes next. Keys count after `delay` ticks.
#[unsafe(no_mangle)]
pub extern "C" fn meet(delay: usize) {
    let mail = Rc::new(RefCell::new(Mail::default()));
    let (seed, level, saved) = SEED.take();
    with(|p| {
        let link = Link::new(Box::new(Post(mail.clone())), true, delay.clamp(*DELAY.start(), *DELAY.end()));
        let named = |name: String| p.live.game.levels.iter().position(|l| l.0 == name);
        let level = level.and_then(named).unwrap_or(p.live.game.first);
        p.live.welcome(link, level, seed, &saved);
        p.mail = mail;
    });
}

/// The bytes in the room came from the other computer. With `last`, it is gone.
#[unsafe(no_mangle)]
pub extern "C" fn hear(last: bool) {
    let bytes = input();
    with(|p| {
        let mut mail = p.mail.borrow_mut();
        mail.come.extend(bytes);
        mail.shut |= last;
    });
}

/// What has to go to the other computer. It stays there until the next call.
#[unsafe(no_mangle)]
pub extern "C" fn say() -> *const usize {
    list(with(|p| {
        p.said = std::mem::take(&mut p.mail.borrow_mut().go);
        at(&p.said).to_vec()
    }))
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
        let together = files.contains_key(pack::TOGETHER);
        let (json, rules) = (text("game.json")?, text("game.rhai")?);
        let load = move |path: &str| files.get(path).cloned().ok_or(format!("there is no {path}"));
        let mut live = Live::open(&json, &rules, None, Rc::new(load)).map_err(|e| e.join("\n"))?;
        live.new_game(u64::from(seed));
        Ok((live, together))
    });
    let (ok, text) = match opened {
        Err(e) => (false, e),
        Ok((live, together)) => {
            let g = &live.game;
            let buttons: Vec<_> = g.hud.iter().filter_map(|h| h.button).map(|b| &g.controls[b].0).collect();
            let menus: Vec<_> =
                g.hud.iter().filter(|h| h.menu.is_some()).filter_map(|h| Some(&g.controls[h.button?].0)).collect();
            let text = serde_json::json!({ "name": g.name, "controls": g.controls, "buttons": buttons, "menus": menus, "together": together,
                "aims": g.aims, "turns": g.look.view != View::Fixed })
            .to_string();
            let sounds = audio::load(g, RATE);
            let shapes = Shapes::new(g);
            let icons = Layers::icons(&g.icons);
            PLAYER.set(Some(Player {
                live,
                shapes,
                picture: None,
                sounds,
                icons,
                rumble: [0.0; 2],
                labels: false,
                touch: false,
                mail: Rc::default(),
                said: Vec::new(),
            }));
            (true, text)
        }
    };
    OUTPUT.set(text);
    ok
}

/// The text in the room is what the browser has kept from the last time.
#[unsafe(no_mangle)]
pub extern "C" fn load() {
    if let Ok(text) = String::from_utf8(input()) {
        with(|p| p.live.load(&text));
    }
}

/// Whether there is something new to keep, which is the text then.
#[unsafe(no_mangle)]
pub extern "C" fn saved() -> bool {
    with(|p| p.live.saved()).map(|text| OUTPUT.set(text)).is_some()
}

/// The text in the room is the keys that the player chose the last time.
#[unsafe(no_mangle)]
pub extern "C" fn load_keys() {
    if let Ok(text) = String::from_utf8(input()) {
        with(|p| p.live.load_keys(&text));
    }
}

/// The text is then what to keep of the keys that the player chose.
#[unsafe(no_mangle)]
pub extern "C" fn own_keys() {
    OUTPUT.set(with(|p| p.live.own_keys()));
}

/// The text is then the controls with the keys that count now.
#[unsafe(no_mangle)]
pub extern "C" fn controls() {
    OUTPUT.set(with(|p| serde_json::json!(p.live.controls).to_string()));
}

/// The letters: how wide and high their picture is, and where. Then the pictures of the HUD: how large, how many, and where.
#[unsafe(no_mangle)]
pub extern "C" fn flat() -> *const usize {
    list(with(|p| {
        let (font, icons) = (p.live.game.letters(), &p.icons);
        vec![font.texels.len() / font.high, font.high, at(&font.texels)[0], icons.side, icons.count, at(&icons.color)[0]]
    }))
}

/// How strongly the gamepad or the phone shakes from now on, from 0 to 255, and for how many milliseconds, if a rule said so.
#[unsafe(no_mangle)]
pub extern "C" fn rumble() -> *const usize {
    list(with(|p| std::mem::take(&mut p.rumble).map(|n| n as usize).to_vec()))
}

/// The last text, as an address and a length.
#[unsafe(no_mangle)]
pub extern "C" fn text() -> *const usize {
    list(OUTPUT.with_borrow(|t| at(t.as_bytes())).to_vec())
}

/// The corners and triangles of all shapes, then the textures: how wide, how many, and where their colors and reliefs are.
/// Then what holds each corner of a figure, and how large the picture of all bones is. Then how large the pictures of hills are,
/// how many hills there are, how many pictures of their slopes, and where both are. At the end the pictures of leaves, and for each
/// plant where its indices and those of its leaves begin.
#[unsafe(no_mangle)]
pub extern "C" fn shapes() -> *const usize {
    list(with(|p| {
        let l = &p.shapes.layers;
        let pictures = [l.side, l.count, at(&l.color)[0], at(&l.relief)[0]];
        let bones = [at(&p.shapes.holds)[0], p.shapes.bones[0], p.shapes.bones[1]];
        let (g, [wide, deep, count]) = (&p.shapes.ground, p.shapes.ground.size);
        let ground = [wide, deep, count, g.levels, at(&g.heights)[0], at(&g.slopes)[0]];
        let m = &p.shapes.masks;
        let masks = [m.side, m.count, at(&m.texels)[0]];
        let faces = at(p.shapes.faces.as_flattened());
        let leafy = p.shapes.meshes.iter().zip(&p.shapes.cards).filter(|(m, c)| **c < m.end);
        let cards: Vec<usize> = leafy.flat_map(|(m, c)| [m.start as usize, *c as usize]).collect();
        let leaves = [at(&p.shapes.leaves.0)[0], p.shapes.leaves.1];
        [&at(&p.shapes.corners)[..], &at(&p.shapes.indices), &pictures, &bones, &ground, &masks, &faces, &leaves, &cards].concat()
    }))
}

/// The corners of things that broke since the last call: where they are, how many numbers, and where the first one goes.
#[unsafe(no_mangle)]
pub extern "C" fn pieces() -> *const usize {
    list(with(|p| {
        let new = std::mem::take(&mut p.shapes.new);
        [&at(&p.shapes.corners[new.start * 16..new.end * 16])[..], &[new.start * 64]].concat()
    }))
}

/// Where the heights and the slopes of all hills are, and which of their pictures are new since the last call.
#[unsafe(no_mangle)]
pub extern "C" fn ground() -> *const usize {
    list(with(|p| {
        let g = &mut p.shapes.ground;
        let new = g.clip.as_mut().map(|c| std::mem::take(&mut c.changed)).unwrap_or_default();
        [vec![at(&g.heights)[0], at(&g.slopes)[0]], new].concat()
    }))
}

/// The light that bounces in the level that was drawn last: 1 more than its number, how many points there are each way, where they
/// are, how often they changed, and how many places with pictures for mirrors there are. Then for each picture where
/// it is, and 1 if it is new since the last call.
#[unsafe(no_mangle)]
pub extern "C" fn bounces() -> *const usize {
    list(with(|p| {
        let Some(b) = p.shapes.bounce.as_mut() else { return vec![0] };
        let places = b.mirrors.len();
        let take = |m: &mut Mirror| [at(&m.texels)[0], usize::from(std::mem::take(&mut m.new))];
        let new: Vec<_> = b.mirrors.iter_mut().flat_map(take).collect();
        [&[b.level + 1][..], &b.points, &[at(&b.texels)[0], b.version as usize, places], &new].concat()
    }))
}

/// The samples of a sound.
#[unsafe(no_mangle)]
pub extern "C" fn sound(which: usize) -> *const usize {
    list(with(|p| p.sounds.get(which).map(|s| at(s).to_vec()).unwrap_or_default()))
}

/// What one of three rooms makes of a click, left and then right.
#[unsafe(no_mangle)]
pub extern "C" fn answer(which: usize) -> *const usize {
    list(smolengine::rooms::answer(which, RATE).iter().map(|v| v.to_bits() as usize).collect())
}

/// Lets time pass, and gives the sounds that begin in it: how many, how much of each of the three rooms is around the ears, and then
/// those and all loops that are on. Each is seven numbers: which one, the thing that it comes from, and, as fractions, how loud it
/// is on the left and on the right, how high, which part of it is dull, and how loud it is in the room.
#[unsafe(no_mangle)]
pub extern "C" fn advance(seconds: f64) -> *const usize {
    NOW.set(NOW.get() + seconds);
    list(with(|p| {
        let events = p.live.advance(seconds);
        let heard = p.live.heard(&events);
        for e in &events {
            if let What::Rumble([much, seconds], player) = e.what
                && player == p.live.player()
                && much * 255.0 >= p.rumble[0]
            {
                p.rumble = [much * 255.0, seconds * 1000.0];
            }
        }
        let numbers = |v: &audio::Voice| {
            let [left, right, pitch, dull, echo] =
                [v.sides[0], v.sides[1], v.pitch, v.dull, v.echo].map(|n| n.to_bits() as usize);
            [v.sound, v.of as usize, left, right, pitch, dull, echo]
        };
        let mut all = vec![heard[0].len()];
        all.extend(p.live.room().map(|n| n.to_bits() as usize));
        heard.iter().flatten().for_each(|v| all.extend(numbers(v)));
        all
    }))
}

/// Works out the picture: where the globals, things, rectangles, bones and lists of lights are, then the first and the number of the
/// indices and things for each draw, three times the things: near shadows, far shadows, and in view. The last draws are
/// see-through and have their things once: how many is said first, and how much they glow at the end.
#[unsafe(no_mangle)]
pub extern "C" fn draw(wide: u32, high: u32) -> *const usize {
    list(with(|p| {
        let l = &p.live;
        let (hands, pause) = l.hands();
        let extra = Extra {
            labels: p.labels,
            alarm: l.alarm(),
            paused: l.paused,
            touch: p.touch,
            after: l.after,
            note: l.note.clone(),
            player: l.player(),
            look: l.looked(),
            hands,
            pause,
            ..Extra::default()
        };
        let new = Picture::new(&l.game, &mut p.shapes, &l.sim.world(), (wide, high), &extra);
        let picture = p.picture.insert(new);
        let globals = [&raw const picture.globals as usize, size_of::<Globals>() / 4];
        let mut out = [globals, at(&picture.things), at(&picture.rects), at(&picture.bones), at(&picture.cells)].concat();
        let clear = picture.clear.iter().map(|(mesh, which, _)| (mesh, *which..which + 1));
        // Smoke is drawn like what can be seen through, but all at once: 256 more tells them apart.
        let puffs =
            picture.puffs.iter().map(|(which, _)| (&p.shapes.meshes[p.live.sim.shared.game.kinds.len() + 1], which.clone()));
        out.extend([picture.clear.len() + picture.puffs.len(), picture.grass, picture.lamps.len()]);
        // First the shadows of lamps: which side, and then as the rest.
        for (side, mesh, things) in &picture.lamps {
            let mesh = &p.shapes.meshes[*mesh];
            out.extend([*side, mesh.start, mesh.end, things.start, things.end].map(|n| n as usize));
        }
        for ((mesh, _), parts) in picture.draws.iter().zip(&picture.parts) {
            let mesh = &p.shapes.meshes[*mesh];
            out.extend([mesh.start as usize, mesh.end as usize]);
            out.extend(parts.iter().flat_map(|p| [p.start as usize, p.end as usize]));
        }
        for (mesh, things) in clear.map(|(mesh, things)| (&p.shapes.meshes[*mesh], things)).chain(puffs) {
            out.extend([mesh.start, mesh.end, things.start, things.end].map(|n| n as usize));
        }
        out.extend(picture.clear.iter().map(|c| (c.2 * 255.0) as usize));
        out.extend(picture.puffs.iter().map(|p| 256 + (p.1 * 255.0) as usize));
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

/// How far down the stick or trigger is that stands for the key in the room. Whether that key is down comes with `key`.
#[unsafe(no_mangle)]
pub extern "C" fn lean(part: f32) {
    let name = String::from_utf8(input()).unwrap_or_default();
    with(|p| p.live.lean(&name, part));
}

/// A finger, or the mouse, went down or up at a pixel. True when something of the game's screen is there.
#[unsafe(no_mangle)]
pub extern "C" fn click(finger: i32, touch: bool, down: bool, x: f32, y: f32, wide: u32, high: u32) -> bool {
    with(|p| {
        p.touch |= touch;
        p.live.finger(finger, if down { Touch::Down } else { Touch::Up }, (x, y), (wide, high))
    })
}

/// A finger, or the mouse, moved to a pixel. True when it slides or scrolls something there.
#[unsafe(no_mangle)]
pub extern "C" fn slide(finger: i32, x: f32, y: f32, wide: u32, high: u32) -> bool {
    with(|p| p.live.finger(finger, Touch::Move, (x, y), (wide, high)))
}

/// A wheel turned at a pixel. True when something scrolls there.
#[unsafe(no_mangle)]
pub extern "C" fn wheel(lines: f32, x: f32, y: f32, wide: u32, high: u32) -> bool {
    with(|p| p.live.wheel(lines, (x, y), (wide, high)))
}

/// The mouse or a finger is at a pixel, for games in which the player points at something.
#[unsafe(no_mangle)]
pub extern "C" fn point(x: f32, y: f32, wide: u32, high: u32) {
    with(|p| p.live.point((x, y), (wide, high)));
}

/// The mouse or a finger moved by so many degrees to the right and up, for games in which that turns the player.
#[unsafe(no_mangle)]
pub extern "C" fn steer(right: f32, up: f32) {
    with(|p| p.live.steer(right, up));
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
    // The alarm comes without a tick.
    with(|p| p.live.moment().wrapping_add((p.live.alarm().len() as u32) << 20))
}

/// 1 when paused, 2 when muted, 4 when the game can start again, 8 with another computer, 16 when the mouse turns the
/// player, 32 when nothing should be heard, 64 when keys choose something on the screen, 128 when the next one is for a
/// control: their sum.
#[unsafe(no_mangle)]
pub extern "C" fn state() -> u32 {
    with(|p| {
        let live = &p.live;
        let all = [
            live.paused,
            live.muted,
            live.can_again(),
            live.link.is_some(),
            live.steers(),
            live.quiet(),
            live.chooses()[0],
            live.chooses()[1],
        ];
        all.iter().rev().fold(0, |sum, is| sum * 2 + u32::from(*is))
    })
}

/// Plays the play in the room, and gives the hash of the world at its end. For tests: every system must agree.
#[unsafe(no_mangle)]
pub extern "C" fn replay() -> u64 {
    let play = smolengine::run::Play::parse("test", &String::from_utf8(input()).unwrap_or_default());
    with(|p| play.ok().and_then(|play| smolengine::run::play(&p.live.game, &play).ok()).map_or(0, |r| r.hash))
}

/// The hash of the world as it is now, and its tick. For tests too.
#[unsafe(no_mangle)]
pub extern "C" fn hash() -> u64 {
    with(|p| p.live.sim.world().hash())
}

#[unsafe(no_mangle)]
pub extern "C" fn tick() -> u32 {
    with(|p| p.live.sim.world().tick)
}
