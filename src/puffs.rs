//! Smoke, fire, rain and grass. All of it is worked out from the tick, and nothing of it is part of the world.

use crate::mesh::{self, FOLLOWS, Mesh, Vertex};
use crate::sim::{Thing, World, hash};
use crate::world::{Body, Game, Kind, hex, linear};
use rapier3d::glamx::{Mat4, Quat, Vec3};
use rapier3d::math::Pose;
use std::collections::BTreeMap;
use std::f32::consts::TAU;

/// At once in one picture. The nearest come first.
const MOST_PUFFS: usize = 3000;
/// Drops or flakes around the camera, and the size of the box they fall in.
const DROPS: u32 = 1800;
const AROUND: Vec3 = Vec3::new(18.0, 11.0, 18.0);
/// How far from the camera grass grows, and how far its tufts are from each other.
const MEADOW: f32 = 28.0;
const APART: f32 = 0.38;

/// What a thing can give off.
#[derive(Clone, Copy, Debug)]
pub struct Emits {
    pub form: Form,
    pub size: f32,
    /// At first and at the end.
    pub colors: [[f32; 3]; 2],
    pub look: Look,
    /// Where the thing looks instead of up.
    pub ahead: bool,
    /// All at the same time when the thing comes, and never again.
    pub once: bool,
    /// It stays on what is below.
    pub lands: bool,
    /// How often it goes around the middle each second.
    pub spins: f32,
    /// How much the air holds it back: with 1 it gets no further than in its first second without air.
    pub slows: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Form {
    pub name: &'static str,
    pub color: u32,
    /// How many at once, and how many seconds each lasts.
    pub many: u32,
    pub life: f32,
    /// How large at first and at the end.
    pub grows: [f32; 2],
    /// Speed up, to the sides, and how fast that changes downward.
    pub speed: [f32; 3],
    /// How far from the middle it begins.
    pub wide: f32,
    /// How far it drifts to and fro.
    pub sways: f32,
    pub glow: f32,
    pub opacity: f32,
}

/// What one of them looks like, with its number in shader.wgsl.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    Ball = 0,
    Smoke = 1,
    Leaf = 2,
    /// Long in the direction in which it flies.
    Streak = 3,
}

pub const LOOKS: [(&str, Look); 4] =
    [("ball", Look::Ball), ("smoke", Look::Smoke), ("leaf", Look::Leaf), ("streak", Look::Streak)];

impl Emits {
    fn new(form: Form, size: f32, color: u32) -> Self {
        let look = match form.name {
            "leaves" => Look::Leaf,
            _ if form.grows[1] > 0.3 || form.glow > 0.0 && form.grows[0] > 0.2 => Look::Smoke,
            _ => Look::Ball,
        };
        Self { form, size, colors: [linear(color); 2], look, ahead: false, once: false, lands: false, spins: 0.0, slows: 0.0 }
    }
}

pub const FORMS: [Form; 8] = [
    Form {
        name: "smoke",
        color: 0x8a8a90,
        many: 26,
        life: 3.2,
        grows: [0.25, 1.3],
        speed: [1.3, 0.3, 0.1],
        wide: 0.15,
        sways: 0.0,
        glow: 0.0,
        opacity: 0.34,
    },
    Form {
        name: "fire",
        color: 0xff7a1e,
        many: 30,
        life: 0.8,
        grows: [0.42, 0.1],
        speed: [1.9, 0.25, 0.0],
        wide: 0.25,
        sways: 0.0,
        glow: 2.2,
        opacity: 0.5,
    },
    Form {
        name: "sparks",
        color: 0xffb050,
        many: 24,
        life: 1.1,
        grows: [0.05, 0.02],
        speed: [3.2, 1.4, 5.0],
        wide: 0.08,
        sways: 0.0,
        glow: 5.0,
        opacity: 1.0,
    },
    Form {
        name: "dust",
        color: 0xb8a58a,
        many: 18,
        life: 1.3,
        grows: [0.25, 1.0],
        speed: [0.5, 0.7, 0.3],
        wide: 0.3,
        sways: 0.0,
        glow: 0.0,
        opacity: 0.3,
    },
    Form {
        name: "spray",
        color: 0xe6f2ff,
        many: 40,
        life: 1.2,
        grows: [0.1, 0.35],
        speed: [5.0, 1.1, 9.0],
        wide: 0.1,
        sways: 0.0,
        glow: 0.0,
        opacity: 0.55,
    },
    Form {
        name: "mist",
        color: 0xc4ccd2,
        many: 16,
        life: 9.0,
        grows: [1.1, 2.0],
        speed: [0.04, 0.1, 0.0],
        wide: 3.0,
        sways: 0.0,
        glow: 0.0,
        opacity: 0.16,
    },
    Form {
        name: "embers",
        color: 0xff7a2a,
        many: 18,
        life: 3.5,
        grows: [0.035, 0.015],
        speed: [1.0, 0.2, 0.0],
        wide: 0.4,
        sways: 0.25,
        glow: 5.0,
        opacity: 1.0,
    },
    Form {
        name: "leaves",
        color: 0xc07a28,
        many: 14,
        life: 6.0,
        grows: [0.11, 0.11],
        speed: [-0.8, 0.1, 0.0],
        wide: 1.6,
        sways: 0.5,
        glow: 0.0,
        opacity: 1.0,
    },
];

/// Reads `smoke`, `smoke 2` or `smoke 2 #333333`.
pub fn parse(text: &str) -> Result<Emits, String> {
    let wrong = || {
        let names = FORMS.each_ref().map(|f| f.name).join(", ");
        format!(
            "\"{}\" must be one of {names}, then a size if it is not 1, then a color, like \"smoke 2 #555555\"",
            text.chars().take(40).collect::<String>()
        )
    };
    let mut words = text.split_whitespace();
    let form = words.next().and_then(|name| FORMS.iter().find(|f| f.name == name)).ok_or_else(wrong)?;
    let (mut size, mut color) = (1.0, form.color);
    for word in words {
        match hex(word) {
            Some(new) => color = new,
            None => size = word.parse().ok().filter(|n| (0.05..=50.0).contains(n)).ok_or_else(wrong)?,
        }
    }
    Ok(Emits::new(*form, size, color))
}

/// Four numbers from 0 to 1 that always belong to the same four.
fn dice(a: u32, b: u32, c: u32) -> [f32; 4] {
    let mut h = a.wrapping_mul(0x9e37_79b9) ^ b.wrapping_mul(0x85eb_ca6b) ^ c.wrapping_mul(0xc2b2_ae35);
    [0; 4].map(|_| {
        h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
        h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
        h ^= h >> 15;
        (h >> 8) as f32 / 16_777_216.0
    })
}

/// One soft spot that always faces the camera: sixteen numbers as in shader.wgsl.
struct Puff {
    at: Vec3,
    /// Half its size across and upward.
    size: [f32; 2],
    color: [f32; 3],
    glow: f32,
    opacity: f32,
    turn: f32,
    /// The number of a `Look`, and below 0 for a drop.
    lumps: f32,
}

/// The puffs of this picture: first those that glow, then how many these are. In both parts, the furthest come first.
/// `beams`: where each begins, where it goes, and its numbers as in shader.wgsl.
pub fn puffs(game: &Game, w: &World, now: u32, eye: Vec3, wet: bool, beams: &[(Vec3, Vec3, [f32; 12])]) -> (Vec<f32>, usize) {
    let mut all: Vec<Puff> = Vec::new();
    let mut from = w.of(game, |k| !k.emits.is_empty());
    let far = |at: [f32; 3]| (Vec3::from(at) - eye).length_squared();
    crate::sort::sort_by(&mut from, |a, b| far(a.at).total_cmp(&far(b.at)).then(a.id.cmp(&b.id)));
    for t in from {
        let size = t.paint.unwrap_or(game.kinds[t.kind].paint).looks[3];
        // What rules make smaller smokes less, and not at all at 0.
        for (n, e) in game.kinds[t.kind].emits.iter().enumerate() {
            if size > 0.0 && all.len() < MOST_PUFFS {
                all.extend(rising(w, t, n as u32, e, size, now, eye));
            }
        }
    }
    let fog = w.show.scene(game, 2, now)[0];
    beams.iter().for_each(|(at, way, l)| all.extend(beam(*at, *way, l, fog)));
    all.extend((0..if wet { 0 } else { DROPS }).filter_map(|i| falling(game, w, now, eye, i)));
    crate::sort::sort_by(&mut all, |a, b| {
        let far = |p: &Puff| (p.at - eye).length_squared();
        (b.glow > 0.0).cmp(&(a.glow > 0.0)).then(far(b).total_cmp(&far(a)))
    });
    let bright = all.iter().filter(|p| p.glow > 0.0).count();
    let numbers = all.iter().flat_map(|p| {
        let ([r, g, b], [wide, high]) = (p.color, p.size);
        [p.at.x, p.at.y, p.at.z, 1.0, p.turn, p.lumps, 0.0, 0.0, r, g, b, p.glow, p.opacity, 0.0, wide, high]
    });
    (numbers.collect(), bright)
}

/// What one sees of a beam in fog: soft balls from its lamp on, each larger than the last by the same part, so all overlap alike.
fn beam(at: Vec3, way: Vec3, l: &[f32; 12], fog: f32) -> impl Iterator<Item = Puff> {
    const BALLS: i32 = 24;
    const FIRST: f32 = 0.08;
    let (reach, wide, color) = (l[3] * 0.7, (1.0 / (l[11] * l[11]) - 1.0).sqrt().clamp(0.01, 2.0), [l[4], l[5], l[6]]);
    (0..BALLS).map(move |i| {
        let half = FIRST * (1.0 + reach * wide / FIRST).powf((i as f32 + 0.5) / BALLS as f32);
        let far = (half - FIRST) / wide;
        let opacity = (1.0 - far / reach) * (reach / fog).min(0.5) * 0.03;
        Puff { at: at + way * far, size: [half; 2], color, glow: 2.0, opacity, turn: 0.0, lumps: 0.0 }
    })
}

fn rising(w: &World, t: &Thing, n: u32, e: &Emits, size: f32, now: u32, eye: Vec3) -> impl Iterator<Item = Puff> {
    /// So far below the thing they can land.
    const DEEP: f32 = 30.0;
    let (e, f, size) = (*e, e.form, e.size * size);
    let (at, vel, id, turned) = (Vec3::from(t.at), Vec3::from(t.vel), t.id, t.pose().rotation);
    let life = ((f.life * 60.0) as u32).max(1);
    let old = (now - w.stood.min(now)).saturating_sub(t.made);
    let deep = if e.lands { w.free(at.into(), (at - Vec3::Y * DEEP).into()) * DEEP } else { f32::INFINITY };
    (0..if e.once && old >= life { 0 } else { f.many }).map(move |i| {
        // Each begins again and again, at its own time, and every time another way.
        let time = if e.once { old } else { now + life * 8 + i * life / f.many };
        let (age, turn) = ((time % life) as f32 / 60.0, time / life);
        let [a, b, c, d] = dice(id * 8 + n, i, turn);
        let part = age / f.life;
        // What bursts fills a ball, and does not fly as its skin.
        let [rises, out] = if e.once { [1.3 * c, 1.4 * d] } else { [0.7 + 0.6 * c, 0.4 + d] };
        let (rises, out) = (f.speed[0] * rises, f.speed[1] * out);
        let way = |age: f32| {
            let (z, x) = ((a + e.spins * age) * TAU).sin_cos();
            let goes = if e.slows > 0.0 { (1.0 - (-e.slows * age).exp()) / e.slows } else { age };
            let (out, up) = (f.wide * b.sqrt() + out * goes, rises * goes);
            let way = if e.ahead { turned * Vec3::new(x * out, z * out, up) } else { Vec3::new(x * out, up, z * out) };
            way - Vec3::Y * f.speed[2] * age * age / 2.0
        };
        // Large smoke rises higher, but not faster than it should.
        let (fast, falls) = (if e.ahead { 0.0 } else { rises }, f.speed[2].max(1e-3));
        let moves = age.min((fast + (fast * fast + 2.0 * falls * deep / size).sqrt()) / falls);
        let sway = Vec3::new((age * 1.9 + c * TAU).sin(), 0.0, (age * 1.3 + d * TAU).sin()) * f.sways;
        // It was given off where the thing was then.
        let at = at - vel * age + (way(moves) + sway) * size;
        // It comes softly and goes softly, unless all of it comes at once.
        let shows = if e.once { 1.0 } else { (part * 8.0).min(1.0) } * (1.0 - part).min(0.6) / 0.6;
        let half = (f.grows[0] + (f.grows[1] - f.grows[0]) * part) * (0.8 + 0.4 * d) * size;
        let (mut long, mut turn) = ([half; 2], b * TAU + age * (c - 0.5));
        match e.look {
            // Leaves turn over as they fall.
            Look::Leaf => long[1] *= 0.25 + 0.75 * (age * 3.0 + a * TAU).sin().abs(),
            // As long as the way of a thirtieth of a second. The sides are those of `puff_vs`.
            Look::Streak => {
                let to = (eye - at).normalize_or_zero();
                let right = (Vec3::Y.cross(to) + Vec3::X * 1e-5).normalize();
                let goes = (way(moves) - way((moves - 1.0 / 30.0).max(0.0))) * size;
                let [x, y] = [right, to.cross(right)].map(|side| goes.dot(side));
                (long[0], turn) = (half + x.hypot(y), y.atan2(x));
            }
            _ => {}
        }
        Puff {
            at,
            size: long,
            color: std::array::from_fn(|k| e.colors[0][k] + (e.colors[1][k] - e.colors[0][k]) * part),
            glow: f.glow * (1.0 - 0.7 * part),
            opacity: f.opacity * shows,
            turn,
            lumps: e.look as u8 as f32,
        }
    })
}

/// One drop or flake. The same ones fall in every box of the world, so they stay where they are when the camera moves.
fn falling(game: &Game, w: &World, now: u32, eye: Vec3, i: u32) -> Option<Puff> {
    let snow = match game.look.weather {
        Weather::None => return None,
        Weather::Snow => true,
        Weather::Rain => false,
    };
    let [a, b, c, d] = dice(i, 7, 7);
    let time = now as f32 / 60.0;
    let speed = if snow { 1.1 + 0.6 * d } else { 15.0 + 4.0 * d };
    let sway = if snow { Vec3::new((time * 0.9 + a * TAU).sin(), 0.0, (time * 0.7 + b * TAU).cos()) * 0.6 } else { Vec3::ZERO };
    let p = Vec3::new(a, b, c) * AROUND - Vec3::Y * (speed * time % AROUND.y) + sway;
    let low = eye - AROUND / 2.0;
    let wrap = |p: f32, low: f32, size: f32| low + (p - low).rem_euclid(size);
    let at = Vec3::new(wrap(p.x, low.x, AROUND.x), wrap(p.y, low.y, AROUND.y), wrap(p.z, low.z, AROUND.z));
    // Under a roof it is dry.
    let above = at.with_y(low.y + AROUND.y + 20.0);
    (w.free(above.into(), at.into()) >= 1.0).then(|| Puff {
        at,
        size: if snow { [0.045; 2] } else { [0.008, 0.4] },
        color: if snow { [0.95; 3] } else { [0.62, 0.68, 0.76] },
        glow: 0.0,
        opacity: if snow { 0.9 } else { 0.5 },
        turn: 0.0,
        lumps: if snow { 0.0 } else { -1.0 },
    })
}

/// What falls from the sky.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Weather {
    None,
    Rain,
    Snow,
}

/// One tuft of grass, 1 high: blades that lean out from its middle, each a narrow triangle. They face up like the ground, so they have
/// its light. In a `thin` one there are only the first few, and simpler.
pub fn tuft(thin: bool) -> Mesh {
    let mut m = Mesh::default();
    for i in 0..if thin { LASTING } else { 11 } {
        let [a, b, c, d] = dice(i, 3, 1);
        let (way, base) = (a * TAU, Vec3::new(b - 0.5, 0.0, c - 0.5) * 0.7);
        let out = Vec3::new(way.cos(), 0.0, way.sin());
        let (side, high) = (Vec3::new(-out.z, 0.0, out.x) * 0.045, 0.55 + 0.45 * d);
        let top = base + out * (0.15 + 0.3 * b) + Vec3::Y * high;
        let middle = base + out * 0.06 + Vec3::Y * high * 0.5;
        // Darker where it comes out of the ground, as grass hides its own feet.
        let all = [(base, -1.0, 0.75), (base, 1.0, 0.75), (middle, -0.8, 0.95), (middle, 0.8, 0.95), (top, 0.0, 1.2)];
        let from = m.vertices.len() as u32;
        for (at, part, shade) in all.into_iter().filter(|c| !thin || c.0 != middle) {
            let side = side * part;
            m.vertices.push(Vertex {
                at: (at + side).into(),
                normal: [0.0, 1.0, 0.0],
                color: [shade, shade, shade, FOLLOWS],
                // The pattern of blades has no back side, in the shader. One more: this blade is not in the thin tuft.
                skin: [-1.0, BLADES + f32::from(u8::from(i >= LASTING)), 0.9, 0.0],
                // Which way is its side.
                uv: [side.x, side.z],
            });
        }
        let corners: &[u32] = if thin { &[0, 1, 2] } else { &[0, 1, 2, 2, 1, 3, 2, 3, 4] };
        m.indices.extend(corners.iter().map(|n| n + from));
    }
    m
}

/// The number of their pattern in shader.wgsl.
const BLADES: f32 = 20.0;
/// So many blades of a tuft are there from far away too.
const LASTING: u32 = 4;

/// Where grass grows.
struct Field<'a> {
    game: &'a Game,
    at: &'a Thing,
    kind: &'a Kind,
    pose: Pose,
    ground: Vec<f32>,
    color: [f32; 3],
}

/// Nothing grows through floors and roads. What is higher hides it anyway.
type Boxes<'a> = Vec<(&'a Thing, Vec<f32>)>;

fn fields<'a>(game: &'a Game, w: &'a World, eye: Vec3, reach: f32) -> (Vec<Field<'a>>, Boxes<'a>) {
    let sizes = |k: &Kind| mesh::parse(k.shape.as_ref().filter(|s| k.body == Body::Fixed && s.starts_with("box"))?).ok();
    let sizes: Vec<_> = game.kinds.iter().map(sizes).collect();
    let boxes = (w.of(game, |k| k.body == Body::Fixed).into_iter())
        .filter_map(|t| Some((t, sizes[t.kind].as_ref()?.1.clone())))
        .filter(|(t, n)| (Vec3::from(t.at) - eye).length() < reach + n.iter().sum::<f32>())
        .collect();
    let field = |t: &'a Thing| {
        let kind = &game.kinds[t.kind];
        let ground = kind.shape.as_ref().and_then(|s| mesh::parse(s).ok()).map(|s| s.1).unwrap_or_default();
        Field { game, at: t, kind, pose: t.pose(), ground, color: linear(t.paint.unwrap_or(kind.paint).color) }
    };
    (w.of(game, |k| k.grass > 0.0).into_iter().map(field).collect(), boxes)
}

impl Field<'_> {
    /// How high the ground is here. None: beside it.
    fn high(&self, x: f32, z: f32) -> Option<f32> {
        let (p, ground) = (self.pose.inverse_transform_point(Vec3::new(x, self.at.at[1], z)), &self.ground);
        let y = match &self.kind.land {
            Some(land) => land.at(p.x, p.z),
            // A box, or a plane, which has no height.
            None if ground.len() == 2 => (p.x.abs() * 2.0 < ground[0] && p.z.abs() * 2.0 < ground[1]).then_some(0.0),
            None => (p.x.abs() * 2.0 < ground[0] && p.z.abs() * 2.0 < ground[2]).then_some(ground[1] / 2.0),
        };
        y.map(|y| self.at.at[1] + y)
    }

    /// Whether it grows there: not where it is steep, and not under one of the boxes.
    fn free<'b>(&self, at: Vec3, u: f32, mut boxes: impl Iterator<Item = &'b (&'b Thing, Vec<f32>)>) -> bool {
        let p = self.pose.inverse_transform_point(Vec3::new(at.x, self.at.at[1], at.z));
        let steep =
            self.kind.land.as_ref().is_some_and(|land| land.flat(p.x, p.z) < 0.78 + 0.1 * u || !land.free(p.x, p.z, 0.3 * u));
        let flat = || self.kind.land.as_ref().map_or(1.0, |land| land.flat(p.x, p.z));
        !steep
            && !self.game.hidden(self.kind, [p.x, at.y, p.z], flat())
            && !boxes.any(|(t, n)| {
                let p = t.pose().inverse_transform_point(at);
                t.id != self.at.id
                    && p.x.abs() * 2.0 < n[0]
                    && p.z.abs() * 2.0 < n[2]
                    && p.y < n[1] / 2.0
                    && p.y > -n[1] / 2.0 - self.kind.grass
            })
    }

    /// The color of one tuft.
    fn paint(&self, t: f32, u: f32) -> [f32; 3] {
        let (color, bright) = (self.color, 0.85 + 0.3 * t);
        [color[0] * bright * (0.9 + 0.3 * u), color[1] * bright, color[2] * bright]
    }
}

/// Where tufts are in the style `toy`, each with the sixteen numbers of a thing.
pub fn grass(game: &Game, w: &World, now: u32, eye: Vec3, sees: impl Fn(Vec3, f32) -> bool, out: &mut Vec<f32>) {
    let (steps, time) = ((MEADOW / APART) as i32, now as f32 / 60.0);
    let (fields, boxes) = fields(game, w, eye, MEADOW);
    for field in fields {
        let middle = [eye.x, eye.z].map(|n| (n / APART).round() as i32);
        for (a, b) in (-steps..=steps).flat_map(|a| (-steps..=steps).map(move |b| (a, b))) {
            let id = [middle[0] + a, middle[1] + b];
            // Most of it is behind the camera, or to its sides.
            let about = Vec3::new(id[0] as f32 * APART, eye.y - 2.5, id[1] as f32 * APART);
            if a * a + b * b > steps * steps || !sees(about, 5.0) {
                continue;
            }
            let far = libm::hypotf(a as f32, b as f32) / steps as f32;
            let [r, s, t, u] = dice(id[0] as u32, id[1] as u32, 5);
            // It gets thinner far away, and does not end in a line.
            if r < (far - 0.45) * 1.9 {
                continue;
            }
            let (x, z) = ((id[0] as f32 + s - 0.5) * APART, (id[1] as f32 + t - 0.5) * APART);
            let Some(at) = field.high(x, z).map(|y| Vec3::new(x, y, z)).filter(|at| sees(*at, 0.6)) else { continue };
            if !field.free(at, u, boxes.iter()) {
                continue;
            }
            // Wind goes over it in waves.
            let wind = (time * 1.7 + x * 0.35 + z * 0.2).sin() * 0.1 + (time * 3.1 + x * 1.3 + s * 6.0).sin() * 0.04;
            let turn = Quat::from_rotation_z(-wind) * Quat::from_rotation_y(u * TAU);
            let size = field.kind.grass * (0.6 + 0.7 * r) * (1.0 - 0.45 * far);
            let [red, green, blue] = field.paint(t, u);
            out.extend([at.x, at.y - 0.02, at.z, 1.0, turn.x, turn.y, turn.z, turn.w]);
            out.extend([red, green, blue, 0.0, 1.0, 0.0, size * 0.9, size]);
        }
    }
}

/// The grass of the style `real` reaches so far, and lies in squares of so many tufts on each side.
const REACH: f32 = 70.0;
const SIDE: i32 = 12;
/// Further away than this tufts are thin. In shader.wgsl the blades that these do not have are gone a little before.
const THIN: f32 = 14.0;
/// So many squares are remembered.
const SQUARES: usize = 4000;

/// Squares of grass that were worked out before: for a thing, those tufts that last and those that do not, and a square. The first
/// number follows from all that they depend on, so it only saves time.
#[derive(Default)]
pub struct Meadow(BTreeMap<Square, (u64, Vec<f32>)>);

type Square = (u32, bool, [i32; 2]);

impl Meadow {
    /// The tufts around the eye in the style `real`: first whole ones, then thin ones. Gives the number of the whole ones. The shader
    /// makes each smaller until it is gone at its own distance, and moves it in the wind.
    pub fn grass(&mut self, game: &Game, w: &World, eye: Vec3, sees: impl Fn(Vec3, f32) -> bool, out: &mut Vec<f32>) -> u32 {
        let (wide, from) = (APART * SIDE as f32, out.len());
        let (fields, boxes) = fields(game, w, eye, REACH);
        let squares = |x: f32, z: f32, r: f32| {
            [(x, eye.x), (z, eye.z)].map(|(n, e)| {
                let side = |n: f32| (n.clamp(e - REACH, e + REACH) / wide).floor() as i32;
                side(n - r)..=side(n + r)
            })
        };
        let mut over: BTreeMap<[i32; 2], Vec<usize>> = BTreeMap::new();
        for (i, (t, n)) in boxes.iter().enumerate() {
            let [a, b] = squares(t.at[0], t.at[2], n.iter().map(|n| n * n).sum::<f32>().sqrt() / 2.0 + APART);
            a.for_each(|x| b.clone().for_each(|z| over.entry([x, z]).or_default().push(i)));
        }
        if self.0.len() > SQUARES {
            self.0.clear();
        }
        let mut thin = Vec::new();
        for field in &fields {
            let [a, b] = squares(eye.x, eye.z, REACH);
            for square in a.flat_map(|x| b.clone().map(move |z| [x, z])) {
                let [x, z] = square.map(|n| n as f32 * wide);
                let near = libm::hypotf((x - eye.x).max(eye.x - x - wide).max(0.0), (z - eye.z).max(eye.z - z - wide).max(0.0));
                let (x, z) = (x + wide / 2.0, z + wide / 2.0);
                let middle = Vec3::new(x, field.high(x, z).unwrap_or(field.at.at[1]), z);
                if near > REACH || !sees(middle, 6.0) {
                    continue;
                }
                let over = over.get(&square).map_or(&[][..], |all| all);
                let sign = field.sign(over.iter().map(|i| &boxes[*i]));
                for lasts in [true, false].into_iter().filter(|lasts| *lasts || near < THIN) {
                    let known = self.0.entry((field.at.id, lasts, square)).or_default();
                    if known.0 != sign {
                        *known = (sign, field.square(square, lasts, &|| over.iter().map(|i| &boxes[*i])));
                    }
                    let many = known.1.as_chunks::<16>().0.partition_point(|t| t[11] > near);
                    if near < THIN { &mut *out } else { &mut thin }.extend(&known.1[..many * 16]);
                }
            }
        }
        let whole = (out.len() - from) / 16;
        out.extend(thin);
        whole as u32
    }
}

impl Field<'_> {
    /// Another number when the ground, its color or one of the boxes over it changes. Never 0.
    fn sign<'b>(&self, boxes: impl Iterator<Item = &'b (&'b Thing, Vec<f32>)>) -> u64 {
        let mut all = Vec::new();
        for t in std::iter::once(self.at).chain(boxes.map(|b| b.0)) {
            let pose = t.pose();
            all.extend([t.id, t.kind as u32]);
            all.extend(t.at.iter().chain(&pose.rotation.to_array()).chain(&self.color).map(|n| n.to_bits()));
        }
        hash(&all.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<_>>()) | 1
    }

    /// The tufts of a square, those first that last longest. A few are seen from far away.
    fn square<'b, B: Iterator<Item = &'b (&'b Thing, Vec<f32>)>>(
        &self,
        [a, b]: [i32; 2],
        lasts: bool,
        boxes: &dyn Fn() -> B,
    ) -> Vec<f32> {
        let mut all = Vec::new();
        for id in (0..SIDE * SIDE).map(|i| [a * SIDE + i % SIDE, b * SIDE + i / SIDE]) {
            let [r, s, t, u] = dice(id[0] as u32, id[1] as u32, 5);
            let reach = 10.0 + (REACH - 10.0) * r * r * r;
            let (x, z) = ((id[0] as f32 + s) * APART, (id[1] as f32 + t) * APART);
            let Some(y) = Some(()).filter(|()| lasts == (reach > THIN)).and_then(|()| self.high(x, z)) else { continue };
            if !self.free(Vec3::new(x, y, z), u, boxes()) {
                continue;
            }
            // It has the light of the ground, so it must face the same way.
            let p = self.pose.inverse_transform_point(Vec3::new(x, y, z));
            let [dx, dz] = self.kind.land.as_ref().and_then(|land| land.slope(p.x, p.z)).unwrap_or_default();
            let up = self.pose.rotation * Vec3::new(-dx, 1.0, -dz).normalize();
            let turn = Quat::from_rotation_y(u * TAU);
            let size = self.kind.grass * (0.6 + 0.7 * r);
            let [red, green, blue] = self.paint(t, u);
            all.push([
                x,
                y - 0.02,
                z,
                1.0,
                turn.x,
                turn.y,
                turn.z,
                turn.w,
                red,
                green,
                blue,
                reach,
                up.x,
                up.z,
                size * 0.9,
                size,
            ]);
        }
        crate::sort::sort_by(&mut all, |a, b| b[11].total_cmp(&a[11]));
        all.concat()
    }
}

/// The color of the water that the eye is in, if it is in any.
pub fn under(game: &Game, w: &World, eye: Vec3, half: &[Vec3]) -> Option<[f32; 3]> {
    w.of(game, |k| k.liquid > 0.0).into_iter().find_map(|t| {
        let (p, half) = (t.pose().inverse_transform_point(eye), half[t.kind]);
        if let Some(land) = &game.kinds[t.kind].river {
            let wet = land.water(p.x, p.z).is_some_and(|top| p.y < top) && land.at(p.x, p.z).is_some_and(|low| p.y > low);
            return wet.then(|| linear(t.paint.unwrap_or(game.kinds[t.kind].paint).color));
        }
        let flat = game.kinds[t.kind].shape.as_ref().is_some_and(|s| s.starts_with("plane"));
        let inside = p.x.abs() < half.x && p.z.abs() < half.z && if flat { p.y < 0.0 } else { p.y.abs() < half.y };
        inside.then(|| linear(t.paint.unwrap_or(game.kinds[t.kind].paint).color))
    })
}

/// Whether a place is in the picture, or up to so far beside it.
pub fn in_view(view: Mat4) -> impl Fn(Vec3, f32) -> bool {
    move |at, more| {
        let p = view * at.extend(1.0);
        p.w > 0.1 - more && p.x.abs() < p.w * 1.08 + more && p.y.abs() < p.w * 1.15 + more * 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{play::Keys, sim::Sim};
    use std::rc::Rc;

    fn sim(look: &str, kinds: &str, things: &str) -> Sim {
        let json = format!(
            r##"{{ "smolengine": 1, "name": "t", "look": {{ {look} }}, "kinds": {{ {kinds} }}, "levels": {{ "a": [ {things} ] }} }}"##
        );
        let s = Sim::new(&Rc::new(Game::parse(&json, "").unwrap_or_else(|e| panic!("{e:?}"))), 1, 0).unwrap();
        s.step(Keys::default()).unwrap();
        s
    }

    #[test]
    fn smoke_rises_and_leaves_a_trail() {
        let kinds =
            r#""fire": { "emits": ["fire", "smoke 2"] }, "ship": { "shape": "box 1 1 1", "body": "moving", "emits": "dust" }"#;
        let s = sim("", kinds, r#"{ "kind": "fire", "at": [0, 0, 0] }"#);
        let all = |eye: Vec3| puffs(&s.shared.game, &s.world(), 90, eye, false, &[]);
        let (numbers, bright) = all(Vec3::Z * 9.0);
        assert_eq!((numbers.len() / 16, bright), (56, 30), "fire shines and smoke does not");
        let highest = numbers.chunks(16).map(|p| p[1]).fold(0.0, f32::max);
        assert!((3.0..12.0).contains(&highest), "{highest}");
        assert!(numbers.iter().all(|n| n.is_finite()));
        // The furthest first, as the near ones lie over them.
        let far: Vec<f32> =
            numbers.chunks(16).take(bright).map(|p| (Vec3::new(p[0], p[1], p[2]) - Vec3::Z * 9.0).length()).collect();
        assert!(far.is_sorted_by(|a, b| a >= b));
        assert_eq!(all(Vec3::Z * 9.0), all(Vec3::Z * 9.0));
        let s = sim("", kinds, r#"{ "kind": "ship", "at": [0, 0, 0] }"#);
        s.shared.world.borrow_mut().things[0].vel = [10.0, 0.0, 0.0];
        let dust = puffs(&s.shared.game, &s.world(), 90, Vec3::Z * 9.0, false, &[]).0;
        assert!(dust.chunks(16).filter(|p| p[0] < -2.0).count() > 9, "behind the ship");
    }

    #[test]
    fn rain_stops_at_roofs() {
        let kinds = r#""roof": { "shape": "box 8 1 8", "body": "fixed" }"#;
        let s = sim(r#""weather": "rain""#, kinds, r#"{ "kind": "roof", "at": [0, 4, 0] }"#);
        let drops = puffs(&s.shared.game, &s.world(), 90, Vec3::ZERO, false, &[]).0;
        let under = |p: &&[f32]| p[0].abs() < 4.0 && p[2].abs() < 4.0 && p[1] < 3.0;
        assert!(drops.len() / 16 > 800 && !drops.chunks(16).any(|p| under(&p)));
        assert!(puffs(&s.shared.game, &s.world(), 90, Vec3::ZERO, true, &[]).0.is_empty(), "none under water");
    }

    #[test]
    fn leaves_fall_embers_rise_and_mist_lies() {
        let heights = |emits: &str| {
            let s = sim("", &format!(r#""a": {{ "emits": "{emits}" }}"#), r#"{ "kind": "a", "at": [0, 0, 0] }"#);
            let all = puffs(&s.shared.game, &s.world(), 300, Vec3::Z * 30.0, false, &[]).0;
            let y = |t: &[f32; 16]| t[1];
            let all = all.as_chunks::<16>().0;
            (all.iter().map(y).fold(0.0, f32::min), all.iter().map(y).fold(0.0, f32::max))
        };
        let (leaves, embers, mist) = (heights("leaves"), heights("embers"), heights("mist"));
        assert!(leaves.0 < -3.0 && leaves.1 <= 0.0, "{leaves:?}");
        assert!(embers.0 >= 0.0 && embers.1 > 2.0, "{embers:?}");
        assert!(mist.0 >= 0.0 && mist.1 < 1.0, "{mist:?}");
    }

    #[test]
    fn own_ones_fly_land_and_end_as_they_say() {
        let own = |more: &str, tick: u32| {
            let kinds = format!(
                r##""floor": {{ "shape": "box 40 1 40", "body": "fixed" }}, "a": {{ "emits": {{ "many": 50, "life": 2, "opacity": 1 {more} }} }}"##
            );
            let s = sim("", &kinds, r#"{ "kind": "floor", "at": [0, -3.5, 0] }, { "kind": "a", "at": [0, 0, 0], "turn": 90 }"#);
            s.step(Keys::default()).unwrap();
            puffs(&s.shared.game, &s.world(), tick, Vec3::Z * 30.0, false, &[]).0.as_chunks::<16>().0.to_vec()
        };
        let ends = |all: &[[f32; 16]], k: usize| {
            (all.iter().map(|p| p[k]).fold(f32::MAX, f32::min), all.iter().map(|p| p[k]).fold(f32::MIN, f32::max))
        };
        let ahead = own(r#", "up": 9, "side": 0, "falls": 0, "ahead": true"#, 600);
        assert!(ends(&ahead, 0).1 > 8.0 && ends(&ahead, 1).1.abs() < 1.0, "it looks toward +x");
        let falls = r#", "up": 4, "side": 2, "falls": 12"#;
        assert!(ends(&own(falls, 600), 1).0 < -6.0 && ends(&own(&format!("{falls}, \"lands\": true"), 600), 1).0 > -3.1);
        let once = format!("{falls}, \"once\": true");
        assert_eq!([1, 60, 119, 125].map(|tick| own(&once, tick).len()), [50, 50, 50, 0]);
        // From white to black, and a streak is long where it flies: up, which is a quarter turn.
        let colors = own(r##", "color": ["#ffffff", "#000000"]"##, 600);
        assert!(ends(&colors, 8).0 < 0.1 && ends(&colors, 8).1 > 0.9);
        let streaks = own(r#", "look": "streak", "up": 20, "side": 0, "falls": 0, "size": [0.1, 0.1]"#, 600);
        assert!(streaks.iter().filter(|p| p[14] > 0.5 && p[15] < 0.13 && (p[4] - TAU / 4.0).abs() < 0.1).count() > 40);
    }

    #[test]
    fn grass_grows_beside_the_road_only() {
        let kinds = r#""field": { "shape": "box 40 1 40", "body": "fixed", "grass": 0.5 }, "road": { "shape": "box 4 .2 40", "body": "fixed" }"#;
        let s = sim("", kinds, r#"{ "kind": "field", "at": [0, 0, 0] }, { "kind": "road", "at": [0, 0.5, 0], "turn": 90 }"#);
        let mut out = Vec::new();
        grass(&s.shared.game, &s.world(), 0, Vec3::Y * 3.0, |_, _| true, &mut out);
        let tufts: Vec<&[f32]> = out.chunks(16).collect();
        assert!(tufts.len() > 2000, "{}", tufts.len());
        assert!(tufts.iter().all(|t| t[2].abs() >= 2.0 && t[0].abs() <= 20.0 && (t[1] - 0.48).abs() < 0.01));
    }

    #[test]
    fn a_meadow_reaches_far_and_remembers_its_squares() {
        let kinds = r#""field": { "shape": "box 200 1 200", "body": "fixed", "grass": 0.5 }, "road": { "shape": "box 4 .2 200", "body": "fixed" }"#;
        let at = |z: f32| {
            sim(
                "",
                kinds,
                &format!(r#"{{ "kind": "field", "at": [0, 0, 0] }}, {{ "kind": "road", "at": [0, 0.5, {z}], "turn": 90 }}"#),
            )
        };
        let see = |known: &mut Meadow, z: f32, x: f32| {
            let (s, mut out) = (at(z), Vec::new());
            let whole = known.grass(&s.shared.game, &s.world(), Vec3::new(x, 3.0, 0.0), |_, _| true, &mut out);
            (whole, out)
        };
        let mut known = Meadow::default();
        let first = see(&mut known, 0.0, 0.0);
        let far = |t: &[f32]| t[0].hypot(t[2]);
        let tufts = first.1.as_chunks::<16>().0;
        assert!(tufts.iter().any(|t| far(t) > 60.0) && tufts.iter().all(|t| t[2].abs() >= 2.0));
        // Thin ones are only where the shader has already taken the other blades away.
        assert!(first.0 > 500 && tufts[first.0 as usize..].iter().all(|t| far(t) >= THIN));
        // What it remembers is never wrong: not from another place, and not when the road has moved.
        for (z, x) in [(0.0, 9.0), (8.0, 9.0), (0.0, 0.0)] {
            assert!(see(&mut known, z, x) == see(&mut Meadow::default(), z, x), "{z} {x}");
        }
        assert!(see(&mut known, 0.0, 0.0) == first && see(&mut known, 8.0, 0.0) != first);
    }

    #[test]
    fn mistakes_say_what_to_write() {
        for wrong in ["", "smok", "smoke x", "smoke 900", "smoke 1 #12345", "fire NaN"] {
            assert!(
                parse(wrong).unwrap_err().contains("must be one of smoke, fire, sparks, dust, spray, mist, embers, leaves"),
                "{wrong}"
            );
        }
        assert_eq!(parse("smoke 2 #ffffff").map(|e| (e.size, e.colors)), Ok((2.0, [[1.0; 3]; 2])));
        let said = |kind: &str| {
            let json = format!(
                r#"{{ "smolengine": 1, "name": "t", "look": {{ "weather": "hail" }}, "kinds": {{ "a": {kind} }}, "levels": {{ "a": [] }} }}"#
            );
            Game::parse(&json, "").unwrap_err().join("\n")
        };
        let all = said(r#"{ "shape": "sphere 1", "body": "fixed", "grass": 1, "emits": 3 }"#);
        let wrong = said(r#"{ "emits": { "like": "smok", "many": 900, "sise": 1, "look": "bal" } }"#);
        for part in
            ["a.emits.like: unknown form \"smok\", did you mean", "many: must be a number from 1 to 400", "\"sise\"", "\"bal\""]
        {
            assert!(wrong.contains(part), "{part}: {wrong}");
        }
        for part in ["kinds.a.grass: grows on hills, a box or a plane", "kinds.a.emits: \"\" must be one of", "look.weather"] {
            assert!(all.contains(part), "{all}");
        }
    }
}
