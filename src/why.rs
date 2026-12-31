//! Says which rule changed a value, and when.

use crate::play::Inputs;
use crate::rules::Watch;
use crate::run::{Play, level, question};
use crate::sim::Sim;
use crate::world::Game;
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
    let actions: Vec<&str> = game.controls.iter().map(|c| c.0.as_str()).collect();
    let input = Inputs::parse(&play.input, &actions)?;
    let sim = Sim::new(game, play.seed, level(game, play.level.as_deref())?)?;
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
