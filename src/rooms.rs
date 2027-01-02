//! What walls and rooms do to sounds: what is behind a wall is dull and quiet, and a room answers by its size and by what it is made
//! of. All of it is only worked out for the ears, so nothing here changes a world.

use crate::audio::Voice;
use crate::sim::{Shapes, World};
use crate::world::{Body, COVERED, Game, Kind, MOST_GROUPS, Sound};
use rapier3d::math::Vector;
use rapier3d::prelude::Ray;

/// From so far away nothing comes back any more.
const FAR: f32 = 60.0;
/// The ways in which the ears look for walls: along the axes, and to the corners.
const WAYS: usize = 14;
/// How much of a sound comes through a wall, and how many walls count.
const THROUGH: f32 = 0.45;
const MOST_WALLS: i32 = 3;
/// Seconds until it is silent in the three rooms that all others are mixed from.
pub const RINGS: [f32; 3] = [0.4, 1.3, 4.0];
/// What comes through walls has little above this many waves a second. The same is in web/player.js.
const DULL: f32 = 600.0;
/// Ticks for which others stay quiet after somebody spoke, so that they do not come back between two sentences.
const HOLD: u32 = 20;

/// What the ears know about the place where they are, and who speaks.
#[derive(Default)]
pub struct Hearing {
    /// How far away a wall is on each way, and how much of a sound it keeps. Nothing where the way is open.
    walls: Vec<Option<[f32; 2]>>,
    next: usize,
    now: u32,
    /// Until when a sound of each group lasts.
    until: [u32; MOST_GROUPS],
}

fn way(i: usize) -> Vector {
    let side = |bit: usize| if i & bit == 0 { 1.0 } else { -1.0 };
    match i {
        0..6 => [Vector::X, Vector::Y, Vector::Z][i / 2] * side(1),
        _ => Vector::new(side(1), side(2), side(4)).normalize(),
    }
}

/// How much of a sound a surface keeps.
fn keeps(k: &Kind) -> f32 {
    // By the number in `PATTERNS`: stone and water, then grass, leaves and open land.
    match k.skin[1] as i32 {
        _ if k.skin[3] % COVERED > 0.5 => 0.05,
        1 | 2 | 4 | 6 | 8 | 10 => 0.06,
        7 | 12 | 13 => 0.6,
        _ => 0.17,
    }
}

/// The first wall on a way, other than `known` and what is at one of the two ends.
fn wall(game: &Game, w: &World, shapes: &Shapes, from: Vector, to: Vector, known: &[usize]) -> Option<(usize, f32)> {
    let looked = w.looked.get();
    let found = w.meets(game, shapes, &Ray::new(from, to - from), &|n, t| {
        let at = Vector::from(t.at);
        let k = &game.kinds[t.kind];
        t.alive
            && matches!(k.body, Body::Fixed | Body::Moving)
            && k.liquid == 0.0
            && at != from
            && at != to
            && !known.contains(&n)
    });
    // Ears are no rule, and no script pays for them.
    w.looked.set(looked);
    found
}

/// How much of a sound from a place comes to the ears on a free way, and how much through walls.
pub fn between(game: &Game, w: &World, shapes: &Shapes, ears: Vector, at: Vector) -> [f32; 2] {
    let through = |to: Vector| {
        let mut known = Vec::new();
        while let Some((n, _)) = wall(game, w, shapes, ears, to, &known).filter(|_| known.len() < MOST_WALLS as usize) {
            known.push(n);
        }
        THROUGH.powi(known.len() as i32)
    };
    let straight = through(at);
    if straight == 1.0 {
        return [1.0, 0.0];
    }
    // Around the edge of a door or over a wall some of it is free.
    let side = (at - ears).cross(Vector::Y).normalize_or_zero();
    let around = [side, -side, Vector::Y].into_iter().filter(|o| wall(game, w, shapes, ears, at + *o, &[]).is_none());
    let free = around.count() as f32 * 0.2;
    [free, (1.0 - free) * straight]
}

impl Hearing {
    /// Looks around a little more each time, because walls do not move much.
    pub fn look(&mut self, game: &Game, w: &World, shapes: &Shapes, ears: Vector) {
        let new = self.walls.is_empty();
        self.walls.resize(WAYS, None);
        for _ in 0..if new { WAYS } else { 2 } {
            self.next = (self.next + 1) % WAYS;
            let found = wall(game, w, shapes, ears, ears + way(self.next) * FAR, &[]);
            self.walls[self.next] = found.map(|(n, part)| [part * FAR, keeps(&game.kinds[w.things[n].kind])]);
        }
    }

    /// Seconds until it is silent again, and how much of the sound comes back at all: none outdoors.
    /// ponytail: one room around the ears, not the one around each sound. A second look from there would know that one too.
    pub fn rings(&self) -> [f32; 2] {
        let all = self.walls.iter().flatten();
        let (n, far) = (all.clone().count() as f32, all.clone().map(|w| w[0]).sum::<f32>());
        let whole = self.walls.len().max(1) as f32;
        let (open, kept) = (1.0 - n / whole, all.map(|w| w[1]).sum::<f32>());
        if open >= 0.5 {
            return [0.0; 2];
        }
        // As Eyring has it, for a room in which a sound goes four thirds of this way from wall to wall. An open way keeps all.
        let lost = -libm::logf(1.0 - (kept / whole + open).min(0.95));
        [0.054 * far / n / lost, (1.0 - 2.0 * open).powi(2)]
    }

    /// How much of each of the `RINGS` this room is.
    pub fn room(&self) -> [f32; 3] {
        let [rings, much] = self.rings();
        let at = (libm::logf(rings.max(0.01) / RINGS[0]) / libm::logf(RINGS[1] / RINGS[0])).clamp(0.0, 2.0);
        // A room with curtains is as good as none.
        let much = much * (rings / RINGS[0]).min(1.0);
        [0.0, 1.0, 2.0].map(|i: f32| much * (1.0 - (at - i).abs()).max(0.0))
    }

    /// Notes that a sound is heard, which may make others quieter.
    pub fn note(&mut self, s: &Sound, pitch: f32, now: u32) {
        if let Some(g) = s.group {
            let long = if s.loops { 0.0 } else { s.seconds / pitch * 60.0 };
            self.until[g] = self.until[g].max(now + long as u32 + HOLD);
        }
    }

    /// How loud the game has the group of a sound now.
    pub fn part(&self, game: &Game, w: &World, s: &Sound, now: u32) -> f32 {
        let Some(which) = s.group else { return 1.0 };
        let g = &game.groups[which];
        let under = g.under.filter(|(other, _)| now < self.until[*other]);
        w.show.volumes[which].unwrap_or(g.volume) * under.map_or(1.0, |u| u.1)
    }

    /// Makes groups quieter while others speak, and as loud as the game and the player want them.
    pub fn mix(&mut self, game: &Game, w: &World, now: u32, own: &[f32; MOST_GROUPS], voices: &mut [Vec<Voice>; 2]) {
        if now < self.now {
            self.until = [0; MOST_GROUPS];
        }
        self.now = now;
        voices.iter().flatten().for_each(|v| self.note(&game.sounds[v.sound], v.pitch, now));
        for v in voices.iter_mut().flatten() {
            let s = &game.sounds[v.sound];
            let part = self.part(game, w, s, now) * s.group.map_or(1.0, |g| own[g]);
            v.sides = v.sides.map(|s| s * part);
            v.echo *= part;
        }
    }
}

/// How many samples ago each of the delays heard what it says now, for the middle room. Primes, so that they never meet.
const LINES: [usize; 8] = [1103, 1277, 1493, 1693, 1933, 2203, 2477, 2797];

/// One room: delays that feed each other, and lose the high parts first.
struct Room {
    lines: [Vec<f32>; 8],
    /// What is left of a sound after each delay.
    left: [f32; 8],
    low: [f32; 8],
    loud: f32,
    at: usize,
}

impl Room {
    fn new(which: usize, rate: u32) -> Self {
        let size = [0.4, 1.0, 1.9][which] * rate as f32 / 48000.0;
        let long = LINES.map(|n| (n as f32 * size) as usize | 1);
        let left = long.map(|n| libm::powf(0.001, n as f32 / rate as f32 / RINGS[which]));
        // All three are equally loud for the same sound.
        Self { lines: long.map(|n| vec![0.0; n]), left, low: [0.0; 8], loud: [0.781, 0.704, 0.598][which], at: 0 }
    }

    fn next(&mut self, v: f32) -> [f32; 2] {
        let mut all = [0.0; 8];
        for (i, line) in self.lines.iter().enumerate() {
            let heard = line[self.at % line.len()];
            self.low[i] += (heard - self.low[i]) * 0.6;
            all[i] = self.low[i] * self.left[i];
        }
        // Each gets what the others say, and nothing is added or lost by that.
        let sum = all.iter().sum::<f32>() / 4.0;
        for (i, line) in self.lines.iter_mut().enumerate() {
            let n = self.at % line.len();
            line[n] = v + sum - all[i];
        }
        self.at += 1;
        let side = |from: usize| (all[from] - all[from + 2] + all[from + 4] - all[from + 6]) * self.loud;
        [side(0), side(1)]
    }
}

/// What one of the rooms makes of a single click: the left side, and then the right one. Who adds this up for each sample of a sound
/// gets the same as from `Rooms`.
pub fn answer(which: usize, rate: u32) -> Vec<f32> {
    let mut room = Room::new(which, rate);
    let n = (RINGS[which] * rate as f32) as usize;
    let all: Vec<[f32; 2]> = (0..n).map(|i| room.next(f32::from(u8::from(i == 0)))).collect();
    [0, 1].into_iter().flat_map(|side| all.iter().map(move |v| v[side])).collect()
}

/// Takes the high parts away. The same as `lowpass` in a browser.
#[derive(Clone, Copy, Default)]
struct Low([f32; 4]);

impl Low {
    fn next(&mut self, v: f32, rate: f32) -> f32 {
        let turn = std::f32::consts::TAU * DULL / rate;
        let (cos, alpha) = (libm::cosf(turn), libm::sinf(turn) / 2.0);
        let [v1, v2, o1, o2] = self.0;
        let o = ((1.0 - cos) / 2.0 * (v + 2.0 * v1 + v2) + 2.0 * cos * o1 - (1.0 - alpha) * o2) / (1.0 + alpha);
        self.0 = [v, v1, o, o1];
        o
    }
}

/// What all voices together send through walls and into the room.
pub struct Rooms {
    low: [Low; 2],
    rooms: [Room; 3],
    now: [f32; 3],
}

impl Rooms {
    pub fn new(rate: u32) -> Self {
        Self { low: Default::default(), rooms: [0, 1, 2].map(|i| Room::new(i, rate)), now: [0.0; 3] }
    }

    /// Adds what comes of this to the samples: left and right, and then what the room gets.
    pub fn fill(&mut self, out: &mut [f32], sent: &[[f32; 3]], room: [f32; 3], rate: f32) {
        for (pair, [left, right, echo]) in out.as_chunks_mut::<2>().0.iter_mut().zip(sent) {
            for (i, v) in [left, right].into_iter().enumerate() {
                pair[i] += self.low[i].next(*v, rate);
            }
            for (i, r) in self.rooms.iter_mut().enumerate() {
                self.now[i] += (room[i] - self.now[i]).clamp(-2.0 / rate, 2.0 / rate);
                let [left, right] = r.next(echo * self.now[i]);
                (pair[0], pair[1]) = (pair[0] + left, pair[1] + right);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How loud it is in each tenth of a second.
    fn loud(all: &[f32]) -> Vec<f32> {
        all.chunks(4800).map(|c| c.iter().map(|v| v * v).sum::<f32>()).collect()
    }

    #[test]
    fn a_room_rings_as_long_as_it_says_and_no_room_is_louder() {
        for (which, rings) in RINGS.into_iter().enumerate() {
            let all = answer(which, 48000);
            let (left, right) = all.split_at(all.len() / 2);
            let whole = [left, right].map(|s| s.iter().map(|v| v * v).sum::<f32>());
            assert!(whole.iter().all(|w| (0.9..1.1).contains(w)), "{which} {whole:?}");
            // 60 dB in this time, so 30 in half of it. What is high goes sooner.
            let parts = loud(left);
            let (from, to) = (parts[0], parts[parts.len() / 2]);
            let fell = 10.0 * (from / to).log10();
            assert!((24.0..45.0).contains(&fell), "{which} in {rings} s: {fell} dB in the first half");
            assert!(left != right);
        }
    }

    /// A browser adds up `answer` for each sample, and must say the same.
    #[test]
    fn a_browser_and_a_window_ring_alike() {
        for which in 0..3 {
            let (mut rooms, mut out, mut room) = (Rooms::new(48000), vec![0.0; 9600], [0.0; 3]);
            room[which] = 1.0;
            rooms.now = room;
            let mut sent = vec![[0.0; 3]; 4800];
            sent[0][2] = 1.0;
            rooms.fill(&mut out, &sent, room, 48000.0);
            let all = answer(which, 48000);
            let same = |i: usize| (out[i * 2] - all[i]).abs() < 1e-6 && (out[i * 2 + 1] - all[all.len() / 2 + i]).abs() < 1e-6;
            assert!((0..4800).all(same), "{which}");
        }
    }

    #[test]
    fn walls_take_what_is_high() {
        let after = |hertz: f32| {
            let mut low = Low::default();
            let all: Vec<f32> =
                (0..9600).map(|i| low.next((i as f32 * hertz / 48000.0 * std::f32::consts::TAU).sin(), 48000.0)).collect();
            all[4800..].iter().fold(0.0f32, |a, b| a.max(b.abs()))
        };
        assert!(after(100.0) > 0.95 && after(3000.0) < 0.06, "{} {}", after(100.0), after(3000.0));
    }
}
