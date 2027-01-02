//! Checking a game and playing it without pictures. Everything here works on text, so it runs anywhere.

use crate::audio::Ears;
use crate::describe::{describe, point};
use crate::links::MOST_ASKED;
use crate::picture::{Extra, Picture, Shapes, many};
use crate::play::{Inputs, TICKS_PER_SECOND};
use crate::rooms::Hearing;
use crate::rules::{GONE, MOST_EVENTS};
use crate::sim::{Event, Over, Sim, Thing, What, World};
use crate::world::{Game, Reader, unknown};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// Ticks to wait for `until` after the last key, unless the play says otherwise.
const PATIENCE: u32 = 600;
/// The most places of the player in a report.
const MOST_PLACES: usize = 40;
/// Half an hour. A longer play is a typo.
pub(crate) const LONGEST: u32 = 30 * 60 * TICKS_PER_SECOND;
/// Holding a key this long without moving counts as stuck.
const STUCK: u32 = TICKS_PER_SECOND;

/// What to press, when to stop, and what must be true then.
#[derive(Clone, Debug, Default)]
pub struct Play {
    pub input: String,
    /// These must become true in turn. The play stops at the last one.
    pub until: Vec<String>,
    /// Must be true after every tick.
    pub stay: Option<String>,
    pub expect: Vec<String>,
    pub seed: u64,
    pub level: Option<String>,
    pub ticks: Option<u32>,
    /// What was kept from an earlier game, as JSON.
    pub saved: Option<String>,
}

impl Play {
    /// Reads a file from the `plays` folder.
    pub fn parse(file: &str, json: &str) -> Result<Self, Vec<String>> {
        let (mut r, root) = Reader::open(file, json)?;
        r.only(&root, &["input", "until", "while", "expect", "seed", "level", "ticks", "saved"]);
        let mut whole = |key: &str, most: u64| {
            let v = root.get(key)?;
            let n = v.as_u64().filter(|n| *n <= most);
            if n.is_none() {
                r.say(key, format!("must be a whole number from 0 to {most}"));
            }
            n
        };
        let (seed, ticks) = (whole("seed", u64::MAX).unwrap_or(1), whole("ticks", LONGEST.into()));
        let mut text = |key: &str| root.get(key).map(|v| r.text(key, Some(v)).to_string());
        let (stay, level) = (text("while"), text("level"));
        // An empty text means pressing nothing, which is a fair thing to test.
        let input = match root.get("input") {
            None => String::new(),
            Some(v) => v.as_str().map(str::to_string).unwrap_or_else(|| {
                r.say("input", "must be text, like \"hold right 3s; tap jump 45\"");
                String::new()
            }),
        };
        let expect: Vec<String> =
            r.list("expect", root.get("expect")).iter().map(|v| r.text("expect", Some(v)).to_string()).collect();
        // One goal, or a list of them.
        let until: Vec<String> = match root.get("until") {
            Some(v) if !v.is_array() => vec![r.text("until", Some(v)).to_string()],
            list => r.list("until", list).iter().map(|v| r.text("until", Some(v)).to_string()).collect(),
        };
        let saved = root.get("saved").map(|v| v.to_string());
        if until.is_empty() && expect.is_empty() {
            r.say("expect", "this or \"until\" is needed, or the play passes whatever happens");
        }
        r.finish(Self { input, until, stay, expect, seed, level, ticks: ticks.map(|t| t as u32), saved })
    }
}

impl Play {
    /// The world before the first tick.
    pub fn begin(&self, game: &Rc<Game>) -> Result<Sim, Vec<String>> {
        let sim = Sim::new(game, self.seed, level(game, self.level.as_deref())?)?;
        let wrong = self.saved.as_ref().map(|s| sim.put(s)).unwrap_or_default();
        if wrong.is_empty() { Ok(sim) } else { Err(wrong) }
    }

    /// The file for the `plays` folder.
    pub fn json(&self) -> String {
        let quoted = |t: &String| serde_json::Value::from(t.as_str()).to_string();
        let mut parts = vec![format!("\"input\": {}", quoted(&self.input))];
        parts.extend(self.level.iter().map(|l| format!("\"level\": {}", quoted(l))));
        parts.extend(Some(self.seed).filter(|s| *s != 1).map(|s| format!("\"seed\": {s}")));
        parts.extend(self.ticks.map(|t| format!("\"ticks\": {t}")));
        parts.extend(self.saved.iter().map(|s| format!("\"saved\": {s}")));
        parts.extend(self.stay.iter().map(|s| format!("\"while\": {}", quoted(s))));
        let list = |all: &[String]| format!("[{}]", all.iter().map(quoted).collect::<Vec<_>>().join(", "));
        match &self.until[..] {
            [] => {}
            [one] => parts.push(format!("\"until\": {}", quoted(one))),
            all => parts.push(format!("\"until\": {}", list(all))),
        }
        if !self.expect.is_empty() {
            parts.push(format!("\"expect\": {}", list(&self.expect)));
        }
        format!("{{ {} }}\n", parts.join(", "))
    }
}

/// How a play went.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// One line: `won at tick 212 (3.5 s)`.
    pub result: String,
    /// Why the play failed. Empty means it passed.
    pub failures: Vec<String>,
    /// Things that are allowed but usually not meant.
    pub notes: Vec<String>,
    /// What happened, one line each.
    pub story: Vec<String>,
    /// The game's fields at the end, and where the player is.
    pub last: Vec<(String, String)>,
    /// The world at the end, in words.
    pub end: String,
    pub hash: u64,
    /// The tick at which it stopped.
    pub ticks: u32,
    /// The most that any one tick needed.
    pub draws: usize,
    pub triangles: usize,
    pub script: u64,
}

pub(crate) fn seconds(tick: u32) -> String {
    format!("tick {tick} ({:.1} s)", f64::from(tick) / f64::from(TICKS_PER_SECOND))
}

/// Keeps the player's longest stretch of pressing keys and going nowhere.
struct Walk {
    id: u32,
    kind: usize,
    from: [f32; 3],
    now: [f32; 3],
    still: (u32, [f32; 3]),
    longest: (u32, u32, [f32; 3]),
}

/// A character off the ground.
struct Flight {
    tick: u32,
    from: [f32; 3],
    top: f32,
    /// `None` when it walked off.
    up: Option<&'static str>,
    /// The closest it came to ground it had not been on: what and where that is, how far away, and the feet above its top.
    near: Option<(String, f32, f32)>,
}

/// Jumps and falls of one character, in words.
#[derive(Default)]
struct Flights {
    now: Option<Flight>,
    /// Its id, place, speed, and whether it stood.
    was: Option<(u32, [f32; 3], [f32; 3], bool)>,
    /// Everything it stood on so far.
    known: BTreeSet<u32>,
    said: Vec<String>,
}

impl Flights {
    /// Looks at the character after each tick. `None` when there is none any more.
    fn see(&mut self, sim: &Sim, i: Option<usize>) {
        let (w, game) = (sim.world(), &sim.shared.game);
        let Some(i) = i else { return self.end("then it was gone") };
        // The tick that just ran, as in the times of the keys.
        let (t, now) = (&w.things[i], w.tick - 1);
        let was = self.was.replace((t.id, t.at, t.vel, t.grounded));
        self.known.extend(t.ride);
        let Some((_, before, speed, stood)) = was.filter(|was| was.0 == t.id) else {
            return self.end("then it was gone or the level changed");
        };
        let apart = |a: [f32; 3], b: [f32; 3]| (0..3).map(|n| (a[n] - b[n]).powi(2)).sum::<f32>().sqrt();
        // Further than its speed explains, with room for a lift below it. Landing ends the speed, so the one before counts too.
        let gravity = game.gravity / TICKS_PER_SECOND as f32;
        let fastest = (apart(t.vel, [0.0; 3]).max(apart(speed, [0.0; 3]) + gravity) + 30.0) / TICKS_PER_SECOND as f32;
        if apart(t.at, before) > fastest + 0.5 {
            self.end("then a rule put it somewhere else");
            if !t.grounded {
                self.now = Some(Flight { tick: now, from: t.at, top: t.at[1], up: Some("was put in the air"), near: None });
            }
            return;
        }
        if stood && !t.grounded {
            self.now = Some(Flight { tick: now, from: before, top: before[1], up: None, near: None });
        }
        let Some(f) = &mut self.now else { return };
        if f.up.is_none() && !t.grounded && t.vel[1] > 0.0 {
            // Also just after the edge. Without `jump`, a rule threw it.
            f.up = Some(if t.jumped == Some(now) { "jumped" } else { "went up" });
            (f.tick, f.from, f.top) = (now, before, before[1]);
        }
        f.top = f.top.max(t.at[1]);
        if !t.grounded {
            let close = w.closest_ground(game, &sim.shared.shapes, i, &self.known);
            if let Some((n, gap, above)) = close.filter(|c| f.near.as_ref().is_none_or(|n| c.1 < n.1)) {
                f.near = Some((format!("{} at {}", game.kinds[w.things[n].kind].name, point(w.things[n].at)), gap, above));
            }
            return;
        }
        let on = t.ride.and_then(|id| w.find(id)).map_or("the ground", |o| &game.kinds[w.things[o].kind].name);
        let far = apart([t.at[0], 0.0, t.at[2]], [f.from[0], 0.0, f.from[2]]);
        // A step down is not worth a line, nor is a new start just above the ground.
        if f.up.is_some_and(|up| !up.starts_with("was put")) || now - f.tick >= 6 {
            let height = round(t.at[1] - f.from[1]);
            let end = match height {
                h if h.abs() < 0.05 => String::new(),
                h if h > 0.0 => format!(", {h} higher"),
                h => format!(", {} lower", -h),
            };
            self.said.push(format!("{}, crossed {}, landed on {on} at tick {}{end}", f.start(), round(far), now));
        }
        self.now = None;
    }

    /// The flight stops without a landing.
    fn end(&mut self, how: &str) {
        let Some(f) = self.now.take() else { return };
        let near = f.near.as_ref().map_or(String::new(), |(what, gap, above)| {
            let side = if *above < 0.0 { "below" } else { "above" };
            let how = if *gap < 0.05 { format!("it hit {what}") } else { format!("it came within {} of {what}", round(*gap)) };
            format!("; {how} with the feet {} {side} its top", round(above.abs()))
        });
        self.said.push(format!("{}, never landed, {how}{near}", f.start()));
    }

    /// The first ones and the last ones.
    fn lines(mut self, name: &str) -> Vec<String> {
        self.end("then the play ended");
        if self.said.len() > 12 {
            let hidden = self.said.len() - 12;
            self.said.splice(6..6 + hidden, [format!("(and {hidden} more jumps and falls here)")]);
        }
        self.said.iter().map(|s| format!("{name} {s}")).collect()
    }
}

impl Flight {
    fn start(&self) -> String {
        let at = point(self.from);
        if let Some(up) = self.up {
            format!("{up} at tick {} from {at}: rose {}", self.tick, round(self.top - self.from[1]))
        } else {
            format!("left the ground at tick {} from {at} without a jump", self.tick)
        }
    }
}

fn round(n: f32) -> f32 {
    (n * 100.0).round() / 100.0
}

/// The number of a level, or of the first one.
pub(crate) fn level(game: &Game, name: Option<&str>) -> Result<usize, Vec<String>> {
    let Some(name) = name else { return Ok(game.first) };
    let known = game.levels.iter().map(|l| l.0.as_str());
    known.clone().position(|l| l == name).ok_or_else(|| vec![unknown("level", name, known)])
}

/// Reads a question that can also be "over".
pub(crate) fn question(sim: &Sim, text: &str) -> Result<rhai::AST, String> {
    sim.rules.question(if text == "over" { "won || lost != \"\"" } else { text })
}

/// Plays a game from its start. An error means the play itself could not be read.
pub fn play(game: &Rc<Game>, play: &Play) -> Result<Report, Vec<String>> {
    play_seen(game, play, &mut |_| {})
}

/// The same, and shows the world to `see` at the start and after each tick.
pub fn play_seen(game: &Rc<Game>, play: &Play, see: &mut dyn FnMut(&World)) -> Result<Report, Vec<String>> {
    let input = Inputs::of(game, &play.input)?;
    let sim = play.begin(game)?;
    let ask = |what: &str, text: &String| question(&sim, text).map_err(|e| vec![format!("{what}: {e}")]);
    let until = play.until.iter().map(|text| ask("until", text)).collect::<Result<Vec<_>, _>>()?;
    let stay = play.stay.as_ref().map(|text| Ok::<_, Vec<String>>((text, ask("while", text)?))).transpose()?;
    let questions: Vec<_> = play.expect.iter().map(|text| (text, sim.rules.question(text))).collect();
    let wrong: Vec<String> = questions.iter().filter_map(|q| q.1.as_ref().err()).map(|e| format!("expect: {e}")).collect();
    if !wrong.is_empty() {
        return Err(wrong);
    }
    let last = play.ticks.unwrap_or(input.end().saturating_add(if until.is_empty() { TICKS_PER_SECOND } else { PATIENCE }));
    if last > LONGEST {
        return Err(vec![format!("this play lasts {}, the limit is {}", seconds(last), seconds(LONGEST))]);
    }

    let mut r = Report::default();
    let triangles: Vec<usize> = game
        .kinds
        .iter()
        .map(|k| {
            // About as many as a piece of a wall or of a pane has.
            if k.of.is_some() { 60 } else { k.drawn().indices.len() / 3 }
        })
        .collect();
    // Of a large world only a part is drawn. To find out which costs too much to do it on every tick.
    let large = many(game);
    let modelled = game.kinds.iter().any(|k| k.model.is_some() && k.far.is_none());
    let mut shapes = None;
    let mut wanted = (0, 0);
    let mut drawn = |w: &World| {
        if !large {
            let shown: Vec<usize> = w.things.iter().filter(|t| t.alive && triangles[t.kind] > 0).map(|t| t.kind).collect();
            let sum = shown.iter().map(|k| triangles[*k]).sum::<usize>();
            // Models have simpler versions, and if it is too much everything else has too.
            if sum <= game.budget.triangles && !modelled {
                return (shown.iter().collect::<BTreeSet<_>>().len(), sum);
            }
        }
        if (large || modelled) && !w.tick.is_multiple_of(TICKS_PER_SECOND) {
            return (0, 0);
        }
        let shapes = shapes.get_or_insert_with(|| {
            let mut new = Shapes::new(game);
            new.counting = true;
            new
        });
        let picture = Picture::new(game, shapes, w, (1280, 720), &Extra::default());
        wanted = wanted.max((picture.wanted, w.tick));
        picture.count(shapes)
    };
    // The start is drawn too, before any rule can remove something. The first tick compares this with the budget.
    (r.draws, r.triangles) = drawn(&sim.world());
    let watch =
        |t: &Thing, tick| Walk { id: t.id, kind: t.kind, from: t.at, now: t.at, still: (tick, t.at), longest: (0, 0, t.at) };
    let player = |w: &World| w.player(game).map(|t| watch(t, w.tick));
    let mut walk = player(&sim.world());
    let mut flights = Flights::default();
    let changes = input.changes();
    let (mut path, mut whose) = (Vec::new(), walk.as_ref().map(|k| k.id));
    see(&sim.world());
    let mut heard = (BTreeMap::new(), Hearing::default());
    let mut reached = 0;
    let mut lost_things = BTreeSet::new();
    // For a kind and what it carries: in how many looks the other hand was not there, the first tick of that, and how far it was.
    let (mut looks, mut misses) = (0, BTreeMap::<(usize, usize), (u32, u32, f32)>::new());
    while (until.is_empty() || reached < until.len()) && sim.world().over.is_none() && sim.world().tick < last {
        let tick = sim.world().tick;
        let keys = input.keys(tick);
        let pressing = !keys.held.is_empty();
        if let Err(e) = sim.step(keys) {
            r.failures.push(e);
            break;
        }
        // Questions run script too, so this must be read before `until` asks one.
        let steps = sim.shared.steps.get();
        if let Some((text, stay)) = &stay
            && !sim
                .rules
                .is_true(stay)
                .or_else(|e| if e == GONE { Ok(false) } else { Err(vec![format!("while: `{text}`: {e}")]) })?
        {
            r.failures.push(format!("while: `{text}` is false at {}: {}", seconds(sim.world().tick), sim.rules.parts(text)));
        }
        while let Some(next) = until.get(reached).filter(|_| r.failures.is_empty()) {
            match sim.rules.is_true(next) {
                Ok(true) => reached += 1,
                Ok(false) => break,
                // It may come later, or in another level.
                Err(e) if e == GONE => break,
                Err(e) => r.failures.push(format!("until: `{}`: {e}", play.until[reached])),
            }
        }
        let w = sim.world();
        see(&w);
        listen(game, &sim, &sim.shared.events.borrow(), tick, &mut heard);
        for t in w.things.awake().map(|i| &w.things[i]) {
            if t.at[1] < -1000.0 && lost_things.insert(t.kind) {
                r.notes.push(format!("a {} fell out of the world at {}", game.kinds[t.kind].name, seconds(w.tick)));
            }
        }
        if w.tick.is_multiple_of(10) {
            looks += 1;
            for t in w.things.awake().map(|i| &w.things[i]).filter(|t| t.alive && !t.limp) {
                for (item, far) in game.kinds[t.kind].figure.iter().flat_map(|f| f.misses(&t.motion)) {
                    let m = misses.entry((t.kind, item)).or_insert((0, w.tick, 0.0));
                    (m.0, m.2) = (m.0 + 1, m.2.max(far));
                }
            }
        }
        let entered = sim.shared.events.borrow().last().is_some_and(|e| e.tick + 1 == w.tick && matches!(e.what, What::Level(_)));
        walk = match walk.take().filter(|_| !entered) {
            None => player(&w),
            Some(mut k) => match w.find(k.id).map(|i| &w.things[i]) {
                Some(t) => {
                    k.now = t.at;
                    if !pressing || (0..3).any(|n| (t.at[n] - k.still.1[n]).abs() > 0.05) {
                        k.still = (w.tick, t.at);
                    }
                    if w.tick - k.still.0 > k.longest.1 - k.longest.0 {
                        k.longest = (k.still.0, w.tick, t.at);
                    }
                    Some(k)
                }
                // A rule removed it, and may have made another.
                None => Some(w.things.iter().find(|t| t.kind == k.kind).map_or(k, |t| watch(t, w.tick))),
            },
        };
        if let Some(k) = walk.as_ref().filter(|k| changes.contains(&w.tick) && w.find(k.id).is_some()) {
            // A rule or a new level can replace the player, and then this is not one route.
            let new = if whose.replace(k.id) == Some(k.id) { "" } else { "a new one: " };
            path.push(format!("{new}{} {}", w.tick, point(k.now)));
        }
        flights.see(&sim, walk.as_ref().and_then(|k| w.find(k.id)));

        let (draws, corners) = drawn(&w);
        (r.script, r.draws, r.triangles) = (r.script.max(steps), r.draws.max(draws), r.triangles.max(corners));
        let b = &game.budget;
        for (used, limit, what, key) in [
            (steps, b.script, "script steps in one tick", "script"),
            (r.draws as u64, b.draws as u64, "kinds drawn at once", "draws"),
        ] {
            if used > limit {
                r.failures
                    .push(format!("{used} {what}, over the limit of {limit} (budget.{key} in game.json) at tick {}", w.tick));
            }
        }
        // A game that is too heavy would only get slower.
        if !r.failures.is_empty() {
            break;
        }
    }

    let w = sim.world();
    r.result = match &w.over {
        Some(Over::Won) => format!("won at {}", seconds(w.tick)),
        Some(Over::Lost(why)) => format!("lost at {}: {why}", seconds(w.tick)),
        None if r.failures.is_empty() => format!("still playing at {}", seconds(w.tick)),
        None => format!("stopped at {}", seconds(w.tick)),
    };
    if r.failures.is_empty() {
        if let Some(until) = play.until.get(reached) {
            let now = if until == "over" { "nobody won or lost".into() } else { sim.rules.parts(until) };
            r.failures.push(format!("until: `{until}` was never true by {}: {now}", seconds(w.tick)));
        }
        for (text, question) in &questions {
            let Ok(question) = question else { continue };
            match sim.rules.is_true(question) {
                Ok(true) => {}
                Ok(false) => r.failures.push(format!("expect: `{text}` is false: {}", sim.rules.parts(text))),
                Err(e) => r.failures.push(format!("expect: `{text}`: {e}")),
            }
        }
    }
    for ((kind, item), (_, from, far)) in misses.into_iter().filter(|m| m.1.0 * 4 > looks) {
        let [kind, item] = [kind, item].map(|k| &game.kinds[k].name);
        r.notes.push(format!(
            "the other hand of {kind} does not get to \"second\" of {item}, up to {far:.2} away, first at tick {from}: \
             no arm reaches further than it is long, so move that place or show a movement that holds it nearer"
        ));
    }
    if w.links(game).len() > MOST_ASKED {
        r.notes.push(format!("the level has more than {MOST_ASKED} links (one that leads both ways counts twice): `route` does not look at the others"));
    }
    if matches!(w.over, Some(Over::Lost(_))) && w.tick <= TICKS_PER_SECOND {
        r.notes.push("lost within the first second: does the player start in danger?".into());
    }
    if !game.saved.is_empty() {
        let kept = crate::saved::all(game, &w.game, &w.slots);
        let long = kept.len() > crate::saved::LONGEST;
        r.notes.push(if long {
            format!("nothing is kept: {} bytes are too many, up to {} can be", kept.len(), crate::saved::LONGEST)
        } else {
            format!("kept for the next game: {kept}")
        });
    }
    if w.tick == last && last > 0 && last < input.end() {
        r.notes.push(format!("the keys go on to tick {}, but the play stops at tick {last}", input.end()));
    }
    if sim.shared.events.borrow().len() >= MOST_EVENTS {
        r.notes.push(format!("this list holds {MOST_EVENTS} events, so later sounds and prints are missing"));
    }
    if wanted.0 > 0 {
        // Too much only looks worse, and that is no reason to stop.
        let (limit, now, (all, tick)) = (game.budget.triangles, r.triangles, wanted);
        r.notes.push(if now > limit {
            format!("{now} triangles, over the limit of {limit} (budget.triangles in game.json), though everything has its simplest look")
        } else {
            format!("things look simpler than they should, to stay within {limit} triangles (budget.triangles in game.json): without that there were {all} at tick {tick}")
        });
    }
    if let Some(k) = &walk {
        let name = &game.kinds[k.kind].name;
        r.story.push(format!("{name} went from {} to {}", point(k.from), point(k.now)));
        // Where each key took it. A route is hard to plan without this.
        if !path.is_empty() {
            let more = path.len().saturating_sub(MOST_PLACES);
            path.truncate(MOST_PLACES);
            let more = if more > 0 { format!(" and {more} more") } else { String::new() };
            r.story.push(format!("where it was when keys changed, by tick: {}{more}", path.join(", ")));
        }
        let (from, to, at) = k.longest;
        if to - from >= STUCK {
            r.notes.push(format!("{name} did not move from tick {from} to {to} at {}, while a key was held", point(at)));
        }
    }
    if let Some(k) = &walk {
        r.story.extend(flights.lines(&game.kinds[k.kind].name));
    }
    r.story.extend(events(game, &sim, &heard.0));
    r.last = game.fields.iter().zip(&w.game).map(|(f, v)| (f.0.clone(), v.to_string())).collect();
    r.last.extend(walk.iter().map(|k| (format!("{} at", game.kinds[k.kind].name), point(k.now))));
    (r.end, r.hash, r.ticks) = (describe(game, &w), w.hash(), w.tick);
    Ok(r)
}

/// For each sound: how loud it was at the least and at the most, how far to the right, how high, how dull, and for how many seconds
/// the room rang.
type Loud = BTreeMap<String, [[f32; 2]; 5]>;

/// What a sound is called in a report.
fn called(game: &Game, which: usize, kind: Option<usize>) -> String {
    let s = &game.sounds[which];
    let of = kind.map_or(String::new(), |k| format!(" of {}", game.kinds[k].name));
    format!("{} \"{}\"{of}", if s.loops { "loop" } else { "sound" }, s.name)
}

/// Notes what one hears after a tick. Loops change slowly, so they are not asked every time.
fn listen(game: &Game, sim: &Sim, events: &[Event], tick: u32, (loud, hearing): &mut (Loud, Hearing)) {
    let (w, shapes) = (&*sim.world(), &sim.shared.shapes);
    let new = events.iter().rev().take_while(|e| e.tick == tick);
    let new = new.filter_map(|e| if let What::Sound(which, from, how) = e.what { Some((which, from, how)) } else { None });
    let on = w.show.loops.iter().filter(|_| tick.is_multiple_of(6) && w.over.is_none()).filter_map(|((of, which), how)| {
        let t = of.map(|id| w.find(id).map(|i| &w.things[i]));
        // One that is gone is silent.
        (!matches!(t, Some(None))).then(|| (*which, t.flatten().map(|t| (t.kind, t.at)), *how))
    });
    let all: Vec<_> = new.chain(on).collect();
    all.iter().for_each(|v| hearing.note(&game.sounds[v.0], v.2[0], tick));
    let mut ears = None;
    for (which, from, [pitch, volume]) in all {
        let (s, mut rings) = (&game.sounds[which], 0.0);
        let (sides, dull, _) = from.map_or(([1.0; 2], 0.0, 0.0), |f| {
            let (ears, room) = ears.get_or_insert_with(|| {
                let (ears, mut room) = (Ears::new(game, w, 0, None), Hearing::default());
                if game.acoustics {
                    room.look(game, w, shapes, ears.0);
                }
                (ears, room.rings())
            });
            rings = if room[1] > 0.1 { room[0] } else { 0.0 };
            ears.sense(game, w, shapes, s, f.1)
        });
        let most = sides[0].max(sides[1]);
        let volume = volume * s.volume * hearing.part(game, w, s, tick);
        let side = if most > 0.0 { sides[1] - sides[0] } else { 0.0 } / most.max(1e-6);
        let one = [most * volume, side, pitch, dull, rings];
        let known = loud.entry(called(game, which, from.map(|f| f.0))).or_insert(one.map(|n| [n, n]));
        known.iter_mut().zip(one).for_each(|(k, n)| *k = [k[0].min(n), k[1].max(n)]);
    }
}

/// How loud a sound was, in words. Nothing when it was always as it is.
fn how_loud([volume, side, pitch, dull, rings]: &[[f32; 2]; 5]) -> String {
    let range = |from: String, to: String| if from == to { from } else { format!("{from} to {to}") };
    let percent = |n: f32| format!("{}%", (n * 100.0).round());
    let mut out = match volume {
        [1.0, 1.0] => String::new(),
        [_, most] if *most < 0.005 => return ", but too far away or too quiet to be heard".into(),
        [least, most] => format!(", {} loud", range(percent(*least), percent(*most))),
    };
    let way = |n: f32| ["left", "middle", "right"][if n < -0.15 { 0 } else { 1 + usize::from(n > 0.15) }].to_string();
    let sides = range(way(side[0]), way(side[1]));
    if sides != "middle" {
        out += &format!(", {sides}");
    }
    if *pitch != [1.0, 1.0] {
        out += &format!(", {} times as high", range(round(pitch[0]).to_string(), round(pitch[1]).to_string()));
    }
    match dull {
        [_, most] if *most < 0.6 => {}
        [least, _] => out += if *least < 0.6 { ", at times dull behind a wall" } else { ", dull behind a wall" },
    }
    if rings[1] > 0.0 {
        let times = if rings[0] == 0.0 { "at times " } else { "" };
        out += &format!(", {times}in a room that rings {} s", round((rings[1] * 10.0).round() / 10.0));
    }
    out
}

/// Sounds, creations, removals and printed lines, each group on one line.
fn events(game: &Game, sim: &Sim, loud: &Loud) -> Vec<String> {
    let mut groups: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    let w = sim.world();
    let kind = |id: &u32| w.find(*id).map(|i| w.things[i].kind);
    let on: BTreeSet<String> = w.show.loops.keys().map(|(of, which)| called(game, *which, of.as_ref().and_then(kind))).collect();
    let mut printed = Vec::new();
    for e in sim.shared.events.borrow().iter() {
        let what = match &e.what {
            What::Sound(which, from, _) => called(game, *which, from.map(|f| f.0)),
            What::Hush(which) => format!("hush \"{}\"", game.sounds[*which].name),
            What::Created(kind) => format!("created {}", game.kinds[*kind].name),
            What::Removed(kind) => format!("removed {}", game.kinds[*kind].name),
            What::Burst(kind) => format!("burst of {}", game.kinds[*kind].name),
            What::Flash(kind) => format!("flash of {}", game.kinds[*kind].name),
            What::Squash(kind) => format!("squash of {}", game.kinds[*kind].name),
            What::Act(kind, which) => format!("{} of {}", which, game.kinds[*kind].name),
            What::Shake => "shake".to_string(),
            What::Rumble(..) => "rumble".to_string(),
            What::Shot => "shot".to_string(),
            What::Timeline(text) => text.clone(),
            What::Level(i) => format!("level \"{}\"", game.levels[*i].0),
            What::Print(text) => {
                printed.push(format!("printed at tick {}: {text}", e.tick));
                continue;
            }
        };
        groups.entry(what).or_default().push(e.tick);
    }
    let mut out: Vec<String> = Vec::new();
    for (what, ticks) in groups {
        let some: Vec<String> = ticks.iter().take(8).map(u32::to_string).collect();
        let more = if ticks.len() > 8 { format!(" and {} more times", ticks.len() - 8) } else { String::new() };
        let how = loud.get(&what).map(how_loud).unwrap_or_default();
        let on = if on.contains(&what) { ", still on at the end" } else { "" };
        out.push(format!("{what} at tick {}{more}{how}{on}", some.join(", ")));
    }
    // The first lines and the last ones, which are usually the ones to look at.
    if printed.len() > 20 {
        let hidden = printed.len() - 20;
        printed.splice(10..10 + hidden, [format!("and {hidden} more printed lines here")]);
    }
    out.extend(printed);
    out
}

/// Finds every mistake it can: in the files, in how each level starts, and in one second of each level without any keys.
/// `plays` are the files of the `plays` folder: name and content.
pub fn check(json: &str, rules: &str, plays: &[(String, String)]) -> Result<String, Vec<String>> {
    check_game(&Rc::new(Game::parse(json, rules)?), plays)
}

/// The same for a game that was read already.
pub fn check_game(game: &Rc<Game>, plays: &[(String, String)]) -> Result<String, Vec<String>> {
    let mut wrong = Vec::new();
    let mut notes = Vec::new();
    for kind in &game.kinds {
        notes.extend(kind.note.iter().map(|n| n.replacen("the model is", &format!("the model of {} is", kind.name), 1)));
    }
    notes.extend(game.notes.iter().cloned());
    notes.extend(game.in_browser().err().map(|e| format!("note: {e}: it plays only as a program")));
    let mut most = (0, 0, 0);
    for (i, (name, _)) in game.levels.iter().enumerate() {
        // A mistake in the rules is the same in every level.
        let sim = Sim::new(game, 1, i)?;
        let start = World::whole(game, &sim.shared.shapes, i).map_err(|e| vec![e])?;
        for (a, b) in start.stuck_together(game, &sim.shared.shapes) {
            let show = |i: usize| format!("{} at {}", game.kinds[start.things[i].kind].name, point(start.things[i].at));
            wrong.push(format!("game.json: levels.{name}: {} starts inside {}", show(a), show(b)));
        }
        let idle = Play { seed: 1, level: Some(name.clone()), ticks: Some(TICKS_PER_SECOND), ..Play::default() };
        let r = play(game, &idle)?;
        wrong.extend(r.failures.into_iter().map(|e| format!("level \"{name}\": {e}")));
        // A play only warns of this, but here somebody is still writing the game.
        let (heavy, others): (Vec<_>, Vec<_>) =
            r.notes.into_iter().partition(|n| r.triangles > game.budget.triangles && n.contains("budget.triangles"));
        wrong.extend(heavy.into_iter().map(|e| format!("level \"{name}\": {e}")));
        if r.result.starts_with("won") {
            notes.push(format!("note: level \"{name}\": won without any keys"));
        }
        notes.extend(others.into_iter().map(|n| format!("note: level \"{name}\": {n}")));
        most = (most.0.max(r.draws), most.1.max(r.triangles), most.2.max(r.script));
    }
    let b = &game.budget;
    for (name, text) in plays {
        let file = format!("plays/{name}.json");
        // Zero ticks: reads the keys and the questions, but plays nothing.
        let read = Play::parse(&file, text).and_then(|p| {
            let dry = Play { ticks: Some(0), ..p };
            play(game, &dry).map(drop).map_err(|e| e.into_iter().map(|e| format!("{file}: {e}")).collect())
        });
        wrong.extend(read.err().into_iter().flatten());
    }
    if !wrong.is_empty() {
        return Err(wrong.into_iter().chain(notes).collect());
    }
    let used =
        format!("{}/{} draws, {}/{} triangles, {}/{} script steps", most.0, b.draws, most.1, b.triangles, most.2, b.script);
    Ok([vec![format!("ok: {} ({used})", game.name)], notes].concat().join("\n"))
}
