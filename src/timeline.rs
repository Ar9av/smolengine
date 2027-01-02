//! Timelines: what happens when, written in game.json. Each track holds the values that one number, color, text or the camera has
//! at some times, or the sounds, movements and rules that begin then. What a track says follows from the place on the timeline
//! alone, so that it can wait, go backward, and be skipped. They are a part of the world.

use crate::play::{Keys, TICKS_PER_SECOND};
use crate::sim::{DT, Fade, MOST_SCENE, SCENE, Shot, Sim, What, World, focus};
use crate::world::{Body, Fields, Game, Kind, LOOKS, Paint, Reader, Sound, Value, hex, linear, unknown};
use serde_json::Value as Json;

const MOST: usize = 200;
const MOST_TRACKS: usize = 50;
const MOST_KEYS: usize = 10_000;
/// Those that are under way at once, and those at their end that can still go backward.
const MOST_RUNS: usize = 1000;
/// Values that one of them can change at once, as a track can be for all things of a kind.
const MOST_STARTS: usize = 1000;
/// Rules that may run while a timeline is skipped, as they can put off others.
const MOST_SKIPPED: usize = 1000;
const LONGEST: f32 = 3600.0;

#[derive(Clone)]
pub struct Timeline {
    pub name: String,
    /// The kind whose things have it. None: it is one for the whole game.
    pub kind: Option<usize>,
    tracks: Vec<Track>,
    /// In ticks.
    long: f64,
    /// Whether it begins again at its end, and whether it goes back to its beginning before that.
    again: bool,
    back: bool,
    /// The control that skips it.
    skip: Option<usize>,
    /// Whether rules see no keys while it goes on.
    holds: bool,
}

#[derive(Clone)]
struct Track {
    /// All things of this kind, or the one thing that the timeline is for. None: something of the whole game.
    kind: Option<usize>,
    of: Part,
    keys: Vec<Key>,
}

/// What a track changes or begins.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    /// All three axes. While it is read, this becomes one track for each.
    At,
    Axis(usize),
    Turn,
    Color,
    Look(usize),
    Field(usize),
    Game(usize),
    Scene(usize),
    Shot,
    Sound,
    Act,
    Call,
}

#[derive(Clone)]
struct Key {
    at: f64,
    to: To,
    curve: Curve,
}

#[derive(Clone)]
enum To {
    /// A number, a color, or the eye of a shot and what it looks at. What is not used is 0.
    Mix([f64; 6]),
    /// So much more than it was when the timeline began.
    More(f64),
    /// What has no steps in between.
    Is(Value),
    /// The camera where the game has it.
    Free,
    /// The number of a sound, of a movement and whether that stays as it ends, or the name of a rule.
    Begin(usize, bool),
    Rule(String),
}

/// How a value gets from one key to the next.
#[derive(Clone)]
enum Curve {
    Steps,
    Straight,
    Smooth,
    In,
    Out,
    Spring,
    /// Points that it goes through: when, and how much of the way is done then. Both are 1 at the end.
    Own(Vec<[f64; 2]>),
}

const CURVES: [(&str, Curve); 6] = [
    ("smooth", Curve::Smooth),
    ("straight", Curve::Straight),
    ("steps", Curve::Steps),
    ("in", Curve::In),
    ("out", Curve::Out),
    ("spring", Curve::Spring),
];

impl Curve {
    fn part(&self, t: f64) -> f64 {
        match self {
            Self::Steps => 0.0,
            Self::Straight => t,
            Self::Smooth => t * t * (3.0 - 2.0 * t),
            Self::In => t * t,
            Self::Out => t * (2.0 - t),
            // Three swings that die away. The rest that is left at the end is taken off evenly.
            Self::Spring => 1.0 - libm::exp(-7.0 * t) * libm::cos(t * 5.0 * std::f64::consts::PI) * (1.0 - t),
            Self::Own(all) => {
                let n = all.partition_point(|p| p[0] <= t).min(all.len() - 1);
                let ([a, from], [b, to]) = (if n == 0 { [0.0; 2] } else { all[n - 1] }, all[n]);
                from + (to - from) * ((t - a) / (b - a).max(1e-9)).min(1.0)
            }
        }
    }
}

impl Track {
    fn begins(&self) -> bool {
        matches!(self.of, Part::Sound | Part::Act | Part::Call)
    }

    /// The key that comes next, at a place on the timeline.
    fn next(&self, at: f64) -> usize {
        self.keys.partition_point(|k| k.at <= at)
    }

    /// The values before and after a place, and how much of the way between them is done. `start` is what it was at the beginning.
    fn around(&self, at: f64, start: &To) -> (To, To, f64) {
        let is = |n: usize| match (&self.keys[n].to, start) {
            (To::More(more), To::Mix(was)) => To::Mix([was[0] + more, 0.0, 0.0, 0.0, 0.0, 0.0]),
            (to, _) => to.clone(),
        };
        let n = self.next(at);
        let (from, before) = if n == 0 { (0.0, start.clone()) } else { (self.keys[n - 1].at, is(n - 1)) };
        let Some(key) = self.keys.get(n) else { return (before.clone(), before, 1.0) };
        (before, is(n), key.curve.part((at - from) / (key.at - from)))
    }
}

/// One that is under way.
#[derive(Clone)]
pub(crate) struct Run {
    id: u32,
    which: usize,
    pub who: Option<u32>,
    /// Where it is on the timeline, and how many ticks of that go by in a tick.
    at: f64,
    speed: f64,
    now: Now,
    /// For each track of values the things it is for, and what these had at the beginning. A 0 is no thing.
    starts: Vec<(usize, u32, To)>,
    /// What rules put off that it called, as in `World::later`.
    pub later: Vec<(u32, u32, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Now {
    /// Nothing of it has happened yet.
    New,
    Goes,
    /// Somebody skips it. With `true` nothing of it has happened yet.
    Skips(bool),
    /// It came to its end in the last tick.
    Ends,
    /// It is only kept to go back to what was there before.
    Rests,
}

impl Now {
    fn plays(self) -> bool {
        matches!(self, Self::New | Self::Goes | Self::Skips(_))
    }
}

/// For the hash. What there was at the beginning follows from the world of that time.
pub(crate) fn hash_runs(all: &[Run]) -> String {
    all.iter().map(|r| format!("{} {:?} {} {} {:?} {:?}", r.which, r.who, r.at, r.speed, r.now, r.later)).collect()
}

impl World {
    fn run(&self, which: usize, who: Option<usize>) -> Option<usize> {
        let who = who.map(|i| self.things[i].id);
        self.runs.iter().position(|r| (r.which, r.who) == (which, who))
    }

    pub(crate) fn playing(&self, which: usize, who: Option<usize>) -> bool {
        self.run(which, who).is_some_and(|i| self.runs[i].now.plays())
    }

    /// Begins a timeline, or changes how fast one goes that is under way. With a speed below 0 it goes backward.
    pub(crate) fn begin_timeline(&mut self, game: &Game, which: usize, who: Option<usize>, speed: f64) -> Result<(), String> {
        if let Some(n) = self.run(which, who).filter(|n| self.runs[*n].now == Now::Ends) {
            self.rest(game, n);
        }
        let old = self.run(which, who);
        if let Some(run) = old.map(|i| &mut self.runs[i]).filter(|r| r.now.plays()) {
            run.speed = speed;
            return Ok(());
        }
        let t = &game.timelines[which];
        // Who ended can go back to what was there before it began.
        if let Some(run) = old.map(|i| &mut self.runs[i]).filter(|_| speed < 0.0) {
            (run.now, run.speed) = (if run.at > 0.0 { Now::Goes } else { run.now }, speed);
            return Ok(());
        }
        let mut starts = Vec::new();
        for (n, track) in t.tracks.iter().enumerate().filter(|t| !t.1.begins()) {
            let all: Vec<Option<usize>> = match (track.kind, who) {
                (None, _) => vec![None],
                (_, Some(i)) => vec![Some(i)],
                (Some(kind), None) => self.alive(kind).take(MOST_STARTS + 1).map(Some).collect(),
            };
            starts.extend(all.into_iter().map(|i| (n, i.map_or(0, |i| self.things[i].id), self.is(game, track.of, i))));
            if starts.len() > MOST_STARTS {
                return Err(format!("the timeline {} changes more than {MOST_STARTS} values at once", t.name));
            }
        }
        old.map(|i| self.runs.remove(i));
        if self.runs.len() >= MOST_RUNS {
            let rests = self.runs.iter().position(|r| r.now == Now::Rests);
            self.runs.remove(rests.ok_or_else(|| format!("{MOST_RUNS} timelines are under way already"))?);
        }
        let (at, id) = (if speed < 0.0 { t.long } else { 0.0 }, self.next_id);
        self.next_id += 1;
        let who = who.map(|i| self.things[i].id);
        self.runs.push(Run { id, which, who, at, speed, now: Now::New, starts, later: Vec::new() });
        Ok(())
    }

    pub(crate) fn skip_timeline(&mut self, which: usize, who: Option<usize>) {
        if let Some(run) = self.run(which, who).map(|i| &mut self.runs[i]).filter(|r| r.now.plays()) {
            run.now = Now::Skips(run.now == Now::New);
        }
    }

    /// Notices who skips something, and answers whether the keys are kept from the rules.
    pub(crate) fn holds(&mut self, game: &Game, keys: &Keys) -> bool {
        let mut holds = false;
        for run in self.runs.iter_mut().filter(|r| r.now.plays()) {
            let Some(t) = game.timelines.get(run.which) else { continue };
            if t.skip.and_then(|c| game.controls.get(c)).is_some_and(|c| keys.pressed.contains(&c.0)) {
                run.now = Now::Skips(run.now == Now::New);
            }
            holds |= t.holds;
        }
        holds
    }

    /// What `after` puts off belongs to the timeline whose rule asks for it, so that it is skipped with that.
    pub(crate) fn put_off(&mut self, ticks: u32, me: usize, rule: String) {
        let new = (self.tick + self.ahead + ticks, self.things[me].id, rule);
        let run = self.scene.and_then(|id| self.runs.iter_mut().find(|r| r.id == id));
        run.map_or(&mut self.later, |r| &mut r.later).push(new);
    }

    /// Everything that was put off until now, and which timeline each belongs to.
    pub(crate) fn due(&mut self) -> Vec<(Option<u32>, u32, String)> {
        let (tick, mut out) = (self.tick, Vec::new());
        let all = std::iter::once((None, &mut self.later)).chain(self.runs.iter_mut().map(|r| (Some(r.id), &mut r.later)));
        for (run, later) in all {
            let (due, still): (Vec<_>, Vec<_>) = std::mem::take(later).into_iter().partition(|l| l.0 <= tick);
            *later = still;
            out.extend(due.into_iter().map(|l| (run, l.1, l.2)));
        }
        out
    }

    /// A tick in which a menu stops the game.
    pub(crate) fn runs_wait(&mut self) {
        self.runs.iter_mut().flat_map(|r| &mut r.later).for_each(|l| l.0 += 1);
    }

    /// What a part is now.
    fn is(&self, game: &Game, of: Part, i: Option<usize>) -> To {
        let mix = |n: f64| To::Mix([n, 0.0, 0.0, 0.0, 0.0, 0.0]);
        let field = |v: &Value| match v {
            Value::Int(n) => mix(*n as f64),
            Value::Float(n) => mix(*n),
            v => To::Is(v.clone()),
        };
        let paint = |i: usize| self.things[i].paint.unwrap_or(game.kinds[self.things[i].kind].paint);
        match (of, i) {
            (Part::Axis(n), Some(i)) => mix(self.things[i].at[n].into()),
            (Part::Turn, Some(i)) => mix(self.things[i].turn.into()),
            (Part::Color, Some(i)) => To::Mix(channels(paint(i).color)),
            (Part::Look(n), Some(i)) => mix(paint(i).looks[n].into()),
            (Part::Field(n), Some(i)) => field(&self.things[i].fields[n]),
            (Part::Game(n), _) => field(&self.game[n]),
            (Part::Scene(n), _) => {
                let [a, b, c] = self.show.scene(game, n, self.tick).map(f64::from);
                To::Mix([a, b, c, 0.0, 0.0, 0.0])
            }
            (Part::Shot, _) if self.show.shot(0, self.tick).is_some() => {
                let (eye, to) = crate::picture::camera(game, self, 0, None);
                To::Mix([eye.x, eye.y, eye.z, to.x, to.y, to.z].map(f64::from))
            }
            _ => To::Free,
        }
    }

    /// Gives all that a timeline changes the values that they have at a place. What moves gets there with a speed, unless it is
    /// `put` there. `before` is the place where it was: what has no steps in between is only set when that changes.
    fn show_at(&mut self, game: &Game, run: &Run, before: Option<f64>, put: bool) {
        for (n, id, start) in &run.starts {
            let track = &game.timelines[run.which].tracks[*n];
            let (from, to, part) = track.around(run.at, start);
            let mix = |a: &[f64; 6], b: &[f64; 6]| std::array::from_fn::<f64, 6, _>(|i| a[i] + (b[i] - a[i]) * part);
            let now = match (&from, &to) {
                (To::Mix(a), To::Mix(b)) => mix(a, b),
                _ => [0.0; 6],
            };
            let crossed = before.is_none_or(|b| track.next(b) != track.next(run.at));
            let field = |slot: &mut Value| match &from {
                To::Is(v) if crossed => *slot = v.clone().like(slot),
                To::Is(_) => {}
                _ => *slot = if let Value::Int(_) = slot { Value::Int(now[0].round() as i64) } else { Value::Float(now[0]) },
            };
            match track.of {
                Part::Game(n) => field(&mut self.game[n]),
                Part::Scene(n) => {
                    let mut now = [now[0], now[1], now[2]].map(|n| n.max(0.0) as f32);
                    // 0 is no fog, which is the same as fog that is very far away.
                    if let (2, To::Mix(a), To::Mix(b)) = (n, &from, &to) {
                        let far = |v: &[f64; 6]| if v[0] == 0.0 && a[0] != b[0] { [500.0; 6] } else { *v };
                        now = [mix(&far(a), &far(b))[0].max(0.0) as f32; 3];
                    }
                    self.show.scene[n] = Some(Fade { from: now, to: now, start: 0, ticks: 0 });
                }
                Part::Shot => {
                    let end = |to: &To| {
                        let To::Mix(n) = to else { return None };
                        let n = n.map(|n| n as f32);
                        Some([[n[0], n[1], n[2]], [n[3], n[4], n[5]]])
                    };
                    let shot = Shot { from: end(&from), to: end(&to), start: 0, ticks: 0, fixed: Some(part as f32) };
                    self.show.shot = [Some(shot); 2];
                }
                of => {
                    let Some(i) = self.find(*id) else { continue };
                    let kind = &game.kinds[self.things[i].kind];
                    let t = &mut self.things[i];
                    let paint = t.paint.unwrap_or(kind.paint);
                    match of {
                        Part::Axis(n) => {
                            let to = now[0] as f32;
                            t.glide = None;
                            if put || kind.body == Body::Fixed {
                                (t.at[n], t.vel[n]) = (to, 0.0);
                            } else if kind.body == Body::Character {
                                // It walks, and somebody can stand in its way: then it does not jump to where it should be.
                                let last = track.around((run.at - run.speed).clamp(0.0, game.timelines[run.which].long), start);
                                let last =
                                    if let (To::Mix(a), To::Mix(b), part) = &last { a[0] + (b[0] - a[0]) * part } else { now[0] };
                                let most = (to - last as f32).abs() / DT * 1.5 + 0.5;
                                t.vel[n] = ((to - t.at[n]) / DT).clamp(-most, most);
                            } else {
                                // As a speed, so that a lift carries what stands on it.
                                t.vel[n] = (to - t.at[n]) / DT;
                            }
                        }
                        Part::Turn => (t.turn, t.rot) = (now[0] as f32, None),
                        Part::Color => {
                            let c = [now[0], now[1], now[2]].map(|n| n.round().clamp(0.0, 255.0) as u32);
                            t.paint = Some(Paint { color: c[0] << 16 | c[1] << 8 | c[2], ..paint });
                        }
                        Part::Look(n) => {
                            let mut paint = paint;
                            paint.looks[n] = (now[0] as f32).clamp(0.0, LOOKS[n].2);
                            t.paint = Some(paint);
                        }
                        Part::Field(n) => field(&mut t.fields[n]),
                        _ => {}
                    }
                }
            }
        }
    }

    /// Lets one go on for a tick. The keys that it came to are those of sounds, movements and rules, each with its track.
    fn go(&mut self, game: &Game, n: usize) -> Vec<(f64, usize, usize)> {
        let mut run = self.runs[n].clone();
        let t = &game.timelines[run.which];
        let (from, before, mut to) =
            if run.now == Now::New { (-1.0, None, run.at) } else { (run.at, Some(run.at), run.at + run.speed) };
        let mut came = Vec::new();
        let mut comes = |from: f64, to: f64| came.extend(t.begin(from, to));
        let forward = run.speed >= 0.0;
        let over = if forward { to >= t.long } else { to <= 0.0 };
        if forward {
            comes(from, to);
        }
        if over && t.again {
            (to, run.speed) = match (t.back, forward) {
                (true, true) => (2.0 * t.long - to, -run.speed),
                (true, false) => (-to, -run.speed),
                (false, true) => (to - t.long, run.speed),
                (false, false) => (to + t.long, run.speed),
            };
            if t.back != forward {
                comes(-1.0, to);
            }
        }
        run.at = to.clamp(0.0, t.long);
        run.now = if over && !t.again { Now::Ends } else { Now::Goes };
        self.show_at(game, &run, before, false);
        self.runs[n] = run;
        came
    }

    /// Puts all that a timeline changes where it is at a place, without the way there.
    fn put_at(&mut self, game: &Game, n: usize, at: f64) {
        let mut run = self.runs[n].clone();
        let before = std::mem::replace(&mut run.at, at);
        self.show_at(game, &run, Some(before), true);
        self.runs[n] = run;
    }

    /// What has come to its end stands still there.
    fn rest(&mut self, game: &Game, n: usize) {
        let mut run = self.runs[n].clone();
        self.show_at(game, &run, Some(run.at), true);
        // Nothing skips these any more.
        self.later.append(&mut run.later);
        run.now = Now::Rests;
        if run.starts.is_empty() {
            self.runs.remove(n);
        } else {
            self.runs[n] = run;
        }
    }
}

fn channels(color: u32) -> [f64; 6] {
    let c = |by: u32| f64::from(color >> by & 255);
    [c(16), c(8), c(0), 0.0, 0.0, 0.0]
}

impl Sim {
    /// Lets all timelines go on for a tick, after the rules, whose word counts less.
    pub(crate) fn timelines(&self) -> Result<(), String> {
        let (s, game) = (&self.shared, &self.shared.game);
        if s.world.borrow().runs.is_empty() {
            return Ok(());
        }
        {
            let w = &mut *s.world.borrow_mut();
            let mut runs = std::mem::take(&mut w.runs);
            // A game that was changed while it runs can have fewer.
            runs.retain(|r| {
                let stays = r.who.is_none_or(|id| w.find(id).is_some()) && game.timelines.get(r.which).is_some();
                if !stays {
                    w.later.extend(r.later.iter().cloned());
                }
                stays
            });
            w.runs = runs;
        }
        let all: Vec<u32> = s.world.borrow().runs.iter().filter(|r| r.now != Now::Rests).map(|r| r.id).collect();
        for id in all {
            let find = || s.world.borrow().runs.iter().position(|r| r.id == id);
            let Some(n) = find() else { continue };
            let (now, which, starts) = {
                let r = &s.world.borrow().runs[n];
                (r.now, r.which, r.starts.len())
            };
            s.steps.set(s.steps.get() + 1 + starts as u64);
            let name = &game.timelines[which].name;
            let says = |what: &str| s.log(What::Timeline(format!("timeline \"{name}\" {what}")));
            match now {
                Now::Ends => s.world.borrow_mut().rest(game, n),
                Now::Skips(new) => {
                    says("is skipped");
                    self.skip(id, new)?;
                }
                _ => {
                    if now == Now::New {
                        says("begins");
                    }
                    let came = s.world.borrow_mut().go(game, n);
                    self.rules.look(|| format!("timeline {name}"));
                    came.into_iter().try_for_each(|(_, track, key)| self.comes(id, track, key))?;
                    if find().is_some_and(|n| s.world.borrow().runs[n].now == Now::Ends) {
                        says("ends");
                    }
                }
            }
            self.rules.look(|| format!("timeline {name}"));
        }
        Ok(())
    }

    /// Runs a rule for a timeline, if that is still there.
    pub(crate) fn scene(&self, run: Option<u32>, me: usize, rule: &str) -> Result<(), String> {
        self.shared.world.borrow_mut().scene = run;
        let out = self.rules.later(me, rule);
        self.shared.world.borrow_mut().scene = None;
        out
    }

    /// Begins what one key of a timeline says.
    fn comes(&self, run: u32, track: usize, key: usize) -> Result<(), String> {
        let (s, game) = (&self.shared, &self.shared.game);
        let (track, all) = {
            let w = s.world.borrow();
            let Some(r) = w.runs.iter().find(|r| r.id == run) else { return Ok(()) };
            let track = &game.timelines[r.which].tracks[track];
            let all: Vec<u32> = match (track.kind, r.who) {
                (_, Some(id)) => vec![id],
                (Some(kind), _) => w.alive(kind).map(|i| w.things[i].id).collect(),
                _ => Vec::new(),
            };
            (track, all)
        };
        let to = &track.keys[key].to;
        if let (To::Begin(which, _), None) = (to, track.kind) {
            return s.sound(None, *which, [1.0; 2]);
        }
        for id in all {
            let Some(i) = ({ s.world.borrow().find(id) }) else { continue };
            match to {
                To::Rule(name) => self.scene(Some(run), i, name)?,
                To::Begin(which, stay) if track.of == Part::Act => {
                    let kind = s.world.borrow().things[i].kind;
                    s.world.borrow_mut().begin(game, i, *which, *stay);
                    let name = game.kinds[kind].figure.as_ref().map_or("", |f| &f.moves[*which].name);
                    s.log(What::Act(kind, name.into()));
                }
                To::Begin(which, _) => s.sound(Some(i), *which, [1.0; 2])?,
                _ => {}
            }
        }
        Ok(())
    }

    /// Brings the world to where it would be at the end of a timeline: all its rules that did not run yet run now, in their order,
    /// with what they put off until then, each once. What they put off for later comes as much sooner.
    fn skip(&self, id: u32, new: bool) -> Result<(), String> {
        let (s, game) = (&self.shared, &self.shared.game);
        let run = || s.world.borrow().runs.iter().position(|r| r.id == id);
        let Some(n) = run() else { return Ok(()) };
        let (which, begun, speed) = {
            let r = &s.world.borrow().runs[n];
            (r.which, r.at, if r.speed == 0.0 { 1.0 } else { r.speed })
        };
        let t = &game.timelines[which];
        let end = if speed < 0.0 { 0.0 } else { t.long };
        // One that is under way would have come a step further in this tick.
        let first = u32::from(!new);
        let ticks = |at: f64| (((at - begun) / speed).ceil() as u32).saturating_sub(first);
        let (long, now) = (ticks(end), s.world.borrow().tick);
        // Sounds and movements that end by themselves are over by then.
        let stays = |(_, track, key): &(f64, usize, usize)| match &t.tracks[*track].keys[*key].to {
            To::Begin(which, _) if t.tracks[*track].of == Part::Sound => game.sounds[*which].loops,
            To::Begin(_, stay) => *stay,
            _ => true,
        };
        let mut keys = if speed < 0.0 { Vec::new() } else { t.begin(if new { -1.0 } else { begun }, t.long) };
        keys.retain(stays);
        let (mut next, mut many) = (0, 0);
        while let Some(n) = run() {
            let rule = {
                let w = &mut *s.world.borrow_mut();
                let waits = w.runs[n].later.iter().enumerate().map(|(i, l)| (l.0.saturating_sub(now), i)).min();
                let key = keys.get(next).map(|k| (ticks(k.0), k.0));
                let waits = waits.filter(|l| l.0 <= long && key.is_none_or(|k| l.0 <= k.0));
                let (at, rule) = match (waits, key) {
                    (Some((ahead, i)), _) => {
                        w.ahead = ahead;
                        (begun + (f64::from(ahead + first) - 1.0) * speed, Some(w.runs[n].later.remove(i)))
                    }
                    (None, Some(k)) => {
                        w.ahead = k.0;
                        (k.1, None)
                    }
                    (None, None) => break,
                };
                w.put_at(game, n, at.clamp(0.0, t.long));
                rule
            };
            self.rules.look(|| format!("timeline {}", t.name));
            if let Some((_, me, rule)) = rule {
                let me = s.world.borrow().find(me);
                me.map_or(Ok(()), |me| self.scene(Some(id), me, &rule))?;
            } else {
                self.comes(id, keys[next].1, keys[next].2)?;
                next += 1;
            }
            many += 1;
            if many > MOST_SKIPPED {
                return Err(format!("game.rhai: skipping the timeline {} runs more than {MOST_SKIPPED} rules", t.name));
            }
        }
        let n = run();
        let w = &mut *s.world.borrow_mut();
        w.ahead = 0;
        if let Some(n) = n {
            w.put_at(game, n, end);
            w.runs[n].later.iter_mut().for_each(|l| l.0 = l.0.saturating_sub(long).max(now + 1));
            w.rest(game, n);
        }
        Ok(())
    }
}

/// What the names in a timeline can mean.
pub(crate) struct Known<'a> {
    pub kinds: &'a [Kind],
    pub fields: &'a Fields,
    pub sounds: &'a [Sound],
    pub controls: &'a [(String, Vec<String>)],
}

/// Which of these a name is.
fn pick(what: &str, name: &str, all: &[&str]) -> Result<usize, String> {
    all.iter().position(|a| *a == name).ok_or_else(|| unknown(what, name, all.iter().copied()))
}

/// What a track of a thing can be about, besides its looks and its fields.
const TRACKS: [&str; 9] = ["at", "x", "y", "z", "turn", "color", "sound", "act", "call"];

impl Known<'_> {
    /// What a track is about, by its name.
    fn track(&self, name: &str, kind: Option<usize>) -> Result<(Option<usize>, Part), String> {
        let (kind, name) = match (kind, name.split_once('.')) {
            (Some(kind), _) => (kind, name),
            (None, None) if name == "shot" => return Ok((None, Part::Shot)),
            (None, None) if name == "sound" => return Ok((None, Part::Sound)),
            (None, None) => {
                return Err(
                    "write \"shot\", \"sound\" or a name with a dot, like \"game.score\", \"look.fog\" or \"door.y\"".into()
                );
            }
            (None, Some(("game", field))) => return Ok((None, Part::Game(pick("game field", field, &names(self.fields))?))),
            (None, Some(("look", look))) => return Ok((None, Part::Scene(pick("look", look, &SCENE)?))),
            (None, Some((of, part))) => {
                let all: Vec<&str> = self.kinds.iter().map(|k| k.name.as_str()).collect();
                (pick("kind", of, &all)?, part)
            }
        };
        let k = &self.kinds[kind];
        let all = [&TRACKS[..], &LOOKS.map(|l| l.0), &names(&k.fields)].concat();
        let part = match pick(&format!("track for {}", k.name), name, &all)? {
            0 => Part::At,
            n @ 1..=3 => Part::Axis(n - 1),
            4 => Part::Turn,
            5 => Part::Color,
            6 => Part::Sound,
            7 => Part::Act,
            8 => Part::Call,
            n if n < TRACKS.len() + LOOKS.len() => Part::Look(n - TRACKS.len()),
            n => Part::Field(n - TRACKS.len() - LOOKS.len()),
        };
        match (part, k.body) {
            (Part::At | Part::Axis(_) | Part::Turn, Body::Dynamic | Body::Soft) => {
                Err(format!("{} is moved by the physics: give it the body \"moving\" for this", k.name))
            }
            (Part::At | Part::Axis(1), Body::Character) => {
                Err("a \"character\" stands on the ground: move it with \"x\" and \"z\"".into())
            }
            (Part::Act, _) if k.figure.is_none() => Err(format!("{} has no \"model\" with movements", k.name)),
            _ => Ok((Some(kind), part)),
        }
    }

    /// What a track says at one key. `value` is the same as a field holds it.
    fn to(&self, kind: Option<usize>, of: Part, v: &Json, value: Value) -> Result<To, String> {
        let k = kind.map_or(&self.kinds[0], |k| &self.kinds[k]);
        let most = match of {
            Part::Scene(n) => MOST_SCENE[n],
            Part::Look(n) => LOOKS[n].2,
            _ => 1e6,
        };
        let old = match of {
            Part::Game(n) => Some(&self.fields[n]),
            Part::Field(n) => Some(&k.fields[n]),
            _ => None,
        };
        let text = v.as_str().unwrap_or("");
        match of {
            Part::Color | Part::Scene(0 | 1 | 7) => {
                let color = hex(text).ok_or("needs a color like \"#ff8a3d\"")?;
                let [a, b, c] = linear(color).map(f64::from);
                return Ok(To::Mix(if of == Part::Color { channels(color) } else { [a, b, c, 0.0, 0.0, 0.0] }));
            }
            Part::Shot if v.is_null() => return Ok(To::Free),
            Part::Shot => {
                let n: Vec<f64> =
                    v.as_array().into_iter().flatten().filter_map(Json::as_f64).filter(|n| n.abs() <= 1e6).collect();
                let n = <[f64; 6]>::try_from(n).ok().filter(|n| (0..3).any(|i| (n[i] - n[i + 3]).abs() >= 0.1));
                let says = "needs where the camera is and what it looks at, [x, y, z, tx, ty, tz], or null for the player";
                return Ok(To::Mix(n.ok_or(says)?));
            }
            Part::Sound => {
                let all: Vec<&str> = self.sounds.iter().map(|s| s.name.as_str()).collect();
                return Ok(To::Begin(pick("sound", text, &all)?, false));
            }
            Part::Act => {
                let all: Vec<&str> = k.figure.iter().flat_map(|f| &f.moves).map(|m| m.name.as_str()).collect();
                return Ok(To::Begin(pick("movement", text, &all)?, false));
            }
            Part::Call => return Ok(To::Rule(text.chars().take(100).collect())),
            _ => {}
        }
        if let Some((name, old)) = old.filter(|f| !matches!(f.1, Value::Int(_) | Value::Float(_))) {
            old.accepts(&value)?;
            if let Part::Field(_) = of {
                k.has_stance(name, &value)?;
            }
            return Ok(To::Is(value));
        }
        let more = text.strip_prefix('+').or(text.strip_prefix('-')).and_then(|t| t.parse::<f64>().ok());
        if let (Some(n), false) = (more.filter(|n| (0.0..=1e6).contains(n)), matches!(of, Part::Scene(_))) {
            return Ok(To::More(if text.starts_with('-') { -n } else { n }));
        }
        let least = if most == 1e6 { -most } else { 0.0 };
        let n = v.as_f64().filter(|n| (f64::from(least)..=f64::from(most)).contains(n));
        let n = n.ok_or_else(|| format!("needs a number from {least} to {most}, or \"+2\" for 2 more than at the beginning"))?;
        Ok(To::Mix([if of == Part::Scene(6) { f64::from(focus(n as f32)) } else { n }, 0.0, 0.0, 0.0, 0.0, 0.0]))
    }
}

fn names(all: &Fields) -> Vec<&str> {
    all.iter().map(|f| f.0.as_str()).collect()
}

fn curve(v: &Json) -> Result<Curve, String> {
    if let Some(name) = v.as_str() {
        return Ok(CURVES[pick("curve", name, &CURVES.map(|c| c.0))?].1.clone());
    }
    let mut points: Vec<[f64; 2]> = Vec::new();
    for p in v.as_array().into_iter().flatten().take(33) {
        let [t, way] = [0, 1].map(|n| p.get(n).and_then(Json::as_f64).unwrap_or(99.0));
        let fits = (0.0..=1.0).contains(&t) && way.abs() <= 10.0 && points.last().is_none_or(|l| l[0] < t);
        points.push(if fits { [t, way] } else { [99.0; 2] });
    }
    if points.len() > 32 || points.iter().any(|p| p[0] > 1.0) || points.last() != Some(&[1.0, 1.0]) {
        return Err(
            "a curve is a name like \"spring\", or up to 32 points [time, part of the way], like [[0.5, 1.2], [1, 1]]".into()
        );
    }
    Ok(Curve::Own(points))
}

impl std::fmt::Debug for Timeline {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.name)
    }
}

impl Timeline {
    /// The sounds, movements and rules after one place and up to another, in their order: when, in which track, and which key.
    fn begin(&self, from: f64, to: f64) -> Vec<(f64, usize, usize)> {
        let mut all: Vec<(f64, usize, usize)> = Vec::new();
        for (n, track) in self.tracks.iter().enumerate().filter(|t| t.1.begins()) {
            for k in track.next(from)..track.next(to) {
                let at = track.keys[k].at;
                all.insert(all.partition_point(|a| a.0 <= at), (at, n, k));
            }
        }
        all
    }

    /// The rules that it calls, of which kind each.
    pub(crate) fn calls(&self) -> impl Iterator<Item = (usize, &str)> {
        let keys = self.tracks.iter().flat_map(|t| t.keys.iter().map(move |k| (t.kind, &k.to)));
        keys.filter_map(|(kind, to)| if let To::Rule(name) = to { Some((kind?, name.as_str())) } else { None })
    }
}

impl Reader {
    /// The timelines of a kind, or those of the whole game.
    pub(crate) fn timelines(&mut self, at: &str, v: Option<&Json>, kind: Option<usize>, known: &Known, out: &mut Vec<Timeline>) {
        for (name, v) in self.object(at, v, &[]) {
            let (at, before) = (format!("{at}.{name}"), self.said.len());
            let mut t = Timeline {
                name: name.to_string(),
                kind,
                tracks: Vec::new(),
                long: 0.0,
                again: v.get("loop").is_some_and(|l| l == true || l == "back"),
                back: v.get("loop").is_some_and(|l| l == "back"),
                skip: None,
                holds: v.get("holds").is_some_and(|h| h == true),
            };
            for (name, v) in self.object(&at, Some(v), &[]) {
                let at = format!("{at}.{name}");
                match name {
                    "loop" if v.is_boolean() || v == "back" => {}
                    "loop" => self.say(&at, "must be true, or \"back\" to go back and forth"),
                    "holds" if v.is_boolean() => {}
                    "holds" => self.say(&at, "must be true or false: whether rules see no keys until it ends"),
                    "skip" => {
                        let all: Vec<&str> = known.controls.iter().map(|c| c.0.as_str()).collect();
                        match pick("control", v.as_str().unwrap_or(""), &all) {
                            Ok(control) => t.skip = Some(control),
                            Err(e) => self.say(&at, e),
                        }
                    }
                    _ => self.track(&at, name, v, known, &mut t),
                }
            }
            t.long = t.tracks.iter().filter_map(|t| t.keys.last()).fold(0.0, |long, k| k.at.max(long));
            if t.tracks.is_empty() && self.said.len() == before {
                self.say(&at, "needs a track, like \"y\": [2, \"+3\"] in a kind, or \"game.score\": [[0, 0], [2, 100]]");
            } else if t.again && t.long == 0.0 {
                self.say(&at, "needs a time above 0 to loop");
            }
            out.push(t);
        }
        if out.len() > MOST || out.iter().flat_map(|t| &t.tracks).map(|t| t.keys.len()).sum::<usize>() > MOST_KEYS {
            self.say(at, format!("a game can have up to {MOST} timelines, with {MOST_KEYS} keys in all"));
        }
    }

    fn track(&mut self, at: &str, name: &str, v: &Json, known: &Known, t: &mut Timeline) {
        let (kind, of) = match known.track(name, t.kind) {
            Ok(all) => all,
            Err(e) => return self.say(at, e),
        };
        // One key can stand alone.
        let keys = match v.as_array().map(Vec::as_slice) {
            Some([first, ..]) if first.is_number() => std::slice::from_ref(v),
            Some(keys @ [_, ..]) => &keys[..keys.len().min(MOST_KEYS)],
            _ => return self.say(at, "must be [seconds, value], or a list of these"),
        };
        for n in 0..if of == Part::At { 3 } else { 1 } {
            let (mut all, mut last) = (Vec::new(), -1.0);
            for (i, key) in keys.iter().enumerate() {
                let at = format!("{at}[{i}]");
                match self.key(
                    &at,
                    kind,
                    if of == Part::At { Part::Axis(n) } else { of },
                    key,
                    (of == Part::At).then_some(n),
                    known,
                ) {
                    Ok(key) if key.at > last => {
                        last = key.at;
                        all.push(key);
                    }
                    Ok(_) => self.say(&at, "must be in the order of time, each at least a tick (1/60 second) after the last"),
                    Err(e) => self.say(&at, e),
                }
            }
            t.tracks.push(Track { kind, of: if of == Part::At { Part::Axis(n) } else { of }, keys: all });
        }
        if t.tracks.len() > MOST_TRACKS {
            self.say(at, format!("one timeline has up to {MOST_TRACKS} tracks"));
        }
    }

    /// `n`: which part of the value this is about.
    fn key(
        &mut self,
        at: &str,
        kind: Option<usize>,
        of: Part,
        key: &Json,
        n: Option<usize>,
        known: &Known,
    ) -> Result<Key, String> {
        let v = key.get(1).filter(|_| key.get(3).is_none()).ok_or("must be [seconds, value] or [seconds, value, curve]")?;
        let v = n.map_or(Some(v), |n| v.get(n)).ok_or("needs [x, y, z]")?;
        let time = key[0].as_f64().filter(|t| (0.0..=f64::from(LONGEST)).contains(t));
        let time = time.ok_or_else(|| format!("must begin with a time from 0 to {LONGEST} seconds"))?;
        let value = if matches!(of, Part::Game(_) | Part::Field(_)) { self.value(at, v) } else { Value::Int(0) };
        let mut to = known.to(kind, of, v, value)?;
        let mut how = Curve::Smooth;
        match (key.get(2), &mut to) {
            (None, _) => {}
            (Some(stays), To::Begin(_, stay)) if of == Part::Act && stays.is_boolean() => *stay = stays == true,
            (Some(v), To::Mix(_) | To::More(_) | To::Free) => how = curve(v)?,
            _ => return Err("has no steps in between, so leave out the curve".into()),
        }
        Ok(Key { at: (time * f64::from(TICKS_PER_SECOND)).round(), to, curve: how })
    }
}
