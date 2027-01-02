//! What grows on hills that are too wide to hold all of it. Each square of it follows from the seed alone, so only those around
//! the players are there, and a square that comes back is as it was. What a rule changed or removed is remembered.

use crate::land::{Land, chance};
use crate::sim::{Shapes, Thing, World};
use crate::texture::Grey;
use crate::things::SQUARE;
use crate::timeline::{Run, hash_runs};
use crate::world::{Body, Game, Paint, Place};
use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::PI;
use std::sync::Arc;

/// How many squares far things are there, counted from the square of a player.
const REACH: i32 = 16;
/// They go when they are this much further.
const STAYS: i32 = REACH + 2;
/// In one tick so many squares can come, unless one is missing that is closer than `CLOSE`.
const EACH_TICK: usize = 4;
const CLOSE: i32 = 8;
/// Smaller from the first of these on, and gone at the second, so that nobody sees them come.
pub const SHRINKS: [f32; 2] = [760.0, 920.0];

/// One `scatter` of a level, and what it needs to know to work out any square.
#[derive(Clone, Debug)]
pub struct Sown {
    pub like: Place,
    /// What it looks like if it does not say so itself.
    pub paint: Paint,
    pub seed: u32,
    /// How high the hills were put. Rules may move them, but what grows must always be the same.
    pub up: f32,
    /// From x and z to x and z.
    pub area: [f32; 4],
    pub apart: f32,
    /// One thing tries to grow in each cell of this size.
    pub cell: f32,
    pub high: [f32; 2],
    /// How many of them grow in each place.
    pub only: Option<Arc<Grey>>,
    pub sizes: [f32; 2],
    pub feet: [f32; 3],
    /// Places where something was put by hand, and how wide that is.
    pub taken: Arc<Vec<[f32; 3]>>,
}

/// For cells of 1, the share of them that keep theirs: with so many others that are too close, all equally likely to be first.
fn kept(r: f32) -> f32 {
    let others = r * r * r * (8.0 / 3.0 - r / 2.0);
    if others < 1e-3 { 1.0 } else { (1.0 - libm::expf(-others)) / others }
}

/// How large the cells must be so that about so many things for each unit of area find a place. Those that are too close to one
/// that came before lose theirs. None: so many never fit.
pub fn cell(many: f32, apart: f32) -> Option<f32> {
    let (mut low, mut high) = (0.0, 1.0);
    if many * apart * apart >= kept(high) {
        return None;
    }
    for _ in 0..24 {
        let r = (low + high) / 2.0;
        if r * r * kept(r) < many * apart * apart { low = r } else { high = r }
    }
    Some(apart / high)
}

/// How many things there are at once, at most, of so many in so much area.
pub fn nearby(many: f32, area: f32) -> f32 {
    many * (PI * (STAYS as f32 * SQUARE).powi(2) / area).min(1.0)
}

impl Sown {
    /// How many there are on one unit of ground.
    pub fn many(&self) -> f32 {
        kept(self.apart / self.cell) / (self.cell * self.cell)
    }

    /// All that grows in a square.
    fn square(&self, land: &Land, square: [i32; 2]) -> Vec<Place> {
        let [from_x, from_z, to_x, to_z] = self.area;
        let low = square.map(|n| n as f32 * SQUARE);
        let inside = |x: f32, z: f32| [(x, low[0]), (z, low[1])].iter().all(|(n, low)| (*low..low + SQUARE).contains(n));
        let cells = [(low[0], from_x, to_x), (low[1], from_z, to_z)]
            .map(|(low, from, to)| [low.max(from), (low + SQUARE).min(to)].map(|n| ((n - from) / self.cell).floor() as i32));
        let close = |t: &&[f32; 3]| {
            let far = (t[0] - low[0] - SQUARE / 2.0).abs().max((t[1] - low[1] - SQUARE / 2.0).abs());
            far < SQUARE / 2.0 + t[2] + self.apart
        };
        let taken: Vec<&[f32; 3]> = self.taken.iter().filter(close).collect();
        let number = |n: u32, c: i32, r: i32| chance(self.seed.wrapping_mul(8).wrapping_add(n), c, r);
        let place = |c: i32, r: i32| {
            (from_x + (c as f32 + number(0, c, r)) * self.cell, from_z + (r as f32 + number(1, c, r)) * self.cell)
        };
        let mut all = Vec::new();
        for (c, r) in (cells[1][0]..=cells[1][1]).flat_map(|r| (cells[0][0]..=cells[0][1]).map(move |c| (c, r))) {
            let (x, z) = place(c, r);
            if !inside(x, z) || !(from_x..to_x).contains(&x) || !(from_z..to_z).contains(&z) {
                continue;
            }
            // The cells are at least as large as `apart`, so only those next to it matter.
            let first = (number(2, c, r), c, r);
            let loses = |(i, k): (i32, i32)| {
                let (a, b) = place(c + i, r + k);
                (number(2, c + i, r + k), c + i, r + k) > first && (a - x).powi(2) + (b - z).powi(2) < self.apart.powi(2)
            };
            let free = |t: &&[f32; 3]| (t[0] - x).powi(2) + (t[1] - z).powi(2) > (t[2] + self.apart).powi(2);
            let high = land.at(x, z).is_some_and(|h| (self.high[0]..=self.high[1]).contains(&(h + self.up)));
            let around = (-1..=1).flat_map(|i| (-1..=1).map(move |k| (i, k)));
            let here = self.only.as_ref().is_none_or(|g| number(5, c, r) < g.over(land.size(), x, z));
            if !high || !here || !taken.iter().all(free) || around.into_iter().any(loses) || !land.grows(x, z) {
                continue;
            }
            let size = self.sizes[0] + (self.sizes[1] - self.sizes[0]) * number(4, c, r);
            let Some(y) = stand(self.feet, true, size, x, z, |x, z| Some(land.at(x, z)? + self.up)) else { continue };
            let mut new = Place { at: [x, y, z], turn: number(3, c, r) * 360.0, scattered: true, ..self.like.clone() };
            if size != 1.0 {
                new.paint.get_or_insert(self.paint).looks[3] = size;
            }
            all.push(new);
        }
        all
    }
}

/// How high the middle of something is that stands on the ground with these feet: how far they are below it, and how wide and deep.
pub fn stand(
    [low, wide, deep]: [f32; 3],
    stays: bool,
    size: f32,
    x: f32,
    z: f32,
    ground: impl Fn(f32, f32) -> Option<f32>,
) -> Option<f32> {
    let sides = [(0.0, 0.0), (wide, deep), (-wide, deep), (wide, -deep), (-wide, -deep)];
    let under = sides.iter().filter_map(|s| ground(x + s.0 * 0.7, z + s.1 * 0.7));
    // What stays there reaches into the ground all around. What moves must not begin inside of it.
    let ground = under.reduce(if stays { f32::min } else { f32::max })?;
    Some(ground + low * if stays { size } else { 1.0 } + if stays { 0.0 } else { 0.02 })
}

/// For each thing of a square its number there, and the id.
type Squares = BTreeMap<[i32; 2], Vec<(u32, u32)>>;

/// Which squares are there now.
#[derive(Clone, Default)]
pub struct Grown {
    squares: Arc<Squares>,
    /// What was removed or changed in squares that went.
    pub taken: Arc<BTreeSet<([i32; 2], u32)>>,
    pub many: usize,
    /// The squares of the players, and whether all around them is there.
    eyes: Vec<[i32; 2]>,
    done: bool,
}

impl World {
    /// Lets what grows come and go as the players move.
    pub(crate) fn grow(&mut self, game: &Game, shapes: &Shapes) -> Result<(), String> {
        let sown = &game.sown[self.level];
        let Some((_, land)) = self.wide_land(game).filter(|_| !sown.is_empty()) else { return Ok(()) };
        let square = |at: [f32; 3]| [at[0], at[2]].map(|n| (n / SQUARE).floor() as i32);
        let mut eyes: Vec<[i32; 2]> = (0..2).filter_map(|p| Some(square(self.followed(game, p)?.at))).collect();
        eyes.dedup();
        if eyes.is_empty() {
            eyes.push([0; 2]);
        }
        if self.grown.done && self.grown.eyes == eyes {
            return Ok(());
        }
        let far = |s: &[i32; 2]| eyes.iter().map(|e| (e[0] - s[0]).pow(2) + (e[1] - s[1]).pow(2)).min().unwrap_or(0);
        let all = |s: [i32; 2]| sown.iter().flat_map(move |w| w.square(land, s));
        if self.grown.eyes != eyes {
            let gone: Vec<[i32; 2]> = self.grown.squares.keys().filter(|s| far(s) > STAYS * STAYS).copied().collect();
            for s in gone {
                let Some(things) = Arc::make_mut(&mut self.grown.squares).remove(&s) else { continue };
                self.grown.many -= things.len();
                let places: Vec<Place> = all(s).collect();
                for (n, id) in things {
                    let (i, p) = (self.find(id), &places[n as usize]);
                    match i.filter(|i| self.things[*i].is_still(p)) {
                        Some(i) => drop(self.remove(i)),
                        // ponytail: what a rule changed stays there for good, and counts as one of its own.
                        None => drop(Arc::make_mut(&mut self.grown.taken).insert((s, n))),
                    }
                }
            }
            // Those that went do not count any more.
            self.things.sweep();
        }
        let around = eyes.iter().flat_map(|e| {
            (-REACH..=REACH).flat_map(move |x| (-REACH..=REACH).map(move |z| (x, z))).map(move |(x, z)| [e[0] + x, e[1] + z])
        });
        let missing = around.filter(|s| far(s) <= REACH * REACH && !self.grown.squares.contains_key(s));
        let missing: BTreeSet<(i32, [i32; 2])> = missing.map(|s| (far(&s), s)).collect();
        // Here the level begins, or somebody was put elsewhere.
        let at_once = missing.first().is_some_and(|m| m.0 < CLOSE * CLOSE);
        let now = if at_once { missing.len() } else { EACH_TICK };
        (self.grown.eyes, self.grown.done) = (eyes.clone(), missing.len() <= now);
        for (_, s) in missing.into_iter().take(now) {
            let mut things = Vec::new();
            for (n, p) in all(s).enumerate().map(|(n, p)| (n as u32, p)) {
                if self.grown.taken.contains(&(s, n)) {
                    continue;
                }
                self.grown.many += 1;
                let i = self.add(game, shapes, p.kind, p.at, p.turn, p.fields)?;
                things.push((n, self.things[i].id));
                self.things[i].paint = p.paint;
                self.lay_down(i, game.kinds[p.kind].body == Body::Fixed);
            }
            Arc::make_mut(&mut self.grown.squares).insert(s, things);
        }
        Ok(())
    }
}

/// The things of a file that are only there while a player is near.
#[derive(Clone, Debug)]
pub struct Spot {
    pub name: String,
    /// Its middle: x and z. It comes when a player is closer to it than `near`.
    pub at: [f32; 2],
    pub near: f32,
    pub things: Vec<Place>,
}

/// A thing while its place is not there.
#[derive(Clone)]
struct Kept {
    it: Thing,
    /// What `after`, `effect` and `ready` had for it, as the world has them.
    later: Vec<(u32, u32, String)>,
    waits: Vec<((u32, bool, String), Vec<u32>)>,
    /// Its timelines.
    runs: Vec<Run>,
    /// When it went: its time stands still until it is back.
    tick: u32,
}

/// Which places are there now. Their things keep their numbers, so whoever knows one still does when it is back.
#[derive(Clone, Default)]
pub struct Near {
    /// The number of the first thing of each, whether it is there, and whether it ever was.
    pub spots: Vec<(u32, bool, bool)>,
    /// What is no more as its file says, by the numbers of the things. Nothing: it was removed.
    kept: Arc<BTreeMap<u32, Option<Kept>>>,
    /// What stayed when its place went: the number of the place, and its own there.
    stay: Vec<(usize, usize)>,
}

impl Near {
    /// Adds all of it to the bytes of a hash, the things as the world adds its own.
    pub(crate) fn bytes(&self, w: &World, b: &mut Vec<u8>) {
        b.extend(self.spots.iter().flat_map(|s| [u8::from(s.1), u8::from(s.2)]));
        b.extend(self.stay.iter().flat_map(|s| [s.0 as u32, s.1 as u32]).flat_map(u32::to_le_bytes));
        for (id, k) in &*self.kept {
            b.extend(id.to_le_bytes());
            let Some(k) = k else { continue };
            w.bytes(&k.it, b);
            b.extend(format!("{} {:?}", k.tick, k.later).bytes());
            for (key, ends) in &k.waits {
                b.extend(format!("{key:?} {ends:?}").bytes());
            }
            b.extend(hash_runs(&k.runs).bytes());
        }
    }
}

impl World {
    /// Lets places come and go as the players move. `begins`: the level does, and without a player its middle counts. Later
    /// nothing changes while there is none, like after a fall, until the next one is there. `all`: they come from any distance,
    /// for who wants to see the whole level.
    pub(crate) fn come(&mut self, game: &Game, shapes: &Shapes, begins: bool, all: bool) -> Result<(), String> {
        let spots = &game.spots[self.level];
        if spots.is_empty() {
            return Ok(());
        }
        let mut eyes: Vec<[f32; 3]> = (0..2).filter_map(|p| Some(self.followed(game, p)?.at)).collect();
        if eyes.is_empty() {
            if !begins {
                return Ok(());
            }
            eyes.push([0.0; 3]);
        }
        let near = |x: f32, z: f32, far: f32| all || eyes.iter().any(|e| (e[0] - x).powi(2) + (e[2] - z).powi(2) < far * far);
        // It goes only when it is somewhat further away, or it would come and go with each step.
        let out = |s: &Spot| s.near * 1.2 + 10.0;
        for (n, s) in spots.iter().enumerate() {
            if self.near.spots[n].1 && !near(s.at[0], s.at[1], out(s)) {
                self.near.spots[n].1 = false;
                self.near.stay.extend((0..s.things.len()).map(|i| (n, i)));
            }
        }
        for (n, i) in std::mem::take(&mut self.near.stay) {
            let (s, id) = (&spots[n], self.near.spots[n].0 + i as u32);
            let Some(k) = self.find(id) else {
                Arc::make_mut(&mut self.near.kept).insert(id, None);
                continue;
            };
            let t = &self.things[k];
            // What somebody took along stays with them, and what still happens to a thing happens.
            if near(t.at[0], t.at[2], out(s)) || self.bound(t) {
                self.near.stay.push((n, i));
                continue;
            }
            // Its body goes with it.
            let (still, mut it) = (t.is_still(&s.things[i]), t.clone());
            (it.body, it.soft) = (None, None);
            let (mut later, mut waits) = (Vec::new(), Vec::new());
            // ponytail: looks through all timers for each thing that goes, at most 10,000. Sort them by thing if that gets slow.
            self.later.retain(|l| {
                if l.1 == id {
                    later.push(l.clone());
                }
                l.1 != id
            });
            self.waits.retain(|key, ends| {
                if key.0 == id {
                    waits.push((key.clone(), std::mem::take(ends)));
                }
                key.0 != id
            });
            let runs: Vec<Run> = self.runs.extract_if(.., |r| r.who == Some(id)).collect();
            let changed = !still || !later.is_empty() || !waits.is_empty() || !runs.is_empty();
            let kept = Kept { it, later, waits, runs, tick: self.tick };
            if changed {
                Arc::make_mut(&mut self.near.kept).insert(id, Some(kept));
            } else if self.near.kept.contains_key(&id) {
                Arc::make_mut(&mut self.near.kept).remove(&id);
            }
            self.remove(k);
        }
        for (n, s) in spots.iter().enumerate() {
            if !self.near.spots[n].1 && near(s.at[0], s.at[1], s.near) {
                self.bring(game, shapes, n, s)?;
            }
        }
        Ok(())
    }

    /// Whether a thing is limp, or joined to another one. Then it has to stay.
    fn bound(&self, t: &Thing) -> bool {
        let p = &self.physics.0;
        let joined = |b| p.impulse_joints.iter().any(|(_, j)| j.body1() == b || j.body2() == b);
        // Cloth that hangs on it, too.
        let hangs = |b| p.soft_bodies.iter().any(|(_, s)| s.particle_attachments().iter().any(|a| a.body == b));
        t.limp || self.tied(t) > 0 || t.body.is_some_and(|b| joined(b) || hangs(b))
    }

    /// Puts all things of a place where they were when it went, or for the first time where its file says.
    fn bring(&mut self, game: &Game, shapes: &Shapes, n: usize, s: &Spot) -> Result<(), String> {
        let (first, _, before) = self.near.spots[n];
        self.near.spots[n] = (first, true, true);
        self.near.stay.retain(|l| l.0 != n);
        let missing: Vec<(u32, &Place)> = (first..).zip(&s.things).filter(|t| self.find(t.0).is_none()).collect();
        for (id, p) in missing {
            let k = match self.near.kept.get(&id) {
                Some(None) => continue,
                k => k.cloned().flatten(),
            };
            self.again = Some(id);
            let i = self.add(game, shapes, p.kind, p.at, p.turn, p.fields.clone())?;
            let t = &mut self.things[i];
            (t.paint, t.started) = (p.paint, before);
            if let Some(k) = k {
                let away = self.tick - k.tick;
                (t.at, t.turn, t.rot, t.vel) = (k.it.at, k.it.turn, k.it.rot, k.it.vel);
                (t.paint, t.fields, t.glide) = (k.it.paint, k.it.fields, k.it.glide);
                t.glide.iter_mut().for_each(|g| g.start += away);
                t.mind = k.it.mind;
                t.mind.iter_mut().for_each(|m| m.since += away);
                for mut r in k.runs {
                    r.later.iter_mut().for_each(|l| l.0 += away);
                    self.runs.push(r);
                }
                for mut l in k.later {
                    l.0 += away;
                    self.later.push(l);
                }
                for (key, mut ends) in k.waits {
                    ends.iter_mut().for_each(|end| *end += away);
                    *self.waits.entry(key).or_default() = ends;
                }
            }
            let t = &self.things[i];
            let (pose, body) = (t.pose(), t.body);
            if let Some(body) = body {
                self.physics.place(body, pose);
            }
        }
        // Until then nothing can be found by its number.
        self.things.sort();
        self.place_wheels();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::land::parse;

    fn sown(many: f32, apart: f32) -> Sown {
        let paint = Paint { color: 0, looks: [0.0; 6] };
        let like = Place { kind: 0, at: [0.0; 3], turn: 0.0, fields: Vec::new(), paint: None, scattered: true };
        let (area, cell) = ([-9000.0, -9000.0, 9000.0, 9000.0], cell(many, apart).unwrap());
        let (high, sizes) = ([-1e4, 1e4], [1.0, 2.0]);
        Sown {
            like,
            paint,
            seed: 7,
            up: 0.0,
            area,
            apart,
            cell,
            high,
            only: None,
            sizes,
            feet: [1.0, 0.2, 0.2],
            taken: Arc::default(),
        }
    }

    #[test]
    fn as_many_grow_as_asked_for_and_never_too_close() {
        // Hills that are nearly level, so that nothing is too steep.
        let land = Land::new(&parse("hills 20480 1 20480 3").unwrap(), None);
        for (many, apart) in [(1.0 / 150.0, 6.0), (1.0 / 1500.0, 12.0), (1.0 / 450.0, 4.0), (0.02, 4.0), (0.0001, 1.0)] {
            let (s, mut all) = (sown(many, apart), Vec::new());
            for square in (-12..12).flat_map(|x| (100..124).map(move |z| [x, z])) {
                all.extend(s.square(&land, square).iter().map(|p| p.at));
            }
            let want = many * (24.0 * SQUARE).powi(2);
            assert!((all.len() as f32 / want - 1.0).abs() < 0.06 + 3.0 / want.sqrt(), "{many} {apart}: {} of {want}", all.len());
            all.sort_by(|a, b| a[0].total_cmp(&b[0]));
            for (i, a) in all.iter().enumerate() {
                for b in all[i + 1..].iter().take_while(|b| b[0] - a[0] < apart) {
                    assert!((a[0] - b[0]).hypot(a[2] - b[2]) > apart * 0.999, "{a:?} {b:?}");
                }
            }
        }
        assert!(cell(0.1, 6.0).is_none());
    }
}
