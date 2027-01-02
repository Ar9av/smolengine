//! What somebody is doing with the whole body: upright, crouched, rolling, armed. Each has its own movements and its own height, and the
//! game file says when one follows another. Also what moves a character instead of its rules: a movement that goes somewhere by itself,
//! and a climb. All of it is a part of the world. What only shows it is in `figure`.

use crate::sim::{DT, Glide, Shapes, TOUCH, Thing, World};
use crate::soft::PARTS;
use crate::world::{Body, Fields, Game, Value, unknown};
use rapier3d::parry::query::ShapeCastOptions;
use rapier3d::prelude::*;
use std::fmt::{Debug, Formatter};

/// Stances of a kind, and ways from one of them to others.
pub const MOST: usize = 32;
/// What one `when` can ask.
const MOST_TESTS: usize = 8;
/// The name of the field that says which one it is.
pub const FIELD: &str = "stance";
/// What a `when` can ask besides the fields of the thing.
pub const ASKS: [&str; 6] = ["fast", "seconds", "ended", "grounded", "y", "vy"];
/// How long a change takes, if nothing else is said.
pub const TAKES: f32 = 0.17;

/// The body of somebody who is lower than his shape. Its bottom is where that of the shape is, and its middle is so much lower.
#[derive(Clone)]
pub struct Low(pub SharedShape, pub f32);

impl Debug for Low {
    fn fmt(&self, f: &mut Formatter) -> std::fmt::Result {
        write!(f, "{} lower", self.1)
    }
}

impl Low {
    /// The same shape, but only so high.
    pub fn new(shape: &str, high: f32) -> Result<Self, String> {
        let (name, n) = crate::mesh::parse(shape)?;
        let (least, full) = match name {
            "capsule" => (n[0] * 2.0, n[1]),
            "box" | "cylinder" => (0.05, n[1]),
            _ => return Err("only a capsule, a box or a cylinder can be made lower".into()),
        };
        if !(high >= least && high <= full) {
            return Err(format!("must be a number from {least} (as wide as it is) to {full} (as high as its shape)"));
        }
        let down = (full - high) / 2.0;
        Ok(Self(
            match name {
                "capsule" => {
                    let end = |y: f32| Vector::new(0.0, y, 0.0);
                    SharedShape::capsule(end(n[0] - full / 2.0), end(high - n[0] - full / 2.0), n[0])
                }
                _ => {
                    let part = if name == "box" {
                        SharedShape::cuboid(n[0] / 2.0, high / 2.0, n[2] / 2.0)
                    } else {
                        SharedShape::cylinder(high / 2.0, n[0])
                    };
                    SharedShape::compound(vec![(Pose::from_translation(Vector::Y * -down), part)])
                }
            },
            full - high,
        ))
    }
}

/// What a question is about: a field of the thing, or one of `ASKS`.
#[derive(Clone, Copy, Debug)]
enum About {
    Field(usize),
    Own(usize),
}

/// `fast > 3`, or a name alone.
#[derive(Clone, Debug)]
struct Test {
    about: About,
    sign: &'static str,
    with: Value,
}

/// One of these lists must be true as a whole.
#[derive(Clone, Debug, Default)]
pub struct When(Vec<Vec<Test>>);

impl When {
    /// One that is true whatever happens.
    pub fn always() -> Self {
        Self(vec![Vec::new()])
    }

    /// Reads `low && fast < 1`. `acts`: a movement plays in this stance, which can be over.
    pub fn add(&mut self, text: &str, fields: &Fields, acts: bool) -> Result<(), String> {
        let parts: Vec<&str> = text.split("&&").map(str::trim).collect();
        if parts.len() > MOST_TESTS || self.0.len() >= MOST_TESTS {
            return Err(format!("has too many parts, and the limit is {MOST_TESTS}"));
        }
        if text.contains("||") {
            return Err("has no ||: write a list, [\"this\", \"that\"], of which one must be true".into());
        }
        let one = |part: &str| {
            let sign = ["<=", ">=", "==", "!=", "<", ">"]
                .into_iter()
                .filter_map(|s| Some((part.find(s)?, s)))
                .min_by_key(|s| (s.0, s.1.len() == 1));
            let (name, sign, with) =
                sign.map_or((part, "==", "true"), |(at, s)| (part[..at].trim(), s, part[at + s.len()..].trim()));
            let (name, with) =
                name.strip_prefix('!').filter(|_| with == "true" && sign == "==").map_or((name, with), |n| (n.trim(), "false"));
            let field = fields.iter().position(|f| f.0 == name);
            let own = ASKS.iter().position(|a| *a == name);
            let Some(about) = field.map(About::Field).or(own.map(About::Own)) else {
                let known = fields.iter().map(|f| f.0.as_str()).chain(ASKS);
                return Err(format!(
                    "{} (it can ask for the fields of the kind, and for {})",
                    unknown("name", name, known),
                    ASKS.join(", ")
                ));
            };
            if name == "ended" && !acts {
                return Err("\"ended\" needs \"act\" in this stance: the movement that plays once in it".into());
            }
            let quoted = ['"', '\''].into_iter().find_map(|q| with.strip_prefix(q)?.strip_suffix(q));
            let with = match (with, quoted, with.parse::<f32>()) {
                ("true" | "false", ..) => Value::Bool(with == "true"),
                (_, Some(text), _) => Value::Text(text.to_string()),
                (_, _, Ok(n)) if n.is_finite() => Value::Float(f64::from(n)),
                _ => return Err(format!("`{with}` must be a number, true, false or a text like 'sword'")),
            };
            let is = match about {
                About::Field(i) => fields[i].1.clone(),
                About::Own(2 | 3) => Value::Bool(true),
                About::Own(_) => Value::Float(0.0),
            };
            let fits = match is {
                Value::Int(_) | Value::Float(_) => matches!(with, Value::Float(_)),
                Value::Bool(_) | Value::Thing(_) => matches!(with, Value::Bool(_)) && sign.ends_with("=") && sign.len() == 2,
                Value::Text(_) => matches!(with, Value::Text(_)) && ["==", "!="].contains(&sign),
                _ => false,
            };
            if !fits || matches!(is, Value::Bool(_) | Value::Thing(_)) && !["==", "!="].contains(&sign) {
                let how = match is {
                    Value::Int(_) | Value::Float(_) => format!("compare it with a number, like {name} > 1"),
                    Value::Text(_) => format!("compare it with a text, like {name} == 'sword'"),
                    Value::Bool(_) | Value::Thing(_) => format!("write {name} or !{name}"),
                    _ => "lists and maps cannot be asked for here".into(),
                };
                return Err(format!("`{part}`: {how}"));
            }
            Ok(Test { about, sign, with })
        };
        self.0.push(parts.into_iter().map(one).collect::<Result<_, _>>()?);
        Ok(())
    }

    pub(crate) fn is_true(&self, t: &Thing, now: u32, ended: bool) -> bool {
        let test = |q: &Test| {
            let is = match q.about {
                About::Field(i) => match t.fields.get(i) {
                    Some(Value::Int(n)) => Value::Float(*n as f64),
                    Some(Value::Thing(id)) => Value::Bool(id.is_some()),
                    Some(v) => v.clone(),
                    None => return false,
                },
                About::Own(i) => match i {
                    // How far it really came in the last tick.
                    0 => Value::Float(f64::from(Vector::new(t.motion.went[0], 0.0, t.motion.went[1]).length())),
                    1 => Value::Float(f64::from((now - t.mood.as_ref().map_or(now, |m| m.since)) as f32 * DT)),
                    2 => Value::Bool(ended),
                    3 => Value::Bool(t.grounded),
                    4 => Value::Float(f64::from(t.at[1])),
                    _ => Value::Float(f64::from(t.vel[1])),
                },
            };
            match (is, &q.with) {
                (Value::Float(a), Value::Float(b)) => match q.sign {
                    "<" => a < *b,
                    ">" => a > *b,
                    "<=" => a <= *b,
                    ">=" => a >= *b,
                    "==" => a == *b,
                    _ => a != *b,
                },
                (a, b) => (a == *b) == (q.sign == "=="),
            }
        };
        self.0.iter().any(|all| all.iter().all(test))
    }
}

/// One of the stances of a kind, as the game file says it. The first one is that in which it begins.
#[derive(Clone, Debug)]
pub struct Stance {
    pub name: String,
    /// How high its body is then, if that is not its shape.
    pub low: Option<Low>,
    /// Which of `Figure::moves` plays once.
    pub act: Option<usize>,
    /// Ticks until all of it is seen.
    pub takes: u32,
    /// It lasts while this is true.
    pub when: Option<When>,
    /// What follows it, in how many ticks, and when.
    pub to: Vec<(usize, Option<u32>, When)>,
}

impl crate::world::Kind {
    /// The lower body of a thing with these fields, by the name of its stance.
    pub(crate) fn lower(&self, fields: &[Value]) -> Option<&Low> {
        let field = self.fields.iter().position(|f| f.0 == FIELD).filter(|_| !self.stances.is_empty())?;
        self.stances.iter().find(|s| matches!(fields.get(field), Some(Value::Text(n)) if *n == s.name))?.low.as_ref()
    }
}

/// The stance that a thing is in.
#[derive(Clone, Debug)]
pub(crate) struct Mood {
    pub which: usize,
    pub since: u32,
    /// How much lower its body is, and how much of that its eyes have gone down.
    pub low: Option<Low>,
    pub sunk: f32,
}

impl Thing {
    /// How much lower its eyes are now than when it stands.
    pub(crate) fn sunk(&self) -> f32 {
        self.mood.as_ref().map_or(0.0, |m| m.sunk)
    }
}

/// How somebody goes where his rules do not move him.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum By {
    /// Up and over an edge, because a rule called `climb`.
    Edge,
    /// The same, on a way of `route`.
    Link,
    Jump,
    Ladder,
}

/// A way up and over an edge, or along a link, seen from what has it.
#[derive(Clone, Debug)]
pub(crate) struct Climb {
    pub by: By,
    /// How high a jump goes over the straight line.
    high: f32,
    on: u32,
    from: [f32; 3],
    to: [f32; 3],
    pub edge: [f32; 3],
    /// It faces the wall until it is up.
    turn: f32,
    pub start: u32,
    ticks: u32,
}

impl Climb {
    /// Where it is after this tick: first up, and then forward.
    fn at(&self, tick: u32) -> [f32; 3] {
        let part = (tick + 1 - self.start) as f32 / self.ticks as f32;
        let (a, b) = (Vector::from(self.from), Vector::from(self.to));
        if self.by == By::Jump {
            return (a + (b - a) * part + Vector::Y * (4.0 * self.high * part * (1.0 - part))).into();
        }
        if self.by == By::Ladder {
            // Up before it and then over the edge, or the other way round.
            let (up, over) = ((b.y - a.y).abs(), (b - a).with_y(0.0).length());
            let along = |from: f32, long: f32| ((part * (up + over) - from) / long.max(1e-6)).clamp(0.0, 1.0);
            let [rise, on] = if b.y > a.y { [along(0.0, up), along(up, over)] } else { [along(over, up), along(0.0, over)] };
            return (a + (b - a).with_y(0.0) * on + Vector::Y * (b.y - a.y) * rise).into();
        }
        let soft = |from: f32, to: f32| {
            let t = ((part - from) / (to - from)).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let (up, on) = (soft(0.1, 0.7), soft(0.55, 1.0));
        [0, 1, 2].map(|i| self.from[i] + (self.to[i] - self.from[i]) * if i == 1 { up } else { on })
    }

    /// Along a link. What kind it is comes with how high a jump goes.
    pub fn over(on: u32, [from, to]: [Vector; 2], turn: f32, start: u32, ticks: u32, (by, high): (By, f32)) -> Self {
        Self { by, high, on, from: from.into(), to: to.into(), edge: [0.0; 3], turn, start, ticks: ticks.max(2) }
    }

    /// Whether the hands still hold the edge.
    pub fn holds(&self, tick: u32) -> bool {
        matches!(self.by, By::Edge | By::Link) && (tick - self.start) as f32 <= self.ticks as f32 * 0.6
    }
}

impl World {
    /// What others touch of a thing that has a shape.
    pub(crate) fn body_of<'a>(&'a self, shapes: &'a Shapes, i: usize) -> Option<&'a SharedShape> {
        self.things[i].solid(shapes)
    }

    /// Whether a body like this has room where the thing is.
    fn room(&self, game: &Game, i: usize, shape: &SharedShape, at: &Pose) -> bool {
        let (t, physics) = (&self.things[i], &self.physics.0);
        let solid = |_: ColliderHandle, c: &Collider| {
            let other = self.find(c.user_data as u32).map(|n| game.kinds[self.things[n].kind].body);
            c.user_data & PARTS == 0 && matches!(other, Some(Body::Fixed | Body::Moving))
        };
        let filter = QueryFilter::default().exclude_sensors().predicate(&solid).groups(game.kinds[t.kind].layer);
        let filter = t.body.map_or(filter, |b| filter.exclude_rigid_body(b));
        crate::sim::Space { physics, filter, shape: &**shape }.near(at, 0.0).iter().all(|n| n.2 > -TOUCH)
    }

    /// Brings everybody into the stance that the rules or the game file want now. Gives the kind and the stance of those that changed.
    pub(crate) fn stances(&mut self, game: &Game, shapes: &Shapes) -> Vec<(usize, usize)> {
        let (now, mut out) = (self.tick, Vec::new());
        let all: Vec<usize> = self.things.awake().filter(|i| !game.kinds[self.things[*i].kind].stances.is_empty()).collect();
        for i in all {
            let t = &self.things[i];
            let (kind, k) = (t.kind, &game.kinds[t.kind]);
            let Some(field) = k.fields.iter().position(|f| f.0 == FIELD).filter(|f| *f < t.fields.len()) else { continue };
            if !t.alive || t.limp {
                continue;
            }
            let named = |v: &Value| k.stances.iter().position(|s| matches!(v, Value::Text(n) if *n == s.name)).unwrap_or(0);
            let long = |act: usize| k.figure.as_ref().and_then(|f| f.moves.get(act)).map_or(0, |m| m.clip.ticks());
            let (mut to, mut takes) = (named(&t.fields[field]), None);
            // A game that was changed while it runs can have fewer.
            let was = t.mood.as_ref().map(|m| m.which.min(k.stances.len() - 1));
            let ended = |m: &Mood| k.stances[was.unwrap_or(0)].act.is_some_and(|a| now - m.since >= long(a));
            if let Some(m) = t.mood.as_ref().filter(|_| was == Some(to)) {
                let (own, over) = (&k.stances[to], ended(m));
                if let Some((next, slow, _)) = own.to.iter().find(|n| n.2.is_true(t, now, over)) {
                    (to, takes) = (*next, *slow);
                } else if to == 0 || own.when.is_some() || over {
                    to = k.stances.iter().position(|s| s.when.as_ref().is_some_and(|w| w.is_true(t, now, over))).unwrap_or(0);
                }
            }
            let fits = |s: usize| {
                let (Some(shape), Some(was)) = (&shapes[kind], was) else { return true };
                let [new, old] = [s, was].map(|s| k.stances[s].low.as_ref());
                new.map_or(0.0, |l| l.1) >= old.map_or(0.0, |l| l.1) || self.room(game, i, new.map_or(shape, |l| &l.0), &t.pose())
            };
            if was.is_some_and(|was| was != to) && !fits(to) {
                // Nobody stands up through a ceiling. After a roll he goes on as low as he must.
                let other = || (0..k.stances.len()).find(|s| k.stances[*s].act.is_none() && fits(*s));
                let was = was.unwrap_or(0);
                to = if t.mood.as_ref().is_some_and(ended) { other().unwrap_or(was) } else { was };
            }
            let t = &mut self.things[i];
            t.fields[field] = Value::Text(k.stances[to].name.clone());
            let new = &k.stances[to];
            let takes = if was.is_none() { 0 } else { takes.unwrap_or(new.takes) };
            if was != Some(to) {
                let sunk = t.mood.as_ref().map_or(new.low.as_ref().map_or(0.0, |l| l.1), |m| m.sunk);
                t.mood = Some(Mood { which: to, since: now, low: new.low.clone(), sunk });
                let old = was.and_then(|w| k.stances[w].act);
                t.deed = t.deed.filter(|d| Some(d.1) != old);
                t.motion.enter(to, old, takes);
                if let (Some(shape), Some(b)) = (new.low.as_ref().map(|l| &l.0).or(shapes[kind].as_ref()), t.body)
                    && let Some(c) = self.physics.0.bodies.get(b).and_then(|b| b.colliders().first().copied())
                {
                    self.physics.0.colliders[c].set_shape(shape.clone());
                }
                if let Some(act) = new.act {
                    self.begin(game, i, act, true);
                }
                if was.is_some() {
                    out.push((kind, to));
                }
            }
            if let Some(m) = &mut self.things[i].mood {
                let goal = m.low.as_ref().map_or(0.0, |l| l.1);
                m.sunk += (goal - m.sunk).clamp(-0.08, 0.08);
            }
        }
        out
    }

    /// Lets a thing do one of its movements. The same one goes on if it is under way, and another one ends it.
    pub(crate) fn begin(&mut self, game: &Game, i: usize, which: usize, stay: bool) {
        let (now, t) = (self.tick, &mut self.things[i]);
        let Some(figure) = &game.kinds[t.kind].figure else { return };
        let Some(wanted) = figure.moves.get(which) else { return };
        if wanted.layer.is_some() {
            self.begin_layer(game, i, which, 1.0);
            return;
        }
        let counts = !wanted.events.is_empty() || wanted.root.is_some();
        let goes_on = t.deed.filter(|d| d.1 == which && (d.2 || now - d.0 < wanted.clip.ticks()));
        if counts && goes_on.is_none() {
            t.motion.end();
        }
        t.deed = counts.then(|| (goes_on.map_or(now, |d| d.0), which, stay));
        t.motion.act(figure, which, stay);
    }

    /// How fast the movement that a thing does carries it in this tick, and whether it holds it up too.
    pub(crate) fn carried(&self, game: &Game, i: usize) -> Option<(Vector, bool)> {
        let t = &self.things[i];
        let (since, which, _) = t.deed.filter(|_| !t.limp)?;
        let (way, flies) = game.kinds[t.kind].figure.as_ref()?.moves.get(which)?.root.as_ref()?;
        let n = (self.tick - since) as usize;
        let by = (Vector::from(*way.get(n + 1)?) - Vector::from(way[n])) / DT;
        Some((Rotation::from_rotation_y(t.turn.to_radians()) * by, *flies))
    }

    /// Tells each hand that goes to a place where that is now. Only to be seen.
    pub(crate) fn hands(&mut self, game: &Game) {
        for i in self.things.awake().collect::<Vec<_>>() {
            let t = &self.things[i];
            let k = &game.kinds[t.kind];
            if !t.alive || k.figure.is_none() || !t.motion.reaches() && t.climb.is_none() {
                continue;
            }
            let size = t.paint.unwrap_or(k.paint).looks[3].max(0.01);
            let seen = |at: Vector| ((at - Vector::from(t.at)) / size).into();
            let held = t.climb.as_ref().filter(|c| c.holds(self.tick)).and_then(|c| {
                let edge = Vector::from(self.things[self.find(c.on)?].at) + Vector::from(c.edge);
                let side = t.pose().rotation * Vector::X;
                Some([-0.2, 0.2].map(|far| seen(edge + side * far * size)))
            });
            let goals = t.motion.hands();
            let goals = [0, 1].map(|n| {
                let to = goals[n].and_then(|(id, place)| match id {
                    Some(id) => Some(seen(self.things[self.find(id)?].pose() * Vector::from(place))),
                    None => Some(seen(place.into())),
                });
                held.map(|h| h[n]).or(to)
            });
            goals.into_iter().enumerate().for_each(|(n, to)| self.things[i].motion.hand(n, to));
        }
    }

    /// Begins to climb up what is right before a character, if its top is at most `high` above the feet and there is room for it.
    pub fn climb(&mut self, game: &Game, shapes: &Shapes, i: usize, high: f32) -> bool {
        let t = &self.things[i];
        let (Some(shape), Some(body)) = (self.body_of(shapes, i), t.body) else { return false };
        if !t.alive || t.limp || t.climb.is_some() {
            return false;
        }
        let physics = &self.physics.0;
        let solid = |_: ColliderHandle, c: &Collider| {
            let other = self.find(c.user_data as u32).map(|n| game.kinds[self.things[n].kind].body);
            c.user_data & PARTS == 0 && matches!(other, Some(Body::Fixed | Body::Moving))
        };
        let layer = game.kinds[t.kind].layer;
        let filter = QueryFilter::default().exclude_sensors().exclude_rigid_body(body).predicate(&solid).groups(layer);
        let (pose, area) = (t.pose(), shape.compute_local_aabb());
        let (feet, wide, tall) = (t.at[1] + area.mins.y, area.half_extents().z.max(area.half_extents().x), area.extents().y);
        let ahead = pose.rotation * Vector::Z;
        let middle = Vector::new(t.at[0], feet, t.at[2]);
        // What is there, and where its top is. A wall that is higher than it can reach begins above the ray.
        let top = [0.1, 0.25, 0.4].into_iter().find_map(|far| {
            let over = middle + ahead * (wide + far) + Vector::Y * (high + 0.02);
            let (c, hit) = physics.cast_ray_and_get_normal(&Ray::new(over, -Vector::Y), high + 0.02, true, filter)?;
            (hit.time_of_impact > 0.0 && hit.normal.y > 0.7).then(|| (c, over - Vector::Y * hit.time_of_impact))
        });
        let Some((c, top)) = top.filter(|t| t.1.y - feet > crate::sim::STEP) else { return false };
        let Some(on) = self.find(physics.colliders[c].user_data as u32) else { return false };
        // The side of it, just below the top, and which way that faces.
        let side = Ray::new(middle.with_y(top.y - 0.06), ahead);
        let Some((_, face)) = physics.cast_ray_and_get_normal(&side, wide + 0.5, true, filter) else { return false };
        let into = -face.normal.with_y(0.0).normalize_or_zero();
        if into.dot(ahead) < 0.6 {
            return false;
        }
        let edge = (side.origin + ahead * face.time_of_impact).with_y(top.y);
        let rise = top.y - feet + 0.02;
        let to = (edge + into * (wide + 0.12)).with_y(t.at[1] + rise);
        let up = Pose::from_parts(pose.translation + Vector::Y * (tall + rise).min(rise), pose.rotation);
        let free = ShapeCastOptions { stop_at_penetration: false, ..ShapeCastOptions::with_max_time_of_impact(rise) };
        let blocked = physics.cast_shape(&pose, Vector::Y, &**shape, free, filter).is_some_and(|h| h.1.normal1.y.abs() > 0.3);
        if blocked || !self.room(game, i, shape, &up) || !self.room(game, i, shape, &Pose::from_parts(to, pose.rotation)) {
            return false;
        }
        let base = Vector::from(self.things[on].at);
        let moves = game.kinds[t.kind].figure.as_ref().map(|f| &f.moves);
        let act = moves.and_then(|m| m.iter().position(|m| m.name == "climb"));
        let long = act.zip(moves).map_or((30.0 + 18.0 * rise) as u32, |(a, m)| m[a].clip.ticks());
        let (id, start) = (self.things[on].id, self.tick);
        let t = &mut self.things[i];
        t.turn = libm::atan2f(into.x, into.z).to_degrees();
        t.climb = Some(Climb {
            by: By::Edge,
            high: 0.0,
            on: id,
            from: (Vector::from(t.at) - base).into(),
            to: (to - base).into(),
            edge: (edge - base).into(),
            turn: t.turn,
            start,
            ticks: long.max(2),
        });
        (t.glide, t.stood, t.grounded) = (None::<Glide>, None, false);
        if let Some(act) = act {
            self.begin(game, i, act, false);
        }
        true
    }

    /// One tick of a climb. False: it does not climb, or what it climbed on is gone.
    pub(crate) fn climbs(&mut self, i: usize) -> bool {
        let Some(c) = self.things[i].climb.clone() else { return false };
        let Some(on) = self.find(c.on) else {
            self.things[i].climb = None;
            return false;
        };
        let to = Vector::from(self.things[on].at) + Vector::from(c.at(self.tick));
        let (tick, t) = (self.tick, &mut self.things[i]);
        let over = tick + 1 >= c.start + c.ticks;
        t.vel = if over { [0.0; 3] } else { ((to - Vector::from(t.at)) / DT).into() };
        (t.at, t.turn, t.motion.went) = (to.into(), c.turn, [0.0; 2]);
        (t.grounded, t.ride, t.stood) = if over {
            (true, Some(c.on).filter(|_| matches!(c.by, By::Edge | By::Link)), Some(tick))
        } else {
            (false, None, None)
        };
        if over {
            t.climb = None;
        }
        let (body, pose) = (t.body, t.pose());
        body.into_iter().for_each(|b| self.physics.place(b, pose));
        true
    }
}
