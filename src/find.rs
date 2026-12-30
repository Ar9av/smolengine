//! Searches for keys that make something true. It tries keys on copies of the world and always continues from the
//! situation it has tried least, so it soon gets from "carries a crystal" to "delivered it". Nothing in it is random.

use crate::play::{Inputs, Keys};
use crate::rules::GONE;
use crate::run::{Play, level, play, question, seconds};
use crate::sim::{Sim, Thing, World, hash};
use crate::world::{Body, Game, Value};
use rhai::AST;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Ticks to try for each goal. Small games need 15 seconds for them on a laptop.
const MOST_TRIED: u32 = 1_000_000;
/// Ticks to spend on making a route shorter.
const TIDYING: u32 = 60_000;
/// Heavy games stop here instead, before the tools of an agent give up. Only then does the answer depend on the machine.
const MOST_TIME: Duration = Duration::from_secs(90);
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

/// What to look for.
#[derive(Clone, Debug, Default)]
pub struct Search {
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
        combos: combos(&controls),
        most: search.most.unwrap_or(MOST_TRIED),
        tried: 0,
        began: Instant::now(),
        broken: None,
        before: search.from.clone(),
        from: Vec::new(),
    };

    for tick in 0..before.end() {
        s.sim.step(before.keys(tick)).map_err(|e| one(format!("from: {e}")))?;
        if s.sim.world().over.is_some() {
            return Err(one(format!("from: the game is over at {}, before the search begins", seconds(tick + 1))));
        }
    }
    let mut held = if before.end() > 0 { before.keys(before.end() - 1).held } else { Vec::new() };
    if let (Some(text), Some(q)) = (&search.stay, &s.stay)
        && !s.sim.rules.is_true(q).map_err(|e| one(format!("while: `{text}`: {e}")))?
    {
        return Err(one(format!("while: `{text}` is false from the start: {}", s.sim.rules.parts(text))));
    }
    let mut at = Vec::new();
    for (text, goal) in search.goals.iter().zip(&goals) {
        let start = s.sim.snapshot();
        match s.sim.rules.is_true(goal) {
            Ok(true) if at.is_empty() && start.tick == 0 => {
                return Err(one(format!(
                    "`{text}` is true before any key is pressed; ask for what must happen first, then for this"
                )));
            }
            Ok(true) => {
                at.push(start.tick);
                continue;
            }
            Err(e) if e != GONE => return Err(one(format!("`{text}`: {e}"))),
            _ => {}
        }
        s.tried = 0;
        let named: Vec<usize> = words(text).filter_map(|w| game.kind(w)).collect();
        let missing = |k: &usize| !named.contains(k) && start.things.iter().all(|t| !t.alive || t.kind != *k);
        let mut seen = Seen { shots: (0..game.kinds.len()).filter(missing).collect(), ..Seen::default() };
        let Some(route) = s.reach(&start, &held, goal, &named, &mut seen) else {
            if let Some(e) = s.broken {
                return Err(vec![e]);
            }
            let mut said = vec![format!("not found: `{text}`, after trying {} ticks. {}", s.tried, seen.why)];
            if let Some(last) = at.last() {
                let keys = write(&search.from, &s.from);
                said.push(format!(
                    "`{}` was reached at {} with: {keys}\nThe search went on from there only. If that is a dead end, ask for more in that goal.",
                    search.goals[at.len() - 1],
                    seconds(*last)
                ));
            }
            said.push(seen.tell(game));
            return Err(said);
        };
        let (route, end) = s.tidy(&start, &held, goal, route);
        s.sim.restore(&end);
        held = route.last().map_or(held, |r| r.0.clone());
        s.from.extend(route);
        at.push(end.tick);
    }

    // The proof: these keys, from the start, as `play` reads them.
    let (end, last) = (s.sim.snapshot(), search.goals[goals.len() - 1].clone());
    let mut p = Play { input: write(&search.from, &s.from), seed: search.seed, level: search.level.clone(), ..Play::default() };
    p.expect.extend(search.stay.clone());
    p.until = Some(last.clone());
    let mut r = play(game, &p)?;
    if r.ticks != end.tick {
        // It was true earlier too, so only the time says which one is meant.
        p.until = None;
        p.ticks = Some(end.tick);
        p.expect.push(if last == "over" { "won || lost != \"\"".into() } else { last });
        r = play(game, &p)?;
    }
    if r.hash != end.hash() || !r.failures.is_empty() {
        return Err(vec![format!("a mistake in smolengine: it found `{}`, but playing that ends differently", p.input)]);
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

/// The route as a text that `play` reads.
fn write(from: &str, route: &Route) -> String {
    let mut joined: Route = Vec::new();
    for (keys, ticks) in route {
        match joined.last_mut() {
            Some(last) if last.0 == *keys => last.1 += ticks,
            _ => joined.push((keys.clone(), *ticks)),
        }
    }
    let steps =
        joined.iter().map(|(keys, n)| if keys.is_empty() { format!("wait {n}") } else { format!("hold {} {n}", keys.join(",")) });
    Some(from.trim().trim_end_matches(';').to_string())
        .filter(|f| !f.is_empty())
        .into_iter()
        .chain(steps)
        .collect::<Vec<_>>()
        .join("; ")
}

/// The character that the keys move, or else what is called "player".
fn player(game: &Game, w: &World) -> Option<usize> {
    let character = w.things.iter().position(|t| t.alive && game.kinds[t.kind].body == Body::Character);
    let named = || w.things.iter().position(|t| t.alive && game.kinds[t.kind].name == "player");
    named().or(character)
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
    low: Option<[f32; 3]>,
    high: [f32; 3],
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
            if known.len() <= most {
                known.insert(value.clone());
            }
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
        let low = self.low.get_or_insert(at);
        if self.high == [0.0; 3] {
            self.high = at;
        }
        for n in 0..3 {
            low[n] = low[n].min(at[n]);
            self.high[n] = self.high[n].max(at[n]);
        }
    }

    /// How far it got, in words.
    fn tell(&self, game: &Game) -> String {
        let mut parts = Vec::new();
        if let Some(low) = self.low {
            let axis = |n: usize| format!("{} {:.1} to {:.1}", ["x", "y", "z"][n], low[n], self.high[n]);
            parts.push(format!("the player got to {}, {}, {}", axis(0), axis(1), axis(2)));
        }
        for (i, (name, _)) in game.fields.iter().enumerate() {
            let Some(values) = self.values.get(&(None, i)) else { continue };
            let some: Vec<&str> = values.iter().take(6).map(String::as_str).collect();
            let more = if values.len() > 6 { ", ..." } else { "" };
            parts.push(format!("{name} was {}{more}", some.join(", ")));
        }
        parts.join("; ")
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
fn far(game: &Game, w: &World, named: &[usize]) -> u32 {
    let Some(me) = player(game, w) else { return 0 };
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
    /// What a rule did wrong. A game with such a mistake must be mended first, so the search ends.
    broken: Option<String>,
    /// What was pressed before the search.
    before: String,
    /// The route to the last goal that was reached.
    from: Route,
}

impl Searcher {
    fn tick(&mut self, held: &[String], before: &[String], goal: &AST) -> After {
        let pressed = held.iter().filter(|k| !before.contains(k)).cloned().collect();
        self.tried += 1;
        // Those of other routes.
        self.sim.shared.events.borrow_mut().clear();
        let failed = self.sim.step(Keys { held: held.to_vec(), pressed });
        let (steps, most) = (self.sim.shared.steps.get(), self.sim.shared.game.budget.script);
        let heavy = || format!("{steps} script steps in one tick, over the limit of {most} (budget.script in game.json)");
        if let Err(e) = failed.and_then(|()| if steps > most { Err(heavy()) } else { Ok(()) }) {
            self.broken.get_or_insert(e);
            return After::Dead;
        }
        // A thing that is gone makes a question false: it may come back.
        let is = |q: &AST| self.sim.rules.is_true(q).unwrap_or(false);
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
            while i + size <= best.0.len() && self.tried < until {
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
            if best.0.get(i).is_some_and(|r| r.0.len() == 2) && self.tried < until {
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
        let me = player(game, &w);
        let (mut all, mut lively) = (String::new(), clock.is_some());
        if let Some(t) = me.map(|i| &w.things[i]) {
            let way = i32::from(t.vel[1] > 1.0) - i32::from(t.vel[1] < -1.0);
            all = format!("{:?} {} {way}", t.at.map(|n| block(n, cell)), t.grounded);
            lively |= !t.grounded;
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
            let cell = self.cell(start, held, seen, look);
            if let Some(route) = self.look(start, held, goal, named, seen, (look, clock, cell)) {
                return Some(route);
            }
            if self.spent() {
                let time = if self.tried < self.most { "Its time was over, on this computer. " } else { "" };
                seen.why = format!("{time}This proves nothing. Nearer goals before it make it easier: \"score == 1\" \"won\".");
                return None;
            }
        }
        seen.why = "It tried every place it could tell apart, so this may be impossible.".into();
        None
    }

    /// Says which keys lead to what a rule did wrong.
    fn blame(&mut self, route: Route) {
        let all: Route = self.from.iter().cloned().chain(route).collect();
        let keys = write(&self.before, &all);
        self.broken = self.broken.take().map(|e| format!("a rule fails: {e}\nkeys that lead there: {keys}"));
    }

    fn spent(&self) -> bool {
        self.tried >= self.most || self.began.elapsed() > MOST_TIME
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
            if began.elapsed() > MOST_TIME / 8 {
                break;
            }
        }
        seen.counting.extend(changes.into_iter().filter(|c| c.1 >= 3).map(|c| c.0));
        None
    }

    /// The size of a place: a little less than what the player walks between two looks. Also notes what just follows the keys.
    fn cell(&mut self, start: &World, held: &[String], seen: &mut Seen, look: u32) -> f32 {
        let game = self.sim.shared.game.clone();
        let (mut far, mut turns) = (0.0f32, BTreeMap::<Slot, BTreeSet<String>>::new());
        for keys in self.combos.clone() {
            self.sim.restore(start);
            let mut before = held.to_vec();
            for _ in 0..look {
                // The goal does not matter here: the search tries the same again.
                let pressed = keys.iter().filter(|k| !before.contains(k)).cloned().collect();
                self.tried += 1;
                if self.sim.step(Keys { held: keys.clone(), pressed }).is_err() {
                    break;
                }
                before.clone_from(&keys);
            }
            let w = self.sim.world();
            for (a, b) in Seen::fields(start).zip(Seen::fields(&w)).filter(|(a, b)| a.0 == b.0 && a.1 != b.1) {
                turns.entry(a.0).or_default().insert(b.1);
            }
            let at = |w: &World| player(&game, w).map(|i| w.things[i].at);
            if let (Some(a), Some(b)) = (at(start), at(&w)) {
                far = far.max((a[0] - b[0]).hypot(a[2] - b[2]));
            }
        }
        // Other keys, other values.
        seen.counting.extend(turns.into_iter().filter(|t| t.1.len() > 1).map(|t| t.0));
        if far > 0.1 { (far * 0.9).min(4.0) } else { 1.0 }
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
        let most_open = (60_000 / start.things.len().max(1)).clamp(200, 5000);
        let mut nodes = vec![Node { parent: 0, held: held.to_vec(), ticks: 0, far: 0, world: Some(start.clone()) }];
        let mut situations = BTreeMap::from([(seen.situation(start), Situation { tries: 0, open: BTreeSet::from([(0, 0)]) })]);
        let mut known = BTreeSet::new();
        let game = self.sim.shared.game.clone();
        let here = |w: &World| player(&game, w).map(|i| w.things[i].at);
        let mut open = 1;
        let ways = if far(&game, start, named) > 0 { 3 } else { 2 };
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
            let source = hash(format!("{} {}", seen.situation(&world), self.place(seen, cell, clock, named).0).as_bytes());
            for keys in combos {
                self.sim.restore(&world);
                let mut before = nodes[from].held.clone();
                let mut last = here(&world);
                // Slow walkers need more than one look to reach another place.
                for n in 1..=look * 5 {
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
                    if let Some(i) = player(&self.sim.shared.game, &w) {
                        seen.at(w.things[i].at);
                    }
                    let situation = seen.situation(&w);
                    let key = hash(format!("{situation} {place}").as_bytes());
                    if known.contains(&key) {
                        // Still where it began: go on, unless a wall stops it or nothing goes on here.
                        let now = here(&w);
                        if key == source && (now != last || lively) {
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
                            far: far(&game, &w, named),
                            world: Some(w.clone()),
                        });
                        let new = Situation { tries: 0, open: BTreeSet::new() };
                        situations.entry(situation).or_insert(new).open.insert((w.tick, nodes.len() - 1));
                        open += 1;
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
