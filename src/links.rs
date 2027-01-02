//! What a way can lead over besides the ground, as the game file says it: gaps to jump, edges to climb, ladders, and doors that
//! somebody opens. And walkers that go around each other instead of into each other. All of it is a part of the world.

use crate::route::Way;
use crate::sim::{DT, Shapes, World};
use crate::stance::{By, Climb, When};
use crate::world::{Body, Fields, Game, Reader, Value, unknown};
use rapier3d::math::Vector;
use serde_json::Value as Json;

const MOST_LINKS: usize = 16;
/// Those that one search looks at, as a level can hold many things with links.
pub(crate) const MOST_ASKED: usize = 200;
/// Ticks after which somebody knocks again.
const KNOCKS: u32 = 30;
/// Seconds that walkers look ahead, and how many others each of them minds.
const AHEAD: f32 = 1.5;
const MINDED: usize = 8;

const WAYS: [(&str, By); 3] = [("jump", By::Jump), ("climb", By::Edge), ("ladder", By::Ladder)];

/// One way from a place to another one, both seen from the thing that has it.
#[derive(Clone, Debug)]
pub struct Link {
    by: By,
    from: [f32; 3],
    to: [f32; 3],
    both: bool,
}

/// What a kind has to do with the ways of others, and how it goes on its own.
#[derive(Clone, Debug, Default)]
pub struct Ways {
    pub links: Vec<Link>,
    /// Ways lead through it, while this is true.
    pub door: Option<When>,
    /// It goes around others.
    pub avoids: bool,
}

/// A link, where it is now.
#[derive(Clone, Debug)]
pub(crate) struct Over {
    pub on: u32,
    pub by: By,
    pub from: [f32; 3],
    pub to: [f32; 3],
}

impl Reader {
    pub(crate) fn ways(&mut self, at: &str, v: &Json, body: Option<Body>, fields: &Fields) -> Ways {
        let mut links = Vec::new();
        let all = self.list(&format!("{at}.links"), v.get("links"));
        if all.len() > MOST_LINKS {
            self.say(&format!("{at}.links"), format!("holds {} links, and the limit is {MOST_LINKS}", all.len()));
        }
        for (i, v) in all.iter().enumerate().take(MOST_LINKS) {
            let at = format!("{at}.links[{i}]");
            self.object(&at, Some(v), &["by", "from", "to", "both"]);
            let name = self.text(&format!("{at}.by"), v.get("by"));
            let by = WAYS.iter().find(|w| w.0 == name).map(|w| w.1);
            if by.is_none() {
                self.say(&format!("{at}.by"), unknown("way", name, WAYS.iter().map(|w| w.0)));
            }
            let [from, to] = ["from", "to"].map(|key| self.position(&format!("{at}.{key}"), v.get(key)));
            let far = Vector::from(from).distance(to.into());
            if !(0.3..=100.0).contains(&far) {
                self.say(
                    &at,
                    format!("\"from\" and \"to\" are {far:.1} apart, and must be from 0.3 to 100: both are seen from the thing"),
                );
            }
            if by == Some(By::Edge) && to[1] <= from[1] {
                self.say(&at, "a climb leads up: \"to\" must be higher than \"from\"");
            }
            let both = v.get("both").is_some_and(|b| {
                b.as_bool().unwrap_or_else(|| {
                    self.say(&format!("{at}.both"), "must be true or false: whether it can be used in both directions");
                    false
                })
            });
            if both && by == Some(By::Edge) {
                self.say(&format!("{at}.both"), "a climb leads up only: take \"ladder\", or a \"jump\" for the way down");
            }
            links.extend(by.map(|by| Link { by, from, to, both }));
        }
        let door = v.get("door").map(|d| match d {
            Json::Bool(true) => When::always(),
            d => self.when(&format!("{at}.door"), d, fields, false),
        });
        if door.is_some() && !matches!(body, Some(Body::Fixed | Body::Moving)) {
            self.say(&format!("{at}.door"), "needs the body \"fixed\" or \"moving\": others are not in the way");
        }
        let avoids = v.get("avoids").is_some_and(|a| {
            a.as_bool().unwrap_or_else(|| {
                self.say(&format!("{at}.avoids"), "must be true or false: whether it goes around others that walk");
                false
            })
        });
        if avoids && !matches!(body, Some(Body::Character | Body::Moving)) {
            self.say(&format!("{at}.avoids"), "needs the body \"character\" or \"moving\"");
        }
        Ways { links, door, avoids }
    }
}

/// What walkers need to know of each other.
struct Walker {
    i: usize,
    at: [f32; 2],
    vel: [f32; 2],
    low: f32,
    top: f32,
    wide: f32,
}

impl World {
    /// All links of the things in the level, where they are now. One more than `MOST_ASKED` says that there are others.
    pub(crate) fn links(&self, game: &Game) -> Vec<Over> {
        let mut out = Vec::new();
        for (n, k) in game.kinds.iter().enumerate().filter(|k| !k.1.ways.links.is_empty()) {
            for t in self.alive(n).map(|i| &self.things[i]) {
                for l in &k.ways.links {
                    let [from, to] = [l.from, l.to].map(|p| (t.pose() * Vector::from(p)).into());
                    let way = Over { on: t.id, by: l.by, from, to };
                    if l.both {
                        out.push(Over { from: to, to: from, ..way });
                    }
                    out.push(way);
                }
                if out.len() > MOST_ASKED {
                    out.truncate(MOST_ASKED + 1);
                    return out;
                }
            }
        }
        out
    }

    /// Whether ways lead through a thing.
    pub(crate) fn is_door(&self, game: &Game, i: usize) -> bool {
        let t = &self.things[i];
        game.kinds[t.kind].ways.door.as_ref().is_some_and(|d| d.is_true(t, self.tick, false))
    }

    /// Whether somebody must wait for a door on the next steps to a place. He knocks then: the rule `door_knock` opens it.
    pub(crate) fn waits(&mut self, game: &Game, shapes: &Shapes, i: usize, way: &mut Way, next: [f32; 3]) -> bool {
        if !game.kinds.iter().any(|k| k.ways.door.is_some()) {
            return false;
        }
        let t = &self.things[i];
        let ahead = (Vector::from(next) - Vector::from(t.at)).with_y(0.0);
        let ahead = ahead.normalize_or_zero() * ahead.length().min(0.6);
        let Some((door, ..)) = self.sweep(game, shapes, i, ahead.into(), None).filter(|hit| self.is_door(game, hit.0)) else {
            return false;
        };
        if way.knocked.is_none_or(|k| self.tick >= k + KNOCKS) {
            way.knocked = Some(self.tick);
            self.told.push((self.things[door].id, "knock".into(), Some(Value::Thing(Some(t.id)))));
        }
        true
    }

    /// Leaves the ground to follow a link. The rules do not move him until he is over it.
    pub(crate) fn cross(&mut self, game: &Game, shapes: &Shapes, i: usize, over: &Over, speed: f32) {
        let (Some(on), Some(shape)) = (self.find(over.on), self.body_of(shapes, i)) else { return };
        let t = &self.things[i];
        let feet = t.at[1] + shape.compute_local_aabb().mins.y;
        let (from, to) = (Vector::from(t.at), Vector::from(over.to) + Vector::Y * (t.at[1] - feet + 0.02));
        let way = to - from;
        let far = libm::hypotf(way.x, way.z);
        // Who goes down a ladder looks at it too.
        let back = if over.by == By::Ladder && way.y < 0.0 { -1.0 } else { 1.0 };
        let turn = if far > 0.05 { libm::atan2f(way.x * back, way.z * back).to_degrees() } else { t.turn };
        if over.by == By::Edge {
            self.things[i].turn = turn;
            if self.climb(game, shapes, i, over.to[1] - feet + 0.3) {
                self.things[i].climb.iter_mut().for_each(|c| c.by = By::Link);
                return;
            }
        }
        let pull = game.pull(self.things[i].kind);
        let (long, high) = match over.by {
            By::Jump => {
                // A stone that is thrown from here to there. Who is slow throws himself higher, but not by much.
                let (least, pull) = (way.y.max(0.4), if pull > 0.1 { pull } else { 20.0 });
                let long = |high: f32| libm::sqrtf(8.0 * high / pull);
                let long = (far / speed.max(0.1)).clamp(long(least), long(least + far * 0.15));
                (long, pull * long * long / 8.0)
            }
            _ => ((far + way.y.abs()) / speed.clamp(0.5, 3.0), 0.0),
        };
        let base = Vector::from(self.things[on].at);
        let name = WAYS.iter().find(|w| w.1 == over.by).map_or("", |w| w.0);
        let act = game.kinds[self.things[i].kind].figure.as_ref().and_then(|f| f.moves.iter().position(|m| m.name == name));
        let climb =
            Climb::over(self.things[on].id, [from - base, to - base], turn, self.tick, (long / DT) as u32, (over.by, high));
        let t = &mut self.things[i];
        (t.turn, t.climb) = (turn, Some(climb));
        (t.glide, t.stood, t.grounded) = (None, None, false);
        if let Some(act) = act {
            self.begin(game, i, act, false);
        }
    }

    /// Lets walkers go around each other. Each one tries some speeds that are near to the one it wants, and takes the one that meets
    /// nobody soon. Everybody decides from what all want in this tick, so the order of the things does not matter. In a crowd they
    /// can be pressed into each other a little, and push each other away more slowly than they walk, so that nobody is ever stuck.
    /// Gives what each of them wanted, which counts again after the movement.
    pub(crate) fn avoid(&mut self, game: &Game, shapes: &Shapes) -> Vec<(usize, [f32; 2])> {
        if !game.kinds.iter().any(|k| k.ways.avoids) {
            return Vec::new();
        }
        let walker = |i: usize| {
            let (t, k) = (&self.things[i], &game.kinds[self.things[i].kind]);
            if !t.alive || t.limp || !(k.body == Body::Character || k.ways.avoids) {
                return None;
            }
            let area = self.body_of(shapes, i)?.compute_aabb(&t.pose());
            let half = area.half_extents();
            let (at, vel) = ([t.at[0], t.at[2]], [t.vel[0], t.vel[2]]);
            Some(Walker { i, at, vel, low: area.mins.y, top: area.maxs.y, wide: half.x.max(half.z) })
        };
        let all: Vec<Walker> = self.things.awake().filter_map(walker).collect();
        // From left to right, so that nobody has to look at all others.
        let mut row: Vec<usize> = (0..all.len()).collect();
        crate::sort::sort_by(&mut row, |a, b| all[*a].at[0].total_cmp(&all[*b].at[0]));
        let most = |of: &dyn Fn(&Walker) -> f32| all.iter().map(of).fold(0.0, f32::max);
        let (widest, fastest) = (most(&|w| w.wide), most(&|w| libm::hypotf(w.vel[0], w.vel[1])));
        let mut new = Vec::new();
        for me in &all {
            let t = &self.things[me.i];
            let speed = libm::hypotf(me.vel[0], me.vel[1]);
            if !game.kinds[t.kind].ways.avoids || t.climb.is_some() {
                continue;
            }
            let mut near: Vec<(f32, &Walker)> = Vec::new();
            let most = (speed + fastest) * AHEAD + me.wide + widest + 0.1;
            let [from, to] = [-most, most].map(|by| row.partition_point(|n| all[*n].at[0] < me.at[0] + by));
            for other in row[from..to].iter().map(|n| &all[*n]).filter(|o| o.i != me.i && o.low < me.top && o.top > me.low) {
                let far = libm::hypotf(other.at[0] - me.at[0], other.at[1] - me.at[1]) - me.wide - other.wide;
                let reach = (speed + libm::hypotf(other.vel[0], other.vel[1])) * AHEAD + 0.01;
                if far < reach && !game.passes(t.kind, self.things[other.i].kind) {
                    near.push((far, other));
                }
            }
            crate::sort::sort_by(&mut near, |a, b| a.0.total_cmp(&b.0).then(a.1.i.cmp(&b.1.i)));
            near.truncate(MINDED);
            if near.is_empty() {
                continue;
            }
            let mut best = (f32::MAX, me.vel);
            for part in [1.0, 0.6, 0.3, 0.0_f32].into_iter().filter(|_| speed > 0.05) {
                // To the right first: two that meet head on both go to their right.
                for turn in [0.0, -20.0, 20.0, -40.0, 40.0, -65.0, 65.0, -95.0, 95.0, -130.0, 130.0_f32] {
                    if part == 0.0 && turn != 0.0 {
                        break;
                    }
                    let (sin, cos) = (libm::sinf(turn.to_radians()), libm::cosf(turn.to_radians()));
                    let way = [me.vel[0] * cos + me.vel[1] * sin, me.vel[1] * cos - me.vel[0] * sin].map(|n| n * part);
                    let off = |to: [f32; 2]| libm::hypotf(way[0] - to[0], way[1] - to[1]) / speed;
                    let went = if t.motion.went == [0.0; 2] { me.vel } else { t.motion.went };
                    let mut cost =
                        off(me.vel) + 0.5 * off(went) + if turn > 0.0 { 0.1 } else { 0.0 } + if part == 0.0 { 0.8 } else { 0.0 };
                    for (_, other) in &near {
                        // Both give way, and who came later gives more, so that two in a narrow door do not wait for each other.
                        let moves = other.vel != [0.0; 2] && game.kinds[self.things[other.i].kind].ways.avoids;
                        let share = if !moves {
                            1.0
                        } else if other.i < me.i {
                            0.7
                        } else {
                            0.4
                        };
                        let by = [0, 1].map(|n| (way[n] - (1.0 - share) * me.vel[n]) / share - other.vel[n]);
                        let soon = meet([0, 1].map(|n| other.at[n] - me.at[n]), by, (me.wide + other.wide) * 1.05);
                        cost += soon.map_or(0.0, |s| 2.0 * (1.0 - s / AHEAD).max(0.0));
                    }
                    if cost < best.0 {
                        best = (cost, way);
                    }
                }
            }
            // Who is pressed into somebody goes away from him too.
            let mut push = [0.0; 2];
            for (far, other) in near.iter().filter(|n| n.0 < 0.0) {
                let way = [0, 1].map(|n| me.at[n] - other.at[n]);
                let long = libm::hypotf(way[0], way[1]);
                // Two in the same place: who came first goes to the right.
                let way = if long > 1e-4 { way.map(|n| n / long) } else { [if me.i < other.i { 1.0 } else { -1.0 }, 0.0] };
                push = [0, 1].map(|n| push[n] - way[n] * far * 6.0);
            }
            let long = libm::hypotf(push[0], push[1]);
            let most = if speed > 0.05 { speed * 0.7 } else { 1.0 };
            let part = if long > most { most / long } else { 1.0 };
            new.push((me.i, [0, 1].map(|n| best.1[n] + push[n] * part), speed > 0.05));
        }
        let mut wanted = Vec::new();
        for (i, [x, z], walks) in new {
            let t = &mut self.things[i];
            wanted.push((i, [t.vel[0], t.vel[2]]));
            (t.vel[0], t.vel[2]) = (x, z);
            if walks && (x != 0.0 || z != 0.0) {
                // Not at once, or it would shake.
                let to = (libm::atan2f(x, z).to_degrees() - t.turn + 540.0).rem_euclid(360.0) - 180.0;
                t.turn += to.clamp(-10.0, 10.0);
            }
        }
        wanted
    }
}

/// In how many seconds somebody who goes this way comes within a distance of a place. None: never.
fn meet(to: [f32; 2], by: [f32; 2], within: f32) -> Option<f32> {
    let (a, b) = (by[0] * by[0] + by[1] * by[1], to[0] * by[0] + to[1] * by[1]);
    let c = to[0] * to[0] + to[1] * to[1] - within * within;
    if b <= 0.0 || a < 1e-9 {
        return None;
    }
    let root = b * b - a * c;
    (c <= 0.0).then_some(0.0).or_else(|| (root > 0.0).then(|| (b - libm::sqrtf(root)) / a))
}
