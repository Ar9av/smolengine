//! Finding a way around what is solid, and seeing what is not hidden.

use crate::links::{MOST_ASKED, Over};
use crate::sim::{Shapes, World};
use crate::stance::By;
use crate::world::{Body, Game};
use rapier3d::math::{Pose, Vector};
use rapier3d::parry::query::Ray;
use rapier3d::prelude::{Collider, ColliderHandle, QueryFilter, SharedShape};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

/// Places looked at for one way.
const MOST_PLACES: usize = 4000;
/// After so many places in one tick, others wait for the next one.
const ENOUGH: usize = 1000;
/// Ticks after which a way is looked for again, as what it leads to may move.
const AGAIN: u32 = 30;
/// The same when there was no way, which takes the longest to find out.
const MUCH_LATER: u32 = 120;
/// A character climbs steps of 0.3.
const STEP: f32 = 0.32;
/// How far down it dares to drop.
const DROP: f32 = 1.5;

/// A way that something is on.
#[derive(Clone, Debug)]
pub(crate) struct Way {
    pub made: u32,
    /// Places one after another, and the link that leads to each, if it is not walked to.
    pub points: Vec<([f32; 3], Option<Over>)>,
    /// When he knocked at the door before him.
    pub knocked: Option<u32>,
    found: bool,
    /// Where it leads, if that is a place and not a thing.
    to: Option<[f32; 3]>,
}

/// A place: to the right, toward the viewer, and the floor, in whole units of height. So a bridge and the road under it are two.
type Cell = (i32, i32, i32);

/// How high the ground is, how much it rises to the right and toward the viewer, and where.
type Spot = (f32, [f32; 2], (i32, i32));

fn floor(high: f32) -> i32 {
    high.round().clamp(-1e6, 1e6) as i32
}

/// What is known about the ground while looking for a way.
struct Ground<'a> {
    world: &'a World,
    game: &'a Game,
    from: Vector,
    /// The kind of who walks.
    kind: usize,
    /// Half the width and the height of who walks.
    size: [f32; 2],
    cell: f32,
    /// The ground, seen from a floor. None: nobody can stand there.
    known: BTreeMap<Cell, Option<Spot>>,
}

impl Ground<'_> {
    fn middle(&self, c: Cell) -> [f32; 2] {
        [self.from.x + c.0 as f32 * self.cell, self.from.z + c.1 as f32 * self.cell]
    }

    /// Looked at from the height of the place next to it.
    fn look(&mut self, (x, z): (i32, i32), feet: f32) -> Option<Spot> {
        let c = (x, z, floor(feet));
        if let Some(known) = self.known.get(&c) {
            return *known;
        }
        let ([x, z], [wide, high]) = (self.middle(c), self.size);
        let (world, game, me) = (self.world, self.game, self.kind);
        let solid = |land: bool| {
            move |_: ColliderHandle, c: &Collider| {
                let thing = world.find(c.user_data as u32).filter(|i| !world.is_door(game, *i));
                let kind = thing.map(|i| world.things[i].kind).filter(|k| !game.passes(me, *k));
                let kind = kind.map(|k| &game.kinds[k]);
                kind.is_some_and(|k| matches!(k.body, Body::Fixed | Body::Moving) && (land || k.land.is_none()))
            }
        };
        let hills = world.wide_land(game);
        let (any, walls) = (solid(hills.is_none()), solid(false));
        let physics = &world.physics.0;
        let above = self.cell.max(STEP) + 0.1;
        let down = Ray::new(Vector::new(x, feet + above, z), -Vector::Y);
        let under = physics.query_pipeline_with_filter(QueryFilter::default().predicate(&any));
        let hit = under.cast_ray_and_get_normal(&down, above + DROP, true).map(|hit| hit.1);
        // Physics does not know all squares of wide hills, but their height is known everywhere.
        let hill = hills.and_then(|(i, land)| {
            let middle = world.things[i].at;
            let high = |x: f32, z: f32| Some(land.at(x - middle[0], z - middle[2])? + middle[1]);
            let (y, slope) = (high(x, z)?, [high(x + 0.1, z)? - high(x - 0.1, z)?, high(x, z + 0.1)? - high(x, z - 0.1)?]);
            (y < feet + above && y > feet - DROP).then_some((y, slope.map(|n| n / 0.2), (c.0, c.1)))
        });
        let hill = hill.filter(|(y, ..)| hit.is_none_or(|h| feet + above - h.time_of_impact < *y));
        let ground = hit.filter(|h| h.time_of_impact > 0.0 && h.normal.y > 0.7).map(|h| {
            let n = h.normal;
            (feet + above - h.time_of_impact, [-n.x / n.y, -n.z / n.y], (c.0, c.1))
        });
        let ground = hill.map_or(ground, |hill| Some(hill).filter(|(_, [a, b], _)| a * a + b * b < 1.04));
        let free = ground.filter(|(y, slope, _)| {
            // A slope rises within its own width.
            let low = y + STEP + if libm::hypotf(slope[0], slope[1]) > 0.14 { wide } else { 0.0 };
            let half = (y + high - low).max(0.1) / 2.0;
            let body = SharedShape::cuboid(wide * 0.95, half, wide * 0.95);
            let beside = physics.query_pipeline_with_filter(QueryFilter::default().predicate(&walls));
            beside.intersect_shape(Pose::from_translation(Vector::new(x, low + half, z)), &*body).next().is_none()
        });
        self.known.insert(c, free);
        free
    }

    /// Whether one can step from one place to the next.
    fn leads(&mut self, a: Spot, to: (i32, i32)) -> Option<Spot> {
        let b = self.look(to, a.0)?;
        let way = [to.0 - a.2.0, to.1 - a.2.1].map(|n| n as f32 * self.cell);
        // What the slopes at both ends say. What is left is a step, like the side of a ramp.
        let [x, y] = [a.1, b.1].map(|s| (s[0] * way[0] + s[1] * way[1]) / 2.0);
        let step = b.0 - a.0 - x - y;
        (step > -DROP && step < STEP + (x - y).abs()).then_some(b)
    }

    /// Whether the straight line between two places can be walked.
    fn straight(&mut self, (a, here): (Cell, Spot), b: Cell) -> bool {
        let (x, z) = (b.0 - a.0, b.1 - a.1);
        let steps = x.abs().max(z.abs()) * 2;
        let mut now = here;
        (1..=steps).all(|n| {
            // Both places that the line passes between, in whole numbers.
            let at = |from: i32, way: i32, up: i32| from + (way * n * 2 + steps * up).div_euclid(steps * 2);
            [0, 1].into_iter().all(|up| {
                let next = self.leads(now, (at(a.0, x, up), at(a.1, z, up)));
                now = next.unwrap_or(now);
                next.is_some()
            })
        }) && floor(now.0) == b.2
    }
}

impl World {
    /// Walks toward a place, not past it.
    pub fn head(&mut self, game: &Game, i: usize, to: [f32; 3], speed: f32) {
        let t = &mut self.things[i];
        let (x, z) = (to[0] - t.at[0], to[2] - t.at[2]);
        let far = libm::hypotf(x, z);
        // Not past it, or it would shake to and fro there.
        let speed = if far > 0.001 { speed.min(far * crate::play::TICKS_PER_SECOND as f32) / far } else { 0.0 };
        (t.vel[0], t.vel[2]) = (x * speed, z * speed);
        if far > 0.001 && game.kinds[t.kind].body != Body::Dynamic {
            t.turn = libm::atan2f(x, z).to_degrees();
        }
    }

    /// Walks to a place around what is in the way. False: there is no way, and it goes as near as it can.
    /// Also how many places it had to look at. A `thing` is followed, and another place needs another way at once.
    pub fn route(&mut self, game: &Game, shapes: &Shapes, i: usize, goal: [f32; 3], thing: bool, speed: f32) -> (bool, usize) {
        if self.things[i].climb.as_ref().is_some_and(|c| c.by != By::Edge) {
            return (true, 0);
        }
        let (at, to) = (self.things[i].at, (!thing).then_some(goal));
        // Others can push him to where his way does not lead on.
        let t = &self.things[i];
        let stuck = game.kinds[t.kind].ways.avoids && libm::hypotf(t.motion.went[0], t.motion.went[1]) < speed * 0.2;
        let again = if stuck { AGAIN } else { u32::MAX };
        // From far away the way hardly changes, and takes longer to find.
        let far = libm::hypotf(goal[0] - at[0], goal[2] - at[2]).min(200.0) as u32 * 3;
        let old = self.things[i]
            .way
            .take()
            .filter(|w| match (w.to, to) {
                (Some(a), Some(b)) => Vector::from(a).distance(b.into()) < 1.0,
                (a, b) => a == b,
            })
            .filter(|w| {
                self.tick < w.made.saturating_add(again)
                    && self.tick < w.made + if w.found { AGAIN + far } else { MUCH_LATER } + self.things[i].id % 8
            });
        // When many look for a way at once, some wait for the next tick.
        if self.searched.0 != self.tick {
            self.searched = (self.tick, 0);
        }
        // In the first tick the physics engine knows no ground yet.
        let early = self.tick == self.entered;
        if old.is_none() && (self.searched.1 > ENOUGH || early) {
            self.head(game, i, at, 0.0);
            return (true, 0);
        }
        let (way, looked) = old.map_or_else(|| self.find_way(game, shapes, i, goal), |w| (w, 0));
        let mut way = Way { to, ..way };
        self.searched.1 += looked;
        let near = |p: &[f32; 3]| libm::hypotf(p[0] - at[0], p[2] - at[2]) < 0.35;
        while let Some((p, None)) = way.points.first() {
            // A link begins close to a wall, where nobody stands exactly.
            let over = way.points.get(1).and_then(|p| p.1.clone());
            if !(near(p) || over.is_some() && libm::hypotf(p[0] - at[0], p[2] - at[2]) < 0.6) {
                break;
            }
            way.points.remove(0);
            if let Some(over) = over {
                way.points.remove(0);
                self.things[i].way = Some(way);
                self.cross(game, shapes, i, &over, speed);
                return (true, looked);
            }
        }
        // The last stretch leads to where it is now.
        let next = match way.points[..] {
            [] if !way.found => at,
            [] => goal,
            [(next, _), ..] => next,
        };
        let waits = self.waits(game, shapes, i, &mut way, next);
        self.head(game, i, next, if waits { 0.0 } else { speed });
        let found = way.found;
        self.things[i].way = Some(way);
        (found, looked)
    }

    fn find_way(&self, game: &Game, shapes: &Shapes, i: usize, goal: [f32; 3]) -> (Way, usize) {
        let t = &self.things[i];
        let none = |found: bool| Way { made: self.tick, points: Vec::new(), knocked: None, found, to: None };
        let Some(shape) = self.body_of(shapes, i) else { return (none(true), 0) };
        let area = shape.compute_aabb(&t.pose());
        let half = area.half_extents();
        let wide = half.x.min(half.z).max(0.05);
        let cell = (wide * 2.0).clamp(0.5, 2.0);
        let size = [wide, half.y * 2.0];
        let mut g = Ground { world: self, game, from: t.at.into(), kind: t.kind, size, cell, known: BTreeMap::new() };
        let to = ((goal[0] - t.at[0]) / cell, (goal[2] - t.at[2]) / cell);
        let to = (to.0.round().clamp(-1e4, 1e4) as i32, to.1.round().clamp(-1e4, 1e4) as i32);
        // In the air, or squeezed in somewhere: where it is will do.
        let ground = g.look((0, 0), area.mins.y).unwrap_or((area.mins.y, [0.0; 2], (0, 0)));
        let start = (0, 0, floor(ground.0));
        // The floor that it is over.
        let down = Ray::new(goal.into(), -Vector::Y);
        let fixed = self.physics.0.query_pipeline_with_filter(QueryFilter::only_fixed().groups(game.kinds[t.kind].layer));
        let under = goal[1] - fixed.cast_ray(&down, 50.0, true).map_or(0.0, |hit| hit.1);
        // Straight steps cost 10, slanted ones 14, and the guess how far it still is counts a little more, to find a way sooner.
        let guess = |c: Cell| {
            let (x, z) = ((c.0 - to.0).abs(), (c.1 - to.1).abs());
            (10 * x.max(z) + 4 * x.min(z)) * 5 / 4
        };
        let mut open = BinaryHeap::from([Reverse((guess(start), 0, start))]);
        // What it costs to get to a place, from where, and its ground.
        let mut best: BTreeMap<Cell, (i32, Cell, Spot)> = BTreeMap::from([(start, (0, start, ground))]);
        let (mut nearest, mut found) = ((guess(start), start), false);
        let links = if game.kinds[t.kind].body == Body::Character {
            self.links(game).into_iter().take(MOST_ASKED).collect()
        } else {
            Vec::new()
        };
        let cell_of = |p: [f32; 3]| [p[0] - t.at[0], p[2] - t.at[2]].map(|n| (n / cell).round().clamp(-1e4, 1e4) as i32);
        let links: Vec<_> = links.into_iter().map(|l| (cell_of(l.from), cell_of(l.to), l)).collect();
        // The link by which one gets to a place, if that is the best way to it.
        let mut by: BTreeMap<Cell, usize> = BTreeMap::new();
        while let Some(Reverse((_, cost, c))) = open.pop() {
            let here = best[&c].2;
            if cost > best[&c].0 {
                continue;
            }
            if guess(c) < nearest.0 {
                nearest = (guess(c), c);
            }
            // Next to it is enough: it may stand so close to a wall that nobody fits there.
            if (c.0 - to.0).abs().max((c.1 - to.1).abs()) <= 1 && (here.0 - under).abs() < 1.2 {
                (nearest.1, found) = (c, true);
                break;
            }
            if g.known.len() > MOST_PLACES {
                break;
            }
            for (x, z) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
                let slanted = x != 0 && z != 0;
                // Not around a corner that it would catch on.
                if slanted && !(g.leads(here, (c.0 + x, c.1)).is_some() && g.leads(here, (c.0, c.1 + z)).is_some()) {
                    continue;
                }
                let Some(there) = g.leads(here, (c.0 + x, c.1 + z)) else { continue };
                let next = (c.0 + x, c.1 + z, floor(there.0));
                let cost = cost + if slanted { 14 } else { 10 };
                if best.get(&next).is_none_or(|b| cost < b.0) {
                    best.insert(next, (cost, c, there));
                    by.remove(&next);
                    open.push(Reverse((cost + guess(next), cost, next)));
                }
            }
            for (n, (from, to, l)) in links.iter().enumerate() {
                if (c.0 - from[0]).abs().max((c.1 - from[1]).abs()) > 1 || (here.0 - l.from[1]).abs() > 0.8 {
                    continue;
                }
                let around = [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)];
                let there = around.into_iter().find_map(|(x, z)| g.look((to[0] + x, to[1] + z), l.to[1]));
                let Some(there) = there.filter(|s| (s.0 - l.to[1]).abs() < 0.8) else { continue };
                let next = (there.2.0, there.2.1, floor(there.0));
                let cost = cost + 30 + (Vector::from(l.from).distance(l.to.into()) / cell * 10.0) as i32;
                if best.get(&next).is_none_or(|b| cost < b.0) {
                    best.insert(next, (cost, c, there));
                    by.insert(next, n);
                    open.push(Reverse((cost + guess(next), cost, next)));
                }
            }
        }
        let mut cells = vec![nearest.1];
        while *cells.last().unwrap_or(&start) != start {
            cells.push(best[&cells[cells.len() - 1]].1);
        }
        cells.reverse();
        // Only the corners: as far as one can go straight on.
        let (mut way, mut now) = (none(found), 0);
        while now + 1 < cells.len() {
            let here = (cells[now], best[&cells[now]].2);
            if let Some(n) = by.get(&cells[now + 1]) {
                let over = &links[*n].2;
                way.points.extend([(over.from, None), (over.to, Some(over.clone()))]);
                now += 1;
                continue;
            }
            let end =
                (now + 1..cells.len().min(now + 24)).find(|n| by.contains_key(&cells[*n])).unwrap_or(cells.len().min(now + 24));
            let far = (now + 1..end).rev().find(|n| *n == now + 1 || g.straight(here, cells[*n]));
            now = far.unwrap_or(now + 1);
            let [x, z] = g.middle(cells[now]);
            way.points.push(([x, best[&cells[now]].2.0, z], None));
        }
        (way, g.known.len())
    }

    /// Whether nothing solid is between two things, and `to` is within so many degrees of where `i` looks.
    pub fn sees(&self, game: &Game, shapes: &Shapes, i: usize, to: usize, degrees: f32) -> bool {
        let (a, b) = (self.things[i].at, self.things[to].at);
        let way = [0, 1, 2].map(|n| b[n] - a[n]);
        let side = (libm::atan2f(way[0], way[2]).to_degrees() - self.things[i].turn + 180.0).rem_euclid(360.0) - 180.0;
        side.abs() <= degrees / 2.0 && self.ray(game, shapes, i, way).is_none_or(|hit| hit == to)
    }
}
