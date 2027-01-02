//! All things of a world. Most of a large world stands still, so a tick only looks at those that are awake. Who writes to a
//! thing wakes it, and `rest` lets those fall asleep that nothing will happen to. Only the speed depends on who sleeps.

use crate::sim::{Thing, World};
use std::collections::BTreeMap;
use std::ops::{Deref, Index, IndexMut};
use std::sync::Arc;

/// A thing that did nothing for so many ticks falls asleep.
const ASLEEP: u8 = 8;
/// Sleeping things lie in squares of this size, so that whole squares can be out of view.
pub const SQUARE: f32 = 64.0;

/// The sleeping things of one kind in one square.
#[derive(Clone)]
pub struct Square {
    pub all: Vec<u32>,
    /// The lowest and the highest of them, and the size of the largest.
    pub low: f32,
    pub high: f32,
    pub size: f32,
}

/// Places in the list are in the order in which things were made, and so are all lists of them here.
#[derive(Clone, Default)]
pub struct Things {
    all: Vec<Thing>,
    awake: Vec<u32>,
    // These two hardly ever change, and a search keeps thousands of worlds.
    kinds: Arc<Vec<Vec<u32>>>,
    squares: Arc<Squares>,
}

/// By the kind, and then by the square.
pub type Squares = BTreeMap<(u32, i32, i32), Square>;

impl Deref for Things {
    type Target = [Thing];
    fn deref(&self) -> &[Thing] {
        &self.all
    }
}

impl std::fmt::Debug for Things {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        self.all.fmt(f)
    }
}

impl Index<usize> for Things {
    type Output = Thing;
    fn index(&self, i: usize) -> &Thing {
        &self.all[i]
    }
}

impl IndexMut<usize> for Things {
    fn index_mut(&mut self, i: usize) -> &mut Thing {
        if self.all[i].calm >= ASLEEP {
            self.wake(i);
        }
        self.all[i].calm = 0;
        &mut self.all[i]
    }
}

fn square(t: &Thing) -> (u32, i32, i32) {
    (t.kind as u32, (t.at[0] / SQUARE).floor() as i32, (t.at[2] / SQUARE).floor() as i32)
}

/// Puts one into its square.
fn lay(squares: &mut Squares, t: &Thing, i: u32) {
    let (high, size) = (t.at[1], t.paint.map_or(0.0, |p| p.looks[3]));
    let s = squares.entry(square(t)).or_insert_with(|| Square { all: Vec::new(), low: high, high, size });
    (s.low, s.high, s.size) = (s.low.min(high), s.high.max(high), s.size.max(size));
    let n = s.all.partition_point(|n| *n < i);
    s.all.insert(n, i);
}

impl Things {
    pub fn push(&mut self, t: Thing) {
        let (i, kinds) = (self.all.len() as u32, Arc::make_mut(&mut self.kinds));
        if kinds.len() <= t.kind {
            kinds.resize(t.kind + 1, Vec::new());
        }
        kinds[t.kind].push(i);
        self.awake.push(i);
        self.all.push(t);
    }

    /// Puts all in order again, after some came back with the numbers that they had.
    pub(crate) fn sort(&mut self) {
        let mut order: Vec<(usize, u32)> = self.all.iter().enumerate().map(|(i, t)| (t.id as usize, i as u32)).collect();
        order.sort_unstable();
        let mut all: Vec<Option<Thing>> = std::mem::take(self).all.into_iter().map(Some).collect();
        for t in order.into_iter().filter_map(|(_, i)| all[i as usize].take()) {
            let i = self.all.len();
            let sleeps = t.calm >= ASLEEP;
            self.push(t);
            if sleeps {
                self.lay_down(i);
            }
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    fn wake(&mut self, i: usize) {
        let (key, squares) = (square(&self.all[i]), Arc::make_mut(&mut self.squares));
        if let Some(s) = squares.get_mut(&key) {
            s.all.retain(|n| *n != i as u32);
            if s.all.is_empty() {
                squares.remove(&key);
            }
        }
        if let Err(n) = self.awake.binary_search(&(i as u32)) {
            self.awake.insert(n, i as u32);
        }
    }

    /// For rules that know other reasons to do something.
    pub fn wake_all(&mut self) {
        self.squares = Arc::default();
        self.awake = (0..self.all.len() as u32).collect();
        self.all.iter_mut().for_each(|t| t.calm = 0);
    }

    pub fn awake(&self) -> impl ExactSizeIterator<Item = usize> + Clone {
        self.awake.iter().map(|i| *i as usize)
    }

    /// The first awake one from this place on.
    pub fn next(&self, from: usize) -> Option<usize> {
        self.awake.get(self.awake.partition_point(|i| (*i as usize) < from)).map(|i| *i as usize)
    }

    /// All that are awake, to change them for what does not keep them from falling asleep.
    pub fn awake_mut(&mut self) -> impl Iterator<Item = &mut Thing> {
        let (mut all, mut next) = (self.all.iter_mut(), 0);
        self.awake.iter().filter_map(move |i| {
            let skip = *i as usize - std::mem::replace(&mut next, *i as usize + 1);
            all.nth(skip)
        })
    }

    /// Those of one kind, also the removed ones until the end of the tick.
    pub fn of(&self, kind: usize) -> impl ExactSizeIterator<Item = usize> + Clone {
        self.kinds.get(kind).map_or(&[][..], |all| all).iter().map(|i| *i as usize)
    }

    /// What sleeps, of all kinds.
    pub fn squares(&self) -> &Squares {
        &self.squares
    }

    /// What sleeps of one kind, and how far each square is from a place at least. The closest comes first.
    pub fn near(&self, kind: usize, at: [f32; 3]) -> Vec<(f32, &Square)> {
        let kind = kind as u32;
        let apart = |n: i32, at: f32| (n as f32 * SQUARE - at).max(at - (n + 1) as f32 * SQUARE).max(0.0);
        let squares = self.squares.range((kind, i32::MIN, i32::MIN)..=(kind, i32::MAX, i32::MAX));
        let mut all: Vec<_> = squares.map(|(k, s)| (libm::hypotf(apart(k.1, at[0]), apart(k.2, at[2])) * 0.999, s)).collect();
        crate::sort::sort_by(&mut all, |a, b| a.0.total_cmp(&b.0));
        all
    }

    /// For each kind all that are awake, and those that sleep in squares that pass a test. It is told the kind, the middle of the
    /// square, how far away from it they are at most, and the square.
    pub fn some(&self, kinds: usize, test: impl Fn(usize, [f32; 3], f32, &Square) -> bool) -> Vec<Vec<usize>> {
        let mut all = vec![Vec::new(); kinds];
        self.awake().for_each(|i| all[self.all[i].kind].push(i));
        for ((kind, x, z), s) in self.squares.iter() {
            let (middle, deep) = ([x, z].map(|n| (*n as f32 + 0.5) * SQUARE), (s.high - s.low) / 2.0);
            let far = libm::hypotf(SQUARE * std::f32::consts::FRAC_1_SQRT_2, deep);
            if test(*kind as usize, [middle[0], s.low + deep, middle[1]], far, s) {
                all[*kind as usize].extend(s.all.iter().map(|i| *i as usize));
            }
        }
        // Made of sorted parts, which this kind of sorting likes.
        all.iter_mut().for_each(|a| a.sort());
        all
    }

    pub fn asleep(&self, i: usize) -> bool {
        self.all[i].calm >= ASLEEP
    }

    /// Lets the newest one sleep from the start.
    pub fn lay_down(&mut self, i: usize) {
        self.awake.pop();
        self.all[i].calm = ASLEEP;
        lay(Arc::make_mut(&mut self.squares), &self.all[i], i as u32);
    }

    /// At the end of a tick: nothing will happen to those that are `idle` until somebody writes to them.
    pub fn rest(&mut self, idle: impl Fn(&Thing) -> bool) {
        let all = &mut self.all;
        let squares = &mut self.squares;
        self.awake.retain(|i| {
            let t = &mut all[*i as usize];
            t.calm = if idle(t) { t.calm + 1 } else { 0 };
            if t.calm < ASLEEP {
                return true;
            }
            lay(Arc::make_mut(squares), t, *i);
            false
        });
    }

    /// Forgets those that were removed, which are awake because somebody wrote that.
    pub fn sweep(&mut self) {
        let gone: Vec<u32> = self.awake.iter().copied().filter(|i| !self.all[*i as usize].alive).collect();
        let Some(first) = gone.first().copied() else { return };
        self.all.extract_if(first as usize.., |t| !t.alive).for_each(drop);
        let fix = |list: &mut Vec<u32>| {
            let from = list.partition_point(|i| *i < first);
            let mut to = from;
            for n in from..list.len() {
                if let Err(before) = gone.binary_search(&list[n]) {
                    list[to] = list[n] - before as u32;
                    to += 1;
                }
            }
            list.truncate(to);
        };
        fix(&mut self.awake);
        Arc::make_mut(&mut self.kinds).iter_mut().for_each(fix);
        if self.squares.values().any(|s| s.all.last() > Some(&first)) {
            Arc::make_mut(&mut self.squares).values_mut().for_each(|s| fix(&mut s.all));
        }
    }
}

impl World {
    /// How many things of a kind there are.
    pub fn count(&self, kind: usize) -> usize {
        let (all, awake) = (self.things.of(kind), self.things.awake());
        if all.len() <= awake.len() {
            return self.alive(kind).count();
        }
        all.len() - awake.filter(|i| self.things[*i].kind == kind && !self.things[*i].alive).count()
    }

    /// The thing of a kind that is closest to `me`. Of two that are equally close, the older one.
    pub fn nearest(&self, me: usize, kind: usize) -> Option<usize> {
        let closer = |best: Option<(f32, usize)>, i: usize| {
            let new = (self.distance(me, i), i);
            best.filter(|b| b.0.total_cmp(&new.0).then(b.1.cmp(&i)).is_le()).or(Some(new))
        };
        let other = |i: &usize| *i != me && self.things[*i].alive && self.things[*i].kind == kind;
        if self.things.of(kind).len() <= self.things.awake().len() {
            return self.things.of(kind).filter(other).fold(None, closer).map(|b| b.1);
        }
        let mut best = self.things.awake().filter(other).fold(None, closer);
        for (far, square) in self.things.near(kind, self.things[me].at) {
            if best.is_some_and(|b| b.0 < far) {
                break;
            }
            best = square.all.iter().map(|i| *i as usize).filter(other).fold(best, closer);
        }
        best.map(|b| b.1)
    }
}

#[cfg(test)]
mod tests {
    use crate::picture::{Extra, Picture, Shapes};
    use crate::play::Keys;
    use crate::sim::Sim;
    use crate::world::Game;
    use std::rc::Rc;

    /// Rules do all they can to things that sleep, next to a world in which nothing ever sleeps.
    #[test]
    fn who_sleeps_changes_nothing() {
        let json = r##"{ "smolengine": 1, "name": "t", "look": { "view": "behind" }, "game": { "log": "", "n": 0 }, "kinds": {
            "land": { "shape": "hills 200 12 200 3", "body": "fixed" }, "lake": { "shape": "plane 30 30", "body": "trigger", "liquid": 1 },
            "me": { "shape": "capsule .4 1", "body": "character" }, "ball": { "shape": "sphere .5", "body": "dynamic", "light": 9, "shadows": true },
            "tree": { "shape": "cylinder .3 4", "body": "fixed", "fields": { "hits": 0 } }, "bush": { "shape": "sphere .6", "body": "none", "timelines": { "grow": { "y": [1, "+2"], "size": [1, 2], "loop": "back" } } },
            "shot": { "shape": "sphere .2", "body": "trigger" }, "chip": { "shape": "box .3 .3 .3", "body": "dynamic" } },
          "levels": { "a": [ { "kind": "land", "at": [0, 0, 0] }, { "kind": "lake", "at": [30, 0, 0] }, { "kind": "tree", "at": [3, 0] },
            { "kind": "me", "at": [0, 0] }, { "kind": "ball", "at": [6, 9, 2] }, { "kind": "tree", "scatter": 300, "apart": 3, "size": [0.6, 1.5] },
            { "kind": "bush", "scatter": 300, "seed": 4, "apart": 2 } ] } }"##;
        let rules = r##"
            fn me_tick(g, me) {
              me.vx = 3.0; me.vz = sin(tick() / 30.0) * 3;
              let t = nearest(me, "tree"); let b = nearest(me, "bush");
              let seen = ray(me, 40, 0, 10);
              g.log = `${count("tree")} ${count("bush")} ${t.x} ${b.z} ${if seen == () { 0 } else { seen.x }} ${sees(me, t)}`;
              if every(0.5) { let s = create("shot", me.x, me.y, me.z); s.vx = 30.0; }
              if tick() % 40 == 39 { t.x += 1.0; t.color = "#ff0000"; t.light = 7; b.y += 1; b.vy = 0.5; }
              if tick() % 70 == 69 { remove(nearest(me, "tree")); create("tree", me.x + 2, me.y, me.z); }
              if tick() == 100 { g.n = blast(me, 12, 6).len(); }
              if tick() == 130 { shatter(nearest(me, "tree"), "chip"); }
              if tick() == 150 { timeline(nearest(me, "bush"), "grow"); }
              if tick() == 200 { glide(nearest(me, "bush"), 0, 9, 0, 1); }
            }
            fn shot_touch(g, me, other) { if other.kind == "tree" { other.hits += 1; remove(me); if other.hits > 1 { remove(other); } } }
            fn tree_touch(g, me, other) { if other.kind == "ball" { me.turn += 5; } }
        "##;
        let game = Rc::new(Game::open(json, rules, &|_| Err(String::new())).unwrap());
        let [one, two] = [(); 2].map(|()| Sim::new(&game, 1, 0).unwrap());
        let mut shapes = Shapes::new(&game);
        for tick in 0..420 {
            two.shared.world.borrow_mut().things.wake_all();
            one.step(Keys::default()).unwrap();
            two.step(Keys::default()).unwrap();
            let (a, b) = (one.world(), two.world());
            assert_eq!(a.game, b.game, "at tick {tick}");
            assert_eq!(a.hash(), b.hash(), "at tick {tick}");
            let [c, d] = [&a, &b].map(|w| Picture::new(&game, &mut shapes, w, (320, 180), &Extra::default()));
            assert!(c.things == d.things && c.globals.lights == d.globals.lights, "the picture at tick {tick}");
            assert_eq!((c.draws, c.lamps, c.clear), (d.draws, d.lamps, d.clear), "at tick {tick}");
            let (all, awake) = (a.things.len(), a.things.awake().len());
            let asleep: usize = a.things.squares().values().map(|s| s.all.len()).sum();
            assert_eq!(awake + asleep, all, "at tick {tick}");
            assert!(tick < 20 || awake < 200, "{awake} of {all} are awake at tick {tick}");
        }
        assert!(one.world().count(4) < 310 && one.world().things.len() > 500);
    }
}
