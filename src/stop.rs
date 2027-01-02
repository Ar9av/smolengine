//! Stops at a place in the rules, shows what is there, and goes on or back from it. Nothing has to wait for this: a world is a
//! value and what was pressed is written down, so any place of any tick is there again after playing to it once more.

use crate::describe;
use crate::play::{Inputs, Keys};
use crate::rules::{ENDLESS, GONE, Me, Shared, ask, changes, names, shown};
use crate::run::{Play, question, seconds};
use crate::sim::{Sim, World};
use crate::why::why;
use crate::world::Game;
use rhai::{
    AST, ASTNode, Dynamic, Engine, EvalAltResult, EvalContext, Expr, FnCallExpr, Module, Position, Scope, ScriptFuncPayload,
    Stmt, StmtBlock,
};
use std::rc::Rc;

/// Ticks between two worlds that are kept.
const EVERY: u32 = 64;
/// Letters of one value.
const LONGEST: usize = 200;
/// Places that are shown for one play.
const MOST_MOVES: usize = 20;
/// Lines about what changed one part of a condition.
const MOST_CHANGES: usize = 6;

/// What no name in a rule begins with.
const MARK: &str = "*";

/// What was played: every key, and a world now and then to begin from.
#[derive(Default)]
pub struct Past {
    from: u32,
    keys: Vec<Keys>,
    marks: Vec<World>,
}

impl Past {
    /// Before each tick. Somebody who went back and plays on from there has another future.
    pub fn add(&mut self, sim: &Sim, keys: &Keys) {
        let tick = sim.world().tick;
        if self.marks.is_empty() || tick < self.from || tick > self.end() {
            *self = Self { from: tick, keys: Vec::new(), marks: vec![sim.snapshot()] };
        }
        self.keys.truncate((tick - self.from) as usize);
        self.marks.retain(|m| m.tick <= tick);
        if (tick - self.from).is_multiple_of(EVERY) && self.marks.last().is_none_or(|m| m.tick < tick) {
            // The older, the fewer: about thirty worlds for an hour, and none is far from where somebody wants to go.
            let from = self.from;
            self.marks.retain(|m| {
                let (age, n) = ((tick - m.tick) / EVERY, (m.tick - from) / EVERY);
                n.is_multiple_of(1 << (age / 4).max(1).ilog2())
            });
            self.marks.push(sim.snapshot());
        }
        self.keys.push(keys.clone());
    }

    /// The first tick that was not played.
    pub fn end(&self) -> u32 {
        self.from + self.keys.len() as u32
    }

    /// Writes down these keys for all ticks up to this one, if nothing was pressed there yet.
    pub fn reach(&mut self, tick: u32, keys: &Keys) {
        while self.end() <= tick {
            self.keys.push(keys.clone());
        }
    }

    /// How many worlds it keeps.
    pub fn kept(&self) -> usize {
        self.marks.len()
    }

    /// What was pressed in a tick.
    pub fn keys(&self, tick: u32) -> Option<&Keys> {
        self.keys.get(tick.checked_sub(self.from)? as usize)
    }

    /// Plays to the beginning of a tick. Whether there is such a one.
    pub fn to(&self, sim: &Sim, tick: u32) -> bool {
        let Some(mark) = self.marks.iter().rev().find(|m| m.tick <= tick).filter(|_| tick <= self.end()) else { return false };
        sim.restore(mark);
        for keys in self.keys.iter().take((tick - self.from) as usize).skip((mark.tick - self.from) as usize) {
            // It went well the first time.
            let _ = sim.step(keys.clone());
        }
        sim.shared.events.borrow_mut().clear();
        true
    }
}

/// One line of a rule that ran, or the end of a rule or of a movement.
struct Step {
    at: (usize, usize),
    deep: usize,
    /// What ended.
    end: Option<String>,
    /// Whether somebody wants to stop here.
    hit: bool,
    /// Whether the condition was true before this line, or after this end.
    truth: bool,
    /// It only says what the function gives back, so something before it made a change.
    plain: bool,
}

/// Where the rules went in one tick.
#[derive(Default)]
pub struct Trace {
    plan: Rc<Plan>,
    steps: Vec<Step>,
    /// How often the line or rule was there, whatever the test said.
    ran: u32,
    /// The place to look at, and what was there.
    here: Option<usize>,
    said: Vec<String>,
    rule: String,
    /// The functions that run now, each with how deep it is and the line where it is.
    calls: Vec<(usize, Rc<str>, usize)>,
}

/// A place in the rules before which one can stop.
struct Place {
    at: (usize, usize),
    /// The function that it is in, and whether it is the first thing there.
    of: Rc<str>,
    first: bool,
    plain: bool,
}

/// What to look for.
#[derive(Default)]
struct Plan {
    places: Vec<Place>,
    line: Option<usize>,
    rule: Option<String>,
    test: Option<AST>,
    truth: Option<AST>,
}

fn holds(s: &Shared, engine: &Engine, scope: &mut Scope, question: &AST) -> bool {
    ask(s, engine, scope, question).is_ok_and(|v| v.as_bool() == Ok(true))
}

/// Functions of the language that change a list or a map.
const CHANGES: &str = " append chop clear dedup drain fill_with insert mixin pad pop reverse retain set shift sort sort_by sort_desc splice truncate ";

/// Whether a function only says something.
fn looks_only(call: &FnCallExpr) -> bool {
    call.op_token.is_some() || !changes(&call.name) && !CHANGES.contains(&format!(" {} ", call.name))
}

/// Whether a value comes from looking only.
fn looks(e: &Expr) -> bool {
    let mut only = true;
    e.walk(&mut Vec::new(), &mut |path: &[ASTNode]| {
        if let Some(ASTNode::Expr(Expr::FnCall(call, _) | Expr::MethodCall(call, _))) = path.last() {
            only &= looks_only(call);
        }
        only
    });
    only
}

/// Puts a mark before everything in a block that can run: a name that no rule can write, with the number of the place. The
/// language asks for the value of each name, and so says when it comes there.
fn mark(block: &mut StmtBlock, of: &Rc<str>, top: bool, places: &mut Vec<Place>) {
    for (i, mut s) in std::mem::take(block.statements_mut()).into_iter().enumerate() {
        let at = match &s {
            Stmt::Assignment(pair) => pair.1.lhs.start_position(),
            Stmt::Expr(e) => e.start_position(),
            s => s.position(),
        };
        let plain = match &s {
            Stmt::Expr(e) => looks(e),
            Stmt::Return(value, ..) => value.as_ref().is_none_or(|v| looks(v)),
            Stmt::FnCall(call, _) => looks_only(call) && call.args.iter().all(looks),
            _ => false,
        };
        if !matches!(s, Stmt::Noop(_) | Stmt::Block(_)) {
            let name = format!("{MARK}{}", places.len()).into();
            let at = (at.line().unwrap_or(0), at.position().unwrap_or(0));
            places.push(Place { at, of: of.clone(), first: top && i == 0, plain });
            block.statements_mut().push(Stmt::Expr(Expr::Variable((None, name).into(), None, Position::NONE).into()));
        }
        // ponytail: blocks deep inside of a value, like `f(if a { b })`, are a part of their line.
        let mut inner = |b: &mut StmtBlock| mark(b, of, false, places);
        let value = |e: &mut Expr, inner: &mut dyn FnMut(&mut StmtBlock)| {
            if let Expr::Stmt(b) = e {
                inner(b);
            }
        };
        match &mut s {
            Stmt::Var(v, ..) => value(&mut v.1, &mut inner),
            Stmt::Assignment(pair) => value(&mut pair.1.rhs, &mut inner),
            Stmt::Return(Some(e), ..) | Stmt::BreakLoop(Some(e), ..) | Stmt::Expr(e) => value(e, &mut inner),
            Stmt::Switch(all, _) => all.1.expressions.iter_mut().for_each(|e| value(&mut e.rhs, &mut inner)),
            Stmt::Block(b) => inner(b),
            Stmt::If(f, _) | Stmt::While(f, _) | Stmt::Do(f, ..) | Stmt::TryCatch(f, _) => {
                inner(&mut f.body);
                inner(&mut f.branch);
            }
            Stmt::For(f, _) => inner(&mut f.2.body),
            _ => {}
        }
        block.statements_mut().push(s);
    }
}

/// Lets a game be stopped. Its rules then take longer.
fn open(sim: &mut Sim) -> Vec<Place> {
    let s = sim.shared.clone();
    let (engine, ast) = sim.rules.open();
    let (mut all, mut places) = (Module::new(), Vec::new());
    for f in ast.iter_fn_def() {
        let mut f = (**f).clone();
        let ScriptFuncPayload::Statements(body) = &mut f.body;
        mark(body, &f.name.as_str().into(), true, &mut places);
        all.set_script_fn(f);
    }
    *ast = AST::new([], all);
    // The language warns that this may change, and its version is fixed here.
    #[allow(deprecated)]
    engine.on_var(move |name, _, context| {
        let Some(n) = name.strip_prefix(MARK).and_then(|n| n.parse().ok()) else { return Ok(None) };
        // Two for each mark, as the language counts.
        s.most.set(s.most.get() + 2);
        if let Some(t) = &mut *s.trace.borrow_mut()
            && t.step(&s, &context, n)
        {
            return Err(EvalAltResult::ErrorTerminated("stopped".into(), Position::NONE).into());
        }
        Ok(Some(Dynamic::UNIT))
    });
    places
}

impl Trace {
    /// Whether this is the place to look at.
    fn step(&mut self, s: &Shared, context: &EvalContext, n: usize) -> bool {
        let plan = self.plan.clone();
        let (Place { at, of, first, plain }, deep) = (&plan.places[n], context.call_level());
        while self.calls.last().is_some_and(|c| c.0 >= deep) {
            self.calls.pop();
        }
        self.calls.push((deep, of.clone(), at.0));
        // The rest of a line belongs to it.
        if self.steps.last().is_some_and(|l| l.end.is_none() && (l.deep, l.at.0) == (deep, at.0) && l.at.1 < at.1) {
            return false;
        }
        let engine = context.engine();
        let truth = plan.truth.as_ref().is_some_and(|q| holds(s, engine, &mut names(s), q));
        let wanted = plan.line.map_or(*first && plan.rule.as_deref() == Some(of), |line| line == at.0);
        self.ran += u32::from(wanted);
        let hit = wanted
            && plan.test.as_ref().is_none_or(|test| {
                let mut all = names(s);
                for (name, _, v) in context.scope().iter() {
                    all.push_dynamic(name.to_string(), v);
                }
                holds(s, engine, &mut all, test)
            });
        let here = self.here == Some(self.steps.len());
        if here {
            self.rule = self.calls[0].1.to_string();
            self.said = locals(s, context.scope());
            let name = |of: &str| if of.starts_with("anon$") { "this function".to_string() } else { of.to_string() };
            for pair in self.calls.windows(2).rev() {
                self.said.push(format!("{} was called in line {} by {}", name(&pair[1].1), pair[0].2, name(&pair[0].1)));
            }
        }
        self.steps.push(Step { at: *at, deep, end: None, hit, truth, plain: *plain });
        here
    }
}

/// The names that a rule has here, each with its value.
fn locals(s: &Shared, scope: &Scope) -> Vec<String> {
    let w = s.world.borrow();
    let all: Vec<(&str, bool, Dynamic)> = scope.iter().collect();
    let last = |i: usize| !all[i + 1..].iter().any(|later| later.0 == all[i].0);
    let all = all.iter().enumerate().filter(|(i, (name, ..))| last(*i) && !name.is_empty() && *name != "g").map(|(_, v)| v);
    let text = |(name, _, v): &(&str, bool, Dynamic)| match v.clone().try_cast::<Me>() {
        Some(Me(i)) => format!("{name} is {}", describe::thing(&s.game, &w, i)),
        None => {
            let text = shown(v);
            let cut = if text.chars().count() > LONGEST { "..." } else { "" };
            format!("{name} is {}{cut}", text.chars().take(LONGEST).collect::<String>())
        }
    };
    all.map(text).collect()
}

/// After a rule or a movement.
pub fn after(s: &Shared, engine: &Engine, who: &dyn Fn() -> String) {
    let Some(mut t) = s.trace.take() else { return };
    let truth = t.plan.truth.as_ref().is_some_and(|q| holds(s, engine, &mut names(s), q));
    t.calls.clear();
    t.steps.push(Step { at: (0, 0), deep: 0, end: Some(who()), hit: false, truth, plain: false });
    *s.trace.borrow_mut() = Some(t);
}

/// Where somebody wants to stop.
enum Stop {
    Place,
    Tick(u32),
    Mistake,
    /// The condition, and the ticks in which it became true.
    True(String, Option<Vec<u32>>),
}

/// The kinds of steps one can go.
#[derive(Clone, Copy, PartialEq)]
pub enum Unit {
    Line,
    Rule,
    Tick,
}

/// A play that can be looked at anywhere.
pub struct Stopper {
    sim: Sim,
    stop: Stop,
    plan: Rc<Plan>,
    /// The tick that `steps` are from, whether the condition was true before it, and the mistake that ended it.
    tick: Option<u32>,
    was: bool,
    steps: Vec<Step>,
    mistake: Option<String>,
    ran: u32,
    /// The tick, and which of its steps comes next.
    pub at: (u32, usize),
}

/// The line or rule in a text like `12`, `line 12`, `game.rhai:12` or `bat_touch`.
fn place(text: &str, ast: &AST) -> Option<(Option<usize>, Option<String>)> {
    let digits = text.strip_prefix("game.rhai:").or_else(|| text.strip_prefix("line ")).unwrap_or(text).trim();
    if let Ok(line) = digits.parse() {
        return Some((Some(line), None));
    }
    ast.iter_fn_def().any(|f| f.name == text).then(|| (None, Some(text.to_string())))
}

impl Stopper {
    /// `sim` is another one of the same game, and `text` says where to stop.
    pub fn new(mut sim: Sim, text: &str) -> Result<Self, String> {
        let mut plan = Plan { places: open(&mut sim), ..Plan::default() };
        let ast = sim.rules.open().1;
        let text = text.trim();
        let (head, test) = text.split_once(" if ").map_or((text, None), |(a, b)| (a.trim(), Some(b)));
        let stop = if text == "mistake" {
            Stop::Mistake
        } else if let Some(tick) = text.strip_prefix("tick ").and_then(|n| n.trim().parse().ok()) {
            Stop::Tick(tick)
        } else if let Some((line, rule)) = place(head, ast) {
            let here = |p: &&Place| line.is_none_or(|l| p.at.0 == l) && rule.as_deref().is_none_or(|r| *r == *p.of);
            let Some(place) = plan.places.iter().find(here) else {
                let near = plan.places.iter().map(|p| p.at.0).min_by_key(|l| l.abs_diff(line.unwrap_or(0)));
                let hint = near.map_or(String::new(), |n| format!(", the nearest that does is {n}"));
                return Err(
                    line.map_or(format!("nothing runs in {head}"), |n| format!("nothing runs in line {n} of game.rhai{hint}"))
                );
            };
            let names = ast.iter_fn_def().find(|f| *f.name == *place.of).map(|f| inside(f)).unwrap_or_default();
            plan.test = test.map(|t| sim.rules.question_about(t, &names)).transpose()?;
            (plan.line, plan.rule) = (line, rule);
            Stop::Place
        } else {
            let ast = question(&sim, text).map_err(|e| {
                format!("{e}. Stop at a condition like \"player.hp < 1\", a line like 42 or \"42 if speed > 3\", a rule like player_touch, \"tick 90\" or \"mistake\"")
            })?;
            plan.truth = Some(ast);
            Stop::True(text.to_string(), None)
        };
        let (at, steps) = ((0, 0), Vec::new());
        Ok(Self { sim, stop, plan: plan.into(), tick: None, was: false, steps, mistake: None, ran: 0, at })
    }

    /// Plays all of it, to know in which ticks the condition becomes true. Asking after each rule is much faster than after each line.
    fn ticks(&mut self, past: &Past) -> Result<(), String> {
        let (Stop::True(_, found), Some(truth)) = (&mut self.stop, &self.plan.truth) else { return Ok(()) };
        let all = found.insert(Vec::new());
        past.to(&self.sim, past.from);
        if self.sim.rules.is_true(truth).or_else(|e| if e == GONE { Ok(false) } else { Err(e) })? {
            all.push(past.from);
        }
        self.sim.rules.watch(truth.clone())?;
        for keys in &past.keys {
            if self.sim.step(keys.clone()).is_err() {
                break;
            }
        }
        let log = self.sim.shared.watch.take().unwrap_or_default().log;
        // The end of a tick is only noticed in the next one.
        all.extend(log.iter().filter(|l| l.3 == "true").flat_map(|l| [l.0.saturating_sub(1).max(past.from), l.0]));
        all.push(past.end() - 1);
        all.dedup();
        Ok(())
    }

    /// Writes down where the rules go in a tick. Whether there is such a tick.
    fn trace(&mut self, past: &Past, tick: u32, here: Option<usize>) -> bool {
        let Some(keys) = past.keys(tick) else { return false };
        if self.tick == Some(tick) && here.is_none() {
            return true;
        }
        // The one after the last is there already.
        if self.tick.is_none_or(|t| t + 1 != tick) || self.mistake.is_some() || self.sim.world().tick != tick {
            past.to(&self.sim, tick);
        }
        let s = self.sim.shared.clone();
        s.most.set(ENDLESS);
        let truth = |sim: &Sim| self.plan.truth.as_ref().is_some_and(|q| sim.rules.is_true(q).unwrap_or(false));
        self.was = truth(&self.sim);
        *s.trace.borrow_mut() = Some(Box::new(Trace { plan: self.plan.clone(), here, ..Trace::default() }));
        let result = self.sim.step(keys.clone());
        let mut t = s.trace.take().unwrap_or_default();
        s.events.borrow_mut().clear();
        if here.is_some() {
            // The world is now in the middle of a tick.
            (self.tick, self.steps) = (None, Vec::new());
            *s.trace.borrow_mut() = Some(t);
            return true;
        }
        if result.is_ok() {
            let end = Some("the end of the tick".to_string());
            t.steps.push(Step { at: (0, 0), deep: 0, end, hit: false, truth: truth(&self.sim), plain: false });
        }
        self.ran += t.ran;
        (self.tick, self.steps, self.mistake) = (Some(tick), t.steps, result.err());
        true
    }

    /// Goes to the next place to stop, or to the first one that is not before this one.
    pub fn next(&mut self, past: &Past, first: bool) -> bool {
        let (from, step) = self.at;
        let mut tick = from;
        loop {
            if let Stop::True(_, Some(all)) = &self.stop {
                let Some(next) = all.iter().find(|t| **t >= tick) else { return false };
                tick = *next;
            }
            if past.keys(tick).is_none() {
                return false;
            }
            if self.stops_in(past, tick, if tick != from { 0 } else { step + usize::from(!first) }) {
                return true;
            }
            tick += 1;
        }
    }

    /// Goes to the first place to stop in this tick, from this step on. Whether there is one.
    fn stops_in(&mut self, past: &Past, tick: u32, least: usize) -> bool {
        let found = self.trace(past, tick, None).then(|| self.stops(past).into_iter().find(|i| *i >= least)).flatten();
        self.at = found.map_or(self.at, |i| (tick, i));
        found.is_some()
    }

    /// The same for a tick that was just played. Somebody who plays on from a place does not stop there again.
    pub fn played(&mut self, past: &Past, tick: u32) -> bool {
        let least = if self.at.0 == tick { self.at.1 + 1 } else { 0 };
        self.tick.take_if(|t| *t == tick);
        self.stops_in(past, tick, least)
    }

    /// Goes to the first line of a tick.
    pub fn enter(&mut self, past: &Past, tick: u32) {
        self.tick = None;
        self.trace(past, tick, None);
        self.at = (tick, self.starts(Unit::Line).first().copied().unwrap_or(0));
    }

    /// The places of this tick where to stop.
    fn stops(&self, past: &Past) -> Vec<usize> {
        let lines = |i: &usize| self.steps[*i].end.is_none();
        let all = 0..self.steps.len();
        match &self.stop {
            Stop::Place => all.filter(|i| self.steps[*i].hit).collect(),
            Stop::Tick(n) => Some(0).filter(|_| self.tick == Some(*n)).into_iter().collect(),
            Stop::Mistake => self.mistake.iter().filter_map(|_| all.clone().rev().find(lines)).collect(),
            Stop::True(..) => {
                let before = |i: usize| if i == 0 { self.was } else { self.steps[i - 1].truth };
                let mut out: Vec<usize> = all.filter(|i| self.steps[*i].truth && !before(*i)).map(|i| self.culprit(i)).collect();
                if self.was && self.tick == Some(past.from) {
                    out.insert(0, 0);
                }
                out
            }
        }
    }

    /// The line before this step that made the difference.
    fn culprit(&self, seen: usize) -> usize {
        let s = &self.steps;
        // What happens between two rules is no line.
        let Some(mut i) = seen.checked_sub(1).filter(|i| s[*i].end.is_none()) else { return seen };
        while s[i].plain {
            let caller = (0..i).rev().take_while(|n| s[*n].end.is_none()).find(|n| s[*n].deep < s[i].deep);
            let Some(caller) = caller else { break };
            i = caller;
        }
        i
    }

    /// Where such steps begin in the tick.
    fn starts(&self, unit: Unit) -> Vec<usize> {
        let line = |i: usize| self.steps[i].end.is_none();
        match unit {
            Unit::Tick => vec![0],
            _ => (0..self.steps.len()).filter(|i| line(*i) && (unit == Unit::Line || *i == 0 || !line(*i - 1))).collect(),
        }
    }

    /// Goes one step, back or forward. Whether there was one.
    pub fn go(&mut self, past: &Past, unit: Unit, back: bool) -> bool {
        // A tick back is the one before, also from the middle of one.
        let here = if unit != Unit::Tick {
            self.at.1
        } else if back {
            0
        } else {
            usize::MAX
        };
        let (mut tick, mut step) = (self.at.0, Some(here));
        loop {
            if !self.trace(past, tick, None) {
                return false;
            }
            let all = self.starts(unit);
            let found = match (back, step) {
                (false, None) => all.first(),
                (false, Some(s)) => all.iter().find(|i| **i > s),
                (true, None) => all.last(),
                // Not to the beginning of the rule it is in.
                (true, Some(s)) if unit == Unit::Rule => {
                    let own = all.iter().rposition(|i| *i <= s).unwrap_or(0);
                    if self.steps.get(s).is_some_and(|s| s.end.is_some()) {
                        all.get(own)
                    } else {
                        own.checked_sub(1).map(|n| &all[n])
                    }
                }
                (true, Some(s)) => all.iter().rev().find(|i| **i < s),
            };
            if let Some(i) = found {
                self.at = (tick, *i);
                return true;
            }
            step = None;
            match tick.checked_add_signed(if back { -1 } else { 1 }) {
                Some(next) => tick = next,
                None => return false,
            }
        }
    }

    /// Does what `text` says: `next`, `line`, `rule 3`, `tick 10` or `back tick 10`. The error says what is wrong with it.
    pub fn walk(&mut self, past: &Past, text: &str) -> Result<(), String> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let (back, words) = if words.first() == Some(&"back") { (true, &words[1..]) } else { (false, &words[..]) };
        let wrong =
            || format!("\"{text}\" is no step: write line, rule, tick, \"tick 10\", \"back line\", \"back tick 10\" or next");
        if (words, back) == (&["next"], false) {
            return self.next(past, false).then_some(()).ok_or_else(|| "it never stops there again in this play".into());
        }
        let many = match words.get(1) {
            None => 1,
            Some(n) => n.parse::<u32>().ok().filter(|n| (1..=crate::run::LONGEST).contains(n)).ok_or_else(wrong)?,
        };
        let unit = match words[..] {
            ["line" | "lines", ..] => Unit::Line,
            ["rule" | "rules", ..] => Unit::Rule,
            ["tick" | "ticks", ..] => Unit::Tick,
            _ => return Err(wrong()),
        };
        for n in 0..many {
            if !self.go(past, unit, back) {
                let end = if back { "begins" } else { "ends" };
                return Err(format!("the play {end} after {n} of these steps"));
            }
        }
        Ok(())
    }

    /// What is at this place, in lines of text.
    pub fn show(&mut self, past: &Past) -> Vec<String> {
        let (tick, i) = self.at;
        if !self.trace(past, tick, None) {
            return vec!["nothing was played".into()];
        }
        let Some((line, end, truth)) = self.steps.get(i).map(|s| (s.at.0, s.end.clone(), s.truth)) else {
            return vec![format!("{}: no rule runs in it", seconds(tick))];
        };
        let was = if i == 0 { self.was } else { self.steps[i - 1].truth };
        let made = self.stops(past).contains(&i);
        let mistake = self.mistake.clone().filter(|_| !self.steps[i..].iter().skip(1).any(|s| s.end.is_none()));
        self.trace(past, tick, Some(i));
        let s = self.sim.shared.clone();
        let t = s.trace.take().unwrap_or_default();
        let mut out = Vec::new();
        match end {
            Some(end) => out.push(format!("{}: after {end}", seconds(tick))),
            None => {
                out.push(format!("{}: before line {line} in {}", seconds(tick), t.rule));
                let source: Vec<&str> = s.game.rules.lines().collect();
                for n in line.saturating_sub(2).max(1)..=(line + 1).min(source.len()) {
                    out.push(format!("{} {n:>4}  {}", if n == line { ">" } else { " " }, source[n - 1]));
                }
            }
        }
        if let (Stop::True(text, _), true) = (&self.stop, made) {
            out.push(match (was, truth && line == 0) {
                (true, _) => format!("`{text}` is true from the start"),
                (false, true) => format!("`{text}` became true here, not by a line of a rule"),
                (false, false) => format!("this line makes `{text}` true"),
            });
        }
        out.extend(mistake.map(|m| format!("the play ends here: {m}")));
        out.extend(t.said);
        out.extend(describe::fields(&s.game, &s.world.borrow()));
        out
    }

    /// The parts of the condition, for somebody who wants to know what changed them.
    pub fn condition(&self) -> Option<&str> {
        if let Stop::True(text, _) = &self.stop { Some(text) } else { None }
    }
}

/// Plays again for `ticks` ticks and shows what is at the place that `text` names, and after each of the steps in `go`.
pub fn stop(game: &Rc<Game>, play: &Play, ticks: u32, text: &str, go: &str) -> Result<Vec<String>, Vec<String>> {
    let input = Inputs::of(game, &play.input)?;
    let sim = play.begin(game)?;
    let (mut past, mut failed) = (Past::default(), false);
    while sim.world().tick <= ticks && sim.world().over.is_none() {
        let (tick, keys) = (sim.world().tick, input.keys(sim.world().tick));
        past.add(&sim, &keys);
        failed = sim.step(keys).is_err();
        if failed {
            break;
        }
        // One more than was played is only for a mistake in it.
        if tick == ticks {
            past.keys.pop();
        }
    }
    if past.keys.is_empty() {
        return Err(vec!["stop: nothing was played".into()]);
    }
    let fail = |e: String| vec![format!("stop: {e}")];
    past.to(&sim, past.from);
    let mut s = Stopper::new(sim, text).map_err(fail)?;
    s.ticks(&past).map_err(fail)?;
    if !s.next(&past, true) {
        let end = past.end();
        if s.ran > 0 {
            return Ok(vec![format!(
                "stop: {text}: it ran {} times in {end} ticks, and the test was true before none of them",
                s.ran
            )]);
        }
        let more = match play.ticks {
            _ if failed => ", which ends with a mistake",
            None => "; --ticks makes the play longer",
            Some(_) => "",
        };
        return Ok(vec![format!("stop: {text}: never in the {end} ticks of this play{more}")]);
    }
    let first = s.at.0;
    let mut out = s.show(&past);
    for (n, one) in go.split([',', ';']).map(str::trim).filter(|m| !m.is_empty()).enumerate() {
        if n == MOST_MOVES {
            return Err(vec![format!("stop: --go takes up to {MOST_MOVES} steps, and each can have a number: line 5")]);
        }
        out.push(format!("then {one}:"));
        match s.walk(&past, one) {
            Ok(()) => out.extend(s.show(&past)),
            Err(e) => {
                out.push(e);
                break;
            }
        }
    }
    let mut out: Vec<String> = out.into_iter().map(|line| format!("stop: {line}")).collect();
    let parts = s.condition().map(|c| s.sim.rules.pieces(c)).unwrap_or_default();
    for part in parts.iter().take(3) {
        let mut lines = why(game, play, first + 1, part)?;
        let many = lines.len();
        if many > MOST_CHANGES {
            lines.drain(1..many - MOST_CHANGES);
        }
        out.append(&mut lines);
    }
    Ok(out)
}

/// The names that a function gives to something.
fn inside(f: &rhai::ScriptFuncDef) -> Vec<String> {
    let mut out: Vec<String> = f.params.iter().map(|p| p.to_string()).collect();
    let ScriptFuncPayload::Statements(body) = &f.body;
    for s in body.statements() {
        s.walk(&mut Vec::new(), &mut |path: &[ASTNode]| {
            match path.last() {
                Some(ASTNode::Stmt(Stmt::Var(v, ..))) => out.push(v.0.name.to_string()),
                Some(ASTNode::Stmt(Stmt::For(v, _))) => {
                    out.push(v.0.name.to_string());
                    out.extend(v.1.as_ref().map(|c| c.name.to_string()));
                }
                _ => {}
            }
            true
        });
    }
    out
}
