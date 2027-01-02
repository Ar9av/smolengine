//! Measures what an agent cannot feel: how late a key press is seen, and what happens in silence.

use crate::hud::lines;
use crate::play::{Inputs, Keys, TICKS_PER_SECOND};
use crate::run::Play;
use crate::sim::{Over, Sim, What, World};
use crate::world::Game;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// How long to wait for a press to show.
const WAIT: u32 = TICKS_PER_SECOND / 2;
/// More than this feels late: 0.1 seconds.
const LATE: u32 = 6;
/// Presses that are tried for each control. The slowest counts.
const PRESSES: usize = 4;
/// A sound or effect this many ticks before or after still belongs to what happened.
const NEAR: u32 = 3;

/// Something that a player should notice, and when.
type Moments = BTreeMap<String, Vec<u32>>;

fn seen_at_all(game: &Game, kind: usize) -> bool {
    game.kinds[kind].has_shape()
}

fn differ(a: &Sim, b: &Sim) -> bool {
    let (v, w, game) = (a.world(), b.world(), &a.shared.game);
    let hud = |w: &World| lines(game, w).into_iter().map(|l| l.1).collect::<Vec<_>>();
    let noticed = |s: &Sim| -> Vec<(u32, String)> {
        s.shared.events.borrow().iter().filter_map(|e| Some((e.tick, effect(game, &e.what)?))).collect()
    };
    let seen = |k: usize| seen_at_all(game, k) || game.look.follow.contains(&Some(k));
    let shown =
        |w: &crate::sim::World| w.things.iter().filter(|t| seen(t.kind)).map(|t| (t.id, t.at, t.turn)).collect::<Vec<_>>();
    let (p, q) = (shown(&v), shown(&w));
    let near = |a: f32, b: f32, most: f32| (a - b).abs() <= most;
    let same = |i: usize| {
        let (a, b) = (p[i], q[i]);
        a.0 == b.0 && (0..3).all(|n| near(a.1[n], b.1[n], 0.001)) && near(a.2, b.2, 0.1)
    };
    v.level != w.level
        || v.over != w.over
        || p.len() != q.len()
        || !(0..p.len()).all(same)
        || hud(&v) != hud(&w)
        || v.show.loops != w.show.loops
        || v.show.shot != w.show.shot
        || noticed(a) != noticed(b)
}

/// What a sound or an effect is called, or nothing for the rest.
fn effect(game: &Game, what: &What) -> Option<String> {
    let of = |name: &str, kind: usize| Some(format!("{name} of {}", game.kinds[kind].name));
    match what {
        What::Sound(which, ..) => Some(format!("sound \"{}\"", game.sounds[*which].name)),
        What::Hush(which) => Some(format!("hush \"{}\"", game.sounds[*which].name)),
        What::Burst(kind) => of("burst", *kind),
        What::Flash(kind) => of("flash", *kind),
        What::Squash(kind) => of("squash", *kind),
        What::Act(kind, which) => of(which, *kind),
        What::Shake => Some("shake".into()),
        What::Rumble(..) => Some("rumble".into()),
        What::Shot => Some("shot".into()),
        _ => None,
    }
}

/// A clock runs by itself, so nobody waits for a sound.
fn is_clock(ticks: &[u32], all: u32) -> bool {
    let gaps: Vec<u32> = ticks.windows(2).map(|t| t[1] - t[0]).collect();
    ticks.len() as u32 * 4 > all.max(40) || gaps.len() >= 9 && gaps.iter().all(|g| *g == gaps[0])
}

/// Plays again for `ticks` ticks. Each press is also tried without it, so what differs can only come from the press.
pub fn feel(game: &Rc<Game>, play: &Play, ticks: u32) -> Result<Vec<String>, Vec<String>> {
    let input = Inputs::of(game, &play.input)?;
    let [real, with, without] = [play.begin(game)?, play.begin(game)?, play.begin(game)?];
    let fail = |e: String| vec![format!("feel: {e}")];
    // For each control, the ticks it took and when it was pressed. `None` when nothing came of it.
    let mut delays: BTreeMap<String, Vec<(Option<u32>, u32)>> = BTreeMap::new();
    let mut moments = Moments::new();
    let mut effects = BTreeSet::new();
    let hero = |s: &Sim| {
        let w = s.world();
        let t = w.player(game);
        t.map(|t| (t.id, t.grounded, t.vel[1], game.kinds[t.kind].name.clone()))
    };
    while real.world().tick < ticks && real.world().over.is_none() {
        let now = real.world().tick;
        let keys = input.keys(now);
        for name in &keys.pressed {
            let tried = delays.entry(name.clone()).or_default();
            if tried.len() >= PRESSES {
                continue;
            }
            let world = real.snapshot();
            for s in [&with, &without] {
                s.restore(&world);
                s.shared.events.borrow_mut().clear();
            }
            let mut late = None;
            for n in 0..WAIT {
                let keys = input.keys(now + n);
                let left = |names: &[String]| names.iter().filter(|k| *k != name).cloned().collect::<Vec<_>>();
                let mut other = Keys { held: left(&keys.held), pressed: left(&keys.pressed), ..keys.clone() };
                other.amounts.retain(|a| a.0 != *name);
                // These go on after the end of the play, where a mistake is not its mistake.
                if with.step(keys).and_then(|()| without.step(other)).is_err() {
                    break;
                }
                if differ(&with, &without) {
                    late = Some(n + 1);
                    break;
                }
            }
            tried.push((late, now));
        }
        let (fields, before) = (real.world().game.clone(), hero(&real));
        real.step(keys).map_err(fail)?;
        let w = real.world();
        let mut note = |what: String| moments.entry(what).or_default().push(now);
        for ((name, _), _) in game.fields.iter().zip(fields.iter().zip(&w.game)).filter(|(_, (a, b))| a != b) {
            note(format!("{name} changed"));
        }
        match &w.over {
            Some(Over::Won) => note("the player won".into()),
            Some(Over::Lost(_)) => note("the player lost".into()),
            None => {}
        }
        if let (Some(a), Some(b)) = (before, hero(&real)) {
            if a.0 == b.0 && a.1 && !b.1 && b.2 > 1.0 {
                note(format!("{} jumped", b.3));
            }
            // From higher than a step.
            if a.0 == b.0 && !a.1 && b.1 && a.2 < -3.0 {
                note(format!("{} landed", b.3));
            }
        }
        // Taken on every tick, because the list has an end.
        for e in real.shared.events.take() {
            match e.what {
                What::Removed(kind) if seen_at_all(game, kind) => note(format!("{} removed", game.kinds[kind].name)),
                _ => effects.extend(effect(game, &e.what).map(|what| (e.tick, what))),
            }
        }
    }

    let mut out = Vec::new();
    for (name, tried) in delays {
        let nothing: Vec<String> = tried.iter().filter(|t| t.0.is_none()).map(|t| t.1.to_string()).collect();
        if let Some(most) = tried.iter().filter_map(|t| t.0).max() {
            let late = if most > LATE { ", which feels late: 6 is fine" } else { "" };
            out.push(format!(
                "feel: {name} is seen or heard {most} tick{} after it is pressed{late}",
                if most == 1 { "" } else { "s" }
            ));
        }
        if !nothing.is_empty() {
            out.push(format!("feel: {name} pressed at tick {} changed nothing for 0.5 s", nothing.join(", ")));
        }
    }
    for (what, when) in moments.into_iter().filter(|m| !m.0.ends_with(" changed") || !is_clock(&m.1, ticks)) {
        let near = |t: &u32| effects.iter().filter(|e| e.0.abs_diff(*t) <= NEAR).map(|e| e.1.clone()).collect::<BTreeSet<_>>();
        let silent: Vec<String> = when.iter().filter(|t| near(t).is_empty()).map(u32::to_string).collect();
        let felt: Vec<String> = when.iter().flat_map(near).collect::<BTreeSet<_>>().into_iter().collect();
        if silent.is_empty() {
            out.push(format!("feel: {what}: {}", felt.join(", ")));
        } else {
            let some = silent.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
            out.push(format!(
                "feel: {what} in silence, {} of {} times (tick {some}): no sound or effect",
                silent.len(),
                when.len()
            ));
        }
    }
    Ok(out)
}
