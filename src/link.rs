//! Two computers in one game. Worlds with the same keys end the same everywhere, so only the keys are sent, and each computer
//! works out the world by itself. Nobody can see another world than the other: the slower one is waited for.
//! What carries the lines is not known here, so a browser runs the same code: see src/net.rs and web/player.rs.

use crate::aim::Aim;
use crate::play::{FULL, Keys};
use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};

/// Keys count some ticks after they are pressed, on both computers. The keys of the other one travel meanwhile, so the delay is
/// longer when it is far away, but not longer than half a second: then the game is slow instead.
pub const DELAY: std::ops::RangeInclusive<usize> = 3..=30;
/// How often both compare their worlds, in ticks.
const COMPARE: u64 = 60;
/// The longest line with keys that is taken from another computer.
const LONGEST_LINE: usize = 4096;
/// In seconds.
const PATIENCE: f64 = 10.0;
/// After this without a word, somebody may want to go on alone.
const SILENCE: f64 = 2.0;

/// Of everything that decides how a world goes on. It is worked out while compiling.
#[allow(long_running_const_eval)]
const STAMP: u32 = stamp(&[
    include_bytes!("sim.rs"),
    include_bytes!("aim.rs"),
    include_bytes!("saved.rs"),
    include_bytes!("rules.rs"),
    include_bytes!("world.rs"),
    include_bytes!("mesh.rs"),
    include_bytes!("land.rs"),
    include_bytes!("forces.rs"),
    include_bytes!("soft.rs"),
    include_bytes!("limp.rs"),
    include_bytes!("stance.rs"),
    include_bytes!("route.rs"),
    include_bytes!("model.rs"),
    include_bytes!("figure.rs"),
    include_bytes!("play.rs"),
    include_bytes!("live.rs"),
    include_bytes!("link.rs"),
    include_bytes!("../Cargo.lock"),
]);

/// A number that differs when the files do.
pub const fn stamp(all: &[&[u8]]) -> u32 {
    let (mut stamp, mut file) = (0x811c_9dc5_u32, 0);
    while file < all.len() {
        let mut at = 0;
        while at < all[file].len() {
            stamp = (stamp ^ all[file][at] as u32).wrapping_mul(0x0100_0193);
            at += 1;
        }
        file += 1;
    }
    stamp
}

/// Two computers with the same version see the same world.
pub fn version() -> String {
    format!("{}-{STAMP:08x}", env!("CARGO_PKG_VERSION"))
}

/// Seconds since some moment.
#[cfg(not(target_family = "wasm"))]
fn now() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64()
}

#[cfg(target_family = "wasm")]
thread_local! {
    /// There is no clock, so the browser says how much time goes by.
    pub static NOW: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

#[cfg(target_family = "wasm")]
fn now() -> f64 {
    NOW.get()
}

/// Carries bytes to the other computer and back.
pub trait Wire: Read + Write {
    /// The other one is a little behind and may still need what was sent last.
    fn leave(&mut self) {}
}

/// Stands between the controls when somebody starts the game again. No control can have this name.
const AGAIN: &str = "!";

/// Where a player points, among the controls: @ for the first player and & for the second, then a place or the number of a kind.
const POINTS: [char; 2] = ['@', '&'];

/// Before the name of a control, with how far down it is after a colon.
const LEANS: char = '~';
/// Before the number of a line of the HUD, with which of its values was chosen after a colon.
const SETS: char = '=';
/// Lines with such choices that one computer can send for one tick.
const MOST_SETS: usize = 16;

/// What follows such a sign: a name, and a number.
fn read_pair(text: &str, sign: char) -> Option<(&str, u32)> {
    let (name, n) = text.strip_prefix(sign)?.split_once(':')?;
    Some((name, n.parse().ok()?))
}

fn aim_text(player: usize, aim: Aim) -> String {
    match aim {
        Aim::Place([x, y, z]) => format!("{}{x}:{y}:{z}", POINTS[player]),
        Aim::Kind(kind) => format!("{}{kind}", POINTS[player]),
    }
}

fn read_aim(text: &str) -> Option<(usize, Aim)> {
    let player = POINTS.iter().position(|p| text.starts_with(*p))?;
    let numbers: Vec<i32> = text[1..].split(':').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    let aim = match numbers[..] {
        [x, y, z] => Aim::Place([x, y, z].map(|n| n.clamp(-100_000_000, 100_000_000))),
        [kind] => Aim::Kind(usize::try_from(kind).ok()?),
        _ => return None,
    };
    Some((player, aim))
}

/// The controls that are down in one tick, those that went down in it with a + before them, and now and then what the world
/// looks like.
type Turn = (Vec<String>, u64);

pub struct Link {
    wire: Box<dyn Wire>,
    /// The start of a line whose end has not arrived.
    part: Vec<u8>,
    mine: VecDeque<Turn>,
    theirs: VecDeque<Turn>,
    turns: u64,
    /// In ticks.
    pub delay: usize,
    /// This computer came to the other one, so its player is the second.
    pub second: bool,
    /// When the other computer was last heard, in seconds. A network that fails says nothing.
    heard: f64,
    /// When this side last looked. While it stood still, it could not hear anything.
    looked: f64,
    /// Somebody here wants to start again.
    pub again: bool,
}

/// What both do next.
pub enum Next {
    Step(Keys),
    Again,
    Wait,
}

impl Link {
    /// The wire must not wait when it has nothing to read.
    pub fn new(wire: Box<dyn Wire>, second: bool, delay: usize) -> Self {
        let quiet = || VecDeque::from(vec![Turn::default(); delay]);
        let (mine, theirs) = (quiet(), quiet());
        Self { wire, part: Vec::new(), mine, theirs, turns: 0, delay, second, heard: now(), looked: now(), again: false }
    }

    /// The game stands still because nothing comes from the other computer.
    pub fn silent(&self) -> bool {
        now() - self.heard > SILENCE
    }

    /// Takes the keys of this computer, and gives those of both players for the next tick once they are known. `controls` are
    /// all that the game has, and `world` gives a number that differs when the worlds do.
    pub fn next(&mut self, keys: impl FnOnce() -> Keys, controls: &[&str], world: impl FnOnce() -> u64) -> Result<Next, String> {
        let away = now() - self.looked;
        self.looked = now();
        if away > 1.0 {
            self.heard += away;
        }
        let mut sent = Ok(());
        // Only once for each tick, however long the other computer takes.
        if self.mine.len() <= self.delay {
            // The first player does not move the second one, who has the controls that end in 2.
            let own = |name: &String| {
                let second = format!("{name}2");
                match self.second {
                    true if controls.contains(&second.as_str()) => Some(second),
                    false if name.strip_suffix('2').is_some_and(|n| controls.contains(&n)) => None,
                    _ => Some(name.clone()),
                }
            };
            let keys = keys();
            let pressed = keys.pressed.iter().filter_map(own).map(|p| format!("+{p}"));
            let mut held: Vec<String> = keys.held.iter().filter_map(own).chain(pressed).collect();
            let me = usize::from(self.second);
            // In a script, the one who points is the first player of its own computer.
            held.extend(keys.amounts.iter().filter_map(|a| Some(format!("{LEANS}{}:{}", own(&a.0)?, a.1))));
            held.extend(keys.sets.iter().take(MOST_SETS).map(|s| format!("{SETS}{}:{}", s.0, s.1)));
            held.extend(keys.aim[me].or(keys.aim[0]).map(|aim| aim_text(me, aim)));
            held.extend(std::mem::take(&mut self.again).then(|| AGAIN.to_string()));
            let seen = if self.turns.is_multiple_of(COMPARE) { world() } else { 0 };
            self.turns += 1;
            let line = format!("{} {seen:x}\n", held.join(","));
            sent = self.wire.write_all(line.as_bytes());
            self.mine.push_back((held, seen));
        }
        self.receive()?;
        if self.theirs.is_empty() {
            if now() - self.heard > PATIENCE {
                return Err("nothing was heard from the other computer for 10 s".into());
            }
            return sent.map(|()| Next::Wait).map_err(|_| self.left());
        }
        let (Some(a), Some(b)) = (self.mine.pop_front(), self.theirs.pop_front()) else { return Ok(Next::Wait) };
        if a.1 != b.1 {
            return Err("the two computers do not see the same world any more: do both have the same smolengine?".into());
        }
        // One that is all the way down on one computer does not lean because it does on the other.
        let down = |name: &str| {
            [&a.0, &b.0].iter().any(|one| {
                let leans = |h: &String| read_pair(h, LEANS).is_some_and(|l| l.0 == name);
                one.iter().any(|h| h == name) && !one.iter().any(leans)
            })
        };
        let leans = [&a.0, &b.0].into_iter().flatten().filter_map(|h| read_pair(h, LEANS)).filter(|l| !down(l.0));
        let mut amounts = std::collections::BTreeMap::<String, u8>::new();
        for (name, n) in leans {
            let most = amounts.entry(name.to_string()).or_default();
            *most = (*most).max(n.min(FULL.into()) as u8);
        }
        let mut held = [a.0, b.0].concat();
        held.sort();
        held.dedup();
        if held.iter().any(|h| h == AGAIN) {
            return Ok(Next::Again);
        }
        let pressed = held.iter().filter_map(|h| h.strip_prefix('+')).map(str::to_string).collect();
        let mut aim = [None; 2];
        held.iter().filter_map(|h| read_aim(h)).for_each(|(player, a)| aim[player] = Some(a));
        let sets = held.iter().filter_map(|h| read_pair(h, SETS)).filter_map(|(line, n)| Some((line.parse().ok()?, n))).collect();
        held.retain(|h| !h.starts_with(['+', LEANS, SETS]) && !h.starts_with(POINTS));
        Ok(Next::Step(Keys { held, pressed, aim, amounts: amounts.into_iter().collect(), sets }))
    }

    fn left(&self) -> String {
        "the other computer has left the game".into()
    }

    /// Goes without losing the last keys.
    pub fn leave(mut self) {
        self.wire.leave();
    }

    fn receive(&mut self) -> Result<(), String> {
        let mut some = [0; 1024];
        // The other one is never more than a few ticks ahead, so there is never much to read.
        while self.theirs.len() <= self.delay * 2 {
            match self.wire.read(&mut some) {
                // Its last keys still count.
                Ok(0) if !self.theirs.is_empty() => break,
                Ok(0) => return Err(self.left()),
                Ok(n) => self.part.extend(&some[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) if !self.theirs.is_empty() => break,
                Err(_) => return Err(self.left()),
            }
            while let Some(end) = self.part.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.part.drain(..=end).collect();
                let line = String::from_utf8_lossy(&line);
                let turn = line.trim_end().split_once(' ').and_then(|(held, seen)| {
                    let held = held.split(',').filter(|h| !h.is_empty()).map(str::to_string).collect();
                    Some((held, u64::from_str_radix(seen, 16).ok()?))
                });
                self.heard = now();
                self.theirs.push_back(turn.ok_or("the other computer sent something that is not from smolengine")?);
            }
            if self.part.len() > LONGEST_LINE {
                return Err("the other computer sent something that is not from smolengine".into());
            }
        }
        Ok(())
    }
}
