//! Figures that fall down limp: eleven bodies of the physics engine, joined like those of a person. How large they are comes from the
//! shape of the thing and never from its model, because what is drawn can differ a little between systems.

use crate::figure::{Node, Rig};
use crate::sim::{Shapes, World};
use crate::soft::PARTS;
use crate::world::{Body, Game};
use rapier3d::glamx::{Mat4, Vec3};
use rapier3d::prelude::*;

/// Figures that are limp at once.
pub const MOST: usize = 20;
/// Ticks until all of it is seen as the bodies lie, and until it stands again.
const FALLS: f32 = 12.0;
const RISES: f32 = 48.0;
const MASS: f32 = 80.0;

/// A thing that is limp, or was until a moment ago.
#[derive(Clone, Debug)]
pub struct Limp {
    id: u32,
    /// Nothing while it gets up, and how they lay then, seen from the thing.
    pub(crate) bodies: Vec<RigidBodyHandle>,
    lay: Vec<Mat4>,
    /// What joins each of them but the first to another.
    joints: Vec<ImpulseJointHandle>,
    /// The movement that it still tries to do, and with how much strength.
    drive: Option<(usize, f32)>,
    pub(crate) since: u32,
}

/// A part of the body, seen from between the feet of somebody who is 1 high and looks toward +z.
struct Part {
    /// The part that it hangs on, where that is, and where it ends.
    on: usize,
    from: Vec3,
    to: Vec3,
    wide: f32,
    /// How much of the whole weight it has.
    heavy: f32,
    /// How far it turns around each axis, in radians.
    turns: [[f32; 2]; 3],
}

/// The hips, the chest and the head, and on each side the upper and the lower arm, and the upper and the lower leg.
fn parts() -> Vec<Part> {
    let part = |on, [x, y]: [f32; 2], [to_x, to_y]: [f32; 2], wide, heavy, turns| Part {
        on,
        from: Vec3::new(x, y, 0.0),
        to: Vec3::new(to_x, to_y, 0.0),
        wide,
        heavy,
        turns,
    };
    let mut all = vec![
        part(0, [0.0, 0.5], [0.0, 0.56], 0.08, 0.2, [[0.0; 2]; 3]),
        part(0, [0.0, 0.62], [0.0, 0.76], 0.09, 0.27, [[-0.3, 0.7], [-0.4, 0.4], [-0.4, 0.4]]),
        part(1, [0.0, 0.86], [0.0, 0.93], 0.06, 0.08, [[-0.5, 0.7], [-0.8, 0.8], [-0.5, 0.5]]),
    ];
    for s in [1.0, -1.0] {
        let side = |from: f32, to: f32| if s > 0.0 { [from, to] } else { [-to, -from] };
        let i = all.len();
        all.extend([
            part(1, [s * 0.115, 0.8], [s * 0.13, 0.64], 0.03, 0.03, [[-2.4, 0.8], [-0.6, 0.6], side(-0.1, 1.5)]),
            part(i, [s * 0.13, 0.63], [s * 0.14, 0.49], 0.025, 0.02, [[-2.3, 0.0], [0.0; 2], [0.0; 2]]),
            part(0, [s * 0.055, 0.5], [s * 0.055, 0.3], 0.045, 0.11, [[-1.7, 0.4], [-0.3, 0.3], side(-0.1, 0.6)]),
            part(i + 2, [s * 0.055, 0.28], [s * 0.055, 0.05], 0.035, 0.065, [[0.0, 2.3], [0.0; 2], [0.0; 2]]),
        ]);
    }
    all
}

/// The same body as bones, which those of a model can follow. Hands and feet come last.
pub fn rig() -> Rig {
    const NAMES: [&str; 11] =
        ["hips", "chest", "head", "arm l", "forearm l", "thigh l", "shin l", "arm r", "forearm r", "thigh r", "shin r"];
    let all = parts();
    let mut nodes = vec![Node { id: 0, parent: 0, own: Mat4::IDENTITY }];
    for (i, p) in all.iter().enumerate() {
        let (parent, from) = if i == 0 { (0, Vec3::ZERO) } else { (p.on + 1, all[p.on].from) };
        nodes.push(Node { id: i + 1, parent, own: Mat4::from_translation(p.from - from) });
    }
    for (on, _) in ENDS {
        nodes.push(Node { id: nodes.len(), parent: on + 1, own: Mat4::from_translation(all[on].to - all[on].from) });
    }
    let name = |id: usize| NAMES.iter().copied().chain(ENDS.map(|e| e.1)).nth(id.wrapping_sub(1)).unwrap_or("").to_string();
    Rig::new(&nodes, &(1..nodes.len()).collect::<Vec<_>>(), name).0
}

/// What is at the end of a part.
const ENDS: [(usize, &str); 4] = [(4, "hand l"), (6, "foot l"), (8, "hand r"), (10, "foot r")];

impl World {
    /// Lets a figure fall down, or gets it up where it lies. Says whether it is limp now. `drive` is as in `Limp`.
    pub fn limp(
        &mut self,
        game: &Game,
        shapes: &Shapes,
        i: usize,
        falls: bool,
        drive: Option<(usize, f32)>,
    ) -> Result<bool, String> {
        let k = &game.kinds[self.things[i].kind];
        let (Some(figure), Some(shape)) = (&k.figure, &shapes[self.things[i].kind]) else {
            return Err(format!("{} cannot be limp: it needs a \"shape\", and a \"model\" with bones and movements", k.name));
        };
        if !matches!(k.body, Body::Character | Body::Moving) {
            return Err(format!("{} cannot be limp: its body must be \"character\" or \"moving\"", k.name));
        }
        if !figure.can_fall() {
            return Err(format!(
                "{} cannot be limp: no bone of its model is called like a part of a body, such as \"hips\"",
                k.name
            ));
        }
        if let Some(limp) = self.limps.iter_mut().find(|l| falls && l.id == self.things[i].id && !l.bodies.is_empty()) {
            limp.drive = drive;
        }
        if !self.things[i].alive || falls == self.things[i].limp {
            return Ok(self.things[i].limp);
        }
        let id = self.things[i].id;
        self.things[i].climb = None;
        if !falls {
            let high = shape.compute_local_aabb().extents().y;
            return Ok(!self.get_up(i, high, k.layer));
        }
        self.limps.retain(|l| l.id != id);
        if self.limps() >= MOST {
            return Ok(false);
        }
        let area = shape.compute_local_aabb();
        let (t, high) = (&mut self.things[i], area.extents().y);
        let stands = t.pose() * Pose::from_translation(Vector::Y * area.mins.y);
        let speed = Vector::from(t.vel);
        // Nobody falls straight down: it goes on as it went, or falls on its back.
        let flat = Vector::new(speed.x, 0.0, speed.z);
        let lean = if flat.length() > 0.5 { flat.normalize() } else { stands.rotation * Vector::NEG_Z };
        t.limp = true;
        let physics = &mut self.physics.0;
        if let Some(b) = t.body.and_then(|b| physics.bodies.get_mut(b)) {
            b.set_enabled(false);
        }
        let all = parts();
        let (mut bodies, mut joints) = (Vec::<RigidBodyHandle>::new(), Vec::new());
        for p in &all {
            let pose = stands * Pose::from_translation(p.from * high);
            let body = RigidBodyBuilder::dynamic().pose(pose).linvel(speed + lean * p.from.y * 3.0);
            let body = body.linear_damping(0.1).angular_damping(2.0).ccd_enabled(true);
            let shape = ColliderBuilder::capsule_from_endpoints(Vector::ZERO, (p.to - p.from) * high, p.wide * high);
            let shape = shape.mass(p.heavy * MASS).friction(1.0).user_data(PARTS | u128::from(id)).collision_groups(k.layer);
            let (new, _) = physics.insert(body, shape);
            if let Some(&on) = bodies.get(p.on) {
                let mut free = JointAxesMask::LOCKED_SPHERICAL_AXES;
                if p.turns[1] == [0.0; 2] {
                    free |= JointAxesMask::ANG_Y | JointAxesMask::ANG_Z;
                }
                let joint = GenericJointBuilder::new(free).local_anchor1((p.from - all[p.on].from) * high);
                let mut joint = joint.contacts_enabled(false);
                for (axis, limits) in [JointAxis::AngX, JointAxis::AngY, JointAxis::AngZ].into_iter().zip(p.turns) {
                    if limits != [0.0; 2] {
                        joint = joint.limits(axis, limits);
                    }
                }
                joints.push(physics.insert_impulse_joint(on, new, joint.build()));
            }
            bodies.push(new);
        }
        self.limps.push(Limp { id, bodies, lay: Vec::new(), joints, drive, since: self.tick });
        Ok(true)
    }

    /// It stands on what is under its hips. Walking then brings it out of walls that are too close.
    /// False when something above is too low for that, and then it goes on lying there.
    fn get_up(&mut self, i: usize, high: f32, layer: InteractionGroups) -> bool {
        let lay = self.lies(i).map(|l| l.0).unwrap_or_default();
        let t = &mut self.things[i];
        let Some(limp) = self.limps.iter_mut().find(|l| l.id == t.id) else { return true };
        let physics = &mut self.physics.0;
        if let Some(hips) = limp.bodies.first().and_then(|b| physics.bodies.get(*b)) {
            let solid = |_: ColliderHandle, c: &Collider| c.user_data & PARTS == 0;
            let filter = QueryFilter::default().exclude_sensors().groups(layer).predicate(&solid);
            let down = Ray::new(hips.translation(), -Vector::Y);
            let floor = physics.cast_ray(&down, high, true, filter).map(|hit| hit.1);
            let up = Ray::new(down.origin, Vector::Y);
            if physics.cast_ray(&up, high - floor.unwrap_or(0.0), true, filter).is_some() {
                return false;
            }
            if let Some(far) = floor {
                t.at[1] = down.origin.y - far + high / 2.0 + 0.01;
            }
        }
        (t.limp, t.vel, t.ride, t.stood) = (false, [0.0; 3], None, None);
        for b in std::mem::take(&mut limp.bodies) {
            physics.remove_body(b);
        }
        (limp.lay, limp.since) = (lay, self.tick);
        if let Some(b) = t.body.and_then(|b| physics.bodies.get_mut(b)) {
            b.set_enabled(true);
            b.set_position(t.pose(), true);
        }
        true
    }

    /// Before each physics step: whoever has some strength left turns every joint toward how his movement has it.
    pub(crate) fn strain(&mut self, game: &Game) {
        for l in self.limps.iter().filter(|l| !l.bodies.is_empty()) {
            let Some((t, (which, strength))) = self.find(l.id).map(|i| &self.things[i]).zip(l.drive) else { continue };
            let figure = game.kinds[t.kind].figure.as_ref();
            let Some(all) = figure.and_then(|f| f.holds_itself(which, self.tick - l.since)) else { continue };
            for ((joint, p), q) in l.joints.iter().zip(parts().iter().skip(1)).zip(all.into_iter().skip(1)) {
                let Some(joint) = self.physics.0.impulse_joints.get_mut(*joint, strength > 0.0) else { continue };
                let q = if q.w < 0.0 { -q } else { q };
                for (axis, (part, limits)) in
                    [JointAxis::AngX, JointAxis::AngY, JointAxis::AngZ].into_iter().zip([q.x, q.y, q.z].into_iter().zip(p.turns))
                {
                    if limits != [0.0; 2] {
                        let to = (libm::asinf(part.clamp(-1.0, 1.0)) * 2.0).clamp(limits[0], limits[1]);
                        joint.data.set_motor(axis, to, 0.0, 12000.0 * strength * strength, 200.0 * strength);
                    }
                }
            }
        }
    }

    /// What a limp thing is for rays and for touch: all its parts as they lie, seen from its hips.
    pub(crate) fn limbs_of(&self, i: usize) -> Option<(Pose, SharedShape)> {
        let t = &self.things[i];
        let limp = self.limps.iter().find(|l| t.limp && l.id == t.id)?;
        let all = limp.bodies.iter().filter_map(|b| self.physics.0.bodies.get(*b));
        let all: Vec<_> =
            all.filter_map(|b| Some((*b.position(), self.physics.0.colliders.get(*b.colliders().first()?)?))).collect();
        let hips = all.first()?.0;
        let part = |(pose, c): &(Pose, &Collider)| (hips.inverse() * *pose, c.shared_shape().clone());
        Some((hips, SharedShape::compound(all.iter().map(part).collect())))
    }

    /// After each physics step: a limp thing is where it would stand, over its hips.
    pub(crate) fn place_limps(&mut self, shapes: &Shapes) {
        let now = self.tick;
        for mut limp in std::mem::take(&mut self.limps) {
            let Some(i) = self.find(limp.id) else {
                for b in limp.bodies {
                    self.physics.0.remove_body(b);
                }
                continue;
            };
            let t = &mut self.things[i];
            let all: Vec<&RigidBody> = limp.bodies.iter().filter_map(|b| self.physics.0.bodies.get(*b)).collect();
            if let (Some(hips), Some(shape)) = (all.first(), &shapes[t.kind]) {
                let area = shape.compute_local_aabb();
                let low = all.iter().filter_map(|b| b.colliders().first()).filter_map(|c| self.physics.0.colliders.get(*c));
                let low = low.map(|c| c.compute_aabb().mins.y).fold(f32::MAX, f32::min);
                t.at = [hips.translation().x, low - area.mins.y, hips.translation().z];
                (t.vel, t.grounded) = (hips.linvel().into(), false);
                // Whoever falls out of the world falls no faster than others.
                t.vel = t.vel.map(|v| if v.is_finite() { v } else { 0.0 });
            } else {
                limp.bodies.clear();
            }
            if !limp.bodies.is_empty() || now.saturating_sub(limp.since) < RISES as u32 {
                self.limps.push(limp);
            }
        }
    }

    /// A blast throws every part by itself, so that it tumbles.
    pub(crate) fn toss(&mut self, i: usize, from: Vector, radius: f32, speed: f32) {
        let Some(limp) = self.limps.iter().find(|l| l.id == self.things[i].id) else { return };
        for b in &limp.bodies {
            let Some(b) = self.physics.0.bodies.get_mut(*b) else { continue };
            let way = b.translation() - from;
            let strength = speed * (1.0 - way.length() / radius).max(0.0);
            let way = (way.normalize_or_zero() + Vector::Y * 0.5).normalize_or_zero();
            b.set_linvel(b.linvel() + way * strength, true);
        }
    }

    /// How the bones of `rig` lie, seen from between the feet of a thing that is 1 high, and how much of that is seen.
    /// Who gets up bends his knees, and the last number is how deep.
    pub fn lies(&self, i: usize) -> Option<(Vec<Mat4>, f32, f32)> {
        let t = &self.things[i];
        let limp = self.limps.iter().find(|l| l.id == t.id)?;
        let gone = self.tick.saturating_sub(limp.since) as f32;
        if limp.bodies.is_empty() {
            let part = (gone / RISES).min(1.0);
            let up = part * part * (3.0 - 2.0 * part);
            return Some((limp.lay.clone(), 1.0 - up, 0.9 * up * libm::sinf(part * std::f32::consts::PI)));
        }
        let body = |b: &RigidBodyHandle| self.physics.0.bodies.get(*b).map(|b| *b.position());
        let all: Vec<Pose> = limp.bodies.iter().filter_map(body).collect();
        let high = self.physics.0.colliders.get(*self.physics.0.bodies.get(t.body?)?.colliders().first()?)?;
        let area = high.shape().compute_local_aabb();
        let feet =
            Pose::from_parts(Vector::from(t.at) + Vector::Y * area.mins.y, Rotation::from_rotation_y(t.motion.face.to_radians()));
        let seen = |p: Pose| {
            let p = feet.inverse() * p;
            Mat4::from_rotation_translation(p.rotation, p.translation / area.extents().y)
        };
        let ends = parts();
        let ends =
            ENDS.iter().map(|(on, _)| all[*on] * Pose::from_translation((ends[*on].to - ends[*on].from) * area.extents().y));
        // The first bone holds all others.
        let out = std::iter::once(Mat4::IDENTITY).chain(all.iter().copied().chain(ends).map(seen)).collect();
        Some((out, (gone / FALLS).min(1.0), 0.0))
    }

    /// How many things are limp now.
    pub fn limps(&self) -> usize {
        self.limps.iter().filter(|l| !l.bodies.is_empty()).count()
    }

    /// For the hash of the world: where all parts are, and how fast.
    pub(crate) fn limbs(&self) -> impl Iterator<Item = [f32; 10]> {
        let drive =
            self.limps.iter().filter_map(|l| l.drive).map(|(n, much)| [n as f32, much, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        let all = self.limps.iter().flat_map(|l| &l.bodies).filter_map(|b| self.physics.0.bodies.get(*b));
        all.map(|b| {
            let ([x, y, z], [a, c, d, w], v) = (b.translation().to_array(), b.rotation().to_array(), b.linvel());
            [x, y, z, a, c, d, w, v.x, v.y, v.z]
        })
        .chain(drive)
    }
}
