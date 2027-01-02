//! Cloth and jelly: things made of points that the physics engine holds together. A picture of one is bent by its points, as
//! a figure is by its bones.

use crate::mesh::{self, Mesh, Vertex};
use crate::sim::{DT, Shapes, TOUCH, Thing, World};
use crate::world::Game;
use rapier3d::math::{Matrix, Pose, Vector};
use rapier3d::prelude::*;

/// What can be soft.
pub const SHAPES: [&str; 4] = ["cloth", "sheet", "box", "sphere"];
/// Which of its points stay where they are.
pub const PINS: [&str; 6] = ["top", "bottom", "left", "right", "corners", "edges"];
/// Points along the longest side.
const ACROSS: usize = 12;
const THROUGH: usize = 4;
/// Points in a world.
pub const MOST_POINTS: usize = 4000;
/// How far the physics engine keeps other things away from cloth, and from jelly.
const SKIN: f32 = 0.03;
/// A mark beside the id of a thing: characters walk through it and push it aside.
pub const PARTS: u128 = 1 << 32;
/// The same for those who go around each other, and so are never in each other's way.
pub const AVOIDS: u128 = 1 << 33;

/// What the kinds with the body "soft" have in common.
#[derive(Clone, Debug)]
pub struct Soft {
    builder: SoftBodyBuilder,
    /// Which points each point is tied to.
    near: Vec<Vec<u32>>,
    /// Where the front of cloth looks. Zero for what has an inside.
    front: Vector,
    /// How much room it takes.
    volume: f32,
    pub mesh: Mesh,
    /// As `Figure::holds`.
    pub holds: Vec<[u8; 8]>,
}

/// How many points lie along each side.
fn points<const N: usize>(size: [f32; N], most: usize) -> [usize; N] {
    let long = size.iter().copied().fold(0.0, f32::max);
    size.map(|s| ((s / long * (most - 1) as f32).round() as usize + 1).clamp(2, most))
}

impl Soft {
    /// `stiff` goes from 0 to 1.
    pub fn new(shape: &str, pins: Option<&str>, stiff: f32, mass: Option<f32>, friction: f32) -> Option<Self> {
        let (name, n) = mesh::parse(shape).ok()?;
        let (mut mesh, mut holds) = (Mesh::default(), Vec::new());
        let mut corner = |mesh: &mut Mesh, at: Vector, normal: Vector, by: &[(usize, u8)]| {
            mesh.vertices.push(Vertex::new(at.into(), normal.into(), [1.0; 3]));
            let mut hold = [0; 8];
            by.iter().enumerate().for_each(|(i, (point, part))| (hold[i], hold[i + 4]) = (*point as u8, *part));
            holds.push(hold);
        };
        let (mut b, front, volume) = match name {
            "cloth" | "sheet" => {
                let [nu, nv] = points([n[0], n[1]], ACROSS);
                let down = if name == "cloth" { -Vector::Y } else { Vector::Z };
                let (du, dv) = (Vector::X * (n[0] / (nu - 1) as f32), down * (n[1] / (nv - 1) as f32));
                let first = (Vector::X * n[0] + down * n[1]) * -0.5;
                let front = -du.cross(dv).normalize();
                // Drawn twice as fine as it is, and once for each side.
                let (wide, high) = (nu * 2 - 1, nv * 2 - 1);
                for side in [front, -front] {
                    let from = mesh.vertices.len() as u32;
                    for (i, j) in (0..wide).flat_map(|i| (0..high).map(move |j| (i, j))) {
                        let all =
                            [(i / 2, j / 2), (i.div_ceil(2), j / 2), (i / 2, j.div_ceil(2)), (i.div_ceil(2), j.div_ceil(2))];
                        let by: Vec<_> = all.iter().zip([63, 64, 64, 64]).map(|((i, j), part)| (i * nv + j, part)).collect();
                        corner(&mut mesh, first + du * (i as f32 / 2.0) + dv * (j as f32 / 2.0), side, &by);
                    }
                    for (i, j) in (0..wide - 1).flat_map(|i| (0..high - 1).map(move |j| (i, j))) {
                        let at = |i: usize, j: usize| from + (i * high + j) as u32;
                        let (a, b, c, d) = (at(i, j), at(i, j + 1), at(i + 1, j + 1), at(i + 1, j));
                        mesh.indices.extend(if side == front { [a, b, c, a, c, d] } else { [a, c, b, a, d, c] });
                    }
                }
                let mut b = SoftBodyBuilder::cloth(first, du, dv, nu, nv);
                b.material.edge_softness = SpringCoefficients::new(6.0 + 48.0 * stiff, 1.0);
                b.material.bend_softness = SpringCoefficients::new(1.0 + 29.0 * stiff * stiff, 1.0);
                (b, front, n[0] * n[1] * 0.3)
            }
            "box" => {
                let many = points([n[0], n[1], n[2]], THROUGH);
                let half = Vector::new(n[0], n[1], n[2]) / 2.0;
                for axis in 0..3 {
                    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                    for out in [false, true] {
                        let from = mesh.vertices.len() as u32;
                        let normal = Vector::AXES[axis] * if out { 1.0 } else { -1.0 };
                        for (i, j) in (0..many[u]).flat_map(|i| (0..many[v]).map(move |j| (i, j))) {
                            let mut cell = [0; 3];
                            (cell[axis], cell[u], cell[v]) = (if out { many[axis] - 1 } else { 0 }, i, j);
                            let at = |a: usize| half[a] * (2.0 * cell[a] as f32 / (many[a] - 1) as f32 - 1.0);
                            let point = (cell[0] * many[1] + cell[1]) * many[2] + cell[2];
                            corner(&mut mesh, Vector::new(at(0), at(1), at(2)), normal, &[(point, 255)]);
                        }
                        for (i, j) in (0..many[u] - 1).flat_map(|i| (0..many[v] - 1).map(move |j| (i, j))) {
                            let at = |i: usize, j: usize| from + (i * many[v] + j) as u32;
                            let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
                            mesh.indices.extend(if out { [a, b, c, a, c, d] } else { [a, c, b, a, d, c] });
                        }
                    }
                }
                let b = SoftBodyBuilder::cuboid(Vector::ZERO, half, many[0], many[1], many[2]);
                (b.cell_model(SoftBodyCellModel::NeoHookean), Vector::ZERO, n[0] * n[1] * n[2])
            }
            "sphere" => {
                let mut b = SoftBodyBuilder::sphere(Vector::ZERO, n[0], 1).shape_matching(true);
                // Their angles come from the math of the computer, which is not the same on all of them.
                b.dihedrals.clear();
                b.material.shape_matching_softness = SpringCoefficients::new(1.0 + 9.0 * stiff, 0.4);
                b.material.edge_softness = SpringCoefficients::new(3.0 + 27.0 * stiff, 1.0);
                let round = mesh::shape(shape).ok()?;
                for v in &round.vertices {
                    let at = Vector::from(v.at);
                    // The triangle under this corner, and how near it is to each of its three points.
                    let parts = |t: &[u32; 3]| {
                        let p = t.map(|i| b.positions[i as usize]);
                        let all = [p[1].cross(p[2]), p[2].cross(p[0]), p[0].cross(p[1])].map(|n| n.dot(at));
                        all.map(|n| n / all.iter().sum::<f32>().max(1e-9))
                    };
                    let least = |t: &&[u32; 3]| {
                        let middle: Vector = t.iter().map(|i| b.positions[*i as usize]).sum();
                        if middle.dot(at) > 0.0 { parts(t).into_iter().fold(f32::MAX, f32::min) } else { f32::MIN }
                    };
                    let under = b.surface.iter().max_by(|a, b| least(a).total_cmp(&least(b)))?;
                    let [x, y, _] = parts(under).map(|n| (n.clamp(0.0, 1.0) * 255.0) as u8);
                    let by = [x, y.min(255 - x), 255 - x - y.min(255 - x)];
                    corner(&mut mesh, at, v.normal.into(), &[0, 1, 2].map(|i| (under[i] as usize, by[i])));
                }
                mesh.indices = round.indices;
                (b, Vector::ZERO, 4.19 * n[0] * n[0] * n[0])
            }
            _ => return None,
        };
        let mass = mass.unwrap_or(volume * if front == Vector::ZERO { 1.0 } else { 0.5 });
        // As soft for its size when it is heavy or large.
        let long = n.iter().copied().fold(0.0, f32::max);
        b.material.young_modulus = mass / volume * long * 60.0 * libm::powf(50.0, stiff);
        let ties = if b.cells.is_empty() { b.edges.clone() } else { b.cell_edges() };
        let mut near = vec![Vec::new(); b.positions.len()];
        for [a, c] in ties {
            near[a as usize].push(c);
            near[c as usize].push(a);
        }
        let most = b.positions.iter().fold(Vector::ZERO, |m, p| m.max(p.abs()));
        let high = if name == "sheet" { |p: &Vector| -p.z } else { |p: &Vector| p.y };
        let (side, top) = (most.x - 1e-4, if name == "sheet" { most.z } else { most.y } - 1e-4);
        let held = |p: &Vector| match pins {
            Some("top") => high(p) > top,
            Some("bottom") => high(p) < -top,
            Some("left") => p.x < -side,
            Some("right") => p.x > side,
            Some("corners") => high(p).abs() > top && p.x.abs() > side,
            Some("edges") => high(p).abs() > top || p.x.abs() > side,
            _ => false,
        };
        b.pinned = (0..b.positions.len() as u32).filter(|i| held(&b.positions[*i as usize])).collect();
        let carries = front == Vector::ZERO || name == "sheet" && !b.pinned.is_empty();
        let collider = ColliderBuilder::ball(0.1).friction(friction);
        let builder = b
            .mass(mass)
            .particle_radius(SKIN)
            .linear_damping(if front == Vector::ZERO { 0.1 } else { 0.4 })
            .user_data(if carries { 0 } else { PARTS })
            .surface_collider(collider);
        Some(Self { builder, near, front, volume, mesh, holds })
    }

    pub fn points(&self) -> usize {
        self.near.len()
    }

    /// Where its points hold the corners of the picture, as `Figure::pose`: three times four numbers for each.
    pub fn pose(&self, points: &[Vector], at: Vector, out: &mut Vec<f32>) {
        let rest = &self.builder.positions;
        // Any two directions along the cloth.
        let along = if self.front == Vector::ZERO { Vector::X } else { Vector::X.cross(self.front) };
        for (i, near) in self.near.iter().enumerate() {
            let outer = |a: Vector, b: Vector| Matrix::from_cols(a * b.x, a * b.y, a * b.z);
            let (mut was, mut now) = (outer(self.front, self.front), Matrix::ZERO);
            for n in near.iter().map(|n| *n as usize) {
                let (from, to) = (rest[n] - rest[i], points[n] - points[i]);
                was += outer(from, from);
                now += outer(to, from);
            }
            let mut m = now * was.inverse();
            if self.front != Vector::ZERO {
                m += outer((m * Vector::X).cross(m * -along).normalize_or(self.front), self.front);
            } else {
                // So that it turns the normals rightly when it is pressed flat. Its corners are at their points.
                let [x, y, z] = [m.x_axis, m.y_axis, m.z_axis];
                let whole = [y.cross(z), z.cross(x), x.cross(y)];
                let size = (whole.iter().map(|c| c.length_squared()).sum::<f32>() / 3.0).sqrt();
                m = Matrix::from_cols(whole[0], whole[1], whole[2]) * (1.0 / size);
            }
            if !m.is_finite() {
                m = Matrix::IDENTITY;
            }
            let (by, rows) = (points[i] - at - m * rest[i], m.transpose());
            for (row, by) in [rows.x_axis, rows.y_axis, rows.z_axis].into_iter().zip(by.to_array()) {
                out.extend([row.x, row.y, row.z, by]);
            }
        }
    }
}

fn middle(points: impl Iterator<Item = Vector> + Clone) -> Vector {
    points.clone().sum::<Vector>() / points.count().max(1) as f32
}

/// The middle of all its points, and the speed of those that are free.
fn whole(s: &SoftBody) -> (Vector, Vector) {
    let free = s.particles().iter().filter(|p| !p.is_pinned());
    (middle(s.particle_positions().collect::<Vec<_>>().into_iter()), middle(free.map(|p| p.velocity())))
}

impl World {
    pub(crate) fn soft(&self, i: usize) -> Option<&SoftBody> {
        self.physics.0.soft_bodies.get(self.things[i].soft?)
    }

    /// Where the points of a soft thing are.
    pub fn points(&self, t: &Thing) -> Option<Vec<Vector>> {
        Some(self.physics.0.soft_bodies.get(t.soft?)?.particle_positions().collect())
    }

    pub(crate) fn add_soft(&mut self, game: &Game, i: usize) -> Result<(), String> {
        let t = &mut self.things[i];
        let Some(soft) = &game.kinds[t.kind].soft else { return Ok(()) };
        let physics = &mut self.physics.0;
        if physics.soft_bodies().map(|s| s.1.num_particles()).sum::<usize>() + soft.points() > MOST_POINTS {
            return Err(format!(
                "there is no room for more soft things: all together can have {MOST_POINTS} points, see `guide physics`"
            ));
        }
        let mut b = soft.builder.clone();
        let pose = t.pose();
        b.positions.iter_mut().for_each(|p| *p = pose * *p);
        let user = b.user_data | u128::from(t.id);
        b.collider_template = b.collider_template.map(|c| c.user_data(user).collision_groups(game.kinds[t.kind].layer));
        let handle = physics.insert_soft_body(b);
        // From now on it has no direction of its own.
        (t.soft, t.turn) = (Some(handle), 0.0);
        t.at = whole(&physics.soft_bodies[handle]).0.into();
        Ok(())
    }

    /// Before each physics step: what rules did to the place and the speed of soft things, wind, and water.
    pub(crate) fn push_soft(&mut self, game: &Game, shapes: &Shapes) {
        for i in self.things.awake().collect::<Vec<_>>() {
            let t = &self.things[i];
            let Some(soft) = game.kinds[t.kind].soft.as_ref().filter(|_| t.alive) else { continue };
            let Some(s) = t.soft.and_then(|s| self.physics.0.soft_bodies.get(s)) else { continue };
            let (at, vel) = whole(s);
            let (by, faster) = (Vector::from(t.at) - at, Vector::from(t.vel) - vel);
            let (many, mass) = (s.num_particles() as f32, s.mass());
            let wind = Vector::from(game.wind);
            // Light cloth never gets more than the speed of the wind in one tick, or it would begin to shake.
            let grip = (mass / (soft.volume * 4.4 * DT)).min(1.0);
            let windy = soft.front != Vector::ZERO && wind != Vector::ZERO;
            let (time, mut pushes) = (self.tick as f32 * DT, vec![Vector::ZERO; if windy { s.num_particles() } else { 0 }]);
            if windy {
                let speed = |p: &[usize; 3]| p.iter().map(|i| s.particle_velocity(*i)).sum::<Vector>() / 3.0;
                for part in s.boundary() {
                    let p = part.map(|i| i as usize);
                    let [a, b, c] = p.map(|i| s.particle_position(i));
                    // As long as the area.
                    let out = (b - a).cross(c - a) / 2.0;
                    let gust = 1.0
                        + 0.4 * libm::sinf(time * 2.3 - a.x * 0.9 - a.z * 0.7)
                        + 0.25 * libm::sinf(time * 5.1 - a.y * 1.3 - a.x * 1.7);
                    let against = wind * gust - speed(&p);
                    let area = out.length().max(1e-6);
                    let push = out * (against.dot(out) / area) + against * area * 0.3;
                    p.into_iter().for_each(|i| pushes[i] += push / 3.0);
                }
            }
            let waters = self.waters(game);
            let wet = |p: Vector| {
                let all = waters
                    .iter()
                    .filter_map(|w| Some((self.surface(game, shapes, *w, p)?, game.kinds[self.things[*w].kind].liquid)));
                all.fold((0.0, 0.0), |a, (top, heavy)| if top - p.y > a.0 { (top - p.y, heavy) } else { a })
            };
            let wets: Vec<_> = if waters.is_empty() { Vec::new() } else { s.particle_positions().map(wet).collect() };
            let Some(s) = self.things[i].soft.and_then(|s| self.physics.0.soft_bodies.get_mut(s)) else { continue };
            if by != Vector::ZERO {
                (0..s.num_particles()).for_each(|i| s.set_particle_position(i, s.particle_position(i) + by));
            }
            if faster != Vector::ZERO {
                s.apply_impulse(faster, true);
            }
            for (i, push) in pushes.into_iter().enumerate() {
                s.apply_particle_impulse(i, push * DT * grip, true);
            }
            for (i, (deep, heavy)) in wets.into_iter().enumerate().filter(|w| w.1.0 > 0.0) {
                let lift = Vector::Y * heavy * soft.volume / many * game.gravity * (deep * 10.0).min(1.0);
                s.apply_particle_impulse(i, (lift - s.particle_velocity(i) * (mass / many * 2.5)) * DT, true);
            }
        }
    }

    /// After each physics step.
    pub(crate) fn place_soft(&mut self, game: &Game) {
        // The physics engine does not know how soft things meet hills.
        let all = self.things.awake().take_while(|_| self.hills() > 0);
        for i in all.collect::<Vec<_>>() {
            let Some(s) = self.soft(i) else { continue };
            let friction = game.kinds[self.things[i].kind].friction;
            let high = |x: f32, z: f32| self.height(game, x, z);
            let under = |(n, p): (usize, &SoftBodyParticle)| {
                let (at, speed) = (p.position(), p.velocity());
                let top = high(at.x, at.z)? + SKIN;
                let slope = |x: f32, z: f32| high(at.x + x, at.z + z).map_or(0.0, |h| (h + SKIN - top) / 0.1);
                if at.y >= top || p.is_pinned() {
                    return None;
                }
                let up = Vector::new(-slope(0.1, 0.0), 1.0, -slope(0.0, 0.1)).normalize();
                let into = (-speed.dot(up)).max(0.0);
                let along = speed + up * into;
                let slower = (1.0 - into * friction / along.length().max(1e-6)).max(0.0);
                Some((n, at + up * ((top - at.y) * up.y), along * slower))
            };
            let all: Vec<_> = s.particles().iter().enumerate().filter_map(under).collect();
            let Some(s) = self.things[i].soft.and_then(|s| self.physics.0.soft_bodies.get_mut(s)) else { continue };
            for (n, at, speed) in all {
                s.set_particle_position(n, at);
                s.set_particle_velocity(n, speed);
            }
        }
        for t in self.things.awake_mut().filter(|t| t.alive) {
            if let Some(s) = t.soft.and_then(|s| self.physics.0.soft_bodies.get(s)) {
                let (at, vel) = whole(s);
                (t.at, t.vel) = (at.into(), vel.into());
            }
        }
    }

    /// What others touch of a thing, and where: its shape, or for a soft one how it is bent now.
    pub(crate) fn outside(&self, shapes: &Shapes, i: usize) -> Option<(Pose, SharedShape)> {
        let t = &self.things[i];
        if t.limp {
            return self.limbs_of(i);
        }
        if t.soft.is_none() {
            return Some((t.pose(), self.body_of(shapes, i)?.clone()));
        }
        let s = self.soft(i)?;
        let c = self.physics.0.colliders.get(s.collision_mesh()?.collider())?;
        let mut pose = *c.position();
        // A rule may have put it somewhere else.
        pose.translation += Vector::from(t.at) - whole(s).0;
        Some((pose, c.shared_shape().clone()))
    }

    /// Whether a soft thing touches another one.
    pub(crate) fn soft_meets(&self, a: (usize, &Pose, &SharedShape), b: (usize, &Pose, &SharedShape)) -> bool {
        let near = |d: f32| d <= TOUCH + 2.0 * SKIN;
        let hills = a.2.as_heightfield().or(b.2.as_heightfield()).is_some();
        if let Some(Ok(d)) = (!hills).then(|| rapier3d::parry::query::distance(a.1, &**a.2, b.1, &**b.2)) {
            return near(d.distance);
        }
        // Two soft things, or one on hills.
        let on = |i: usize, other: (usize, &Pose, &SharedShape)| {
            let touches = |p: Vector| {
                if other.2.as_heightfield().is_none() {
                    return near(other.2.distance_to_point(other.1, p, true));
                }
                // Hills only know where a ray meets them.
                let down = Ray::new(p + Vector::Y * 0.1, -Vector::Y);
                other.2.cast_ray(other.1, &down, 0.1 + TOUCH + 2.0 * SKIN, true).is_some()
            };
            self.soft(i).is_some_and(|s| s.particle_positions().any(touches))
        };
        on(a.0, b) || on(b.0, a)
    }

    /// A character that stands on something soft presses it down.
    pub(crate) fn press(&mut self, i: usize, feet: Vector, fell: f32, gravity: f32) {
        let Some(s) = self.things[i].soft.and_then(|s| self.physics.0.soft_bodies.get_mut(s)) else { return };
        let by = s.mass() * (gravity * DT * 0.5 + fell * 0.3);
        let near: Vec<(usize, f32)> = (0..s.num_particles())
            .map(|p| (p, 1.0 - (s.particle_position(p) - feet).length()))
            .filter(|p| p.1 > 0.0 && !s.particles()[p.0].is_pinned())
            .collect();
        let all: f32 = near.iter().map(|p| p.1).sum();
        for (p, part) in near {
            s.apply_particle_impulse(p, -Vector::Y * (by * part / all), true);
        }
        let vel = whole(s).1;
        self.things[i].vel = vel.into();
    }

    /// Hangs something soft on another thing, by its pins or else by the point nearest to a place.
    pub(crate) fn hang(&mut self, game: &Game, a: usize, b: usize, at: Option<[f32; 3]>) -> Result<(), String> {
        let name = |i: usize| &game.kinds[self.things[i].kind].name;
        let (Some(handle), Some(body)) = (self.things[a].soft, self.things[b].body) else {
            return Err(format!("{} cannot hang on {}: that needs a solid body", name(a), name(b)));
        };
        let wrong = format!("{} has no \"pins\", so say where it hangs: join(me, other, \"weld\", x, y, z)", name(a));
        let physics = &mut self.physics.0;
        let Some(s) = physics.soft_bodies.get_mut(handle) else { return Ok(()) };
        let far = |s: &SoftBody, p: usize, at: Vector| s.particle_position(p).distance_squared(at);
        let all: Vec<usize> = match at {
            Some(at) => (0..s.num_particles())
                .min_by(|p, q| far(s, *p, at.into()).total_cmp(&far(s, *q, at.into())))
                .into_iter()
                .collect(),
            // Also those that hang on something already, which then hang on this.
            None => {
                let tied = |p: usize| s.particle_attachments().iter().any(|a| a.particle as usize == p);
                (0..s.num_particles()).filter(|p| s.particles()[*p].is_pinned() || tied(*p)).collect()
            }
        };
        if all.is_empty() {
            return Err(wrong);
        }
        for p in all {
            s.set_particle_pinned(p, false);
            // A rule may do this in every tick, and it hangs where it was tied first.
            if s.particle_attachments().iter().any(|a| a.particle as usize == p && a.body == body) {
                continue;
            }
            s.detach_particle(p);
            s.attach_particle(p, body, &physics.bodies);
        }
        s.wake_up();
        Ok(())
    }

    /// Takes something soft off everything that holds it.
    /// How many points of it hang on other things.
    pub fn tied(&self, t: &Thing) -> usize {
        t.soft.and_then(|s| self.physics.0.soft_bodies.get(s)).map_or(0, |s| s.particle_attachments().len())
    }

    pub(crate) fn let_go(&mut self, i: usize) {
        let Some(s) = self.things[i].soft.and_then(|s| self.physics.0.soft_bodies.get_mut(s)) else { return };
        for p in 0..s.num_particles() {
            s.detach_particle(p);
            if s.particles()[p].is_pinned() {
                s.set_particle_pinned(p, false);
            }
        }
        s.wake_up();
    }
}
