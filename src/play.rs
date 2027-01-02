//! Input scripts: how an agent presses buttons, e.g. `hold right 0-180; tap jump 45`.
//! A time is a tick (60 per second) or seconds with an `s`: `hold right 0-3s`.
//! A hold covers its first tick and stops just before its last. Holds that meet are one long press.
//! Without a start, a step begins when all steps before it are over: `hold right 2s; wait 1s; hold up,left 90; tap jump`.
//! `hold right:0.3 2s` is a stick that leans a little, and `set volume 0.5` a slider, switch, choice or line of a list in the HUD.

use crate::aim::Aim;
use crate::world::{Game, unknown};
use std::collections::BTreeSet;

pub const TICKS_PER_SECOND: u32 = 60;
/// A stick or trigger that is all the way down. So few steps look smooth, and every system rounds to the same ones.
pub const FULL: u8 = 15;
/// From here on, a control counts as held.
pub const HOLDS: u8 = 6;

/// The controls that are down in one tick, and those that went down in it.
#[derive(Clone, Debug, Default)]
pub struct Keys {
    pub held: Vec<String>,
    pub pressed: Vec<String>,
    /// Where each of two players points from now on. None: there, where it was before.
    pub aim: [Option<Aim>; 2],
    /// How far down some controls are, from 1 to `FULL`. One that is held and not here is all the way down.
    pub amounts: Vec<(String, u8)>,
    /// What was chosen on the screen: in which line of the HUD, and which of its values. See `Sets` in src/world.rs.
    pub sets: Vec<(usize, u32)>,
}

impl Keys {
    /// From 0 to 1.
    pub fn amount(&self, name: &str) -> f64 {
        let leans = self.amounts.iter().find(|a| a.0 == name).map(|a| a.1);
        let held = || if self.held.iter().any(|k| k == name) { FULL } else { 0 };
        f64::from(leans.unwrap_or_else(held).min(FULL)) / f64::from(FULL)
    }

    /// From names as in a search: controls, and `aim ghost`.
    pub fn of(game: &Game, all: &[String], before: &[String]) -> Self {
        let held: Vec<String> = all.iter().filter(|k| !k.starts_with(AIM)).cloned().collect();
        let pressed = held.iter().filter(|k| !before.contains(k)).cloned().collect();
        let aim = all.iter().find_map(|k| game.kind(k.strip_prefix(AIM)?)).map(Aim::Kind);
        Self { held, pressed, aim: [aim, None], ..Self::default() }
    }
}

/// What begins a step that points at something.
pub const AIM: &str = "aim ";

#[derive(Clone, Debug, PartialEq)]
struct Span {
    action: String,
    amount: u8,
    from: u32,
    to: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inputs {
    spans: Vec<Span>,
    /// From which tick on which player points where. The world remembers it.
    aims: Vec<(u32, usize, Aim)>,
    /// At which tick which line of the HUD gets which value.
    sets: Vec<(u32, usize, u32)>,
    /// The first tick after which nothing is held or waited for.
    end: u32,
}

impl Inputs {
    /// Reads a script for a game, or returns every mistake in it at once.
    pub fn of(game: &Game, script: &str) -> Result<Self, Vec<String>> {
        let actions: Vec<&str> = game.controls.iter().map(|c| c.0.as_str()).collect();
        let all = Self::read(script, &actions, Some(game))?;
        if !all.aims.is_empty() && !game.aims {
            return Err(vec![
                "`aim` does nothing in this game: no rule uses aim(me), aimed(), spot() or shoot(thing, speed)".into(),
            ]);
        }
        Ok(all)
    }

    /// The same without a game.
    pub fn parse(script: &str, actions: &[&str]) -> Result<Self, Vec<String>> {
        Self::read(script, actions, None)
    }

    fn read(script: &str, actions: &[&str], game: Option<&Game>) -> Result<Self, Vec<String>> {
        let kinds: Vec<&str> = game.iter().flat_map(|g| g.kind_names()).collect();
        let (mut all, mut taps, mut errors) = (Self::default(), Vec::new(), Vec::new());
        for step in script.split([';', '\n']).map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(set) = step.strip_prefix("set ") {
                match parse_set(set, game, all.end) {
                    Ok(set) => {
                        all.end = all.end.max(set.0);
                        all.sets.push(set);
                    }
                    Err(e) => errors.push(format!("`{step}`: {e}")),
                }
                continue;
            }
            if let Some(aim) = parse_aim(step, &kinds, all.end) {
                match aim {
                    Ok(aim) => {
                        all.end = all.end.max(aim.0);
                        all.aims.push(aim);
                    }
                    Err(e) => errors.push(format!("`{step}`: {e}")),
                }
                continue;
            }
            match parse_step(step, actions, all.end) {
                Ok((names, from, to)) => {
                    all.end = all.end.max(to);
                    for (name, amount) in names {
                        let span = Span { action: name.to_string(), amount, from, to };
                        if step.starts_with("tap") {
                            taps.push((step, span.clone()));
                        }
                        all.spans.push(span);
                    }
                }
                Err(e) => errors.push(format!("`{step}`: {e}")),
            }
        }
        for (step, tap) in taps.iter().filter(|(_, t)| !all.pressed(&t.action, t.from)) {
            errors.push(format!(
                "`{step}`: {} is already down just before tick {}, so this is not a new press; leave a tick between them",
                tap.action, tap.from
            ));
        }
        if errors.is_empty() { Ok(all) } else { Err(errors) }
    }

    fn amount(&self, action: &str, tick: u32) -> u8 {
        let now = self.spans.iter().filter(|s| s.action == action && (s.from..s.to).contains(&tick));
        now.map(|s| s.amount).max().unwrap_or(0)
    }

    pub fn held(&self, action: &str, tick: u32) -> bool {
        self.amount(action, tick) >= HOLDS
    }

    /// True only on the tick the action goes down.
    pub fn pressed(&self, action: &str, tick: u32) -> bool {
        self.held(action, tick) && (tick == 0 || !self.held(action, tick - 1))
    }

    pub fn keys(&self, tick: u32) -> Keys {
        let now =
            || self.spans.iter().filter(|s| (s.from..s.to).contains(&tick)).map(|s| (&s.action, self.amount(&s.action, tick)));
        let mut held: Vec<String> = now().filter(|s| s.1 >= HOLDS).map(|s| s.0.clone()).collect();
        held.dedup();
        let amounts = now().filter(|s| s.1 < FULL).map(|(name, n)| (name.clone(), n)).collect();
        let sets = self.sets.iter().filter(|s| s.0 == tick).map(|s| (s.1, s.2)).collect();
        let aim = [0, 1].map(|player| self.aims.iter().rev().find(|a| a.1 == player && a.0 == tick).map(|a| a.2));
        Keys { pressed: held.iter().filter(|a| self.pressed(a, tick)).cloned().collect(), held, aim, amounts, sets }
    }

    pub fn end(&self) -> u32 {
        self.end
    }

    /// The ticks at which a key goes down or up.
    pub fn changes(&self) -> BTreeSet<u32> {
        self.spans.iter().flat_map(|s| [s.from, s.to]).collect()
    }
}

/// A step like `aim ghost`, `aim 3,0,-5 45` or, for the second player, `aim2 ghost`. None: it is another step.
fn parse_aim(step: &str, kinds: &[&str], now: u32) -> Option<Result<(u32, usize, Aim), String>> {
    let words: Vec<&str> = step.split_whitespace().collect();
    let player = ["aim", "aim2"].iter().position(|w| words.first() == Some(w))?;
    let (at, when) = match words[1..] {
        [at] => (at, None),
        [at, when] => (at, Some(when)),
        _ => return Some(Err("write `aim <kind>` or `aim <x>,<y>,<z>`, and a tick after it if it is not now".into())),
    };
    let place = || -> Option<[f32; 3]> {
        let all: Vec<f32> = at.split(',').map(|n| n.parse().ok().filter(|n: &f32| n.abs() <= 1e6)).collect::<Option<_>>()?;
        all.try_into().ok()
    };
    let aim = match kinds.iter().position(|k| *k == at) {
        Some(kind) => Ok(Aim::Kind(kind)),
        None if at.contains(',') => {
            place().map(Aim::place).ok_or_else(|| format!("\"{at}\" is no place, write three numbers like 3,0,-5"))
        }
        None => Err(format!("{}, or a place like 3,0,-5", unknown("kind", at, kinds.iter().copied()))),
    };
    Some(aim.and_then(|aim| Ok((when.map_or(Ok(now), ticks)?, player, aim))))
}

/// The rest of a step like `set volume 0.5` or `set volume 0.5 90`: when, the line of the HUD and which of its values.
fn parse_set(step: &str, game: Option<&Game>, now: u32) -> Result<(u32, usize, u32), String> {
    let (name, rest) = step.trim().split_once(' ').unwrap_or((step.trim(), ""));
    let set = |to: &str| game.ok_or_else(|| "needs a game with a \"hud\"".to_string())?.setting(name, to.trim());
    // A choice can have a space in it, so what may be a time is first taken for a part of it.
    let all = set(rest).map(|(line, n)| (now, line, n));
    all.or_else(|e| {
        let (to, when) = rest.trim().rsplit_once(' ').ok_or(e)?;
        set(to).and_then(|(line, n)| Ok((ticks(when)?, line, n)))
    })
}

/// The controls of a step with how far each is down, its first tick and the one after its last. `now` is when the steps before it are over.
#[allow(clippy::type_complexity)]
fn parse_step<'a>(step: &'a str, actions: &[&str], now: u32) -> Result<(Vec<(&'a str, u8)>, u32, u32), String> {
    let words: Vec<&str> = step.split_whitespace().collect();
    let after = |time: &str| now.checked_add(ticks(time)?).ok_or_else(|| "that time is too large".to_string());
    let (verb, names, when) = match words[..] {
        ["wait", time] => return Ok((Vec::new(), now, after(time)?)),
        ["tap", names] => ("tap", names, None),
        [verb, names, when] => (verb, names, Some(when)),
        _ => {
            return Err("write `hold <action> <time>`, `hold <action> <from>-<to>`, `tap <action> <tick>` or `wait <time>`, \
                        and put `;` between steps"
                .into());
        }
    };
    let amount = |text: &str| {
        let n = text.parse().ok().filter(|n| *n > 0.0 && *n <= 1.0).map(|n: f64| (n * f64::from(FULL)).round().max(1.0) as u8);
        n.ok_or_else(|| format!("\"{text}\" is not how far something is down: write more than 0 and up to 1, like right:0.3"))
    };
    let names = names.split(',').map(|n| n.split_once(':').map_or(Ok((n, FULL)), |(n, much)| Ok((n, amount(much)?))));
    let names: Vec<(&str, u8)> = names.collect::<Result<_, String>>()?;
    if let Some((name, _)) = names.iter().find(|n| !actions.contains(&n.0)) {
        return Err(unknown("control", name, actions.iter().copied()));
    }
    let (from, to) = match verb {
        "tap" => {
            let t = when.map_or(Ok(now), ticks)?;
            (t, t.checked_add(1).ok_or("that time is too large")?)
        }
        "hold" => {
            let when = when.unwrap_or_default();
            let Some((a, b)) = when.split_once('-') else {
                let to = after(when)?;
                return if to > now { Ok((names, now, to)) } else { Err("it lasts no time".into()) };
            };
            if a.ends_with('s') && !b.ends_with('s') {
                return Err(format!("{when} mixes seconds and ticks, write {a}-{b}s or {}-{b}", a.trim_end_matches('s')));
            }
            // `0-3s` means seconds on both sides.
            let a = if b.ends_with('s') && !a.ends_with('s') { format!("{a}s") } else { a.to_string() };
            (ticks(&a)?, ticks(b)?)
        }
        _ => return Err(unknown("step", verb, ["hold", "tap", "wait", "aim", "set"])),
    };
    if from >= to {
        return Err(format!("the range is empty: it runs from tick {from} to tick {to}"));
    }
    Ok((names, from, to))
}

fn ticks(text: &str) -> Result<u32, String> {
    let bad = || format!("\"{text}\" is not a time, use ticks (45) or seconds (1.5s)");
    match text.strip_suffix('s') {
        Some(seconds) => {
            let t = seconds.parse::<f64>().map_err(|_| bad())? * f64::from(TICKS_PER_SECOND);
            if (0.0..f64::from(u32::MAX)).contains(&t) { Ok(t.round() as u32) } else { Err(bad()) }
        }
        None => text.parse().map_err(|_| bad()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACTIONS: [&str; 2] = ["right", "jump"];

    #[test]
    fn holds_and_taps() {
        let i = Inputs::parse("hold right 0-180; tap jump 45\n tap jump 60;", &ACTIONS).unwrap();
        assert!(i.held("right", 0) && i.held("right", 179) && !i.held("right", 180));
        assert!(i.held("jump", 45) && !i.held("jump", 46) && i.pressed("jump", 60));
        assert!(i.pressed("right", 0) && !i.pressed("right", 1));
        assert_eq!(i.end(), 180);
    }

    #[test]
    fn steps_without_a_start_follow_each_other() {
        let i = Inputs::parse("hold right 2s; wait 30; hold right,jump 1s; tap right 400; hold right 5", &ACTIONS);
        assert!(i.is_ok(), "{i:?}");
        let i =
            Inputs::parse("hold right 2s; tap jump 45; wait 30; hold right,jump 1s; wait 1; tap jump; wait 9", &ACTIONS).unwrap();
        let same = "hold right 0-120; tap jump 45; hold right 150-210; hold jump 150-210; tap jump 211";
        assert_eq!(i.spans, Inputs::parse(same, &ACTIONS).unwrap().spans);
        assert_eq!((i.end(), i.changes().len()), (221, 8));
        for bad in ["hold right 0", "wait", "wait soon", "hold right,jmp 5", "tap", "hold right"] {
            assert!(Inputs::parse(bad, &ACTIONS).is_err(), "{bad}");
        }
    }

    /// A stick that leans a little is not held, and two that hold the same control are as far down as the further one.
    #[test]
    fn a_control_can_be_half_way_down() {
        let i = Inputs::parse("hold right:0.3 10; hold right:0.5 0-20; hold right 15-16; hold jump:0.001 5", &ACTIONS).unwrap();
        let at = |tick| (i.keys(tick).held.len(), (i.keys(tick).amount("right") * 15.0).round(), i.pressed("right", tick));
        assert_eq!([at(0), at(15), at(16), at(19)], [(1, 8.0, true), (1, 15.0, false), (1, 8.0, false), (1, 8.0, false)]);
        assert_eq!(i.keys(21).amounts, [("jump".to_string(), 1)]);
        for bad in ["hold right:2 5", "hold right:0 5", "hold right:x 5", "set volume 3"] {
            assert!(Inputs::parse(bad, &ACTIONS).is_err(), "{bad}");
        }
    }

    #[test]
    fn joined_holds_are_one_press() {
        let i = Inputs::parse("hold right 0-10; hold right 10-20", &ACTIONS).unwrap();
        assert!(i.held("right", 10) && !i.pressed("right", 10));
    }

    #[test]
    fn a_tap_that_would_be_lost_is_a_mistake() {
        for lost in ["hold jump 0-60; tap jump 45", "tap jump 10; tap jump 11", "hold jump 0-5; tap jump 5"] {
            assert!(Inputs::parse(lost, &ACTIONS).unwrap_err()[0].contains("not a new press"), "{lost}");
        }
        assert!(Inputs::parse("tap jump 10; tap jump 12; hold jump 14-20; tap right 15", &ACTIONS).is_ok());
    }

    #[test]
    fn seconds_apply_to_the_whole_range() {
        let s = Inputs::parse("hold right 1-3s; tap jump 1.5s", &ACTIONS).unwrap();
        assert_eq!(s, Inputs::parse("hold right 60-180; tap jump 90", &ACTIONS).unwrap());
    }

    #[test]
    fn reports_every_mistake_at_once() {
        let e = Inputs::parse("hold rihgt 0-9; tap jump soon; hold right 9-9; dance; hodl jump 1-2", &ACTIONS).unwrap_err();
        assert_eq!(e.len(), 5);
        assert!(e[0].contains("did you mean \"right\"?"), "{e:?}");
        assert!(e[4].contains("did you mean \"hold\"?"), "{e:?}");
        for bad in [
            "hold right 0s-5",
            "hold right 0-9, tap jump 4",
            "tap jump -1s",
            "tap jump NaNs",
            "tap jump 4294967295",
            "tap jump 1e99s",
        ] {
            assert!(Inputs::parse(bad, &ACTIONS).is_err(), "{bad}");
        }
    }
}
