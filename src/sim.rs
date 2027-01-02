//! The simulation. `World` is a plain value: copy it to take a snapshot, put the copy back to rewind.
//! Same build, same start and same keys give exactly the same world.

use crate::aim::Aim;
use crate::broken::Part;
use crate::figure::Motion;
use crate::forces::{Car, along};
use crate::land::{self, Land};
use crate::limp::Limp;
use crate::mesh;
use crate::play::Keys;
use crate::route::Way;
use crate::rules::{HIT, LEAVE, Rules, Shared};
use crate::sow::{Grown, Near};
use crate::mind::Thought;
use crate::soft::{AVOIDS, PARTS};
use crate::stance::{Climb, Mood};
use crate::things::Things;
use crate::timeline::{Run, hash_runs};
use crate::world::{Body, Game, Kind, Paint, Place, Value, linear};
use rapier3d::parry::query::{
    ContactManifold, DefaultQueryDispatcher, PersistentQueryDispatcher, Ray, ShapeCastOptions, cast_shapes, contact, distance,
};
use rapier3d::prelude::*;
use std::cell::{Cell, Ref};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

pub(crate) const DT: f32 = 1.0 / crate::play::TICKS_PER_SECOND as f32;
/// Things this close count as touching. It must be larger than the gap a character keeps.
pub(crate) const TOUCH: f32 = 0.03;
const GAP: f32 = 0.01;
/// More than this means a rule creates things without end.
pub(crate) const MOST_THINGS: usize = 10_000;
pub(crate) const CHARACTER_MASS: f32 = 80.0;
/// The highest step a character walks up.
pub(crate) const STEP: f32 = 0.3;
/// A jump still counts this many ticks after the feet left the ground, or when the key went down this many ticks too early.
const FORGIVING: u32 = 6;
/// How far up a surface must face to be walked on: 45 degrees.
const WALKABLE: f32 = 0.7;

/// SplitMix64. The whole generator is one number, so it lives inside a snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rng(pub u64);

impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// In `0.0..1.0`.
    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// FNV-1a. Compares two runs; it is not for security.
pub fn hash(bytes: &[u8]) -> u64 {
    hash_more(0xcbf2_9ce4_8422_2325, bytes)
}

fn hash_more(so_far: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(so_far, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

/// The way out of `b` for `a`, and how far apart they are (below 0 when they overlap). `None` when further than `within`.
/// On very wide floors each of the physics engine's answers is sometimes a long way out, sideways or down through the floor.
/// So when one is longer than `a` itself, this asks for the others too and takes the shortest.
fn way_out(a: (&Pose, &dyn Shape), b: (&Pose, &dyn Shape), within: f32) -> Option<(Vector, f32)> {
    let ask = |a: (&Pose, &dyn Shape), b: (&Pose, &dyn Shape)| {
        let mut found: Vec<ContactManifold<(), ()>> = Vec::new();
        let between = b.0.inverse() * *a.0;
        DefaultQueryDispatcher.contact_manifolds(&between, b.1, a.1, within, &mut found, &mut None).ok()?;
        let deepest = found.iter().filter_map(|m| {
            // Seen from the part that was met, if it has several.
            let away = m.subshape_pos1().map_or(m.local_n1, |p| p.rotation * m.local_n1);
            Some((away, m.find_deepest_contact()?.dist))
        });
        deepest.min_by(|a, b| a.1.total_cmp(&b.1)).map(|n| (b.0.rotation * n.0, n.1))
    };
    let mut out = ask(a, b)?;
    if out.1 < -2.0 * a.1.compute_local_bounding_sphere().radius {
        let turned = ask(b, a).map(|n| (-n.0, n.1));
        let simple = contact(b.0, b.1, a.0, a.1, within).ok().flatten().map(|c| (c.normal1, c.dist));
        out = [turned, simple].into_iter().flatten().fold(out, |best, n| if n.1 > best.1 { n } else { best });
    }
    (out.1 < within).then_some(out)
}

/// The speed that lifts a character by exactly `height`. The usual formula, the root of 2 * gravity * height, is for smooth
/// time: in ticks it comes out lower, because gravity already slows the first one.
pub fn leap(gravity: f32, height: f32) -> f32 {
    let slower = gravity * DT;
    // It rises for this many ticks: the smallest n with n * (n + 1) >= 2 * height / (slower * DT).
    let n = ((0.25 + 2.0 * height / (slower * DT)).sqrt() - 0.5).ceil().max(1.0);
    height / (n * DT) + slower * (n + 1.0) / 2.0
}

/// Too steep to walk on, but still facing up.
fn is_steep(away: Vector) -> bool {
    (0.15..=WALKABLE).contains(&away.y)
}

/// Something a character met while moving.
struct Hit {
    away: Vector,
    other: ColliderHandle,
    /// Whether the character can stand on it.
    holds: bool,
}

/// What a character can bump into, seen from its shape.
pub(crate) struct Space<'a> {
    pub physics: &'a PhysicsWorld,
    pub filter: QueryFilter<'a>,
    pub shape: &'a dyn Shape,
}

impl Space<'_> {
    /// Everything closer than `within`: how to get away from it, what it is, and how far it is (below 0 when overlapping).
    pub fn near(&self, pose: &Pose, within: f32) -> Vec<(Vector, ColliderHandle, f32)> {
        let queries = self.physics.query_pipeline_with_filter(self.filter);
        let area = self.shape.compute_aabb(pose).loosened(within);
        let near = queries.intersect_aabb_conservative(area).filter_map(|(handle, other)| {
            let (away, distance) = way_out((pose, self.shape), (other.position(), other.shape()), within)?;
            Some((away, handle, distance))
        });
        near.collect()
    }

    /// Moves the pose out of everything it overlaps, deepest first, and notes what it met.
    fn push_out(&self, pose: &mut Pose, hits: &mut Vec<Hit>) {
        for _ in 0..8 {
            let deepest = self.near(pose, GAP).into_iter().filter(|n| n.2 < GAP - 1e-4).min_by(|a, b| a.2.total_cmp(&b.2));
            let Some((away, other, distance)) = deepest else { return };
            // Straight up on ground that can be walked on, or a character would creep down every slope.
            // Straight back from a steep slope, or it would be pushed up the slope. Up again between two that face each other.
            let holds = away.y > WALKABLE || self.wedged(pose, away);
            let way = match away.y {
                _ if holds => Vector::Y,
                y if y > 0.0 => Vector::new(away.x, 0.0, away.z).normalize(),
                _ => away,
            };
            pose.translation += way * ((GAP - distance) / away.dot(way));
            hits.push(Hit { away, other, holds });
        }
    }

    /// Whether another steep side faces this one, so that the character rests between them.
    fn wedged(&self, pose: &Pose, away: Vector) -> bool {
        let opposite = |o: Vector| is_steep(o) && o.x * away.x + o.z * away.z < 0.0;
        is_steep(away) && self.near(pose, GAP * 4.0).iter().any(|n| opposite(n.0))
    }

    /// Where a blocked character ends up if what blocks it is a low step with room on top.
    /// ponytail: faster than its own radius per tick (24 units per second for .4) it cannot tell a step from a wall, so it stops.
    fn step_up(&self, from: &Pose, flat: Vector) -> Option<Pose> {
        let area = self.shape.compute_aabb(from);
        let (dir, half) = (flat.normalize_or_zero(), area.half_extents());
        let reach = dir.x.abs() * half.x + dir.z.abs() * half.z + 0.05;
        let mut above = from.translation + dir * reach + flat;
        above.y = area.mins.y + STEP;
        let (_, hit) = self.physics.cast_ray_and_get_normal(&Ray::new(above, -Vector::Y), STEP, true, self.filter)?;
        let mut up = *from;
        up.translation += flat + Vector::Y * (STEP - hit.time_of_impact + GAP);
        // At 0 the ray began inside something, which is then no step.
        let step = hit.time_of_impact > 0.0 && hit.normal.y > WALKABLE && flat.length() < half.min_element();
        (step && self.near(&up, GAP).iter().all(|n| n.2 >= 0.0)).then_some(up)
    }
}

/// A thing, where it was before it moved, and how fast.
pub(crate) type Was = (usize, [f32; 3], [f32; 3]);

/// The physics shape of each kind. It comes from the same text as the picture, so the two cannot disagree.
pub type Shapes = Vec<Option<SharedShape>>;

pub fn shapes(game: &Game) -> Shapes {
    let one = |k: &Kind| match (&k.land, &k.river) {
        (Some(land), _) => land.shape(),
        (_, Some(land)) => {
            let piece = |(top, deep): &([[f32; 3]; 4], f32)| {
                let points = top.iter().flat_map(|p| [0.0, *deep].map(|d| Vector::new(p[0], p[1] - d, p[2])));
                Some((Pose::IDENTITY, SharedShape::convex_hull(&points.collect::<Vec<_>>())?))
            };
            let all: Vec<_> = land.rivers().iter().filter_map(piece).collect();
            (!all.is_empty()).then(|| SharedShape::compound(all))
        }
        _ => solid(k),
    };
    game.kinds.iter().map(one).collect()
}

/// What others touch of a kind that is no land: its shape, or its parts.
pub(crate) fn solid(k: &Kind) -> Option<SharedShape> {
    if k.solid.is_empty() {
        return shape(k.shape.as_ref()?);
    }
    let all: Vec<_> = k.solid.iter().filter_map(|(pose, part)| Some((*pose, shape(part)?))).collect();
    (!all.is_empty()).then(|| SharedShape::compound(all))
}

pub(crate) fn shape(text: &str) -> Option<SharedShape> {
    let (name, n) = mesh::parse(text).ok()?;
    let points = |list: &[[f32; 3]]| SharedShape::convex_hull(&list.iter().map(|p| Vector::from(*p)).collect::<Vec<_>>());
    // One walks through the leaves of a plant, but not through its trunk.
    if let Some(wide) = crate::tree::trunk(name, n[0]) {
        return Some(SharedShape::cylinder(n[0] / 2.0, wide));
    }
    match name {
        "box" => Some(SharedShape::cuboid(n[0] / 2.0, n[1] / 2.0, n[2] / 2.0)),
        "sphere" => Some(SharedShape::ball(n[0])),
        "capsule" => Some(SharedShape::capsule_y(n[1] / 2.0 - n[0], n[0])),
        "cylinder" => Some(SharedShape::cylinder(n[1] / 2.0, n[0])),
        "cone" => Some(SharedShape::cone(n[1] / 2.0, n[0])),
        // A floor with no thickness lets fast things through, so it reaches down a little.
        "plane" => {
            let (x, z) = (n[0] / 2.0, n[1] / 2.0);
            points(&[0.0, -0.1].map(|y| [[-x, y, -z], [x, y, -z], [x, y, z], [-x, y, z]]).concat())
        }
        "cloth" => Some(SharedShape::cuboid(n[0] / 2.0, n[1] / 2.0, 0.02)),
        "sheet" => Some(SharedShape::cuboid(n[0] / 2.0, 0.02, n[1] / 2.0)),
        "ring" => Some(SharedShape::cylinder(0.1, n[0] + n[1] / 2.0)),
        // Everything inside the cloth that one could wrap around it. Something too thin for that is a cylinder.
        "turned" => {
            let (high, wide) = n.as_chunks::<2>().0.iter().fold((0.0_f32, 0.0_f32), |(h, w), p| (h.max(p[1]), w.max(p[0])));
            let whole = |s: &SharedShape| {
                let half = s.compute_local_aabb().half_extents();
                half.x > wide * 0.9 && half.y > high * 0.9 && half.z > wide * 0.9
            };
            points(&mesh::turned_body(&n)).filter(whole).or_else(|| Some(SharedShape::cylinder(high, wide)))
        }
        _ => points(&mesh::shape(text).ok()?.vertices.iter().map(|v| v.at).collect::<Vec<_>>()),
    }
}

/// A move that starts and ends slowly.
#[derive(Clone, Debug)]
pub(crate) struct Glide {
    from: [f32; 3],
    to: [f32; 3],
    pub(crate) start: u32,
    ticks: u32,
}

/// How long the parts of a burst fly, a flash shines, a squash swings and the camera shakes.
pub const SPARKS: u32 = 45;
pub const FLASH: u32 = 8;
pub const SQUASH: u32 = 30;
pub const SHAKE: u32 = 24;
/// Bursts in the air at once. When there are more, the oldest goes out.
const MOST_BURSTS: usize = 40;

/// What is only there to be seen. Rules cannot read it, so it is not part of the world's hash.
#[derive(Clone, Debug, Default)]
pub struct Show {
    /// When, where, and of which kind.
    pub bursts: Vec<(u32, [f32; 3], usize)>,
    /// When, and how far the camera moves.
    pub shake: Option<(u32, f32)>,
    /// What rules changed about the looks in `SCENE`.
    pub scene: [Option<Fade>; 8],
    /// What was said with `win`.
    pub said: String,
    /// Which way the camera of each player looks, if it turns with what it follows, in degrees.
    pub turn: [Option<f32>; 2],
    /// How far up it looks. Only in games that ask where players point.
    pub tilt: [Option<f32>; 2],
    /// The loops that are on, by the thing they come from and the number of the sound: how high, and how loud. What sounds is always
    /// worked out from this, so nothing goes on after a rewind, a new start or a new level.
    pub loops: BTreeMap<(Option<u32>, usize), [f32; 2]>,
    /// How loud rules want each group of sounds.
    pub volumes: [Option<f32>; crate::world::MOST_GROUPS],
    /// Where rules want the camera of each player.
    pub shot: [Option<Shot>; 2],
    /// What lines of the HUD said last that move when they change, and when that was.
    pub stirred: Vec<((usize, u32), String, Option<u32>)>,
}

/// The camera on its way: an eye and what it looks at. `None` is where the game has it, which can move.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub from: Option<[[f32; 3]; 2]>,
    pub to: Option<[[f32; 3]; 2]>,
    pub start: u32,
    pub ticks: u32,
    /// How much of the way a timeline says that it is, instead.
    pub fixed: Option<f32>,
}

impl Shot {
    /// From 0 to 1, slow where it begins and ends.
    pub fn part(&self, now: u32) -> f32 {
        if let Some(part) = self.fixed {
            return part;
        }
        let t = (now.saturating_sub(self.start) as f32 / self.ticks.max(1) as f32).min(1.0);
        if self.ticks == 0 { 1.0 } else { t * t * (3.0 - 2.0 * t) }
    }
}

/// A change of the scene that takes some time.
#[derive(Clone, Copy, Debug)]
pub struct Fade {
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub start: u32,
    pub ticks: u32,
}

/// What `look` can change, in the order of `Show::scene`.
pub const SCENE: [&str; 8] = ["sky", "sunlight", "fog", "exposure", "contrast", "saturation", "focus", "tint"];
/// The largest number of each. Those with 0 are colors.
pub const MOST_SCENE: [f32; 8] = [0.0, 0.0, 10000.0, 16.0, 2.0, 2.0, 10000.0, 0.0];

/// A focus as it is kept: 1 by how far away it is, so that 0, which is sharp everywhere, is the same as very far away.
pub fn focus(far: f32) -> f32 {
    if far > 0.0 { 1.0 / far.max(0.1) } else { 0.0 }
}

impl Show {
    /// The shot that a player sees, until the camera is back where the game has it.
    pub fn shot(&self, player: usize, now: u32) -> Option<Shot> {
        self.shot[player].filter(|s| s.to.is_some() || s.part(now) < 1.0)
    }

    /// One of the looks in `SCENE` at a tick.
    pub fn scene(&self, game: &Game, which: usize, now: u32) -> [f32; 3] {
        if let Some(f) = &self.scene[which] {
            let part = (now.saturating_sub(f.start) as f32 / f.ticks.max(1) as f32).min(1.0);
            return [0, 1, 2].map(|n| f.from[n] + (f.to[n] - f.from[n]) * part);
        }
        match which {
            0 => linear(game.look.sky),
            1 => linear(game.look.sunlight),
            2 => [game.look.fog; 3],
            7 => linear(game.look.tint),
            6 => [focus(game.look.film[3]); 3],
            _ => [game.look.film[which - 3]; 3],
        }
    }
}

#[derive(Clone, Debug)]
pub struct Thing {
    /// Never used twice in one run.
    pub id: u32,
    pub kind: usize,
    pub alive: bool,
    pub(crate) started: bool,
    pub at: [f32; 3],
    pub vel: [f32; 3],
    /// Degrees around the up axis.
    pub turn: f32,
    /// The full rotation, for things that tumble.
    pub rot: Option<[f32; 4]>,
    pub grounded: bool,
    /// What a character stands on.
    pub ride: Option<u32>,
    /// The last tick on which a character stood, until it jumps or a rule throws it or puts it elsewhere.
    pub stood: Option<u32>,
    /// When the key of a `jump` went down, and which control it is, until it is used.
    asked: Option<(u32, usize)>,
    /// The tick of its last `jump`.
    pub jumped: Option<u32>,
    pub fields: Vec<Value>,
    pub(crate) glide: Option<Glide>,
    /// When it last flashed, and when and to which height it was squashed. Only to be seen.
    pub flash: Option<u32>,
    pub squash: Option<(u32, f32)>,
    /// Which movement of its model it shows. Only to be seen.
    pub motion: Motion,
    /// Which of the stances of its kind it is in, if that has any, and the edge that it climbs over.
    pub(crate) mood: Option<Mood>,
    pub(crate) climb: Option<Climb>,
    /// What it chose to do.
    pub(crate) mind: Option<Thought>,
    /// The movement with events, or with a way of its own, that it does: since which tick, which one, and whether it stays as it ends.
    pub(crate) deed: Option<(u32, usize, bool)>,
    /// If it looks different from its kind.
    pub paint: Option<Paint>,
    /// The way it is on, if it goes somewhere with `route`.
    pub(crate) way: Option<Way>,
    /// The pedals and the steering wheel, for this tick.
    pub(crate) drive: Option<[f32; 3]>,
    /// It flies where `shoot` sent it, so nobody points at it.
    pub(crate) shot: bool,
    /// It lies there as `limp` left it. Its rules do not move it.
    pub(crate) limp: bool,
    /// The tick in which it came, without those that menus took. Only what is drawn asks for that.
    pub(crate) made: u32,
    pub(crate) body: Option<RigidBodyHandle>,
    pub(crate) soft: Option<SoftBodyHandle>,
    /// Where something fixed was when the physics engine last heard of it.
    told: Option<([f32; 3], f32)>,
    /// What it is a piece of.
    pub part: Option<Part>,
    /// For how many ticks nothing happened to it, see `Things`.
    pub(crate) calm: u8,
}

impl Thing {
    /// Something soft has no direction of its own, as its points say how it lies.
    pub fn pose(&self) -> Pose {
        if self.soft.is_some() {
            return Pose::from_translation(self.at.into());
        }
        let rotation = self.rot.map_or_else(|| Rotation::from_rotation_y(self.turn.to_radians()), Rotation::from_array);
        Pose::from_parts(self.at.into(), rotation)
    }

    /// Whether it is as it was put there.
    pub(crate) fn is_still(&self, p: &Place) -> bool {
        let still = self.vel == [0.0; 3] && self.rot.is_none() && self.glide.is_none();
        still && (self.at, self.turn, self.paint) == (p.at, p.turn, p.paint) && self.fields == p.fields
    }

    /// Whether nothing happens to it unless somebody writes to it. Its tick rule is another question.
    fn idle(&self, k: &Kind) -> bool {
        let still = match k.body {
            Body::Fixed => self.told == Some((self.at, self.turn)),
            Body::None => self.vel == [0.0; 3] && self.glide.is_none(),
            _ => false,
        };
        // Lamps are looked for among all of their kind, or among what is awake.
        let plain = k.paint.looks[1] > 0.0 || self.paint.is_none_or(|p| p.looks[1] <= 0.0);
        still && plain && self.started && k.figure.is_none() && k.mind.is_none()
    }
}

/// All of the physics state. Leaving any of it out of a snapshot makes a replay drift.
pub(crate) struct Physics(pub(crate) PhysicsWorld);

impl Clone for Physics {
    fn clone(&self) -> Self {
        let p = &self.0;
        Self(PhysicsWorld {
            gravity: p.gravity,
            integration_parameters: p.integration_parameters,
            islands: p.islands.clone(),
            broad_phase: p.broad_phase.clone(),
            narrow_phase: p.narrow_phase.clone(),
            bodies: p.bodies.clone(),
            colliders: p.colliders.clone(),
            impulse_joints: p.impulse_joints.clone(),
            multibody_joints: p.multibody_joints.clone(),
            soft_bodies: p.soft_bodies.clone(),
            ccd_solver: p.ccd_solver.clone(),
            ..PhysicsWorld::default()
        })
    }
}

impl Physics {
    /// Moves a character's body at once, without waiting for the next physics step.
    pub(crate) fn place(&mut self, body: RigidBodyHandle, pose: Pose) {
        let Some(b) = self.0.bodies.get_mut(body) else { return };
        b.set_position(pose, false);
        for c in b.colliders().to_vec() {
            self.0.colliders[c].set_position(pose);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Over {
    Won,
    Lost(String),
}

#[derive(Clone)]
pub struct World {
    pub tick: u32,
    pub rng: Rng,
    pub level: usize,
    pub next_level: Option<usize>,
    pub over: Option<Over>,
    /// The values of the game's own fields, in the order they are declared.
    pub game: Vec<Value>,
    /// What rules saved by name.
    pub slots: crate::saved::Slots,
    pub things: Things,
    pub show: Show,
    /// Where each of two players points.
    pub aim: [Option<Aim>; 2],
    /// When this level began.
    pub entered: u32,
    pub(crate) next_id: u32,
    /// The id of the first thing of this level. The others of its list follow. Only for pictures.
    pub first: u32,
    /// The ids of all hills.
    lands: Vec<u32>,
    /// How many sleeping things the last questions had to look at, so that rules cannot ask without end.
    pub(crate) looked: Cell<u64>,
    /// Ticks in which a menu stopped the game.
    pub(crate) stood: u32,
    /// The squares of wide hills that the physics engine knows.
    tiles: BTreeMap<[usize; 2], ColliderHandle>,
    /// What grows on them around the players.
    pub(crate) grown: Grown,
    /// Which places are there that come and go.
    pub(crate) near: Near,
    /// The number of the next thing that is made, if it had one before.
    pub(crate) again: Option<u32>,
    /// Effects, and with `true` the waits of `ready`: of which thing, and the ticks at which they end, the last one last.
    pub(crate) waits: BTreeMap<(u32, bool, String), Vec<u32>>,
    /// What `after` put off: when, for which thing, and the name of the rule.
    pub(crate) later: Vec<(u32, u32, String)>,
    /// The timelines that are under way, and the one whose rule runs now.
    pub(crate) runs: Vec<Run>,
    pub(crate) scene: Option<u32>,
    /// How many ticks a timeline that is skipped is ahead of the world.
    pub(crate) ahead: u32,
    /// What things were told in this tick: which thing, the name of its rule, and a value for it.
    pub(crate) told: Vec<(u32, String, Option<Value>)>,
    /// The tick, and the places looked at in it to find ways.
    pub(crate) searched: (u32, usize),
    pub(crate) cars: Vec<Car>,
    /// The ids of those that touch now, if one of the two has a rule for the beginning or the end of that.
    touches: BTreeSet<(u32, u32)>,
    /// How everything turned before this tick, in games where things break.
    spins: Vec<(usize, Vector)>,
    pub(crate) limps: Vec<Limp>,
    /// Layers of figures that have moments: of which thing, since when, and which.
    pub(crate) deeds: Vec<(u32, u32, usize)>,
    /// The menu that is open, and whether the game waits until one of its buttons is pressed.
    pub menu: Option<(usize, bool)>,
    pub(crate) physics: Physics,
}

// Many worlds will run at once on different threads, so nothing in one may be tied to a thread.
const _: () = {
    const fn sendable<T: Send>() {}
    sendable::<World>();
};

impl World {
    pub(crate) fn new(game: &Game, shapes: &Shapes, seed: u64, level: usize) -> Result<Self, String> {
        let mut w = Self {
            tick: 0,
            rng: Rng(seed),
            level,
            next_level: None,
            over: None,
            game: game.fields.iter().map(|f| f.1.clone()).collect(),
            slots: BTreeMap::new(),
            things: Things::default(),
            show: Show::default(),
            aim: [None; 2],
            entered: 0,
            next_id: 1,
            first: 1,
            lands: Vec::new(),
            looked: Cell::new(0),
            stood: 0,
            tiles: BTreeMap::new(),
            grown: Grown::default(),
            near: Near::default(),
            again: None,
            waits: BTreeMap::new(),
            later: Vec::new(),
            runs: Vec::new(),
            scene: None,
            ahead: 0,
            told: Vec::new(),
            searched: (0, 0),
            cars: Vec::new(),
            touches: BTreeSet::new(),
            spins: Vec::new(),
            limps: Vec::new(),
            deeds: Vec::new(),
            menu: None,
            physics: Physics(PhysicsWorld::default()),
        };
        w.enter(game, shapes, level)?;
        Ok(w)
    }

    /// How a level begins, with all places that would come and go.
    pub(crate) fn whole(game: &Game, shapes: &Shapes, level: usize) -> Result<Self, String> {
        let mut w = Self::new(game, shapes, 1, level)?;
        w.come(game, shapes, true, true)?;
        Ok(w)
    }

    /// Replaces every thing with those of a level. Game fields stay.
    fn enter(&mut self, game: &Game, shapes: &Shapes, level: usize) -> Result<(), String> {
        self.things.clear();
        self.lands.clear();
        self.tiles.clear();
        self.grown = Grown::default();
        self.waits.clear();
        self.later.clear();
        self.runs.clear();
        self.told.clear();
        self.cars.clear();
        self.touches.clear();
        self.limps.clear();
        self.deeds.clear();
        self.menu = None;
        (self.show.turn, self.show.tilt) = ([None; 2], [None; 2]);
        self.entered = self.tick;
        // A place means nothing in another level.
        self.aim.iter_mut().for_each(|a| *a = a.filter(|a| matches!(a, Aim::Kind(_))));
        self.show.bursts.clear();
        self.show.scene = [None; 8];
        self.show.shot = [None; 2];
        self.physics = Physics(PhysicsWorld { gravity: Vector::new(0.0, -game.gravity, 0.0), ..PhysicsWorld::default() });
        self.physics.0.integration_parameters.dt = DT;
        self.level = level;
        self.first = self.next_id;
        for p in &game.levels[level].1 {
            let i = self.add(game, shapes, p.kind, p.at, p.turn, p.fields.clone())?;
            self.things[i].paint = p.paint;
        }
        self.near = Near::default();
        for s in &game.spots[level] {
            self.near.spots.push((self.next_id, false, false));
            self.next_id += s.things.len() as u32;
        }
        self.come(game, shapes, true, false)?;
        self.grow(game, shapes)
    }

    /// How many things there can be: those of the level, and as many again as rules may make.
    pub(crate) fn most(&self, game: &Game) -> usize {
        let near = game.spots[self.level].iter().map(|s| s.things.len()).sum::<usize>();
        game.levels[self.level].1.len() + near + self.grown.many + MOST_THINGS
    }

    pub fn add(
        &mut self,
        game: &Game,
        shapes: &Shapes,
        kind: usize,
        at: [f32; 3],
        turn: f32,
        fields: Vec<Value>,
    ) -> Result<usize, String> {
        if game.kinds[kind].of.is_some() {
            return Err(format!("a {} only comes from something that breaks", game.kinds[kind].name));
        }
        self.make(game, shapes, kind, at, turn, fields, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn make(
        &mut self,
        game: &Game,
        shapes: &Shapes,
        kind: usize,
        at: [f32; 3],
        turn: f32,
        fields: Vec<Value>,
        part: Option<Part>,
    ) -> Result<usize, String> {
        let most = self.most(game);
        if self.things.len() >= most {
            return Err(format!("there are already {most} things, a rule may be creating them without end"));
        }
        let id = self.again.take().unwrap_or(self.next_id);
        self.next_id += u32::from(id == self.next_id);
        let mut t = Thing {
            id,
            kind,
            alive: true,
            started: false,
            at,
            vel: [0.0; 3],
            turn,
            rot: None,
            grounded: false,
            ride: None,
            stood: None,
            asked: None,
            jumped: None,
            fields,
            glide: None,
            flash: None,
            squash: None,
            motion: Motion::new(id, turn, game.kinds[kind].figure.as_ref()),
            deed: None,
            mood: None,
            climb: None,
            mind: None,
            paint: None,
            way: None,
            drive: None,
            shot: false,
            limp: false,
            made: self.tick - self.stood,
            body: None,
            soft: None,
            told: None,
            part,
            calm: 0,
        };
        let k = &game.kinds[kind];
        if k.land.is_some() {
            self.lands.push(id);
        }
        let builder = match k.body {
            Body::None | Body::Trigger | Body::Soft => None,
            Body::Fixed => Some(RigidBodyBuilder::fixed()),
            Body::Moving | Body::Character => Some(RigidBodyBuilder::kinematic_position_based()),
            Body::Dynamic => Some(RigidBodyBuilder::dynamic().gravity_scale(k.gravity)),
        };
        if let (Some(b), Some(shape)) = (builder, t.solid(shapes)) {
            let user = u128::from(id) | if k.ways.avoids { AVOIDS } else { 0 };
            let mut collider = ColliderBuilder::new(shape.clone()).restitution(k.bounce).friction(k.friction).user_data(user);
            collider = collider.collision_groups(k.layer);
            if let Some(mass) = k.mass {
                collider = collider.mass(mass);
            }
            t.body = Some(self.physics.0.insert(b.pose(t.pose()), collider).0);
        } else if k.land.is_some() && k.body == Body::Fixed {
            // The squares of wide hills come with those who are near.
            t.body = Some(self.physics.0.bodies.insert(RigidBodyBuilder::fixed().pose(t.pose())));
        }
        self.things.push(t);
        let i = self.things.len() - 1;
        self.add_soft(game, i)?;
        if k.wheels.is_some() {
            self.add_wheels(game, shapes, i)?;
        }
        Ok(i)
    }

    /// Lets a new thing sleep at once. Nothing may happen to its kind without a reason.
    pub(crate) fn lay_down(&mut self, i: usize, fixed: bool) {
        let t = &mut self.things[i];
        (t.started, t.told) = (true, fixed.then_some((t.at, t.turn)));
        self.things.lay_down(i);
    }

    /// Returns the kind, or nothing if the thing was already removed.
    pub fn remove(&mut self, i: usize) -> Option<usize> {
        let t = &mut self.things[i];
        if let Some(body) = t.body.take() {
            self.physics.0.remove_body(body);
        }
        if let Some(soft) = t.soft.take() {
            self.physics.0.remove_soft_body(soft);
        }
        let (id, kind) = (t.id, t.kind);
        let was = std::mem::replace(&mut t.alive, false);
        self.remove_wheels(id);
        was.then_some(kind)
    }

    /// The things of one kind that have not been removed.
    pub fn alive(&self, kind: usize) -> impl Iterator<Item = usize> {
        self.things.of(kind).filter(|i| self.things[*i].alive)
    }

    /// All things of some kinds, in their order.
    pub(crate) fn of(&self, game: &Game, test: impl Fn(&Kind) -> bool) -> Vec<&Thing> {
        let mut all: Vec<usize> = (0..game.kinds.len()).filter(|k| test(&game.kinds[*k])).flat_map(|k| self.alive(k)).collect();
        all.sort();
        all.into_iter().map(|i| &self.things[i]).collect()
    }

    /// Between the centres of two things.
    pub fn distance(&self, a: usize, b: usize) -> f32 {
        Vector::from(self.things[a].at).distance(self.things[b].at.into())
    }

    /// Moves everything, and returns where each thing that is awake was before, and how fast.
    fn advance(&mut self, game: &Game, shapes: &Shapes) -> Vec<Was> {
        let was: Vec<Was> = self.things.awake().map(|i| (i, self.things[i].at, self.things[i].vel)).collect();
        self.spins.clear();
        if game.kinds.iter().any(|k| k.breaks.is_some()) {
            // A blow changes this too, and who breaks something goes on as before.
            let spin = |i: usize| Some((i, self.physics.0.bodies.get(self.things[i].body?)?.angvel()));
            self.spins = self.things.awake().filter_map(spin).collect();
        }
        let flows = self.flows(game, shapes);
        for i in self.things.awake().take_while(|_| !flows.is_empty()).collect::<Vec<_>>() {
            if self.things[i].alive && matches!(game.kinds[self.things[i].kind].body, Body::Dynamic | Body::Soft) {
                let speed = Vector::from(self.things[i].vel);
                self.things[i].vel = (speed + along(speed, self.flow(game, shapes, &flows, i), game.gravity)).into();
            }
        }
        let physics = &mut self.physics.0;
        for t in self.things.awake_mut().filter(|t| t.alive && !t.limp) {
            let body = game.kinds[t.kind].body;
            if let Some(g) = &t.glide {
                let part = (self.tick + 1 - g.start) as f32 / g.ticks as f32;
                if part > 1.0 {
                    (t.glide, t.vel) = (None, [0.0; 3]);
                } else {
                    let eased = part * part * (3.0 - 2.0 * part);
                    // As a speed, so that a lift carries what stands on it.
                    t.vel = [0, 1, 2].map(|n| (g.from[n] + (g.to[n] - g.from[n]) * eased - t.at[n]) / DT);
                }
            }
            // A world is full of things that never move.
            if body == Body::Fixed && t.told == Some((t.at, t.turn)) {
                continue;
            }
            t.told = Some((t.at, t.turn));
            // A rule may have put the thing somewhere else since the last tick.
            if let Some(b) = t.body.and_then(|b| physics.bodies.get_mut(b)) {
                let pose = t.pose();
                let placed = b.position().translation == pose.translation
                    && (t.rot.is_some() || b.rotation().angle_between(pose.rotation) < 1e-6);
                if !placed && body != Body::Character {
                    b.set_position(pose, true);
                }
                if body == Body::Dynamic && b.linvel() != t.vel.into() {
                    b.set_linvel(t.vel.into(), true);
                }
            }
            if matches!(body, Body::None | Body::Trigger | Body::Moving) {
                (0..3).for_each(|i| t.at[i] += t.vel[i] * DT);
            }
            if body == Body::Moving
                && let Some(b) = t.body.and_then(|b| physics.bodies.get_mut(b))
            {
                b.set_next_kinematic_position(t.pose());
            }
        }
        self.push(game, shapes);
        self.near_tiles(game);
        self.strain(game);
        self.step();
        self.place_wheels();
        self.place_soft(game);
        self.place_limps(shapes);
        if !self.lands.is_empty() {
            self.things.awake().collect::<Vec<_>>().into_iter().for_each(|i| self.above_ground(i, game));
        }
        let physics = &mut self.physics.0;
        for t in self.things.awake_mut().filter(|t| t.alive && game.kinds[t.kind].body == Body::Dynamic) {
            if let Some(body) = t.body
                && let Some(b) = physics.bodies.get(body)
            {
                let pushed = b.user_force() != Vector::ZERO;
                (t.at, t.vel, t.rot) = (b.translation().into(), b.linvel().into(), Some(b.rotation().to_array()));
                let ahead = *b.rotation() * Vector::Z;
                t.turn = libm::atan2f(ahead.x, ahead.z).to_degrees();
                if pushed {
                    physics.bodies[body].reset_forces(false);
                }
            }
        }
        for i in self.things.awake().collect::<Vec<_>>() {
            if self.things[i].alive && !self.things[i].limp && game.kinds[self.things[i].kind].body == Body::Character {
                let flow = self.flow(game, shapes, &flows, i);
                self.walk(i, game, shapes, flow, &was);
            }
        }
        let gazes: Vec<_> = self.things.awake().filter_map(|i| Some((i, self.find(self.things[i].motion.gaze?)))).collect();
        for (i, to) in gazes {
            let eyes = |i: usize| {
                let (t, kind) = (&self.things[i], &game.kinds[self.things[i].kind]);
                let high = kind.figure.as_ref().and_then(|f| f.eyes()).unwrap_or(0.0);
                Vector::from(t.at) + Vector::Y * high * t.paint.unwrap_or(kind.paint).looks[3]
            };
            let to = to.map(|n| (eyes(n) - eyes(i)).into());
            self.things[i].motion.sees(to);
        }
        self.hands(game);
        for t in self.things.awake_mut().filter(|t| t.alive) {
            let kind = &game.kinds[t.kind];
            t.motion.feel();
            if let Some(figure) = kind.figure.as_ref().filter(|_| !t.limp) {
                let size = t.paint.unwrap_or(kind.paint).looks[3].max(0.01);
                let flies = kind.body == Body::Character && !t.grounded && t.climb.is_none();
                let flies = flies.then_some(t.vel[1].abs() > game.gravity * 0.1);
                let went = if kind.body == Body::Character { t.motion.went } else { [t.vel[0], t.vel[2]] };
                t.motion.step(figure, t.turn, went.map(|v| v / size), flies);
            }
        }
        self.look_around(game);
        was
    }

    /// A tick in which nothing happens, because a menu is open: what is due comes one tick later.
    fn wait(&mut self) {
        self.tick += 1;
        self.later.iter_mut().for_each(|l| l.0 += 1);
        self.runs_wait();
        self.limps.iter_mut().for_each(|l| l.since += 1);
        self.deeds.iter_mut().for_each(|d| d.1 += 1);
        self.waits.values_mut().flatten().for_each(|end| *end += 1);
        self.stood += 1;
        for t in self.things.awake_mut() {
            t.glide.iter_mut().for_each(|g| g.start += 1);
            t.deed.iter_mut().for_each(|d| d.0 += 1);
            t.mood.iter_mut().for_each(|m| m.since += 1);
            t.climb.iter_mut().for_each(|c| c.start += 1);
            t.mind.iter_mut().for_each(|m| m.since += 1);
        }
    }

    /// Whose movements are at one of their `Move::events` in this tick, and the names of those.
    fn moments<'a>(&mut self, game: &'a Game) -> Vec<(usize, &'a str)> {
        let (tick, mut all) = (self.tick, Vec::new());
        let busy: Vec<_> = self.things.awake().filter_map(|i| Some((i, self.things[i].deed?))).collect();
        for (i, (since, which, stay)) in busy {
            let t = &mut self.things[i];
            // A game that was changed while it runs can have fewer.
            let wanted = game.kinds[t.kind].figure.as_ref().and_then(|f| f.moves.get(which));
            let now = wanted.iter().flat_map(|m| &m.events).filter(|e| e.0 == tick - since);
            all.extend(now.map(|e| (i, e.1.as_str())));
            t.deed = t.deed.filter(|_| stay || wanted.is_some_and(|m| tick - since < m.clip.ticks()));
        }
        self.layer_moments(game, &mut all);
        all
    }

    /// Wide hills, if there are any: a game has no others then, and they are not turned.
    pub(crate) fn wide_land<'a>(&self, game: &'a Game) -> Option<(usize, &'a Land)> {
        let i = self.find(*self.lands.first()?)?;
        Some((i, game.kinds[self.things[i].kind].land.as_deref().filter(|l| l.wide())?))
    }

    /// Tells the physics engine about the squares of wide hills that somebody will be near in the next half second.
    fn near_tiles(&mut self, game: &Game) {
        let Some((i, land)) = self.wide_land(game) else { return };
        let (middle, id, kind) = (self.things[i].at, self.things[i].id, &game.kinds[self.things[i].kind]);
        let Some(body) = self.things[i].body else { return };
        let mut wanted = BTreeSet::new();
        let moves = |t: &&Thing| t.alive && !matches!(game.kinds[t.kind].body, Body::None | Body::Trigger | Body::Fixed);
        for t in self.things.awake().map(|i| &self.things[i]).filter(moves) {
            let reach = 12.0 + Vector::from(t.vel).length() * 0.5;
            wanted.extend(land.around(t.at[0] - middle[0], t.at[2] - middle[2], reach.min(200.0)));
        }
        let p = &mut self.physics.0;
        // Not at once, as somebody may come back.
        if self.tick.is_multiple_of(64) {
            self.tiles.retain(|at, tile| {
                let stays = wanted.contains(at);
                if !stays {
                    p.colliders.remove(*tile, &mut p.islands, &mut p.bodies, &mut p.soft_bodies, false);
                }
                stays
            });
        }
        for at in wanted {
            self.tiles.entry(at).or_insert_with(|| {
                let (place, shape) = land.tile(at);
                let tile = ColliderBuilder::new(shape).restitution(kind.bounce).friction(kind.friction).user_data(u128::from(id));
                let tile = tile.translation(place).collision_groups(kind.layer);
                p.colliders.insert_with_parent(tile, body, &mut p.bodies)
            });
        }
    }

    /// What the camera of a player follows.
    pub fn followed(&self, game: &Game, player: usize) -> Option<&Thing> {
        match game.look.follow[player].or(game.look.follow[0]) {
            Some(kind) => self.alive(kind).next().map(|i| &self.things[i]),
            None => self.first_character(game),
        }
    }

    /// What is taken for the player: a body that the camera follows, or else the first character.
    pub fn player(&self, game: &Game) -> Option<&Thing> {
        let body = |t: &&Thing| matches!(game.kinds[t.kind].body, Body::Character | Body::Dynamic | Body::Moving);
        self.followed(game, 0).filter(body).or_else(|| self.first_character(game))
    }

    fn first_character(&self, game: &Game) -> Option<&Thing> {
        let character = |t: &&Thing| t.alive && game.kinds[t.kind].body == Body::Character;
        self.things.awake().map(|i| &self.things[i]).find(character)
    }

    /// A thing by its id. They are in the order in which they were made.
    pub fn find(&self, id: u32) -> Option<usize> {
        self.things.binary_search_by_key(&id, |t| t.id).ok().filter(|i| self.things[*i].alive)
    }

    /// How much of the way between two places is free of what is fixed, from 0 to 1. The physics engine knows that after the first tick.
    pub fn free(&self, from: [f32; 3], to: [f32; 3]) -> f32 {
        let way = Vector::from(to) - Vector::from(from);
        let solid = self.physics.0.query_pipeline_with_filter(QueryFilter::only_fixed().exclude_sensors());
        solid.cast_ray(&Ray::new(from.into(), way), 1.0, true).map_or(1.0, |hit| hit.1)
    }

    /// How many hills there are to look at.
    pub fn hills(&self) -> usize {
        self.lands.len()
    }

    /// How high the hills are at a place.
    pub fn height(&self, game: &Game, x: f32, z: f32) -> Option<f32> {
        let all = self.lands.iter().filter_map(|id| self.find(*id)).map(|i| &self.things[i]);
        land::height(all.filter_map(|t| Some((t.pose(), &**game.kinds[t.kind].land.as_ref()?))), x, z)
    }

    /// Hills have no inside, so what is fast or pressed down could fall through them for ever. It comes back up.
    fn above_ground(&mut self, i: usize, game: &Game) {
        let t = &self.things[i];
        let through = |id: &u32| self.find(*id).is_some_and(|n| game.passes(t.kind, self.things[n].kind));
        if !t.alive || game.kinds[t.kind].body != Body::Dynamic || self.lands.iter().any(through) {
            return;
        }
        let Some(now) = t.body.and_then(|b| self.physics.0.bodies.get(b)).map(|b| b.translation()) else { return };
        let (was, (x, z)) = (t.at, (now.x, now.z));
        let under = |at: [f32; 3]| self.height(game, at[0], at[2]).filter(|h| at[1] < *h);
        if under(was).is_none()
            && let Some(h) = under(now.into())
            && let Some(b) = self.things[i].body.and_then(|b| self.physics.0.bodies.get_mut(b))
        {
            let speed = b.linvel();
            b.set_translation(Vector::new(x, h + GAP, z), true);
            b.set_linvel(Vector::new(speed.x, speed.y.max(0.0), speed.z), true);
        }
    }

    /// Begins a move, unless one is under way. Whether it did.
    pub fn glide(&mut self, i: usize, to: [f32; 3], ticks: u32) -> bool {
        let (start, t) = (self.tick, &mut self.things[i]);
        if t.glide.as_ref().is_some_and(|g| start < g.start + g.ticks) {
            return false;
        }
        t.glide = Some(Glide { from: t.at, to, start, ticks });
        true
    }

    /// A puff of sparks in the color of the thing.
    pub fn burst(&mut self, i: usize) {
        let t = &self.things[i];
        self.show.bursts.push((self.tick, t.at, t.kind));
        if self.show.bursts.len() > MOST_BURSTS {
            self.show.bursts.remove(0);
        }
    }

    /// Makes a character jump if `control` went down now or a moment ago, and it stands or did a moment ago. Whether it did.
    pub fn jump(&mut self, i: usize, control: usize, pressed: bool, speed: f32) -> bool {
        let (now, t) = (self.tick, &mut self.things[i]);
        if pressed {
            t.asked = Some((now, control));
        }
        // It last stood when the tick before this one ended.
        let near = |then: Option<u32>, most: u32| then.is_some_and(|then| now - then <= most);
        let go = near(t.asked.filter(|a| a.1 == control).map(|a| a.0), FORGIVING) && near(t.stood, FORGIVING + 1);
        if go {
            (t.asked, t.stood, t.jumped, t.vel[1], t.climb) = (None, None, Some(now), speed, None);
        }
        go
    }

    /// The first solid thing on the way from the middle of `i`. It asks the things themselves, so it is right in the middle
    /// of a tick too, when the physics engine does not know yet what the rules moved.
    pub fn ray(&self, game: &Game, shapes: &Shapes, i: usize, way: [f32; 3]) -> Option<usize> {
        let ray = Ray::new(self.things[i].at.into(), way.into());
        self.solid(game, shapes, i, &ray).map(|h| h.0)
    }

    fn solid(&self, game: &Game, shapes: &Shapes, i: usize, ray: &Ray) -> Option<(usize, f32)> {
        let me = self.things[i].kind;
        let solid =
            |t: &Thing| t.alive && !matches!(game.kinds[t.kind].body, Body::None | Body::Trigger) && !game.passes(me, t.kind);
        self.meets(game, shapes, ray, &|n, t| n != i && solid(t))
    }

    /// The same, and also the place where it is met, which way the surface faces there, and how far that is.
    pub fn probe(&self, game: &Game, shapes: &Shapes, i: usize, way: [f32; 3]) -> Option<(usize, [f32; 3], [f32; 3], f32)> {
        let ray = Ray::new(self.things[i].at.into(), way.into());
        let (n, part) = self.solid(game, shapes, i, &ray)?;
        let at = ray.origin + ray.dir * part;
        let faces = match self.outside(shapes, n) {
            Some((pose, shape)) => shape.cast_ray_and_get_normal(&pose, &ray, 1.0, true)?.normal,
            // Wide hills have no shape of their own.
            None => self.slope(game, at),
        };
        Some((n, at.into(), faces.into(), ray.dir.length() * part))
    }

    /// The same for the whole shape of `i`, or another one in its middle: what it would meet on this way, and not what it stands
    /// on or slides along.
    pub fn sweep(
        &self,
        game: &Game,
        shapes: &Shapes,
        i: usize,
        way: [f32; 3],
        other: Option<SharedShape>,
    ) -> Option<(usize, [f32; 3], [f32; 3], f32)> {
        let way = Vector::from(way);
        let (pose, shape) = other.map(|s| (self.things[i].pose(), s)).or_else(|| self.outside(shapes, i))?;
        let ahead = way.try_normalize()?;
        let area = shape.compute_swept_aabb(&pose, &Pose::from_parts(pose.translation + way, pose.rotation));
        let mut first: Option<(usize, [f32; 3], [f32; 3], f32)> = None;
        self.within(game, shapes, i, &area, None, &mut |n, other, its| {
            let options = ShapeCastOptions { stop_at_penetration: false, ..ShapeCastOptions::with_max_time_of_impact(1.0) };
            let Ok(Some(hit)) = cast_shapes(&pose, way, &*shape.0, other, Vector::ZERO, its, options) else { return };
            let (at, faces, far) = (*other * hit.witness2, other.rotation * hit.normal2, way.length() * hit.time_of_impact);
            let sooner = first.is_none_or(|f| far.total_cmp(&f.3).then(n.cmp(&f.0)).is_lt());
            if at.is_finite() && faces.dot(ahead) < -0.01 && sooner {
                first = Some((n, at.into(), faces.into(), far));
            }
        });
        first
    }

    /// What a shape overlaps that has its middle at a place and is turned like `i`: what is solid for `i`, or else all of a kind.
    /// What it only touches does not count.
    pub fn overlaps(
        &self,
        game: &Game,
        shapes: &Shapes,
        i: usize,
        shape: &SharedShape,
        at: [f32; 3],
        kind: Option<usize>,
    ) -> Vec<usize> {
        let pose = Pose { translation: at.into(), ..self.things[i].pose() };
        let mut all = Vec::new();
        self.within(game, shapes, i, &shape.compute_aabb(&pose), kind, &mut |n, other, its| {
            if way_out((&pose, &*shape.0), (other, its), 0.0).is_some_and(|o| o.1 < -0.01) {
                all.push(n);
            }
        });
        all.sort_unstable();
        // Wide hills can be met in several tiles.
        all.dedup();
        all
    }

    /// Shows all that is close to an area and solid for `i`, or else of a kind, and where that is now.
    fn within(
        &self,
        game: &Game,
        shapes: &Shapes,
        i: usize,
        area: &Aabb,
        kind: Option<usize>,
        show: &mut dyn FnMut(usize, &Pose, &dyn Shape),
    ) {
        let solid = |n: usize| {
            let (me, t) = (self.things[i].kind, &self.things[n]);
            let any = || !matches!(game.kinds[t.kind].body, Body::None | Body::Trigger) && !game.passes(me, t.kind);
            n != i && t.alive && kind.map_or_else(any, |k| k == t.kind)
        };
        let mut meet = |n: usize, other: &Pose, its: &dyn Shape| {
            if its.compute_aabb(other).intersects(area) {
                self.looked.set(self.looked.get() + 50);
                show(n, other, its);
            }
        };
        let fixed = self.physics.0.query_pipeline_with_filter(QueryFilter::only_fixed());
        let wide = self.wide_land(game).map(|l| l.0);
        // Wide hills are there as tiles, close to what is loose.
        let asleep = fixed.intersect_aabb_conservative(*area).filter_map(|(_, c)| Some((self.find(c.user_data as u32)?, c)));
        let asleep = asleep.filter(|(n, _)| solid(*n) && (self.things.asleep(*n) || wide == Some(*n)));
        asleep.for_each(|(n, c)| meet(n, c.position(), c.shape()));
        for n in self.things.awake().filter(|n| solid(*n) && self.things[*n].solid(shapes).is_some()) {
            if let Some((at, its)) = self.outside(shapes, n) {
                meet(n, &at, &*its.0);
            }
        }
    }

    /// Which way the ground of hills faces.
    fn slope(&self, game: &Game, at: Vector) -> Vector {
        let high = |x: f32, z: f32| self.height(game, at.x + x, at.z + z).unwrap_or(at.y);
        let [x, z] = [high(-0.1, 0.0) - high(0.1, 0.0), high(0.0, -0.1) - high(0.0, 0.1)];
        Vector::new(x, 0.2, z).normalize()
    }

    /// The first thing on a way, and how much of the way is before it. What sleeps is where the physics engine knows it.
    pub(crate) fn meets(
        &self,
        game: &Game,
        shapes: &Shapes,
        ray: &Ray,
        test: &dyn Fn(usize, &Thing) -> bool,
    ) -> Option<(usize, f32)> {
        let fixed = self.physics.0.query_pipeline_with_filter(QueryFilter::only_fixed());
        let asleep = fixed.intersect_ray(*ray, 1.0, true).filter_map(|(_, c, _)| self.find(c.user_data as u32));
        let asleep = asleep.filter(|i| self.things.asleep(*i)).inspect(|_| self.looked.set(self.looked.get() + 1));
        let all = self.things.awake().chain(asleep).filter(|n| test(*n, &self.things[*n]));
        let hits = all.filter_map(|n| {
            let (pose, shape) = self.outside(shapes, n).filter(|_| shapes[self.things[n].kind].is_some())?;
            Some((n, shape.cast_ray(&pose, ray, 1.0, true)?))
        });
        let wide = self.wide_land(game).filter(|(n, _)| test(*n, &self.things[*n]));
        let wide = wide.and_then(|(n, land)| Some((n, land.cast(ray.origin - Vector::from(self.things[n].at), ray.dir)?)));
        let hits = hits.chain(wide);
        hits.min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
    }

    /// How far a character is from the closest thing it could stand on, other than the `known` ones, and how far its feet are above
    /// the top of that. Measured between the boxes around them, so it is only roughly right for ramps and round things.
    pub fn closest_ground(&self, game: &Game, shapes: &Shapes, i: usize, known: &BTreeSet<u32>) -> Option<(usize, f32, f32)> {
        let area = |t: &Thing| t.solid(shapes).map(|s| s.compute_aabb(&t.pose()));
        let me = self.body_of(shapes, i)?.compute_aabb(&self.things[i].pose());
        let ground = |t: &Thing| {
            let k = &game.kinds[t.kind];
            // The box around hills says nothing about where their ground is.
            t.alive && !known.contains(&t.id) && matches!(k.body, Body::Fixed | Body::Moving) && k.land.is_none()
        };
        let all = self.things.iter().enumerate().filter(|(_, t)| ground(t)).filter_map(|(n, t)| {
            let other = area(t)?;
            let apart = (other.mins - me.maxs).max(me.mins - other.maxs).max(Vector::ZERO).length();
            Some((n, apart, me.mins.y - other.maxs.y))
        });
        all.min_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// Moves a character: it falls, slides along walls, climbs small steps, rides lifts and pushes loose things.
    /// Written here because the physics engine's own controller let a character that stands still sink into the floor.
    /// A flow carries it along, whatever speed its rules give it.
    /// What moves waits for a tick when it would press the character into something else, so a lift stops below a ceiling.
    /// ponytail: others that the same lift has already carried in this tick fall back by that much.
    fn walk(&mut self, i: usize, game: &Game, shapes: &Shapes, flow: Vector, was: &[Was]) {
        if self.climbs(i) {
            return;
        }
        let carried = self.carried(game, i);
        let current = flow;
        // Where something that moves by itself was before this tick.
        let before = |w: &Self, n: usize| {
            let at = was.binary_search_by_key(&n, |w| w.0).ok().map(|n| was[n].1)?;
            (game.kinds[w.things[n].kind].body == Body::Moving).then_some(at)
        };
        let ride = self.things[i].ride.and_then(|id| self.find(id));
        // One that waits does not carry anybody.
        let waits = |n: usize| before(self, n).is_some_and(|at| at == self.things[n].at);
        let mut ride: Vector = ride.filter(|n| !waits(*n)).map_or(Vector::ZERO, |n| self.things[n].vel.into());
        let Some(shape) = self.body_of(shapes, i).cloned() else { return };
        let through = PARTS | if game.kinds[self.things[i].kind].ways.avoids { AVOIDS } else { 0 };
        let (shape, t) = (&shape, &mut self.things[i]);
        let (Some(body), speed) = (t.body, t.vel) else { return };
        // The others must meet it where it is now, not where it was in the last tick.
        self.physics.place(body, t.pose());
        let physics = &self.physics.0;
        let solid = |_: ColliderHandle, c: &Collider| c.user_data & through == 0;
        let filter = QueryFilter::default().exclude_rigid_body(body).predicate(&solid).groups(game.kinds[t.kind].layer);
        let space = Space { physics, filter, shape: &**shape };
        let (was_grounded, tick) = (t.grounded, self.tick);
        if t.stood.is_none() {
            // It just jumped. The ground may still push it, but no longer carries it up or down.
            ride.y = 0.0;
        }
        t.vel[1] -= game.pull(t.kind) * DT;
        if let Some((by, flies)) = carried {
            t.vel = [by.x, if flies { by.y } else { t.vel[1] }, by.z];
        }
        if flow != Vector::ZERO {
            t.vel[1] += along(t.vel.into(), Vector::Y * flow.y, game.gravity).y;
        }
        let velocity = Vector::from(t.vel);
        let flow = Vector::new(flow.x, 0.0, flow.z);
        let (from, by) = (t.pose(), (velocity + flow) * DT);
        let flat = Vector::new(by.x, 0.0, by.z);

        // Small steps, so that a fast character cannot pass through a wall.
        // ponytail: at most 64 of them, which a character of normal size outruns at about 400 units per second.
        let size = shape.compute_local_aabb().half_extents().min_element();
        let steps = (by.length() / (size * 0.25)).ceil().clamp(1.0, 64.0);
        let mut pose = from;
        pose.translation += ride * DT;
        let mut hits = Vec::new();
        for _ in 0..steps as usize {
            pose.translation += by / steps;
            space.push_out(&mut pose, &mut hits);
        }
        let met = hits.iter().map(|h| physics.colliders[h.other].user_data as u32).chain(self.things[i].ride);
        let moved = met.filter_map(|id| self.find(id)).filter_map(|n| Some((n, before(self, n)?)));
        let pressed: Vec<(usize, [f32; 3])> = moved.filter(|(n, at)| self.things[*n].at != *at).collect();
        if !pressed.is_empty() && space.near(&pose, 0.0).iter().any(|n| n.2 < -GAP) {
            for (n, at) in pressed {
                let t = &mut self.things[n];
                // It can be met more than once.
                if t.at == at {
                    continue;
                }
                t.at = at;
                t.glide.iter_mut().for_each(|g| g.start += 1);
                let (body, pose) = (t.body, t.pose());
                body.into_iter().for_each(|b| self.physics.place(b, pose));
            }
            self.things[i].vel = speed;
            return self.walk(i, game, shapes, current, was);
        }
        let blocked = hits.iter().any(|h| h.away.y.abs() <= WALKABLE && h.away.dot(flat) < 0.0);
        if blocked
            && was_grounded
            && let Some(up) = space.step_up(&from, flat)
        {
            pose = up;
        }
        let mut ground = hits.iter().find(|h| h.holds).map(|h| h.other);
        if ground.is_none() && was_grounded && velocity.y <= 0.0 {
            // Keeps the feet down on the way down a slope or a step.
            // No target distance here: a wall closer than that would count as ground.
            let options = ShapeCastOptions::with_max_time_of_impact(STEP + GAP);
            if let Some((c, hit)) = physics.cast_shape(&pose, -Vector::Y, space.shape, options, space.filter) {
                let mut down = pose;
                down.translation.y -= hit.time_of_impact - GAP;
                let other = &physics.colliders[c];
                let facing = way_out((&down, space.shape), (other.position(), other.shape()), GAP * 2.0);
                if facing.is_some_and(|f| f.0.y > WALKABLE) {
                    (pose, ground) = (down, Some(c));
                }
            }
        }
        let t = &mut self.things[i];
        t.at = pose.translation.into();
        // Its own steps, not those of a lift, and none at a wall.
        let own = (pose.translation - from.translation) / DT - ride - flow;
        t.motion.went = [own.x, own.z];
        let id = ground.map(|c| physics.colliders[c].user_data as u32);
        let lift = id.and_then(|id| self.find(id)).map_or(0.0, |n| self.things[n].vel[1].max(0.0));
        let mut presses = None;
        let t = &mut self.things[i];
        // Faster upward than what it touches: it is leaving, and must not be carried or jump again.
        t.ride = id.filter(|_| t.vel[1] <= lift);
        t.grounded = t.ride.is_some();
        if t.grounded {
            t.stood = Some(tick);
            t.vel[1] = 0.0;
            let soft = id.and_then(|id| self.find(id)).filter(|n| self.things[*n].soft.is_some());
            if let Some(n) = soft {
                let low = shape.compute_aabb(&pose).mins.y;
                let feet = Vector::new(pose.translation.x, low, pose.translation.z);
                presses = Some((n, feet, if was_grounded { 0.0 } else { -velocity.y }));
            }
        } else if hits.iter().any(|h| h.away.y < -WALKABLE) {
            t.vel[1] = t.vel[1].min(0.0);
        }

        if let Some((_, flies)) = carried {
            // The speed that its rules gave it counts again when the movement is over.
            let vel = &mut self.things[i].vel;
            *vel = [speed[0], if flies { 0.0 } else { vel[1] }, speed[2]];
        }
        for Hit { away, other, .. } in hits.iter().filter(|h| h.away.y.abs() <= WALKABLE) {
            let c = &physics.colliders[*other];
            let Some(b) = c.parent().and_then(|b| physics.bodies.get(b)).filter(|b| b.is_dynamic()) else { continue };
            let into = -Vector::new(away.x, 0.0, away.z).normalize_or_zero();
            let faster = (velocity - b.linvel()).dot(into).max(0.0) * CHARACTER_MASS / (CHARACTER_MASS + b.mass());
            let speed = (b.linvel() + into * faster).into();
            if let Ok(n) = self.things.binary_search_by_key(&(c.user_data as u32), |t| t.id)
                && self.things[n].alive
            {
                self.things[n].vel = speed;
            }
        }
        self.physics.place(body, pose);
        if let Some((n, feet, fell)) = presses {
            self.press(n, feet, fell, game.gravity);
        }
    }

    /// Pairs of things that touch, in the order they were created. Only pairs that a touch rule wants.
    /// `was` is where those awake were before they moved, because fast things also touch what they passed.
    /// What is fixed comes from the tree of the physics engine, which knows it after the first tick. With `first` it is not asked.
    fn touching(
        &self,
        was: &[Was],
        game: &Game,
        shapes: &Shapes,
        wants: impl Fn(usize) -> bool,
        first: bool,
    ) -> Vec<(usize, usize)> {
        struct Solid {
            i: usize,
            pose: Pose,
            moved: Vector,
            shape: SharedShape,
            area: Aabb,
            wants: bool,
            body: Body,
            land: bool,
            soft: bool,
        }
        let was = |i: usize| was.binary_search_by_key(&i, |w| w.0).map_or(self.things[i].at, |n| was[n].1);
        let start = |pose: &Pose, moved: Vector| Pose::from_parts(pose.translation - moved, pose.rotation);
        // Wide hills have no shape, but that of each square.
        let solid = |i: usize, tile: Option<&Collider>| {
            let (t, k) = (&self.things[i], &game.kinds[self.things[i].kind]);
            let held = t.held();
            if !t.alive || k.body == Body::None {
                return None;
            }
            let tile = || tile.filter(|_| k.land.is_some()).map(|c| (*c.position(), c.shared_shape().clone()));
            let (pose, shape) = self.outside(shapes, i).or_else(tile)?;
            let soft = t.soft.is_some();
            let moved = if soft || t.limp || k.land.is_some() { Vector::ZERO } else { pose.translation - Vector::from(was(i)) };
            let area = shape.compute_swept_aabb(&start(&pose, moved), &pose).loosened(TOUCH);
            Some(Solid {
                i,
                pose,
                moved,
                shape,
                area,
                wants: wants(t.kind) && (k.of.is_none() || held),
                body: if held { Body::Fixed } else { k.body },
                land: k.land.is_some(),
                soft,
            })
        };
        let meet = |a: &Solid, b: &Solid| {
            if a.soft || b.soft {
                return self.soft_meets((a.i, &a.pose, &a.shape), (b.i, &b.pose, &b.shape));
            }
            // Leaving something is not touching it again, or a ball that bounces off a wall would stick to it.
            let options = ShapeCastOptions { stop_at_penetration: false, ..ShapeCastOptions::with_max_time_of_impact(1.0) };
            distance(&a.pose, &*a.shape.0, &b.pose, &*b.shape.0).map_or_else(
                // Hills do not know how far away something is, only whether it is close.
                |_| contact(&a.pose, &*a.shape.0, &b.pose, &*b.shape.0, TOUCH).is_ok_and(|c| c.is_some()),
                |d| d.distance <= TOUCH,
            ) || a.moved != b.moved
                && cast_shapes(
                    &start(&a.pose, a.moved),
                    a.moved,
                    &*a.shape.0,
                    &start(&b.pose, b.moved),
                    b.moved,
                    &*b.shape.0,
                    options,
                )
                .is_ok_and(|hit| hit.is_some())
        };
        let mut out = Vec::new();
        let mut compare = |a: &Solid, b: &Solid| {
            let (a, b) = if a.i < b.i { (a, b) } else { (b, a) };
            // A lake lies in the hills all the time, which nobody needs to know.
            let lies = |a: &Solid, b: &Solid| a.land && b.body == Body::Trigger && b.moved == Vector::ZERO;
            let both_fixed = a.body == Body::Fixed && b.body == Body::Fixed;
            if (a.wants || b.wants) && !both_fixed && a.area.intersects(&b.area) && !lies(a, b) && !lies(b, a) && meet(a, b) {
                out.push((a.i, b.i));
            }
        };
        let still = |i: usize| !first && game.kinds[self.things[i].kind].body == Body::Fixed && self.things[i].at == was(i);
        let mut loose: Vec<Solid> = self.things.awake().filter(|i| !still(*i)).filter_map(|i| solid(i, None)).collect();
        let fixed_wants = (0..game.kinds.len()).any(|k| game.kinds[k].body == Body::Fixed && wants(k));
        let fixed = self.physics.0.query_pipeline_with_filter(QueryFilter::only_fixed());
        for a in loose.iter().filter(|a| !first && (a.wants || fixed_wants)) {
            let near = fixed.intersect_aabb_conservative(a.area.loosened(TOUCH));
            for (i, c) in near.filter_map(|(_, c)| Some((self.find(c.user_data as u32)?, c))).filter(|(i, _)| still(*i)) {
                solid(i, Some(c)).iter().for_each(|b| compare(a, b));
            }
        }
        // From left to right, so that only neighbors are compared.
        crate::sort::sort_by(&mut loose, |a, b| a.area.mins.x.total_cmp(&b.area.mins.x));
        for (n, a) in loose.iter().enumerate() {
            loose[n + 1..].iter().take_while(|b| b.area.mins.x <= a.area.maxs.x).for_each(|b| compare(a, b));
        }
        crate::sort::sort_by(&mut out, |a, b| a.cmp(b));
        // Somebody can stand on two squares of the same hills.
        out.dedup();
        out
    }

    /// Whether two things that touched are still so close that this is not over. On very wide floors `touching` can miss a tick.
    fn stay(&self, shapes: &Shapes, pair: (u32, u32)) -> bool {
        let Some([a, b]) = self.find(pair.0).zip(self.find(pair.1)).map(|p| [p.0, p.1].map(|i| self.outside(shapes, i))) else {
            return false;
        };
        a.zip(b).is_some_and(|(a, b)| way_out((&a.0, &*a.1.0), (&b.0, &*b.1.0), TOUCH * 2.0).is_some())
    }

    /// How fast two things that touch now came together, along the line between the places where they met.
    fn closing(&self, was: &[Was], game: &Game, shapes: &Shapes, a: usize, b: usize) -> f32 {
        let before =
            |i: usize| was.binary_search_by_key(&i, |w| w.0).map_or((self.things[i].at, [0.0; 3]), |n| (was[n].1, was[n].2));
        let speed = |i: usize| {
            // The blow already changed the speed of these.
            let struck = matches!(game.kinds[self.things[i].kind].body, Body::Dynamic | Body::Character | Body::Soft);
            Vector::from(if struck { before(i).1 } else { self.things[i].vel })
        };
        let between = speed(a) - speed(b);
        let (one, two) = (self.outside(shapes, a), self.outside(shapes, b));
        let (Some(one), Some(two)) = (&one, &two) else {
            let (hills, other) = if one.is_none() { (a, b) } else { (b, a) };
            let faces = self.slope(game, self.things[other].at.into());
            return (speed(hills) - speed(other)).dot(faces).max(0.0);
        };
        let way = |i: usize, pose: &Pose| pose.translation - Vector::from(before(i).0);
        let (wa, wb) = (way(a, &one.0), way(b, &two.0));
        let start = |pose: &Pose, way: Vector| Pose::from_parts(pose.translation - way, pose.rotation);
        let options = ShapeCastOptions { target_distance: TOUCH, ..ShapeCastOptions::with_max_time_of_impact(1.0) };
        let hit = cast_shapes(&start(&one.0, wa), wa, &*one.1.0, &start(&two.0, wb), wb, &*two.1.0, options);
        let faces = hit.ok().flatten().map(|h| one.0.rotation * h.normal1);
        let near = || way_out((&one.0, &*one.1.0), (&two.0, &*two.1.0), TOUCH * 2.0).map(|n| -n.0);
        faces.or_else(near).filter(|n| n.is_finite()).map_or(between.length(), |n| between.dot(n).max(0.0))
    }

    /// Pairs where something starts inside a solid thing, deeper than a touch.
    pub fn stuck_together(&self, game: &Game, shapes: &Shapes) -> Vec<(usize, usize)> {
        let loose = |i: usize| matches!(game.kinds[self.things[i].kind].body, Body::Character | Body::Dynamic);
        let solid = |i: usize| !matches!(game.kinds[self.things[i].kind].body, Body::Trigger | Body::Soft);
        let depth = |i: usize, j: usize| {
            let (a, b) = (&self.things[i], &self.things[j]);
            // Nobody is in a stance before the first tick, but it is known which one that will be.
            let body = |t: &Thing| game.kinds[t.kind].lower(&t.fields).map(|l| l.0.clone()).or(shapes[t.kind].clone());
            let (Some(sa), Some(sb)) = (body(a), body(b)) else { return 0.0 };
            if game.passes(a.kind, b.kind) {
                return 0.0;
            }
            way_out((&a.pose(), &*sa), (&b.pose(), &*sb), 0.0).map_or(0.0, |c| -c.1)
        };
        // Before the first tick all are awake.
        let still: Vec<_> = self.things.awake().map(|i| (i, self.things[i].at, [0.0; 3])).collect();
        let pairs = self.touching(&still, game, shapes, |_| true, true);
        pairs.into_iter().filter(|&(i, j)| (loose(i) || loose(j)) && solid(i) && solid(j) && depth(i, j) > 0.05).collect()
    }

    /// One number for the whole visible state. Two runs that agree on it to the end took the same path.
    pub fn hash(&self) -> u64 {
        let mut b: Vec<u8> = Vec::new();
        b.extend(self.tick.to_le_bytes());
        b.extend(self.rng.0.to_le_bytes());
        b.extend(self.next_id.to_le_bytes());
        b.extend(format!("{} {:?} {:?}", self.level, self.over, self.game).bytes());
        if self.joints() > 0 {
            b.extend(format!("{} joints", self.joints()).bytes());
        }
        if self.aim != [None; 2] {
            b.extend(format!("{:?}", self.aim).bytes());
        }
        if !self.later.is_empty() {
            b.extend(format!("{:?}", self.later).bytes());
        }
        if !self.runs.is_empty() {
            b.extend(hash_runs(&self.runs).bytes());
        }
        if !self.deeds.is_empty() {
            b.extend(format!("{:?}", self.deeds).bytes());
        }
        if !self.told.is_empty() {
            b.extend(format!("{:?}", self.told).bytes());
        }
        if !self.slots.is_empty() {
            b.extend(format!("{:?}", self.slots).bytes());
        }
        if !self.waits.is_empty() {
            b.extend(format!("{:?}", self.waits).bytes());
        }
        if !self.touches.is_empty() {
            b.extend(format!("{:?}", self.touches).bytes());
        }
        if !self.grown.taken.is_empty() {
            b.extend(format!("{:?}", self.grown.taken).bytes());
        }
        if !self.near.spots.is_empty() {
            self.near.bytes(self, &mut b);
        }
        if let Some(menu) = self.menu {
            b.extend(format!("{menu:?}").bytes());
        }
        b.extend(self.gears().flatten());
        b.extend(self.limbs().flatten().flat_map(|n| n.to_bits().to_le_bytes()));
        let mut h = hash(&b);
        for t in self.things.iter() {
            // One thing at a time, because all their texts together can be large.
            b.clear();
            self.bytes(t, &mut b);
            h = hash_more(h, &b);
        }
        h
    }

    /// What the hash takes of a thing.
    pub(crate) fn bytes(&self, t: &Thing, b: &mut Vec<u8>) {
        b.extend(t.id.to_le_bytes());
        let spin = t.body.and_then(|h| self.physics.0.bodies.get(h)).map_or([0.0; 3], |b| b.angvel().into());
        for n in t.at.iter().chain(&t.vel).chain([&t.turn]).chain(t.rot.iter().flatten()).chain(&spin) {
            b.extend(n.to_bits().to_le_bytes());
        }
        let jump = (t.stood, t.asked, t.jumped);
        b.extend(format!("{} {} {:?} {jump:?} {} {:?}", t.kind, t.grounded, t.ride, t.started, t.fields).bytes());
        if let Some(g) = &t.glide {
            b.extend(format!("{g:?}").bytes());
        }
        for p in t.soft.iter().filter_map(|s| self.physics.0.soft_bodies.get(*s)).flat_map(|s| s.particles()) {
            for n in p.position().to_array().into_iter().chain(p.velocity().to_array()) {
                b.extend(n.to_bits().to_le_bytes());
            }
        }
        if t.shot {
            b.push(1);
        }
        if let Some(d) = &t.deed {
            b.extend(format!("{d:?}").bytes());
        }
        b.extend(t.motion.hanging());
        if let Some(p) = &t.part {
            b.extend(format!("{} {}", p.piece.key, p.held).bytes());
        }
        if let Some(m) = &t.mood {
            b.extend(format!("{m:?} {:?}", t.motion.went).bytes());
        }
        if let Some(c) = &t.climb {
            b.extend(format!("{c:?}").bytes());
        }
        if let Some(m) = &t.mind {
            b.extend(format!("{m:?}").bytes());
        }
        if let Some(w) = &t.way {
            b.extend(format!("{} {:?}", w.made, w.points.first().map(|p| p.0)).bytes());
        }
        // Rules can read it, so it can change what they do.
        if let Some(p) = &t.paint {
            b.extend(format!("{p:?}").bytes());
        }
    }
}

/// Something that happened, for sound, effects and reports.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub tick: u32,
    pub what: What,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// Which one, the kind of the thing it comes from and where that was, how high and how loud. For a loop, that it began.
    Sound(usize, Option<(usize, [f32; 3])>, [f32; 2]),
    /// A rule ended these loops.
    Hush(usize),
    Burst(usize),
    Flash(usize),
    Squash(usize),
    /// The kind, and the movement.
    Act(usize, String),
    Shake,
    /// The gamepad or the phone of a player shakes: how strongly, for how many seconds, and whose.
    Rumble([f32; 2], usize),
    Shot,
    Created(usize),
    Removed(usize),
    Print(String),
    /// What a timeline does.
    Timeline(String),
    /// A level began, by a rule.
    Level(usize),
}

/// A running game.
pub struct Sim {
    pub shared: Rc<Shared>,
    pub rules: Rules,
}

impl Sim {
    /// Begins with values from an earlier game, and tells which do not fit. Only before the first tick.
    pub fn put(&self, saved: &str) -> Vec<String> {
        let w = &mut *self.shared.world.borrow_mut();
        crate::saved::put(&self.shared.game, saved, &mut w.game, &mut w.slots)
    }

    pub fn new(game: &Rc<Game>, seed: u64, level: usize) -> Result<Self, Vec<String>> {
        let shapes = shapes(game);
        let world = World::new(game, &shapes, seed, level).map_err(|e| vec![e])?;
        let shared = Shared::new(game.clone(), shapes, world);
        let rules = Rules::load(&shared)?;
        let busy = |kind: &usize| rules.has(*kind, 0) || rules.has(*kind, 1);
        if let Some(kind) = game.sown.iter().flatten().map(|s| s.like.kind).find(busy) {
            let (name, wide) = (&game.kinds[kind].name, land::STORED);
            return Err(vec![format!(
                "{name}: what is scattered on hills wider than {wide} comes and goes, so it cannot have a start or tick rule"
            )]);
        }
        Ok(Self { rules, shared })
    }

    pub fn world(&self) -> Ref<'_, World> {
        self.shared.world.borrow()
    }

    pub fn snapshot(&self) -> World {
        self.world().clone()
    }

    pub fn restore(&self, w: &World) {
        *self.shared.world.borrow_mut() = w.clone();
        self.shared.events.borrow_mut().retain(|e| e.tick < w.tick);
    }

    /// Tells both of each pair that touched until now and passes a test that this is over. Whether there were any.
    fn part(&self, over: impl Fn(&World, (u32, u32)) -> bool) -> Result<bool, String> {
        let world = &self.shared.world;
        let gone: Vec<_> = { world.borrow().touches.iter().copied().filter(|p| over(&world.borrow(), *p)).collect() };
        for (a, b) in &gone {
            world.borrow_mut().touches.remove(&(*a, *b));
            for (me, other) in [(a, b), (b, a)] {
                // One that was removed in this tick is still there to be asked.
                let pair = { world.borrow().find(*me).zip(world.borrow().things.binary_search_by_key(other, |t| t.id).ok()) };
                if let Some((me, other)) = pair {
                    self.rules.call(LEAVE, me, Some(other))?;
                }
            }
        }
        Ok(!gone.is_empty())
    }

    /// Runs one tick: the start and tick rules, then all movement, then the rules for touches, then what things were told. Does nothing once the game is over.
    /// What was slid, switched or chosen on the screen goes into the fields of the game, in a menu that waits too.
    fn set(&self, keys: &Keys) {
        let s = &self.shared;
        let open = s.world.borrow().menu.map(|m| m.0);
        for (line, n) in &keys.sets {
            // The other computer may say anything, and a play can choose what is not there.
            let Some((h, sets)) = s.game.hud.get(*line).and_then(|h| Some((h, h.sets.as_ref()?))) else { continue };
            let w = &mut *s.world.borrow_mut();
            match sets.value(*n, &w.game).filter(|_| h.menu.is_none() || h.menu == open) {
                Some(v) => w.game[sets.field] = v,
                None => {
                    let text = format!("{} cannot be chosen: it is not on the screen", s.game.fields[sets.field].0);
                    s.events.borrow_mut().push(Event { tick: w.tick, what: What::Print(text) });
                }
            }
        }
    }

    pub fn step(&self, keys: Keys) -> Result<(), String> {
        let s = &self.shared;
        if s.world.borrow().over.is_some() {
            return Ok(());
        }
        self.set(&keys);
        if let Some((menu, true)) = { s.world.borrow().menu } {
            let chosen = |b: usize| s.game.controls.get(b).is_some_and(|c| keys.pressed.contains(&c.0));
            if !s.game.hud.iter().any(|h| h.menu == Some(menu) && h.button.is_some_and(chosen)) {
                let w = &mut *s.world.borrow_mut();
                w.wait();
                crate::hud::stir(&s.game, w);
                return Ok(());
            }
        }
        for (now, new) in s.world.borrow_mut().aim.iter_mut().zip(keys.aim) {
            *now = new.or(*now);
        }
        let holds = s.world.borrow_mut().holds(&s.game, &keys);
        *s.keys.borrow_mut() = if holds { Keys::default() } else { keys };
        s.steps.set(0);
        let alive = |i: usize| s.world.borrow().things.get(i).is_some_and(|t| t.alive);
        let due = s.world.borrow_mut().due();
        for (run, id, name) in due {
            let i = s.world.borrow().find(id);
            if let Some(i) = i {
                self.scene(run, i, &name)?;
            }
        }
        let moments = s.world.borrow_mut().moments(&s.game);
        for (i, name) in moments.into_iter().filter(|m| alive(m.0)) {
            self.rules.later(i, name)?;
        }
        s.world.borrow_mut().sense(&s.game, &s.shapes);
        let mut from = 0;
        // The list can grow while this runs, so that a thing made now also starts now.
        while let Some(i) = { s.world.borrow().things.next(from) } {
            let started = s.world.borrow().things[i].started;
            if alive(i) && !started {
                s.world.borrow_mut().things[i].started = true;
                self.rules.call(0, i, None)?;
            }
            let new = if alive(i) { s.world.borrow_mut().think(&s.game, i) } else { None };
            if let Some((name, why)) = new {
                let kind = s.world.borrow().things[i].kind;
                s.log(What::Act(kind, name));
                self.rules.look(|| format!("thinks of {}: {why}", s.game.kinds[kind].name));
            }
            if alive(i) {
                self.rules.call(1, i, None)?;
            }
            if alive(i) {
                self.rules.state(i)?;
            }
            from = i + 1;
        }
        self.timelines()?;
        let changed = s.world.borrow_mut().stances(&s.game, &s.shapes);
        for (kind, to) in changed {
            s.log(What::Act(kind, s.game.kinds[kind].stances[to].name.clone()));
        }
        let wanted = s.world.borrow_mut().avoid(&s.game, &s.shapes);
        let clock = || s.clock.get().map_or(0.0, |now| now());
        let began = clock();
        let was = s.world.borrow_mut().advance(&s.game, &s.shapes);
        for (i, [x, z]) in wanted {
            let t = &mut s.world.borrow_mut().things[i];
            (t.vel[0], t.vel[2]) = (x, z);
        }
        let moved = clock();
        self.rules.look(|| "movement".into());
        let touched = clock();
        let breaks = |kind: usize| {
            let k = &s.game.kinds[kind];
            k.breaks.is_some() || k.of.is_some_and(|of| s.game.kinds[of].breaks.as_ref().is_some_and(|b| b.holds.is_some()))
        };
        let meets = |kind: usize| self.rules.has(kind, HIT) || self.rules.has(kind, LEAVE);
        let wants = |kind: usize| self.rules.has(kind, 2) || meets(kind) || breaks(kind) || s.game.kinds[kind].mind.is_some();
        let pairs = s.world.borrow().touching(&was, &s.game, &s.shapes, wants, false);
        let (now, speeds) = {
            let w = s.world.borrow();
            let ids = |p: &(usize, usize)| (w.things[p.0].id, w.things[p.1].id);
            let wanted = pairs.iter().filter(|p| meets(w.things[p.0].kind) || meets(w.things[p.1].kind));
            let now = wanted.map(ids).chain(w.touches.iter().copied().filter(|p| w.stay(&s.shapes, *p)));
            let now: BTreeSet<(u32, u32)> = now.collect();
            let new = |p: &(usize, usize)| now.contains(&ids(p)) && !w.touches.contains(&ids(p));
            let speed = |p| new(p).then(|| w.closing(&was, &s.game, &s.shapes, p.0, p.1));
            let speeds: Vec<Option<f32>> = pairs.iter().map(speed).collect();
            (now, speeds)
        };
        // Worked out before any rule runs, as these can move things.
        let blows = {
            let w = s.world.borrow();
            let blow = |me: usize, other: usize| {
                breaks(w.things[me].kind).then(|| w.blow(&s.game, me, other, w.closing(&was, &s.game, &s.shapes, me, other)))?
            };
            pairs.iter().map(|(a, b)| [blow(*a, *b), blow(*b, *a)]).collect::<Vec<_>>()
        };
        s.physics.set(s.physics.get() + moved - began + clock() - touched);
        self.part(|_, pair| !now.contains(&pair))?;
        s.world.borrow_mut().touches.extend(now);
        for (((a, b), speed), blows) in pairs.into_iter().zip(speeds).zip(blows) {
            for (me, other) in [(a, b), (b, a)] {
                let feels = {
                    let w = s.world.borrow();
                    alive(a) && alive(b) && World::minds(&s.game, w.things[me].kind, w.things[other].kind)
                };
                if feels {
                    s.world.borrow_mut().notice(&s.game, me, other, "touch");
                }
                if let Some(speed) = speed.filter(|_| alive(a) && alive(b)) {
                    self.rules.hit(me, other, speed)?;
                }
            }
            if alive(a) && alive(b) {
                self.rules.call(2, a, Some(b))?;
                if alive(b) {
                    self.rules.call(2, b, Some(a))?;
                }
            }
            for ([me, other], blow) in [[a, b], [b, a]].into_iter().zip(blows).filter_map(|(pair, blow)| Some((pair, blow?))) {
                let id = s.world.borrow().things[other].id;
                if alive(me) && s.world.borrow().things[me].part.is_none() {
                    self.rules.told(me, "break", Some(&Value::Thing(Some(id))))?;
                }
                if alive(me) {
                    let mut w = s.world.borrow_mut();
                    let spins = std::mem::take(&mut w.spins);
                    let before = |i: usize| {
                        let n = was.binary_search_by_key(&i, |w| w.0).ok()?;
                        let spin = spins.binary_search_by_key(&i, |w| w.0).map_or(Vector::ZERO, |n| spins[n].1);
                        Some([was[n].2.into(), spin])
                    };
                    let kind = w.things[me].kind;
                    w.smash(&s.game, &s.shapes, [me, other], blow, before)?;
                    w.spins = spins;
                    drop(w);
                    if s.game.kinds[kind].of.is_none() {
                        s.log(What::Removed(kind));
                    }
                }
            }
        }
        // What they tell others now waits for the next tick, so two that answer each other do not go on for ever.
        let told = std::mem::take(&mut s.world.borrow_mut().told);
        for (id, rule, with) in told {
            let i = s.world.borrow().find(id);
            if let Some(i) = i {
                self.rules.told(i, &rule, with.as_ref())?;
            }
        }
        // A rule for the end of a touch can remove things too.
        while self.part(|w, pair| w.find(pair.0).is_none() || w.find(pair.1).is_none())? {}
        // Still in this tick, so that rewinding to the start of the level keeps it.
        let next = s.world.borrow().next_level;
        if let Some(level) = next {
            s.log(What::Level(level));
        }
        let mut w = s.world.borrow_mut();
        w.tick += 1;
        w.tidy(&s.game);
        w.come(&s.game, &s.shapes, false, false)?;
        w.grow(&s.game, &s.shapes)?;
        w.things.sweep();
        w.things.rest(|t| t.idle(&s.game.kinds[t.kind]) && !self.rules.has(t.kind, 1));
        let now = w.tick;
        w.show.bursts.retain(|b| now <= b.0 + SPARKS);
        if let Some(level) = w.next_level.take() {
            w.enter(&s.game, &s.shapes, level)?;
        }
        if !w.show.loops.is_empty() {
            let mut loops = std::mem::take(&mut w.show.loops);
            loops.retain(|(of, _), _| of.is_none_or(|id| w.find(id).is_some()));
            w.show.loops = loops;
        }
        if !w.waits.is_empty() {
            let mut waits = std::mem::take(&mut w.waits);
            waits.retain(|key, ends| {
                ends.retain(|end| *end > now);
                !ends.is_empty() && w.find(key.0).is_some()
            });
            w.waits = waits;
        }
        crate::hud::stir(&s.game, &mut w);
        drop(w);
        if next.is_some() {
            self.rules.look(|| "the new level".into());
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    /// A shape without a body would be seen, and everything would fall through it.
    #[test]
    fn every_rock_and_prism_can_be_touched() {
        for i in 1..60 {
            let (x, y, z) = (0.3 * i as f32, 0.02 + i as f32 % 7.0, 1.0 + i as f32 % 5.0);
            assert!(shape(&format!("rock {x} {y} {z}")).is_some(), "rock {x} {y} {z}");
        }
        for turned in [
            ".3 0 .5 .4 .2 1.2",
            "0 0 .001 .0005 0 .001",
            "500 0 500 .001",
            "0 -250 .001 0 0 250",
            "500 0 0 500",
            "0 0 .5 0 .6 .4 .55 .4 .4 .05 0 .05",
        ] {
            let body = shape(&format!("turned {turned}")).expect(turned).compute_local_aabb();
            assert!(body.half_extents().is_finite() && body.half_extents().min_element() > 0.0, "{turned}");
        }
        for sides in 3..=24 {
            for size in ["1 .02", "1 .5", ".1 6", "40 1"] {
                assert!(shape(&format!("prism {sides} {size}")).is_some(), "prism {sides} {size}");
            }
        }
    }

    #[test]
    fn matches_published_vectors() {
        // Reference outputs of splitmix64 for seed 0, and of 64-bit FNV-1a.
        let mut r = Rng(0);
        assert_eq!([r.next_u64(), r.next_u64()], [0xE220_A839_7B1D_CDAF, 0x6E78_9E6A_A1B9_65F4]);
        assert_eq!(hash(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(hash(b"a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    fn a_copied_generator_continues_the_same() {
        let mut a = Rng(42);
        a.unit();
        let mut b = a;
        let (x, y): (Vec<f32>, Vec<f32>) = ((0..100).map(|_| a.unit()).collect(), (0..100).map(|_| b.unit()).collect());
        assert_eq!(x, y);
        assert!(x.iter().all(|v| (0.0..1.0).contains(v)));
    }
}
