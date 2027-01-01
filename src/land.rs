//! Hills from a line of text: `hills <width> <height> <depth> <seed>`, and then places that are level, each as `<x> <z> <radius>`.
//! Only whole-number hashes, sums, products and roots, so the ground is the same on every computer.

use crate::mesh::{Mesh, Vertex};
use rapier3d::math::{Pose, Vector};
use rapier3d::parry::utils::Array2;
use rapier3d::prelude::SharedShape;

/// The ground is drawn in squares of this many cells on each side, and only those in view.
pub const SQUARE: usize = 32;
/// Cells on one side. ponytail: one grid for all of it, so very wide hills are coarse: 4 units for a width of 1,000.
const MOST: f32 = 256.0;
pub const WIDEST: f32 = 2000.0;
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
        let mut land = Self { size, cells, heights, level: Vec::new() };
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
        land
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
        let mesh = self.mesh();
        mesh.vertices.iter().filter(|v| v.normal[1] > WALKABLE).count() as f32 / mesh.vertices.len() as f32
    }

    pub fn size(&self) -> [f32; 3] {
        self.size
    }

    pub fn shape(&self) -> SharedShape {
        let [wide, deep] = self.cells.map(|n| n + 1);
        let all = (0..wide).flat_map(|c| (0..deep).map(move |r| self.heights[r * wide + c])).collect();
        SharedShape::heightfield(Array2::new(deep, wide, all), Vector::new(self.size[0], 1.0, self.size[2]))
    }

    /// Its triangles come square after square, each with the same number of them.
    pub fn mesh(&self) -> Mesh {
        let mut m = Mesh::default();
        let [wide, deep] = self.cells;
        for r in 0..=deep {
            for c in 0..=wide {
                let [x, a] = [self.corner(c.saturating_sub(1), r), self.corner((c + 1).min(wide), r)];
                let [z, b] = [self.corner(c, r.saturating_sub(1)), self.corner(c, (r + 1).min(deep))];
                let (dx, dz) = ((a[1] - x[1]) / (a[0] - x[0]), (b[1] - z[1]) / (b[2] - z[2]));
                let long = (1.0 + dx * dx + dz * dz).sqrt();
                m.vertices.push(Vertex::new(self.corner(c, r), [-dx / long, 1.0 / long, -dz / long], [1.0; 3]));
            }
        }
        let row = wide as u32 + 1;
        for (square_z, square_x) in (0..deep / SQUARE).flat_map(|z| (0..wide / SQUARE).map(move |x| (z, x))) {
            for (r, c) in (0..SQUARE).flat_map(|r| (0..SQUARE).map(move |c| (square_z * SQUARE + r, square_x * SQUARE + c))) {
                let a = r as u32 * row + c as u32;
                m.indices.extend([a, a + row, a + 1, a + 1, a + row, a + row + 1]);
            }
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
            let (shape, mesh) = (l.shape(), l.mesh());
            for i in 0..500 {
                let p = [chance(1, i, 0) - 0.5, chance(1, i, 1) - 0.5];
                let (x, z) = (p[0] * l.size[0], p[1] * l.size[2]);
                let hit = shape.cast_ray(&Pose::IDENTITY, &Ray::new(Vector::new(x, 1000.0, z), -Vector::Y), 2000.0, true);
                let (high, seen) = (l.at(x, z).unwrap(), 1000.0 - hit.unwrap());
                assert!((high - seen).abs() < 0.01, "{text} at {x} {z}: {high} and {seen}");
            }
            for v in &mesh.vertices {
                assert!((v.at[1] - l.at(v.at[0], v.at[2]).unwrap()).abs() < 1e-2);
            }
            let high = mesh.vertices.iter().map(|v| v.at[1]).fold(f32::MIN, f32::max);
            assert!(high <= l.size[1] / 2.0 + 1e-3 && l.walkable() > 0.8, "{text}: {high}, {}", l.walkable());
            assert_eq!(mesh.indices.len() % (SQUARE * SQUARE * 6), 0);
        }
        assert!(land("hills 64 12 64 3").at(33.0, 0.0).is_none());
    }

    #[test]
    fn level_places_are_level_and_stay_free() {
        let l = land("hills 200 30 200 5 20 -30 15");
        let middle = l.at(20.0, -30.0).unwrap();
        assert!((l.at(30.0, -38.0).unwrap() - middle).abs() < 0.01);
        assert!(!l.grows(25.0, -30.0) && (0..50).any(|i| l.grows(i as f32 * 1.7 - 80.0, 40.0)));
    }
}
