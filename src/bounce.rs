//! Light that bounces, for the real style. Points all over a level look around once, along the same rays: how much of the sky each
//! of them sees, and how much light comes back to it from what never moves, in which color, of the sun and of each lamp there.
//! What the sun, the sky and the lamps are like is not in there, so rules can change them without a new look: what comes from a
//! lamp is as bright as the lamp is now. From a few places a whole picture is made, which mirrors show.

use crate::picture::{Shapes, lamps_of};
use crate::sim::World;
use crate::world::{Body, Game, Place, TEXTURES, linear};
use rapier3d::glamx::Vec3;
use rapier3d::math::Rotation;
use rapier3d::parry::bounding_volume::Aabb;
use rapier3d::parry::partitioning::{Bvh, BvhBuildStrategy};
use rapier3d::parry::query::Ray;
use std::collections::{HashMap, hash_map::Entry};
use std::f32::consts::PI;

/// Points in a level, and the ways that each of them looks. The time to start a game grows with both.
const POINTS: usize = 6000;
const WAYS: usize = 64;
/// ponytail: what comes after so many triangles gives no light back and hides none. That only a huge level has.
const TRIANGLES: usize = 200_000;
/// A large floor does not stretch the points over places where nobody plays: no thing counts for more than this to each side.
const WIDE: f32 = 8.0;
/// How far from the start points are in a world with hills.
const AROUND: f32 = 60.0;
/// The ways in which light is kept apart.
const SIDES: [Vec3; 6] = [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z];
/// Boxes of points on top of each other: six for the sun and the sky, six for the lamps, and two that say which mirrors count.
pub const BOXES: usize = 14;
/// No graphics card needs to hold a longer one.
const LONGEST: usize = 2048;
/// Lamps and glowing things that give light to others, the nearest to the start first, and how many of them one point keeps.
const SOURCES: usize = 200;
const EACH: usize = 8;
/// Pictures for mirrors, and how large each is: all around, and from above to below.
pub const MIRRORS: usize = 8;
pub const MIRROR: [usize; 2] = [256, 128];
/// Each is there again half as large, for what mirrors less clearly.
pub const SHARP: usize = 5;
/// How far away the sky is.
const SKY: f32 = 1000.0;
/// What is smoother than this mirrors, see `worth` in shader.wgsl.
const SMOOTH: f32 = 0.45;
/// How bright the patterns of `PATTERNS` are, as the mean of many pixels.
const MEANS: [f32; 14] = [1.0, 0.91, 0.83, 0.83, 0.8, 0.94, 0.95, 0.94, 1.0, 0.99, 0.84, 0.8, 0.9, 0.7];
/// Sides that glow and are smaller than this give their light from their middle. Rays would meet them by chance, which looks like stains.
const SMALL: f32 = 6.0;
const NONE: u16 = u16::MAX;
/// Nobody sees less light than this.
const FAINT: f32 = 0.002;
/// The sun of the real style, as in shader.wgsl.
const SUN: f32 = 5.5 / PI;

/// For each of the six sides: sunlight that came back in three colors, and how much of the sky is open.
type Seen = [[f32; 4]; 6];
/// For each of the six sides what comes from one source, when that is white and has a brightness of 1.
type Given = [Vec3; 6];

pub struct Bounce {
    pub level: usize,
    /// The first point, and how far it is from one to the next.
    pub low: Vec3,
    pub step: f32,
    pub points: [usize; 3],
    /// Four half numbers for each point of all `BOXES`, which lie on top of each other.
    pub texels: Vec<u16>,
    /// Goes up when `texels` are new.
    pub version: u32,
    pub mirrors: Vec<Mirror>,
    sources: Vec<Source>,
    /// What each point gets from which source, and how those inside of things learn from their neighbors.
    given: Vec<Vec<(u16, Given)>>,
    fills: Fills,
    seen: Vec<Seen>,
    /// The things whose lamps are in here.
    pub on: Vec<u32>,
    /// What all lamps together give to each point, and all light there.
    lit: Vec<Seen>,
    light: Vec<Given>,
    /// The sky, the sunlight and the tick of the last time.
    last: Option<(Vec3, Vec3, u32)>,
    /// The next mirror to get new light, and how many still need it.
    next: usize,
    stale: usize,
}

/// A lamp, or something that glows and is no lamp.
struct Source {
    /// Its place in the list of the level.
    of: u32,
    at: Vec3,
    way: Vec3,
    beam: f32,
    /// 0 for what only glows.
    reach: f32,
    /// How bright it is now, in three colors, and how bright it was when the light was last worked out.
    now: Vec3,
    used: Vec3,
    /// 1 while the thing is where it was, and 0 when it is gone.
    here: f32,
}

/// A picture of everything around a place, made from what never moves.
pub struct Mirror {
    pub at: Vec3,
    hits: Vec<Hit>,
    lamps: Vec<(u16, f32)>,
    /// First at full size, then half as large, `SHARP` times: light, and how far away that is, as half numbers.
    pub texels: Vec<u16>,
    /// Whether the texels are new since the graphics card got them.
    pub new: bool,
}

/// What one pixel of such a picture shows.
struct Hit {
    color: Vec3,
    glow: Vec3,
    /// The source that says how bright the glow is now, or none.
    by: u16,
    normal: Vec3,
    far: f32,
    sun: f32,
    /// Which of `lamps` shine there.
    lamps: [u32; 2],
}

struct Triangle {
    corner: Vec3,
    sides: [Vec3; 2],
    normal: Vec3,
    /// The thing in the list of the level, and which corner has its looks. Hills have none.
    of: u32,
    like: Option<u32>,
    /// The source that says how much it glows now, or `NONE`, and whether rays have to find that light.
    by: u16,
    wide: bool,
}

/// What a surface is like at one place.
struct Surface {
    color: Vec3,
    glow: Vec3,
    smooth: bool,
}

/// A piece of a surface. Rays that come close to each other meet the same one.
struct Patch {
    near: usize,
    color: Vec3,
    normal: Vec3,
    sun: f32,
    smooth: bool,
    /// How much light it gives back of each source that reaches it, and its own.
    lamps: Vec<(u16, Vec3)>,
}

impl Triangle {
    /// How far away a ray hits it.
    fn hit(&self, from: Vec3, way: Vec3) -> Option<f32> {
        let p = way.cross(self.sides[1]);
        let det = self.sides[0].dot(p);
        let to = from - self.corner;
        let u = to.dot(p) / det;
        let q = to.cross(self.sides[0]);
        let (v, far) = (way.dot(q) / det, self.sides[1].dot(q) / det);
        // Also false for a triangle without an area, where all of them are no numbers.
        (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && far > 0.0).then_some(far)
    }
}

/// What never moves, as triangles in the world.
fn still(game: &Game, shapes: &Shapes, level: usize) -> Vec<Triangle> {
    let mut all = Vec::new();
    // What grows on hills is too much, and hardly changes the light.
    for (of, p) in game.levels[level].1.iter().enumerate().filter(|(_, p)| !p.scattered) {
        let (kind, of) = (&game.kinds[p.kind], of as u32);
        let [.., size, opacity, _] = p.paint.unwrap_or(kind.paint).looks;
        let mesh = shapes.outline(p.kind);
        let indices = &shapes.indices[mesh.start as usize..mesh.end as usize];
        let half = shapes.half[p.kind] * size;
        // Water is a wide trigger. Small ones are often taken away.
        let stays = match kind.body {
            Body::Fixed | Body::None => true,
            Body::Trigger => half.x.min(half.z) > 2.0,
            _ => false,
        };
        // A figure never stands still.
        if !stays || kind.figure.is_some() || opacity < 1.0 || all.len() + indices.len() / 3 > TRIANGLES {
            continue;
        }
        let turn = Rotation::from_rotation_y(p.turn.to_radians());
        if let Some(land) = &kind.land {
            let near = turn.inverse() * (first(game, level) - Vec3::from(p.at));
            all.extend(land.triangles(near.x, near.z, AROUND * 1.5).into_iter().map(|three| {
                let [a, b, c] = three.map(|c| turn * Vec3::from(c) + Vec3::from(p.at));
                let sides = [b - a, c - a];
                Triangle {
                    corner: a,
                    sides,
                    normal: sides[0].cross(sides[1]).normalize_or_zero(),
                    of,
                    like: None,
                    by: NONE,
                    wide: false,
                }
            }));
            continue;
        }
        all.extend(indices.as_chunks::<3>().0.iter().map(|three| {
            // As in `Shapes::corners`.
            let corners = three.map(|i| &shapes.corners[i as usize * 16..][..16]);
            let [a, b, c] = corners.map(|c| turn * (Vec3::new(c[0], c[1], c[2]) * size) + Vec3::from(p.at));
            let normal = turn * corners.iter().map(|c| Vec3::new(c[3], c[4], c[5])).sum::<Vec3>().normalize_or_zero();
            Triangle { corner: a, sides: [b - a, c - a], normal, of, like: Some(three[0]), by: NONE, wide: false }
        }));
    }
    all
}

/// What is to be seen there: the layers of a surface count too, as `covered` in shader.wgsl has them, but without ragged edges.
fn surface(game: &Game, shapes: &Shapes, level: usize, t: &Triangle, at: Vec3) -> Surface {
    let p = &game.levels[level].1[t.of as usize];
    let kind = &game.kinds[p.kind];
    let paint = p.paint.unwrap_or(kind.paint);
    let own = Vec3::from(linear(paint.color));
    let mean = |pattern: f32| match (pattern - TEXTURES).round() {
        n if n >= 0.0 => shapes.means.get(n as usize).copied().unwrap_or(Vec3::ONE),
        _ => Vec3::splat(MEANS.get(pattern as usize).copied().unwrap_or(1.0)),
    };
    let (mut color, [glow, pattern, rough, metal]) = match t.like {
        None => (own, kind.skin),
        Some(i) => {
            let c = &shapes.corners[i as usize * 16..][..16];
            (Vec3::new(c[6], c[7], c[8]) * if c[9] % 2.0 > 0.5 { own } else { Vec3::ONE }, [c[10], c[11], c[12], c[13]])
        }
    };
    let mut glow = color * if t.like.is_none() || glow < 0.0 { paint.looks[0] } else { glow };
    color *= mean(pattern);
    // Textures say themselves how rough they are, which nobody knows here.
    let mut smooth = f32::from(u8::from(rough < SMOOTH && (pattern < TEXTURES || metal % 2.0 > 0.5)));
    let between = |v: f32, low: f32, high: f32, soft: f32| {
        let step = |edge: f32| {
            let x = ((v - edge) / (2.0 * soft) + 0.5).clamp(0.0, 1.0);
            x * x * (3.0 - 2.0 * x)
        };
        step(low) * (1.0 - step(high))
    };
    let code = (metal / 2.0) as usize;
    for l in game.covers.iter().skip(code / 8).take(code % 8) {
        let steep = t.normal.y.clamp(-1.0, 1.0).acos().to_degrees();
        let mut part = between(steep, l[8], l[9], 4.0) * between(at.y, l[10], l[11], l[12]) * l[14];
        if let Some(only) = (l[7] as usize).checked_sub(1).and_then(|i| game.masks.get(i)) {
            let at = Rotation::from_rotation_y(-p.turn.to_radians()) * (at - Vec3::from(p.at));
            part *= only.over([l[18], 1.0, l[19]], at.x, at.z);
        }
        let new = Vec3::new(l[0], l[1], l[2]) * mean(l[3]);
        (color, glow) = (color.lerp(new, part), glow.lerp(new * l[6], part));
        smooth += (f32::from(u8::from(l[4] < SMOOTH)) - smooth) * part;
    }
    Surface { color: color.min(Vec3::splat(0.95)), glow, smooth: smooth > 0.2 }
}

/// What matters for playing.
fn counts(game: &Game, p: &Place) -> bool {
    game.kinds[p.kind].body != Body::None && game.kinds[p.kind].land.is_none() && !p.scattered
}

/// Where the player starts.
fn first(game: &Game, level: usize) -> Vec3 {
    let mut all = game.levels[level].1.iter().filter(|p| counts(game, p));
    let character = all.clone().find(|p| game.kinds[p.kind].body == Body::Character);
    character.or(all.next()).map_or(Vec3::ZERO, |p| p.at.into())
}

/// Where the points are: around everything that matters for playing, and not around what is only to be seen far away.
fn places(game: &Game, shapes: &Shapes, level: usize) -> (Vec3, f32, [usize; 3]) {
    let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
    // In a wide world only what is around the start: the rest is open ground.
    let all = || game.levels[level].1.iter().filter(|p| counts(game, p));
    let first = first(game, level);
    let hills = game.levels[level].1.iter().any(|p| game.kinds[p.kind].land.is_some());
    for p in all().filter(|p| !hills || (Vec3::from(p.at) - first).length() < AROUND) {
        let (at, half) = (Vec3::from(p.at), shapes.half[p.kind]);
        let (sin, cos) = p.turn.to_radians().sin_cos();
        let (x, z) = (half.x * cos.abs() + half.z * sin.abs(), half.x * sin.abs() + half.z * cos.abs());
        let half = Vec3::new(x, half.y, z).min(Vec3::splat(WIDE));
        (low, high) = (low.min(at - half), high.max(at + half));
    }
    if low.x > high.x {
        return (Vec3::ZERO, 1.0, [1; 3]);
    }
    // Above the highest thing there is light to see too.
    (low, high) = (low - 0.5, high + 1.5);
    let wide = high - low;
    let mut step = (wide.x * wide.y * wide.z / POINTS as f32).cbrt().max(0.4);
    loop {
        let points = (wide / step).ceil().to_array().map(|n| n as usize + 1);
        let [x, y, z] = points;
        if x * y * z <= POINTS && x.max(y * BOXES).max(z) <= LONGEST {
            return (low, step, points);
        }
        step *= 1.05;
    }
}

/// Ways that go evenly to all sides.
fn ways() -> [Vec3; WAYS] {
    std::array::from_fn(|i| {
        let up = 1.0 - (i as f32 + 0.5) * 2.0 / WAYS as f32;
        let (sin, cos) = (i as f32 * 2.399_963).sin_cos();
        let across = (1.0 - up * up).sqrt();
        Vec3::new(cos * across, up, sin * across)
    })
}

/// A number in 16 bits, as graphics cards have them. Too small ones are 0.
fn half(n: f32) -> u16 {
    let bits = n.clamp(0.0, 65000.0).to_bits();
    if bits < 113 << 23 { 0 } else { ((bits >> 13) - (112 << 10)) as u16 }
}

impl Source {
    /// How much of its light comes to a place that is not hidden from it, on a surface that faces this way, as in shader.wgsl.
    fn lights(&self, place: Vec3, normal: Vec3) -> f32 {
        let to = self.at - place;
        let far = to.length().max(0.001);
        let facing = normal.dot(to) / far;
        if self.reach <= far || facing <= 0.0 {
            return 0.0;
        }
        let mut fade = 1.0 - far / self.reach;
        if self.beam > 0.0 {
            let x = ((to.dot(self.way) / -far - self.beam) / (0.5 - self.beam * 0.5)).clamp(0.0, 1.0);
            fade *= x * x * (3.0 - 2.0 * x);
        }
        let near = far / (self.reach * 0.35);
        fade * fade * 20.0 / (1.0 + near * near) * facing / PI
    }

    /// How bright it is now, from what the thing in its place looks like.
    fn look(&mut self, game: &Game, w: &World) {
        (self.now, self.here) = (Vec3::ZERO, 0.0);
        let Some(t) = w.find(w.first + self.of).map(|i| &w.things[i]).filter(|t| t.alive) else { return };
        let p = t.paint.unwrap_or(game.kinds[t.kind].paint);
        let ([glow, reach, bright, size, ..], color) = (p.looks, Vec3::from(linear(p.color)));
        // What went away from its place leaves no light there, and nobody sees a step.
        let near = |far: f32, most: f32| (2.0 - far / most).clamp(0.0, 1.0);
        if self.reach > 0.0 {
            self.here = lamps_of(game, t.kind, t.at.into(), t.pose().rotation, size)
                .map(|[at, way]| near(at.distance(self.at), self.reach * 0.06) * near(way.distance(self.way), 0.15))
                .fold(0.0, f32::max);
            self.now = color * bright * self.here * (reach / self.reach).min(1.0).powi(2);
        } else {
            self.here = near(Vec3::from(t.at).distance(self.at), 0.5) * f32::from(u8::from(size > 0.0));
            let now = (color * glow).to_array();
            let was = self.way.to_array();
            let part = |i: usize| if was[i] > 0.0 { (now[i] / was[i]).min(50.0) } else { 0.0 };
            self.now = self.here * if self.beam > 0.0 { Vec3::from([0, 1, 2].map(part)) } else { Vec3::ONE };
        }
    }
}

/// What sees rays: every triangle, and those of one thing can be left out.
struct Room<'a> {
    game: &'a Game,
    shapes: &'a Shapes,
    level: usize,
    all: Vec<Triangle>,
    tree: Bvh,
}

impl Room<'_> {
    fn cast(&self, from: Vec3, way: Vec3, far: f32, but: u32) -> Option<(u32, f32)> {
        let hit = |i: u32, most: f32| {
            let t = &self.all[i as usize];
            if t.of == but { None } else { t.hit(from, way).filter(|t| *t < most) }
        };
        self.tree.cast_ray(&Ray::new(from, way), far, hit)
    }

    /// The lamps that shine on a place, and how much. Light that throws no shadows goes through walls for the eye, but here it
    /// would fill the next room, so only with `eye` it does.
    fn lamps(&self, sources: &[Source], place: Vec3, normal: Vec3, eye: bool) -> impl Iterator<Item = (u16, f32)> {
        sources.iter().enumerate().take_while(|s| s.1.reach > 0.0).filter_map(move |(i, l)| {
            let (way, much) = (l.at - place, l.lights(place, normal));
            let far = way.length().max(0.001);
            let through = eye && !self.game.kinds[self.game.levels[self.level].1[l.of as usize].kind].shadows;
            (much > FAINT && (through || self.cast(place, way / far, far, l.of).is_none())).then_some((i as u16, much))
        })
    }

    /// How much of the sun shines on a place.
    fn sunny(&self, place: Vec3, normal: Vec3, sun: Vec3) -> f32 {
        let facing = normal.dot(sun);
        if facing > 0.0 && self.cast(place, sun, f32::MAX, u32::MAX).is_none() { facing } else { 0.0 }
    }
}

/// Everything that gives light and has its place, the nearest to the start first. First come the lamps, then what only glows.
fn sources(room: &mut Room) -> Vec<Source> {
    let (game, things) = (room.game, &room.game.levels[room.level].1);
    let first = first(game, room.level);
    let (now, used) = (Vec3::ZERO, Vec3::ZERO);
    let mut all = Vec::new();
    for (of, p) in things.iter().enumerate().filter(|(_, p)| !p.scattered) {
        let (kind, of) = (&game.kinds[p.kind], of as u32);
        let [_, reach, _, size, ..] = p.paint.unwrap_or(kind.paint).looks;
        if reach > 0.0 && size > 0.0 && [Body::Fixed, Body::None, Body::Trigger, Body::Moving].contains(&kind.body) {
            let beam = if kind.beam > 0.0 { (kind.beam.to_radians() / 2.0).cos() } else { 0.0 };
            let turn = Rotation::from_rotation_y(p.turn.to_radians());
            let lamps = lamps_of(game, p.kind, p.at.into(), turn, size);
            all.extend(lamps.map(|[at, way]| Source { of, at, way, beam, reach, now, used, here: 0.0 }));
        }
    }
    let far = |s: &Source| (s.at - first).length_squared();
    crate::sort::sort_by(&mut all, |a, b| far(a).total_cmp(&far(b)).then(a.of.cmp(&b.of)));
    all.truncate(SOURCES);
    let mut known = Known::new();
    for t in &mut room.all {
        let p = &things[t.of as usize];
        let paint = p.paint.unwrap_or(game.kinds[p.kind].paint);
        let glow = t.like.map_or(-1.0, |i| room.shapes.corners[i as usize * 16 + 10]);
        let layers = (t.like.map_or(game.kinds[p.kind].skin[3], |i| room.shapes.corners[i as usize * 16 + 13]) / 2.0) as usize;
        let shines = game.covers.iter().skip(layers / 8).take(layers % 8).any(|l| l[6] > 0.0);
        let follows = glow < 0.0 && paint.looks[0] > 0.0;
        if glow <= 0.0 && !follows && !shines {
            continue;
        }
        let key = [t.of as i32, i32::from(follows), 0, 0];
        if let Entry::Vacant(free) = known.entry(key) {
            // Here `way` is how bright it was, and `beam` says that rules can change it.
            let (way, beam) = (Vec3::from(linear(paint.color)) * paint.looks[0], f32::from(u8::from(follows)));
            if all.len() >= SOURCES * 2 {
                continue;
            }
            free.insert(all.len());
            all.push(Source { of: t.of, at: p.at.into(), way, beam, reach: 0.0, now, used, here: 0.0 });
        }
        t.by = known[&key] as u16;
    }
    all
}

/// Which number something got.
type Known = HashMap<[i32; 4], usize>;

/// A side of something that glows, as one spot.
#[derive(Default)]
struct Spot {
    by: u16,
    at: Vec3,
    area: f32,
    normal: Vec3,
    color: Vec3,
}

/// Small sides that glow. The others are left to the rays.
fn spots(room: &mut Room, sources: &[Source]) -> Vec<Spot> {
    let lamps: Vec<u32> = sources.iter().filter(|s| s.reach > 0.0).map(|s| s.of).collect();
    let (mut all, mut known) = (Vec::<Spot>::new(), Known::new());
    let facing = |n: Vec3| (0..6).max_by(|a, b| SIDES[*a].dot(n).total_cmp(&SIDES[*b].dot(n))).unwrap_or(0);
    // A lamp gives its light as a lamp already.
    let counts = |t: &Triangle| t.by != NONE && !lamps.contains(&t.of);
    for t in room.all.iter().filter(|t| counts(t)) {
        let (area, at) = (t.sides[0].cross(t.sides[1]).length() / 2.0, t.corner + (t.sides[0] + t.sides[1]) / 3.0);
        let i = *known.entry([t.by.into(), facing(t.normal) as i32, 0, 0]).or_insert(all.len());
        if i == all.len() {
            all.push(Spot::default());
        }
        let s = &mut all[i];
        (s.by, s.at, s.area, s.normal) = (t.by, s.at + at * area, s.area + area, s.normal + t.normal * area);
        s.color += surface(room.game, room.shapes, room.level, t, at).glow * area;
    }
    for t in room.all.iter_mut().filter(|t| counts(t)) {
        t.wide = all[known[&[t.by.into(), facing(t.normal) as i32, 0, 0]]].area >= SMALL;
    }
    all.retain(|s| s.area > 1e-6 && s.area < SMALL);
    for s in &mut all {
        (s.at, s.color, s.normal) = (s.at / s.area, s.color / s.area, s.normal.normalize_or_zero());
    }
    all
}

/// More light of one source.
fn add(all: &mut Vec<(u16, Given)>, by: u16, more: impl Fn(usize) -> Vec3) {
    let i = all.iter().position(|a| a.0 == by).unwrap_or_else(|| {
        all.push((by, [Vec3::ZERO; 6]));
        all.len() - 1
    });
    (0..6).for_each(|s| all[i].1[s] += more(s));
}

impl Bounce {
    pub fn new(game: &Game, shapes: &Shapes, level: usize) -> Self {
        let (low, step, points) = places(game, shapes, level);
        let all = still(game, shapes, level);
        let boxes = all.iter().map(|t| {
            let corners = [t.corner, t.corner + t.sides[0], t.corner + t.sides[1]];
            Aabb::new(corners.iter().copied().reduce(Vec3::min).unwrap(), corners.iter().copied().reduce(Vec3::max).unwrap())
        });
        let tree = Bvh::from_iter(BvhBuildStrategy::Binned, boxes.enumerate());
        let mut room = Room { game, shapes, level, all, tree };
        let sources = sources(&mut room);
        let spots = spots(&mut room, &sources);
        let (ways, sun) = (ways(), Vec3::from(game.look.sun).normalize());
        let weights = ways.map(|way| SIDES.map(|side| side.dot(way).max(0.0)));
        let sums: [f32; 6] = std::array::from_fn(|s| weights.iter().map(|w| w[s]).sum());
        let at = |i: usize| {
            let [x, y, _] = points;
            low + Vec3::new((i % x) as f32, (i / x % y) as f32, (i / x / y) as f32) * step
        };
        let near = |p: Vec3| {
            let [x, y, z] = ((p - low) / step).round().to_array().map(|n| n.max(0.0) as usize);
            let [a, b, c] = points;
            x.min(a - 1) + a * (y.min(b - 1) + b * z.min(c - 1))
        };

        // What each way meets, and how far away.
        let count = points.iter().product::<usize>();
        let (mut patches, mut known) = (Vec::<Patch>::new(), Known::new());
        let mut met: Vec<Option<(u32, f32)>> = Vec::with_capacity(count * WAYS);
        let mut buried = vec![false; count];
        for (i, buried) in buried.iter_mut().enumerate() {
            let mut inside = 0;
            for way in ways {
                met.push(room.cast(at(i), way, f32::MAX, u32::MAX).map(|(hit, far)| {
                    let t = &room.all[hit as usize];
                    inside += usize::from(t.normal.dot(way) > 0.0);
                    let place = at(i) + way * far + t.normal * 0.01;
                    let [x, y, z] = (place / step * 2.0).floor().to_array().map(|n| n as i32);
                    let patch = *known.entry([hit as i32, x, y, z]).or_insert_with(|| {
                        let s = surface(game, shapes, level, t, place);
                        let mut lamps: Vec<_> =
                            room.lamps(&sources, place, t.normal, false).map(|(l, much)| (l, s.color * much)).collect();
                        lamps.extend(t.wide.then_some((t.by, s.glow)));
                        let near = near(place + t.normal * step);
                        patches.push(Patch {
                            near,
                            color: s.color,
                            normal: t.normal,
                            sun: room.sunny(place, t.normal, sun),
                            smooth: s.smooth,
                            lamps,
                        });
                        patches.len() - 1
                    });
                    (patch as u32, far)
                }));
            }
            // Who sees things from inside is in one of them. Who has the ground above and nothing below is under the world.
            let [up, down] = [Vec3::Y, Vec3::NEG_Y].map(|way| room.cast(at(i), way, f32::MAX, u32::MAX));
            *buried = inside > WAYS / 4 || (down.is_none() && up.is_some_and(|u| u.1 < 2.0 * step));
        }

        // What comes straight from small things that glow.
        let mut straight: Vec<Vec<(u16, Given)>> = vec![Vec::new(); count];
        for s in &spots {
            let (of, bright) = (sources[usize::from(s.by)].of, s.color.max_element());
            let most = (bright * s.area / (PI * FAINT)).sqrt();
            for (i, all) in straight.iter_mut().enumerate().filter(|(i, _)| !buried[*i] && at(*i).distance(s.at) < most) {
                let far = at(i).distance(s.at).max(0.001);
                let way = (s.at - at(i)) / far;
                let wide = s.area * -s.normal.dot(way) / (far * far + s.area / 2.0) / PI;
                if wide * bright > FAINT && room.cast(at(i), way, far, of).is_none() {
                    add(all, s.by, |side| s.color * (wide * SIDES[side].dot(way).max(0.0)));
                }
            }
        }

        let mut seen: Vec<Seen> = vec![[[0.0; 4]; 6]; count];
        let mut given = straight.clone();
        // The second time, what came back the first time comes back once more. Buried points give nothing: both sides of a
        // wall would mix in them.
        for _ in 0..3 {
            let out = |p: &Patch| {
                let [r, g, b, free] = side(&seen[p.near], p.normal);
                let [r, g, b] = (p.color * (Vec3::new(r, g, b) + p.sun)).to_array();
                // The light of the sky already counts what open ground gives back.
                let gives = p.color.element_sum() / 3.0;
                let mut lamps = p.lamps.clone();
                for (l, given) in &given[p.near] {
                    let more = p.color * comes(given, p.normal);
                    match lamps.iter_mut().find(|o| o.0 == *l) {
                        Some(known) => known.1 += more,
                        None => lamps.push((*l, more)),
                    }
                }
                ([r, g, b, (gives + (1.0 - gives) * p.normal.y.max(0.0)) * free], lamps)
            };
            let out: Vec<_> = patches.iter().map(out).collect();
            for i in (0..count).filter(|i| !buried[*i]) {
                let (mut sum, mut lamps) = ([[0.0; 4]; 6], Vec::new());
                for (weights, met) in weights.iter().zip(&met[i * WAYS..]) {
                    let (light, lit) = met.map_or((&[0.0, 0.0, 0.0, 1.0], &[][..]), |m| {
                        let (light, lit) = &out[m.0 as usize];
                        (light, lit)
                    });
                    for (sum, weight) in sum.iter_mut().zip(weights) {
                        (0..4).for_each(|n| sum[n] += light[n] * weight);
                    }
                    lit.iter().for_each(|(l, light)| add(&mut lamps, *l, |s| *light * weights[s]));
                }
                seen[i] = std::array::from_fn(|s| sum[s].map(|n| n / sums[s]));
                lamps.iter_mut().for_each(|l| (0..6).for_each(|s| l.1[s] /= sums[s]));
                straight[i].iter().for_each(|(l, more)| add(&mut lamps, *l, |s| more[s]));
                // The brightest are enough.
                let bright = |l: &(u16, Given)| l.1.iter().fold(Vec3::ZERO, |a, b| a.max(*b)).max_element();
                crate::sort::sort_by(&mut lamps, |a, b| bright(b).total_cmp(&bright(a)).then(a.0.cmp(&b.0)));
                let least = lamps.first().map_or(0.0, |l| bright(l) * 0.01);
                lamps.truncate(EACH);
                lamps.retain(|l| bright(l) > least);
                given[i] = lamps;
            }
        }
        let fills = Fills::new(&room, &buried, points, step, &at);
        fills.all(&mut seen);

        let places = mirrors(&room, &patches, &met, &buried, &at);
        let mut weights = vec![[[0.0; 4]; MIRRORS / 4]; count];
        for (i, weights) in weights.iter_mut().enumerate().filter(|(i, _)| !buried[*i]) {
            for (weight, (place, of)) in weights.as_flattened_mut().iter_mut().zip(&places) {
                let far = place.distance(at(i)).max(0.01);
                if room.cast(at(i), (*place - at(i)) / far, far, *of).is_none() {
                    *weight = 1.0 / (far * far + 0.5);
                }
            }
        }
        // Who sees none of these places, like somebody under a table, takes what those around them see.
        let blind: Vec<bool> = weights.iter().map(|w| *w == [[0.0; 4]; MIRRORS / 4]).collect();
        fill(&mut weights, &neighbors(&blind, points));
        let mut texels = vec![0; count * BOXES * 4];
        for (i, (seen, weights)) in seen.iter().zip(&weights).enumerate() {
            (0..6).for_each(|s| put(&mut texels, points, i, s, seen[s]));
            weights.iter().enumerate().for_each(|(k, w)| put(&mut texels, points, i, 12 + k, *w));
        }
        let mirrors = places.iter().map(|(at, of)| Mirror::new(&room, &sources, sun, *at, *of)).collect();
        Self {
            level,
            low,
            step,
            points,
            texels,
            version: 0,
            mirrors,
            on: Vec::new(),
            sources,
            given,
            fills,
            seen,
            lit: Vec::new(),
            light: Vec::new(),
            last: None,
            next: 0,
            stale: 0,
        }
    }

    /// Whether anything here gives light now: a lamp, or something that only glows.
    pub fn shines(&self) -> bool {
        self.sources.iter().any(|s| s.used != Vec3::ZERO)
    }

    /// Gives everything here the light of this moment. Mirrors get it one after the other, so that no moment takes long.
    pub fn relight(&mut self, game: &Game, w: &World, now: u32) {
        let [sky, sun] = [0, 1].map(|i| Vec3::from(w.show.scene(game, i, now)));
        self.sources.iter_mut().for_each(|s| s.look(game, w));
        self.on = self.sources.iter().filter(|s| s.reach > 0.0 && s.here > 0.5).map(|s| w.first + s.of).collect();
        self.on.sort_unstable();
        let differs = |a: Vec3, b: Vec3| (a - b).abs().max_element() > 0.02 * a.max(b).max_element().max(0.01);
        let (old_sky, old_sun, before) = self.last.unwrap_or_default();
        let first = self.last.is_none();
        let lamps = first || self.sources.iter().any(|s| differs(s.now, s.used));
        let passed = if first { u32::MAX } else { now.wrapping_sub(before).max(1) };
        self.last = Some((old_sky, old_sun, now));
        let count = self.seen.len();
        if lamps {
            self.sources.iter_mut().for_each(|s| s.used = s.now);
            let sum = |all: &Vec<(u16, Given)>| {
                let mut sum = [[0.0; 4]; 6];
                for (l, given) in all {
                    let now = self.sources[usize::from(*l)].used;
                    (0..6).for_each(|s| (0..3).for_each(|n| sum[s][n] += given[s][n] * now[n]));
                }
                sum
            };
            self.lit = self.given.iter().map(sum).collect();
            self.fills.all(&mut self.lit);
            for (i, lit) in self.lit.iter().enumerate() {
                (0..6).for_each(|s| put(&mut self.texels, self.points, i, 6 + s, lit[s]));
            }
            self.version += 1;
        }
        if self.mirrors.is_empty() {
            return;
        }
        if lamps || differs(sky, old_sky) || differs(sun, old_sun) {
            self.last = Some((sky, sun, now));
            // As `soft` in shader.wgsl.
            let day = sun.max_element();
            let around = SIDES.map(|n| (sky * 0.25 + 0.04 * day).lerp(sky * 0.45 + 0.14 * day, n.y * 0.5 + 0.5));
            let one = |i: usize, s: usize| {
                let ([r, g, b, free], [x, y, z, _]) = (self.seen[i][s], self.lit[i][s]);
                around[s] * free.max(0.12) + Vec3::new(r, g, b) * sun * SUN + Vec3::new(x, y, z)
            };
            self.light = (0..count).map(|i| std::array::from_fn(|s| one(i, s))).collect();
            self.stale = self.mirrors.len();
        }
        for _ in 0..self.stale.min(passed as usize) {
            self.next = (self.next + 1) % self.mirrors.len();
            self.stale -= 1;
            let light = |place: Vec3, normal: Vec3| self.soft((place - self.low) / self.step + normal * 0.75, normal);
            let new = self.mirrors[self.next].picture(&self.sources, &light, sky, sun, Vec3::from(game.look.sun).normalize());
            (self.mirrors[self.next].texels, self.mirrors[self.next].new) = (new, true);
        }
    }

    /// The light between the points.
    fn soft(&self, at: Vec3, normal: Vec3) -> Vec3 {
        let [x, y, z] = self.points;
        let at = at.clamp(Vec3::ZERO, Vec3::new(x as f32 - 1.0, y as f32 - 1.0, z as f32 - 1.0));
        let (low, part) = (at.floor(), at - at.floor());
        let mut sum = Vec3::ZERO;
        for k in 0..8 {
            let up = [k & 1, k >> 1 & 1, k >> 2];
            let weight: f32 = (0..3).map(|a| if up[a] == 1 { part[a] } else { 1.0 - part[a] }).product();
            if weight > 0.0 {
                let [a, b, c] = [0, 1, 2].map(|i| low[i] as usize + up[i]);
                sum += comes(&self.light[a + x * (b + y * c)], normal) * weight;
            }
        }
        sum
    }
}

/// Writes four numbers of a point into one of the boxes.
fn put(texels: &mut [u16], [x, y, _]: [usize; 3], i: usize, which: usize, four: [f32; 4]) {
    let to = (i % x + x * (i / x % y + which * y + BOXES * y * (i / x / y))) * 4;
    texels[to..to + 4].copy_from_slice(&four.map(half));
}

/// From where mirrors see pictures, and which thing is not in them: in the middle of small mirrors, and where large ones are near.
fn mirrors(
    room: &Room,
    patches: &[Patch],
    met: &[Option<(u32, f32)>],
    buried: &[bool],
    at: &impl Fn(usize) -> Vec3,
) -> Vec<(Vec3, u32)> {
    let (game, shapes, things) = (room.game, room.shapes, &room.game.levels[room.level].1);
    // Kinds that are mostly polished.
    let shiny: Vec<bool> = (0..game.kinds.len())
        .map(|k| {
            let (mut all, mut some) = (0.0, 0.0);
            for three in shapes.indices[shapes.meshes[k].start as usize..shapes.meshes[k].end as usize].as_chunks::<3>().0 {
                let c = three.map(|i| &shapes.corners[i as usize * 16..][..16]);
                let [a, b, d] = c.map(|c| Vec3::new(c[0], c[1], c[2]));
                let area = (b - a).cross(d - a).length();
                (all, some) = (all + area, some + if c[0][12] < 0.3 && c[0][11] < TEXTURES { area } else { 0.0 });
            }
            some > all * 0.3
        })
        .collect();
    let stays = |p: &Place| matches!(game.kinds[p.kind].body, Body::Fixed | Body::None) && game.kinds[p.kind].figure.is_none();
    // Each has a place, a thing, and how good it is.
    let small = things.iter().enumerate().filter(|(_, p)| {
        let size = p.paint.unwrap_or(game.kinds[p.kind].paint).looks[3];
        !p.scattered && shiny[p.kind] && stays(p) && shapes.half[p.kind].length() * size < 2.0
    });
    let mut all: Vec<(Vec3, u32, f32)> = small.map(|(i, p)| (Vec3::from(p.at), i as u32, 3.0)).collect();
    // One that moves needs them everywhere.
    let moves = things.iter().any(|p| !p.scattered && shiny[p.kind] && !stays(p) && game.kinds[p.kind].body != Body::Trigger);
    for i in (0..buried.len()).filter(|i| !buried[*i]) {
        let rays = &met[i * WAYS..][..WAYS];
        let clear = rays.iter().flatten().map(|m| m.1).fold(1.5, f32::min);
        let near = |m: &&(u32, f32)| m.1 < 3.0 && (patches[m.0 as usize].smooth || moves && patches[m.0 as usize].normal.y > 0.7);
        if rays.iter().flatten().filter(near).count() > 2 {
            all.push((at(i), u32::MAX, clear));
        }
    }
    let start = first(game, room.level);
    let mut left: Vec<f32> = all.iter().map(|a| 1000.0 - a.0.distance(start)).collect();
    let mut chosen: Vec<(Vec3, u32)> = Vec::new();
    while chosen.len() < MIRRORS {
        let Some(best) = (0..all.len()).max_by(|a, b| (left[*a] * all[*a].2).total_cmp(&(left[*b] * all[*b].2))) else { break };
        // Two that are close to each other show the same.
        if left[best] * all[best].2 < 4.5 {
            break;
        }
        chosen.push((all[best].0, all[best].1));
        left.iter_mut().zip(&all).for_each(|(left, a)| {
            let far = a.0.distance(all[best].0);
            *left = if chosen.len() == 1 { far } else { left.min(far) };
        });
    }
    chosen
}

/// Where a pixel of such a picture looks: around from +x, and from above to below.
fn way(i: usize) -> Vec3 {
    let (around, down) = ((i % MIRROR[0]) as f32 + 0.5, (i / MIRROR[0]) as f32 + 0.5);
    let ((a, b), (c, d)) = ((around * 2.0 * PI / MIRROR[0] as f32).sin_cos(), (down * PI / MIRROR[1] as f32).sin_cos());
    Vec3::new(b * c, d, a * c)
}

impl Mirror {
    fn new(room: &Room, sources: &[Source], sun: Vec3, at: Vec3, but: u32) -> Self {
        let mut lamps = Vec::new();
        let hits = (0..MIRROR[0] * MIRROR[1])
            .map(|i| {
                let way = way(i);
                let Some((hit, far)) = room.cast(at, way, SKY * 0.9, but) else {
                    return Hit {
                        color: Vec3::ZERO,
                        glow: Vec3::ZERO,
                        by: NONE,
                        normal: Vec3::Y,
                        far: SKY,
                        sun: 0.0,
                        lamps: [0; 2],
                    };
                };
                let t = &room.all[hit as usize];
                // One sees both sides of what is as thin as paper.
                let normal = if t.normal.dot(way) > 0.0 { -t.normal } else { t.normal };
                let place = at + way * far + normal * 0.01;
                let s = surface(room.game, room.shapes, room.level, t, place);
                let first = lamps.len() as u32;
                lamps.extend(room.lamps(sources, place, normal, true));
                let sun = room.sunny(place, normal, sun);
                Hit { color: s.color, glow: s.glow, by: t.by, normal, far, sun, lamps: [first, lamps.len() as u32] }
            })
            .collect();
        Self { at, hits, lamps, texels: Vec::new(), new: false }
    }

    /// The picture in the light of this moment.
    fn picture(&self, sources: &[Source], soft: &impl Fn(Vec3, Vec3) -> Vec3, sky: Vec3, sun: Vec3, to_sun: Vec3) -> Vec<u16> {
        let one = |(i, h): (usize, &Hit)| {
            let way = way(i);
            if h.far == SKY {
                return real_sky(way, sky, sun, to_sun).extend(SKY).to_array();
            }
            let mut light = soft(self.at + way * h.far, h.normal) + sun * (h.sun * SUN);
            for (l, much) in &self.lamps[h.lamps[0] as usize..h.lamps[1] as usize] {
                light += sources[usize::from(*l)].used * *much;
            }
            let glow = h.glow * sources.get(usize::from(h.by)).map_or(Vec3::ONE, |s| s.used);
            (h.color * light + glow).extend(h.far).to_array()
        };
        let mut all: Vec<[f32; 4]> = self.hits.iter().enumerate().map(one).collect();
        let mut out = Vec::new();
        for level in 0..SHARP {
            out.extend(all.iter().flatten().map(|n| half(*n)));
            let wide = MIRROR[0] >> level;
            let mean = |i: usize| {
                let (x, y) = (i % (wide / 2) * 2, i / (wide / 2) * 2);
                let four = [0, 1, wide, wide + 1].map(|k| all[x + y * wide + k]);
                std::array::from_fn(|n| four.iter().map(|f| f[n]).sum::<f32>() / 4.0)
            };
            all = (0..all.len() / 4).map(mean).collect();
        }
        out
    }
}

/// The sky without clouds, as in shader.wgsl.
fn real_sky(way: Vec3, sky: Vec3, light: Vec3, to_sun: Vec3) -> Vec3 {
    let sun = way.dot(to_sun).max(0.0);
    let haze = sky.lerp(Vec3::splat(sky.dot(Vec3::new(0.3, 0.5, 0.2))) + light * 0.25, 0.65) * 1.25;
    let c = (sky * Vec3::new(0.45, 0.7, 1.0)).lerp(haze, (-5.0 * way.y.max(0.0)).exp());
    let c = c + light * (0.22 * sun.powi(8) + 0.6 * sun.powi(180));
    let down = (way.y / -0.15).clamp(0.0, 1.0);
    c.lerp(haze * Vec3::new(0.4, 0.37, 0.32), down * down * (3.0 - 2.0 * down))
}

/// What comes to a surface that faces this way.
fn side(seen: &Seen, n: Vec3) -> [f32; 4] {
    let n = n.to_array();
    let part = |axis: usize| &seen[axis * 2 + usize::from(n[axis] < 0.0)];
    [0, 1, 2, 3].map(|c| (0..3).map(|a| n[a] * n[a] * part(a)[c]).sum())
}

/// The same of a lamp.
fn comes(given: &Given, n: Vec3) -> Vec3 {
    (0..3).map(|a| given[a * 2 + usize::from(n[a] < 0.0)] * (n[a] * n[a])).sum()
}

/// What points have from others.
struct Fills {
    /// Those inside of things see nothing. Else walls would be dark near them.
    inside: Vec<(usize, Vec<usize>)>,
    /// A wall is lit by what is before it, and mixes that from the points around. Those right behind it have the light from the
    /// point before it, or the day would shine through thin walls: which side of which point, and from where.
    behind: Vec<(usize, usize, usize)>,
}

impl Fills {
    fn new(room: &Room, buried: &[bool], points: [usize; 3], step: f32, at: &impl Fn(usize) -> Vec3) -> Self {
        let mut behind = Vec::new();
        let strides = [1, points[0], points[0] * points[1]];
        for (i, s) in (0..buried.len()).flat_map(|i| (0..6).map(move |s| (i, s))) {
            let (place, most) = (i / strides[s / 2] % points[s / 2], points[s / 2]);
            if if s % 2 == 0 { place + 1 == most } else { place == 0 } {
                continue;
            }
            let next = if s % 2 == 0 { i + strides[s / 2] } else { i - strides[s / 2] };
            if !buried[next] && (buried[i] || room.cast(at(i), SIDES[s], step, u32::MAX).is_some()) {
                behind.push((i, s, next));
            }
        }
        Self { inside: neighbors(buried, points), behind }
    }

    fn all(&self, all: &mut [Seen]) {
        fill(all, &self.inside);
        let from: Vec<_> = self.behind.iter().map(|(_, s, from)| all[*from][*s]).collect();
        self.behind.iter().zip(from).for_each(|((i, s, _), from)| all[*i][*s] = from);
    }
}

/// From which neighbors those take the mean that have nothing themselves.
fn neighbors(buried: &[bool], [x, y, z]: [usize; 3]) -> Vec<(usize, Vec<usize>)> {
    let (mut buried, mut out) = (buried.to_vec(), Vec::new());
    for _ in 0..4 {
        let before = buried.clone();
        for i in (0..before.len()).filter(|i| before[*i]) {
            let (a, b, c) = (i % x, i / x % y, i / x / y);
            let next = [(a > 0, -1), (a + 1 < x, 1), (b > 0, -(x as isize)), (b + 1 < y, x as isize)];
            let next = next.into_iter().chain([(c > 0, -((x * y) as isize)), (c + 1 < z, (x * y) as isize)]);
            let from: Vec<_> = next.filter(|n| n.0).map(|n| i.wrapping_add_signed(n.1)).filter(|n| !before[*n]).collect();
            if !from.is_empty() {
                out.push((i, from));
                buried[i] = false;
            }
        }
    }
    out
}

fn fill<const N: usize>(all: &mut [[[f32; 4]; N]], fills: &[(usize, Vec<usize>)]) {
    for (i, from) in fills {
        let mean = |s: usize, n: usize| from.iter().map(|f| all[*f][s][n]).sum::<f32>() / from.len() as f32;
        all[*i] = std::array::from_fn(|s| std::array::from_fn(|n| mean(s, n)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::Keys;
    use crate::sim::Sim;
    use std::rc::Rc;

    const KINDS: &str = r##""floor": {"shape": "box 20 1 20", "color": "#808080", "body": "fixed"}, "red": {"shape": "box 1 8 20", "color": "#ff0000", "body": "fixed"},
        "slab": {"shape": "box 9 1 9", "color": "#ffffff", "body": "fixed"}, "side": {"shape": "box 1 9 9", "color": "#ffffff", "body": "fixed"},
        "lamp": {"shape": "sphere .1", "color": "#ffffff", "light": 8, "glow": 2, "body": "none"}"##;

    struct Scene(Rc<Game>, Sim, Bounce);

    fn scene(sun: &str, kinds: &str, level: &str, rules: &str) -> Scene {
        let json = format!(
            r#"{{"smolengine": 1, "name": "T", "look": {{"style": "real", "sun": {sun}}}, "kinds": {{{kinds}}}, "levels": {{"l": [{level}]}}}}"#
        );
        let game = Rc::new(Game::parse(&json, rules).map_err(|e| e.join("\n")).unwrap());
        let (sim, bounce) = (Sim::new(&game, 1, 0).unwrap(), Bounce::new(&game, &Shapes::new(&game), 0));
        let mut s = Scene(game, sim, bounce);
        s.after(0);
        s
    }

    fn whole(n: u16) -> f32 {
        if n == 0 { 0.0 } else { f32::from_bits((u32::from(n) + (112 << 10)) << 13) }
    }

    impl Scene {
        /// So many ticks later.
        fn after(&mut self, ticks: u32) {
            (0..ticks).for_each(|_| self.1.step(Keys::default()).unwrap());
            let w = self.1.world();
            self.2.relight(&self.0, &w, w.tick);
        }

        /// What the nearest point to a place has in one of the `BOXES`.
        fn at(&self, place: [f32; 3], which: usize) -> [f32; 4] {
            let b = &self.2;
            let [x, y, z] = ((Vec3::from(place) - b.low) / b.step).round().to_array().map(|n| n as usize);
            let i = x + b.points[0] * (y + b.points[1] * (which + BOXES * z));
            [0, 1, 2, 3].map(|n| whole(b.texels[i * 4 + n]))
        }

        /// What the first mirror shows on this way.
        fn shows(&self, way: [f32; 3]) -> [f32; 4] {
            let way = Vec3::from(way).normalize();
            let best =
                (0..MIRROR[0] * MIRROR[1]).max_by(|a, b| super::way(*a).dot(way).total_cmp(&super::way(*b).dot(way))).unwrap();
            [0, 1, 2, 3].map(|n| whole(self.2.mirrors[0].texels[best * 4 + n]))
        }
    }

    fn room(more: &str) -> String {
        let room = [[0, -4, 0], [0, 4, 0]].map(|at| format!(r#"{{"kind": "slab", "at": {at:?}}}"#));
        let walls = [([-4, 0, 0], 0), ([4, 0, 0], 0), ([0, 0, -4], 90), ([0, 0, 4], 90)]
            .map(|(at, turn)| format!(r#"{{"kind": "side", "at": {at:?}, "turn": {turn}}}"#));
        [&room[..], &walls].concat().join(",") + more
    }

    #[test]
    fn light_comes_back_in_the_color_of_what_it_met() {
        let (floor, red) = (r#"{"kind": "floor", "at": [0, -0.5, 0]}"#, r#"{"kind": "red", "at": [-5, 4, 0]}"#);
        let open = scene("[0, 1, 0]", KINDS, floor, "");
        let up = open.at([0.0, 1.0, 0.0], 2);
        assert!(up[3] > 0.96 && up[0] < 0.001, "{up:?}");
        let down = open.at([0.0, 1.0, 0.0], 3);
        assert!(down[0] > 0.06 && (down[0] - down[2]).abs() < 0.01, "{down:?}");
        // The sun shines on the wall from the right, and the wall is on the left.
        let wall = scene("[1, 0.5, 0]", KINDS, &format!("{floor}, {red}"), "");
        let left = wall.at([-3.5, 3.0, 0.0], 1);
        assert!(left[0] > left[1] + 0.2, "{left:?}");
        let right = wall.at([-3.5, 3.0, 0.0], 0);
        assert!(right[0] < left[0], "{right:?}");
        // The same wall is white under a red layer, or has a red picture of its own.
        let white =
            KINDS.replace(r##"20", "color": "#ff0000""##, r##"20", "color": "#ffffff", "layers": [{"color": "#ff0000"}]"##);
        let layer = scene("[1, 0.5, 0]", &white, &format!("{floor}, {red}"), "").at([-3.5, 3.0, 0.0], 1);
        assert!((0..3).all(|n| (layer[n] - left[n]).abs() < 0.05), "{layer:?} {left:?}");
        let high = white.replace(r##""#ff0000"}"##, r##""#ff0000", "high": [50, 60]}"##);
        let bare = scene("[1, 0.5, 0]", &high, &format!("{floor}, {red}"), "").at([-3.5, 3.0, 0.0], 1);
        assert!((bare[0] - bare[2]).abs() < 0.02, "{bare:?}");
    }

    #[test]
    fn a_closed_room_is_dark() {
        let b = scene("[1, 2, 0.5]", KINDS, &room(""), "");
        for which in 0..12 {
            let seen = b.at([0.0; 3], which);
            assert!(seen.iter().all(|n| *n < 0.02), "{seen:?}");
        }
    }

    #[test]
    fn lamps_bounce_as_bright_as_they_are_now() {
        let level = room(r#", {"kind": "red", "at": [-3, 0, 0]}, {"kind": "lamp", "at": [-1, 0, 0]}"#);
        let rules = r##"fn lamp_tick(g, me) {
            if tick() == 10 { me.bright = 0.5; }
            if tick() == 20 { me.color = "#0000ff"; }
            if tick() == 30 { me.color = "#ffffff"; me.bright = 1; me.y += 0.1; }
            if tick() == 40 { me.y += 2; }
            if tick() == 50 { me.y -= 2.1; }
            if tick() == 60 { remove(me); }
        }"##;
        let mut s = scene("[1, 2, 0.5]", KINDS, &level, rules);
        // What the white wall on the right gets from the left, and the red one from the right.
        let (wall, red) = (([2.5, 0.0, 0.0], 7), ([-2.0, 0.0, 0.0], 6));
        let first = s.at(wall.0, wall.1);
        assert!(first[0] > 0.05 && first[0] > first[1] * 1.3, "{first:?}");
        assert!(s.at(red.0, red.1)[2] > 0.02);
        s.after(15);
        let half = s.at(wall.0, wall.1);
        assert!((half[0] * 2.0 - first[0]).abs() < first[0] * 0.05, "{half:?} {first:?}");
        s.after(10);
        let blue = s.at(wall.0, wall.1);
        assert!(blue[0] == 0.0 && (blue[2] - half[2]).abs() < 0.01, "{blue:?}");
        s.after(10);
        assert!((s.at(wall.0, wall.1)[0] - first[0]).abs() < 0.01 && s.2.on.len() == 1, "one that hardly moved still counts");
        s.after(10);
        assert!(s.at(wall.0, wall.1) == [0.0; 4] && !s.2.shines(), "one that went away leaves nothing");
        s.after(10);
        assert!((s.at(wall.0, wall.1)[0] - first[0]).abs() < 0.01, "and it can come back");
        s.after(10);
        assert!(s.at(wall.0, wall.1) == [0.0; 4]);
    }

    #[test]
    fn what_glows_lights_what_is_near() {
        let kinds = format!(r##"{KINDS}, "sign": {{"shape": "box .2 1 1", "color": "#00ff00", "glow": 2, "body": "fixed"}}"##);
        let s = scene(
            "[0, 1, 0]",
            &kinds,
            &room(r#", {"kind": "sign", "at": [-3.4, 0, 0]}"#),
            "fn sign_tick(g, me) { if tick() == 5 { me.glow = 0; } }",
        );
        assert!(s.2.shines() && s.2.on.is_empty(), "it is no lamp, and still gives light");
        let (near, far) = (s.at([-2.0, 0.0, 0.0], 7), s.at([3.0, 0.0, 0.0], 7));
        assert!(near[1] > 0.05 && near[0] == 0.0 && far[1] < near[1] / 3.0, "{near:?} {far:?}");
        let mut s = s;
        s.after(10);
        assert!(s.at([-2.0, 0.0, 0.0], 7)[1] == 0.0);
    }

    #[test]
    fn mirrors_see_what_is_around_them() {
        let kinds = format!(r##"{KINDS}, "ball": {{"shape": "sphere .5", "metal": 1, "rough": 0.05, "body": "fixed"}}"##);
        let level = room(
            r#", {"kind": "red", "at": [-3, 0, 0]}, {"kind": "lamp", "at": [-1, 1, 0]}, {"kind": "ball", "at": [1, -1, 1]}"#,
        );
        let mut s = scene("[1, 2, 0.5]", &kinds, &level, "fn lamp_tick(g, me) { if tick() == 5 { remove(me); } }");
        assert!(s.2.mirrors[0].at == Vec3::new(1.0, -1.0, 1.0));
        let (red, white, lamp) = (s.shows([-1.0, 0.0, 0.0]), s.shows([1.0, 0.0, 0.0]), s.shows([-2.0, 2.0, -1.0]));
        assert!(red[0] > 0.1 && red[1] < red[0] / 10.0 && (red[3] - 3.5).abs() < 0.05, "{red:?}");
        assert!(white[1] > 0.1 && white[1] > white[0] / 2.0 && (white[3] - 2.5).abs() < 0.05, "{white:?}");
        assert!(lamp[1] > 1.9 && (lamp[3] - 2.9).abs() < 0.05, "{lamp:?}");
        // All of them have their new light soon.
        s.after(20);
        let gone = s.shows([-1.0, 0.0, 0.0]);
        assert!(gone[0] < red[0] / 4.0 && gone[3] == red[3], "{gone:?} {red:?}");
    }

    #[test]
    fn no_level_takes_long_or_breaks_it() {
        let many: Vec<_> =
            (0..4000).map(|i| format!(r#"{{"kind": "ball", "at": [{}, {}, {}]}}"#, i % 60, i / 1000, i / 60)).collect();
        let kinds = r##""ball": {"shape": "sphere .5", "body": "fixed", "metal": 1, "rough": 0.1}, "far": {"shape": "box 1 1 1", "body": "fixed"}, "none": {"body": "none"},
            "lamp": {"shape": "sphere .5", "body": "fixed", "light": 100, "glow": 1}"##;
        let far = r#"{"kind": "far", "at": [10000, 0, -10000]}, {"kind": "far", "at": [-10000, 10000, 0]}"#;
        let [long, high] = [[0, 0, 3000], [0, 3000, 0]]
            .map(|at| format!(r#"{{"kind": "far", "at": [0, 0, 0]}}, {{"kind": "far", "at": {at:?}}}"#));
        let lamps: Vec<_> =
            (0..400).map(|i| format!(r#"{{"kind": "lamp", "at": [{}, 6, {}]}}"#, i % 20 * 3, i / 20 * 3)).collect();
        let lamps = [many.join(","), lamps.join(",")].join(",");
        for level in [many.join(",").as_str(), &lamps, far, &long, &high, r#"{"kind": "none", "at": [0, 0, 0]}"#, ""] {
            let start = std::time::Instant::now();
            let b = scene("[1, 2, 0.5]", kinds, level, "").2;
            println!("{:?}, {} mirrors, {} sources in {:?}", b.points, b.mirrors.len(), b.sources.len(), start.elapsed());
            let count = b.points.iter().product::<usize>();
            assert!(count <= POINTS && b.texels.len() == count * BOXES * 4 && b.step.is_finite() && b.low.is_finite());
            assert!(b.points[0].max(b.points[1] * BOXES).max(b.points[2]) <= LONGEST && b.mirrors.len() <= MIRRORS);
            assert!(start.elapsed().as_secs() < 10);
        }
    }
}
