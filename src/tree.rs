//! Plants that grow from one word and a height, like `pine 8`: trunk and branches as round shapes, and leaves as flat cards with
//! sprigs painted on them. The sprigs are painted here too, when a game starts.

use crate::mesh::{Mesh, Vertex};
use rapier3d::glamx::{Vec2, Vec3, vec2, vec3};
use std::f32::consts::TAU;

/// Their numbers among the patterns, as in shader.wgsl: bark, and the first of the cards, one for each picture of leaves.
pub const BARK: f32 = 29.0;
pub const CARDS: f32 = 30.0;
const TWIG: usize = 0;
const BROAD: usize = 1;
const SMALL: usize = 2;
const FROND: usize = 3;
const BLOSSOM: usize = 4;
/// The ground of hills, which goes on at every side: grass and soil. Their last number says how dry a blade or how high a stone is.
const TURF: usize = 5;
const SOIL: usize = 6;
const PICTURES: usize = 7;

/// How wide the trunk of each plant is at its foot, as a part of its height.
pub const PLANTS: [(&str, f32); 8] = [
    ("pine", 0.022),
    ("oak", 0.045),
    ("birch", 0.02),
    ("palm", 0.022),
    ("bare", 0.035),
    ("bush", 0.35),
    ("fern", 0.1),
    ("flower", 0.1),
];

/// How wide what others touch of a plant is, from its middle. None: it is no plant.
pub fn trunk(name: &str, high: f32) -> Option<f32> {
    PLANTS.iter().find(|p| p.0 == name).map(|p| p.1 * high)
}

fn cos_sin(turn: f32) -> Vec2 {
    let (s, c) = libm::sincosf(turn);
    vec2(c, s)
}

struct Plant {
    wood: Mesh,
    leaves: Mesh,
    dice: u32,
    bark: [f32; 3],
}

impl Plant {
    /// The next number from 0 to 1. Always the same ones, so all plants of a kind are alike but for how they are turned.
    fn roll(&mut self) -> f32 {
        self.dice = self.dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.dice >> 8) as f32 / 16_777_216.0
    }

    /// Something like a branch, through places with a radius each.
    fn tube(&mut self, line: &[(Vec3, f32)], sides: usize) {
        let base = self.wood.vertices.len() as u32;
        let mut long = 0.0;
        for (i, (at, wide)) in line.iter().enumerate() {
            let way = (line[(i + 1).min(line.len() - 1)].0 - line[i.saturating_sub(1)].0).normalize_or(Vec3::Y);
            let side = way.cross(if way.x.abs() > 0.8 { Vec3::Z } else { Vec3::X }).normalize_or(Vec3::Z);
            let other = way.cross(side);
            long += if i > 0 { at.distance(line[i - 1].0) } else { 0.0 };
            for k in 0..=sides {
                let turn = k as f32 / sides as f32 * TAU;
                let out = cos_sin(turn);
                let normal = side * out.x + other * out.y;
                let [r, g, b] = self.bark;
                self.wood.vertices.push(Vertex {
                    at: (*at + normal * *wide).into(),
                    normal: normal.into(),
                    color: [r, g, b, 0.0],
                    skin: [-1.0, BARK, 0.95, at.y.max(0.0)],
                    uv: [turn * line[0].1, long],
                });
            }
        }
        let round = sides as u32 + 1;
        for i in 0..line.len() as u32 - 1 {
            for k in 0..sides as u32 {
                let a = base + i * round + k;
                self.wood.indices.extend([a, a + round, a + 1, a + 1, a + round, a + round + 1]);
            }
        }
    }

    /// A card along a line, which has so much to each side there. For each place on the line also which way it is lit from, and how
    /// bright it is. Its picture begins on the left of the line.
    fn card(&mut self, picture: usize, line: &[(Vec3, Vec3, Vec3, f32)], own: [f32; 4]) {
        let base = self.leaves.vertices.len() as u32;
        for (i, (at, side, normal, bright)) in line.iter().enumerate() {
            for edge in [-1.0, 1.0] {
                let at = *at + *side * edge;
                let [r, g, b, follows] = own;
                self.leaves.vertices.push(Vertex {
                    at: at.into(),
                    normal: (*normal + side.normalize_or_zero() * edge * 0.35).normalize_or(Vec3::Y).into(),
                    color: [r * bright, g * bright, b * bright, follows],
                    skin: [-1.0, CARDS + picture as f32, 0.6, at.y.max(0.0)],
                    uv: [i as f32 / (line.len() - 1) as f32, (edge + 1.0) / 2.0],
                });
            }
        }
        for a in (0..line.len() as u32 - 1).map(|i| base + i * 2) {
            self.leaves.indices.extend([a, a + 1, a + 2, a + 2, a + 1, a + 3]);
        }
    }

    /// A color near that of the thing.
    fn tint(&mut self) -> [f32; 4] {
        let (a, b) = (self.roll() - 0.5, self.roll() - 0.5);
        [1.0 + 0.3 * a + 0.25 * b, 1.0 + 0.25 * a, 1.0 + 0.3 * a - 0.2 * b, 1.0]
    }

    fn pine(&mut self, look: usize) {
        let sides = [9, 6, 4, 3][look];
        self.tube(&[(Vec3::ZERO, 0.022), (vec3(0.002, 0.3, 0.003), 0.015), (vec3(0.0, 0.97, 0.0), 0.002)], sides);
        let (whorls, each) = ([24, 15, 9, 6][look], [7, 6, 5, 4][look]);
        for w in 0..whorls {
            let t = (w as f32 + 0.15) / whorls as f32;
            let high = 0.1 + 0.86 * t;
            let turn = w as f32 * 2.4;
            for k in 0..each {
                let out = cos_sin(turn + (k as f32 + 0.5 * self.roll()) / each as f32 * TAU);
                let out = vec3(out.x, 0.0, out.y);
                let long = (0.215 * (1.0 - t) * (0.62 + 0.6 * self.roll()) + 0.022) * [1.0, 1.0, 1.05, 1.1][look];
                let start = Vec3::Y * (high + 0.02 * (self.roll() - 0.5));
                // The old branches at the bottom hang, and the young ones at the top still rise.
                let rise = -0.42 + 0.95 * t;
                let middle = start + out * long * 0.5 + Vec3::Y * long * (rise * 0.5 + 0.08);
                let end = start + out * long + Vec3::Y * long * rise;
                let wide = (long * 0.36).max(0.02) * [1.0, 1.15, 1.35, 1.7][look];
                let across = Vec3::Y.cross(out);
                let own = self.tint();
                let lit = (out + Vec3::Y * 0.55).normalize();
                let rolls: &[f32] = if look < 2 { &[0.55, -0.55] } else { &[0.3] };
                for roll in rolls {
                    let c = cos_sin(*roll + 0.3 * (self.roll() - 0.5));
                    let side = (across * c.x + Vec3::Y * c.y) * wide;
                    let low = 0.8 + 0.2 * t;
                    let all = [(start, side, lit, 0.3 * low), (middle, side, lit, 0.72 * low), (end, side * 0.8, lit, 1.1 * low)];
                    if look < 1 { self.card(TWIG, &all, own) } else { self.card(TWIG, &[all[0], all[2]], own) }
                }
            }
        }
        for k in 0..2 {
            let side = [Vec3::X, Vec3::Z][k] * 0.022;
            self.card(TWIG, &[(Vec3::Y * 0.9, side, Vec3::Y, 0.8), (Vec3::Y * 1.0, side * 0.6, Vec3::Y, 1.1)], [1.0; 4]);
        }
    }

    /// Crowns made of several balls of leaves, with a limb to each of them.
    fn crown(&mut self, look: usize, middle: Vec3, size: Vec3, balls: usize, picture: usize, stem: Option<(Vec3, f32)>) {
        let mut all: Vec<(Vec3, f32)> = vec![(middle + Vec3::Y * size.y * 0.1, 0.55)];
        for (way, _) in spread(balls) {
            let way = Vec3::from(way) * (0.5 + 0.3 * self.roll());
            all.push((middle + way * size, 0.3 + 0.2 * self.roll()));
        }
        if let Some((from, wide)) = stem {
            for (i, (to, _)) in all.clone().into_iter().enumerate().filter(|b| b.1.0.y > from.y && (look < 2 || b.0 < 4)) {
                let bend = from.lerp(to, 0.5) - Vec3::Y * 0.02 * (i % 3) as f32;
                self.tube(&[(from - Vec3::Y * wide, wide * 0.7), (bend, wide * 0.42), (to, wide * 0.12)], [6, 4, 3, 3][look]);
            }
        }
        let many = [34, 16, 7, 3][look];
        let half = [0.2, 0.28, 0.42, 0.6][look] * libm::cbrtf(size.x * size.y * size.z);
        for (n, (ball, wide)) in all.iter().enumerate() {
            for (way, _) in spread(many) {
                let way = Vec3::from(way);
                let at = *ball + way * size * *wide * (0.85 + 0.25 * self.roll());
                let inside = |(i, b): (usize, &(Vec3, f32))| i != n && ((at - b.0) / size).length() < b.1 * 0.72;
                if all.iter().enumerate().any(inside) {
                    continue;
                }
                let from_middle = (at - middle) / size;
                let lit = (way * 0.7 + from_middle * 0.7 + Vec3::Y * 0.25).normalize_or(Vec3::Y);
                // Inside of a crown it is dark, and below it too.
                let bright = (0.25 + 0.75 * ((from_middle.length() - 0.3) / 0.65).clamp(0.0, 1.0)) * (0.82 + 0.25 * lit.y);
                let own = self.tint();
                for _ in 0..if look == 0 { 2 } else { 1 } {
                    let facing = vec3(self.roll() - 0.5, self.roll() - 0.5, self.roll() - 0.5) * 1.7 + way;
                    let facing = facing.normalize_or(Vec3::Y);
                    let turn = cos_sin(self.roll() * TAU);
                    let a = facing.cross(if facing.y.abs() > 0.7 { Vec3::X } else { Vec3::Y }).normalize();
                    let b = facing.cross(a);
                    let half = half * (0.8 + 0.4 * self.roll());
                    let (along, side) = ((a * turn.x + b * turn.y) * half, (b * turn.x - a * turn.y) * half);
                    self.card(picture, &[(at - along, side, lit, bright), (at + along, side, lit, bright)], own);
                }
            }
        }
    }

    /// Long leaves that come out of one place and bend down. `rise`: how steeply they begin.
    fn fronds(
        &mut self,
        look: usize,
        from: Vec3,
        many: [usize; 4],
        [long, wide]: [f32; 2],
        rise: [f32; 2],
        green: Option<[f32; 4]>,
    ) {
        let pieces = [6, 4, 2, 2][look];
        let many = many[look];
        for k in 0..many {
            let out = cos_sin((k as f32 + 0.6 * self.roll()) * TAU * 0.381_966);
            let out = vec3(out.x, 0.0, out.y);
            let up = rise[0] + (rise[1] - rise[0]) * (k as f32 + 0.5) / many as f32;
            let long = long * (0.75 + 0.4 * self.roll());
            let own = green.unwrap_or_else(|| self.tint());
            let across = Vec3::Y.cross(out) * wide * [1.0, 1.1, 1.3, 1.6][look];
            let line: Vec<_> = (0..=pieces)
                .map(|i| {
                    let t = i as f32 / pieces as f32;
                    let at = from + out * long * t * (1.0 - 0.18 * t) + Vec3::Y * long * (up * t - (0.45 + 0.5 * up) * t * t);
                    (at, across, (out * 0.4 + Vec3::Y).normalize(), 0.45 + 0.6 * t)
                })
                .collect();
            self.card(FROND, &line, own);
        }
    }
}

/// So many ways that go evenly to all sides, and their numbers.
fn spread(many: usize) -> impl Iterator<Item = ([f32; 3], usize)> {
    (0..many).map(move |i| {
        let up = 1.0 - (i as f32 + 0.5) * 2.0 / many as f32;
        let (c, across) = (cos_sin(i as f32 * 2.399_963), (1.0 - up * up).max(0.0).sqrt());
        ([c.x * across, up, c.y * across], i)
    })
}

/// A plant this high, around its middle. `look`: 0 near the eye, up to 3 far away, where it has the fewest corners.
pub fn grown(name: &str, high: f32, look: usize) -> Option<Mesh> {
    let bark = |color: u32| crate::world::linear(color);
    let mut p = Plant { wood: Mesh::default(), leaves: Mesh::default(), dice: 7, bark: bark(0x5a4231) };
    let sides = [10, 7, 5, 3][look];
    match name {
        "pine" => p.pine(look),
        "oak" => {
            p.bark = bark(0x5f5142);
            p.tube(&[(Vec3::ZERO, 0.05), (vec3(0.004, 0.06, 0.0), 0.034), (vec3(0.012, 0.36, 0.006), 0.026)], sides);
            p.crown(look, vec3(0.0, 0.64, 0.0), vec3(0.4, 0.34, 0.4), 11, BROAD, Some((vec3(0.01, 0.34, 0.005), 0.026)));
        }
        "birch" => {
            p.bark = bark(0xd9d5c9);
            p.tube(&[(Vec3::ZERO, 0.02), (vec3(0.012, 0.4, 0.004), 0.014), (vec3(0.0, 0.9, 0.0), 0.003)], sides);
            p.crown(look, vec3(0.0, 0.63, 0.0), vec3(0.2, 0.36, 0.2), 10, SMALL, Some((vec3(0.01, 0.36, 0.003), 0.009)));
        }
        "bush" => p.crown(look, vec3(0.0, 0.42, 0.0), vec3(0.62, 0.52, 0.62), 7, SMALL, None),
        "palm" => {
            p.bark = bark(0x8a7357);
            let line = [
                (Vec3::ZERO, 0.026),
                (vec3(0.03, 0.25, 0.0), 0.017),
                (vec3(0.04, 0.55, 0.0), 0.014),
                (vec3(0.02, 0.86, 0.0), 0.013),
            ];
            p.tube(&line, sides);
            p.fronds(look, vec3(0.02, 0.86, 0.0), [22, 15, 10, 7], [0.42, 0.075], [0.75, -0.25], None);
        }
        "fern" => p.fronds(look, Vec3::ZERO, [15, 10, 7, 5], [1.35, 0.2], [1.9, 0.5], None),
        "flower" => {
            let green = [0.1, 0.19, 0.045, 0.0];
            p.fronds(look, Vec3::ZERO, [8, 6, 3, 2], [0.5, 0.07], [1.6, 0.5], Some(green));
            p.bark = bark(0x58803a);
            for k in 0..[6, 4, 3, 2][look] {
                let out = cos_sin(k as f32 * 2.4) * if k == 0 { 0.0 } else { 0.14 + 0.16 * p.roll() };
                let top = vec3(out.x, if k == 0 { 0.97 } else { 0.6 + 0.3 * p.roll() }, out.y);
                p.tube(&[(vec3(out.x, 0.0, out.y) * 0.2, 0.009), (top, 0.006)], 3);
                let facing = (vec3(out.x, 0.35, out.y) + 0.2 * vec3(p.roll() - 0.5, 0.0, p.roll() - 0.5)).normalize();
                let a = facing.cross(Vec3::X).normalize_or(Vec3::Z) * 0.15;
                let (b, own) = (facing.cross(a), p.tint());
                p.card(BLOSSOM, &[(top - a, b, facing, 1.1), (top + a, b, facing, 1.1)], own);
            }
        }
        "bare" => {
            p.bark = bark(0x6b6157);
            p.tube(
                &[
                    (Vec3::ZERO, 0.04),
                    (vec3(0.01, 0.1, 0.0), 0.028),
                    (vec3(-0.01, 0.5, 0.01), 0.016),
                    (vec3(0.02, 1.0, 0.0), 0.002),
                ],
                sides,
            );
            for k in 0..[13, 9, 7, 5][look] {
                let out = cos_sin(k as f32 * 2.4);
                let (out, from) = (vec3(out.x, 0.0, out.y), 0.28 + 0.05 * k as f32 * if look < 2 { 1.0 } else { 1.5 });
                let long = 0.34 * (1.15 - from) + 0.04;
                let start = Vec3::Y * from;
                let middle = start + out * long * 0.55 + Vec3::Y * long * 0.3;
                let end = start + out * long + Vec3::Y * long * (0.75 + 0.3 * p.roll());
                p.tube(&[(start, 0.011), (middle, 0.007), (end, 0.001)], [5, 4, 3, 3][look]);
                for part in 0..[5, 3, 0, 0][look] {
                    let t = 0.3 + 0.14 * part as f32;
                    let base = if t < 0.55 { start.lerp(middle, t / 0.55) } else { middle.lerp(end, (t - 0.55) / 0.45) };
                    let side = Vec3::Y.cross(out) * if part % 2 == 0 { 1.0 } else { -1.0 };
                    let tip = base + (side * 0.6 + out * 0.5 + Vec3::Y * (0.3 + 0.5 * p.roll())) * long * 0.42;
                    p.tube(&[(base, 0.004), (tip, 0.0008)], 3);
                }
            }
        }
        _ => return None,
    }
    // Exactly as high as it says, from its foot to its top, and seen from its middle.
    let base = p.wood.vertices.len() as u32;
    let mut all = p.wood;
    all.vertices.extend(p.leaves.vertices);
    all.indices.extend(p.leaves.indices.iter().map(|i| i + base));
    let top = all.vertices.iter().map(|v| v.at[1]).fold(0.0, f32::max);
    for v in &mut all.vertices {
        v.at = [v.at[0] * high, (v.at[1].max(0.0) / top - 0.5) * high, v.at[2] * high];
        (v.skin[3], v.uv) = (v.skin[3] * high, if v.skin[1] == BARK { v.uv.map(|n| n * high) } else { v.uv });
    }
    Some(all)
}

/// How wide each picture of leaves is.
pub const SIDE: usize = 256;

/// One pixel: how bright, which way it faces, and how much of it there is.
type Spot = [f32; 4];

/// A leaf from one place to another. `shape`: how wide it is at its widest, and where that is.
fn leaf(all: &mut [Spot], from: Vec2, to: Vec2, wide: f32, widest: f32, bright: f32) {
    blade(all, from, to, [wide, widest, bright, 1.0]);
}

/// The same with its last number, which is 1 for leaves. What leaves the picture comes in again on the other side.
fn blade(all: &mut [Spot], from: Vec2, to: Vec2, [wide, widest, bright, last]: [f32; 4]) {
    let (side, way) = (SIDE as f32, to - from);
    let long = way.length().max(1e-5);
    let way = way / long;
    let across = vec2(-way.y, way.x);
    let [low, high] = [from.min(to) - wide, from.max(to) + wide].map(|p| (p * side).floor());
    for y in low.y as i32..=high.y as i32 {
        for x in low.x as i32..=high.x as i32 {
            let p = (vec2(x as f32, y as f32) + 0.5) / side - from;
            let (s, d) = (p.dot(way) / long, p.dot(across));
            if !(0.0..=1.0).contains(&s) {
                continue;
            }
            // Two bows that meet where it is widest.
            let t = if s < widest { s / widest } else { (1.0 - s) / (1.0 - widest) };
            let edge = wide * (t * (2.0 - t)).sqrt();
            let there = ((edge - d.abs()) * side + 0.5).clamp(0.0, 1.0);
            if there <= 0.0 {
                continue;
            }
            let part = d / edge.max(1e-4);
            let vein = 1.0 + 0.2 * (1.0 - d.abs() * side / 1.6).max(0.0);
            let lit = bright * (0.72 + 0.34 * s) * vein * (1.0 - 0.16 * part.max(0.0));
            let bend = across * part * 0.45 + way * (s - 0.4) * 0.3;
            let [x, y] = [x, y].map(|n| n.rem_euclid(SIDE as i32) as usize);
            let old = &mut all[y * SIDE + x];
            let new = [lit, bend.x, bend.y, last];
            *old = std::array::from_fn(|k| old[k] + (new[k] - old[k]) * there);
        }
    }
}

/// The pictures of all kinds of leaves, first at full size and then each half as large: how bright (half is as it is), which way it
/// faces to the right and down, and how much hides what is behind.
pub fn pictures() -> Vec<u8> {
    let mut dice = 99_u32;
    let mut roll = move || {
        dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (dice >> 8) as f32 / 16_777_216.0
    };
    let mut all: Vec<Vec<Spot>> = vec![vec![[0.3, 0.0, 0.0, 0.0]; SIDE * SIDE]; PICTURES];
    // A twig with smaller ones on both sides, and needles on all of them, the shaded ones first.
    for layer in [0.6, 1.0] {
        for k in 0..10 {
            let at = (k as f32 + roll() * 0.8) / 10.0;
            for side in [-1.0, 1.0] {
                let long = (0.5 * (1.0 - at).powf(0.7) * (0.35 + 2.6 * at).min(1.0) + 0.05) * (0.62 + 0.45 * roll());
                let from = vec2(at * 0.93, 0.5);
                let way = vec2(0.62 + 0.2 * roll(), side * 0.75).normalize();
                let to = (from + way * long).clamp(Vec2::splat(0.03), Vec2::splat(0.97));
                leaf(&mut all[TWIG], from, to, 0.0035, 0.1, 0.35 * layer);
                let many = (from.distance(to) * 62.0) as usize;
                for n in 0..many {
                    let t = (n as f32 + roll()) / many as f32;
                    for turn in [-1.0, 1.0] {
                        let out = Vec2::from_angle(turn * (0.6 + 0.35 * roll())).rotate(way);
                        let root = from.lerp(to, t);
                        let long = 0.058 * (1.1 - 0.5 * t) * (0.7 + 0.5 * roll());
                        leaf(&mut all[TWIG], root, root + out * long, 0.0036, 0.35, (0.34 + 0.2 * roll() + 0.1 * t) * layer);
                    }
                }
            }
        }
    }
    leaf(&mut all[TWIG], vec2(0.0, 0.5), vec2(0.97, 0.5), 0.007, 0.1, 0.3);
    // Sprigs: leaves around a middle, those at the back first and in the shade.
    for (picture, many, long, wide) in [(BROAD, 105, 0.15, 0.04), (SMALL, 210, 0.095, 0.026)] {
        for n in 0..many {
            let front = n as f32 / many as f32;
            // Five twigs, and more leaves at their ends than at the middle.
            let out = Vec2::from_angle(((roll() * 5.0).floor() + 0.55 * roll()) / 5.0 * TAU);
            let far = 0.37 * roll().sqrt();
            let from = Vec2::splat(0.5) + out * far;
            let way = Vec2::from_angle((roll() - 0.5) * 3.6).rotate(out);
            let long = (long * (0.7 + 0.45 * roll())).min(0.49 - far).max(0.05);
            leaf(
                &mut all[picture],
                from,
                from + way * long,
                wide * (0.75 + 0.35 * roll()),
                0.42,
                0.24 + 0.3 * front + 0.16 * roll(),
            );
        }
    }
    // A long leaf with many narrow ones on both sides.
    for k in 0..30 {
        let at = 0.05 + 0.92 * k as f32 / 30.0;
        for side in [-1.0, 1.0] {
            let long = 0.47 * (1.0 - at).powf(0.55) * (0.35 + 2.5 * at).min(1.0) + 0.015;
            let from = vec2(at, 0.5);
            let to = from + vec2(0.45, side).normalize() * long * (0.92 + 0.12 * roll());
            leaf(&mut all[FROND], from, to.clamp(Vec2::splat(0.01), Vec2::splat(0.99)), 0.0095, 0.25, 0.4 + 0.16 * roll());
        }
    }
    leaf(&mut all[FROND], vec2(0.0, 0.5), vec2(0.985, 0.5), 0.01, 0.1, 0.38);
    // Two rounds of petals, and a dark middle.
    for (round, long) in [(0.0, 0.47), (0.5, 0.36)] {
        for k in 0..9 {
            let way = Vec2::from_angle((k as f32 + round + 0.15 * roll()) / 9.0 * TAU);
            leaf(
                &mut all[BLOSSOM],
                Vec2::splat(0.5) + way * 0.03,
                Vec2::splat(0.5) + way * long,
                0.085,
                0.65,
                0.42 + 0.14 * round + 0.1 * roll(),
            );
        }
    }
    for _ in 0..40 {
        let at = Vec2::splat(0.5) + Vec2::from_angle(roll() * TAU) * 0.075 * roll();
        leaf(&mut all[BLOSSOM], at, at + vec2(0.0, 0.035), 0.014, 0.5, 0.12 + 0.14 * roll());
    }
    // Blades lie over each other, those on top in the light, and some are old.
    all[TURF].fill([0.16, 0.0, 0.0, 0.3]);
    for n in 0..2600 {
        let (top, old) = (n as f32 / 2600.0, if roll() > 0.86 { 0.6 + 0.4 * roll() } else { 0.2 * roll() });
        let from = vec2(roll(), roll());
        let to = from + Vec2::from_angle(roll() * TAU) * (0.05 + 0.08 * roll());
        blade(&mut all[TURF], from, to, [0.0036 + 0.0024 * roll(), 0.3, 0.2 + 0.3 * top + 0.16 * roll(), old]);
    }
    for _ in 0..26 {
        let middle = vec2(roll(), roll());
        for _ in 0..7 {
            let (at, turn, bright) = (middle + 0.06 * (vec2(roll(), roll()) - 0.5), roll() * TAU, 0.42 + 0.16 * roll());
            for k in 0..3 {
                let out = Vec2::from_angle(turn + k as f32 * TAU / 3.0);
                blade(&mut all[TURF], at, at + out * 0.019, [0.0085, 0.62, bright, 0.0]);
            }
        }
    }
    all[SOIL].fill([0.4, 0.0, 0.0, 0.0]);
    for n in 0..2400 {
        // Crumbs first, and then a few stones.
        let size = if n < 2250 { 0.006 + 0.014 * roll() } else { 0.012 + 0.05 * roll() * roll() };
        let (at, way) = (vec2(roll(), roll()), Vec2::from_angle(roll() * TAU) * size);
        let high = if n < 2250 { 0.0 } else { 0.5 + 0.5 * roll() };
        blade(&mut all[SOIL], at - way, at + way, [size * (0.6 + 0.35 * roll()), 0.5, 0.3 + 0.3 * roll(), high]);
    }
    for p in &mut all[TURF..] {
        // On the whole as bright as what they lie on.
        let mean = p.iter().map(|s| s[0]).sum::<f32>() / p.len() as f32;
        p.iter_mut().for_each(|s| s[0] *= 0.5 / mean);
    }
    let whole: Vec<f32> = all.iter().map(|p| p.iter().filter(|s| s[3] > 0.5).count() as f32 / p.len() as f32).collect();
    let (mut bytes, mut side) = (Vec::new(), SIDE);
    loop {
        for (k, (p, whole)) in all.iter().zip(&whole).enumerate() {
            // Far away as much of it is there as near, or trees would get thinner.
            let mut order: Vec<f32> = p.iter().map(|s| s[3]).collect();
            order.sort_by(f32::total_cmp);
            let middle = order[((1.0 - whole) * order.len() as f32) as usize % order.len()].clamp(0.05, 1.0);
            let scale = if side == SIDE || k >= TURF { 1.0 } else { 0.5 / middle };
            let byte = |n: f32| (n.clamp(0.0, 1.0) * 255.0).round() as u8;
            bytes.extend(p.iter().flat_map(|s| [byte(s[0]), byte(s[1] * 0.5 + 0.5), byte(s[2] * 0.5 + 0.5), byte(s[3] * scale)]));
        }
        if side == 1 {
            return bytes;
        }
        for (k, p) in all.iter_mut().enumerate() {
            let four = |x: usize, y: usize| [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(a, b)| p[(y * 2 + b) * side + x * 2 + a]);
            let one = |i: usize| {
                let four = four(i % (side / 2), i / (side / 2));
                if k >= TURF {
                    return std::array::from_fn(|i| four.iter().map(|s| s[i]).sum::<f32>() / 4.0);
                }
                // What is not there says nothing about the color.
                let there = four.iter().map(|s| s[3] + 0.001).sum::<f32>();
                let mean = |k: usize| four.iter().map(|s| s[k] * (s[3] + 0.001)).sum::<f32>() / there;
                [mean(0), mean(1), mean(2), there / 4.0 - 0.001]
            };
            *p = (0..side * side / 4).map(one).collect();
        }
        side /= 2;
    }
}

/// How many pictures there are.
pub const MANY: usize = PICTURES;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plants_are_as_high_as_they_say_and_simpler_far_away() {
        for (name, _) in PLANTS {
            let mut last = usize::MAX;
            for look in 0..4 {
                let m = grown(name, 6.0, look).unwrap();
                let (low, high) = m.vertices.iter().fold((9.0_f32, -9.0_f32), |(a, b), v| (a.min(v.at[1]), b.max(v.at[1])));
                assert!((low + 3.0).abs() < 1e-3 && (high - 3.0).abs() < 1e-3, "{name} {look}: {low} to {high}");
                println!("{name} {look}: {} triangles", m.indices.len() / 3);
                assert!(m.indices.len() < last && m.indices.len() <= 3000 * 3, "{name} {look}: {}", m.indices.len() / 3);
                assert!(m.vertices.iter().all(|v| v.at.iter().chain(&v.normal).all(|n| n.is_finite())));
                last = m.indices.len();
            }
        }
        assert!(grown("box", 1.0, 0).is_none());
    }

    #[test]
    fn leaves_hide_as_much_far_away_as_near() {
        let all = pictures();
        if let Some(to) = std::env::var_os("LEAVES") {
            std::fs::write(to, &all).unwrap();
        }
        let hidden = |from: usize, side: usize| {
            let p = &all[from..][..side * side * 4];
            p.chunks(4).filter(|p| p[3] > 127).count() as f32 / (side * side) as f32
        };
        let smaller = (0..3).map(|l| (SIDE >> l).pow(2) * 4 * PICTURES).sum::<usize>();
        for k in 0..TURF {
            let (near, far) = (hidden(k * SIDE * SIDE * 4, SIDE), hidden(smaller + k * 32 * 32 * 4, 32));
            println!("picture {k}: {near:.2} and {far:.2}");
            assert!(near > 0.2 && near < 0.85 && (near - far).abs() < 0.06, "{k}: {near} {far}");
        }
    }
}
