//! Searches for keys that make something true. It tries keys on copies of the world and always continues from the
//! situation it has tried least, so it soon gets from "carries a crystal" to "delivered it". Nothing in it is random.

use crate::play::{AIM, Inputs, Keys};
use crate::rules::GONE;
use crate::run::{LONGEST, Play, level, play, question, seconds};
use crate::sim::{Over, Sim, Thing, World, hash};
use crate::world::{Body, Game, Kind, Value};
use rhai::AST;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Ticks to try for each goal. Small games need 15 seconds for them on a laptop.
const MOST_TRIED: u32 = 1_000_000;
/// Ticks to spend on making a route shorter.
const TIDYING: u32 = 60_000;
/// Heavy games stop here instead, before the tools of an agent give up. Only then does the answer depend on the machine.
const MOST_TIME: u64 = 90;
/// How long doing nothing must be safe after a goal, when the way on from it was a dead end.
const CALM: u32 = 180;
/// Pressing nothing is tried for this long, for goals that only need patience.
const PATIENCE: u32 = 120 * crate::play::TICKS_PER_SECOND;
/// A field with more values than this counts something, so a new value is not a new situation. The first is for fields of the
/// game, like a score. Things often keep a timer.
const MOST_VALUES: [usize; 2] = [32, 6];
/// A thing that moves by itself matters when it is this close, in blocks of this size.
const NEAR: f32 = 5.0;
const BLOCK: f32 = 2.5;
/// Ticks between two looks at the world. When every place has been tried, it looks closer and also counts time as a place.
const LOOKS: [(u32, Option<u32>); 3] = [(24, None), (12, Some(120)), (6, Some(60))];

/// Kinds of things to point at.
const MOST_AIMS: usize = 6;

/// What to look for.
#[derive(Clone, Debug, Default)]
pub struct Search {
    /// Give up after this many seconds, 90 if not set.
    pub seconds: Option<u64>,
    /// Must become true one after the other.
    pub goals: Vec<String>,
    /// Must stay true all the time.
    pub stay: Option<String>,
    /// Keys to press before the search begins.
    pub from: String,
    pub seed: u64,
    pub level: Option<String>,
    /// Ticks to try for each goal, unless the usual number is right.
    pub most: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct Found {
    /// Passes: it was played from the start before it was returned.
    pub play: Play,
    /// When each goal became true.
    pub at: Vec<u32>,
    pub result: String,
}

/// Names of controls held for a number of ticks.
type Route = Vec<(Vec<String>, u32)>;

/// Looks for keys that reach every goal. An error says what is wrong with the question, or how far the search got.
pub fn find(game: &Rc<Game>, search: &Search) -> Result<Found, Vec<String>> {
    let one = |e: String| vec![e];
    if search.goals.is_empty() {
        return Err(one("what should become true? smolengine find <folder> \"score == 1\" \"won\"".into()));
    }
    let controls: Vec<&str> = game.controls.iter().map(|c| c.0.as_str()).collect();
    let before = Inputs::parse(&search.from, &controls)?;
    let sim = Sim::new(game, search.seed, level(game, search.level.as_deref())?)?;
    let goals = search.goals.iter().map(|g| question(&sim, g)).collect::<Result<Vec<AST>, String>>().map_err(one)?;
    let stay = search.stay.as_ref().map(|s| question(&sim, s)).transpose().map_err(|e| one(format!("while: {e}")))?;
    let mut s = Searcher {
        sim,
        stay,
        combos: [combos(&controls), aims(game, &controls, &search.goals)].concat(),
        most: search.most.unwrap_or(MOST_TRIED),
        tried: 0,
        began: Instant::now(),
        time: Duration::from_secs(search.seconds.unwrap_or(MOST_TIME)),
        careful: false,
        then: None,
        speeds: false,
        broken: None,
        before: search.from.clone(),
        from: Vec::new(),
    };

    if before.end() > LONGEST / 2 {
        return Err(one(format!("from: it lasts {}, the most is {}", seconds(before.end()), seconds(LONGEST / 2))));
    }
    let stays = |s: &Searcher| match (&search.stay, &s.stay) {
        (Some(text), Some(q)) if !s.sim.rules.is_true(q).map_err(|e| one(format!("while: `{text}`: {e}")))? => {
            let now = seconds(s.sim.world().tick);
            Err(one(format!("while: `{text}` is false at {now}, before the search begins: {}", s.sim.rules.parts(text))))
        }
        _ => Ok(()),
    };
    let done = |s: &Searcher, n: usize| match s.sim.rules.is_true(&goals[n]) {
        Err(e) if e != GONE => Err(one(format!("`{}`: {e}", search.goals[n]))),
        answer => Ok(answer == Ok(true)),
    };
    // Mistakes in later goals are worth knowing now.
    for n in 0..goals.len() {
        done(&s, n)?;
    }
    stays(&s)?;
    if before.end() == 0 && done(&s, 0)? {
        let text = &search.goals[0];
        return Err(one(format!("`{text}` is true before any key is pressed; ask for what must happen first, then for this")));
    }
    let mut at = Vec::new();
    for tick in 0..before.end() {
        s.sim.step(before.keys(tick)).map_err(|e| one(format!("from: {e}")))?;
        stays(&s)?;
        while at.len() < goals.len() && done(&s, at.len())? {
            at.push(tick + 1);
        }
        if at.len() == goals.len() {
            return Err(one(format!("nothing to find: these keys reach the last goal at {}", seconds(tick + 1))));
        }
        if s.sim.world().over.is_some() {
            return Err(one(format!("from: the game is over at {}, before the search begins", seconds(tick + 1))));
        }
    }
    let failure = |s: &Searcher, seen: &Seen, text: &str, at: &[u32]| {
        let mut said = vec![format!("not found: `{text}`, after trying {} ticks. {}", s.tried, seen.why)];
        if let Some(last) = at.last() {
            let keys = write(&search.from, &s.from);
            said.push(format!(
                "`{}` was reached at {} with: {keys}\nThe search went on from there, and then from calmer ways to get there. If all are dead ends, ask for more in that goal.",
                search.goals[at.len() - 1],
                seconds(*last)
            ));
        }
        said.push(seen.tell(game));
        said
    };
    let mut held = if before.end() > 0 { before.keys(before.end() - 1).held } else { Vec::new() };
    // Where the search for each goal began, and whether it was a careful one, to go back to.
    let mut begun: Vec<(usize, World, Vec<String>, usize, bool)> = Vec::new();
    // The furthest goal that was not reached, and what was said then.
    let mut said: Option<(usize, Vec<String>)> = None;
    while at.len() < goals.len() {
        let n = at.len();
        let (start, text, goal) = (s.sim.snapshot(), &search.goals[n], &goals[n]);
        if start.tick > 0 && n > 0 && done(&s, n)? {
            at.push(start.tick);
            continue;
        }
        if start.over.is_some() {
            let before = &search.goals[n - 1];
            return Err(one(format!(
                "the game is over at {} with `{before}`, so `{text}` cannot follow it",
                seconds(start.tick)
            )));
        }
        s.tried = 0;
        // A goal that names the end can only be reached with it.
        s.then = goals.get(n + 1).filter(|_| words(text).all(|w| w != "won" && w != "lost")).cloned();
        // Everything before the goal that failed is done again with care.
        s.careful = said.as_ref().is_some_and(|(last, _)| n < *last);
        let named: Vec<usize> = words(text).filter_map(|w| game.kind(w)).collect();
        let missing = |k: &usize| !named.contains(k) && start.things.iter().all(|t| !t.alive || t.kind != *k);
        let mut seen = Seen { shots: (0..game.kinds.len()).filter(missing).collect(), ..Seen::default() };
        let Some(route) = s.reach(&start, &held, goal, &named, &mut seen) else {
            if let Some(e) = s.broken {
                return Err(vec![e]);
            }
            if said.as_ref().is_none_or(|(last, _)| *last <= n) {
                said = Some((n, failure(&s, &seen, text, &at)));
            }
            // The way to a goal before may end in a fall. Look for a calmer one, once from each place.
            while begun.pop_if(|b| b.4).is_some() {}
            if let Some((back, world, keys, long, _)) = begun.pop().filter(|_| s.time > s.began.elapsed()) {
                s.sim.restore(&world);
                (held, s.speeds) = (keys, true);
                s.from.truncate(long);
                at.truncate(back);
                continue;
            }
            return Err(said.map(|s| s.1).unwrap_or_default());
        };
        let (route, end) = s.tidy(&start, &held, goal, route);
        begun.push((n, start, held.clone(), s.from.len(), s.careful));
        s.sim.restore(&end);
        held = route.last().map_or(held, |r| r.0.clone());
        s.from.extend(route);
        at.push(end.tick);
    }

    // The proof: these keys, from the start, as `play` reads them.
    let end = s.sim.snapshot();
    let p = Play {
        input: write(&search.from, &s.from),
        until: search.goals.clone(),
        stay: search.stay.clone(),
        seed: search.seed,
        level: search.level.clone(),
        ..Play::default()
    };
    let r = play(game, &p)?;
    if !r.failures.is_empty() {
        return Err([vec![format!("these keys reach the goal, but playing them fails: {}", p.input)], r.failures].concat());
    }
    if r.hash != end.hash() {
        return Err(one(format!("a mistake in smolengine: it found `{}`, but playing that ends differently", p.input)));
    }
    Ok(Found { play: p, at, result: r.result })
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
}

/// Nothing, every control, and every two controls that do not cancel each other.
fn combos(controls: &[&str]) -> Vec<Vec<String>> {
    const AGAINST: [[&str; 2]; 4] = [["left", "right"], ["up", "down"], ["forward", "back"], ["forward", "backward"]];
    let mut all = vec![Vec::new()];
    all.extend(controls.iter().map(|c| vec![c.to_string()]));
    for (i, a) in controls.iter().enumerate() {
        for b in controls[i + 1..].iter().filter(|b| !AGAINST.iter().any(|p| p.contains(a) && p.contains(b))) {
            all.push(vec![a.to_string(), b.to_string()]);
        }
    }
    all
}

/// Pointing at the kinds that matter, alone and with each control.
fn aims(game: &Game, controls: &[&str], goals: &[String]) -> Vec<Vec<String>> {
    let asked = |k: &Kind| goals.iter().any(|g| words(g).any(|w| w == k.name));
    let named = |k: &Kind| [format!("fn {}_", k.name), format!("\"{}\"", k.name)].iter().any(|n| game.rules.contains(n));
    let placed = |k: &Kind| game.levels.iter().any(|l| l.1.iter().any(|p| game.kinds[p.kind].name == k.name));
    let player =
        |i: usize| game.look.follow.contains(&Some(i)) || game.kinds[i].body == Body::Character && game.kinds[i].name == "player";
    let kinds = game
        .kinds
        .iter()
        .enumerate()
        .filter(|(i, k)| game.aims && !player(*i) && k.shape.is_some() && k.body != Body::None && (asked(k) || named(k)));
    let mut kinds: Vec<&Kind> = kinds.map(|k| k.1).collect();
    kinds.sort_by_key(|k| (!asked(k), !placed(k)));
    let with = |k: &&Kind| {
        let aim = format!("{AIM}{}", k.name);
        std::iter::once(vec![aim.clone()])
            .chain(controls.iter().map(move |c| vec![aim.clone(), c.to_string()]))
            .collect::<Vec<_>>()
    };
    kinds.iter().take(MOST_AIMS).flat_map(with).collect()
}

/// The route as a text that `play` reads.
fn write(from: &str, route: &Route) -> String {
    let mut joined: Route = Vec::new();
    for (keys, ticks) in route {
        match joined.last_mut() {
            Some(last) if last.0 == *keys => last.1 += ticks,
            _ => joined.push((keys.clone(), *ticks)),
        }
    }
    let steps = joined.iter().flat_map(|(keys, n)| {
        let (aims, held): (Vec<&String>, Vec<&String>) = keys.iter().partition(|k| k.starts_with(AIM));
        let held = held.into_iter().map(String::as_str).collect::<Vec<_>>().join(",");
        let last = if held.is_empty() { format!("wait {n}") } else { format!("hold {held} {n}") };
        aims.into_iter().cloned().chain([last])
    });
    Some(from.trim().trim_end_matches(';').to_string())
        .filter(|f| !f.is_empty())
        .into_iter()
        .chain(steps)
        .collect::<Vec<_>>()
        .join("; ")
}

/// The controls for which rules ask when they go down. They must be let go before they work again.
fn tapped(game: &Game) -> Vec<String> {
    let calls = |name: &str| game.rules.split(name).skip(1).filter_map(|t| t.split(')').next()).collect::<Vec<_>>();
    let asked = [calls("pressed("), calls("jump(")].concat();
    // A name that is not written out can be any of them.
    let any = asked.iter().any(|a| !a.contains('"'));
    let names = game.controls.iter().map(|c| c.0.clone());
    names.filter(|n| any || asked.iter().any(|a| a.contains(&format!("\"{n}\"")))).collect()
}

/// What the keys move: the thing itself, or after it was replaced one of its kind.
fn player(w: &World, me: Option<(u32, usize)>) -> Option<usize> {
    let (id, kind) = me?;
    let find = |test: &dyn Fn(&Thing) -> bool| w.things.iter().position(|t| t.alive && test(t));
    find(&|t| t.id == id).or_else(|| find(&|t| t.kind == kind))
}

/// Fields of the game (`None`) and of kinds, by number.
type Slot = (Option<usize>, usize);

/// What the search has met, to tell situations apart and to say how far it got.
#[derive(Default)]
struct Seen {
    values: BTreeMap<Slot, BTreeSet<String>>,
    /// Clocks, places, and what only follows the keys, like the way the player looks.
    counting: BTreeSet<Slot>,
    /// Kinds that the start does not have. While they move, they are shots and the like, which say nothing about how far it got.
    shots: BTreeSet<usize>,
    /// The thing that the keys move, and its kind.
    me: Option<(u32, usize)>,
    /// The lowest and highest places of the player.
    reach: Option<([f32; 3], [f32; 3])>,
    /// Places were left out, because too many waited.
    dropped: bool,
    why: String,
}

/// Whole numbers can be a score. Others are places, speeds or times.
const FRACTION: &str = "a fraction";

impl Seen {
    fn is_shot(&self, t: &Thing) -> bool {
        t.vel != [0.0; 3] && self.shots.contains(&t.kind)
    }

    fn fields(w: &World) -> impl Iterator<Item = (Slot, String)> {
        let text = |v: &Value| match v {
            Value::Float(n) if n.fract() != 0.0 => FRACTION.to_string(),
            v => v.to_string(),
        };
        let own = w.game.iter().enumerate().map(move |(i, v)| ((None, i), text(v)));
        let things = w.things.iter().filter(|t| t.alive);
        own.chain(things.flat_map(move |t| t.fields.iter().enumerate().map(move |(i, v)| ((Some(t.kind), i), text(v)))))
    }

    /// One number for everything but places: levels, what exists, and fields that do not just count.
    fn situation(&mut self, w: &World) -> u64 {
        let mut all = format!("{} ", w.level);
        for t in w.things.iter().filter(|t| t.alive && !self.is_shot(t)) {
            all.push_str(&format!("{} ", t.kind));
        }
        for (slot, value) in Self::fields(w) {
            let (known, most) = (self.values.entry(slot).or_default(), MOST_VALUES[usize::from(slot.0.is_some())]);
            known.insert(value.clone());
            if value == FRACTION {
                self.counting.insert(slot);
            }
            if known.len() <= most && !self.counting.contains(&slot) {
                all.push_str(&value);
                all.push(' ');
            }
        }
        hash(all.as_bytes())
    }

    fn at(&mut self, at: [f32; 3]) {
        let (low, high) = self.reach.get_or_insert((at, at));
        for n in 0..3 {
            (low[n], high[n]) = (low[n].min(at[n]), high[n].max(at[n]));
        }
    }

    /// How far it got, in words.
    fn tell(&self, game: &Game) -> String {
        let mut parts = Vec::new();
        if let (Some((low, high)), Some((_, kind))) = (self.reach, self.me) {
            let axis = |n: usize| format!("{} {:.1} to {:.1}", ["x", "y", "z"][n], low[n], high[n]);
            parts.push(format!("the {} got to {}, {}, {}", game.kinds[kind].name, axis(0), axis(1), axis(2)));
        } else {
            parts.push("no key moved anything at the start".into());
        }
        let ends = |values: &BTreeSet<String>| {
            let all = values.iter().map(|v| v.parse::<f64>().ok()).collect::<Option<Vec<_>>>()?;
            let (low, high) = all.iter().fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
            (low < high).then_some((low, high))
        };
        for (i, (name, _)) in game.fields.iter().enumerate() {
            let Some(values) = self.values.get(&(None, i)) else { continue };
            let some: Vec<&str> = values.iter().take(6).map(String::as_str).collect();
            parts.push(ends(values).map_or(format!("{name} was {}", some.join(", ")), |(l, h)| format!("{name} was {l} to {h}")));
        }
        let mut said = parts.join("; ");
        // A goal on the way does for these what the search does not.
        let most = |slot: &Slot| MOST_VALUES[usize::from(slot.0.is_some())];
        let many = self.values.iter().filter(|(slot, v)| v.len() > most(slot) && !self.counting.contains(slot));
        for ((kind, i), (low, high)) in many.filter_map(|(slot, v)| Some((*slot, ends(v)?))).take(3) {
            let name = match kind {
                Some(k) => format!("{}.{}", game.kinds[k].name, game.kinds[k].fields[i].0),
                None => game.fields[i].0.clone(),
            };
            said.push_str(&format!(
                "\n{name} was {low} to {high}, too many values to follow. If it matters, give a goal on the way: \"{name} == {}\"",
                ((low + high) / 2.0).round()
            ));
        }
        said
    }
}

/// A place in the search: a world, and the keys that led to it from another place.
struct Node {
    parent: usize,
    held: Vec<String>,
    ticks: u32,
    /// From what the goal names.
    far: u32,
    /// Taken away when the search goes on from here, because copies are large.
    world: Option<World>,
}

/// The places of one situation that wait to be tried.
struct Situation {
    tries: u32,
    open: BTreeSet<(u32, usize)>,
}

/// How far the player is from what the goal names, in centimetres, so that it can be compared.
fn far(w: &World, me: Option<(u32, usize)>, named: &[usize]) -> u32 {
    let Some(me) = player(w, me) else { return 0 };
    let others = (0..w.things.len()).filter(|i| *i != me && w.things[*i].alive && named.contains(&w.things[*i].kind));
    others.map(|i| (w.distance(me, i) * 100.0) as u32).min().unwrap_or(0)
}

#[derive(PartialEq)]
enum After {
    Goal,
    /// Lost, or a rule failed, or what must stay true is not.
    Dead,
    On,
}

struct Searcher {
    sim: Sim,
    stay: Option<AST>,
    combos: Vec<Vec<String>>,
    most: u32,
    /// Ticks for this goal so far.
    tried: u32,
    began: Instant,
    time: Duration,
    /// What must come after this goal.
    then: Option<AST>,
    /// The goal counts only where doing nothing does not lose at once.
    careful: bool,
    /// Slow and fast are different places, because it matters whether one can stop.
    speeds: bool,
    /// What a rule did wrong. A game with such a mistake must be mended first, so the search ends.
    broken: Option<String>,
    /// What was pressed before the search.
    before: String,
    /// The route to the last goal that was reached.
    from: Route,
}

impl Searcher {
    fn tick(&mut self, held: &[String], before: &[String], goal: &AST) -> After {
        self.tried += 1;
        // Those of other routes.
        self.sim.shared.events.borrow_mut().clear();
        let failed = self.sim.step(Keys::of(&self.sim.shared.game, held, before));
        let (steps, most) = (self.sim.shared.steps.get(), self.sim.shared.game.budget.script);
        let heavy = || format!("{steps} script steps in one tick, over the limit of {most} (budget.script in game.json)");
        if let Err(e) = failed.and_then(|()| if steps > most { Err(heavy()) } else { Ok(()) }) {
            self.broken.get_or_insert(e);
            return After::Dead;
        }
        // A thing that is gone makes a question false: it may come back.
        let is = |q: &AST| self.sim.rules.is_true(q).unwrap_or(false);
        let over = self.sim.world().over.is_some();
        // The end of the game is no way to the next goal.
        if over && is(goal) && self.then.as_ref().is_some_and(|q| !is(q)) {
            return After::Dead;
        }
        if self.careful && is(goal) && self.stay.as_ref().is_none_or(is) && self.sim.world().over.is_none() {
            let now = self.sim.snapshot();
            let calm = (0..CALM)
                .all(|_| self.sim.step(Keys::default()).is_ok() && !matches!(self.sim.world().over, Some(Over::Lost(_))));
            self.tried += CALM;
            self.sim.restore(&now);
            return if calm { After::Goal } else { After::Dead };
        }
        match () {
            () if self.stay.as_ref().is_some_and(|q| !is(q)) => After::Dead,
            () if is(goal) => After::Goal,
            () if self.sim.world().over.is_some() => After::Dead,
            () => After::On,
        }
    }

    /// Plays a route, and cuts it where it reaches the goal.
    fn follow(&mut self, start: &World, held: &[String], goal: &AST, route: &Route) -> Option<(Route, World)> {
        self.sim.restore(start);
        let (mut before, mut done) = (held.to_vec(), Route::new());
        for (keys, ticks) in route {
            for n in 1..=*ticks {
                let after = self.tick(keys, &before, goal);
                before.clone_from(keys);
                match after {
                    After::On => {}
                    After::Dead => return None,
                    After::Goal => {
                        done.push((keys.clone(), n));
                        return Some((done, self.sim.snapshot()));
                    }
                }
            }
            done.push((keys.clone(), *ticks));
        }
        None
    }

    /// Leaves out steps that are not needed, so that the route is short to read.
    fn tidy(&mut self, start: &World, held: &[String], goal: &AST, route: Route) -> (Route, World) {
        // What broke on a route that is thrown away was found already.
        let mut best = self.follow(start, held, goal, &route).unwrap_or_else(|| (route, start.clone()));
        let until = self.tried.saturating_add(TIDYING);
        // Long stretches first: a detour is worth nothing in parts.
        for size in [8, 4, 2, 1] {
            let mut i = 0;
            while i + size <= best.0.len() && self.may_go_on(until) {
                let mut without = best.0.clone();
                let ticks: u32 = without.drain(i..i + size).map(|r| r.1).sum();
                let mut given: Vec<Route> = vec![without.clone()];
                // One step can take over the time of a neighbour.
                for n in [i.wrapping_sub(1), i].into_iter().filter(|n| size == 1 && *n < without.len()) {
                    given.push(without.clone());
                    given.last_mut().into_iter().for_each(|r| r[n].1 += ticks);
                }
                let shorter = given.iter().filter_map(|r| self.follow(start, held, goal, r)).min_by_key(|r| r.1.tick);
                match shorter {
                    Some(s) if s.1.tick <= best.1.tick + 30 => best = s,
                    _ => i += 1,
                }
            }
        }
        // Keys that change nothing, like shooting at the air.
        for (i, key) in (0..best.0.len()).flat_map(|i| [(i, 0), (i, 1)]) {
            if best.0.get(i).is_some_and(|r| r.0.len() == 2) && self.may_go_on(until) {
                let mut fewer = best.0.clone();
                fewer[i].0.remove(key);
                best = self.follow(start, held, goal, &fewer).filter(|f| f.1.tick <= best.1.tick).unwrap_or(best);
            }
        }
        // A shorter route may fail, but it is not taken.
        self.broken = None;
        best
    }

    /// Where the player is and what moves near it, and whether waiting here can change anything.
    fn place(&self, seen: &Seen, cell: f32, clock: Option<u32>, named: &[usize]) -> (String, bool) {
        let (w, game) = (self.sim.world(), &self.sim.shared.game);
        let block = |n: f32, size: f32| (n / size).floor() as i32;
        let me = player(&w, seen.me);
        let (mut all, mut lively) = (String::new(), clock.is_some());
        if let Some(t) = me.map(|i| &w.things[i]) {
            let way = i32::from(t.vel[1] > 1.0) - i32::from(t.vel[1] < -1.0);
            all = format!("{:?} {} {way}", t.at.map(|n| block(n, cell)), t.grounded);
            lively |= !t.grounded;
            if self.speeds {
                all.push_str(&format!(" {:?}", [t.vel[0], t.vel[2]].map(|v| block(v, 2.5))));
            }
        }
        let moves = |i: &usize| {
            let t = &w.things[*i];
            let body = game.kinds[t.kind].body;
            t.alive
                && !seen.is_shot(t)
                && (body != Body::Fixed && t.vel != [0.0; 3] || matches!(body, Body::Character | Body::Moving | Body::Dynamic))
        };
        let others = (0..w.things.len()).filter(|i| Some(*i) != me);
        if let Some(me) = me {
            let near = others.clone().filter(moves).map(|i| (w.distance(me, i), i)).min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, i)) = near.filter(|n| n.0 < NEAR) {
                lively = true;
                all.push_str(&format!(" {:?}", [0, 1, 2].map(|n| block(w.things[i].at[n] - w.things[me].at[n], BLOCK))));
            }
        }
        for i in others.filter(|i| if me.is_none() { moves(i) } else { named.contains(&w.things[*i].kind) }) {
            lively = true;
            all.push_str(&format!(" {:?}", w.things[i].at.map(|n| block(n, BLOCK))));
        }
        all.push_str(&clock.map_or(String::new(), |c| format!(" at {}", w.tick / c)));
        (all, lively)
    }

    fn reach(&mut self, start: &World, held: &[String], goal: &AST, named: &[usize], seen: &mut Seen) -> Option<Route> {
        if let Some(route) = self.wait(start, held, goal, seen) {
            return Some(route);
        }
        for (look, clock) in LOOKS {
            if self.broken.is_some() {
                return None;
            }
            let (cell, walking) = self.cell(start, held, seen, look);
            // First without the keys that do not move the player. Every shot that is left would double the places.
            if clock.is_none() && walking.len() < self.combos.len() {
                let all = (std::mem::replace(&mut self.combos, walking), self.most);
                self.most /= 4;
                let route = self.look(start, held, goal, named, seen, (look, clock, cell));
                (self.combos, self.most) = all;
                if route.is_some() || self.broken.is_some() {
                    return route;
                }
            }
            if let Some(route) = self.look(start, held, goal, named, seen, (look, clock, cell)) {
                return Some(route);
            }
            if self.spent() {
                let (time, more) = if self.tried < self.most {
                    let time = format!("The {} s for all goals together are over. ", self.time.as_secs());
                    (time, " On the command line, --seconds 300 gives it more time.")
                } else {
                    (String::new(), "")
                };
                seen.why = format!(
                    "{time}This proves nothing. Nearer goals before it make it easier, like \"score == 1\" or \"distance(player, crate) < 1\".{more}"
                );
                return None;
            }
        }
        let every = "It tried every place it could tell apart, so this may be impossible.";
        seen.why =
            if seen.dropped { "There were too many places to try them all, so this proves nothing." } else { every }.into();
        None
    }

    /// Says which keys lead to what a rule did wrong.
    fn blame(&mut self, route: Route) {
        let all: Route = self.from.iter().cloned().chain(route).collect();
        let keys = write(&self.before, &all);
        self.broken = self.broken.take().map(|e| format!("a rule fails: {e}\nkeys that lead there: {keys}"));
    }

    fn may_go_on(&self, until: u32) -> bool {
        self.tried < until && self.began.elapsed() < self.time
    }

    fn spent(&self) -> bool {
        self.tried >= self.most || self.began.elapsed() > self.time
    }

    /// Presses nothing for a long time. This also shows which fields are clocks.
    fn wait(&mut self, start: &World, held: &[String], goal: &AST, seen: &mut Seen) -> Option<Route> {
        self.sim.restore(start);
        let (mut before, mut changes) = (held.to_vec(), BTreeMap::<Slot, u32>::new());
        let mut was: Vec<_> = Seen::fields(start).collect();
        let began = Instant::now();
        for n in 1..=PATIENCE {
            let after = self.tick(&[], &before, goal);
            before.clear();
            match after {
                After::Goal => return Some(vec![(Vec::new(), n)]),
                After::Dead => {
                    self.blame(vec![(Vec::new(), n)]);
                    break;
                }
                After::On => {}
            }
            if n % 12 == 0 {
                let now: Vec<_> = Seen::fields(&self.sim.world()).collect();
                // Things can come and go, and then the lists do not match.
                for (a, _) in was.iter().zip(&now).filter(|(a, b)| a.0 == b.0 && a.1 != b.1) {
                    *changes.entry(a.0).or_default() += 1;
                }
                was = now;
            }
            if began.elapsed() > self.time / 8 {
                break;
            }
        }
        seen.counting.extend(changes.into_iter().filter(|c| c.1 >= 3).map(|c| c.0));
        None
    }

    /// The size of a place: a little less than what the player walks between two looks, and the keys that move it. Also notes
    /// what just follows the keys.
    fn cell(&mut self, start: &World, held: &[String], seen: &mut Seen, look: u32) -> (f32, Vec<Vec<String>>) {
        let game = self.sim.shared.game.clone();
        let mut ends = Vec::new();
        let mut turns = BTreeMap::<Slot, BTreeSet<String>>::new();
        for keys in self.combos.clone() {
            // The first one is needed below.
            if !ends.is_empty() && self.began.elapsed() > self.time {
                break;
            }
            self.sim.restore(start);
            let mut before = held.to_vec();
            for _ in 0..look {
                // The goal does not matter here: the search tries the same again.
                self.tried += 1;
                if self.sim.step(Keys::of(&game, &keys, &before)).is_err() {
                    break;
                }
                before.clone_from(&keys);
            }
            let w = self.sim.world();
            for (a, b) in Seen::fields(start).zip(Seen::fields(&w)).filter(|(a, b)| a.0 == b.0 && a.1 != b.1) {
                turns.entry(a.0).or_default().insert(b.1);
            }
            ends.push(w.things.iter().filter(|t| t.alive).map(|t| (t.id, t.at)).collect::<BTreeMap<_, _>>());
        }
        // What the keys move is elsewhere than when nothing is pressed. An enemy that follows it differs less, and what it
        // carries comes later in the list or differs as much.
        let flat = |a: [f32; 3], b: [f32; 3]| (a[0] - b[0]).hypot(a[2] - b[2]);
        let mut best = 0.0;
        for t in start.things.iter().filter(|t| t.alive) {
            let Some(idle) = ends[0].get(&t.id) else { continue };
            let moved =
                ends.iter().filter_map(|e| e.get(&t.id)).map(|at| flat(*at, *idle) + (at[1] - idle[1]).abs()).sum::<f32>();
            let named = game.kinds[t.kind].name == "player";
            if moved > 0.01 && (named || moved > best * 1.05) {
                (best, seen.me) = (if named { f32::MAX } else { moved }, Some((t.id, t.kind)));
            }
        }
        // Without any effect, as in an opening scene, names and bodies must do.
        let by = |test: &dyn Fn(&Thing) -> bool| start.things.iter().find(|t| t.alive && test(t)).map(|t| (t.id, t.kind));
        seen.me = seen.me.or_else(|| by(&|t| game.kinds[t.kind].name == "player"));
        seen.me = seen.me.or_else(|| by(&|t| game.kinds[t.kind].body == Body::Character));
        let ways = seen
            .me
            .and_then(|me| Some((ends.iter().filter_map(move |e| e.get(&me.0)), start.things.iter().find(|t| t.id == me.0)?.at)));
        let far = ways.map_or(0.0, |(ends, from)| ends.map(|at| flat(*at, from)).fold(0.0, f32::max));
        // Other keys, other values.
        seen.counting.extend(turns.into_iter().filter(|t| t.1.len() > 1).map(|t| t.0));
        let place = |n: usize| seen.me.and_then(|me| ends[n].get(&me.0).copied());
        // Pointing somewhere moves nothing, but it can decide where the keys lead.
        let moves = |key: &String| {
            key.starts_with(AIM) || (0..ends.len()).any(|n| self.combos[n] == [key.clone()] && place(n) != place(0))
        };
        let walking = self.combos.iter().filter(|c| c.iter().all(moves)).cloned().collect();
        (if far > 0.1 { (far * 0.9).min(4.0) } else { 1.0 }, walking)
    }

    fn look(
        &mut self,
        start: &World,
        held: &[String],
        goal: &AST,
        named: &[usize],
        seen: &mut Seen,
        (look, clock, cell): (u32, Option<u32>, f32),
    ) -> Option<Route> {
        // ponytail: new places are dropped while this many wait; keep keys instead of worlds if a large game needs more.
        let many = start.things.len().max(1);
        let most_open = (60_000 / many).clamp(200.min(1_000_000 / many), 5000);
        let mut nodes = vec![Node { parent: 0, held: held.to_vec(), ticks: 0, far: 0, world: Some(start.clone()) }];
        let mut situations = BTreeMap::from([(seen.situation(start), Situation { tries: 0, open: BTreeSet::from([(0, 0)]) })]);
        let mut known = BTreeSet::new();
        let (me, tapped) = (seen.me, tapped(&self.sim.shared.game));
        let here = |w: &World| player(w, me).map(|i| w.things[i].at);
        // A key that is still down does nothing new, so letting it go leads to another place. That doubles the places, so the
        // first look goes without.
        let down = |keys: &[String]| {
            keys.iter().filter(|k| clock.is_some() && tapped.contains(k)).cloned().collect::<Vec<_>>().join(",")
        };
        // Long enough for the clock to count on.
        let longest = (look * 5).max(clock.unwrap_or(0) + look);
        let mut open = 1;
        let ways = if far(start, seen.me, named) > 0 { 3 } else { 2 };
        for turn in 0.. {
            // In turn: the situation tried least, the earliest place, and the one nearest to what the goal names. With only the
            // first, a game with endless new situations would hide what is near.
            let nearest = |s: &Situation| s.open.iter().map(|o| nodes[o.1].far).min().unwrap_or(u32::MAX);
            let rank = |s: &Situation| match turn % ways {
                0 => (s.tries, 0),
                1 => s.open.first().copied().unwrap_or_default(),
                _ => (nearest(s), 0),
            };
            let next = situations.values_mut().filter(|s| !s.open.is_empty()).min_by_key(|s| rank(s))?;
            let first =
                next.open.iter().copied().min_by_key(|o| if turn % ways == 2 { (nodes[o.1].far, *o) } else { (0, *o) })?;
            next.open.remove(&first);
            let from = first.1;
            next.tries += 1;
            open -= 1;
            let world = nodes[from].world.take()?;
            // The same keys go first, which makes long straight routes.
            let mut combos = self.combos.clone();
            combos.sort_by_key(|c| *c != nodes[from].held);
            self.sim.restore(&world);
            let place = self.place(seen, cell, clock, named).0;
            let source = hash(format!("{} {place} {}", seen.situation(&world), down(&nodes[from].held)).as_bytes());
            for keys in combos {
                self.sim.restore(&world);
                let mut before = nodes[from].held.clone();
                let mut last = here(&world);
                // Slow walkers need more than one look to reach another place.
                for n in 1..=longest {
                    if self.began.elapsed() > self.time {
                        return None;
                    }
                    let after = self.tick(&keys, &before, goal);
                    before.clone_from(&keys);
                    if after == After::Goal {
                        nodes.push(Node { parent: from, held: keys, ticks: n, far: 0, world: None });
                        return Some(route(&nodes));
                    }
                    if after == After::Dead {
                        if self.broken.is_some() {
                            nodes.push(Node { parent: from, held: keys, ticks: n, far: 0, world: None });
                            self.blame(route(&nodes));
                            return None;
                        }
                        break;
                    }
                    if n % look != 0 {
                        continue;
                    }
                    let (place, lively) = self.place(seen, cell, clock, named);
                    let w = self.sim.world();
                    if let Some(i) = player(&w, seen.me) {
                        seen.at(w.things[i].at);
                    }
                    let situation = seen.situation(&w);
                    let key = hash(format!("{situation} {place} {}", down(&keys)).as_bytes());
                    if known.contains(&key) {
                        // Still where it began: go on, unless a wall stops it or nothing goes on here.
                        let now = here(&w);
                        if key == source && (now != last || lively && (keys.is_empty() || clock.is_some())) {
                            last = now;
                            continue;
                        }
                        break;
                    }
                    if open < most_open {
                        known.insert(key);
                        nodes.push(Node {
                            parent: from,
                            held: keys.clone(),
                            ticks: n,
                            far: far(&w, seen.me, named),
                            world: Some(w.clone()),
                        });
                        let new = Situation { tries: 0, open: BTreeSet::new() };
                        situations.entry(situation).or_insert(new).open.insert((w.tick, nodes.len() - 1));
                        open += 1;
                    } else {
                        seen.dropped = true;
                    }
                    break;
                }
            }
            if self.spent() {
                break;
            }
        }
        None
    }
}

/// From the first node to the last one.
fn route(nodes: &[Node]) -> Route {
    let mut all = Route::new();
    let mut i = nodes.len() - 1;
    while i > 0 {
        all.push((nodes[i].held.clone(), nodes[i].ticks));
        i = nodes[i].parent;
    }
    all.reverse();
    all
}
