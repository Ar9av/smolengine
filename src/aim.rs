//! Where players point, with a mouse, a finger or a script. It travels like a key: a place in the world, in whole centimetres, so
//! that every computer works out the same.

use crate::sim::{Shapes, Thing, World};
use crate::world::{Body, Game, View};
use rapier3d::math::{Rotation, Vector};
use rapier3d::parry::query::Ray;
use rapier3d::prelude::{Aabb, QueryFilter};

/// How far away is what a player looks at who sees through the eyes of something, or from behind it. So far that only the way counts.
const FAR: f32 = 10_000.0;
/// How far one can point at something.
const REACH: f32 = 1000.0;
/// What is this close to the place that is pointed at is meant.
const CLOSE: f32 = 0.1;
/// The steepest look up and down, in degrees.
pub const STEEPEST: f32 = 80.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aim {
    /// In centimetres.
    Place([i32; 3]),
    /// The nearest thing of a kind, for scripts.
    Kind(usize),
}

impl Aim {
    pub fn place(at: [f32; 3]) -> Self {
        Self::Place(at.map(|n| (n * 100.0).round().clamp(-1e8, 1e8) as i32))
    }
}

/// The way for two angles in degrees, as a rotation of +z.
pub fn way([turn, tilt]: [f32; 2]) -> Rotation {
    Rotation::from_rotation_y(turn.to_radians()) * Rotation::from_rotation_x(-tilt.to_radians())
}

fn way_of(turn: f32) -> Vector {
    way([turn, 0.0]) * Vector::Z
}

/// The two angles of a way.
pub(crate) fn angles(way: Vector) -> [f32; 2] {
    let flat = libm::hypotf(way.x, way.z);
    [libm::atan2f(way.x, way.z).to_degrees(), libm::atan2f(way.y, flat).to_degrees().clamp(-STEEPEST, STEEPEST)]
}

/// What a player points at who looks along these angles.
pub fn ahead(from: [f32; 3], look: [f32; 2]) -> Aim {
    Aim::place((Vector::from(from) + way(look) * Vector::Z * FAR).into())
}

impl World {
    /// The thing that moves with a player.
    fn whose(&self, game: &Game, player: usize) -> Option<&Thing> {
        self.followed(game, player).or_else(|| self.player(game))
    }

    /// The place that a player points at, and the thing, if it was named.
    fn target(&self, game: &Game, player: usize) -> Option<(Vector, Option<usize>)> {
        match self.aim[player]? {
            Aim::Place(at) => Some((at.map(|n| n as f32 / 100.0).into(), None)),
            Aim::Kind(kind) => {
                let me = self.whose(game, player);
                let from = me.map_or(Vector::ZERO, |t| t.at.into());
                let far = |i: &usize| Vector::from(self.things[*i].at).distance_squared(from);
                let all = self.alive(kind).filter(|i| !self.things[*i].shot && me.is_none_or(|me| me.id != self.things[*i].id));
                all.min_by(|a, b| far(a).total_cmp(&far(b))).map(|i| (self.things[i].at.into(), Some(i)))
            }
        }
    }

    /// The angles from a place to where a player points. None: nobody has pointed yet.
    pub fn aimed_from(&self, game: &Game, from: [f32; 3], player: usize) -> Option<[f32; 2]> {
        let way = self.target(game, player)?.0 - Vector::from(from);
        (way.length() > 0.01).then(|| angles(way))
    }

    /// Where the eye is for a player who turns with what it follows, and looks along these angles.
    pub fn eye(&self, game: &Game, t: &Thing, look: [f32; 2]) -> Vector {
        let (at, turn) = (Vector::from(t.at), way(look));
        // Things look toward +z, so what is behind them is the other way.
        let seen_from = |p: [f32; 3]| Vector::from(p) * Vector::new(-1.0, 1.0, -1.0);
        if game.look.view == View::Eyes {
            return at - Vector::Y * t.sunk() + way([look[0], 0.0]) * seen_from(game.look.camera.unwrap_or([0.0, 0.6, 0.0]));
        }
        let from = game.look.camera.unwrap_or([0.0, 3.5, 9.0]);
        let head = at + Vector::Y * Vector::from(from).length() * 0.12;
        // Closer, when a wall is in the way.
        let to = turn * seen_from(from);
        let eye = head + to * (self.free(head.into(), (head + to).into()) * 0.95);
        // Never inside of a hill.
        let low = self.height(game, eye.x, eye.z).map_or(f32::MIN, |h| h + 0.5);
        Vector::new(eye.x, eye.y.max(low), eye.z)
    }

    /// Whether a player can point at a thing: it has a shape that is there to be seen.
    fn shown(&self, game: &Game, t: &Thing) -> bool {
        let k = &game.kinds[t.kind];
        t.alive && !t.shot && k.body != Body::None && k.liquid == 0.0 && t.paint.unwrap_or(k.paint).looks[4] > 0.05
    }

    /// The first thing on a way that a player can point at, and how much of the way is before it.
    pub fn first_on(&self, game: &Game, shapes: &Shapes, from: Vector, way: Vector, not: Option<u32>) -> Option<(usize, f32)> {
        let ray = Ray::new(from, way);
        self.meets(game, shapes, &ray, &|_, t| Some(t.id) != not && self.shown(game, t))
    }

    /// The place that a player points at, and what is there.
    pub fn spot(&self, game: &Game, shapes: &Shapes, player: usize) -> Option<([f32; 3], Option<usize>)> {
        let (to, named) = self.target(game, player)?;
        if game.look.view != View::Fixed
            && let Some(me) = self.followed(game, player)
        {
            let look = self.aimed_from(game, me.at, player).unwrap_or([me.turn, 0.0]);
            let eye = self.eye(game, me, look);
            let way = (to - eye).normalize_or(Vector::Z);
            // What stands between the camera and the player is not meant.
            let from = eye + way * (Vector::from(me.at) - eye).dot(way).max(0.0);
            let hit = self.first_on(game, shapes, from, way * REACH, Some(me.id));
            let far = hit.map_or_else(|| (to - from).dot(way).min(REACH), |h| h.1 * REACH);
            return Some(((from + way * far).into(), hit.map(|h| h.0)));
        }
        // What is nearest to the place. Inside of something large, its walls count.
        let near = |n: usize, t: &Thing| {
            if let Some(land) = &game.kinds[t.kind].land {
                let high = crate::land::height([(t.pose(), &**land)].into_iter(), to.x, to.z)?;
                return Some((to.y - high).abs());
            }
            let (pose, shape) = self.outside(shapes, n)?;
            Some(shape.distance_to_point(&pose, to, false).abs())
        };
        let fixed = self.physics.0.query_pipeline_with_filter(QueryFilter::only_fixed());
        let asleep = fixed.intersect_aabb_conservative(Aabb::from_half_extents(to, Vector::splat(CLOSE)));
        let asleep = asleep.filter_map(|(_, c)| self.find(c.user_data as u32)).filter(|i| self.things.asleep(*i));
        let asleep = asleep.inspect(|_| self.looked.set(self.looked.get() + 1));
        let all = self.things.awake().chain(asleep).filter(|n| self.shown(game, &self.things[*n]));
        let close = all.filter_map(|n| Some((n, near(n, &self.things[n])?))).filter(|n| n.1 < CLOSE);
        let first = || close.min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0))).map(|n| n.0);
        Some((to.into(), named.or_else(first)))
    }

    /// Sends a thing toward a place, at this speed.
    pub fn throw(&mut self, i: usize, to: [f32; 3], speed: f32) {
        let t = &mut self.things[i];
        let way = Vector::from(to) - Vector::from(t.at);
        if way.length() > 0.01 {
            (t.turn, t.rot) = (angles(way)[0], None);
        }
        t.vel = (way.normalize_or(way_of(t.turn)) * speed).into();
    }

    /// Cameras that turn with a player look where that player points, in a game that asks for it.
    pub(crate) fn look_around(&mut self, game: &Game) {
        for player in 0..if game.look.view == View::Fixed { 0 } else { 2 } {
            let Some((at, to)) = self.followed(game, player).map(|t| (t.at, t.turn)) else { continue };
            if game.aims {
                let look = self.aimed_from(game, at, player);
                self.show.tilt[player] = Some(look.map_or(0.0, |l| l[1]));
                if let Some([turn, _]) = look {
                    self.show.turn[player] = Some(turn);
                    continue;
                }
            }
            let now = self.show.turn[player].unwrap_or(to);
            // The short way around.
            let way = (to - now + 180.0).rem_euclid(360.0) - 180.0;
            self.show.turn[player] = Some(now + way * if game.look.view == View::Eyes { 0.4 } else { 0.12 });
        }
    }
}

/// Whether rules ask where a player points. A function of their own with such a name does not count.
pub fn asks(rules: &str) -> bool {
    let called = |name: &str| {
        let own = rules.contains(&format!("fn {name}("));
        let call = format!("{name}(");
        !own && rules.match_indices(&call).any(|m| !rules[..m.0].ends_with(|c: char| c.is_alphanumeric() || c == '_'))
    };
    ["aim", "aimed", "spot", "shoot"].into_iter().any(called)
}
