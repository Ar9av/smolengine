//! Shapes written as text: `box 1 2 1`, `sphere .5`, `capsule .4 1.8`.
//! Y is up, shapes are centred on the origin, and triangles face outward.

use crate::world::unknown;
use crate::{land, tree};
use rapier3d::math::{Pose, Vector};
use rapier3d::parry::transformation::try_convex_hull;
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

/// Each system has its own sine, and these corners are touched in games that two computers play together.
fn sin_cos(turn: f32) -> (f32, f32) {
    libm::sincosf(turn)
}

/// Sides of a round shape, and of one that is further away: three looks, each simpler than the one before.
const SEGMENTS: usize = 24;
pub const SIMPLER: [usize; 3] = [16, FEW, 5];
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
/// So many times this comes to it for a corner that faces move: where that begins in `Shapes::faces`, from 1.
pub const FACE: f32 = 8.0;
const PLAIN: [f32; 4] = [1.0, 1.0, 1.0, FOLLOWS];
/// In `uv`, where nothing else has one: a crown of this shape has needles.
const NEEDLES: f32 = 2.0;
const NO_SKIN: [f32; 4] = [-1.0, 0.0, 1.0, 0.0];

impl Vertex {
    pub fn new(at: [f32; 3], normal: [f32; 3], [r, g, b]: [f32; 3]) -> Self {
        Self { at, normal, color: [r, g, b, FOLLOWS], skin: NO_SKIN, uv: [0.0; 2] }
    }

    /// Without the edges of a box, which are somewhere else once it is cut.
    pub fn plain(mut self) -> Self {
        if (BOX..FACE).contains(&self.color[3]) {
            (self.color[3], self.uv) = (self.color[3] - BOX, [0.0; 2]);
        }
        self
    }

    /// A corner on the way from this one to another.
    pub fn between(&self, to: &Self, part: f32) -> Self {
        fn mix<const N: usize>(a: [f32; N], b: [f32; N], part: f32) -> [f32; N] {
            std::array::from_fn(|n| a[n] + (b[n] - a[n]) * part)
        }
        let [at, normal] = [(self.at, to.at), (self.normal, to.normal)].map(|(a, b)| mix(a, b, part));
        Self { at, normal, color: mix(self.color, to.color, part), uv: mix(self.uv, to.uv, part), skin: self.skin }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl Mesh {
    /// Plants keep their own bark and leaves, and only glow as they are told.
    pub fn skin(mut self, skin: [f32; 4]) -> Self {
        self.vertices
            .iter_mut()
            .for_each(|v| v.skin = if v.skin[1] < tree::BARK { skin } else { [skin[0], v.skin[1], v.skin[2], v.skin[3]] });
        self
    }

    /// Adds another mesh, moved by `pose`. With a color it keeps that color, whatever the thing's color is.
    pub fn add(&mut self, other: &Self, pose: &Pose, color: Option<[f32; 3]>) {
        let base = self.vertices.len() as u32;
        self.vertices.extend(other.vertices.iter().map(|v| {
            let at = pose.rotation * Vector::from(v.at) + pose.translation;
            let mut new = Vertex { at: at.into(), normal: (pose.rotation * Vector::from(v.normal)).into(), ..*v };
            // What does not follow the color of the thing has one of its own, like the trunk of a tree.
            if let Some([r, g, b]) = color.filter(|_| v.color[3] % 2.0 == FOLLOWS) {
                new.color = [v.color[0] * r, v.color[1] * g, v.color[2] * b, v.color[3] - FOLLOWS];
            }
            new
        }));
        self.indices.extend(other.indices.iter().map(|i| i + base));
    }
}

/// Every shape with the sizes it takes, in order.
pub const SHAPES: [(&str, &[&str]); 24] = [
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
    ("turned", &["radius", "height", "radius", "height"]),
    ("hills", &["width", "height", "depth", "seed"]),
    ("pine", &["height"]),
    ("oak", &["height"]),
    ("birch", &["height"]),
    ("palm", &["height"]),
    ("bare", &["height"]),
    ("bush", &["height"]),
    ("fern", &["height"]),
    ("flower", &["height"]),
];

/// Small things fall through shapes that are 1,000 wide, because the physics engine counts in 32-bit numbers.
pub const LARGEST: f32 = 500.0;
/// Places along the side of something turned.
const MOST_PLACES: usize = 16;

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
    if *name == "turned" {
        return turned(words).map(|n| (*name, n)).map_err(|e| format!("\"{text}\": {e}"));
    }
    // A sea goes as far as hills do. Nothing can stand on one this wide, see `kind` in world.rs.
    let most = if *name == "plane" { land::WIDEST } else { LARGEST };
    let given: Vec<Option<f32>> = words.map(|w| w.parse().ok().filter(|v| (0.001..=most).contains(v))).collect();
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
                "\"{text}\": {name} takes {}, each from 0.001 to {most}, with spaces between: \"{name} {example}\"",
                sizes.join(", ")
            ))
        }
    }
}

/// The radius and height of each place along the side of something turned, from its top down, around its middle.
fn turned<'a>(words: impl Iterator<Item = &'a str>) -> Result<Vec<f32>, String> {
    let how = || {
        format!(
            "turned takes 2 to {MOST_PLACES} places along its side, each a radius (0 to {LARGEST}) and a height, like a vase: \"turned .3 0 .5 .4 .2 1.2\""
        )
    };
    let all: Option<Vec<f32>> =
        words.take(MOST_PLACES * 2 + 1).map(|w| w.parse().ok().filter(|n: &f32| n.abs() <= LARGEST)).collect();
    let all = all.filter(|n| n.len() % 2 == 0 && (4..=MOST_PLACES * 2).contains(&n.len())).ok_or_else(how)?;
    let mut all = all.as_chunks::<2>().0.to_vec();
    if all.iter().any(|p| p[0] < 0.0) {
        return Err(how());
    }
    let (low, high) = all.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[1]), b.max(p[1])));
    let wide = all.iter().map(|p| p[0]).fold(0.0, f32::max);
    if !(0.001..=LARGEST).contains(&(high - low)) || wide < 0.001 {
        return Err(format!("it must be from 0.001 to {LARGEST} high, and somewhere at least 0.001 wide"));
    }
    if let Some(n) = all.windows(2).position(|p| (p[0][0] - p[1][0]).abs().max((p[0][1] - p[1][1]).abs()) < 0.0005) {
        return Err(format!("its places {} and {} are the same: leave one out", n + 1, n + 2));
    }
    // Written from the bottom up, what is inside is on the left, and otherwise on the right.
    let inside: f32 = all.windows(2).map(|p| (p[0][0] + p[1][0]) * (p[1][1] - p[0][1])).sum();
    if inside.abs() < 1e-6 {
        return Err("it goes back the way it came, so there is nothing inside".into());
    }
    if inside > 0.0 {
        all.reverse();
    }
    Ok(all.iter().flat_map(|p| [p[0], p[1] - (low + high) / 2.0]).collect())
}

/// How many sprigs a kind with leaves gets, whatever its size.
const SPRIGS: f32 = 220.0;

/// Cards with painted leaves all over the crown of something, turned at random, or None if it has no leaves. Only for drawing.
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
    let half = (area / SPRIGS).sqrt().clamp(0.18, 0.8);
    let each = half * half;
    let low = mesh.vertices.iter().map(|v| v.at[1]).fold(f32::MAX, f32::min);
    let dice = |n: u32| (crate::sim::hash(&n.to_le_bytes()) >> 24 & 0xffff) as f32 / 65536.0;
    // As many on each triangle as its area says, and what is left over counts for the next one.
    let (mut left, mut n) = (0.5, 0);
    for (t, area) in all {
        left += area / each;
        while left >= 1.0 && n < SPRIGS as u32 * 2 {
            (left, n) = (left - 1.0, n + 1);
            let (a, b) = (dice(n * 7), dice(n * 7 + 1));
            let (a, b) = if a + b > 1.0 { (1.0 - a, 1.0 - b) } else { (a, b) };
            let mix = |f: fn(&Vertex) -> [f32; 3]| {
                [0, 1, 2].map(|k| f(t[0])[k] + (f(t[1])[k] - f(t[0])[k]) * a + (f(t[2])[k] - f(t[0])[k]) * b)
            };
            let (at, normal) = (mix(|v| v.at), unit(mix(|v| v.normal)));
            // Twigs of cones point out and down, and other leaves any way.
            let needles = t[0].uv == [0.0, NEEDLES];
            let [x, y, z] = [2, 3, 4].map(|k| 0.9 * (dice(n * 7 + k) - 0.5));
            let facing = unit([normal[0] + x, normal[1] + y, normal[2] + z]);
            let to = if needles { [normal[0] + x, -0.5, normal[2] + z] } else { [y, z, x] };
            let side = unit(cross(facing, to));
            let along = cross(side, facing);
            let bright = 0.75 + 0.5 * dice(n * 7 + 5);
            let base = new.vertices.len() as u32;
            let card = |x: f32, y: f32| Vertex {
                at: [0, 1, 2].map(|k| at[k] + (along[k] * x + side[k] * y + normal[k] * 0.3) * half * 1.35),
                normal,
                uv: [x / 2.0 + 0.5, y / 2.0 + 0.5],
                color: [0, 1, 2, 3].map(|k| if k < 3 { t[0].color[k] * bright } else { t[0].color[3] % BOX }),
                skin: [t[0].skin[0], tree::CARDS + if needles { 0.0 } else { 1.0 }, 0.6, (at[1] - low).max(0.0)],
            };
            new.vertices.extend([card(-1.0, -1.0), card(1.0, -1.0), card(1.0, 1.0), card(-1.0, 1.0)]);
            new.indices.extend([0, 1, 2, 0, 2, 3].map(|i| i + base));
        }
    }
    Some(new)
}

/// A plant, or None for what is none. `look`: as in `tree::grown`.
fn plant(text: &str, look: usize) -> Option<Mesh> {
    let (name, n) = parse(text).ok()?;
    tree::grown(name, *n.first()?, look)
}

pub fn shape(text: &str) -> Result<Mesh, String> {
    round(text, SEGMENTS)
}

/// The same with fewer corners, for what is far away. In the simplest look nothing faces straight down.
pub fn rough(text: &str, sides: usize, leaves: bool) -> Result<Mesh, String> {
    if let Some(m) = plant(text, 1 + SIMPLER.iter().position(|s| *s == sides).unwrap_or(0)) {
        return Ok(m);
    }
    if let Some(m) = (sides > FEW && !leaves).then(|| worn(text, 3)).flatten() {
        return Ok(m);
    }
    let mut m = round(text, sides)?;
    if sides < FEW {
        let down = |t: &[u32; 3]| t.iter().all(|i| m.vertices[*i as usize].normal[1] < -0.9);
        m.indices = m.indices.as_chunks::<3>().0.iter().filter(|t| !down(t)).flatten().copied().collect();
    }
    Ok(m)
}

/// A model with fewer corners, for when it is far away: all in one cell of a grid, which has so many cells along its longest side,
/// become one. Also which of the old corners each comes from.
pub fn merged(mesh: &Mesh, cells: f32) -> (Mesh, Vec<usize>) {
    let far = |f: fn(f32, f32) -> f32, k: usize| mesh.vertices.iter().map(|v| v.at[k]).reduce(f).unwrap_or(0.0);
    let low = [0, 1, 2].map(|k| far(f32::min, k));
    let size = [0, 1, 2].map(|k| far(f32::max, k) - low[k]).into_iter().fold(1e-9, f32::max) / cells;
    // Where each cell has its corner, which is the mean of all in it. Those that face another way, or have another place in the
    // picture, stay apart, but at the same place.
    let (mut places, mut known) = (HashMap::<[i32; 3], ([f32; 3], f32)>::new(), HashMap::new());
    let (mut new, mut from, mut cell) = (Mesh::default(), Vec::new(), Vec::new());
    let to: Vec<u32> = (mesh.vertices.iter().enumerate())
        .map(|(i, v)| {
            let at = [0, 1, 2].map(|k| ((v.at[k] - low[k]) / size) as i32);
            let sum = places.entry(at).or_default();
            (sum.0, sum.1) = ([0, 1, 2].map(|k| sum.0[k] + v.at[k]), sum.1 + 1.0);
            let axis = (0..3).fold(0, |a, k| if v.normal[k].abs() > v.normal[a].abs() { k } else { a });
            let look = [v.uv[0] * 12.0, v.uv[1] * 12.0, v.skin[1]].map(|n| n.floor() as i32);
            let n = *known.entry((at, axis, v.normal[axis] < 0.0, look)).or_insert_with(|| {
                new.vertices.push(Vertex { normal: [0.0; 3], ..*v });
                from.push(i);
                cell.push(at);
                from.len() as u32 - 1
            });
            let normal = &mut new.vertices[n as usize].normal;
            *normal = [0, 1, 2].map(|k| normal[k] + v.normal[k]);
            n
        })
        .collect();
    for (v, c) in new.vertices.iter_mut().zip(&cell) {
        let (sum, many) = places[c];
        (v.at, v.normal) = (sum.map(|n| n / many), if v.normal == [0.0; 3] { [0.0, 1.0, 0.0] } else { unit(v.normal) });
    }
    let mut seen = std::collections::HashSet::new();
    for t in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| to[i as usize]);
        let [x, y, z] = [a, b, c].map(|i| cell[i as usize]);
        let first = a.min(b).min(c);
        let turned = if first == a {
            [a, b, c]
        } else if first == b {
            [b, c, a]
        } else {
            [c, a, b]
        };
        if x != y && y != z && z != x && seen.insert(turned) {
            new.indices.extend(turned);
        }
    }
    (new, from)
}

/// A rock as it is drawn: the faces of the other one, worn round and uneven. None for what is not a rock. What touches it, and how
/// high it stands, comes from `shape`.
pub fn fine(text: &str) -> Option<Mesh> {
    worn(text, 6)
}

/// `squares`: how many there are along each edge of the cube that it is made from.
fn worn(text: &str, squares: i32) -> Option<Mesh> {
    /// The higher, the sharper are its edges.
    const SHARP: f32 = 30.0;
    let ("rock", size) = parse(text).ok()? else { return None };
    let old: Vec<Vector> =
        shape(text).ok()?.vertices.iter().map(|v| Vector::from([0, 1, 2].map(|k| v.at[k] / size[k]))).collect();
    let (corners, faces) = try_convex_hull(&old).ok()?;
    let middle = corners.iter().sum::<Vector>() / corners.len() as f32;
    let planes: Vec<Vector> = (faces.iter())
        .filter_map(|f| {
            let [a, b, c] = f.map(|i| corners[i as usize] - middle);
            let way = (b - a).cross(c - a).normalize_or_zero();
            // How near the middle this face is. Thin ones say nothing.
            (way.dot(a) > 0.02).then(|| way / way.dot(a))
        })
        .collect();
    let dice = |at: Vector| {
        let bytes: Vec<u8> = at.to_array().iter().chain(&size).flat_map(|n| n.to_le_bytes()).collect();
        (crate::sim::hash(&bytes) >> 24 & 0xffff) as f32 / 32768.0 - 1.0
    };
    // Smooth noise from -1 to 1.
    let noise = |at: Vector| {
        let (low, part) = (at.floor(), at - at.floor());
        let part = part * part * (Vector::splat(3.0) - part * 2.0);
        let corner = |i: u32| {
            let way = Vector::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32);
            let near = Vector::ONE - way + (way * 2.0 - Vector::ONE) * part;
            near.x * near.y * near.z * dice(low + way)
        };
        (0..8).map(corner).sum::<f32>()
    };
    let out = |way: Vector| {
        let near = planes.iter().map(|p| p.dot(way).max(0.0).powf(SHARP)).sum::<f32>().powf(-1.0 / SHARP);
        way * near * (1.0 + 0.1 * noise(way * 2.3) + 0.05 * noise(way * 5.0))
    };
    let (mut at, mut indices, mut known) = (Vec::new(), Vec::new(), std::collections::BTreeMap::new());
    let mut corner = |c: [i32; 3]| {
        *known.entry(c).or_insert_with(|| {
            // So that the squares in the middle of a side are not much larger than those at its edges.
            let way = Vector::from(c.map(|n| (n as f32 / squares as f32 * PI / 4.0).tan()));
            at.push(out(way.normalize()));
            at.len() as u32 - 1
        })
    };
    for (side, [u, v]) in (0..6).flat_map(|s| (0..squares).flat_map(move |u| (0..squares).map(move |v| (s, [u, v])))) {
        let (axis, far) = (side / 2, if side % 2 == 0 { squares } else { -squares });
        let four = [[0, 0], [1, 0], [1, 1], [0, 1]].map(|[a, b]| {
            let mut c = [0; 3];
            (c[axis], c[(axis + 1) % 3], c[(axis + 2) % 3]) = (far, (u + a) * 2 - squares, (v + b) * 2 - squares);
            corner(c)
        });
        let [a, b, c, d] = if side % 2 == 0 { four } else { [four[0], four[3], four[2], four[1]] };
        indices.extend([a, b, c, a, c, d]);
    }
    // Exactly as large as its box.
    let low = at.iter().copied().fold(Vector::MAX, Vector::min);
    let high = at.iter().copied().fold(Vector::MIN, Vector::max);
    let size = Vector::new(size[0], size[1], size[2]);
    at.iter_mut().for_each(|p| *p = ((*p - low) / (high - low) - 0.5) * size);
    let mut normals = vec![Vector::ZERO; at.len()];
    for t in indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| at[i as usize]);
        t.iter().for_each(|i| normals[*i as usize] += (b - a).cross(c - a));
    }
    let one = |(at, n): (&Vector, &Vector)| Vertex::new((*at).into(), n.normalize_or(Vector::Y).into(), [1.0; 3]);
    Some(Mesh { vertices: at.iter().zip(&normals).map(one).collect(), indices })
}

fn round(text: &str, sides: usize) -> Result<Mesh, String> {
    let (name, n) = parse(text)?;
    if let Some(m) = tree::grown(name, n[0], 0) {
        return Ok(m);
    }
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
        "turned" => lathe(sides, &side(n.as_chunks::<2>().0, if sides > FEW { 4 } else { 1 })),
        "rock" => rock([n[0], n[1], n[2]], sides.min(8) as u32),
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

/// What lies inside some corners, as triangles.
pub(crate) fn hull_of(corners: impl Iterator<Item = [f32; 3]>) -> Option<Mesh> {
    let (corners, faces) = try_convex_hull(&corners.map(Vector::from).collect::<Vec<_>>()).ok()?;
    let corners: Vec<[f32; 3]> = corners.into_iter().map(Into::into).collect();
    let faces: Vec<[usize; 3]> = faces.iter().map(|f| f.map(|i| i as usize)).collect();
    Some(hull(&corners, &faces.iter().map(|f| &f[..]).collect::<Vec<_>>()))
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
fn rock(size: [f32; 3], sides: u32) -> Mesh {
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
                let (sin, cos) = sin_cos((s as f32 + 0.7 * (by(i) - 0.5)) / sides as f32 * TAU);
                // The faces at both ends are flat, so their corners are all as far out.
                let far = wide * if *uneven > 0.0 { 0.84 + 0.32 * by(i + 1) } else { 1.0 };
                [sin * far + lean[0] * high * 0.7, high + uneven * (by(i + 2) - 0.5), cos * far + lean[1] * high * 0.7]
            };
            (0..sides).map(corner).collect()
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

/// The corners of something turned, as much as others can touch: as large as what is drawn, with fewer sides.
pub(crate) fn turned_body(n: &[f32]) -> Vec<[f32; 3]> {
    lathe(SEGMENTS / 2, &side(n.as_chunks::<2>().0, 2)).vertices.iter().map(|v| v.at).collect()
}

/// The side of something turned, as `lathe` wants it: closed at both ends, and round where it bends only a little. `steps`: lines
/// from one place to the next, where it is round.
fn side(places: &[[f32; 2]], steps: usize) -> Vec<[f32; 4]> {
    let way = |a: [f32; 2], b: [f32; 2]| {
        let (r, y) = (b[0] - a[0], b[1] - a[1]);
        let long = (r * r + y * y).sqrt();
        [r / long, y / long, long]
    };
    let mut all = places.to_vec();
    let (first, last) = (places[0], places[places.len() - 1]);
    if first[0] > 0.0 {
        all.insert(0, [0.0, first[1]]);
    }
    if last[0] > 0.0 {
        all.push([0.0, last[1]]);
    }
    // Which way it goes at each place, or None at an edge: where it turns by more than some 60 degrees.
    let bend = |i: usize| {
        // Behind the middle it goes on like in a mirror, so a flat top is round there and a steep one has a tip.
        let mirror = |p: [f32; 2]| [-p[0], p[1]];
        let before = if i == 0 { mirror(all[1]) } else { all[i - 1] };
        let after = all.get(i + 1).copied().unwrap_or_else(|| mirror(all[i - 1]));
        let (a, b) = (way(before, all[i]), way(all[i], after));
        // Where it is widest or narrowest it goes straight down, so it gets no wider between two places.
        let mix = [0, 1].map(|k| if a[k] * b[k] < 0.0 { 0.0 } else { a[k] + b[k] });
        let long = (mix[0] * mix[0] + mix[1] * mix[1]).sqrt();
        (a[0] * b[0] + a[1] * b[1] > 0.48 && long > 0.01).then(|| mix.map(|n| n / long))
    };
    let mut line = Vec::new();
    for i in 0..all.len() - 1 {
        let ([a, b], [from, to]) = ([all[i], all[i + 1]], [bend(i), bend(i + 1)]);
        let [r, y, long] = way(a, b);
        let steps = if from.or(to).is_some() { steps } else { 1 };
        let [u, v] = [from, to].map(|w| w.unwrap_or([r, y]));
        for s in 0..=steps {
            let t = s as f32 / steps as f32;
            let (p, q) = (t * t * (3.0 - 2.0 * t), 1.0 - t);
            let at = |k: usize| {
                let n = a[k] * (1.0 - p) + b[k] * p + long * t * q * (q * u[k] - t * v[k]);
                n.clamp(a[k].min(b[k]), a[k].max(b[k]))
            };
            // The slope of that curve.
            let go =
                [0, 1].map(|k| 6.0 * t * q * (b[k] - a[k]) + long * (q * (1.0 - 3.0 * t) * u[k] + t * (3.0 * t - 2.0) * v[k]));
            let size = (go[0] * go[0] + go[1] * go[1]).sqrt();
            let go = if size > 1e-6 * long { go.map(|n| n / size) } else { [r, y] };
            line.push([at(0), at(1), -go[1], go[0]]);
        }
    }
    line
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
            // The corner of the largest card, as far out as it can be turned.
            let out = 0.8 * 1.35 * (2.0_f32.sqrt() + 0.3);
            assert!(size(&leaves).iter().zip(size(&crown)).all(|(a, b)| *a <= b + out), "{text}");
            let card = tree::CARDS + if text.starts_with("cone") { 0.0 } else { 1.0 };
            assert!(leaves.vertices.iter().all(|v| v.skin[1] == card), "{text}");
        }
    }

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
            "turned .3 0 .5 .4 .2 1.2",
            "turned 0 0 .5 0 .6 .4 .55 .4 .4 .05 0 .05",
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
        // The leaves of plants are lit as if they were one round crown.
        for (name, sizes) in SHAPES.into_iter().filter(|s| tree::trunk(s.0, 1.0).is_none()) {
            let text = match name {
                "ring" => "ring 1 .4".into(),
                "prism" => "prism 6 1 .5".into(),
                "hills" => "hills 64 12 64 3".into(),
                "turned" => "turned .3 0 .5 .4 .2 1.2".into(),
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
            ("turned .3 0 .5 .4 .2 1.2", 0.5, -0.6, 0.6, 0.5),
            ("turned 0 5 1 4 1 3", 1.0, -1.0, 1.0, 1.0),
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

    /// From the bottom up or from the top down, closed or open, with an inside or without.
    #[test]
    fn what_is_turned_is_not_inside_out() {
        let volume = |text: &str| -> f32 {
            let m = shape(text).unwrap();
            assert!(m.vertices.iter().flat_map(|v| v.normal).all(f32::is_finite), "{text}");
            triangles(&m).iter().map(|[a, b, c]| dot(a.at, cross(b.at, c.at)) / 6.0).sum()
        };
        let (up, down) = (volume("turned .3 0 .5 .4 .2 1.2"), volume("turned .2 1.2 .5 .4 .3 0"));
        assert!((up - down).abs() < 1e-4 && (0.4..0.7).contains(&up), "{up} {down}");
        let (full, bowl) = (volume("turned 0 0 .5 0 .6 .4 0 .4"), volume("turned 0 0 .5 0 .6 .4 .55 .4 .45 .05 0 .05"));
        assert!(0.0 < bowl && bowl < full / 2.0, "{bowl} {full}");
        // A flat top is round, and a steep one has a tip.
        let top = |text: &str| shape(text).unwrap().vertices[0].normal[1];
        assert!(top("turned .4 0 .4 .5 0 .6") > 0.99 && top("turned .4 0 0 2") < 0.5);
    }

    /// What is drawn is as large as what rules and physics know, and close to it.
    #[test]
    fn a_fine_rock_is_as_large_as_its_body() {
        for size in ["1 2 3", ".05 .05 .05", "400 3 400", ".01 300 .01", "3.4 2.6 3.2"] {
            let text = format!("rock {size}");
            let (old, new) = (shape(&text).unwrap(), fine(&text).unwrap());
            assert!(new.indices.len() == 6 * 36 * 6 && new.vertices.iter().flat_map(|v| v.normal).all(f32::is_finite));
            for k in 0..3 {
                for f in [f32::min, f32::max] {
                    let [a, b] = [&old, &new].map(|m| m.vertices.iter().map(|v| v.at[k]).reduce(f).unwrap());
                    assert!((a - b).abs() < 1e-3 * a.abs(), "{text}: {a} {b}");
                }
            }
            let [a, b]: [f32; 2] =
                [&old, &new].map(|m| triangles(m).iter().map(|[a, b, c]| dot(a.at, cross(b.at, c.at)) / 6.0).sum());
            assert!((0.85..1.35).contains(&(b / a)), "{text}: {a} {b}");
        }
        assert!(fine("box 1 1 1").is_none());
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
            "turned",
            "turned 1 1",
            "turned 1 0 1",
            "turned 1 0 1 1 1",
            "turned 1 0 -1 1",
            "turned 1 0 1 NaN",
            "turned 1 0 1 inf",
            "turned 1 0 1 1e9",
            "turned 1 -400 1 400",
            "turned 1 0 1 0 1 1",
            "turned 1 1 2 1",
            "turned 0 0 0 1",
            "turned 0 0 1 1 0 0",
            "turned 1 1 1 2 1 3 1 4 1 5 1 6 1 7 1 8 1 9 1 10 1 11 1 12 1 13 1 14 1 15 1 16 1 17",
        ] {
            assert!(shape(bad).is_err(), "{bad}");
        }
        assert!(shape("box 1 2").unwrap_err().contains("width, height, depth"));
    }
}
