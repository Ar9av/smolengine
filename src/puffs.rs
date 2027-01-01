//! Smoke, fire, rain and grass. All of it is worked out from the tick, and nothing of it is part of the world.

use crate::mesh::{self, FOLLOWS, Mesh, Vertex};
use crate::sim::{Thing, World};
use crate::world::{Body, Game, Kind, hex, linear};
use rapier3d::glamx::{Mat4, Quat, Vec3};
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
    pub form: &'static Form,
    pub size: f32,
    pub color: [f32; 3],
}

#[derive(Debug)]
pub struct Form {
    pub name: &'static str,
    color: u32,
    /// How many at once, and how many seconds each lasts.
    many: u32,
    life: f32,
    /// How large at first and at the end.
    grows: [f32; 2],
    /// Speed up, to the sides, and how fast that changes downward.
    speed: [f32; 3],
    /// How far from the middle it begins.
    wide: f32,
    glow: f32,
    opacity: f32,
}

pub const FORMS: [Form; 5] = [
    Form {
        name: "smoke",
        color: 0x8a8a90,
        many: 26,
        life: 3.2,
        grows: [0.25, 1.3],
        speed: [1.3, 0.3, 0.1],
        wide: 0.15,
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
        glow: 0.0,
        opacity: 0.55,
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
    Ok(Emits { form, size, color: linear(color) })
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
    /// 0 is a soft ball, 1 is as lumpy as smoke.
    lumps: f32,
}

/// The puffs of this picture: first those that glow, then how many these are. In both parts, the furthest come first.
pub fn puffs(game: &Game, w: &World, now: u32, eye: Vec3, wet: bool) -> (Vec<f32>, usize) {
    let mut all: Vec<Puff> = Vec::new();
    let mut from: Vec<&Thing> = w.things.iter().filter(|t| t.alive && !game.kinds[t.kind].emits.is_empty()).collect();
    let far = |at: [f32; 3]| (Vec3::from(at) - eye).length_squared();
    from.sort_by(|a, b| far(a.at).total_cmp(&far(b.at)).then(a.id.cmp(&b.id)));
    for t in from {
        let size = t.paint.unwrap_or(game.kinds[t.kind].paint).looks[3];
        // What rules make smaller smokes less, and not at all at 0.
        for (n, e) in game.kinds[t.kind].emits.iter().enumerate() {
            if size > 0.0 && all.len() < MOST_PUFFS {
                all.extend(rising(t, n as u32, e, size, now));
            }
        }
    }
    all.extend((0..if wet { 0 } else { DROPS }).filter_map(|i| falling(game, w, now, eye, i)));
    all.sort_by(|a, b| {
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

fn rising(t: &Thing, n: u32, e: &Emits, size: f32, now: u32) -> impl Iterator<Item = Puff> {
    let (f, size) = (e.form, e.size * size);
    let (at, vel, id, color) = (Vec3::from(t.at), Vec3::from(t.vel), t.id, e.color);
    let life = (f.life * 60.0) as u32;
    (0..f.many).map(move |i| {
        // Each begins again and again, at its own time, and every time another way.
        let time = now + life * 8 + i * life / f.many;
        let (age, turn) = ((time % life) as f32 / 60.0, time / life);
        let [a, b, c, d] = dice(id * 8 + n, i, turn);
        let part = age / f.life;
        let around = Vec3::new((a * TAU).cos(), 0.0, (a * TAU).sin());
        // Large smoke rises higher, but not faster than it should.
        let up = f.speed[0] * (0.7 + 0.6 * c) * age - f.speed[2] * age * age / 2.0;
        let way = around * (f.wide * b.sqrt() + f.speed[1] * (0.4 + d) * age) + Vec3::Y * up;
        // It was given off where the thing was then.
        let at = at - vel * age + way * size;
        // It comes softly and goes softly.
        let shows = (part * 8.0).min(1.0) * (1.0 - part).min(0.6) / 0.6;
        let half = (f.grows[0] + (f.grows[1] - f.grows[0]) * part) * (0.8 + 0.4 * d) * size;
        Puff {
            at,
            size: [half; 2],
            color,
            glow: f.glow * (1.0 - 0.7 * part),
            opacity: f.opacity * shows,
            turn: b * TAU + age * (c - 0.5),
            lumps: f32::from(u8::from(f.grows[1] > 0.3 || f.glow > 0.0 && f.grows[0] > 0.2)),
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

/// One tuft of grass, 1 high: blades that lean out from its middle, each a narrow triangle. They face up like the ground, so they have its light.
pub fn tuft() -> Mesh {
    let mut m = Mesh::default();
    for i in 0..11 {
        let [a, b, c, d] = dice(i, 3, 1);
        let (way, base) = (a * TAU, Vec3::new(b - 0.5, 0.0, c - 0.5) * 0.7);
        let out = Vec3::new(way.cos(), 0.0, way.sin());
        let (side, high) = (Vec3::new(-out.z, 0.0, out.x) * 0.045, 0.55 + 0.45 * d);
        let top = base + out * (0.15 + 0.3 * b) + Vec3::Y * high;
        let middle = base + out * 0.06 + Vec3::Y * high * 0.5;
        // Darker where it comes out of the ground, as grass hides its own feet.
        for (at, shade) in
            [(base - side, 0.75), (base + side, 0.75), (middle - side * 0.8, 0.95), (middle + side * 0.8, 0.95), (top, 1.2)]
        {
            m.vertices.push(Vertex {
                at: at.into(),
                normal: [0.0, 1.0, 0.0],
                color: [shade, shade, shade, FOLLOWS],
                // The pattern of blades has no back side, in the shader.
                skin: [-1.0, BLADES, 0.9, 0.0],
                uv: [0.0; 2],
            });
        }
        m.indices.extend([0, 1, 2, 2, 1, 3, 2, 3, 4].map(|n| n + i * 5));
    }
    m
}

/// The number of their pattern in shader.wgsl.
const BLADES: f32 = 20.0;

/// Where tufts are, each with the sixteen numbers of a thing.
pub fn grass(game: &Game, w: &World, now: u32, eye: Vec3, sees: impl Fn(Vec3, f32) -> bool, out: &mut Vec<f32>) {
    let (steps, time) = ((MEADOW / APART) as i32, now as f32 / 60.0);
    // Nothing grows through floors and roads. What is higher hides it anyway.
    let sizes = |k: &Kind| mesh::parse(k.shape.as_ref().filter(|s| k.body == Body::Fixed && s.starts_with("box"))?).ok();
    let sizes: Vec<_> = game.kinds.iter().map(sizes).collect();
    let boxes: Vec<_> = (w.things.iter().filter(|t| t.alive))
        .filter_map(|t| Some((t, &sizes[t.kind].as_ref()?.1)))
        .filter(|(t, n)| (Vec3::from(t.at) - eye).length() < MEADOW + n.iter().sum::<f32>())
        .collect();
    for field in w.things.iter().filter(|t| t.alive && game.kinds[t.kind].grass > 0.0) {
        let (kind, pose) = (&game.kinds[field.kind], field.pose());
        let ground = kind.shape.as_ref().and_then(|s| mesh::parse(s).ok()).map(|s| s.1).unwrap_or_default();
        let color = linear(field.paint.unwrap_or(kind.paint).color);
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
            let p = pose.inverse_transform_point(Vec3::new(x, field.at[1], z));
            let y = match &kind.land {
                Some(land) => land.at(p.x, p.z),
                // A box, or a plane, which has no height.
                None if ground.len() == 2 => (p.x.abs() * 2.0 < ground[0] && p.z.abs() * 2.0 < ground[1]).then_some(0.0),
                None => (p.x.abs() * 2.0 < ground[0] && p.z.abs() * 2.0 < ground[2]).then_some(ground[1] / 2.0),
            };
            let Some(at) = y.map(|y| Vec3::new(x, field.at[1] + y, z)).filter(|at| sees(*at, 0.6)) else { continue };
            let covered = |(t, n): &(&Thing, &Vec<f32>)| {
                let p = t.pose().inverse_transform_point(at);
                t.id != field.id
                    && p.x.abs() * 2.0 < n[0]
                    && p.z.abs() * 2.0 < n[2]
                    && p.y < n[1] / 2.0
                    && p.y > -n[1] / 2.0 - kind.grass
            };
            if kind.land.as_ref().is_some_and(|land| land.flat(p.x, p.z) < 0.78 + 0.1 * u) || boxes.iter().any(covered) {
                continue;
            }
            // Wind goes over it in waves.
            let wind = (time * 1.7 + x * 0.35 + z * 0.2).sin() * 0.1 + (time * 3.1 + x * 1.3 + s * 6.0).sin() * 0.04;
            let turn = Quat::from_rotation_z(-wind) * Quat::from_rotation_y(u * TAU);
            let size = kind.grass * (0.6 + 0.7 * r) * (1.0 - 0.45 * far);
            let bright = 0.85 + 0.3 * t;
            out.extend([at.x, at.y - 0.02, at.z, 1.0, turn.x, turn.y, turn.z, turn.w]);
            out.extend([
                color[0] * bright * (0.9 + 0.3 * u),
                color[1] * bright,
                color[2] * bright,
                0.0,
                1.0,
                0.0,
                size * 0.9,
                size,
            ]);
        }
    }
}

/// The color of the water that the eye is in, if it is in any.
pub fn under(game: &Game, w: &World, eye: Vec3, half: &[Vec3]) -> Option<[f32; 3]> {
    w.things.iter().filter(|t| t.alive && game.kinds[t.kind].liquid > 0.0).find_map(|t| {
        let (p, half) = (t.pose().inverse_transform_point(eye), half[t.kind]);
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
        let all = |eye: Vec3| puffs(&s.shared.game, &s.world(), 90, eye, false);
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
        let dust = puffs(&s.shared.game, &s.world(), 90, Vec3::Z * 9.0, false).0;
        assert!(dust.chunks(16).filter(|p| p[0] < -2.0).count() > 9, "behind the ship");
    }

    #[test]
    fn rain_stops_at_roofs() {
        let kinds = r#""roof": { "shape": "box 8 1 8", "body": "fixed" }"#;
        let s = sim(r#""weather": "rain""#, kinds, r#"{ "kind": "roof", "at": [0, 4, 0] }"#);
        let drops = puffs(&s.shared.game, &s.world(), 90, Vec3::ZERO, false).0;
        let under = |p: &&[f32]| p[0].abs() < 4.0 && p[2].abs() < 4.0 && p[1] < 3.0;
        assert!(drops.len() / 16 > 800 && !drops.chunks(16).any(|p| under(&p)));
        assert!(puffs(&s.shared.game, &s.world(), 90, Vec3::ZERO, true).0.is_empty(), "none under water");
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
    fn mistakes_say_what_to_write() {
        for wrong in ["", "smok", "smoke x", "smoke 900", "smoke 1 #12345", "fire NaN"] {
            assert!(parse(wrong).unwrap_err().contains("must be one of smoke, fire, sparks, dust, spray"), "{wrong}");
        }
        assert_eq!(parse("smoke 2 #ffffff").map(|e| (e.size, e.color)), Ok((2.0, [1.0; 3])));
        let said = |kind: &str| {
            let json = format!(
                r#"{{ "smolengine": 1, "name": "t", "look": {{ "weather": "hail" }}, "kinds": {{ "a": {kind} }}, "levels": {{ "a": [] }} }}"#
            );
            Game::parse(&json, "").unwrap_err().join("\n")
        };
        let all = said(r#"{ "shape": "sphere 1", "body": "fixed", "grass": 1, "emits": 3 }"#);
        for part in ["kinds.a.grass: grows on hills, a box or a plane", "kinds.a.emits: \"\" must be one of", "look.weather"] {
            assert!(all.contains(part), "{all}");
        }
    }
}
