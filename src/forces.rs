//! What holds things together and moves them besides falling: joints and motors, wheels, water, blasts, and things that break.

use crate::mesh;
use crate::sim::{DT, Shapes, TOUCH, Thing, World};
use crate::world::{Body, Game, Value};
use rapier3d::control::{DynamicRayCastVehicleController, Wheel, WheelTuning};
use rapier3d::math::{Pose, Rotation, Vector};
use rapier3d::parry::query::distance;
use rapier3d::prelude::*;

/// Joints in a world, and things that one breaks into.
const MOST_JOINTS: usize = 5000;
const MOST_CHIPS: usize = 200;
/// How far a wheel moves up and down.
const TRAVEL: f32 = 0.3;
/// Ticks without pull while a car shifts.
const SHIFTS: u8 = 12;

/// A thing with wheels, and the things that are drawn for these.
#[derive(Clone, Debug)]
pub struct Car {
    id: u32,
    wheels: Vec<u32>,
    drive: DynamicRayCastVehicleController,
    /// The gear it is in, -1 for backward and 0 for a car without gears, and the one that a rule holds it in, 0 when it shifts by itself.
    gear: i8,
    held: i8,
    shifts: u8,
}

/// How hard an engine pulls at a part of its highest turns: best a little above the middle, and not at all above its limit.
fn torque(turns: f32) -> f32 {
    (1.0 - 1.1 * (turns - 0.6) * (turns - 0.6)).max(0.0) * ((1.0 - turns) * 25.0).clamp(0.0, 1.0)
}

/// What a rule can read of a car: its speed ahead, its gear, how fast the engine turns (1 is the most), and how fast
/// its back slides to the side.
pub struct Engine {
    pub speed: f32,
    pub gear: i8,
    pub turns: f32,
    pub slides: f32,
}

/// How to write each joint, for messages.
const JOINTS: &str = "\"weld\", \"ball\", \"ball 40\" or \"hinge y -90 90\" (degrees), \"hinge y\", \"slide x\", \"slide x 0 4\", \"rope 3\" or \"spring 3\", \"hinge y 0 90 soft 3\" for soft ends, and \"weld break 50\" for one that breaks";
/// How soon soft ends stop swinging. At 1 they would not swing back.
const SOFT: f32 = 0.3;
/// How the library knows a ball that leans only so far.
const LEAN: JointAxesMask = JointAxesMask::ANG_X.union(JointAxesMask::ANG_Z);

/// Things that flow, the boxes around them, and the speeds of what is in them.
pub(crate) type Flows = Vec<(usize, Aabb, Vector)>;

/// How much faster a flow makes something in a tick, until that goes along with it. Strong enough to lift it, and to drag it
/// over a floor.
pub(crate) fn along(speed: Vector, flow: Vector, gravity: f32) -> Vector {
    if flow.length() < 0.01 {
        return Vector::ZERO;
    }
    let way = flow.normalize();
    way * (flow.length() - speed.dot(way)).clamp(0.0, (gravity * 2.0 + 10.0) * DT)
}

impl Car {
    /// Shifts if it is time for that, and says how hard it pulls now: 1 is the most in the first gear.
    fn shift(&mut self, gears: &[f32], speed: f32, gas: f32) -> f32 {
        let (fast, now) = (speed.abs(), self.gear.max(1) as usize);
        let top = |gear: usize| gears[gear.clamp(1, gears.len()) - 1];
        let next = if gas < 0.0 {
            -1
        } else if self.held > 0 {
            self.held
        } else if gas > 0.0 && self.gear < 0 {
            1
        } else if fast > 0.92 * top(now) && now < gears.len() {
            self.gear + 1
        } else if now > 1 && fast < 0.6 * top(now - 1) {
            self.gear - 1
        } else {
            self.gear
        };
        // Starting off needs no time for that.
        self.shifts = if next != self.gear && fast > 1.0 { SHIFTS } else { self.shifts.saturating_sub(1) };
        self.gear = next;
        let top = top(next.max(1) as usize);
        if self.shifts > 0 { 0.0 } else { torque(fast / top) * gears[0] / top }
    }
}

/// How much a joint has to move. The library forgets how much heavier something is to turn at the end of an arm, so this works it out.
fn heavy(bodies: &RigidBodySet, joint: &ImpulseJoint, turns: bool, way: Option<Vector>) -> f32 {
    let light = [(joint.body1(), joint.data.local_frame1), (joint.body2(), joint.data.local_frame2)].map(|(b, frame)| {
        let Some(b) = bodies.get(b).filter(|b| b.is_dynamic()) else { return 0.0 };
        let (place, mass) = (b.position() * frame, b.mass());
        let way = way.unwrap_or(place.rotation * Vector::X);
        let own = way.dot(b.mass_properties().effective_world_inv_inertia * way).max(1e-9).recip();
        let arm = way.cross(b.center_of_mass() - place.translation).length_squared();
        if turns {
            return (own + mass * arm).recip();
        }
        // A rope can pull at the end of something long, which also turns then.
        let rope = joint.data.coupled_axes == JointAxesMask::LIN_AXES;
        let turned = if rope { (place.translation - b.center_of_mass()).cross(way) } else { Vector::ZERO };
        mass.max(1e-9).recip() + turned.dot(b.mass_properties().effective_world_inv_inertia * turned)
    });
    (light[0] + light[1]).max(1e-9).recip()
}

impl World {
    /// Puts wheels under a new thing.
    pub fn add_wheels(&mut self, game: &Game, shapes: &Shapes, i: usize) -> Result<(), String> {
        let t = &self.things[i];
        let (Some(w), Some(body), at, turn, id) = (&game.kinds[t.kind].wheels, t.body, t.at, t.turn, t.id) else { return Ok(()) };
        let mut drive = DynamicRayCastVehicleController::new(body);
        drive.index_forward_axis = 2;
        // Per kilogram, as the vehicle code multiplies by the weight. It settles where the wheels were put.
        let low = TRAVEL * 0.4;
        let stiff = game.pull(t.kind).max(1.0) / w.places.len() as f32 / low;
        let mut wheels = Vec::new();
        for place in w.places.iter().map(|p| Vector::from(*p)) {
            let [hard, damped] = w.springs[usize::from(place.z != w.places[0][2])];
            let (stiff, low) = (stiff * hard, low / hard);
            let tuning = WheelTuning {
                suspension_stiffness: stiff,
                suspension_compression: stiff.sqrt() * 0.6 * damped,
                suspension_damping: stiff.sqrt() * 0.9 * damped,
                max_suspension_travel: TRAVEL,
                side_friction_stiffness: 1.0,
                friction_slip: 1.6 * w.grip,
                max_suspension_force: f32::MAX,
            };
            let top = place + Vector::Y * (TRAVEL - low);
            drive.add_wheel(top, -Vector::Y, -Vector::X, TRAVEL, w.radius, &tuning);
            let world = Pose::from_parts(at.into(), Rotation::from_rotation_y(turn.to_radians())) * place;
            let fields = game.kinds[w.kind].fields.iter().map(|f| f.1.clone()).collect();
            let new = self.add(game, shapes, w.kind, world.into(), turn, fields)?;
            wheels.push(self.things[new].id);
        }
        let car = Car { id, wheels, drive, gear: i8::from(!w.gears.is_empty()), held: 0, shifts: 0 };
        // A sleeping car would not feel its wheels.
        if let Some(b) = self.physics.0.bodies.get_mut(body) {
            b.activation_mut().normalized_linear_threshold = -1.0;
            b.set_angular_damping(1.0);
        }
        self.cars.push(car);
        // So that they stand upright from the start.
        self.place_wheels();
        Ok(())
    }

    /// The wheels go with the thing.
    pub fn remove_wheels(&mut self, id: u32) {
        let Some(n) = self.cars.iter().position(|c| c.id == id) else { return };
        for wheel in self.cars.remove(n).wheels {
            if let Some(i) = self.find(wheel) {
                self.remove(i);
            }
        }
    }

    /// Before each physics step: wheels push, and water lifts.
    pub fn push(&mut self, game: &Game, shapes: &Shapes) {
        let mut cars = std::mem::take(&mut self.cars);
        for car in &mut cars {
            let Some(i) = self.find(car.id) else { continue };
            let on = game.kinds[self.things[i].kind].wheels.as_ref().map_or(&[][..], |w| &w.on);
            // What each wheel stood on in the tick before.
            let ground = |wheel: &Wheel| {
                let under = self.physics.0.colliders.get(wheel.raycast_info().ground_object.filter(|_| !on.is_empty())?)?;
                let kind = self.things[self.find(under.user_data as u32)?].kind;
                on.iter().find(|o| o.0 == kind).map(|o| o.1)
            };
            let grounds: Vec<f32> = car.drive.wheels().iter().map(|w| ground(w).unwrap_or(1.0)).collect();
            let t = &mut self.things[i];
            let (Some(w), Some(body)) = (&game.kinds[t.kind].wheels, t.body) else { continue };
            let (kind, gravity) = (t.kind, game.pull(t.kind));
            let [gas, steer, hand] = t.drive.take().unwrap_or([0.0; 3]);
            let p = &mut self.physics.0;
            let b = &p.bodies[body];
            let (speed, mass) = ((*b.rotation() * Vector::Z).dot(b.linvel()), b.mass());
            let against = gas * speed < 0.0 && speed.abs() > 0.5;
            let pull = if against {
                0.0
            } else if w.gears.is_empty() {
                gas * w.pull * (1.0 - (speed / w.speed).abs()).max(0.0)
            } else {
                gas * w.pull * car.shift(&w.gears, speed, gas)
            };
            // Without the pedal it rolls out, and then stands still, on a slope too.
            let brake = gravity.max(1.0) * if against || gas == 0.0 && speed.abs() < 1.0 { 0.9 } else { 0.25 };
            let brake = if car.shifts > 0 && !against { 0.0 } else { brake };
            // At a high speed the same turn would throw it over.
            let most = 0.6 / (1.0 + speed.abs() / 14.0);
            let (many, driven) = (w.places.len() as f32, w.ways.iter().filter(|w| w.0).count() as f32);
            for (n, wheel) in car.drive.wheels_mut().iter_mut().enumerate() {
                let (pulls, turns) = w.ways[n];
                wheel.engine_force = if pulls { pull * mass / driven } else { 0.0 };
                wheel.friction_slip = 1.6 * w.grip * grounds[n];
                // The library takes the turning weight of the body twice here (`iaj.gdot(iaj)`), so small and light ones would slide
                // like on ice. This takes one of them back.
                let (middle, hit) = (b.center_of_mass(), wheel.raycast_info());
                let arm = (hit.contact_point_ws - middle).cross(wheel.axle());
                let heavy = b.mass_properties().effective_world_inv_inertia * arm;
                let light = b.mass_properties().local_mprops.inv_mass;
                let wrong = (light + heavy.length_squared()) / (light + arm.dot(heavy)).max(1e-9);
                wheel.side_friction_stiffness = if hit.is_in_contact { wrong.clamp(1.0, 50.0) } else { 1.0 };
                wheel.brake = if pull == 0.0 { brake * mass * DT / many } else { 0.0 };
                // The hand brake holds all wheels but the front ones, and what is held slides easily.
                if hand > 0.0 && w.places[n][2] != w.places[0][2] {
                    (wheel.engine_force, wheel.brake) = (0.0, wheel.brake.max(hand * gravity.max(1.0) * mass * DT / many));
                    wheel.friction_slip *= 1.0 - 0.75 * hand;
                }
                if turns != 0.0 {
                    wheel.steering += (steer * most * turns - wheel.steering).clamp(-0.06, 0.06);
                }
            }
            let own = QueryFilter::default().exclude_rigid_body(body).exclude_sensors().groups(game.kinds[kind].layer);
            let (ask, bodies) = (p.narrow_phase.query_dispatcher(), &mut p.bodies);
            car.drive.update_vehicle(DT, p.broad_phase.as_query_pipeline_mut(ask, bodies, &mut p.colliders, own));
            let on_ground = car.drive.wheels().iter().filter(|w| w.raycast_info().is_in_contact).count();
            if w.places[0][0] == 0.0 {
                // Who rides it keeps it upright and leans into bends, and turns it as its front wheel says, as far as the tires hold.
                // Left to its two wheels alone, one as short as a motorbike would spin.
                let b = &mut p.bodies[body];
                let [side, up, ahead] = [Vector::X, Vector::Y, Vector::Z].map(|way| *b.rotation() * way);
                let ends = w.places.iter().map(|p| p[2]);
                let long = ends.clone().fold(f32::MIN, f32::max) - ends.fold(f32::MAX, f32::min);
                let holds = 1.2 * w.grip * gravity / speed.abs().max(1.0);
                let bend = car.drive.wheels()[0].steering - car.drive.wheels()[w.places.len() - 1].steering;
                let turns = (speed * bend / long.max(0.1)).clamp(-holds, holds);
                let lean = (speed * turns / gravity.max(1.0)).clamp(-0.5, 0.5);
                let mut turn = ahead * (-10.0 * (lean + side.y) - b.angvel().dot(ahead));
                if on_ground > 0 {
                    turn += up * (turns - b.angvel().dot(up));
                }
                b.set_angvel(b.angvel() + turn, true);
            }
            // Parked: brakes only see the speed that gravity already gave it, so a car would creep down every slope.
            if gas == 0.0 && speed.abs() < 0.5 && on_ground > 1 {
                let b = &mut p.bodies[body];
                let ahead = *b.rotation() * Vector::Z;
                b.apply_impulse(ahead * (gravity * ahead.y * DT - ahead.dot(b.linvel())) * b.mass(), true);
            }
        }
        cars.retain(|c| self.find(c.id).is_some());
        self.cars = cars;
        self.float(game, shapes);
        if game.kinds.iter().any(|k| k.soft.is_some()) {
            self.push_soft(game, shapes);
        }
    }

    /// Holds a car in a gear, or with 0 lets it shift by itself again.
    pub fn gear(&mut self, i: usize, gear: i8) {
        let id = self.things[i].id;
        if let Some(car) = self.cars.iter_mut().find(|c| c.id == id) {
            car.held = gear;
        }
    }

    pub fn engine(&self, game: &Game, i: usize) -> Option<Engine> {
        let t = &self.things[i];
        let (w, car) = (game.kinds[t.kind].wheels.as_ref()?, self.cars.iter().find(|c| c.id == t.id)?);
        let b = self.physics.0.bodies.get(t.body?)?;
        // The rules may have changed its speed in this tick.
        let moved = Vector::from(t.vel) - b.linvel();
        let speed = (*b.rotation() * Vector::Z).dot(t.vel.into());
        // The front ones steer, so they always go a little to the side.
        let behind = car.drive.wheels().iter().zip(&w.places).filter(|(_, p)| p[2] != w.places[0][2]).map(|(w, _)| w);
        let stands = behind.filter(|w| w.raycast_info().is_in_contact);
        let slides = stands.map(|w| (b.velocity_at_point(w.raycast_info().contact_point_ws) + moved).dot(w.axle()).abs());
        let top = w.gears.get(car.gear.max(1) as usize - 1).copied().unwrap_or(w.speed);
        let gear = if car.gear != 0 {
            car.gear
        } else if speed < -0.5 {
            -1
        } else {
            1
        };
        Some(Engine { speed, gear, turns: (speed.abs() / top).min(1.0), slides: slides.fold(0.0, f32::max) })
    }

    /// For the hash of the world: what cars with gears do.
    pub(crate) fn gears(&self) -> impl Iterator<Item = [u8; 3]> {
        self.cars.iter().filter(|c| c.gear != 0).map(|c| [c.gear as u8, c.held as u8, c.shifts])
    }

    /// After each physics step: where the wheels are now.
    pub fn place_wheels(&mut self) {
        for car in std::mem::take(&mut self.cars) {
            if let Some(b) = self.physics.0.bodies.get(car.drive.chassis) {
                let pose = *b.position();
                for (wheel, id) in car.drive.wheels().iter().zip(&car.wheels) {
                    let Some(i) = self.find(*id) else { continue };
                    let down = wheel.chassis_connection_point_cs - Vector::Y * wheel.raycast_info().suspension_length;
                    // The cylinder that a wheel is lies on its side.
                    let turned = Rotation::from_rotation_y(wheel.steering)
                        * Rotation::from_rotation_x(wheel.rotation)
                        * Rotation::from_rotation_z(std::f32::consts::FRAC_PI_2);
                    let t = &mut self.things[i];
                    (t.at, t.rot) = ((pose * down).into(), Some((pose.rotation * turned).to_array()));
                }
            }
            self.cars.push(car);
        }
    }

    /// The top of the water over or under a place, if that is in water.
    pub(crate) fn surface(&self, game: &Game, shapes: &Shapes, water: usize, at: Vector) -> Option<f32> {
        let t = &self.things[water];
        if let Some(land) = &game.kinds[t.kind].river {
            let p = t.pose().inverse_transform_point(at);
            return land.water(p.x, p.z).map(|top| top + t.at[1]);
        }
        let area = shapes[t.kind].as_ref()?.compute_local_aabb();
        let p = t.pose().inverse_transform_point(at);
        let beside = p.x < area.mins.x || p.x > area.maxs.x || p.z < area.mins.z || p.z > area.maxs.z;
        // A flat lake has water all the way down.
        let flat = game.kinds[t.kind].shape.as_ref().is_some_and(|s| s.starts_with("plane"));
        (!beside && (flat || p.y > area.mins.y)).then_some(t.at[1] + area.maxs.y)
    }

    pub(crate) fn waters(&self, game: &Game) -> Vec<usize> {
        let wet = |k: usize| game.kinds[k].liquid > 0.0;
        if !(0..game.kinds.len()).any(wet) {
            return Vec::new();
        }
        (self.things.awake()).filter(|i| self.things[*i].alive && wet(self.things[*i].kind)).collect()
    }

    /// How deep the middle of a thing is under water. 0: it is not.
    pub fn depth(&self, game: &Game, shapes: &Shapes, i: usize) -> f32 {
        let at = self.things[i].at;
        let all = self.waters(game).into_iter().filter_map(|w| self.surface(game, shapes, w, at.into()));
        all.map(|top| top - at[1]).fold(0.0, f32::max)
    }

    /// How much of something is under water whose middle is here and that goes `high` up and down from it, and which water that is.
    fn wet(&self, game: &Game, shapes: &Shapes, waters: &[usize], at: Vector, high: f32) -> Option<(f32, usize)> {
        let all = waters.iter().filter_map(|w| {
            let top = self.surface(game, shapes, *w, Vector::new(at.x, at.y - high, at.z))?;
            Some((((top - at.y + high) / (2.0 * high)).clamp(0.0, 1.0), *w))
        });
        all.reduce(|a, b| if b.0 > a.0 { b } else { a }).filter(|w| w.0 > 0.0)
    }

    /// Lifts what is in water, at four points, so that a raft lies flat.
    fn float(&mut self, game: &Game, shapes: &Shapes) {
        let waters = self.waters(game);
        for i in self.things.awake().take_while(|_| !waters.is_empty()).collect::<Vec<_>>() {
            let t = &self.things[i];
            if !t.alive || t.held() || game.kinds[t.kind].body != Body::Dynamic {
                continue;
            }
            let (Some(shape), Some(body), pose) = (t.solid(shapes), t.body, t.pose()) else { continue };
            let (local, high) = (shape.compute_local_aabb(), shape.compute_aabb(&pose).half_extents().y.max(1e-3));
            let (middle, half) = (local.center(), local.half_extents());
            // Working out how much room it takes is slow, so only for what is in water.
            let mut volume = None;
            for (x, z) in [(-0.6, -0.6), (0.6, -0.6), (-0.6, 0.6), (0.6, 0.6)] {
                let at = pose * (middle + Vector::new(half.x * x, 0.0, half.z * z));
                let Some((under, water)) = self.wet(game, shapes, &waters, at, high) else { continue };
                let heavy = game.kinds[self.things[water].kind].liquid;
                let volume = *volume.get_or_insert_with(|| shape.mass_properties(1.0).mass());
                let Some(b) = self.physics.0.bodies.get_mut(body) else { continue };
                let slower = b.velocity_at_point(at) * b.mass() * 2.5;
                let lift = Vector::Y * heavy * volume * game.gravity;
                b.apply_impulse_at_point((lift - slower) * under * DT / 4.0, at, true);
            }
        }
        // Each part of a limp figure by itself. They are as heavy as most things, and go along with a river.
        let parts = self.limps.iter().filter(|_| !waters.is_empty()).flat_map(|l| l.bodies.clone());
        for part in parts.collect::<Vec<_>>() {
            let p = &self.physics.0;
            let Some((b, c)) = p.bodies.get(part).and_then(|b| Some((b, p.colliders.get(*b.colliders().first()?)?))) else {
                continue;
            };
            let (at, high) = (b.center_of_mass(), c.compute_aabb().half_extents().y.max(1e-3));
            let Some((under, water)) = self.wet(game, shapes, &waters, at, high) else { continue };
            let (k, turn) = (&game.kinds[self.things[water].kind], self.things[water].pose().rotation);
            let slower = (b.linvel() - turn * Vector::from(k.flow)) * 2.5;
            let push = (Vector::Y * k.liquid * game.gravity - slower) * under * b.mass() * DT;
            self.physics.0.bodies[part].apply_impulse(push, true);
        }
    }

    /// What flows now, the fastest first: which thing, the box around it, and how fast it carries what is in it.
    pub(crate) fn flows(&self, game: &Game, shapes: &Shapes) -> Flows {
        let flows = |k: usize| game.kinds[k].flow != [0.0; 3];
        if !(0..game.kinds.len()).any(flows) {
            return Vec::new();
        }
        let all = self.things.awake().map(|i| (i, &self.things[i])).filter(|(_, t)| t.alive && flows(t.kind));
        let all = all.filter_map(|(i, t)| {
            let (pose, way) = (t.pose(), Vector::from(game.kinds[t.kind].flow));
            Some((i, shapes[t.kind].as_ref()?.compute_aabb(&pose).loosened(TOUCH), pose.rotation * way))
        });
        let mut all: Flows = all.collect();
        all.sort_by(|a, b| b.2.length_squared().total_cmp(&a.2.length_squared()));
        all
    }

    /// The fastest flow that a thing is in, or no speed.
    pub(crate) fn flow(&self, game: &Game, shapes: &Shapes, flows: &Flows, i: usize) -> Vector {
        let Some((pose, shape)) = (!flows.is_empty()).then(|| self.outside(shapes, i)).flatten() else { return Vector::ZERO };
        let area = shape.compute_aabb(&pose);
        let inside = |(n, near, _): &&(usize, Aabb, Vector)| {
            let t = &self.things[*n];
            if game.kinds[t.kind].liquid > 0.0 {
                return self.surface(game, shapes, *n, pose.translation).is_some_and(|top| top > area.mins.y);
            }
            let apart = |other: &SharedShape| distance(&pose, &*shape.0, &t.pose(), &*other.0).is_ok_and(|d| d.distance <= TOUCH);
            near.intersects(&area) && t.solid(shapes).is_some_and(apart)
        };
        flows.iter().find(inside).map_or(Vector::ZERO, |f| f.2)
    }

    /// Ties `a` to `b`, at a place or else where `a` is.
    pub fn join(&mut self, game: &Game, a: usize, b: usize, how: &str, at: Option<[f32; 3]>) -> Result<(), String> {
        // Either of the two can be the soft one.
        for (a, b) in [(a, b), (b, a)] {
            if self.things[a].soft.is_some() {
                if how.trim() != "weld" {
                    return Err("something soft can only be joined with \"weld\"".into());
                }
                return self.hang(game, a, b, at);
            }
        }
        let [ta, tb] = [a, b].map(|i| &self.things[i]);
        let name = |i: usize| &game.kinds[self.things[i].kind].name;
        let dynamic = |i: usize| game.kinds[self.things[i].kind].body == Body::Dynamic;
        let (Some(body), Some(to)) = (ta.body, tb.body) else {
            return Err(format!("{} and {} cannot be joined: both need a solid body", name(a), name(b)));
        };
        if a == b || !(dynamic(a) || dynamic(b)) {
            return Err(format!("joining {} and {} does nothing: one of them must be \"dynamic\"", name(a), name(b)));
        }
        if self.physics.0.impulse_joints.len() >= MOST_JOINTS {
            return Err(format!("there are already {MOST_JOINTS} joints: join things once, in their start rule"));
        }
        let wrong = || format!("\"{how}\" is no joint: write {JOINTS}");
        let (joint, holds) = how.split_once("break").map_or((how, None), |(joint, n)| (joint, Some(n.trim().parse::<f32>())));
        let holds = holds.map(|n| n.ok().filter(|n| (0.001..=1e6).contains(n)).ok_or_else(wrong)).transpose()?;
        let (joint, soft) = joint.split_once("soft").map_or((joint, None), |(joint, n)| (joint, Some(n.trim().parse::<f32>())));
        let soft = soft.map(|n| n.ok().filter(|n| (0.1..=30.0).contains(n)).ok_or_else(wrong)).transpose()?;
        let words: Vec<&str> = joint.split_whitespace().collect();
        let numbers: Option<Vec<f32>> =
            words.iter().skip(1).filter(|w| !["x", "y", "z"].contains(w)).map(|w| w.parse().ok()).collect();
        let numbers = numbers.filter(|n| n.iter().all(|n| n.abs() <= 1000.0)).ok_or_else(wrong)?;
        let axis = match words.get(1) {
            Some(&"x") => Some(Rotation::IDENTITY),
            Some(&"y") => Some(Rotation::from_rotation_z(std::f32::consts::FRAC_PI_2)),
            Some(&"z") => Some(Rotation::from_rotation_y(-std::f32::consts::FRAC_PI_2)),
            _ => None,
        };
        let place = at.unwrap_or(ta.at);
        // The same place, seen from each of the two.
        let seen = |turn: Rotation| {
            let world = Pose::from_parts(place.into(), turn);
            move |joint: GenericJointBuilder| {
                joint.local_frame1(tb.pose().inverse() * world).local_frame2(ta.pose().inverse() * world).contacts_enabled(false)
            }
        };
        let limited = |joint: GenericJointBuilder, axis: JointAxis, part: f32| match numbers[..] {
            [] => Some(joint),
            [from, to] if from <= to => Some(joint.limits(axis, [from * part, to * part])),
            _ => None,
        };
        let between = tb.pose().inverse_transform_point(at.unwrap_or(tb.at).into());
        let mut joint: GenericJoint = match (words.first().copied().unwrap_or(""), axis, &numbers[..]) {
            ("weld", None, []) => seen(Rotation::IDENTITY)(GenericJointBuilder::new(JointAxesMask::LOCKED_FIXED_AXES)).build(),
            ("ball", None, []) => {
                seen(Rotation::IDENTITY)(GenericJointBuilder::new(JointAxesMask::LOCKED_SPHERICAL_AXES)).build()
            }
            // It may turn around the axis that points up, and lean so far to all sides.
            ("ball", None, [most]) if (1.0..=170.0).contains(most) => {
                let joint = seen(Rotation::IDENTITY)(GenericJointBuilder::new(JointAxesMask::LOCKED_SPHERICAL_AXES));
                joint.coupled_axes(LEAN).limits(JointAxis::AngX, [-1.0, most.to_radians()]).build()
            }
            ("hinge", Some(axis), _) => {
                let joint = seen(axis)(GenericJointBuilder::new(JointAxesMask::LOCKED_REVOLUTE_AXES));
                limited(joint, JointAxis::AngX, 1_f32.to_radians()).ok_or_else(wrong)?.build()
            }
            ("slide", Some(axis), _) => {
                let joint = seen(axis)(GenericJointBuilder::new(JointAxesMask::LOCKED_PRISMATIC_AXES));
                limited(joint, JointAxis::LinX, 1.0).ok_or_else(wrong)?.build()
            }
            ("rope", None, [long]) if *long > 0.0 => RopeJointBuilder::new(*long).local_anchor1(between).build().into(),
            ("spring", None, [long]) if *long >= 0.0 => {
                let mass =
                    |h: RigidBodyHandle| self.physics.0.bodies.get(h).filter(|b| b.is_dynamic()).map_or(f32::MAX, |b| b.mass());
                let light = mass(body).min(mass(to));
                SpringJointBuilder::new(*long, light * 60.0, light * 3.0).local_anchor1(between).build().into()
            }
            _ => return Err(wrong()),
        };
        joint.user_data = holds.map_or(0, |n| n.to_bits().into());
        if let Some(swings) = soft {
            if words[0] == "spring" || numbers.is_empty() {
                return Err(wrong());
            }
            // The library can only make all of a joint soft, and not its ends. So it does not hear of these, and `soften` does the work.
            joint.limit_axes = JointAxesMask::empty();
            joint.user_data |= u128::from(swings.to_bits()) << 64;
        }
        self.physics.0.insert_impulse_joint(to, body, joint);
        Ok(())
    }

    /// Pushes back what is past the soft ends of its joint, as a spring that swings so many times a second would. Tells for which
    /// joint that was, in the direction with which number, and how hard.
    fn soften(&mut self) -> Vec<(usize, usize, f32)> {
        let mut out = Vec::new();
        let PhysicsWorld { bodies, impulse_joints, .. } = &mut self.physics.0;
        for (n, (_, j)) in impulse_joints.iter().enumerate().filter(|j| j.1.1.data.user_data >> 64 != 0) {
            let (Some(a), Some(b)) = (bodies.get(j.body1()), bodies.get(j.body2())) else { continue };
            if a.is_sleeping() && b.is_sleeping() {
                continue;
            }
            let (one, two) = (a.position() * j.data.local_frame1, b.position() * j.data.local_frame2);
            let now = one.inverse() * two;
            let limits = &j.data.limits;
            let rope = j.data.coupled_axes == JointAxesMask::LIN_AXES;
            let slides = rope || j.data.locked_axes == JointAxesMask::LOCKED_PRISMATIC_AXES;
            // Along or around what, and how far past the end.
            let past = |at: f32, [from, to]: [f32; 2]| at - at.clamp(from, to);
            let (way, past) = if rope {
                let long = now.translation.length();
                (one.rotation * now.translation / long.max(1e-6), (long - limits[0].max).max(0.0))
            } else if slides {
                (one.rotation * Vector::X, past(now.translation.x, [limits[0].min, limits[0].max]))
            } else if j.data.coupled_axes == LEAN {
                let up = now.rotation * Vector::Y;
                let Some(way) = Vector::Y.cross(up).try_normalize() else { continue };
                (one.rotation * way, (libm::acosf(up.y.clamp(-1.0, 1.0)) - limits[3].max).max(0.0))
            } else {
                // Counted from the middle between both ends, so that it goes back the way it came.
                let (middle, half) = ((limits[3].min + limits[3].max) / 2.0, (limits[3].max - limits[3].min) / 2.0);
                let full = std::f32::consts::TAU;
                let at = 2.0 * libm::atan2f(now.rotation.x, now.rotation.w) - middle;
                let at = (at + full * 1.5).rem_euclid(full) - full / 2.0;
                (one.rotation * Vector::X, if half < full / 2.0 { past(at, [-half, half]) } else { 0.0 })
            };
            if past == 0.0 {
                continue;
            }
            let fast = if slides {
                b.velocity_at_point(two.translation) - a.velocity_at_point(one.translation)
            } else {
                b.angvel() - a.angvel()
            };
            // Worked out for the end of the tick, or a strong one would throw it further each time.
            let swings = f32::from_bits((j.data.user_data >> 64) as u32) * std::f32::consts::TAU * DT;
            let back = (swings * swings * past / DT + (swings * swings + 2.0 * SOFT * swings) * fast.dot(way))
                / (1.0 + 2.0 * SOFT * swings + swings * swings);
            let back = back * heavy(bodies, j, !slides, Some(way));
            out.push((n, if slides { 0 } else { 3 }, back));
            let push = way * back;
            let at = [if rope { one.translation } else { two.translation }, two.translation];
            for (h, at, push) in [(j.body1(), at[0], push), (j.body2(), at[1], -push)] {
                match bodies.get_mut(h) {
                    Some(b) if slides => b.apply_impulse_at_point(push, at, true),
                    Some(b) => b.apply_torque_impulse(push, true),
                    None => {}
                }
            }
        }
        out
    }

    /// One step of the physics engine. Joints that were pulled too hard in it break, and both things hear of that.
    pub fn step(&mut self) {
        let soft = self.soften();
        let p = &mut self.physics.0;
        if p.impulse_joints.iter().all(|j| j.1.data.user_data as u32 == 0) {
            return p.step();
        }
        // The engine takes a step in parts, and only tells what joints did in the last one, which misses most blows. So each part is a step here.
        let parts = p.integration_parameters.num_solver_iterations;
        let moving = p.bodies.iter().filter(|b| b.1.is_kinematic() && b.1.position() != b.1.next_position());
        let moving: Vec<_> = moving.map(|(h, b)| (h, *b.position(), *b.next_position())).collect();
        (p.integration_parameters.dt, p.integration_parameters.num_solver_iterations) = (DT / parts as f32, 1);
        let mut felt = vec![[0.0; 6]; p.impulse_joints.len()];
        // What the soft ends did, the library does not know.
        soft.into_iter().for_each(|(joint, way, much)| felt[joint][way] = much);
        for n in 1..=parts {
            for (h, from, to) in &moving {
                p.bodies[*h].set_next_kinematic_position(from.lerp(to, n as f32 / parts as f32));
            }
            p.step();
            for (felt, (_, j)) in felt.iter_mut().zip(p.impulse_joints.iter()) {
                for (n, felt) in felt.iter_mut().enumerate() {
                    // It holds, stops at a limit, or pulls like a spring. A twist counts too, but not that of a motor.
                    *felt += j.impulses[n] + j.data.limits[n].impulse + if n < 3 { j.data.motors[n].impulse } else { 0.0 };
                }
            }
        }
        (p.integration_parameters.dt, p.integration_parameters.num_solver_iterations) = (DT, parts);
        let mut all = Vec::new();
        for ((h, j), felt) in p.impulse_joints.iter_mut().zip(felt).filter(|j| j.0.1.data.user_data as u32 > 0) {
            let holds = j.data.user_data as u32;
            let strain = felt.iter().map(|n| n * n).sum::<f32>().sqrt() / DT / f32::from_bits(holds);
            // Beside the force that breaks it, for `held_by`.
            j.data.user_data = j.data.user_data >> 64 << 64 | u128::from(holds) | u128::from(strain.to_bits()) << 32;
            if strain > 1.0 {
                all.push((h, [j.body1(), j.body2()]));
            }
        }
        for (h, pair) in all {
            p.impulse_joints.remove(h, true);
            let id = |b| Some(p.colliders.get(*p.bodies.get(b)?.colliders().first()?)?.user_data as u32);
            if let [Some(a), Some(b)] = pair.map(id) {
                self.told.extend([(a, b), (b, a)].map(|(a, b)| (a, "break".into(), Some(Value::Thing(Some(b))))));
            }
        }
    }

    /// What a thing was joined to first, and how that joint is now: the degrees that a hinge has turned or a ball leans, or else how
    /// far a slide, a rope or a spring has gone. Last how close it is to breaking, which is at 1.
    pub fn held_by(&self, i: usize) -> Option<(usize, f32, f32)> {
        let (p, body) = (&self.physics.0, self.things[i].body?);
        let of = |j: &ImpulseJoint| {
            let (a, b) = (p.bodies.get(j.body1())?, p.bodies.get(j.body2())?);
            let other = self.find(p.colliders.get(*a.colliders().first()?)?.user_data as u32)?;
            let (joint, pose) = (&j.data, a.position() * j.data.local_frame1);
            let now = pose.inverse() * (*b.position() * joint.local_frame2);
            let at = match joint.locked_axes {
                JointAxesMask::LOCKED_REVOLUTE_AXES => {
                    let half = libm::atan2f(now.rotation.x, now.rotation.w).to_degrees();
                    (2.0 * half + 540.0).rem_euclid(360.0) - 180.0
                }
                JointAxesMask::LOCKED_SPHERICAL_AXES => libm::acosf((now.rotation * Vector::Y).y.clamp(-1.0, 1.0)).to_degrees(),
                JointAxesMask::LOCKED_PRISMATIC_AXES => now.translation.x,
                _ => now.translation.length(),
            };
            Some((other, at, f32::from_bits((joint.user_data >> 32) as u32)))
        };
        // In the order in which they were made.
        p.impulse_joints.iter().filter(|j| j.1.body2() == body).find_map(|j| of(j.1))
    }

    /// Changes how far the joints of a thing let it go: from and to for a hinge and a slide, and the most for the others.
    /// False: it has none that takes as many numbers.
    pub fn limit(&mut self, i: usize, from: Option<f32>, to: f32) -> bool {
        let Some(body) = self.things[i].body else { return false };
        let joints = &mut self.physics.0.impulse_joints;
        let all: Vec<_> = joints.attached_joints(body).filter(|j| j.1 == body).map(|j| j.2).collect();
        let mut any = false;
        for h in all {
            let Some(joint) = joints.get_mut(h, true).map(|j| &mut j.data) else { continue };
            match from {
                Some(from) if joint.locked_axes == JointAxesMask::LOCKED_REVOLUTE_AXES => {
                    joint.set_limits(JointAxis::AngX, [from, to].map(f32::to_radians));
                }
                Some(from) if joint.locked_axes == JointAxesMask::LOCKED_PRISMATIC_AXES => {
                    joint.set_limits(JointAxis::LinX, [from, to]);
                }
                None if joint.coupled_axes == JointAxesMask::LIN_AXES && !joint.motor_axes.is_empty() => {
                    joint.motors[0].target_pos = to;
                }
                None if joint.coupled_axes == JointAxesMask::LIN_AXES => _ = joint.set_limits(JointAxis::LinX, [0.0, to]),
                None if joint.locked_axes == JointAxesMask::LOCKED_SPHERICAL_AXES => {
                    joint.coupled_axes = LEAN;
                    joint.set_limits(JointAxis::AngX, [-1.0, to.clamp(1.0, 170.0).to_radians()]);
                }
                _ => continue,
            }
            if joint.user_data >> 64 != 0 {
                joint.limit_axes = JointAxesMask::empty();
            }
            any = true;
        }
        any
    }

    /// Turns or slides a thing along its joints, at a speed or else `to` a place, with no more force than `strength` if there is one.
    /// False: it has none that move so.
    pub fn motor(&mut self, i: usize, speed: f32, to: bool, strength: Option<f32>) -> bool {
        let Some(body) = self.things[i].body else { return false };
        let (bodies, joints) = (&self.physics.0.bodies, &mut self.physics.0.impulse_joints);
        let all: Vec<_> = joints.attached_joints(body).filter(|j| j.1 == body).map(|j| j.2).collect();
        let mut any = false;
        for h in all {
            let Some(joint) = joints.get_mut(h, true) else { continue };
            let free = joint.data.locked_axes;
            let turns = free == JointAxesMask::LOCKED_REVOLUTE_AXES;
            if turns || free == JointAxesMask::LOCKED_PRISMATIC_AXES {
                let (axis, speed) = if turns { (JointAxis::AngX, speed.to_radians()) } else { (JointAxis::LinX, speed) };
                let (mut model, mut most) = (MotorModel::AccelerationBased, JointMotor::default().max_force);
                if let Some(strength) = strength {
                    let heavy = heavy(bodies, joint, turns, None);
                    // Stiff enough for what it carries too: it gives in by a tenth of a unit at most before its strength is used up.
                    let stiff = (heavy * 400.0).max(strength * 10.0);
                    joint.data.set_motor_position(axis, speed, stiff, 2.0 * (stiff * heavy).sqrt());
                    (model, most) = (MotorModel::ForceBased, strength);
                } else if to {
                    joint.data.set_motor_position(axis, speed, 200.0, 28.0);
                } else {
                    joint.data.set_motor_velocity(axis, speed, 30.0);
                }
                joint.data.set_motor_model(axis, model).set_motor_max_force(axis, most);
                any = true;
            }
        }
        any
    }

    /// Takes a thing off everything it was joined to.
    pub fn cut(&mut self, i: usize) {
        self.let_go(i);
        let Some(body) = self.things[i].body else { return };
        let joints = &mut self.physics.0.impulse_joints;
        let all: Vec<_> = joints.attached_joints(body).map(|j| j.2).collect();
        for h in all {
            joints.remove(h, true);
        }
    }

    pub fn joints(&self) -> usize {
        self.physics.0.impulse_joints.len()
    }

    /// In degrees per second.
    pub fn spin(&mut self, i: usize, speed: [f32; 3]) {
        if let Some(b) = self.things[i].body.and_then(|b| self.physics.0.bodies.get_mut(b)) {
            b.set_angvel(speed.map(f32::to_radians).into(), true);
        }
    }

    /// What is closer to `i` than `radius` and passes a test.
    pub fn around(&self, game: &Game, i: usize, radius: f32, test: impl Fn(&Thing) -> bool) -> Vec<usize> {
        let from = Vector::from(self.things[i].at);
        let near = |t: &Thing| Vector::from(t.at).distance(from) < radius;
        let asleep = (0..game.kinds.len()).flat_map(|k| self.things.near(k, from.into()));
        let look = |many: usize| self.looked.set(self.looked.get() + many as u64);
        let asleep = asleep.inspect(|_| look(1)).filter(|s| s.0 < radius).inspect(|s| look(s.1.all.len()));
        let asleep = asleep.flat_map(|s| s.1.all.iter().map(|n| *n as usize));
        let all = self.things.awake().chain(asleep);
        let mut all: Vec<usize> =
            all.filter(|n| *n != i && self.things[*n].alive && test(&self.things[*n]) && near(&self.things[*n])).collect();
        all.sort_unstable();
        all
    }

    /// Pushes a thing for this tick. Its weight is its mass times gravity.
    pub fn force(&mut self, i: usize, force: [f32; 3]) {
        if let Some(b) = self.things[i].body.and_then(|b| self.physics.0.bodies.get_mut(b)) {
            b.add_force(force.into(), true);
        }
    }

    /// Everything closer than `radius`. What is loose flies off, the faster the closer it is.
    pub fn blast(&mut self, game: &Game, shapes: &Shapes, i: usize, radius: f32, speed: f32) -> Result<Vec<usize>, String> {
        let from = Vector::from(self.things[i].at);
        let solid = |t: &Thing| game.kinds[t.kind].has_shape() && game.kinds[t.kind].land.is_none();
        let mut all = self.around(game, i, radius, solid);
        let mut pushed = all.clone();
        if game.kinds.iter().any(|k| k.breaks.is_some()) {
            // The end of a long wall can be close when its middle is far away.
            let area = Aabb::new(from - Vector::splat(radius), from + Vector::splat(radius));
            let fixed = self.physics.0.query_pipeline_with_filter(QueryFilter::only_fixed());
            let near = |c: &Collider| c.shape().project_point(c.position(), from, true).point.distance(from) < radius;
            let near = fixed.intersect_aabb_conservative(area).filter(|(_, c)| near(c));
            let breaks = |n: &usize| *n != i && (self.things[*n].held() || game.kinds[self.things[*n].kind].breaks.is_some());
            let near: Vec<usize> = near.filter_map(|(_, c)| self.find(c.user_data as u32)).filter(breaks).collect();
            all.extend(near);
            all.sort_unstable();
            all.dedup();
            let strength = |at: Vector| speed * (1.0 - at.distance(from) / radius).max(0.0);
            let pieces = self.blown_up(game, shapes, &all, from, strength)?;
            pushed = all.iter().copied().chain(pieces).filter(|i| self.things[*i].alive && !self.things[*i].held()).collect();
            pushed.sort_unstable();
            pushed.dedup();
        }
        for n in &pushed {
            if self.things[*n].limp {
                self.toss(*n, from, radius, speed);
            }
            if !matches!(game.kinds[self.things[*n].kind].body, Body::Dynamic | Body::Soft) {
                continue;
            }
            let t = &mut self.things[*n];
            let way = Vector::from(t.at) - from;
            let strength = speed * (1.0 - way.length() / radius).max(0.0);
            // A little upward, or things would only slide over the floor.
            let way = (way.normalize_or_zero() + Vector::Y * 0.5).normalize_or_zero() * strength;
            t.vel = (Vector::from(t.vel) + way).into();
        }
        Ok(all)
    }

    /// Puts as many of another kind as fit into a thing in its place.
    pub fn shatter(&mut self, game: &Game, shapes: &Shapes, i: usize, into: usize) -> Result<Vec<usize>, String> {
        let (k, chip) = (&game.kinds[self.things[i].kind], &game.kinds[into]);
        let size = |shape: Option<&SharedShape>| shape.map(|s| s.compute_local_aabb());
        let sizes = (size(self.things[i].solid(shapes)), size(shapes[into].as_ref()));
        let (Some(whole), Some(part), true) = (sizes.0, sizes.1, chip.body == Body::Dynamic) else {
            return Err(format!("{} cannot break into {}: both need a shape, and {1} the body \"dynamic\"", k.name, chip.name));
        };
        let room = [0, 1, 2].map(|a| whole.extents()[a] / part.extents()[a].max(1e-3));
        let mut many = room.map(|n| ((n + 0.01) as usize).clamp(1, MOST_CHIPS));
        // Too many: fewer along the longest side.
        while many.iter().product::<usize>() > MOST_CHIPS {
            let most = (0..3).max_by_key(|a| many[*a]).unwrap_or(0);
            many[most] -= 1;
        }
        let most = self.most(game);
        if self.things.len() + many.iter().product::<usize>() > most {
            return Err(format!("there is no room for more than {most} things"));
        }
        let (pose, vel, turn) = (self.things[i].pose(), self.things[i].vel, self.things[i].turn);
        let rot = self.things[i].rot;
        self.remove(i);
        let mut out = Vec::new();
        for n in 0..many.iter().product() {
            let cell = [n % many[0], n / many[0] % many[1], n / many[0] / many[1]];
            let at = [0, 1, 2].map(|a| whole.mins[a] + whole.extents()[a] * (cell[a] as f32 + 0.5) / many[a] as f32);
            let at = pose * Vector::from(at);
            let fields = chip.fields.iter().map(|f| f.1.clone()).collect();
            let new = self.add(game, shapes, into, at.into(), turn, fields)?;
            let away = (at - pose.translation).normalize_or_zero();
            let t = &mut self.things[new];
            (t.vel, t.rot) = ((Vector::from(vel) + away).into(), rot);
            out.push(new);
        }
        Ok(out)
    }
}

/// How large a wheel is, if its kind can be one.
pub fn wheel(shape: Option<&String>) -> Option<f32> {
    mesh::parse(shape?).ok().filter(|s| s.0 == "cylinder").map(|s| s.1[0])
}
