//! Plays again to say which rule changed a value, and when, or what each rule costs.

use crate::play::Inputs;
use crate::rules::{Cost, Watch};
use crate::run::{Play, question};
use crate::world::Game;
use std::collections::BTreeMap;
use std::rc::Rc;

/// The most lines for one value.
const MOST_LINES: usize = 20;

/// Changes by one rule on ticks that follow each other.
struct Run {
    who: String,
    /// The first and the last.
    ticks: (u32, u32),
    values: (String, String),
    count: usize,
}

/// Other texts than fractions stay as they are.
fn rounded(value: &str, by: f64) -> String {
    let number = value.parse::<f64>().ok().filter(|n| value.contains('.') && n.abs() < 1e7);
    number.map_or_else(|| value.to_string(), |n| ((n * by).round() / by + 0.0).to_string())
}

/// Plays again for `ticks` ticks and looks at `text`, such as `score` or `player.x`, after every rule and every move.
pub fn why(game: &Rc<Game>, play: &Play, ticks: u32, text: &str) -> Result<Vec<String>, Vec<String>> {
    let fail = |e: String| vec![format!("why: {e}")];
    let input = Inputs::of(game, &play.input)?;
    let sim = play.begin(game)?;
    let question = question(&sim, text).map_err(fail)?;
    let start = sim.rules.watch(question).map_err(fail)?;
    let mut out = vec![format!("why {text}: {} at the start", rounded(&start, 100.0))];
    while sim.world().tick < ticks && sim.world().over.is_none() {
        let keys = input.keys(sim.world().tick);
        if let Err(e) = sim.step(keys) {
            out.push(format!("why {text}: stopped by a mistake: {e}"));
            break;
        }
    }
    let Watch { log, .. } = sim.shared.watch.take().unwrap_or_default();
    // What a rule does on every tick is one line, also when something else changes the value back in between.
    let mut runs: Vec<Run> = Vec::new();
    for (tick, who, old, new) in log {
        match runs.iter_mut().rev().find(|r| r.who == who).filter(|r| tick - r.ticks.1 <= 1) {
            Some(r) => (r.ticks.1, r.values.1, r.count) = (tick, new, r.count + 1),
            None => runs.push(Run { who, ticks: (tick, tick), values: (old, new), count: 1 }),
        }
    }
    let mut lines: Vec<String> = runs
        .into_iter()
        .map(|Run { who, ticks: (from, to), values: (old, new), count }| {
            let when = if from == to { format!("tick {from}") } else { format!("tick {from} to {to}") };
            let often = if count == 1 { String::new() } else { format!(", in {count} changes") };
            // As short as shows the difference.
            let digits = [1e2, 1e4, 1e8].into_iter().find(|d| old == new || rounded(&old, *d) != rounded(&new, *d));
            let [old, new] = [old, new].map(|v| digits.map_or(v.clone(), |d| rounded(&v, d)));
            if old == new {
                return format!("why {text}: {when}: {who}: away from {old} and back{often}");
            }
            format!("why {text}: {when}: {who}: from {old} to {new}{often}")
        })
        .collect();
    if lines.is_empty() {
        lines.push(format!("why {text}: nothing changed it in {} ticks", sim.world().tick));
    }
    if lines.len() > MOST_LINES {
        let hidden = lines.len() - MOST_LINES;
        let half = MOST_LINES / 2;
        lines.splice(half..half + hidden, [format!("why {text}: and {hidden} more changes here")]);
    }
    out.extend(lines);
    Ok(out)
}

/// Plays again for `ticks` ticks and counts script steps, which are the same on every computer.
pub fn cost(game: &Rc<Game>, play: &Play, ticks: u32) -> Result<Vec<String>, Vec<String>> {
    let input = Inputs::of(game, &play.input)?;
    let sim = play.begin(game)?;
    sim.shared.costs.replace(Some(BTreeMap::new()));
    let (mut most, mut stopped) = ([0; 3], None);
    while sim.world().tick < ticks && sim.world().over.is_none() && stopped.is_none() {
        let keys = input.keys(sim.world().tick);
        stopped = sim.step(keys).err();
        let w = sim.world();
        let now = [w.things.iter().count(), w.physics.0.bodies.len(), w.joints()];
        most.iter_mut().zip(now).for_each(|(m, n)| *m = n.max(*m));
    }
    let limit = game.budget.script;
    let mut all: Vec<(String, Cost)> = sim.shared.costs.take().unwrap_or_default().into_iter().collect();
    crate::sort::sort_by(&mut all, |(_, a), (_, b)| (b.worst, b.steps).cmp(&(a.worst, a.steps)));
    let wide = all.iter().take(MOST_LINES).map(|(name, _)| name.chars().count()).max().unwrap_or(0).max(4);
    let mut out = vec![format!("cost: {:wide$} {:>8} {:>10} {:>11} {:>7}", "rule", "runs", "steps", "worst tick", "limit")];
    for (name, c) in all.iter().take(MOST_LINES) {
        let part = c.worst as f64 * 100.0 / limit as f64;
        out.push(format!("cost: {name:wide$} {:>8} {:>10} {:>11} {part:>6.1}%", c.runs, c.steps, c.worst));
    }
    if all.len() > MOST_LINES {
        out.push(format!("cost: and {} more rules that use less", all.len() - MOST_LINES));
    }
    let [things, bodies, joints] = most;
    out.push(format!(
        "cost: at most {things} things, {bodies} bodies and {joints} joints; rules may use {limit} steps in one tick"
    ));
    out.extend(stopped.map(|e| format!("cost: stopped by a mistake: {e}")));
    Ok(out)
}
