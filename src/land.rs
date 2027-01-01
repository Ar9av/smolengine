//! Hills from a line of text: `hills <width> <height> <depth> <seed>`, and then places that are level, each as `<x> <z> <radius>`.
//! Only whole-number hashes, sums, products and roots, so the ground is the same on every computer.

use crate::mesh::{Mesh, Vertex};
use rapier3d::math::{Pose, Vector};
use rapier3d::parry::utils::Array2;
use rapier3d::prelude::SharedShape;

/// There are so many cells on each side, or a multiple of it.
const SQUARE: usize = 32;
/// Cells on one side: 2 units each, up to a width of 2048.
const MOST: f32 = 1024.0;
pub const WIDEST: f32 = 4096.0;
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
fn chance(seed: u32, x: i32, z: i32) -> f32 {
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
        let cells = [n[0], n[2]].map(|side| ((side / 2.0).min(MOST) / SQUARE as f32).ceil() as usize * SQUARE);
        // High hills are wide ones, or nobody could walk up.
        let wide = (size[1] * 4.0).clamp(12.0, (n[0].max(n[2]) / 2.0).max(12.0));
        let place = |c: usize, r: usize| [(c, 0), (r, 1)].map(|(i, a)| (i as f32 / cells[a] as f32 - 0.5) * size[a * 2]);
        let mut heights = Vec::with_capacity((cells[0] + 1) * (cells[1] + 1));
        for r in 0..=cells[1] {
            for c in 0..=cells[0] {
                let [x, z] = place(c, r);
                let (mut sum, mut part, mut step) = (0.0, 1.0, 1.0 / wide);
                for octave in 0..5 {
                    sum += part * noise(seed.wrapping_add(octave * 1013), x * step + 31.7, z * step + 11.3);
                    (part, step) = (part * 0.45, step * 2.03);
                }
                heights.push(sum);
            }
        }
        let low = heights.iter().copied().fold(f32::MAX, f32::min);
        let high = heights.iter().copied().fold(f32::MIN, f32::max);
        for h in &mut heights {
            let t = (*h - low) / (high - low).max(1e-6);
            // Wide valleys and narrow tops.
            *h = (t * (0.35 + 0.65 * t) - 0.5) * size[1];
        }
        let mut land = Self { size, cells, heights, level: Vec::new(), bounds: Vec::new() };
        for flat in n[4..].as_chunks::<3>().0 {
            let [x, z, radius] = *flat;
            let Some(to) = land.at(x, z) else { continue };
            for r in 0..=cells[1] {
                for c in 0..=cells[0] {
                    let p = place(c, r);
                    let (a, b) = (p[0] - x, p[1] - z);
                    // Level as far as the radius, and back to the hills at twice that.
                    let t = (2.0 - (a * a + b * b).sqrt() / radius).clamp(0.0, 1.0);
                    let h = &mut land.heights[r * (cells[0] + 1) + c];
                    *h += (to - *h) * (t * t * (3.0 - 2.0 * t));
                }
            }
            land.level.push(*flat);
        }
        land.bounds = land.bounds();
        land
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
        self.split(self.bounds.len() - 1, [0, 0], eye, seen, &mut out);
        out
    }

    fn split<T>(
        &self,
        twice: usize,
        at: [usize; 2],
        eye: [f32; 2],
        seen: &impl Fn(Vector, f32) -> Option<T>,
        out: &mut Vec<(Patch, T)>,
    ) {
        let (wide, all) = &self.bounds[twice];
        let Some([low, high]) = all.get(at[1] * wide + at[0]).copied().filter(|_| at[0] < *wide) else { return };
        let side = PATCH << twice;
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
        let two = |[a, b]: [usize; 2], by: usize| (a / by + b / by * 256) as f32;
        let [x, z] = self.cell();
        [two(p.from, PATCH), two(self.cells, SQUARE), x, z]
    }

    /// From 0 to 1 how open to the sky it is at every eighth corner, as the hills around hide it. Row by row.
    fn open(&self) -> Vec<f32> {
        let (cell, [wide, deep]) = (self.cell(), self.cells.map(|n| n as i32));
        let high = |c: i32, r: i32| self.heights[(r * (wide + 1) + c) as usize];
        let one = |i: i32| {
            let (c, r) = (i % (wide / 8 + 1) * 8, i / (wide / 8 + 1) * 8);
            let ways = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];
            let hidden = ways.map(|(x, z)| {
                let steps = (1..7).map(|n| (c + (x << n), r + (z << n), (1 << n) as f32));
                let inside = steps.filter(|s| (0..=wide).contains(&s.0) && (0..=deep).contains(&s.1));
                let up = inside
                    .map(|(a, b, n)| (high(a, b) - high(c, r)) / (n * libm::hypotf(x as f32 * cell[0], z as f32 * cell[1])));
                let up = up.fold(0.0, f32::max);
                up * up / (1.0 + up * up)
            });
            1.0 - hidden.iter().sum::<f32>() / 8.0
        };
        (0..(wide / 8 + 1) * (deep / 8 + 1)).map(one).collect()
    }

    fn corner(&self, c: usize, r: usize) -> [f32; 3] {
        let side = |i: usize, a: usize| (i as f32 / self.cells[a] as f32 - 0.5) * self.size[a * 2];
        [side(c, 0), self.heights[r * (self.cells[0] + 1) + c], side(r, 1)]
    }

    /// How high the ground is, seen from its middle. It follows the same triangles that things stand on.
    pub fn at(&self, x: f32, z: f32) -> Option<f32> {
        let [u, v] = [(x, 0), (z, 1)].map(|(p, a)| (p / self.size[a * 2] + 0.5) * self.cells[a] as f32);
        if !(u >= 0.0 && v >= 0.0 && u <= self.cells[0] as f32 && v <= self.cells[1] as f32) {
            return None;
        }
        let (c, r) = ((u as usize).min(self.cells[0] - 1), (v as usize).min(self.cells[1] - 1));
        let (u, v) = (u - c as f32, v - r as f32);
        let h = |a: usize, b: usize| self.heights[(r + b) * (self.cells[0] + 1) + c + a];
        Some(if u + v <= 1.0 {
            h(0, 0) + u * (h(1, 0) - h(0, 0)) + v * (h(0, 1) - h(0, 0))
        } else {
            h(1, 1) + (1.0 - u) * (h(0, 1) - h(1, 1)) + (1.0 - v) * (h(1, 0) - h(1, 1))
        })
    }

    /// Whether something should grow here: not where it is too steep to walk, and not on a level place, which is for building.
    pub fn grows(&self, x: f32, z: f32) -> bool {
        let far = |f: &[f32; 3]| (f[0] - x) * (f[0] - x) + (f[1] - z) * (f[1] - z) > f[2] * f[2] * 1.5;
        self.flat(x, z) > WALKABLE && self.level.iter().all(far)
    }

    /// How much the ground faces up: 1 is level. 0 at the edge.
    pub fn flat(&self, x: f32, z: f32) -> f32 {
        let (Some(a), Some(b), Some(c), Some(d)) =
            (self.at(x - 1.0, z), self.at(x + 1.0, z), self.at(x, z - 1.0), self.at(x, z + 1.0))
        else {
            return 0.0;
        };
        let (dx, dz) = ((b - a) / 2.0, (d - c) / 2.0);
        1.0 / (1.0 + dx * dx + dz * dz).sqrt()
    }

    /// How much of the ground can be walked on, from 0 to 1.
    pub fn walkable(&self) -> f32 {
        let all = (0..=self.cells[1]).flat_map(|r| (0..=self.cells[0]).map(move |c| (r, c)));
        let flat = all.filter(|(r, c)| {
            let [a, b] = [self.corner(c.saturating_sub(1), *r), self.corner((c + 1).min(self.cells[0]), *r)];
            let [d, e] = [self.corner(*c, r.saturating_sub(1)), self.corner(*c, (r + 1).min(self.cells[1]))];
            let (dx, dz) = ((b[1] - a[1]) / (b[0] - a[0]), (e[1] - d[1]) / (e[2] - d[2]));
            1.0 / (1.0 + dx * dx + dz * dz).sqrt() > WALKABLE
        });
        flat.count() as f32 / self.heights.len() as f32
    }

    pub fn size(&self) -> [f32; 3] {
        self.size
    }

    pub fn shape(&self) -> SharedShape {
        let [wide, deep] = self.cells.map(|n| n + 1);
        let all = (0..wide).flat_map(|c| (0..deep).map(move |r| self.heights[r * wide + c])).collect();
        SharedShape::heightfield(Array2::new(deep, wide, all), Vector::new(self.size[0], 1.0, self.size[2]))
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
    pub fn new<'a>(all: impl Iterator<Item = &'a Land> + Clone) -> Self {
        let most = |a: usize| all.clone().map(|l| l.cells[a]).max().unwrap_or(0);
        let size = [most(0), most(1), all.clone().count()];
        let [wide, deep, count] = size;
        // No hills have less than two squares on a side.
        let levels = if count > 0 { 6 } else { 0 };
        let mut m = Self { size, heights: vec![0.0; (wide + 1) * (deep + 1) * count], slopes: Vec::new(), levels };
        let mut slopes = vec![0; wide * deep * count * 4];
        for (i, l) in all.enumerate() {
            let (across, cell, open) = (l.cells[0] + 1, l.cell(), l.open());
            for (r, row) in l.heights.chunks(across).enumerate() {
                let at = i * (wide + 1) * (deep + 1) + r * (wide + 1);
                m.heights[at..at + across].copy_from_slice(row);
            }
            let high = |c: usize, r: usize| l.heights[r * across + c];
            for (r, c) in (0..l.cells[1]).flat_map(|r| (0..l.cells[0]).map(move |c| (r, c))) {
                let [a, b, x, y] = [high(c, r), high(c + 1, r), high(c, r + 1), high(c + 1, r + 1)];
                let (dx, dz) = ((b - a + y - x) / (2.0 * cell[0]), (x - a + y - b) / (2.0 * cell[1]));
                let long = (1.0 + dx * dx + dz * dz).sqrt();
                let (near, next) =
                    (|n: usize, a: usize| n.saturating_sub(4).min(l.cells[a]), |n: usize, a: usize| (n + 5).min(l.cells[a]));
                let around = high(near(c, 0), r) + high(next(c, 0), r) + high(c, near(r, 1)) + high(c, next(r, 1));
                let ridge = ((a + b + x + y) - around) / (16.0 * cell[0].max(cell[1]));
                // Between the four places around it where that is known.
                let (u, v) = ((c as f32 + 0.5) / 8.0, (r as f32 + 0.5) / 8.0);
                let (k, n) = (v as usize * (l.cells[0] / 8 + 1) + u as usize, l.cells[0] / 8 + 1);
                let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
                let sky = mix(mix(open[k], open[k + 1], u.fract()), mix(open[k + n], open[k + n + 1], u.fract()), v.fract());
                let four = [0.5 - dx / long * 0.5, 0.5 - dz / long * 0.5, sky, 0.5 + ridge];
                let at = ((i * deep + r) * wide + c) * 4;
                slopes[at..at + 4].copy_from_slice(&four.map(|n| (n * 255.0).round() as u8));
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
            let shape = l.shape();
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
