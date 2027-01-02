//! A game that a person plays while its files change. It knows nothing about windows, so all of it can be tested.

use crate::aim::{Aim, STEEPEST, ahead};
use crate::audio::{Voice, heard};
use crate::link::Next;
use crate::picture::{choices, pointed};
use crate::play::{Keys, TICKS_PER_SECOND};
use crate::saved;
use crate::sim::{Event, Sim};
use crate::world::{Game, View, unknown};
use std::collections::BTreeSet;
use std::rc::Rc;

/// After a pause longer than this, such as a moved window, the game goes on instead of catching up.
const LONGEST_PAUSE: f64 = 0.1;

/// The finger of who chooses in a menu with keys.
const KEYS: i32 = i32::MIN;

/// Ticks after the end before Enter starts again, so that a key of the game that was still down does not do it.
const REST: u32 = 30;

/// A browser reloads the page with F5.
const ALONE: &str = if cfg!(target_family = "wasm") { "Enter starts again alone" } else { "F5 starts again alone" };

/// Gives the content of a file in the game's folder.
pub type Files = Rc<dyn Fn(&str) -> Result<Vec<u8>, String>>;

pub struct Live {
    pub game: Rc<Game>,
    pub sim: Sim,
    /// For `random()`. Each new start takes the next one.
    pub seed: u64,
    /// What is wrong with the files or the rules. The game stands still until an edit repairs it.
    pub mistake: String,
    /// The mistake is in the files, so starting again does not help.
    wrong_files: bool,
    /// The rules failed in the middle of a tick, so this world cannot go on.
    broken: bool,
    json: String,
    down: BTreeSet<String>,
    /// Controls that went down since the last tick. A tap between two ticks must not get lost.
    pressed: Vec<String>,
    /// Ticks that are due, with the fraction of the next one.
    due: f64,
    /// Ticks since the game was over.
    pub after: u32,
    /// Why the other computer is gone, when it left after the end.
    pub note: String,
    /// Which finger is on the button of which control. The mouse is a finger too.
    clicked: Vec<(i32, usize)>,
    /// The control that was last chosen in a menu with keys.
    choice: Option<usize>,
    /// Where the pointer is, in a picture of this size.
    pointer: Option<((f32, f32), (u32, u32))>,
    /// Which way the player looks, for a camera that turns, since this tick at which the level began.
    look: Option<([f32; 2], u32)>,
    pub paused: bool,
    /// The time stands still, except for so many ticks that somebody asked for one by one.
    pub steps: Option<u32>,
    pub muted: bool,
    /// What was given to keep the last time.
    kept: String,
    /// The last value of every field that was ever saved here, also of those that game.json does not name now.
    once: String,
    /// There is more than can be kept.
    full: bool,
    /// This is the game of another computer, which keeps what is reached.
    pub lent: bool,
    /// Counts everything that could change the picture.
    moment: u32,
    files: Files,
    /// Another computer in the same game.
    pub link: Option<crate::link::Link>,
    /// Where another computer comes in.
    #[cfg(not(target_family = "wasm"))]
    pub door: Option<crate::net::Door>,
}

impl Live {
    pub fn new(json: &str, rules: &str, level: Option<&str>) -> Result<Self, Vec<String>> {
        Self::open(json, rules, level, Rc::new(|_| Err("this game was opened without its folder".into())))
    }

    pub fn open(json: &str, rules: &str, level: Option<&str>, files: Files) -> Result<Self, Vec<String>> {
        let game = Rc::new(Game::open(json, rules, &*files)?);
        let names = || game.levels.iter().map(|l| l.0.as_str());
        let level = match level {
            None => game.first,
            Some(name) => names().position(|l| l == name).ok_or_else(|| vec![unknown("level", name, names())])?,
        };
        Ok(Self {
            sim: Sim::new(&game, 1, level)?,
            seed: 1,
            game,
            mistake: String::new(),
            wrong_files: false,
            broken: false,
            json: json.to_string(),
            down: BTreeSet::new(),
            pressed: Vec::new(),
            due: 0.0,
            after: 0,
            note: String::new(),
            clicked: Vec::new(),
            choice: None,
            pointer: None,
            look: None,
            paused: false,
            steps: None,
            muted: false,
            kept: String::new(),
            once: String::new(),
            full: false,
            lent: false,
            moment: 0,
            files,
            link: None,
            #[cfg(not(target_family = "wasm"))]
            door: None,
        })
    }

    fn held(&self) -> Vec<String> {
        let down = |keys: &[String]| keys.iter().any(|k| self.down.contains(k));
        let all = self.game.controls.iter().enumerate();
        all.filter(|(i, c)| down(&c.1) || self.clicked.iter().any(|c| c.1 == *i)).map(|(_, c)| c.0.clone()).collect()
    }

    /// A finger went down on a button for this control, or up.
    pub fn click(&mut self, finger: i32, control: Option<usize>) {
        let before = self.held();
        self.moment += 1;
        self.paused &= control.is_none();
        self.clicked.retain(|c| c.0 != finger);
        self.clicked.extend(control.map(|c| (finger, c)));
        self.note_presses(&before);
    }

    /// The control whose button has the light, when the game waits for a choice in a menu.
    pub fn chosen(&self) -> Option<usize> {
        let w = self.sim.world();
        let all = w.menu.filter(|m| m.1 && w.over.is_none()).map(|_| choices(&self.game, &w))?;
        self.choice.filter(|c| all.contains(c)).or(all.first().copied())
    }

    /// The pointer is at a pixel now.
    pub fn point(&mut self, at: (f32, f32), size: (u32, u32)) {
        self.pointer = Some((at, size));
    }

    /// Whether the mouse turns the player now, so that it needs no pointer and no edge of the screen.
    pub fn steers(&self) -> bool {
        let on = self.game.aims
            && self.game.look.view != View::Fixed
            && !self.paused
            && self.steps.is_none()
            && self.mistake.is_empty();
        let w = self.sim.world();
        on && w.over.is_none() && !w.menu.is_some_and(|m| m.1) && w.followed(&self.game, self.player()).is_some()
    }

    /// The mouse moved by so many degrees to the right and up, which turns the player.
    pub fn steer(&mut self, right: f32, up: f32) {
        if !self.steers() || !(right + up).is_finite() {
            return;
        }
        let [turn, tilt] = self.looking().unwrap_or_default();
        let turn = (turn - right + 180.0).rem_euclid(360.0) - 180.0;
        self.look = Some(([turn, (tilt + up).clamp(-STEEPEST, STEEPEST)], self.sim.world().entered));
        self.moment += 1;
    }

    /// Which player is at this computer.
    pub fn player(&self) -> usize {
        usize::from(self.link.as_ref().is_some_and(|l| l.second))
    }

    /// Which way the camera looks. It begins where the player looks.
    fn looking(&self) -> Option<[f32; 2]> {
        let (w, player) = (self.sim.world(), self.player());
        let first = || w.followed(&self.game, player).map(|t| [w.show.turn[player].unwrap_or(t.turn), 0.0]);
        self.looked().or_else(first)
    }

    /// The same, if the mouse moved in this level.
    pub fn looked(&self) -> Option<[f32; 2]> {
        self.look.filter(|l| l.1 == self.sim.world().entered).map(|l| l.0)
    }

    fn aim(&self) -> [Option<Aim>; 2] {
        let (w, player) = (self.sim.world(), self.player());
        let aim = match w.followed(&self.game, player).filter(|_| self.game.look.view != View::Fixed) {
            _ if !self.game.aims => None,
            Some(me) => self.looked().map(|look| ahead(me.at, look)),
            None => self.pointer.map(|(at, size)| pointed(&self.game, &self.sim.shared.shapes, &w, size, at, player)),
        };
        let mut all = [None; 2];
        all[player] = aim;
        all
    }

    fn note_presses(&mut self, before: &[String]) {
        for action in self.held() {
            if !before.contains(&action) && !self.pressed.contains(&action) {
                self.pressed.push(action);
            }
        }
    }

    /// Another computer begins to play here, from the start of a level.
    pub fn welcome(&mut self, link: crate::link::Link, level: usize, seed: u64, saved: &str) {
        // What the host has reached is not for the guest to keep.
        self.lent |= link.second;
        (self.link, self.seed, self.steps) = (Some(link), seed, None);
        self.start(self.game.clone(), level, saved);
    }

    /// Goes on without the other computer.
    fn part(&mut self) {
        self.link = None;
        #[cfg(not(target_family = "wasm"))]
        if let Some(door) = &self.door {
            door.free();
        }
    }

    fn silent(&self) -> bool {
        self.mistake.is_empty() && self.link.as_ref().is_some_and(|l| l.silent())
    }

    /// What one hears now: what began with these events, and the loops that are on.
    pub fn heard(&self, events: &[Event]) -> [Vec<Voice>; 2] {
        heard(&self.game, &self.sim.world(), events, self.player(), self.looked())
    }

    /// Whether nothing should be heard. Loops go on in silence.
    pub fn quiet(&self) -> bool {
        self.paused || self.steps.is_some() || self.muted || !self.mistake.is_empty()
    }

    /// What is wrong, in red over the game.
    pub fn alarm(&self) -> String {
        if self.silent() {
            format!("waiting for the other computer; {ALONE}")
        } else if self.full && self.mistake.is_empty() {
            format!(
                "progress is not kept any more: the fields in \"saved\" and the slots have more than {} bytes",
                saved::LONGEST
            )
        } else {
            self.mistake.clone()
        }
    }

    /// Stops the time until a key goes down. Two computers cannot, because the other one plays on.
    pub fn pause(&mut self) {
        self.paused = self.link.is_none() && self.sim.world().over.is_none() && self.mistake.is_empty();
        self.moment += 1;
    }

    /// Stops the time, and from then on lets one tick pass each time. Keys that are down count in it.
    pub fn step(&mut self) {
        if self.link.is_none() {
            self.steps = Some(self.steps.map_or(0, |n| n + 1));
            self.paused = false;
            self.moment += 1;
        }
    }

    pub fn toggle_pause(&mut self) {
        if self.paused {
            self.paused = false;
            self.moment += 1;
        } else {
            self.pause();
        }
    }

    /// Whether Enter starts again now: after the end, or when the game cannot go on.
    pub fn can_again(&self) -> bool {
        self.after >= REST || !self.mistake.is_empty() || self.silent()
    }

    pub fn again(&mut self) {
        if self.can_again() {
            self.restart();
        }
    }

    /// How the files of this game are read.
    pub fn files(&self) -> Files {
        self.files.clone()
    }

    /// The same number as before means the same picture as before.
    pub fn moment(&self) -> u32 {
        self.moment
    }

    /// A key went down or up. Names are those of `controls` in game.json. True when it means something here.
    /// Every game has three keys more, unless it uses them itself: P or Escape, M, and Enter after the end.
    pub fn key(&mut self, name: &str, down: bool) -> bool {
        self.moment += 1;
        if !down && self.clicked.iter().any(|c| c.0 == KEYS) {
            self.click(KEYS, None);
        }
        if let Some(now) = self.chosen().filter(|_| down && !self.paused) {
            let all = choices(&self.game, &self.sim.world());
            let (at, many) = (all.iter().position(|c| *c == now).unwrap_or(0), all.len());
            match name {
                "Up" | "W" => self.choice = Some(all[(at + many - 1) % many]),
                "Down" | "S" => self.choice = Some(all[(at + 1) % many]),
                "Enter" | "Space" => self.click(KEYS, Some(now)),
                _ => {}
            }
            if ["Up", "W", "Down", "S", "Enter", "Space"].contains(&name) {
                return true;
            }
        }
        let used = self.game.uses(name);
        if !used {
            match name {
                "P" | "Escape" | "M" | "Enter" if !down => {}
                "P" | "Escape" => self.toggle_pause(),
                "M" => self.muted = !self.muted,
                "Enter" => self.again(),
                _ => return false,
            }
            return true;
        }
        self.paused &= !down;
        let before = self.held();
        if down {
            self.down.insert(name.to_string());
        } else {
            self.down.remove(name);
        }
        self.note_presses(&before);
        true
    }

    /// The window lost the keyboard, so it will not hear when keys go up.
    pub fn let_go(&mut self) {
        self.down.clear();
        self.clicked.clear();
    }

    /// Lets time pass, and gives what happened in it.
    pub fn advance(&mut self, seconds: f64) -> Vec<Event> {
        let mut ticks = seconds.min(LONGEST_PAUSE) * f64::from(TICKS_PER_SECOND);
        if let Some(asked) = &mut self.steps {
            (ticks, self.due) = (f64::from(std::mem::take(asked)), 0.0);
        }
        #[cfg(not(target_family = "wasm"))]
        if let Some(door) = self.door.as_ref().filter(|_| self.link.is_none()) {
            door.offer(self.now_saved());
            if let Some((link, level, seed, saved)) = door.guest() {
                self.welcome(link, level, seed, &saved);
            }
        }
        if self.paused {
            return Vec::new();
        }
        // Screens that show 60 pictures a second are never exact. Without this, some would show no tick and some two.
        let whole = ticks.round().max(1.0);
        self.due += if (ticks - whole).abs() < 0.06 { whole } else { ticks };
        while self.due >= 1.0 {
            self.due -= 1.0;
            self.moment += 1;
            if self.link.is_some() {
                let (mut held, pressed) = (self.held(), self.pressed.clone());
                held.extend(pressed.iter().filter(|p| !held.contains(p)).cloned().collect::<Vec<_>>());
                let (aim, mut taken) = (self.aim(), false);
                let went = self.tick(|| {
                    taken = true;
                    Keys { held, pressed, aim }
                });
                if taken {
                    self.pressed.clear();
                }
                if !went {
                    // The keys of the other computer are still on their way. Try again with the next picture.
                    self.due = self.due.min(1.0) + 1.0;
                    break;
                }
                continue;
            }
            self.after = if self.sim.world().over.is_some() { self.after + 1 } else { 0 };
            if self.mistake.is_empty() {
                let mut held = self.held();
                let pressed = std::mem::take(&mut self.pressed);
                held.extend(pressed.iter().filter(|p| !held.contains(p)).cloned().collect::<Vec<_>>());
                if let Err(e) = self.sim.step(Keys { held, pressed, aim: self.aim() }) {
                    (self.mistake, self.broken) = (e, true);
                }
            }
        }
        std::mem::take(&mut self.sim.shared.events.borrow_mut())
    }

    /// One tick together with the other computer. False when its keys are not here yet.
    pub fn tick(&mut self, keys: impl FnOnce() -> Keys) -> bool {
        let Some(link) = self.link.as_mut().filter(|_| self.mistake.is_empty()) else { return true };
        let controls: Vec<&str> = self.game.controls.iter().map(|c| c.0.as_str()).collect();
        match link.next(keys, &controls, || self.sim.world().hash()) {
            Ok(Next::Wait) => return false,
            Ok(Next::Again) => {
                self.new_game(self.seed + 1);
            }
            Ok(Next::Step(keys)) => {
                self.after = if self.sim.world().over.is_some() { self.after + 1 } else { 0 };
                if let Err(e) = self.sim.step(keys) {
                    (self.mistake, self.broken) = (e, true);
                    // It failed there too. Whoever comes next finds the place free.
                    self.part();
                }
            }
            Err(e) => {
                // Whoever stays can start again alone. After the end, nothing is lost.
                self.part();
                if self.sim.world().over.is_none() {
                    self.mistake = format!("{e}; {ALONE}");
                } else {
                    self.note = e;
                }
            }
        }
        true
    }

    /// Starts the level again, unless the files need a repair first.
    pub fn restart(&mut self) {
        if let Some(link) = &mut self.link {
            // Both start again together, unless the rules failed or the other computer is not there.
            if self.mistake.is_empty() && !link.silent() {
                link.again = true;
                return;
            }
            self.part();
        }
        if self.wrong_files {
            return;
        }
        self.new_game(self.seed + 1);
    }

    /// Starts the level with other random numbers.
    pub fn new_game(&mut self, seed: u64) {
        self.seed = seed;
        let (level, saved) = (self.sim.world().level, self.now_saved());
        self.start(self.game.clone(), level, &saved);
    }

    pub fn now_saved(&self) -> String {
        let w = self.sim.world();
        saved::all(&self.game, &w.game, &w.slots)
    }

    /// Begins with what was kept from an earlier game.
    pub fn load(&mut self, saved: &str) {
        let saved = if saved.len() > saved::LONGEST { "" } else { saved };
        self.sim.put(saved);
        (self.kept, self.once) = (self.now_saved(), saved.to_string());
    }

    /// What to keep now, if that is something else than the last time.
    pub fn saved(&mut self) -> Option<String> {
        if self.lent || self.game.saved.is_empty() {
            return None;
        }
        let now = self.now_saved();
        let full = now.len() > saved::LONGEST;
        if full != std::mem::replace(&mut self.full, full) {
            self.moment += 1;
        }
        (now != self.kept && !full).then(|| {
            self.kept.clone_from(&now);
            now
        })
    }

    fn start(&mut self, game: Rc<Game>, level: usize, saved: &str) {
        match Sim::new(&game, self.seed, level) {
            Ok(sim) => {
                sim.put(saved);
                (self.sim, self.game, self.mistake, self.broken) = (sim, game, String::new(), false);
            }
            Err(e) => self.mistake = e.join("\n"),
        }
        self.pressed.clear();
        self.note.clear();
        self.moment += 1;
        (self.paused, self.after) = (false, 0);
        // The controls may have other numbers now.
        self.clicked.clear();
        self.look = None;
    }

    /// Takes over changed files. With new rules the game goes on where it is; with a new game.json the level starts again.
    pub fn edit(&mut self, json: &str, rules: &str) {
        self.moment += 1;
        let game = match Game::open(json, rules, &*self.files) {
            Ok(game) => Rc::new(game),
            Err(e) => {
                (self.mistake, self.wrong_files) = (e.join("\n"), true);
                return;
            }
        };
        let now = self.sim.snapshot();
        let goes_on = json == self.json && game.pages == self.game.pages && !self.broken && now.over.is_none();
        let name = &self.game.levels[now.level].0;
        let level = game.levels.iter().position(|l| l.0 == *name).unwrap_or(game.first);
        self.once = saved::join(&self.once, &self.now_saved());
        self.start(game, level, &self.once.clone());
        self.wrong_files = !self.mistake.is_empty();
        if self.mistake.is_empty() {
            self.json = json.to_string();
            if goes_on {
                self.sim.restore(&now);
                // The new rules may have something to do for those that sleep.
                self.sim.shared.world.borrow_mut().things.wake_all();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::Value;

    const JSON: &str = r#"{ "smolengine": 1, "name": "T", "controls": { "walk": ["D", "Right"], "jump": "Space" },
        "game": { "held": 0, "jumps": 0 }, "kinds": { "one": { "body": "none", "fields": { "n": 0 } } },
        "levels": { "a": [], "b": [{ "kind": "one", "at": [0, 0, 0] }] } , "first": "b" }"#;
    const RULES: &str = r#"fn one_tick(g, me) { me.n += 1; g.held += held("walk"); if pressed("jump") { g.jumps += 1; } }"#;
    const TICK: f64 = 1.0 / 60.0;

    fn numbers(l: &Live) -> (u32, String, String) {
        let w = l.sim.world();
        (w.tick, w.game[0].to_string(), w.game[1].to_string())
    }

    /// What a level takes from a file is part of the level.
    #[test]
    fn a_changed_file_of_a_level_starts_it_again() {
        let json = JSON.replace(r#""a": []"#, r#""a": [{ "file": "a.json" }]"#).replace(r#""first": "b""#, r#""first": "a""#);
        let file = Rc::new(std::cell::RefCell::new(r#"[{ "kind": "one", "at": [0, 0, 0] }]"#.to_string()));
        let read = file.clone();
        let mut l = Live::open(&json, RULES, None, Rc::new(move |_| Ok(read.borrow().clone().into_bytes()))).unwrap();
        l.advance(TICK);
        l.edit(&json, RULES);
        assert_eq!(numbers(&l).0, 1, "nothing changed, so it goes on");
        *file.borrow_mut() = r#"[{ "kind": "one", "at": [5, 0, 0] }]"#.into();
        l.edit(&json, RULES);
        assert!(numbers(&l).0 == 0 && l.sim.world().things[0].at[0] == 5.0);
    }

    #[test]
    fn a_tap_counts_once_however_the_ticks_fall() {
        let mut l = Live::new(JSON, RULES, None).unwrap();
        // Down and up again before any tick.
        l.key("Space", true);
        l.key("Space", false);
        l.advance(TICK / 2.0);
        assert_eq!(numbers(&l).2, "0");
        l.advance(TICK * 2.6);
        assert_eq!((numbers(&l).0, numbers(&l).2.as_str()), (3, "1"));
        // Held over many ticks, with the repeats that a keyboard sends.
        l.key("Space", true);
        for _ in 0..5 {
            l.advance(TICK);
            l.key("Space", true);
        }
        assert_eq!(numbers(&l).2, "2");
    }

    #[test]
    fn two_keys_for_one_control_are_one_press_and_losing_the_keyboard_lets_go() {
        let mut l = Live::new(JSON, RULES, None).unwrap();
        l.key("D", true);
        l.key("Right", true);
        l.key("D", false);
        l.advance(TICK);
        assert_eq!(numbers(&l).1, "1");
        l.let_go();
        l.advance(TICK * 3.0);
        assert_eq!(numbers(&l).1, "1");
    }

    #[test]
    fn time_passes_evenly_and_a_long_pause_is_skipped() {
        let mut l = Live::new(JSON, RULES, None).unwrap();
        for i in 0..60 {
            l.advance(TICK * if i % 2 == 0 { 1.05 } else { 0.95 });
            assert_eq!(numbers(&l).0, i + 1, "one tick for each picture on a screen with 60 a second");
        }
        for _ in 0..144 {
            l.advance(1.0 / 144.0);
        }
        assert!((119..=121).contains(&numbers(&l).0), "{}", numbers(&l).0);
        let before = numbers(&l).0;
        for _ in 0..1000 {
            l.advance(0.001);
        }
        assert!((59..=61).contains(&(numbers(&l).0 - before)), "very short frames add up");
        let before = numbers(&l).0;
        l.advance(30.0);
        assert!(numbers(&l).0 - before <= 7);
    }

    #[test]
    fn edits_take_effect_and_mistakes_do_not_end_the_game() {
        let mut l = Live::new(JSON, RULES, None).unwrap();
        l.advance(TICK * 5.0);
        l.edit(JSON, "fn one_tick(g, me) { me.n = -1; }");
        l.advance(TICK);
        assert_eq!((numbers(&l).0, &l.sim.world().things[0].fields[0]), (6, &Value::Int(-1)), "new rules, same world");

        l.edit(JSON, "fn one_tik(g, me) { }");
        assert!(l.mistake.contains("one_tick"), "{}", l.mistake);
        l.advance(TICK);
        l.restart();
        assert!(!l.mistake.is_empty(), "starting again does not hide what is wrong with the files");
        assert_eq!(numbers(&l).0, 6, "it waits for the repair");
        l.edit(JSON, RULES);
        l.advance(TICK);
        assert_eq!((numbers(&l).0, l.mistake.as_str()), (7, ""));

        l.edit(JSON, "fn one_tick(g, me) { let a = []; a[5]; }");
        l.advance(TICK);
        assert!(!l.mistake.is_empty());
        l.edit(JSON, RULES);
        assert_eq!((numbers(&l).0, l.mistake.as_str()), (0, ""), "a half finished tick cannot go on");

        l.advance(TICK * 2.0);
        l.edit(&JSON.replace("\"held\": 0", "\"held\": 40"), RULES);
        assert_eq!(numbers(&l).1, "40", "a new game.json starts again");
        assert_eq!(l.sim.world().level, 1, "in the same level");
        l.edit(&JSON.replace("\"b\"", "\"c\""), RULES);
        assert_eq!(l.mistake, "");
    }

    /// The game waits for a choice, and keys, a finger and a script all make one.
    #[test]
    fn a_menu_stops_the_game_until_somebody_chooses() {
        let json = r#"{ "smolengine": 1, "name": "T", "controls": { "open": "E", "buy": "B", "leave": "Q", "walk": "W" }, "game": { "count": 0, "late": 0, "stuff": ["rope"] },
            "kinds": { "one": { "body": "none" } }, "levels": { "a": [{ "kind": "one", "at": [0, 0, 0] }] },
            "hud": [{ "text": "{each}!", "each": "stuff", "at": "top" }, { "text": "Shop", "menu": "shop" },
                { "text": "Buy", "button": "buy", "menu": "shop" }, { "text": "Leave", "button": "leave", "menu": "shop" }, { "text": "x", "menu": "other" }] }"#;
        let rules = r#"fn one_start(g, me) { after(me, 0.1, "ring"); effect(me, "slow", 0.1); } fn one_ring(g, me) { g.late += 1; }
            fn one_tick(g, me) { g.count += 1; if pressed("open") { menu("shop", true); } if pressed("leave") { menu(""); } if pressed("buy") { g.stuff.push(menu()); } }"#;
        let mut l = Live::new(json, rules, None).unwrap();
        let tap = |l: &mut Live, key: &str| {
            l.key(key, true);
            l.key(key, false);
            l.advance(TICK);
        };
        let texts = |l: &Live| crate::picture::lines(&l.game, &l.sim.world()).into_iter().map(|l| l.1).collect::<Vec<_>>();
        l.advance(TICK);
        assert_eq!((texts(&l), l.chosen()), (vec!["rope!".to_string()], None));
        let hash = l.sim.world().hash();
        tap(&mut l, "E");
        assert_eq!(texts(&l), ["rope!", "Shop", "Buy", "Leave"]);
        for _ in 0..60 {
            tap(&mut l, "Q0");
        }
        assert_eq!(numbers(&l), (62, "2".into(), "0".into()), "time goes on, and nothing else, also not what is due later");
        assert_ne!(l.sim.world().hash(), hash);
        let left = l.sim.rules.question(r#"left(one, "slow") > 0.03 && left(one, "slow") < 0.1"#).unwrap();
        assert!(l.sim.rules.is_true(&left).unwrap(), "effects wait too");
        // The light begins at the first button, and goes around.
        for (key, light, bag) in
            [("Enter", 0, 1), ("Down", 1, 1), ("S", 0, 1), ("Up", 1, 1), ("W", 0, 1), ("Space", 0, 2), ("B", 0, 3)]
        {
            tap(&mut l, key);
            assert_eq!((l.chosen(), texts(&l).len() - 4), (Some(light), bag), "{key}");
        }
        assert_eq!(texts(&l)[1], "shop!");
        l.click(0, Some(1));
        l.advance(TICK);
        assert_eq!((l.chosen(), texts(&l).len()), (None, 4), "a finger closes it");
        l.advance(TICK * 5.0);
        assert_eq!(numbers(&l).2, "1", "what was due comes");
        for (bad, says) in [("menu(\"shpo\");", "did you mean \"shop\""), ("menu(\"other\", true);", "no line with a \"button\"")]
        {
            let said = Live::new(json, &format!("fn one_start(g, me) {{ {bad} }}"), None).map(|mut l| {
                l.advance(TICK);
                l.mistake
            });
            let said = said.unwrap_or_else(|e| e.join("\n"));
            assert!(said.contains(says), "{said}");
        }
    }

    #[test]
    fn every_game_can_pause_be_silent_and_start_again() {
        let mut l = Live::new(JSON, RULES, None).unwrap();
        let tap = |l: &mut Live, key: &str| {
            let used = l.key(key, true);
            l.key(key, false);
            used
        };
        l.advance(TICK);
        assert!(tap(&mut l, "P") && l.paused);
        let moment = l.moment();
        l.advance(TICK);
        assert_eq!((numbers(&l).0, l.moment()), (1, moment), "nothing moves, so nothing is drawn");
        // A key of the game goes on, and counts.
        assert!(tap(&mut l, "Space") && !l.paused);
        l.advance(TICK);
        assert_eq!(numbers(&l), (2, "0".into(), "1".into()));
        assert!(tap(&mut l, "M") && l.muted);
        tap(&mut l, "M");
        assert!(!l.muted);
        assert!(!tap(&mut l, "Q"), "nobody uses this key");

        let mut l = Live::new(JSON, &RULES.replace("g.jumps += 1;", "win();"), None).unwrap();
        tap(&mut l, "Space");
        l.advance(TICK);
        tap(&mut l, "Enter");
        assert!(l.sim.world().over.is_some(), "too early");
        for _ in 0..40 {
            l.advance(TICK);
        }
        tap(&mut l, "Enter");
        assert_eq!((l.sim.world().over.is_none(), numbers(&l).0), (true, 0));

        // One tick after the other, with the keys that are down.
        let mut l = Live::new(JSON, RULES, None).unwrap();
        l.advance(TICK);
        l.step();
        l.key("Space", true);
        l.advance(TICK * 9.0);
        assert_eq!((numbers(&l), l.quiet()), ((1, "0".into(), "0".into()), true));
        for tick in 2..4 {
            l.step();
            l.advance(TICK * 9.0);
            assert_eq!(numbers(&l), (tick, "0".into(), "1".into()));
        }
        l.steps = None;
        l.advance(TICK);
        assert_eq!(numbers(&l).0, 4);

        // A game that uses these keys keeps them.
        let mut l = Live::new(&JSON.replace("\"Space\"", "[\"P\", \"Enter\"]"), RULES, None).unwrap();
        tap(&mut l, "P");
        l.advance(TICK);
        assert_eq!((l.paused, numbers(&l).2), (false, "1".into()));
    }
}
