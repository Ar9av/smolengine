//! Input scripts: how an agent presses buttons, e.g. `hold right 0-180; tap jump 45`.
//! A time is a tick (60 per second) or seconds with an `s`: `hold right 0-3s`.
//! A hold covers its first tick and stops just before its last. Holds that meet are one long press.

use crate::world::unknown;

pub const TICKS_PER_SECOND: u32 = 60;

/// The controls that are down in one tick, and those that went down in it.
#[derive(Clone, Debug, Default)]
pub struct Keys {
    pub held: Vec<String>,
    pub pressed: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct Span {
    action: String,
    from: u32,
    to: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inputs(Vec<Span>);

impl Inputs {
    /// Reads a script, or returns every mistake in it at once.
    pub fn parse(script: &str, actions: &[&str]) -> Result<Self, Vec<String>> {
        let (mut all, mut taps, mut errors) = (Self::default(), Vec::new(), Vec::new());
        for step in script.split([';', '\n']).map(str::trim).filter(|s| !s.is_empty()) {
            match parse_step(step, actions) {
                Ok(span) => {
                    if step.starts_with("tap") {
                        taps.push((step, span.clone()));
                    }
                    all.0.push(span);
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

    pub fn held(&self, action: &str, tick: u32) -> bool {
        self.0.iter().any(|s| s.action == action && (s.from..s.to).contains(&tick))
    }

    /// True only on the tick the action goes down.
    pub fn pressed(&self, action: &str, tick: u32) -> bool {
        self.held(action, tick) && (tick == 0 || !self.held(action, tick - 1))
    }

    pub fn keys(&self, tick: u32) -> Keys {
        let pick = |test: &dyn Fn(&str) -> bool| {
            let mut names: Vec<String> = self.0.iter().filter(|s| test(&s.action)).map(|s| s.action.clone()).collect();
            names.dedup();
            names
        };
        Keys { held: pick(&|a| self.held(a, tick)), pressed: pick(&|a| self.pressed(a, tick)) }
    }

    /// The first tick after which nothing is held.
    pub fn end(&self) -> u32 {
        self.0.iter().map(|s| s.to).max().unwrap_or(0)
    }
}

fn parse_step(step: &str, actions: &[&str]) -> Result<Span, String> {
    let words: Vec<&str> = step.split_whitespace().collect();
    let [verb, action, when] = words[..] else {
        return Err("write `hold <action> <from>-<to>` or `tap <action> <tick>`, and put `;` between steps".into());
    };
    if !actions.contains(&action) {
        return Err(unknown("control", action, actions.iter().copied()));
    }
    let (from, to) = match verb {
        "tap" => {
            let t = ticks(when)?;
            (t, t.checked_add(1).ok_or("that time is too large")?)
        }
        "hold" => {
            let (a, b) = when.split_once('-').ok_or("a hold needs a range, like 0-180")?;
            if a.ends_with('s') && !b.ends_with('s') {
                return Err(format!("{when} mixes seconds and ticks, write {a}-{b}s or {}-{b}", a.trim_end_matches('s')));
            }
            // `0-3s` means seconds on both sides.
            let a = if b.ends_with('s') && !a.ends_with('s') { format!("{a}s") } else { a.to_string() };
            (ticks(&a)?, ticks(b)?)
        }
        _ => return Err(unknown("step", verb, ["hold", "tap"])),
    };
    if from >= to {
        return Err(format!("the range {when} is empty: it runs from tick {from} to tick {to}"));
    }
    Ok(Span { action: action.to_string(), from, to })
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
