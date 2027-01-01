//! Hills from a line of text: `hills <width> <height> <depth> <seed>`, and then places that are level, each as `<x> <z> <radius>`.
//! Only whole-number hashes, sums, products and roots, so the ground is the same on every computer.

use crate::mesh::{Mesh, Vertex};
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
}

/// What wide hills are made of. Then `heights` and `bounds` are empty.
#[derive(Debug)]
struct Far {
    seed: u32,
    /// How far it is from one hill to the next.
    apart: f32,
    /// The height of each level place.
    to: Vec<f32>,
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
    pub fn new(n: &[f32]) -> Self {
        let size = [n[0], n[1], n[2]];
        let seed = n[3] as u32;
        let stored = n[0].max(n[2]) <= STORED;
        let (most, whole) = if stored { (MOST, SQUARE) } else { (WIDEST, COARSE) };
        let cells = [n[0], n[2]].map(|side| ((side / 2.0).min(most) / whole as f32).ceil() as usize * whole);
        // High hills are wide ones, or nobody could walk up.
        let wide = (size[1] * 4.0).clamp(12.0, (n[0].max(n[2]) / 2.0).max(12.0));
        if !stored {
            let far = Far { seed, apart: wide, to: Vec::new(), known: Mutex::default() };
            let mut land = Self { size, cells, heights: Vec::new(), level: Vec::new(), bounds: Vec::new(), far: Some(far) };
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
                heights.push(hills(seed, wide, x, z));
            }
        }
        let low = heights.iter().copied().fold(f32::MAX, f32::min);
        let high = heights.iter().copied().fold(f32::MIN, f32::max);
        for h in &mut heights {
            let t = (*h - low) / (high - low).max(1e-6);
            // Wide valleys and narrow tops.
            *h = (t * (0.35 + 0.65 * t) - 0.5) * size[1];
        }
        let mut land = Self { size, cells, heights, level: Vec::new(), bounds: Vec::new(), far: None };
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

    /// How high a corner is, worked out if these hills are wide.
    fn high(&self, c: usize, r: usize) -> f32 {
        let Some(far) = &self.far else { return self.heights[r * (self.cells[0] + 1) + c] };
        let side = |i: usize, a: usize| (i as f32 / self.cells[a] as f32 - 0.5) * self.size[a * 2];
        let (x, z) = (side(c, 0), side(r, 1));
        let t = ((hills(far.seed, far.apart, x, z) - 0.25) / 1.3).clamp(0.0, 1.0);
        // Plains and mountains, some of each.
        let step = 0.11 / far.apart;
        let most = noise(far.seed.wrapping_add(7001), x * step + 5.3, z * step + 7.9);
        let most = 0.15 + 0.85 * ((most - 0.2) / 0.6).clamp(0.0, 1.0);
        let h = (t * (0.35 + 0.65 * t) * most - 0.5) * self.size[1];
        self.level.iter().zip(&far.to).fold(h, |h, (f, to)| h + (to - h) * level(x - f[0], z - f[1], f[2]))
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
        let high = self.size[1] / 2.0;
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
        self.flat(x, z) > WALKABLE && self.level.iter().all(far)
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
                let four = slope(&high, [c, r], cell, |i, k| open[((r / 8 + k) * a + c / 8 + i) as usize], [c, r]);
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
                let four = slope(&high, [c, r], wide, |i, k| open[((v / 8 + k) * a + u / 8 + i) as usize], [u, v]);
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
) -> [u8; 4] {
    let [a, b, x, y] = [high(c, r), high(c + 1, r), high(c, r + 1), high(c + 1, r + 1)];
    let (dx, dz) = ((b - a + y - x) / (2.0 * cell[0]), (x - a + y - b) / (2.0 * cell[1]));
    let long = (1.0 + dx * dx + dz * dz).sqrt();
    let around = high(c - 4, r) + high(c + 5, r) + high(c, r - 4) + high(c, r + 5);
    let ridge = ((a + b + x + y) - around) / (16.0 * cell[0].max(cell[1]));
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
        Land::new(&parse(text).unwrap())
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
}
