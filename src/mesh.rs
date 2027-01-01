//! Shapes written as text: `box 1 2 1`, `sphere .5`, `capsule .4 1.8`.
//! Y is up, shapes are centred on the origin, and triangles face outward.

use crate::land;
use crate::world::unknown;
use rapier3d::math::{Pose, Vector};
use std::f32::consts::{PI, TAU};

/// Each system has its own sine, and these corners are touched in games that two computers play together.
fn sin_cos(turn: f32) -> (f32, f32) {
    libm::sincosf(turn)
}

/// Sides of a round shape, and of one that is far away.
const SEGMENTS: usize = 24;
const FEW: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Vertex {
    pub at: [f32; 3],
    pub normal: [f32; 3],
    /// The last number is `FOLLOWS` when this multiplies the color of the thing, and `RING` more on a ring.
    pub color: [f32; 4],
    /// Glow (below 0 for that of the thing), pattern, rough and metal.
    pub skin: [f32; 4],
    /// The place in the picture of a model.
    pub uv: [f32; 2],
}

pub const FOLLOWS: f32 = 1.0;
/// Rings can end early, to show how far something has come.
const RING: f32 = 2.0;
/// The edges of a box catch the light as if they were a little round, and `uv` says where they are.
const BOX: f32 = 4.0;
const PLAIN: [f32; 4] = [1.0, 1.0, 1.0, FOLLOWS];
/// In `uv`, where nothing else has one: a crown of this shape has needles.
const NEEDLES: f32 = 2.0;
const NO_SKIN: [f32; 4] = [-1.0, 0.0, 1.0, 0.0];

impl Vertex {
    pub fn new(at: [f32; 3], normal: [f32; 3], [r, g, b]: [f32; 3]) -> Self {
        Self { at, normal, color: [r, g, b, FOLLOWS], skin: NO_SKIN, uv: [0.0; 2] }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl Mesh {
    pub fn skin(mut self, skin: [f32; 4]) -> Self {
        self.vertices.iter_mut().for_each(|v| v.skin = skin);
        self
    }

    /// Adds another mesh, moved by `pose`. With a color it keeps that color, whatever the thing's color is.
    pub fn add(&mut self, other: &Self, pose: &Pose, color: Option<[f32; 3]>) {
        let base = self.vertices.len() as u32;
        self.vertices.extend(other.vertices.iter().map(|v| {
            let at = pose.rotation * Vector::from(v.at) + pose.translation;
            let mut new = Vertex { at: at.into(), normal: (pose.rotation * Vector::from(v.normal)).into(), ..*v };
            if let Some([r, g, b]) = color {
                new.color = [r, g, b, v.color[3] - FOLLOWS];
            }
            new
        }));
        self.indices.extend(other.indices.iter().map(|i| i + base));
    }
}

/// Every shape with the sizes it takes, in order.
pub const SHAPES: [(&str, &[&str]); 15] = [
    ("box", &["width", "height", "depth"]),
    ("sphere", &["radius"]),
    ("capsule", &["radius", "height"]),
    ("cylinder", &["radius", "height"]),
    ("cone", &["radius", "height"]),
    ("wedge", &["width", "height", "depth"]),
    ("plane", &["width", "depth"]),
    ("cloth", &["width", "height"]),
    ("sheet", &["width", "depth"]),
    ("roof", &["width", "height", "depth"]),
    ("dome", &["radius"]),
    ("ring", &["radius", "width"]),
    ("rock", &["width", "height", "depth"]),
    ("prism", &["sides", "radius", "height"]),
    ("hills", &["width", "height", "depth", "seed"]),
];

/// Small things fall through shapes that are 1,000 wide, because the physics engine counts in 32-bit numbers.
const LARGEST: f32 = 500.0;

/// Splits a shape's text into its name and sizes, or says how to write it.
pub fn parse(text: &str) -> Result<(&'static str, Vec<f32>), String> {
    let mut words = text.split_whitespace();
    let name = words.next().ok_or("a shape is empty, try \"box 1 1 1\"")?;
    let Some((name, sizes)) = SHAPES.iter().find(|(n, _)| *n == name) else {
        return Err(unknown("shape", name, SHAPES.iter().map(|s| s.0)));
    };
    if *name == "hills" {
        return land::parse(text).map(|n| (*name, n));
    }
    let given: Vec<Option<f32>> = words.map(|w| w.parse().ok().filter(|v| (0.001..=LARGEST).contains(v))).collect();
    match given.iter().copied().collect::<Option<Vec<f32>>>() {
        Some(n) if *name == "capsule" && n.len() == 2 && n[1] < n[0] * 2.0 => {
            Err(format!("\"{text}\": a capsule's height must be at least twice its radius"))
        }
        Some(n) if *name == "ring" && n.len() == 2 && n[1] > n[0] * 2.0 => {
            Err(format!("\"{text}\": a ring's width can be at most twice its radius"))
        }
        Some(n) if *name == "prism" && n.len() == 3 && (n[0].fract() != 0.0 || !(3.0..=24.0).contains(&n[0])) => {
            Err(format!("\"{text}\": a prism has 3 to 24 sides, and they come first: \"prism 6 1 .5\""))
        }
        Some(n) if n.len() == sizes.len() => Ok((name, n)),
        _ => {
            let example = if *name == "prism" { "6 1 .5".into() } else { ["1", "2", "1"][..sizes.len()].join(" ") };
            Err(format!(
                "\"{text}\": {name} takes {}, each from 0.001 to {LARGEST}, with spaces between: \"{name} {example}\"",
                sizes.join(", ")
            ))
        }
    }
}

/// How many sprigs a kind with leaves gets, whatever its size.
const SPRIGS: f32 = 220.0;

/// Small sprigs of leaves all over the crown of something, or None if it has no leaves. All four corners of a sprig are at its
/// middle: the shader moves them apart, so that it always faces the eye. Their normal is that of the crown, as long as half a
/// sprig, and `uv` says which corner it is, times a number of its own from 1 to 2, or 3 to 4 for needles. Only for drawing.
pub fn leafy(mesh: &Mesh, leaves: f32) -> Option<Mesh> {
    let mut new = Mesh::default();
    let corner = |i: u32| &mesh.vertices[i as usize];
    let crown = mesh.indices.chunks(3).map(|t| [0, 1, 2].map(|k| corner(t[k]))).filter(|t| t[0].skin[1] == leaves);
    let all: Vec<([&Vertex; 3], f32)> = crown
        .map(|t| {
            let c = cross(sub(t[1].at, t[0].at), sub(t[2].at, t[0].at));
            (t, (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt() / 2.0)
        })
        .collect();
    let area: f32 = all.iter().map(|t| t.1).sum();
    if area <= 0.0 {
        return None;
    }
    let half = (area / SPRIGS / 1.6).sqrt().clamp(0.14, 0.6);
    let each = half * half * 1.6;
    let dice = |n: u32| (crate::sim::hash(&n.to_le_bytes()) >> 24 & 0xffff) as f32 / 65536.0;
    // As many on each triangle as its area says, and what is left over counts for the next one.
    let (mut left, mut n) = (0.5, 0);
    for (t, area) in all {
        left += area / each;
        while left >= 1.0 && n < SPRIGS as u32 * 2 {
            (left, n) = (left - 1.0, n + 1);
            let (a, b) = (dice(n * 4), dice(n * 4 + 1));
            let (a, b) = if a + b > 1.0 { (1.0 - a, 1.0 - b) } else { (a, b) };
            let mix = |f: fn(&Vertex) -> [f32; 3]| {
                [0, 1, 2].map(|k| f(t[0])[k] + (f(t[1])[k] - f(t[0])[k]) * a + (f(t[2])[k] - f(t[0])[k]) * b)
            };
            let (at, normal) = (mix(|v| v.at), unit(mix(|v| v.normal)));
            let (own, base) =
                (1.0 + dice(n * 4 + 2) * 0.99 + if t[0].uv == [0.0, NEEDLES] { NEEDLES } else { 0.0 }, new.vertices.len() as u32);
            let sprig = |x: f32, y: f32| Vertex {
                at: [0, 1, 2].map(|k| at[k] - normal[k] * half * 0.2),
                normal: normal.map(|k| k * half),
                uv: [x * own, y * own],
                color: [t[0].color[0], t[0].color[1], t[0].color[2], t[0].color[3] % BOX],
                ..*t[0]
            };
            new.vertices.extend([sprig(-1.0, -1.0), sprig(1.0, -1.0), sprig(1.0, 1.0), sprig(-1.0, 1.0)]);
            new.indices.extend([0, 1, 2, 0, 2, 3].map(|i| i + base));
        }
    }
    Some(new)
}

pub fn shape(text: &str) -> Result<Mesh, String> {
    round(text, SEGMENTS)
}

/// The same with fewer corners, for what is far away.
pub fn rough(text: &str) -> Result<Mesh, String> {
    round(text, FEW)
}

fn round(text: &str, sides: usize) -> Result<Mesh, String> {
    let (name, n) = parse(text)?;
    Ok(match name {
        "box" => {
            let mut m = hull(
                &cuboid(n[0], n[1], n[2]),
                &[&[0, 1, 2, 3], &[7, 6, 5, 4], &[4, 5, 1, 0], &[3, 2, 6, 7], &[1, 5, 6, 2], &[4, 0, 3, 7]],
            );
            // How far each corner is from the middle of its side, to the right and up.
            for (i, side) in m.vertices.chunks_mut(4).enumerate() {
                let [x, y] = [[0, 1], [0, 1], [0, 2], [0, 2], [2, 1], [2, 1]][i].map(|k| n[k] / 2.0);
                for (v, [a, b]) in side.iter_mut().zip([[-x, -y], [x, -y], [x, y], [-x, y]]) {
                    (v.uv, v.color[3]) = ([a, b], FOLLOWS + BOX);
                }
            }
            m
        }
        // A box whose top front edge is pushed down to the floor: a ramp that rises toward -z.
        "wedge" => {
            let c = cuboid(n[0], n[1], n[2]);
            hull(&[c[0], c[1], c[4], c[5], c[6], c[7]], &[&[0, 1, 4, 5], &[5, 4, 3, 2], &[2, 3, 1, 0], &[1, 3, 4], &[2, 0, 5]])
        }
        "plane" => {
            let (x, z) = (n[0] / 2.0, n[1] / 2.0);
            hull(&[[-x, 0.0, z], [x, 0.0, z], [x, 0.0, -z], [-x, 0.0, -z]], &[&[0, 1, 2, 3]])
        }
        // Both are seen from both sides. Cloth stands up, and a sheet lies.
        "cloth" | "sheet" => {
            let (x, y) = (n[0] / 2.0, n[1] / 2.0);
            let at = |x, y| if name == "cloth" { [x, y, 0.0] } else { [x, 0.0, -y] };
            hull(&[at(-x, -y), at(x, -y), at(x, y), at(-x, y)], &[&[0, 1, 2, 3], &[3, 2, 1, 0]])
        }
        // Its ridge goes from left to right.
        "roof" => {
            let (x, y, z) = (n[0] / 2.0, n[1] / 2.0, n[2] / 2.0);
            let c = [[-x, -y, z], [x, -y, z], [x, -y, -z], [-x, -y, -z], [-x, y, 0.0], [x, y, 0.0]];
            hull(&c, &[&[0, 1, 5, 4], &[2, 3, 4, 5], &[3, 0, 4], &[1, 2, 5], &[3, 2, 1, 0]])
        }
        "dome" => {
            let low = -n[0] / 2.0;
            let mut p = arc(sides, n[0], low, 0.0, PI / 2.0);
            p.extend([[n[0], low, 0.0, -1.0], [0.0, low, 0.0, -1.0]]);
            lathe(sides, &p)
        }
        "ring" => ring(n[0], n[1], sides),
        "rock" => rock([n[0], n[1], n[2]]),
        "hills" => land::patch(),
        "prism" => prism(n[0] as usize, n[1], n[2]),
        "sphere" => lathe(sides, &arc(sides, n[0], 0.0, 0.0, PI)),
        "cylinder" => {
            let (r, h) = (n[0], n[1] / 2.0);
            lathe(
                sides,
                &[
                    [0.0, h, 0.0, 1.0],
                    [r, h, 0.0, 1.0],
                    [r, h, 1.0, 0.0],
                    [r, -h, 1.0, 0.0],
                    [r, -h, 0.0, -1.0],
                    [0.0, -h, 0.0, -1.0],
                ],
            )
        }
        "cone" => {
            let (r, h) = (n[0], n[1] / 2.0);
            let slope = r.hypot(n[1]);
            let (nr, ny) = (n[1] / slope, r / slope);
            let mut m = lathe(sides, &[[0.0, h, nr, ny], [r, -h, nr, ny], [r, -h, 0.0, -1.0], [0.0, -h, 0.0, -1.0]]);
            m.vertices.iter_mut().for_each(|v| v.uv[1] = NEEDLES);
            m
        }
        _ => {
            let (r, straight) = (n[0], n[1] / 2.0 - n[0]);
            let mut p = arc(sides, r, straight, 0.0, PI / 2.0);
            p.extend(arc(sides, r, -straight, PI / 2.0, PI));
            lathe(sides, &p)
        }
    })
}

/// Corners 0-3 are the front (+z) face and 4-7 the back, both from bottom left, seen from the front.
fn cuboid(w: f32, h: f32, d: f32) -> [[f32; 3]; 8] {
    let (x, y, z) = (w / 2.0, h / 2.0, d / 2.0);
    [[-x, -y, z], [x, -y, z], [x, y, z], [-x, y, z], [-x, -y, -z], [x, -y, -z], [x, y, -z], [-x, y, -z]]
}

/// Flat faces, each listed counter-clockwise as seen from outside.
fn hull(corners: &[[f32; 3]], faces: &[&[usize]]) -> Mesh {
    let mut m = Mesh::default();
    for face in faces {
        let base = m.vertices.len() as u32;
        let normal = unit(cross(sub(corners[face[1]], corners[face[0]]), sub(corners[face[2]], corners[face[0]])));
        m.vertices.extend(face.iter().map(|&i| Vertex { at: corners[i], normal, color: PLAIN, skin: NO_SKIN, uv: [0.0; 2] }));
        for i in 1..face.len() as u32 - 1 {
            m.indices.extend([base, base + i, base + i + 1]);
        }
    }
    m
}

/// Rings of corners, listed from the bottom up, closed by a point or a flat face at both ends.
fn stack(rings: &[Vec<[f32; 3]>], flat: bool) -> Mesh {
    let sides = rings[0].len();
    let corners = rings.concat();
    let mut faces: Vec<Vec<usize>> = vec![(0..sides).rev().collect()];
    for (low, s) in (0..rings.len() - 1).flat_map(|r| (0..sides).map(move |s| (r * sides, s))) {
        let next = (s + 1) % sides;
        let [a, b, c, d] = [low + s, low + next, low + sides + next, low + sides + s];
        faces.extend(if flat { vec![vec![a, b, c, d]] } else { vec![vec![a, b, c], vec![a, c, d]] });
    }
    faces.push((corners.len() - sides..corners.len()).collect());
    hull(&corners, &faces.iter().map(Vec::as_slice).collect::<Vec<_>>())
}

/// Flat sides, and a narrow slanted edge at the top that catches the light. A corner points at the viewer.
fn prism(sides: usize, radius: f32, height: f32) -> Mesh {
    let edge = (radius.min(height) * 0.12).min(0.06);
    let around = |r: f32, y: f32| {
        let corner = |s| sin_cos(s as f32 / sides as f32 * TAU);
        (0..sides).map(corner).map(|(sin, cos)| [r * sin, y, r * cos]).collect()
    };
    let top = height / 2.0;
    stack(&[around(radius, -top), around(radius, top - edge), around(radius - edge, top)], true)
}

/// A stone with flat faces, as large as its box. Other sizes give another stone, and the same sizes always the same one.
fn rock(size: [f32; 3]) -> Mesh {
    const SIDES: u32 = 8;
    let by = |i: u32| {
        let bytes: Vec<u8> = i.to_le_bytes().into_iter().chain(size.iter().flat_map(|n| n.to_le_bytes())).collect();
        (crate::sim::hash(&bytes) >> 24 & 0xffff) as f32 / 65535.0
    };
    // The top leans to one side.
    let lean = [by(900) - 0.5, by(901) - 0.5];
    // How high each ring is, how wide, and how uneven.
    let rings = [(0.0, 0.88, 0.0), (0.3, 1.0, 0.16), (0.66, 0.68, 0.2), (1.0, 0.24, 0.0)].iter().enumerate();
    let mut rings: Vec<Vec<[f32; 3]>> = rings
        .map(|(r, (high, wide, uneven))| {
            let corner = |s: u32| {
                let i = r as u32 * 100 + s * 3;
                let (sin, cos) = sin_cos((s as f32 + 0.7 * (by(i) - 0.5)) / SIDES as f32 * TAU);
                // The faces at both ends are flat, so their corners are all as far out.
                let far = wide * if *uneven > 0.0 { 0.84 + 0.32 * by(i + 1) } else { 1.0 };
                [sin * far + lean[0] * high * 0.7, high + uneven * (by(i + 2) - 0.5), cos * far + lean[1] * high * 0.7]
            };
            (0..SIDES).map(corner).collect()
        })
        .collect();
    for i in 0..3 {
        let all = || rings.iter().flatten().map(|c| c[i]);
        let (low, high) = (all().fold(f32::MAX, f32::min), all().fold(f32::MIN, f32::max));
        rings.iter_mut().flatten().for_each(|c| c[i] = ((c[i] - low) / (high - low) - 0.5) * size[i]);
    }
    stack(&rings, false)
}

/// A flat band around the middle. It begins away from the viewer and goes to the right, like a clock.
fn ring(radius: f32, width: f32, sides: usize) -> Mesh {
    let mut m = Mesh::default();
    let color = [1.0, 1.0, 1.0, FOLLOWS + RING];
    for s in 0..=sides * 2 {
        // A little less than all the way, or the shader could not tell the end from the beginning.
        let (sin, cos) = sin_cos(s as f32 / (sides * 2) as f32 * TAU * 0.99999);
        for r in [radius - width / 2.0, radius + width / 2.0] {
            m.vertices.push(Vertex { at: [r * sin, 0.0, -r * cos], normal: [0.0, 1.0, 0.0], color, skin: NO_SKIN, uv: [0.0; 2] });
        }
        if s > 0 {
            let to = m.vertices.len() as u32;
            m.indices.extend([to - 4, to - 1, to - 3, to - 4, to - 2, to - 1]);
        }
    }
    m
}

/// Points `[radius, y, normal out, normal up]` along a half circle, from the top down.
fn arc(sides: usize, r: f32, lift: f32, from: f32, to: f32) -> Vec<[f32; 4]> {
    let steps = ((to - from) / PI * sides as f32 / 2.0).round() as usize;
    (0..=steps)
        .map(|i| {
            let (s, c) = sin_cos(from + (to - from) * i as f32 / steps as f32);
            // sin(PI) is not quite 0 in floats, which would leave a pinhole at the pole.
            let [s, c] = [s, c].map(|n| if n.abs() < 1e-6 { 0.0 } else { n });
            [r * s, lift + r * c, s, c]
        })
        .collect()
}

/// Turns a profile, listed from the top down, around the Y axis.
fn lathe(sides: usize, profile: &[[f32; 4]]) -> Mesh {
    let mut m = Mesh::default();
    for [r, y, out, up] in profile {
        for s in 0..=sides {
            // The last column lands exactly on the first, so the seam cannot open.
            let (sin, cos) = sin_cos((s % sides) as f32 / sides as f32 * TAU);
            let (at, normal) = ([r * sin, *y, r * cos], [out * sin, *up, out * cos]);
            m.vertices.push(Vertex { at, normal, color: PLAIN, skin: NO_SKIN, uv: [0.0; 2] });
        }
    }
    let row = sides as u32 + 1;
    for p in 0..profile.len() as u32 - 1 {
        for s in 0..sides as u32 {
            let (a, b) = (p * row + s, (p + 1) * row + s);
            for t in [[a, b, b + 1], [a, b + 1, a + 1]] {
                let [x, y, z] = t.map(|i| m.vertices[i as usize].at);
                // Skips the empty triangles at a pole or a hard edge.
                if length(cross(sub(y, x), sub(z, x))) > 1e-9 {
                    m.indices.extend(t);
                }
            }
        }
    }
    m
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn length(a: [f32; 3]) -> f32 {
    a.iter().map(|v| v * v).sum::<f32>().sqrt()
}

fn unit(a: [f32; 3]) -> [f32; 3] {
    let l = length(a);
    a.map(|v| v / l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_stay_around_their_crown() {
        let size = |m: &Mesh| [0, 1, 2].map(|k| m.vertices.iter().map(|v| v.at[k]).fold(0.0, f32::max));
        assert!(leafy(&shape("sphere 1").unwrap(), 13.0).is_none());
        for text in ["cone 1.7 2.2", "rock 3.4 2.6 3.2", "box 400 3 400", "sphere .1"] {
            let crown = shape(text).unwrap().skin([-1.0, 13.0, 1.0, 0.0]);
            let leaves = leafy(&crown, 13.0).unwrap();
            let many = leaves.indices.len() / 6;
            assert!(leaves.vertices.len() == many * 4 && (2..=SPRIGS as usize * 2).contains(&many), "{text}: {many}");
            assert!(size(&leaves).iter().zip(size(&crown)).all(|(a, b)| *a <= b + 0.15), "{text}");
            let own = if text.starts_with("cone") { 3.0..4.0 } else { 1.0..2.0 };
            assert!(leaves.vertices.iter().all(|v| own.contains(&v.uv[0].abs())), "{text}");
        }
    }
    use std::collections::HashMap;

    fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }

    fn triangles(m: &Mesh) -> Vec<[Vertex; 3]> {
        m.indices.chunks(3).map(|t| [0, 1, 2].map(|i| m.vertices[t[i] as usize])).collect()
    }

    /// A mesh with a hole or a flipped triangle cannot have the right enclosed volume.
    #[test]
    fn solids_enclose_their_volume() {
        for (text, exact) in [
            ("box 1 2 3", 6.0),
            ("wedge 1 2 3", 3.0),
            ("sphere .5", 4.0 / 3.0 * PI * 0.125),
            ("cylinder .5 2", PI * 0.25 * 2.0),
            ("cone .5 2", PI * 0.25 * 2.0 / 3.0),
            ("capsule .4 1.8", PI * 0.16 * 1.0 + 4.0 / 3.0 * PI * 0.064),
            ("roof 1 2 3", 3.0),
            ("dome .5", 2.0 / 3.0 * PI * 0.125),
            ("prism 4 1 2", 4.0),
        ] {
            let m = shape(text).unwrap();
            let volume: f32 = triangles(&m).iter().map(|[a, b, c]| dot(a.at, cross(b.at, c.at)) / 6.0).sum();
            // Flat sides cut the corners off a circle, so round shapes come out up to 3% small.
            assert!(volume <= exact * 1.0001 && volume > exact * 0.97, "{text}: {volume} against {exact}");
        }
    }

    #[test]
    fn solids_have_no_open_edges() {
        for text in [
            "box 1 2 3",
            "wedge 1 2 3",
            "sphere .5",
            "cylinder .5 2",
            "cone .5 2",
            "capsule .4 1.8",
            "roof 1 2 3",
            "dome .5",
            "prism 6 1 .5",
            "rock 1 2 3",
        ] {
            let mut edges: HashMap<_, i32> = HashMap::new();
            let key = |v: Vertex| v.at.map(|c| (c * 1e4).round() as i32);
            for t in triangles(&shape(text).unwrap()) {
                for i in 0..3 {
                    let (a, b) = (key(t[i]), key(t[(i + 1) % 3]));
                    *edges.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
                }
            }
            assert!(edges.values().all(|n| *n == 0), "{text} has an open edge");
        }
    }

    #[test]
    fn normals_point_the_way_the_triangles_face() {
        for (name, sizes) in SHAPES {
            let text = match name {
                "ring" => "ring 1 .4".into(),
                "prism" => "prism 6 1 .5".into(),
                "hills" => "hills 64 12 64 3".into(),
                _ => format!("{name} {}", ["0.4", "1.8", "1.2"][..sizes.len()].join(" ")),
            };
            for [a, b, c] in triangles(&shape(&text).unwrap()) {
                let face = unit(cross(sub(b.at, a.at), sub(c.at, a.at)));
                for v in [a, b, c] {
                    assert!((length(v.normal) - 1.0).abs() < 1e-3 && dot(face, v.normal) > 0.5, "{text}: {v:?}");
                }
            }
        }
    }

    /// Volume says nothing about which side is which, or where the shape sits.
    #[test]
    fn shapes_fill_the_space_they_say() {
        for (text, x, bottom, top, z) in [
            ("box 1 2 3", 0.5, -1.0, 1.0, 1.5),
            ("wedge 1 2 3", 0.5, -1.0, 1.0, 1.5),
            ("sphere .5", 0.5, -0.5, 0.5, 0.5),
            ("cylinder .5 2", 0.5, -1.0, 1.0, 0.5),
            ("cone .5 2", 0.5, -1.0, 1.0, 0.5),
            ("capsule .4 1.8", 0.4, -0.9, 0.9, 0.4),
            ("plane 2 6", 1.0, 0.0, 0.0, 3.0),
            ("rock 1 2 3", 0.5, -1.0, 1.0, 1.5),
            ("prism 4 1 2", 1.0, -1.0, 1.0, 1.0),
        ] {
            let m = shape(text).unwrap();
            let side = |i: usize, f: fn(f32, f32) -> f32| m.vertices.iter().map(|v| v.at[i]).reduce(f).unwrap();
            let got = [
                side(0, f32::min),
                side(0, f32::max),
                side(1, f32::min),
                side(1, f32::max),
                side(2, f32::min),
                side(2, f32::max),
            ];
            let want = [-x, x, bottom, top, -z, z];
            assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-5), "{text}: {got:?} against {want:?}");
        }
        assert!(shape("plane 2 6").unwrap().vertices.iter().all(|v| v.normal == [0.0, 1.0, 0.0]));
        assert!(shape("wedge 1 2 3").unwrap().vertices.iter().all(|v| v.at[1] < 0.0 || v.at[2] < 0.0), "a ramp rises toward -z");
    }

    /// Whatever its size, a stone is not inside out, and neither a block nor a splinter.
    #[test]
    fn every_rock_is_a_stone() {
        for i in 1..60 {
            let [x, y, z] = [0.3 * i as f32, 0.2 + i as f32 % 7.0, 1.0 + i as f32 % 5.0];
            let m = shape(&format!("rock {x} {y} {z}")).unwrap();
            let volume: f32 = triangles(&m).iter().map(|[a, b, c]| dot(a.at, cross(b.at, c.at)) / 6.0).sum();
            assert!((0.3..0.75).contains(&(volume / (x * y * z))), "rock {x} {y} {z}: {}", volume / (x * y * z));
            assert!(m.vertices.iter().flat_map(|v| v.normal).all(f32::is_finite), "{x} {y} {z}");
        }
    }

    #[test]
    fn mistakes_say_what_to_write() {
        assert!(shape("spere 1").unwrap_err().contains("did you mean \"sphere\"?"));
        for bad in [
            "",
            "box 1 2",
            "box 1 2 3 4",
            "box 1 x 3 4",
            "box 1 -2 3",
            "sphere NaN",
            "sphere .0001",
            "box 1e20 1 1",
            "box 1,2,1",
            "capsule 1 1",
            "prism 2 1 1",
            "prism 6.5 1 1",
            "prism 1 1",
        ] {
            assert!(shape(bad).is_err(), "{bad}");
        }
        assert!(shape("box 1 2").unwrap_err().contains("width, height, depth"));
    }
}
