//! What somebody knows of others, and what it does about that, as the game file says it. The senses write into fields of the thing,
//! and a list of what it can do, with lists inside, asks for them. So rules, plays and `why` see all of it, and it is saved.

use crate::play::TICKS_PER_SECOND;
use crate::rules::EVENTS;
use crate::sim::{DT, Shapes, World};
use crate::stance::When;
use crate::world::{Body, Fields, Game, Kind, Reader, Value, unknown};
use serde_json::Value as Json;
use std::sync::Arc;

/// Entries of one kind, and lists inside each other.
const MOST: usize = 64;
const DEEPEST: usize = 6;
/// Ticks from one look around to the next, and how many others are looked at then.
const LOOKS: u32 = 6;
const MOST_LOOKED: usize = 8;
/// So far away is what it does not know.
const NOWHERE: f64 = 9999.0;
/// The fields that come with senses, in this order, and those that come with a list of what to do.
const KNOWS: [&str; 7] = ["knows", "knows_by", "knows_x", "knows_y", "knows_z", "knows_far", "knows_ago"];
const STATE: [&str; 2] = ["state", "state_for"];

#[derive(Clone, Debug)]
pub struct Mind {
    senses: Option<Senses>,
    /// Where the first of `KNOWS` and of `STATE` are among the fields.
    at: [usize; 2],
    nodes: Vec<Node>,
    /// The entries of the outermost list.
    roots: Vec<usize>,
}

#[derive(Clone, Debug)]
struct Senses {
    /// The kinds that it looks for.
    of: Vec<usize>,
    sight: f32,
    angle: f32,
    shares: f32,
    forgets: f32,
}

/// One entry. The first one whose condition is true is done, and of those inside it again the first.
#[derive(Clone, Debug, Default)]
struct Node {
    name: String,
    /// The condition, and how it is written.
    when: Option<(When, String)>,
    /// In ticks: nothing else begins before. For a step: then the next one begins.
    long: Option<u32>,
    kids: Vec<usize>,
    /// Whether those inside are done one after another.
    steps: bool,
    up: Option<usize>,
}

/// What a thing does now: which entry, since which tick, and whether a rule said that it is over.
#[derive(Clone, Debug)]
pub(crate) struct Thought {
    which: usize,
    pub since: u32,
    done: bool,
}

impl Mind {
    /// An entry and those around it, the outermost first.
    fn path(&self, which: usize) -> Vec<&Node> {
        let mut all: Vec<&Node> = std::iter::successors(self.nodes.get(which), |n| self.nodes.get(n.up?)).collect();
        all.reverse();
        all
    }

    /// The names of what a thing does now, the outermost first.
    pub(crate) fn names(&self, now: &Thought) -> Vec<&str> {
        self.path(now.which).iter().map(|n| n.name.as_str()).filter(|n| !n.is_empty()).collect()
    }

    /// Every name that there is, and whether it needs a rule. One with others inside can go without.
    pub(crate) fn all_names(&self) -> impl Iterator<Item = (&str, bool)> {
        self.nodes.iter().filter(|n| !n.name.is_empty()).map(|n| (n.name.as_str(), n.kids.is_empty()))
    }

    /// The first entry of a list that is to be done.
    fn choose(&self, list: &[usize], is: &impl Fn(&When) -> bool, next: &impl Fn(&[usize]) -> usize) -> Option<usize> {
        list.iter().find_map(|i| {
            let n = &self.nodes[*i];
            if !n.when.as_ref().is_none_or(|w| is(&w.0)) {
                return None;
            }
            if n.steps {
                return Some(next(&n.kids));
            }
            self.choose(&n.kids, is, next).or((!n.name.is_empty()).then_some(*i))
        })
    }
}

impl Reader {
    /// The fields that come with a mind. Everything else of it can name other kinds, so it is read later.
    pub(crate) fn mind_fields(&mut self, at: &str, v: &Json, fields: &mut Fields) {
        let knows = || {
            [Value::Thing(None), Value::Text(String::new())].into_iter().chain([0.0, 0.0, 0.0, NOWHERE, 0.0].map(Value::Float))
        };
        let state = || [Value::Text(String::new()), Value::Float(0.0)].into_iter();
        let all = [("senses", &KNOWS[..], knows().collect::<Vec<_>>()), ("thinks", &STATE[..], state().collect())];
        for (key, names, values) in all.into_iter().filter(|a| v.get(a.0).is_some()) {
            for (name, value) in names.iter().zip(values) {
                if fields.iter().any(|f| f.0 == *name) {
                    self.say(&format!("{at}.fields.{name}"), format!("this name is taken: it comes with \"{key}\""));
                }
                fields.push((name.to_string(), value));
            }
        }
    }

    pub(crate) fn mind(&mut self, at: &str, v: &Json, i: usize, kinds: &mut [Kind]) {
        if v.get("senses").or(v.get("thinks")).is_none() {
            return;
        }
        let place = |name: &str| kinds[i].fields.iter().position(|f| f.0 == name).unwrap_or(0);
        let mut mind = Mind { senses: None, at: [place(KNOWS[0]), place(STATE[0])], nodes: Vec::new(), roots: Vec::new() };
        if let Some(v) = v.get("senses") {
            let at = format!("{at}.senses");
            self.object(&at, Some(v), &["of", "sight", "angle", "shares", "forgets"]);
            let mut of = Vec::new();
            for v in v.get("of").map_or(&[][..], |o| o.as_array().map_or(std::slice::from_ref(o), Vec::as_slice)) {
                let name = self.text(&format!("{at}.of"), Some(v));
                match kinds.iter().position(|k| k.name == name) {
                    Some(k) => of.push(k),
                    None => self.say(&format!("{at}.of"), unknown("kind", name, kinds.iter().map(|k| k.name.as_str()))),
                }
            }
            if v.get("of").is_none() {
                self.say(&at, "needs \"of\": the kind that it looks and listens for, or a list of them");
            }
            if kinds[i].body == Body::Soft {
                self.say(&at, "something soft has no senses");
            }
            let mut number =
                |key: &str, usual: f32, from: f32, to: f32| self.number(&format!("{at}.{key}"), v.get(key), usual, from, to);
            mind.senses = Some(Senses {
                sight: number("sight", 15.0, 0.0, 1000.0),
                angle: number("angle", 120.0, 1.0, 360.0),
                shares: number("shares", 0.0, 0.0, 1000.0),
                forgets: number("forgets", 5.0, 0.1, 3600.0),
                of,
            });
        }
        if let Some(v) = v.get("thinks") {
            let fields = kinds[i].fields.clone();
            mind.roots = self.thinks(&format!("{at}.thinks"), v, &fields, None, &mut mind.nodes, 1);
        }
        kinds[i].mind = Some(Arc::new(mind));
    }

    /// One list of entries, and those inside them. Gives their places.
    fn thinks(
        &mut self,
        at: &str,
        v: &Json,
        fields: &Fields,
        up: Option<usize>,
        nodes: &mut Vec<Node>,
        deep: usize,
    ) -> Vec<usize> {
        let list = self.list(at, Some(v));
        let steps = up.is_some_and(|up| nodes[up].steps);
        if list.is_empty() {
            self.say(at, "must be a list like [{ \"do\": \"fight\", \"when\": \"knows\" }, { \"do\": \"rest\" }]");
        }
        let mut out = Vec::new();
        for (i, v) in list.iter().enumerate() {
            let at = format!("{at}[{i}]");
            if nodes.len() >= MOST || deep > DEEPEST {
                self.say(&at, format!("a kind can have up to {MOST} of these, and up to {DEEPEST} lists inside each other"));
                break;
            }
            // A step can be only its name.
            let get = |key: &str| if v.is_string() { Some(v).filter(|_| steps && key == "do") } else { v.get(key) };
            if !(v.is_string() && steps) {
                self.object(&at, Some(v), if steps { &["do", "for"] } else { &["do", "when", "for", "thinks", "steps"] });
            }
            let name = get("do").map_or("", |d| self.text(&format!("{at}.do"), Some(d)));
            if get("do").is_some() {
                self.name(&format!("{at}.do"), name);
            }
            if EVENTS.contains(&name) || ["notice", "knock"].contains(&name) {
                self.say(&format!("{at}.do"), format!("\"{name}\" is the name of a rule that runs by itself, pick another"));
            }
            let when = get("when").map(|w| {
                let all = w.as_array().map_or_else(|| vec![w], |a| a.iter().collect());
                let text: Vec<&str> = all.iter().filter_map(|w| w.as_str()).collect();
                (self.when(&format!("{at}.when"), w, fields, false), text.join(" or "))
            });
            let long = get("for").map(|f| self.number(&format!("{at}.for"), Some(f), 1.0, 0.02, 3600.0));
            let long = long.map(|s| (s * TICKS_PER_SECOND as f32).round() as u32);
            let inside = get("thinks").map(|t| ("thinks", t)).or(get("steps").map(|s| ("steps", s)));
            if get("thinks").is_some() && get("steps").is_some() || get("do").is_none() && inside.is_none() {
                self.say(
                    &at,
                    "needs \"do\", the name of its rule, and can have one of \"thinks\" and \"steps\", a list inside it",
                );
            }
            let me = nodes.len();
            // A list of steps always has one to do, and a name too.
            let always = when.is_none() && (!name.is_empty() || get("steps").is_some());
            if always && !steps && i + 1 < list.len() {
                self.say(&at, "has no \"when\", so those after it never have their turn: put it last");
            }
            nodes.push(Node { name: name.to_string(), when, long, kids: Vec::new(), steps: get("steps").is_some(), up });
            out.push(me);
            if let Some((key, v)) = inside {
                let kids = self.thinks(&format!("{at}.{key}"), v, fields, Some(me), nodes, deep + 1);
                nodes[me].steps &= !kids.is_empty();
                nodes[me].kids = kids;
            }
        }
        out
    }
}

impl World {
    /// Everybody with senses looks around, and forgets what was long ago.
    pub(crate) fn sense(&mut self, game: &Game, shapes: &Shapes) {
        if !game.kinds.iter().any(|k| k.mind.as_ref().is_some_and(|m| m.senses.is_some())) {
            return;
        }
        for i in self.things.awake().collect::<Vec<_>>() {
            let t = &self.things[i];
            let Some(mind) = game.kinds[t.kind].mind.as_ref().filter(|_| t.alive && !t.limp) else { continue };
            let (Some(s), at) = (&mind.senses, mind.at[0]) else { continue };
            // In the first tick the physics engine knows no walls yet.
            if (self.tick + t.id).is_multiple_of(LOOKS) && self.tick != self.entered && s.sight > 0.0 {
                // The nearest ones, without sorting all: a level can have thousands who look at each other.
                let mut all: Vec<(f32, usize)> = Vec::new();
                for n in s.of.iter().flat_map(|k| self.alive(*k)).filter(|n| *n != i) {
                    let far = self.distance(i, n);
                    if far <= s.sight && (all.len() < MOST_LOOKED || all[MOST_LOOKED - 1].0 > far) {
                        all.truncate(MOST_LOOKED - 1);
                        all.insert(all.partition_point(|a| a.0 <= far), (far, n));
                    }
                }
                let seen = all.into_iter().map(|a| a.1).find(|n| self.sees(game, shapes, i, *n, s.angle));
                seen.into_iter().for_each(|n| self.notice(game, i, n, "sight"));
            }
            let known = match self.things[i].fields.get(at) {
                Some(Value::Thing(Some(id))) => self.find(*id),
                _ => None,
            };
            let t = &mut self.things[i];
            let Some([knows, by, x, y, z, far, ago]) = t.fields.get_mut(at..at + KNOWS.len()) else { continue };
            let Value::Float(long) = ago else { continue };
            if known.is_none() || *long > f64::from(s.forgets) {
                (*knows, *by, *far, *long) = (Value::Thing(None), Value::Text(String::new()), Value::Float(NOWHERE), 0.0);
                continue;
            }
            *long += f64::from(DT);
            let to = [x, y, z].map(|v| if let Value::Float(n) = v { *n as f32 } else { 0.0 });
            let way = [0, 1, 2].map(|n| to[n] - t.at[n]);
            *far = Value::Float(f64::from(libm::sqrtf(way.iter().map(|n| n * n).sum())));
        }
    }

    /// Whether somebody has senses for things of a kind.
    pub(crate) fn minds(game: &Game, kind: usize, of: usize) -> bool {
        game.kinds[kind].mind.as_ref().and_then(|m| m.senses.as_ref()).is_some_and(|s| s.of.contains(&of))
    }

    /// Somebody notices another one, and tells those of the same mind around him. What he was told he does not tell again.
    pub(crate) fn notice(&mut self, game: &Game, i: usize, other: usize, by: &str) {
        self.learn(game, i, other, by);
        let (kind, of) = (self.things[i].kind, self.things[other].kind);
        let shares = game.kinds[kind].mind.as_ref().and_then(|m| m.senses.as_ref()).map_or(0.0, |s| s.shares);
        if shares > 0.0 {
            let friend =
                |n: &usize| *n != i && *n != other && self.things[*n].alive && Self::minds(game, self.things[*n].kind, of);
            let all: Vec<usize> = self.things.awake().filter(|n| friend(n) && self.distance(i, *n) <= shares).collect();
            all.into_iter().for_each(|n| self.learn(game, n, other, "told"));
        }
    }

    fn learn(&mut self, game: &Game, i: usize, other: usize, by: &str) {
        let Some(mind) = &game.kinds[self.things[i].kind].mind else { return };
        let (id, there, me) = (self.things[other].id, self.things[other].at, self.things[i].id);
        let long = f64::from(self.distance(i, other));
        let all = self.things[i].fields.get_mut(mind.at[0]..mind.at[0] + KNOWS.len()).filter(|_| mind.senses.is_some());
        let Some([knows, how, x, y, z, far, ago]) = all else { return };
        // What he sees himself counts more than what he hears.
        let sees = matches!(how, Value::Text(t) if t == "sight") && matches!(ago, Value::Float(n) if *n < 0.3);
        if sees && by != "sight" {
            return;
        }
        if *knows == Value::Thing(None) {
            self.told.push((me, "notice".into(), Some(Value::Thing(Some(id)))));
        }
        (*knows, *how, *far, *ago) = (Value::Thing(Some(id)), Value::Text(by.to_string()), Value::Float(long), Value::Float(0.0));
        [x, y, z].into_iter().zip(there).for_each(|(v, n)| *v = Value::Float(f64::from(n)));
    }

    /// Chooses what a thing does now. Gives the name of that and why, when something new begins.
    pub(crate) fn think(&mut self, game: &Game, i: usize) -> Option<(String, String)> {
        let t = &self.things[i];
        let mind = game.kinds[t.kind].mind.as_ref().filter(|m| !m.roots.is_empty())?;
        let now = self.tick;
        // A game that was changed while it runs can have fewer.
        let old = t.mind.clone().filter(|o| o.which < mind.nodes.len());
        let over = |o: &Thought| o.done || mind.nodes[o.which].long.is_some_and(|l| now - o.since >= l);
        let step = |o: &Thought| mind.nodes[o.which].up.is_some_and(|up| mind.nodes[up].steps);
        // What takes its time goes on. A step does not keep anybody from something more important.
        let stays = old.as_ref().filter(|o| mind.nodes[o.which].long.is_some() && !step(o) && !over(o));
        let next = |kids: &[usize]| {
            let place = old.as_ref().and_then(|o| Some((kids.iter().position(|k| *k == o.which)?, over(o))));
            place.map_or(kids[0], |(n, over)| kids[(n + usize::from(over)) % kids.len()])
        };
        let new = stays.map(|o| o.which).or_else(|| mind.choose(&mind.roots, &|w| w.is_true(t, now, false), &next));
        // A list with one step begins it again.
        let same = new.is_some() && old.as_ref().is_some_and(|o| Some(o.which) == new && !(step(o) && over(o)));
        let said = new.filter(|_| !same).map(|n| {
            let path = mind.path(n);
            let why: Vec<String> = path
                .iter()
                .map(|n| n.when.as_ref().map_or_else(|| n.name.clone(), |w| format!("{} ({})", n.name, w.1)))
                .collect();
            (mind.nodes[n].name.clone(), why.join(", in it "))
        });
        let since = if same { old.as_ref().map_or(now, |o| o.since) } else { now };
        let t = &mut self.things[i];
        t.mind = new.map(|which| Thought { which, since, done: false });
        if let Some([state, long]) = t.fields.get_mut(mind.at[1]..mind.at[1] + STATE.len()) {
            let name = new.map_or("", |n| mind.nodes[n].name.as_str());
            (*state, *long) = (Value::Text(name.to_string()), Value::Float(f64::from((now - since) as f32 * DT)));
        }
        said
    }

    /// What a thing does is over: the next step begins.
    pub(crate) fn done(&mut self, i: usize) {
        self.things[i].mind.iter_mut().for_each(|m| m.done = true);
    }
}
