//! Hills from a line of text: `hills <width> <height> <depth> <seed>`, and then places that are level, each as `<x> <z> <radius>`.
//! Only whole-number hashes, sums, products and roots, so the ground is the same on every computer.

use crate::mesh::{Mesh, Vertex};
use crate::texture::Grey;
use rapier3d::math::{Pose, Vector};
use rapier3d::parry::utils::Array2;
use rapier3d::prelude::SharedShape;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// There are so many cells on each side, or a multiple of it.
const SQUARE: usize = 32;
/// Cells on one side: 2 units each, up to a width of 2048.
const MOST: f32 = 1024.0;
pub const WIDEST: f32 = 40960.0;
/// Wider ones are not stored: each height is worked out when somebody asks.
pub const STORED: f32 = 4096.0;
/// The cells on a side of those are a multiple of this, so that the widest squares end where the hills do.
const COARSE: usize = 2048;
/// Strokes change up to so many squares of `SQUARE` cells on those, and reach so far up and down. Each square has 4 KB.
const MOST_RAISED: usize = 8192;
const HIGHEST: f32 = 1000.0;
/// How many squares of `SQUARE` cells remember their heights. Each has 4 KB.
const KNOWN: usize = 4096;
/// There are so many cells on each side in each map of the ground around the eye, see `Clip`.
const MAP: usize = 256;
/// The ground is drawn in squares of this many cells on each side. Further away the cells of a square are 2, 4, 8 … times as
/// wide.
pub const PATCH: usize = 16;
/// How far away, in its own widths, a square begins to be too far for its cells. The same number is in shader.wgsl. Less than
/// 4.2 would leave cracks between squares, see `no_cracks_between_near_and_far`.
const RANGE: f32 = 4.4;
/// How far up the ground must face to be walked on, or to grow something: 45 degrees.
const WALKABLE: f32 = 0.7;

#[derive(Debug)]
pub struct Land {
    /// Width, height and depth.
    size: [f32; 3],
    /// How many cells there are to the right and toward the viewer.
    cells: [usize; 2],
    /// Row by row from the back, each from left to right. From minus to plus half the height.
    heights: Vec<f32>,
    /// Level places: x, z and radius.
    level: Vec<[f32; 3]>,
    /// The lowest and highest place of each square: first the small ones, then those twice as wide, up to one for all.
    bounds: Vec<(usize, Vec<[f32; 2]>)>,
    far: Option<Far>,
    lines: Lines,
}

/// The lines that hills can have, in the order in which they are laid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    Ridge,
    River,
    Road,
}

/// A road, a river or a ridge, as it is written.
#[derive(Clone, Debug)]
pub struct Line {
    pub way: Way,
    /// x and z of each place, seen from the middle of the hills.
    pub through: Vec<[f32; 2]>,
    pub wide: f32,
    /// How much higher a ridge is, and how deep a river. A road has none.
    pub high: f32,
}

/// What one stroke of a brush does to the ground.
#[derive(Clone, Copy, Debug)]
pub enum Does {
    /// It is so much higher, or lower.
    By(f32),
    /// It is so high, seen from the middle of the hills.
    To(f32),
    /// Its bumps go, as far as from 0 to 1 says.
    Smooth(f32),
    /// Not the ground: so much of what grows is there, from 0 to 1.
    Much(f32),
}

/// A stroke of a brush over hills, as it is written.
#[derive(Clone, Debug)]
pub struct Stroke {
    /// x and z of each place, seen from the middle of the hills. One is enough.
    pub through: Vec<[f32; 2]>,
    pub wide: f32,
    pub does: Does,
}

pub const MOST_STROKES: usize = 5000;
pub const MOST_IN_STROKE: usize = 200;
/// How much work the strokes of a game can be: one for each corner that is looked at, and more for each that changes.
pub const MOST_WORK: usize = 64_000_000;

impl Stroke {
    /// The corners that it reaches, on ground of this size with so many cells: for each how far it is from the middle of the
    /// stroke, from 0 to 1. None: that is more work than what is `left`.
    fn near(&self, size: [f32; 2], cells: [usize; 2], left: &mut usize) -> Option<HashMap<u32, f32>> {
        let (half, mut out) = (self.wide / 2.0, HashMap::new());
        for i in 0..self.through.len().max(2) - 1 {
            let a = self.through[i];
            let b = self.through.get(i + 1).copied().unwrap_or(a);
            let [x, z] = [0, 1].map(|n| {
                let cell = |p: f32| (p / size[n] + 0.5) * cells[n] as f32;
                let most = cells[n] as f32 + 1.0;
                let (from, to) = (cell(a[n].min(b[n]) - half).ceil(), cell(a[n].max(b[n]) + half).floor() + 1.0);
                from.clamp(0.0, most) as usize..to.clamp(0.0, most) as usize
            });
            *left = left.checked_sub(x.len() * z.len())?;
            let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
            for (r, c) in z.flat_map(|r| x.clone().map(move |c| (r, c))) {
                let [u, v] = [(c, 0), (r, 1)].map(|(i, n)| (i as f32 / cells[n] as f32 - 0.5) * size[n] - a[n]);
                let t = ((u * dx + v * dz) / (dx * dx + dz * dz).max(1e-6)).clamp(0.0, 1.0);
                let (u, v) = (u - dx * t, v - dz * t);
                let far = (u * u + v * v).sqrt() / half;
                if far < 1.0 {
                    let known = out.entry((r * (cells[0] + 1) + c) as u32).or_insert(far);
                    *known = known.min(far);
                }
            }
        }
        *left = left.checked_sub(out.len() * if matches!(self.does, Does::Smooth(_)) { 28 } else { 7 })?;
        Some(out)
    }
}

/// Where something grows on hills of this size, as strokes say it: nowhere else, or everywhere else if the first one takes away.
pub fn painted(size: [f32; 2], all: &[Stroke], left: &mut usize) -> Result<Grey, String> {
    let cells = size.map(|n| ((n / 2.0).ceil() as usize).clamp(16, COARSE));
    let base = all.first().is_some_and(|s| matches!(s.does, Does::Much(0.0)));
    let mut values = vec![u16::from(base) * u16::MAX; (cells[0] + 1) * (cells[1] + 1)];
    for s in all {
        let Does::Much(much) = s.does else { continue };
        for (i, far) in s.near(size, cells, left).ok_or(TOO_MUCH)? {
            let v = &mut values[i as usize];
            *v = (f32::from(*v) + (much * 65535.0 - f32::from(*v)) * soft(2.0 - 2.0 * far)) as u16;
        }
    }
    Ok(Grey::painted([cells[0] + 1, cells[1] + 1], values))
}

const TOO_MUCH: &str = "so many wide strokes are too much work: make them narrower or shorter, or draw a picture instead";

/// Lines on hills, cut into short pieces.
#[derive(Debug, Default)]
struct Lines {
    all: Vec<Line>,
    /// For each line x and z of its points, and the height there: of a road, of the banks of a river, and for a ridge how much of
    /// it there is.
    points: Vec<Vec<[f32; 3]>>,
    /// For each square of `NEAR` units the lines that change something there, in their order, and the first point of each piece.
    near: HashMap<[i32; 2], Vec<(u16, u16)>>,
    /// How far the ground can be above or below the hills without lines.
    more: f32,
}

const NEAR: f32 = 32.0;
/// A cut or a dam beside a road or a river is so many times as wide as it is high, but not wider than `SIDE`.
const GENTLE: f32 = 2.5;
const SIDE: f32 = 60.0;
/// A road is so long as this times two before it follows the hills, so it goes evenly.
const EVEN: f32 = 28.0;
/// So much of the depth of a river is above its water.
const DRY: f32 = 0.35;
/// How far above the water a road crosses it.
const OVER: f32 = 0.3;
/// Lines of a kind of hills, pieces of one line, those near one place, and all of these.
pub const MOST_LINES: usize = 30;
pub const MOST_POINTS: usize = 50;
const MOST_PIECES: f32 = 2000.0;
const MOST_NEAR: usize = 4000;
const MOST_IN_ALL: usize = 1_000_000;

/// What wide hills are made of. Then `heights` and `bounds` are empty.
#[derive(Debug)]
struct Far {
    seed: u32,
    /// How far it is from one hill to the next.
    apart: f32,
    /// The picture that they follow instead.
    from: Option<Arc<Grey>>,
    /// The height of each level place.
    to: Vec<f32>,
    /// How much strokes raised each corner, by square of `SQUARE` cells, and the most of it.
    raised: HashMap<[usize; 2], Box<[f32]>>,
    most: f32,
    /// Some heights that were asked for, by square. It only saves time.
    known: Mutex<HashMap<[usize; 2], Box<[f32]>>>,
}

/// A square that is drawn: its first cell, and how many times it is twice as wide as the smallest ones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Patch {
    pub from: [usize; 2],
    pub twice: usize,
}

/// The heights and slopes of all hills as pictures for the graphics card.
#[derive(Default)]
pub struct Maps {
    /// How many cells the widest and the deepest hills have, and how many hills there are.
    pub size: [usize; 3],
    /// For each corner of a cell.
    pub heights: Vec<f32>,
    /// Four numbers for each cell: which way it faces to the side and to the front, how open to the sky it is, and whether it is
    /// a hollow or a ridge. Then the same again, each time half as wide, as often as `levels` says.
    pub slopes: Vec<u8>,
    pub levels: usize,
    /// Those of wide hills change when the eye moves.
    pub clip: Option<Clip>,
}

/// Maps of wide hills around the eye. Each has the same number of cells, which are twice as wide as in the one before. A corner
/// stays at the same place in a map, its number modulo the size, so only what is new must be worked out.
pub struct Clip {
    land: Arc<Land>,
    /// The first corner in each map, counted in its own cells.
    from: Vec<Option<[i32; 2]>>,
    /// Which maps are not on the graphics card as they are now.
    pub changed: Vec<usize>,
}

/// The square that is drawn for hills: shader.wgsl puts its corners where the heights are.
pub fn patch() -> Mesh {
    let (mut m, row) = (Mesh::default(), PATCH as u32 + 1);
    for i in 0..row * row {
        m.vertices.push(Vertex::new([(i % row) as f32, 0.0, (i / row) as f32], [0.0, 1.0, 0.0], [1.0; 3]));
    }
    for a in (0..row * (row - 1)).filter(|i| i % row < row - 1) {
        m.indices.extend([a, a + row, a + 1, a + 1, a + row, a + row + 1]);
    }
    m
}

/// From 0 to 1, for a corner of the grid.
pub(crate) fn chance(seed: u32, x: i32, z: i32) -> f32 {
    let mut h = seed.wrapping_mul(0x9e37_79b1) ^ (x as u32).wrapping_mul(0x27d4_eb2d) ^ (z as u32).wrapping_mul(0x1656_67b1);
    h = (h ^ h >> 15).wrapping_mul(0x85eb_ca6b);
    h = (h ^ h >> 13).wrapping_mul(0xc2b2_ae35);
    (((h ^ h >> 16) >> 8) as f32) / 16_777_216.0
}

/// Smooth between the corners.
fn noise(seed: u32, x: f32, z: f32) -> f32 {
    let (i, k) = (x.floor(), z.floor());
    let soft = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v) = (soft(x - i), soft(z - k));
    let c = |a: i32, b: i32| chance(seed, i as i32 + a, k as i32 + b);
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    mix(mix(c(0, 0), c(1, 0), u), mix(c(0, 1), c(1, 1), u), v)
}

/// Five sizes of hills on top of each other, from 0 to about 1.78.
fn hills(seed: u32, apart: f32, x: f32, z: f32) -> f32 {
    let (mut sum, mut part, mut step) = (0.0, 1.0, 1.0 / apart);
    for octave in 0..5 {
        sum += part * noise(seed.wrapping_add(octave * 1013), x * step + 31.7, z * step + 11.3);
        (part, step) = (part * 0.45, step * 2.03);
    }
    sum
}

/// How level it is at this distance from a level place: 1 as far as its radius, 0 at twice that.
fn level(x: f32, z: f32, radius: f32) -> f32 {
    let t = (2.0 - (x * x + z * z).sqrt() / radius).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// From 0 to 1 without a corner at either end.
fn soft(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn apart(a: [f32; 2], b: [f32; 2]) -> f32 {
    libm::hypotf(a[0] - b[0], a[1] - b[1])
}

impl Line {
    /// Half the width of what it is, as far as its side is level.
    fn half(&self) -> f32 {
        self.wide / 2.0 + if self.way == Way::River { self.bank() / 2.0 } else { 0.0 }
    }

    /// How wide the slope of the bed is on each side, so that somebody can walk out.
    fn bank(&self) -> f32 {
        (self.high * 1.8).min(self.wide)
    }

    /// Points on a smooth way through all its places.
    fn points(&self) -> Vec<[f32; 2]> {
        let (p, last) = (&self.through, self.through.len() - 1);
        let long: f32 = p.windows(2).map(|p| apart(p[0], p[1])).sum();
        let step = (long / MOST_PIECES).max(4.0).max(if self.way == Way::Ridge { self.wide / 8.0 } else { 0.0 });
        let round = p[0] == p[last];
        // How freely it winds: not at all in the places that were written.
        let (mut out, mut pinned) = (Vec::new(), Vec::new());
        for i in 0..last {
            let (a, b) = (p[i], p[i + 1]);
            let before = if i > 0 {
                p[i - 1]
            } else if round {
                p[last - 1]
            } else {
                a
            };
            let after = if i + 1 < last {
                p[i + 2]
            } else if round {
                p[1]
            } else {
                b
            };
            let side = apart(a, b);
            // Which way it goes at a place depends on the one before and the one after.
            let way = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| {
                let all = apart(a, b) + apart(b, c);
                [0, 1].map(|n| (c[n] - a[n]) / all * side)
            };
            let (from, to) = (way(before, a, b), way(a, b, after));
            let many = (side / step).ceil();
            pinned.extend(
                (0..many as usize).map(|k| soft(k.min(many as usize - k) as f32 * side / many / (self.wide * 1.5).max(16.0))),
            );
            out.extend((0..many as usize).map(|k| {
                let t = k as f32 / many;
                let (u, t2, t3) = (soft(t), t * t, t * t * t);
                [0, 1].map(|n| a[n] + (b[n] - a[n]) * u + from[n] * (t3 - 2.0 * t2 + t) + to[n] * (t3 - t2))
            }));
        }
        out.push(p[last]);
        pinned.push(0.0);
        if self.way != Way::River {
            return out;
        }
        // No river is as straight as it is written, but a bridge has to find it where it was written.
        let (last, apart_by) = (out.len() - 1, self.wide.max(10.0) * 3.0);
        let winds = |i: usize| {
            let ([x, z], a, b) = (out[i], out[i.saturating_sub(1)], out[(i + 1).min(last)]);
            let wide = (self.wide * 0.9).min(20.0) * pinned[i] / apart(a, b).max(1e-3);
            let aside = (noise(4001, x / apart_by, z / apart_by) - 0.5) * wide;
            [x + (b[1] - a[1]) * aside, z - (b[0] - a[0]) * aside]
        };
        (0..=last).map(winds).collect()
    }

    /// How much nearer or further away the side of a river is than where it is written. Narrow ones have no room for it: the corners
    /// of the ground are 2 units apart, and their beds must not rise.
    fn uneven(&self) -> f32 {
        if self.way == Way::River { (self.wide * 0.25 - 1.2).clamp(0.0, 2.5) } else { 0.0 }
    }
}

impl Lines {
    /// For each line near a place, in their order: how far away its middle is, and its height there.
    fn each(&self, x: f32, z: f32, mut f: impl FnMut(&Line, f32, f32)) {
        if self.all.is_empty() {
            return;
        }
        let Some(near) = self.near.get(&[x, z].map(|n| (n / NEAR).floor() as i32)) else { return };
        for pieces in near.chunk_by(|a, b| a.0 == b.0) {
            let line = pieces[0].0 as usize;
            let (mut best, mut high) = (f32::MAX, 0.0);
            for (_, i) in pieces {
                let [a, b] = [0, 1].map(|n| self.points[line][*i as usize + n]);
                let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
                let t = ((x - a[0]) * dx + (z - a[1]) * dz) / (dx * dx + dz * dz).max(1e-6);
                let t = t.clamp(0.0, 1.0);
                let (u, v) = (a[0] + dx * t - x, a[1] + dz * t - z);
                let far = u * u + v * v;
                if far < best {
                    (best, high) = (far, a[2] + (b[2] - a[2]) * t);
                }
            }
            let (line, mut far) = (&self.all[line], best.sqrt());
            if line.way == Way::River {
                let wide = line.wide.max(4.0);
                let side = noise(4002, x / wide, z / wide) * 0.7 + noise(4003, x / 5.0, z / 5.0) * 0.3;
                far = (far + (side - 0.5) * 2.0 * line.uneven()).max(0.0);
            }
            f(line, far, high);
        }
    }

    /// How high the ground is where the hills have the height `h`. `bed`: with the beds of rivers, not only their banks.
    fn lay(&self, x: f32, z: f32, h: f32, cell: f32, bed: bool) -> f32 {
        // Of ridges that meet the highest one counts, and of rivers the deepest.
        let (mut h, mut lift, mut cut) = (h, 0.0_f32, 0.0_f32);
        self.each(x, z, |line, far, to| {
            let half = line.half();
            if line.way == Way::Ridge {
                let new = line.high * to * soft(1.0 - far / half);
                lift = if new.abs() > lift.abs() { new } else { lift };
                return;
            }
            h += std::mem::take(&mut lift);
            if line.way == Way::Road {
                h -= std::mem::take(&mut cut);
            }
            // Level as far as the next corners, or its edges would lean.
            let side = ((h - to).abs() * GENTLE).clamp(3.0, SIDE);
            h += (to - h) * soft(1.0 - (far - half - cell * 0.7) / side);
            if line.way == Way::River && bed {
                cut = cut.max(line.high * soft((half - far) / line.bank()));
            }
        });
        h + lift - cut
    }
}

/// The sizes in the text, or how to write them.
pub fn parse(text: &str) -> Result<Vec<f32>, String> {
    let n: Option<Vec<f32>> = text.split_whitespace().skip(1).map(|w| w.parse().ok().filter(|n: &f32| n.is_finite())).collect();
    let good = |n: &Vec<f32>| {
        let size = |n: f32| (16.0..=WIDEST).contains(&n);
        let flat = |f: &[f32]| f[0].abs() <= WIDEST && f[1].abs() <= WIDEST && (1.0..=500.0).contains(&f[2]);
        n.len() >= 4
            && (size(n[0]) && size(n[2]) && (0.1..=500.0).contains(&n[1]))
            && (n[3].fract() == 0.0 && (0.0..=1e6).contains(&n[3]))
            && (n.len() - 4).is_multiple_of(3)
            && n.len() <= 4 + 3 * 50
            && n[4..].chunks(3).all(flat)
    };
    n.filter(good).ok_or_else(|| {
        format!(
            "\"{text}\": hills takes width and depth from 16 to {WIDEST}, height from 0.1 to 500, and a whole number that picks \
             the hills: \"hills 400 30 400 7\" is 400 wide and 30 high. Up to 50 level places can follow, each as x, z and radius"
        )
    })
}

impl Land {
    /// With a picture, black is as low as they get, white as high, and the seed says nothing.
    pub fn new(n: &[f32], from: Option<Arc<Grey>>) -> Self {
        let size = [n[0], n[1], n[2]];
        let seed = n[3] as u32;
        let stored = n[0].max(n[2]) <= STORED;
        let (most, whole) = if stored { (MOST, SQUARE) } else { (WIDEST, COARSE) };
        let cells = [n[0], n[2]].map(|side| ((side / 2.0).min(most) / whole as f32).ceil() as usize * whole);
        // High hills are wide ones, or nobody could walk up.
        let wide = (size[1] * 4.0).clamp(12.0, (n[0].max(n[2]) / 2.0).max(12.0));
        if !stored {
            let far = Far { seed, apart: wide, from, to: Vec::new(), raised: HashMap::new(), most: 0.0, known: Mutex::default() };
            let mut land = Self {
                size,
                cells,
                heights: Vec::new(),
                level: Vec::new(),
                bounds: Vec::new(),
                far: Some(far),
                lines: Lines::default(),
            };
            for flat in n[4..].as_chunks::<3>().0 {
                // Each is as high as the ground was there before.
                let Some(to) = land.at(flat[0], flat[1]) else { continue };
                land.level.push(*flat);
                if let Some(far) = &mut land.far {
                    far.to.push(to);
                    far.known = Mutex::default();
                }
            }
            return land;
        }
        let place = |c: usize, r: usize| [(c, 0), (r, 1)].map(|(i, a)| (i as f32 / cells[a] as f32 - 0.5) * size[a * 2]);
        let mut heights = Vec::with_capacity((cells[0] + 1) * (cells[1] + 1));
        for r in 0..=cells[1] {
            for c in 0..=cells[0] {
                let [x, z] = place(c, r);
                heights.push(from.as_ref().map_or_else(|| hills(seed, wide, x, z), |g| (g.over(size, x, z) - 0.5) * size[1]));
            }
        }
        let low = heights.iter().copied().fold(f32::MAX, f32::min);
        let high = heights.iter().copied().fold(f32::MIN, f32::max);
        for h in heights.iter_mut().filter(|_| from.is_none()) {
            let t = (*h - low) / (high - low).max(1e-6);
            // Wide valleys and narrow tops.
            *h = (t * (0.35 + 0.65 * t) - 0.5) * size[1];
        }
        let mut land = Self { size, cells, heights, level: Vec::new(), bounds: Vec::new(), far: None, lines: Lines::default() };
        for flat in n[4..].as_chunks::<3>().0 {
            let [x, z, radius] = *flat;
            let Some(to) = land.at(x, z) else { continue };
            for r in 0..=cells[1] {
                for c in 0..=cells[0] {
                    let p = place(c, r);
                    let h = &mut land.heights[r * (cells[0] + 1) + c];
                    *h += (to - *h) * level(p[0] - x, p[1] - z, radius);
                }
            }
            land.level.push(*flat);
        }
        land.bounds = land.bounds();
        land
    }

    /// Raises, lowers, flattens and smooths the ground as strokes say it, one after the other. Before `lay`.
    pub fn brush(&mut self, all: &[Stroke], left: &mut usize) -> Result<(), String> {
        let (size, cells, row) = ([self.size[0], self.size[2]], self.cells, self.cells[0] + 1);
        let cell = self.cell()[0].max(self.cell()[1]);
        // The ground of wide hills is worked out once for each square that a stroke comes to.
        let mut squares: HashMap<[usize; 2], Box<[f32]>> = HashMap::new();
        for s in all {
            let near = s.near(size, cells, left).ok_or(TOO_MUCH)?;
            // Wide bumps go first, and what is left of them with the small ones.
            let mut reach = match s.does {
                Does::Smooth(_) => ((s.wide / 8.0 / cell) as usize).clamp(1, 8),
                _ => 1,
            };
            loop {
                let mut at = |c: usize, r: usize| {
                    if self.far.is_none() {
                        return self.heights[r * row + c];
                    }
                    let place = |i: usize, n: usize| (i as f32 / cells[n] as f32 - 0.5) * size[n];
                    let new = |x: usize, z: usize| {
                        let all = (0..SQUARE * SQUARE).map(|i| (x * SQUARE + i % SQUARE, z * SQUARE + i / SQUARE));
                        all.map(|(c, r)| self.bare(place(c, 0), place(r, 1))).collect()
                    };
                    let (x, z) = (c / SQUARE, r / SQUARE);
                    squares.entry([x, z]).or_insert_with(|| new(x, z))[r % SQUARE * SQUARE + c % SQUARE]
                };
                let mut new = Vec::with_capacity(near.len());
                for (i, far) in &near {
                    let (c, r) = (*i as usize % row, *i as usize / row);
                    let h = at(c, r);
                    let to = match s.does {
                        Does::By(by) => h + by * soft(1.0 - far),
                        // The middle of the stroke is quite level.
                        Does::To(to) => h + (to - h) * soft(2.0 - 2.0 * far),
                        Does::Smooth(much) => {
                            let (x, z) = (
                                [c.saturating_sub(reach), c, (c + reach).min(cells[0])],
                                [r.saturating_sub(reach), r, (r + reach).min(cells[1])],
                            );
                            let sum: f32 = z.iter().map(|r| x.iter().map(|c| at(*c, *r)).sum::<f32>()).sum();
                            h + (sum / 9.0 - h) * much * soft(2.0 - 2.0 * far)
                        }
                        Does::Much(_) => h,
                    };
                    new.push((c, r, to.clamp(-HIGHEST, HIGHEST)));
                }
                if squares.len() > MOST_RAISED {
                    return Err(TOO_MUCH.into());
                }
                for (c, r, to) in new {
                    match squares.get_mut(&[c / SQUARE, r / SQUARE]) {
                        Some(all) => all[r % SQUARE * SQUARE + c % SQUARE] = to,
                        None => self.heights[r * row + c] = to,
                    }
                }
                if reach == 1 {
                    break;
                }
                reach /= 2;
            }
        }
        if self.far.is_none() {
            self.bounds = self.bounds();
            return Ok(());
        }
        // Only how much was added, so that it can lie between the corners too.
        let mut most = 0.0_f32;
        for ([x, z], all) in &mut squares {
            for (i, h) in all.iter_mut().enumerate() {
                let place = |i: usize, n: usize| (i as f32 / cells[n] as f32 - 0.5) * size[n];
                *h -= self.bare(place(x * SQUARE + i % SQUARE, 0), place(z * SQUARE + i / SQUARE, 1));
                most = most.max(h.abs());
            }
        }
        if let Some(far) = &mut self.far {
            (far.raised, far.most, far.known) = (squares, most, Mutex::default());
        }
        Ok(())
    }

    /// How much strokes raised wide hills at a place.
    fn raised(&self, far: &Far, x: f32, z: f32) -> f32 {
        if far.raised.is_empty() {
            return 0.0;
        }
        let [(c, u), (r, v)] = [(x, 0), (z, 1)].map(|(p, n)| {
            let at = ((p / self.size[n * 2] + 0.5) * self.cells[n] as f32).clamp(0.0, self.cells[n] as f32);
            (at as usize, at - at.floor())
        });
        let h = |c: usize, r: usize| {
            far.raised.get(&[c / SQUARE, r / SQUARE]).map_or(0.0, |all| all[r % SQUARE * SQUARE + c % SQUARE])
        };
        let (near, next) = (h(c, r) + (h(c + 1, r) - h(c, r)) * u, h(c, r + 1) + (h(c + 1, r + 1) - h(c, r + 1)) * u);
        near + (next - near) * v
    }

    /// Lays roads, rivers and ridges on the hills, or says why that is too much.
    pub fn lay(&mut self, mut all: Vec<Line>) -> Result<(), String> {
        crate::sort::sort_by(&mut all, |a, b| (a.way as u8).cmp(&(b.way as u8)));
        let (cell, mut pieces) = (self.cell()[0].max(self.cell()[1]), 0);
        for line in all {
            let mut points = line.points();
            // Each counts from the ground as those before it left it. A road goes over a river, so it asks for its banks.
            let ground = |p: &[f32; 2]| {
                let [x, z] = [0, 1].map(|a| p[a].clamp(-self.size[a * 2] / 2.0, self.size[a * 2] / 2.0));
                self.lines.lay(x, z, self.bare(x, z), cell, false)
            };
            let mut high: Vec<f32> = points.iter().map(ground).collect();
            let last = points.len() - 1;
            // Rivers go down, whichever end is written first.
            if line.way == Way::River && high[0] < high[last] {
                points.reverse();
                high.reverse();
            }
            let mut way = vec![0.0; last + 1];
            (1..=last).for_each(|i| way[i] = way[i - 1] + apart(points[i - 1], points[i]));
            if line.way == Way::Ridge {
                let end = (line.wide / 2.0).min(way[last] / 2.0);
                high = way.iter().map(|w| soft(w.min(way[last] - w) / end)).collect();
            } else {
                let many = (EVEN * last as f32 / way[last]).ceil() as usize;
                for _ in 0..2 {
                    let mut sums = vec![0.0; last + 2];
                    (0..=last).for_each(|i| sums[i + 1] = sums[i] + f64::from(high[i]));
                    // Both ends stay where they are.
                    let around = |i: usize| (i, many.min(i).min(last - i));
                    let even = |(i, n): (usize, usize)| ((sums[i + n + 1] - sums[i - n]) / (2 * n + 1) as f64) as f32;
                    high = (0..=last).map(|i| even(around(i))).collect();
                }
                if line.way == Way::River {
                    (1..=last).for_each(|i| high[i] = high[i].min(high[i - 1]));
                }
            }
            if line.way == Way::Road {
                // Where it crosses a river it goes down or up to a low dam, just above the water.
                for (p, h) in points.iter().zip(&mut high) {
                    self.lines.each(p[0], p[1], |river, far, to| {
                        if river.way == Way::River {
                            let by = to - river.high * DRY + OVER - *h;
                            *h += by * soft(1.0 - (far - river.half()) / (OVER * 30.0 + by.abs() * 5.0));
                        }
                    });
                }
            }
            let reach = line.half() + if line.way == Way::Ridge { 0.0 } else { cell * 0.7 + SIDE };
            let which = self.lines.all.len() as u16;
            for (i, p) in points.windows(2).enumerate() {
                let [x, z] = [0, 1].map(|a| {
                    let side = |n: f32| (n / NEAR).floor() as i32;
                    side(p[0][a].min(p[1][a]) - reach)..=side(p[0][a].max(p[1][a]) + reach)
                });
                for square in x.flat_map(|x| z.clone().map(move |z| [x, z])) {
                    let near = self.lines.near.entry(square).or_default();
                    near.push((which, i as u16));
                    pieces += 1;
                    if near.len() > MOST_NEAR || pieces > MOST_IN_ALL {
                        self.lines = Lines::default();
                        return Err(
                            "too many roads, rivers and ridges lie close together: make them shorter, or less wide".into()
                        );
                    }
                }
            }
            if line.way != Way::Road {
                self.lines.more = self.lines.more.max(line.high.abs() * 2.0);
            }
            self.lines.points.push(points.iter().zip(high).map(|(p, h)| [p[0], p[1], h]).collect());
            self.lines.all.push(line);
        }
        if let Some(far) = &mut self.far {
            far.known = Mutex::default();
            return Ok(());
        }
        for i in 0..self.heights.len() {
            let [x, h, z] = self.corner(i % (self.cells[0] + 1), i / (self.cells[0] + 1));
            self.heights[i] = self.lines.lay(x, z, h, cell, true);
        }
        self.bounds = self.bounds();
        Ok(())
    }

    /// Whether it has lines, and with rivers among them.
    pub fn lines(&self) -> [bool; 2] {
        [!self.lines.all.is_empty(), self.lines.all.iter().any(|l| l.way == Way::River)]
    }

    /// How much of a cell of this size is road, or the bed of a river: that counts below 0.
    fn worn(&self, x: f32, z: f32, cell: f32) -> f32 {
        let mut worn = 0.0;
        self.lines.each(x, z, |line, far, _| {
            if line.way != Way::Ridge {
                let (half, sign) = (line.half(), if line.way == Way::Road { 1.0 } else { -1.0 });
                let part = (half - far + cell / 2.0).min(half * 2.0).clamp(0.0, cell) / cell;
                worn += (sign - worn) * part;
            }
        });
        worn
    }

    /// Whether no road and no river is closer than this.
    pub fn free(&self, x: f32, z: f32, far_from: f32) -> bool {
        let mut free = true;
        self.lines.each(x, z, |line, far, _| free &= line.way == Way::Ridge || far > line.half() + far_from);
        free
    }

    /// How high the water of a river is here.
    pub fn water(&self, x: f32, z: f32) -> Option<f32> {
        let mut top = None;
        self.lines.each(x, z, |line, far, to| {
            if line.way == Way::River && far < line.half() {
                top = Some(to - line.high * DRY);
            }
        });
        top
    }

    /// The water of all rivers: for each piece where its four corners are, and how deep it is.
    pub fn rivers(&self) -> Vec<([[f32; 3]; 4], f32)> {
        let mut out = Vec::new();
        for (line, points) in self.lines.all.iter().zip(&self.lines.points).filter(|l| l.0.way == Way::River) {
            let last = points.len() - 1;
            // Its ends are round, like those of the bed: how far on each piece is, and how much of the width it has.
            let round = [[-1.0, 0.15], [-0.87, 0.5], [-0.5, 0.87], [0.0, 1.0]];
            let pieces = (0..=last).flat_map(|i| match i {
                0 => round.map(|r| (i, r)).to_vec(),
                _ if i == last => round.map(|[on, part]| (i, [-on, part])).into_iter().rev().collect(),
                _ => vec![(i, [0.0, 1.0])],
            });
            let sides: Vec<[[f32; 3]; 2]> = pieces
                .map(|(i, [on, part])| {
                    let ([a, b], p) = ([points[i.saturating_sub(1)], points[(i + 1).min(last)]], points[i]);
                    let long = apart([a[0], a[1]], [b[0], b[1]]).max(1e-3);
                    let (dx, dz, half) = ((b[0] - a[0]) / long, (b[1] - a[1]) / long, line.half() + line.uneven());
                    let (on, half) = (on * half, part * half);
                    [1.0, -1.0].map(|s| [p[0] + dx * on + dz * half * s, p[2] - line.high * DRY, p[1] + dz * on - dx * half * s])
                })
                .collect();
            out.extend(sides.windows(2).map(|s| ([s[0][0], s[0][1], s[1][0], s[1][1]], line.high * (1.0 - DRY))));
        }
        out
    }

    /// How high a corner is, worked out if these hills are wide.
    fn high(&self, c: usize, r: usize) -> f32 {
        if self.far.is_none() {
            return self.heights[r * (self.cells[0] + 1) + c];
        }
        let side = |i: usize, a: usize| (i as f32 / self.cells[a] as f32 - 0.5) * self.size[a * 2];
        let (x, z) = (side(c, 0), side(r, 1));
        self.lines.lay(x, z, self.bare(x, z), self.cell()[0].max(self.cell()[1]), true)
    }

    /// How high the ground is without lines.
    fn bare(&self, x: f32, z: f32) -> f32 {
        let Some(far) = &self.far else { return self.at(x, z).unwrap_or(0.0) };
        let part = far.from.as_ref().map_or_else(
            || {
                let t = ((hills(far.seed, far.apart, x, z) - 0.25) / 1.3).clamp(0.0, 1.0);
                // Plains and mountains, some of each.
                let step = 0.11 / far.apart;
                let most = noise(far.seed.wrapping_add(7001), x * step + 5.3, z * step + 7.9);
                let most = 0.15 + 0.85 * ((most - 0.2) / 0.6).clamp(0.0, 1.0);
                t * (0.35 + 0.65 * t) * most
            },
            |g| g.over(self.size, x, z),
        );
        let h = (part - 0.5) * self.size[1];
        let h = self.level.iter().zip(&far.to).fold(h, |h, (f, to)| h + (to - h) * level(x - f[0], z - f[1], f[2]));
        h + self.raised(far, x, z)
    }

    /// Reads corners that are at most one further than this one. Those of wide hills are remembered, with others around them.
    fn known<T>(&self, c: usize, r: usize, read: impl Fn(&dyn Fn(usize, usize) -> f32) -> T) -> T {
        let Some(far) = &self.far else { return read(&|a, b| self.high(c + a, r + b)) };
        let mut known = far.known.lock().unwrap_or_else(|e| e.into_inner());
        if known.len() >= KNOWN {
            known.clear();
        }
        let (square, wide) = ([c / SQUARE, r / SQUARE], SQUARE + 1);
        let new = || (0..wide * wide).map(|i| self.high(square[0] * SQUARE + i % wide, square[1] * SQUARE + i / wide)).collect();
        let all = known.entry(square).or_insert_with(new);
        read(&|a, b| all[(r % SQUARE + b) * wide + c % SQUARE + a])
    }

    fn bounds(&self) -> Vec<(usize, Vec<[f32; 2]>)> {
        let [mut wide, mut deep] = self.cells.map(|n| n / PATCH);
        let both = |a: [f32; 2], b: [f32; 2]| [a[0].min(b[0]), a[1].max(b[1])];
        let nothing = [f32::MAX, f32::MIN];
        let small = (0..wide * deep).map(|i| {
            let (c, r) = (i % wide * PATCH, i / wide * PATCH);
            let all = (r..=r + PATCH).flat_map(|r| &self.heights[r * (self.cells[0] + 1) + c..][..=PATCH]);
            all.fold(nothing, |b, h| both(b, [*h; 2]))
        });
        let mut all = vec![(wide, small.collect::<Vec<_>>())];
        while wide.max(deep) > 1 {
            let (was, from) = (wide, &all[all.len() - 1].1);
            let old = deep;
            (wide, deep) = (wide.div_ceil(2), deep.div_ceil(2));
            let four = |i: usize| {
                let (x, z) = (i % wide * 2, i / wide * 2);
                let parts = (z..(z + 2).min(old)).flat_map(|z| (x..(x + 2).min(was)).map(move |x| z * was + x));
                parts.fold(nothing, |b, i| both(b, from[i]))
            };
            let next = (0..wide * deep).map(four).collect();
            all.push((wide, next));
        }
        all
    }

    /// The squares to draw for an eye over this place: small ones near it. Asks how a ball is `seen`, if it is.
    pub fn patches<T>(&self, eye: [f32; 2], seen: &impl Fn(Vector, f32) -> Option<T>) -> Vec<(Patch, T)> {
        let mut out = Vec::new();
        self.split(self.maps() - 1, [0, 0], eye, seen, &mut out);
        out
    }

    /// How many sizes of squares there are, up to one that holds everything.
    fn maps(&self) -> usize {
        let most = self.cells[0].max(self.cells[1]) / PATCH;
        most.next_power_of_two().trailing_zeros() as usize + 1
    }

    fn split<T>(
        &self,
        twice: usize,
        at: [usize; 2],
        eye: [f32; 2],
        seen: &impl Fn(Vector, f32) -> Option<T>,
        out: &mut Vec<(Patch, T)>,
    ) {
        let side = PATCH << twice;
        if at[0] * side >= self.cells[0] || at[1] * side >= self.cells[1] {
            return;
        }
        let high = self.size[1] / 2.0 + self.lines.more + self.far.as_ref().map_or(0.0, |f| f.most);
        let [low, high] = self.bounds.get(twice).map_or([-high, high], |(wide, all)| all[at[1] * wide + at[0]]);
        let place = |cell: usize, a: usize| (cell.min(self.cells[a]) as f32 / self.cells[a] as f32 - 0.5) * self.size[a * 2];
        let [x, z] = [0, 1].map(|a| [place(at[a] * side, a), place((at[a] + 1) * side, a)]);
        let (low, high) = (Vector::new(x[0], low, z[0]), Vector::new(x[1], high, z[1]));
        let Some(seen_as) = seen((low + high) / 2.0, (high - low).length() / 2.0) else { return };
        let apart = |[from, to]: [f32; 2], eye: f32| (from - eye).max(eye - to).max(0.0);
        let far = libm::hypotf(apart(x, eye[0]), apart(z, eye[1]));
        let cell = self.cell();
        if twice > 0 && far <= RANGE * (side / 2) as f32 * cell[0].max(cell[1]) {
            for i in 0..4 {
                self.split(twice - 1, [at[0] * 2 + i % 2, at[1] * 2 + i / 2], eye, seen, out);
            }
        } else {
            out.push((Patch { from: at.map(|n| n * side), twice }, seen_as));
        }
    }

    /// The width and the depth of one cell.
    fn cell(&self) -> [f32; 2] {
        [0, 1].map(|a| self.size[a * 2] / self.cells[a] as f32)
    }

    /// What shader.wgsl needs to know to draw a square: where it begins and how many cells there are, and how large these are.
    pub fn numbers(&self, p: Patch) -> [f32; 4] {
        let two = |[a, b]: [usize; 2], by: usize| (a / by + b / by * 2048) as f32;
        let [x, z] = self.cell();
        [two(p.from, PATCH), two(self.cells, SQUARE), x, z]
    }

    /// `worn` for a cell of a map whose cells are so many times as wide. None: these hills have no lines.
    fn worn_cell(&self, c: i32, r: i32, times: i32) -> Option<f32> {
        let cell = self.cell().map(|n| n * times as f32);
        let [x, z] = [(c, 0), (r, 1)].map(|(i, a)| (i as f32 + 0.5) * cell[a] - self.size[a * 2] / 2.0);
        (!self.lines.all.is_empty()).then(|| self.worn(x, z, cell[0].max(cell[1])))
    }

    fn corner(&self, c: usize, r: usize) -> [f32; 3] {
        let side = |i: usize, a: usize| (i as f32 / self.cells[a] as f32 - 0.5) * self.size[a * 2];
        [side(c, 0), self.high(c, r), side(r, 1)]
    }

    /// How high the ground is, seen from its middle. It follows the same triangles that things stand on.
    pub fn at(&self, x: f32, z: f32) -> Option<f32> {
        let [u, v] = [(x, 0), (z, 1)].map(|(p, a)| (p / self.size[a * 2] + 0.5) * self.cells[a] as f32);
        if !(u >= 0.0 && v >= 0.0 && u <= self.cells[0] as f32 && v <= self.cells[1] as f32) {
            return None;
        }
        let (c, r) = ((u as usize).min(self.cells[0] - 1), (v as usize).min(self.cells[1] - 1));
        let (u, v) = (u - c as f32, v - r as f32);
        Some(self.known(c, r, |h| {
            if u + v <= 1.0 {
                h(0, 0) + u * (h(1, 0) - h(0, 0)) + v * (h(0, 1) - h(0, 0))
            } else {
                h(1, 1) + (1.0 - u) * (h(0, 1) - h(1, 1)) + (1.0 - v) * (h(1, 0) - h(1, 1))
            }
        }))
    }

    /// Whether these hills are too wide to be stored. Then physics only knows the squares that somebody is near, see `World::tiles`.
    pub fn wide(&self) -> bool {
        self.far.is_some()
    }

    /// How much of a way is before the ground, for hills that are not turned. `from` is seen from their middle.
    pub fn cast(&self, from: Vector, way: Vector) -> Option<f32> {
        let under = |part: f32| {
            let p = from + way * part;
            self.at(p.x, p.z).is_some_and(|h| p.y <= h)
        };
        // ponytail: steps of half a cell, so a ray can miss the top of a ridge that is thinner.
        let steps = libm::hypotf(way.x, way.z).ceil().clamp(1.0, 4096.0);
        let first = (0..=steps as usize).map(|i| i as f32 / steps).find(|part| under(*part))?;
        let (mut before, mut after) = ((first - 1.0 / steps).max(0.0), first);
        for _ in 0..14 {
            let middle = (before + after) / 2.0;
            if under(middle) { after = middle } else { before = middle }
        }
        Some(after)
    }

    /// The squares for physics that are closer than `reach` to a place.
    pub fn around(&self, x: f32, z: f32, reach: f32) -> Vec<[usize; 2]> {
        let [a, b] = [(x, 0), (z, 1)].map(|(p, a)| {
            let most = (self.cells[a] / SQUARE) as f32;
            let side = |p: f32| ((p / self.size[a * 2] + 0.5) * most).floor();
            // Nobody is there when it is no number.
            side(p - reach).clamp(0.0, most) as usize..(side(p + reach) + 1.0).clamp(0.0, most) as usize
        });
        a.flat_map(|x| b.clone().map(move |z| [x, z])).collect()
    }

    /// One of these squares, and where its middle is.
    pub fn tile(&self, [x, z]: [usize; 2]) -> (Vector, SharedShape) {
        let wide = SQUARE + 1;
        let all = self.known(x * SQUARE, z * SQUARE, |h| (0..wide * wide).map(|i| h(i / wide, i % wide)).collect());
        let (from, [a, b]) = (self.corner(x * SQUARE, z * SQUARE), self.cell().map(|n| n * SQUARE as f32));
        let shape = SharedShape::heightfield(Array2::new(wide, wide, all), Vector::new(a, 1.0, b));
        (Vector::new(from[0] + a / 2.0, 0.0, from[2] + b / 2.0), shape)
    }

    /// Whether something should grow here: not where it is too steep to walk, and not on a level place, which is for building.
    pub fn grows(&self, x: f32, z: f32) -> bool {
        let far = |f: &[f32; 3]| (f[0] - x) * (f[0] - x) + (f[1] - z) * (f[1] - z) > f[2] * f[2] * 1.5;
        self.flat(x, z) > WALKABLE && self.level.iter().all(far) && self.free(x, z, 1.5)
    }

    /// How much the ground faces up: 1 is level. 0 at the edge.
    pub fn flat(&self, x: f32, z: f32) -> f32 {
        self.slope(x, z).map_or(0.0, |[dx, dz]| 1.0 / (1.0 + dx * dx + dz * dz).sqrt())
    }

    /// How much higher the ground is one unit to the right, and one toward the viewer. None at the edge.
    pub fn slope(&self, x: f32, z: f32) -> Option<[f32; 2]> {
        let (a, b, c, d) = (self.at(x - 1.0, z)?, self.at(x + 1.0, z)?, self.at(x, z - 1.0)?, self.at(x, z + 1.0)?);
        Some([(b - a) / 2.0, (d - c) / 2.0])
    }

    /// How much of the ground can be walked on, from 0 to 1.
    pub fn walkable(&self) -> f32 {
        // Of wide ones only some places.
        let by = if self.wide() { self.cells.map(|n| n / 64) } else { [1; 2] };
        let all = (0..=self.cells[1]).step_by(by[1]).flat_map(|r| (0..=self.cells[0]).step_by(by[0]).map(move |c| (r, c)));
        let many = all.clone().count();
        let flat = all.filter(|(r, c)| {
            let [a, b] = [self.corner(c.saturating_sub(1), *r), self.corner((c + 1).min(self.cells[0]), *r)];
            let [d, e] = [self.corner(*c, r.saturating_sub(1)), self.corner(*c, (r + 1).min(self.cells[1]))];
            let (dx, dz) = ((b[1] - a[1]) / (b[0] - a[0]), (e[1] - d[1]) / (e[2] - d[2]));
            1.0 / (1.0 + dx * dx + dz * dz).sqrt() > WALKABLE
        });
        flat.count() as f32 / many as f32
    }

    pub fn size(&self) -> [f32; 3] {
        self.size
    }

    /// Wide ones have no shape of their own, but one for each square.
    pub fn shape(&self) -> Option<SharedShape> {
        if self.wide() {
            return None;
        }
        let [wide, deep] = self.cells.map(|n| n + 1);
        let all = (0..wide).flat_map(|c| (0..deep).map(move |r| self.heights[r * wide + c])).collect();
        Some(SharedShape::heightfield(Array2::new(deep, wide, all), Vector::new(self.size[0], 1.0, self.size[2])))
    }

    /// Its triangles. Only those around a place are as small as its cells, the others much larger.
    pub fn triangles(&self, x: f32, z: f32, around: f32) -> Vec<[[f32; 3]; 3]> {
        let mut out = Vec::new();
        let step = self.cells.map(|n| n.div_ceil(256));
        let mut two = |c: usize, r: usize, [w, d]: [usize; 2]| {
            let p = [(0, 0), (0, d), (w, 0), (w, d)]
                .map(|(a, b)| self.corner((c + a).min(self.cells[0]), (r + b).min(self.cells[1])));
            out.extend([[p[0], p[1], p[2]], [p[2], p[1], p[3]]]);
        };
        for (r, c) in (0..self.cells[1]).step_by(step[1]).flat_map(|r| (0..self.cells[0]).step_by(step[0]).map(move |c| (r, c))) {
            let p = self.corner(c, r);
            if step == [1, 1] || libm::hypotf(p[0] - x, p[2] - z) > around {
                two(c, r, step);
            } else {
                (0..step[0] * step[1]).for_each(|i| two(c + i % step[0], r + i / step[0], [1, 1]));
            }
        }
        out
    }
}

impl Maps {
    /// The pictures of all these hills, which lie in layers.
    pub fn new<'a>(all: impl Iterator<Item = &'a Arc<Land>> + Clone) -> Self {
        // A game with wide hills has no others.
        if let Some(land) = all.clone().find(|l| l.wide()) {
            let count = land.maps();
            let heights = vec![0.0; (MAP + 1) * (MAP + 1) * count];
            let clip = Clip { land: land.clone(), from: vec![None; count], changed: Vec::new() };
            return Self {
                size: [MAP, MAP, count],
                heights,
                slopes: vec![0; MAP * MAP * count * 4],
                levels: 1,
                clip: Some(clip),
            };
        }
        let most = |a: usize| all.clone().map(|l| l.cells[a]).max().unwrap_or(0);
        let size = [most(0), most(1), all.clone().count()];
        let [wide, deep, count] = size;
        // No hills have less than two squares on a side.
        let levels = if count > 0 { 6 } else { 0 };
        let mut m = Self { size, heights: vec![0.0; (wide + 1) * (deep + 1) * count], slopes: Vec::new(), levels, clip: None };
        let mut slopes = vec![0; wide * deep * count * 4];
        for (i, l) in all.enumerate() {
            let (across, cell) = (l.cells[0] + 1, l.cell());
            for (r, row) in l.heights.chunks(across).enumerate() {
                let at = i * (wide + 1) * (deep + 1) + r * (wide + 1);
                m.heights[at..at + across].copy_from_slice(row);
            }
            let most = l.cells.map(|n| n as i32);
            let high = |c: i32, r: i32| l.heights[r.clamp(0, most[1]) as usize * across + c.clamp(0, most[0]) as usize];
            let [a, b] = most.map(|n| n / 8 + 1);
            let open: Vec<f32> = (0..a * b).map(|i| sky(&high, [i % a * 8, i / a * 8], cell, 6)).collect();
            for (r, c) in (0..most[1]).flat_map(|r| (0..most[0]).map(move |c| (r, c))) {
                let worn = l.worn_cell(c, r, 1);
                let four = slope(&high, [c, r], cell, |i, k| open[((r / 8 + k) * a + c / 8 + i) as usize], [c, r], worn);
                slopes[((i * deep + r as usize) * wide + c as usize) * 4..][..4].copy_from_slice(&four);
            }
            // What is beside smaller hills shows at their edges, so it is like those.
            for (r, c) in (0..deep).flat_map(|r| (0..wide).map(move |c| (r, c))) {
                let (from, to) = ((r.min(l.cells[1] - 1), c.min(l.cells[0] - 1)), (r, c));
                if from != to {
                    let [from, to] = [from, to].map(|(r, c)| ((i * deep + r) * wide + c) * 4);
                    slopes.copy_within(from..from + 4, to);
                }
            }
        }
        let (mut wide, mut deep) = (wide, deep);
        for _ in 0..levels {
            m.slopes.extend(&slopes);
            let (half, less) = (wide / 2, deep / 2);
            let four = |i: usize| {
                let (layer, r, c, n) = (i / 4 / (half * less), i / 4 / half % less * 2, i / 4 % half * 2, i % 4);
                let at = |r: usize, c: usize| u32::from(slopes[((layer * deep + r) * wide + c) * 4 + n]);
                ((at(r, c) + at(r, c + 1) + at(r + 1, c) + at(r + 1, c + 1) + 2) / 4) as u8
            };
            slopes = (0..half * less * count * 4).map(four).collect();
            (wide, deep) = (half, less);
        }
        m
    }
}

impl Maps {
    /// Moves the maps of wide hills to an eye at this place, seen from their middle.
    pub fn follow(&mut self, x: f32, z: f32) {
        let Some(Clip { land, from, changed }) = &mut self.clip else { return };
        let size = MAP as i32;
        let slot = |c: i32, r: i32| [c, r].map(|n| n.rem_euclid(size) as usize);
        for (map, was) in from.iter_mut().enumerate() {
            let cell = land.cell();
            // In steps of 8 cells, as that is how often it is known how open the sky is.
            let new = [(x, 0), (z, 1)].map(|(p, a)| {
                let middle = (p / cell[a] + land.cells[a] as f32 / 2.0) / (8 << map) as f32;
                middle.round() as i32 * 8 - size / 2
            });
            let Some(old) = Some(was.replace(new)).filter(|old| *old != Some(new)) else { continue };
            // Whether it is there already, with this much around it.
            let has = |c: i32, r: i32, edge: i32| {
                old.is_some_and(|o| [c, r].iter().zip(o).all(|(n, o)| (o + edge..o + size - edge).contains(n)))
            };
            let all = || (new[1]..new[1] + size).flat_map(|r| (new[0]..new[0] + size).map(move |c| (c, r)));
            let heights = &mut self.heights[map * (MAP + 1) * (MAP + 1)..][..(MAP + 1) * (MAP + 1)];
            for (c, r) in all().filter(|(c, r)| !has(*c, *r, 0)) {
                let ([a, b], [x, z]) = (slot(c, r), [c, r].map(|n| (n.max(0) as usize) << map));
                heights[b * (MAP + 1) + a] = land.high(x.min(land.cells[0]), z.min(land.cells[1]));
            }
            // At the edges of the map, the last corner it has.
            let high = |c: i32, r: i32| {
                let [a, b] = slot(c.clamp(new[0], new[0] + size - 1), r.clamp(new[1], new[1] + size - 1));
                heights[b * (MAP + 1) + a]
            };
            let (wide, a) = (cell.map(|n| n * (1 << map) as f32), size / 8 + 1);
            let open: Vec<f32> = (0..a * a).map(|i| sky(&high, [new[0] + i % a * 8, new[1] + i / a * 8], wide, 5)).collect();
            let slopes = &mut self.slopes[map * MAP * MAP * 4..][..MAP * MAP * 4];
            for (c, r) in all().filter(|(c, r)| !has(*c, *r, 48)) {
                let (at, [u, v]) = (slot(c, r), [c - new[0], r - new[1]]);
                let worn = land.worn_cell(c, r, 1 << map);
                let four = slope(&high, [c, r], wide, |i, k| open[((v / 8 + k) * a + u / 8 + i) as usize], [u, v], worn);
                slopes[(at[1] * MAP + at[0]) * 4..][..4].copy_from_slice(&four);
            }
            changed.push(map);
        }
    }
}

/// How open to the sky a corner is, from 0 to 1, as the hills around hide it: those as far away as 2 to the power of `steps`.
fn sky(high: &impl Fn(i32, i32) -> f32, [c, r]: [i32; 2], cell: [f32; 2], steps: u32) -> f32 {
    let here = high(c, r);
    let ways = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];
    let hidden = ways.map(|(x, z)| {
        let long = libm::hypotf(x as f32 * cell[0], z as f32 * cell[1]);
        let up = (1..=steps).map(|n| (high(c + (x << n), r + (z << n)) - here) / ((1 << n) as f32 * long)).fold(0.0, f32::max);
        up * up / (1.0 + up * up)
    });
    1.0 - hidden.iter().sum::<f32>() / 8.0
}

/// What the map of slopes says about a cell, see `Maps::slopes`. `open` gives the sky of one of the four places around it, which are
/// eight cells apart, and the last two numbers say where it is among them.
fn slope(
    high: &impl Fn(i32, i32) -> f32,
    [c, r]: [i32; 2],
    cell: [f32; 2],
    open: impl Fn(i32, i32) -> f32,
    among: [i32; 2],
    worn: Option<f32>,
) -> [u8; 4] {
    let [a, b, x, y] = [high(c, r), high(c + 1, r), high(c, r + 1), high(c + 1, r + 1)];
    let (dx, dz) = ((b - a + y - x) / (2.0 * cell[0]), (x - a + y - b) / (2.0 * cell[1]));
    let long = (1.0 + dx * dx + dz * dz).sqrt();
    let around = high(c - 4, r) + high(c + 5, r) + high(c, r - 4) + high(c, r + 5);
    let ridge = ((a + b + x + y) - around) / (16.0 * cell[0].max(cell[1]));
    // Hills with lines have less room for it, see `faces` in shader.wgsl.
    let ridge = worn.map_or(ridge, |worn| match worn {
        0.0 => (ridge / 4.0).clamp(-0.06, 0.06),
        _ => 0.06_f32.copysign(worn) + 0.44 * worn,
    });
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let [u, v] = among.map(|n| ((n % 8) as f32 + 0.5) / 8.0);
    let sky = mix(mix(open(0, 0), open(1, 0), u), mix(open(0, 1), open(1, 1), u), v);
    [0.5 - dx / long * 0.5, 0.5 - dz / long * 0.5, sky, 0.5 + ridge].map(|n| (n * 255.0).round() as u8)
}

/// Ground in a level: how it lies, and its hills.
pub fn height<'a>(all: impl Iterator<Item = (Pose, &'a Land)>, x: f32, z: f32) -> Option<f32> {
    let heights = all.filter_map(|(pose, land)| {
        let p = pose.inverse_transform_point(Vector::new(x, 0.0, z));
        Some(land.at(p.x, p.z)? + pose.translation.y)
    });
    heights.reduce(f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rapier3d::parry::query::Ray;

    fn land(text: &str) -> Land {
        Land::new(&parse(text).unwrap(), None)
    }

    /// Rules ask for the height, things stand on the shape, and players see the mesh.
    #[test]
    fn the_height_the_shape_and_the_mesh_agree() {
        for text in ["hills 300 30 200 7", "hills 64 12 64 3 5 -4 10", "hills 1000 80 1000 1"] {
            let l = land(text);
            let shape = l.shape().expect("these are stored");
            for i in 0..500 {
                let p = [chance(1, i, 0) - 0.5, chance(1, i, 1) - 0.5];
                let (x, z) = (p[0] * l.size[0], p[1] * l.size[2]);
                let hit = shape.cast_ray(&Pose::IDENTITY, &Ray::new(Vector::new(x, 1000.0, z), -Vector::Y), 2000.0, true);
                let (high, seen) = (l.at(x, z).unwrap(), 1000.0 - hit.unwrap());
                assert!((high - seen).abs() < 0.01, "{text} at {x} {z}: {high} and {seen}");
            }
            for p in l.triangles(0.0, 0.0, 1e9).into_iter().flatten() {
                assert!((p[1] - l.at(p[0], p[2]).unwrap()).abs() < 1e-2);
            }
            let high = l.heights.iter().copied().fold(f32::MIN, f32::max);
            assert!(high <= l.size[1] / 2.0 + 1e-3 && l.walkable() > 0.8, "{text}: {high}, {}", l.walkable());
        }
        assert!(land("hills 64 12 64 3").at(33.0, 0.0).is_none());
    }

    #[test]
    fn wide_hills_agree_wherever_somebody_asks() {
        let l = land("hills 40960 500 40960 5 0 0 40 18000 18000 40");
        let mut maps = Maps::new([Arc::new(land("hills 40960 500 40960 5 0 0 40 18000 18000 40"))].iter());
        for (x, z) in [(0.0, 0.0), (18000.0, 18000.0), (-20440.0, 5000.0), (18100.0, 17950.0)] {
            // The ground of physics, and no step from one square to the next.
            for at in l.around(x, z, 40.0) {
                let (middle, shape) = l.tile(at);
                let hit = |x: f32, z: f32| {
                    let ray = Ray::new(Vector::new(x, 1000.0, z), -Vector::Y);
                    1000.0 - shape.cast_ray(&Pose::from_translation(middle), &ray, 2000.0, true).unwrap()
                };
                for (a, b) in [(-31.99, 3.3), (31.99, -20.1), (7.7, 31.99), (0.4, -31.99), (12.3, 8.9)] {
                    let (a, b) = (middle.x + a, middle.z + b);
                    assert!((hit(a, b) - l.at(a, b).unwrap()).abs() < 0.02, "{a} {b}");
                }
            }
            // The maps for the graphics card, after moves of any length.
            maps.follow(x, z);
            let high = |map: usize, c: usize, r: usize| maps.heights[map * 257 * 257 + (r & 255) * 257 + (c & 255)];
            for (map, around) in (0..maps.size[2]).flat_map(|m| [-120, -8, 0, 77, 119].map(|n| (m, n))) {
                let [c, r] =
                    [x, z].map(|n| ((n / 2.0 + 10240.0) as i32 >> map) + around).map(|n| n.clamp(0, 20480 >> map) as usize);
                assert_eq!(high(map, c, r), l.high(c << map, r << map), "map {map} at {c} {r}");
            }
            // A ray ends on the ground.
            let (from, way) = (Vector::new(x, 400.0, z), Vector::new(40.0, -900.0, 25.0));
            let end = from + way * l.cast(from, way).unwrap();
            assert!((end.y - l.at(end.x, end.z).unwrap()).abs() < 0.1);
        }
    }

    /// The same as `ground` in shader.wgsl.
    fn drawn(l: &Land, p: Patch, corner: [usize; 2], eye: [f32; 2]) -> [f32; 3] {
        let spot = |corner: [usize; 2]| {
            let [c, r] = [0, 1].map(|a| (p.from[a] + (corner[a] << p.twice)).min(l.cells[a]));
            l.corner(c, r)
        };
        let (a, b) = (spot(corner), spot(corner.map(|n| n & !1)));
        let range = RANGE * (PATCH << p.twice) as f32 * l.cell()[0].max(l.cell()[1]);
        let t = ((libm::hypotf(a[0] - eye[0], a[2] - eye[1]) / range - 0.84) / 0.15).clamp(0.0, 1.0);
        [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
    }

    /// Every edge of a triangle is that of another one, turned around, or lies at the end of the hills. So nobody sees through.
    #[test]
    fn no_cracks_between_near_and_far() {
        for text in ["hills 1000 60 1000 4", "hills 400 30 900 2", "hills 4000 300 700 9"] {
            let (l, mesh) = (land(text), patch());
            for i in 0..12 {
                let eye = [0, 2].map(|a| (chance(5, i, a) - 0.5) * 1.3 * l.size[a as usize]);
                let mut edges = std::collections::HashMap::<_, i32>::new();
                let all = l.patches(eye, &|_, _| Some(()));
                for (p, ()) in &all {
                    let at = mesh.vertices.iter().map(|v| drawn(&l, *p, [v.at[0] as usize, v.at[2] as usize], eye));
                    let at: Vec<_> = at.map(|p| p.map(|n| (n * 100.0).round() as i32)).collect();
                    for t in mesh.indices.chunks(3) {
                        for (a, b) in [(0, 1), (1, 2), (2, 0)].map(|(a, b)| (at[t[a] as usize], at[t[b] as usize])) {
                            *edges.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
                        }
                    }
                }
                let end = |p: [i32; 3]| [0, 2].map(|a| (p[a].abs() as f32 / 50.0 - l.size[a]).abs() < 0.1);
                let open =
                    edges.iter().filter(|(e, n)| **n != 0 && e.0 != e.1 && end(e.0).iter().zip(end(e.1)).all(|(a, b)| !(a & b)));
                assert_eq!(open.count(), 0, "{text} from {eye:?}");
                assert!(all.len() < 900, "{text}: {} squares", all.len());
            }
            assert!(l.patches([0.0, 0.0], &|_, _| None::<()>).is_empty());
        }
    }

    #[test]
    fn level_places_are_level_and_stay_free() {
        let l = land("hills 200 30 200 5 20 -30 15");
        let middle = l.at(20.0, -30.0).unwrap();
        assert!((l.at(30.0, -38.0).unwrap() - middle).abs() < 0.01);
        assert!(!l.grows(25.0, -30.0) && (0..50).any(|i| l.grows(i as f32 * 1.7 - 80.0, 40.0)));
    }

    fn line(way: Way, through: &[[f32; 2]], wide: f32, high: f32) -> Line {
        Line { way, through: through.to_vec(), wide, high }
    }

    #[test]
    fn roads_are_level_rivers_run_down_and_ridges_rise() {
        for text in ["hills 1000 90 1000 7", "hills 20480 300 20480 5 400 400 40"] {
            let (mut l, old) = (land(text), land(text));
            l.lay(vec![
                line(Way::Road, &[[-400.0, -350.0], [-100.0, -250.0], [150.0, -380.0], [400.0, -300.0]], 8.0, 0.0),
                line(Way::River, &[[-450.0, 200.0], [-150.0, 60.0], [200.0, 160.0], [450.0, 40.0]], 12.0, 3.0),
                line(Way::River, &[[-100.0, 400.0], [0.0, 250.0], [25.0, 115.0]], 6.0, 2.0),
                line(Way::Ridge, &[[-300.0, -100.0], [200.0, -100.0]], 160.0, 50.0),
            ])
            .unwrap();
            let at = |x: f32, z: f32| l.at(x, z).unwrap();
            let way = |n: usize| -> Vec<([f32; 2], [f32; 2])> {
                let p = &l.lines.points[n];
                let side = |i: usize| {
                    let (a, b) = (p[i - 1], p[i + 1]);
                    let long = apart([a[0], a[1]], [b[0], b[1]]);
                    ([p[i][0], p[i][1]], [-(b[1] - a[1]) / long, (b[0] - a[0]) / long])
                };
                (1..p.len() - 1).map(side).collect()
            };
            assert!(l.lines.all.iter().map(|l| l.way).eq([Way::Ridge, Way::River, Way::River, Way::Road]));
            let mut along: [Vec<f32>; 2] = Default::default();
            for (p, side) in way(3) {
                let on = |far: f32| [p[0] + side[0] * far, p[1] + side[1] * far];
                let [a, b, c] = [-4.0, 0.0, 4.0].map(|far| at(on(far)[0], on(far)[1]));
                assert!((a - b).abs() < 0.25 && (c - b).abs() < 0.25, "{text}: {a} {b} {c} across the road at {p:?}");
                assert!(!l.grows(on(3.0)[0], on(3.0)[1]) && l.worn(p[0], p[1], 2.0) == 1.0);
                along[0].push(b);
                along[1].push(old.at(p[0], p[1]).unwrap());
            }
            // How often and how much it bends up and down.
            let [new, before] = along.map(|all| all.windows(3).map(|h| (h[0] - 2.0 * h[1] + h[2]).abs()).sum::<f32>());
            assert!(new < before * 0.6, "{text}: {new} along the road, and {before} without it");
            for (n, half) in [(1, 6.0), (2, 3.0)] {
                let mut low = f32::MAX;
                for (p, side) in way(n).into_iter().filter(|(p, _)| n == 1 || p[1] > 150.0) {
                    let bed = at(p[0], p[1]);
                    assert!(bed < low + 0.02, "{text}: the bed of river {n} rises from {low} to {bed} at {p:?}");
                    low = low.min(bed);
                    let top = l.water(p[0], p[1]).unwrap();
                    assert!(top > bed + 1.0 && !l.grows(p[0], p[1]), "{text}: {top} over {bed}");
                    for far in [-1.0, 1.0].map(|s| s * (half + l.lines.all[n].bank() / 2.0 + 0.5)) {
                        let (x, z) = (p[0] + side[0] * far, p[1] + side[1] * far);
                        // The smaller one ends in the larger one.
                        let free = n == 1 && apart(p, [25.0, 115.0]) > 20.0 || n == 2 && p[1] > 170.0;
                        assert!(!free || at(x, z) > top, "{text}: water at {top} beside the bank at {x} {z}, {}", at(x, z));
                    }
                }
            }
            // Rivers wind, and yet go through every place that was written.
            for n in [1, 2] {
                let near = |p: &[f32; 2]| l.lines.points[n].iter().map(|q| apart(*p, [q[0], q[1]])).fold(f32::MAX, f32::min);
                assert!(l.lines.all[n].through.iter().all(|p| near(p) < 0.1), "{text}: river {n}");
            }
            assert!((at(-50.0, -100.0) - old.at(-50.0, -100.0).unwrap() - 50.0).abs() < 1.0);
            assert_eq!(l.at(-400.0, -480.0), old.at(-400.0, -480.0), "nothing changes far away from all of them");
            // Physics has the same ground, and the squares that are drawn know how low and high it is.
            for p in [1, 3].into_iter().flat_map(way).map(|p| p.0) {
                let high = if l.wide() {
                    let (middle, shape) = l.tile(l.around(p[0], p[1], 0.01)[0]);
                    let ray = Ray::new(Vector::new(p[0], 1000.0, p[1]), -Vector::Y);
                    1000.0 - shape.cast_ray(&Pose::from_translation(middle), &ray, 2000.0, true).unwrap()
                } else {
                    let ray = Ray::new(Vector::new(p[0], 1000.0, p[1]), -Vector::Y);
                    1000.0 - l.shape().unwrap().cast_ray(&Pose::IDENTITY, &ray, 2000.0, true).unwrap()
                };
                assert!((high - at(p[0], p[1])).abs() < 0.03, "{text}: {high} at {p:?}");
            }
            for (p, (middle, radius)) in l.patches([0.0, 0.0], &|middle, radius| Some((middle, radius))) {
                for i in 0..4 {
                    let c = l.corner(
                        (p.from[0] + ((i % 2 * PATCH) << p.twice)).min(l.cells[0]),
                        (p.from[1] + ((i / 2 * PATCH) << p.twice)).min(l.cells[1]),
                    );
                    assert!((Vector::from(c) - middle).length() < radius + 0.01);
                }
            }
        }
    }
}
