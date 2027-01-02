//! A game that a person plays while its files change. It knows nothing about windows, so all of it can be tested.

use crate::aim::{Aim, STEEPEST, ahead};
use crate::audio::{Voice, heard};
use crate::hud::{self, Hands, Hit, Line, Scene, Spot};
use crate::link::Next;
use crate::picture::pointed;
use crate::play::{FULL, Keys, TICKS_PER_SECOND};
use crate::rooms::Hearing;
use crate::saved;
use crate::sim::{Event, Sim};
#[cfg(not(target_family = "wasm"))]
use crate::stop::{Past, Stopper, Unit};
use crate::world::{Form, Game, How, Hud, Long, MOST_GROUPS, Style, View, is_key, unknown};
use serde_json::Value as Json;
use std::collections::BTreeSet;
use std::rc::Rc;

/// After a pause longer than this, such as a moved window, the game goes on instead of catching up.
const LONGEST_PAUSE: f64 = 0.1;

/// The finger of who chooses in a menu with keys.
const KEYS: i32 = i32::MIN;
/// So many seconds after a key went down in a menu, it goes on by itself, and then again and again.
const AGAIN: [f64; 2] = [0.35, 0.07];
/// A finger that moves so many dots scrolls, and does not press anything any more.
const STILL: f32 = 5.0;
/// Keys that somebody chose have no more letters than this.
const MOST_KEYS: usize = 20_000;

/// What a finger, or the mouse, does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Down,
    Move,
    Up,
}

/// A finger on something that it moves.
enum Drag {
    Slide(usize),
    /// A box with how far it was scrolled and can be, where the finger came down, and what it presses if it stays there.
    Scroll {
        which: usize,
        start: f32,
        most: f32,
        from: f32,
        hit: Option<Hit>,
    },
}

/// What is on the screen in a pause.
#[derive(Clone, Copy, PartialEq)]
enum Page {
    First,
    Keys,
    Sounds,
    /// The next key is for this control.
    Listens(usize),
}

/// The buttons of a pause, after one for each control.
const GO_ON: usize = usize::MAX;
const CHANGE: usize = usize::MAX - 1;
const BACK: usize = usize::MAX - 2;
const AS_BEFORE: usize = usize::MAX - 3;
const SOUNDS: usize = usize::MAX - 4;
/// From here on, one for each group of sounds.
const QUIETER: usize = usize::MAX - 100;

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
    /// What has the light in a menu, and how far lists are scrolled. The second one is for a pause.
    hands: [Hands; 2],
    page: Page,
    /// What was slid, switched or chosen on the screen since the last tick, as in `Keys`.
    sets: Vec<(usize, u32)>,
    /// How far down the sticks and triggers are that stand for these keys.
    leans: Vec<(String, u8)>,
    drag: Option<(i32, Drag)>,
    /// A key that goes on by itself in a menu, and in how many seconds.
    again: Option<(String, f64)>,
    /// How large the picture was the last time.
    size: (u32, u32),
    /// The controls with the keys that count now, and those that the player gave them.
    pub controls: Vec<(String, Vec<String>)>,
    own: Vec<(String, Vec<String>)>,
    /// How loud the player wants groups of sounds, in percent.
    volumes: Vec<(String, u8)>,
    hearing: Hearing,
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
    /// What was played, for a window in which one can go back.
    #[cfg(not(target_family = "wasm"))]
    past: Option<Past>,
    /// Walks through the lines of the rules.
    #[cfg(not(target_family = "wasm"))]
    stopper: Option<Stopper>,
    /// Where somebody wants to stop.
    #[cfg(not(target_family = "wasm"))]
    stop: Option<String>,
    /// The line of a rule that runs next, with its values, while one goes through them.
    #[cfg(not(target_family = "wasm"))]
    pub lines: Option<String>,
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
            controls: game.controls.clone(),
            own: Vec::new(),
            volumes: Vec::new(),
            hearing: Hearing::default(),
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
            hands: Default::default(),
            page: Page::First,
            sets: Vec::new(),
            leans: Vec::new(),
            drag: None,
            again: None,
            size: (1280, 720),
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
            past: None,
            #[cfg(not(target_family = "wasm"))]
            stopper: None,
            #[cfg(not(target_family = "wasm"))]
            stop: None,
            #[cfg(not(target_family = "wasm"))]
            lines: None,
            #[cfg(not(target_family = "wasm"))]
            door: None,
        })
    }

    fn held(&self) -> Vec<String> {
        let down = |keys: &[String]| keys.iter().any(|k| self.down.contains(k));
        let all = self.controls.iter().enumerate();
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

    /// Whether the game waits for a choice in a menu.
    pub fn waits(&self) -> bool {
        let w = self.sim.world();
        w.over.is_none() && w.menu.is_some_and(|m| m.1)
    }

    /// Whether keys choose something on the screen now, and whether the next one is for a control.
    pub fn chooses(&self) -> [bool; 2] {
        [self.waits() || self.paused, self.paused && matches!(self.page, Page::Listens(_))]
    }

    /// Where everything is on the screen that one can press: in the game, or in its pause.
    fn on_screen<R>(&self, f: impl FnOnce(&Scene, &[Line]) -> R) -> R {
        let (mut f, mut out) = (Some(f), None);
        self.show(&mut |scene, all| out = f.take().map(|f| f(scene, all)));
        out.expect("it was called")
    }

    /// Apart, so that it is not built again for each question.
    fn show(&self, f: &mut dyn FnMut(&Scene, &[Line])) {
        let (w, pause) = (self.sim.world(), self.pause_lines());
        let mut scene = Scene::new(&self.game, &w);
        if self.paused {
            scene = Scene { all: &pause, menu: Some(0), stirred: None, ..scene };
        }
        f(&scene, &hud::places(&scene, self.size, false, &self.hands[usize::from(self.paused)]))
    }

    /// What has the light, when there is something to choose.
    pub fn chosen(&self) -> Option<Spot> {
        if !self.chooses()[0] {
            return None;
        }
        let light = self.hands[usize::from(self.paused)].light;
        self.on_screen(|scene, all| {
            let all = hud::reached(all);
            light.filter(|l| all.iter().any(|a| a.0 == *l)).or(hud::begins(scene, &all))
        })
    }

    /// For the picture: what has the light and is scrolled in the game, and the same in a pause with what is there.
    #[allow(clippy::type_complexity)]
    pub fn hands(&self) -> (Hands, Option<(Vec<Hud>, Hands)>) {
        let light = self.chosen();
        let with = |i: usize, light| Hands { light, ..self.hands[i].clone() };
        if self.paused { (with(0, None), Some((self.pause_lines(), with(1, light)))) } else { (with(0, light), None) }
    }

    /// Not built into each place that needs one, because that is much more code.
    #[inline(never)]
    fn pause_line(&self, text: &str, button: Option<usize>) -> Hud {
        Hud {
            text: text.to_string(),
            at: "menu".into(),
            within: true,
            menu: Some(0),
            button,
            color: self.game.theme.color,
            style: Style { align: Some(0.5), ..Style::default() },
            ..Hud::default()
        }
    }

    /// What one sees in a pause: how to go on, or the keys of all controls.
    fn pause_lines(&self) -> Vec<Hud> {
        if !self.paused {
            return Vec::new();
        }
        let style = Style { align: Some(0.5), ..Style::default() };
        let line = |text: &str, button: Option<usize>| self.pause_line(text, button);
        let title = |text: &str| Hud { style: Style { letters: Some(13.0), ..style }, ..line(text, None) };
        let space = Style { gap: Some(7.0), ..style };
        let changes = self.controls.iter().any(|c| !c.1.is_empty());
        let mut all = vec![Hud { form: Form::Column, within: false, style: space, ..line("", None) }];
        if self.page == Page::First {
            all.extend([title("Paused"), line("Press any key of the game to go on", None), line("Go on", Some(GO_ON))]);
            all.extend(changes.then(|| line("Change keys", Some(CHANGE))));
            all.extend((!self.game.groups.is_empty()).then(|| line("Sounds", Some(SOUNDS))));
            all[0].inside = (1..all.len()).collect();
            return all;
        }
        let wide = |wide, align| Style { wide, align: Some(align), ..Style::default() };
        all[0].style.wide = Some(Long::Dots(220.0));
        let sounds = self.page == Page::Sounds;
        let (name, how) = if sounds {
            ("Sounds", "Press one to make it quieter; after 0% it is loud again")
        } else {
            ("Keys", "Choose a control, and then press its new key")
        };
        all.extend([title(name), line(how, None)]);
        all.push(Hud { form: Form::Column, style: Style { high: Some(Long::Rest), gap: Some(3.0), ..style }, ..line("", None) });
        let keys = self.controls.iter().enumerate().filter(|c| !sounds && !c.1.1.is_empty()).map(|(i, (name, keys))| {
            (i, name, if self.page == Page::Listens(i) { "press a key".into() } else { keys.join(", ") })
        });
        let groups = self.game.groups.iter().enumerate().filter(|_| sounds);
        let groups = groups.map(|(i, g)| (QUIETER + i, &g.name, format!("{}%", self.volume(&g.name))));
        for (i, name, now) in keys.chain(groups) {
            let at = all.len();
            all[3].inside.push(at);
            all.push(Hud { form: Form::Row, inside: vec![at + 1, at + 2], ..line("", Some(i)) });
            all.push(Hud { style: wide(Some(Long::Rest), 0.0), ..line(name, None) });
            all.push(Hud { style: wide(None, 1.0), ..line(&now, None) });
        }
        let at = all.len();
        all.push(Hud { form: Form::Row, inside: vec![at + 1, at + 2], ..line("", None) });
        all.extend([line("Back", Some(BACK)), line("As before", Some(AS_BEFORE))]);
        all[0].inside = vec![1, 2, 3, at];
        all
    }

    fn press_in_pause(&mut self, button: Option<usize>) {
        match button {
            Some(GO_ON) => self.toggle_pause(),
            Some(CHANGE) => self.page = Page::Keys,
            Some(BACK) => self.page = Page::First,
            Some(SOUNDS) => self.page = Page::Sounds,
            Some(AS_BEFORE) if self.page == Page::Sounds => self.volumes.clear(),
            Some(i) if (QUIETER..SOUNDS).contains(&i) => {
                if let Some(name) = self.game.groups.get(i - QUIETER).map(|g| g.name.clone()) {
                    let now = self.volume(&name);
                    self.volumes.retain(|v| v.0 != name);
                    self.volumes.push((name, if now == 0 { 100 } else { now.saturating_sub(25) }));
                }
            }
            Some(AS_BEFORE) => {
                self.own.clear();
                self.rebind();
            }
            Some(i) => self.page = if self.page == Page::Listens(i) { Page::Keys } else { Page::Listens(i) },
            None => {}
        }
        if matches!(button, Some(CHANGE | SOUNDS | BACK)) {
            self.hands[1] = Hands::default();
        }
    }

    /// Gives a control a new key. Whatever had it gets the old one, so that nothing is left without any.
    fn bind(&mut self, which: usize, key: &str) {
        let pad = |k: &str| k.starts_with("Pad");
        let same = |k: &String| pad(k) == pad(key);
        let old = self.controls[which].1.iter().find(|k| same(k)).cloned();
        let others = (0..self.controls.len()).filter(|i| *i != which && self.controls[*i].1.iter().any(|k| k == key));
        for i in others.collect::<Vec<_>>() {
            let (name, mut keys) = self.controls[i].clone();
            keys.retain(|k| k != key);
            if !keys.iter().any(same) {
                keys.extend(old.clone());
            }
            self.give(name, keys);
        }
        let (name, mut keys) = self.controls[which].clone();
        keys.retain(|k| !same(k));
        keys.insert(if pad(key) { keys.len() } else { 0 }, key.to_string());
        self.give(name, keys);
        self.rebind();
    }

    fn give(&mut self, name: String, keys: Vec<String>) {
        self.own.retain(|o| o.0 != name);
        self.own.push((name, keys));
    }

    fn rebind(&mut self) {
        let own = |c: &(String, Vec<String>)| self.own.iter().find(|o| o.0 == c.0).unwrap_or(c).clone();
        self.controls = self.game.controls.iter().map(own).collect();
        self.down.clear();
    }

    /// How loud the player wants a group of sounds, in percent.
    fn volume(&self, group: &str) -> u8 {
        self.volumes.iter().find(|v| v.0 == group).map_or(100, |v| v.1)
    }

    /// The keys that the player gave to controls and how loud groups of sounds are, to be kept apart from what the game saves: no
    /// other computer needs them.
    pub fn own_keys(&self) -> String {
        let mut all = serde_json::Map::new();
        self.own.iter().for_each(|(name, keys)| drop(all.insert(name.clone(), keys.clone().into())));
        // No control has a space in its name.
        self.volumes.iter().for_each(|(name, v)| drop(all.insert(format!("volume {name}"), (*v).into())));
        Json::Object(all).to_string()
    }

    pub fn load_keys(&mut self, text: &str) {
        let all: Json = serde_json::from_str(if text.len() > MOST_KEYS { "" } else { text }).unwrap_or_default();
        let key = |k: &Json| k.as_str().filter(|k| is_key(k)).map(String::from);
        let keys = |v: &Json| v.as_array().filter(|a| a.len() < 30)?.iter().map(key).collect::<Option<Vec<_>>>();
        let loud = |(name, v): (&String, &Json)| Some((name.strip_prefix("volume ")?.to_string(), v.as_u64()?.min(100) as u8));
        self.volumes = all.as_object().into_iter().flatten().filter_map(loud).collect();
        self.own = all.as_object().into_iter().flatten().filter_map(|(name, v)| Some((name.clone(), keys(v)?))).collect();
        self.rebind();
    }

    fn uses(&self, key: &str) -> bool {
        self.controls.iter().any(|c| c.1.iter().any(|k| k == key))
    }

    /// How far a stick or a trigger is down that stands for this key, from 0 to 1. Whether the key is down comes with `key`.
    pub fn lean(&mut self, key: &str, part: f32) {
        let n = (part.clamp(0.0, 1.0) * f32::from(FULL)).round() as u8;
        self.leans.retain(|l| l.0 != key);
        if n > 0 {
            self.leans.push((key.to_string(), n));
        }
    }

    /// The controls that are only a part of the way down. A stick says more than the key that it stands for.
    fn amounts(&self) -> Vec<(String, u8)> {
        if self.leans.is_empty() {
            return Vec::new();
        }
        let of =
            |k: &String| self.leans.iter().find(|l| l.0 == *k).map(|l| l.1).or_else(|| self.down.contains(k).then_some(FULL));
        let clicked = |i: usize| self.clicked.iter().any(|c| c.1 == i);
        let all = self.controls.iter().enumerate().filter(|(i, _)| !clicked(*i));
        let all = all.filter_map(|(_, (name, keys))| Some((name.clone(), keys.iter().filter_map(of).max()?)));
        all.filter(|a| a.1 < FULL).collect()
    }

    /// Which value a line has, or will have with the next tick, and how many there are.
    fn value(&self, line: usize) -> Option<(u32, u32)> {
        let (w, sets) = (self.sim.world(), self.game.hud.get(line)?.sets.as_ref()?);
        let many = sets.many(&w.game);
        let due = self.sets.iter().find(|s| s.0 == line).map(|s| s.1);
        (many > 0).then(|| (due.unwrap_or_else(|| sets.now(&w.game)), many))
    }

    fn put(&mut self, line: usize, value: u32) {
        self.sets.retain(|s| s.0 != line);
        self.sets.push((line, value));
    }

    /// Something on the screen is pressed, by a key or by a finger.
    fn press(&mut self, finger: i32, hit: &Hit) {
        self.hands[usize::from(self.paused)].light = Some(hit.spot);
        if self.paused {
            return self.press_in_pause(hit.button);
        }
        let how = self.game.hud.get(hit.spot.0).and_then(|h| h.sets.as_ref()).map(|s| &s.how);
        if let (Some(how), Some((now, many))) = (how, self.value(hit.spot.0)) {
            let value = match how {
                How::Slide(_) if finger == KEYS || hit.along < -0.1 => now,
                How::Slide(_) => (hit.along.clamp(0.0, 1.0) * (many - 1) as f32).round() as u32,
                // Before its middle, a finger goes back.
                How::Choice(_) if finger != KEYS && (0.0..0.4).contains(&hit.along) => (now + many - 1) % many,
                How::Switch | How::Choice(_) => (now + 1) % many,
                How::Pick(_) => hit.spot.1,
            };
            self.put(hit.spot.0, value);
        }
        self.click(finger, hit.button);
    }

    /// A key that chooses in a menu. False when it does nothing there.
    fn choose(&mut self, name: &str) -> bool {
        let Some(now) = self.chosen() else { return false };
        let way = match name {
            "Up" | "W" => [0.0, -1.0],
            "Down" | "S" => [0.0, 1.0],
            "Left" | "A" => [-1.0, 0.0],
            "Right" | "D" => [1.0, 0.0],
            "Enter" | "Space" => {
                // Held down, these do nothing more.
                if self.again.as_ref().is_some_and(|a| a.0 == name) {
                    return false;
                }
                let button = self.on_screen(|s, _| s.all[now.0].button);
                self.press(KEYS, &Hit { spot: now, button, along: 1.0 });
                return true;
            }
            "Escape" if self.paused => {
                self.press_in_pause(Some(BACK));
                return true;
            }
            _ => return false,
        };
        let how = self.game.hud.get(now.0).filter(|_| !self.paused).and_then(|h| h.sets.as_ref()).map(|s| s.how.clone());
        if let (true, Some(how @ (How::Slide(_) | How::Switch | How::Choice(_))), Some((n, many))) =
            (way[1] == 0.0, how, self.value(now.0))
        {
            let last = many - 1;
            let to = match how {
                How::Choice(_) => (n + if way[0] > 0.0 { 1 } else { last }) % many,
                _ if way[0] > 0.0 => (n + 1).min(last),
                _ => n.saturating_sub(1),
            };
            self.put(now.0, to);
            return true;
        }
        let mut hands = self.hands[usize::from(self.paused)].clone();
        let to = self.on_screen(|_, all| {
            let to = hud::next(&hud::reached(all), now, way)?;
            hud::reveal(all, to, &mut hands);
            Some(to)
        });
        let Some(to) = to else { return way[1] != 0.0 };
        self.hands[usize::from(self.paused)] = Hands { light: Some(to), ..hands };
        // Whoever goes through a list with keys sees each one at once.
        let list = self.game.hud.get(to.0).filter(|h| !self.paused && h.button.is_none()).and_then(|h| h.sets.as_ref());
        if list.is_some_and(|s| matches!(s.how, How::Pick(_))) {
            self.put(to.0, to.1);
        }
        true
    }

    /// A finger, or the mouse, does something at a pixel. True when that was for what is on the screen, and not for the game.
    pub fn finger(&mut self, finger: i32, what: Touch, at: (f32, f32), size: (u32, u32)) -> bool {
        self.size = size;
        let paused = usize::from(self.paused);
        match what {
            Touch::Down => {
                self.moment += 1;
                self.drag.take_if(|d| d.0 == finger);
                let (hit, box_) = self.on_screen(|scene, all| (hud::at(scene, all, size, at), hud::scrolls(all, at)));
                if let Some((which, most, start)) = box_ {
                    // It stays there, also when something else is chosen in it now.
                    self.hands[paused].scroll_to(which, start);
                    self.drag = Some((finger, Drag::Scroll { which, start, most, from: at.1, hit }));
                    return true;
                }
                let Some(hit) = hit else {
                    return self.paused && self.page != Page::First;
                };
                let how = self.game.hud.get(hit.spot.0).filter(|_| !self.paused).and_then(|h| h.sets.as_ref());
                if how.is_some_and(|s| matches!(s.how, How::Slide(_))) && hit.along > -0.1 {
                    self.drag = Some((finger, Drag::Slide(hit.spot.0)));
                }
                self.press(finger, &hit);
                true
            }
            Touch::Move => {
                let still = STILL * (size.0.min(size.1) as f32 / 270.0);
                let chooses = self.chooses()[0];
                match &mut self.drag {
                    Some((f, Drag::Slide(line))) if *f == finger => {
                        let line = *line;
                        let along = self.on_screen(|scene, all| hud::along(scene, all, size, line, at.0));
                        if let (Some(along), Some((_, many))) = (along, self.value(line)) {
                            self.put(line, (along.clamp(0.0, 1.0) * (many - 1) as f32).round() as u32);
                        }
                    }
                    Some((f, Drag::Scroll { which, start, most, from, hit })) if *f == finger => {
                        if (at.1 - *from).abs() > still {
                            *hit = None;
                        }
                        let to = (*start + *from - at.1).clamp(0.0, *most);
                        if hit.is_none() {
                            self.hands[paused].scroll_to(*which, to);
                        }
                    }
                    _ if chooses => {
                        let hit = self.on_screen(|scene, all| hud::at(scene, all, size, at)).map(|h| h.spot);
                        let light = &mut self.hands[paused].light;
                        if hit.is_none() || *light == hit {
                            return false;
                        }
                        *light = hit;
                    }
                    _ => return false,
                }
                self.moment += 1;
                true
            }
            Touch::Up => {
                let pressed = match self.drag.take_if(|d| d.0 == finger) {
                    Some((_, Drag::Scroll { hit, .. })) => hit,
                    _ => None,
                };
                if let Some(hit) = &pressed {
                    self.press(finger, hit);
                }
                if self.clicked.iter().any(|c| c.0 == finger) {
                    self.click(finger, None);
                }
                self.moment += 1;
                pressed.is_some()
            }
        }
    }

    /// A wheel turned at a pixel, by so many lines. True when something scrolled there.
    pub fn wheel(&mut self, lines: f32, at: (f32, f32), size: (u32, u32)) -> bool {
        self.size = size;
        let Some((which, most, down)) = self.on_screen(|_, all| hud::scrolls(all, at)).filter(|_| lines.is_finite()) else {
            return false;
        };
        let hands = &mut self.hands[usize::from(self.paused)];
        hands.scroll_to(which, (down + lines * 12.0 * size.0.min(size.1) as f32 / 270.0).clamp(0.0, most));
        self.moment += 1;
        true
    }

    /// The pointer is at a pixel now.
    pub fn point(&mut self, at: (f32, f32), size: (u32, u32)) {
        (self.pointer, self.size) = (Some((at, size)), size);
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
    pub fn heard(&mut self, events: &[Event]) -> [Vec<Voice>; 2] {
        let mut own = [1.0; MOST_GROUPS];
        for (own, g) in own.iter_mut().zip(&self.game.groups) {
            *own = f32::from(self.volume(&g.name)) / 100.0;
        }
        let (who, now) = ((self.player(), self.looked()), self.sim.world().tick + self.after);
        heard(&self.sim, events, who, (&own, now), &mut self.hearing)
    }

    /// The room around the ears, as `Mixer` wants it.
    pub fn room(&self) -> [f32; 3] {
        self.hearing.room()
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
        (self.page, self.hands[1]) = (Page::First, Hands::default());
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
    /// A gamepad says MenuUp, MenuDown, MenuLeft, MenuRight and MenuGo while there is something to choose.
    pub fn key(&mut self, name: &str, down: bool) -> bool {
        self.moment += 1;
        let menu = name.strip_prefix("Menu");
        let name = menu.map_or(name, |n| if n == "Go" { "Enter" } else { n });
        self.again.take_if(|a| a.0 == name);
        if !down && self.clicked.iter().any(|c| c.0 == KEYS) {
            self.click(KEYS, None);
        }
        if let (Page::Listens(which), true, true) = (self.page, down, self.paused) {
            if name == "Escape" {
                self.page = Page::Keys;
            } else if is_key(name) {
                self.bind(which, name);
                self.page = Page::Keys;
            }
            return true;
        }
        let opens = name == "Enter" && !self.uses("Enter");
        if down && (if self.paused { self.page != Page::First || menu.is_some() || opens } else { self.waits() }) {
            if self.choose(name) {
                self.again = Some((name.to_string(), AGAIN[0]));
                return true;
            }
            if self.paused && self.page != Page::First {
                return true;
            }
        }
        if menu.is_some() {
            return false;
        }
        let used = self.uses(name);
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
        self.leans.clear();
        (self.drag, self.again) = (None, None);
    }

    /// What is pressed for the next tick.
    fn keys(&self) -> Keys {
        let (mut held, pressed) = (self.held(), self.pressed.clone());
        held.extend(pressed.iter().filter(|p| !held.contains(p)).cloned().collect::<Vec<_>>());
        Keys { held, pressed, aim: self.aim(), amounts: self.amounts(), sets: self.sets.clone() }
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
        if let Some((name, left)) = &mut self.again {
            *left -= seconds;
            if *left <= 0.0 {
                *left = AGAIN[1];
                let name = name.clone();
                self.moment += 1;
                if !self.choose(&name) {
                    self.again = None;
                }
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
                let (keys, mut taken) = (self.keys(), false);
                let went = self.tick(|| {
                    taken = true;
                    keys
                });
                if taken {
                    self.pressed.clear();
                    self.sets.clear();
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
                let keys = self.keys();
                self.pressed.clear();
                self.sets.clear();
                #[cfg(not(target_family = "wasm"))]
                let (keys, tick) = (self.note(keys), self.sim.world().tick);
                if let Err(e) = self.sim.step(keys) {
                    (self.mistake, self.broken) = (e, true);
                }
                #[cfg(not(target_family = "wasm"))]
                if self.stops(tick) {
                    break;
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
                #[cfg(not(target_family = "wasm"))]
                if self.past.is_some() {
                    self.remember(self.stop.clone()).unwrap_or_else(|e| self.lines = Some(e));
                }
            }
            Err(e) => self.mistake = e.join("\n"),
        }
        self.rebind();
        self.pressed.clear();
        self.sets.clear();
        (self.hands, self.drag, self.again) = (Default::default(), None, None);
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

/// Time that goes back, and rules line by line.
#[cfg(not(target_family = "wasm"))]
impl Live {
    /// From now on, one can go back to what is played, and the time stands still where `stop` says.
    pub fn remember(&mut self, stop: Option<String>) -> Result<(), String> {
        (self.past, self.stopper, self.lines) = (Some(Past::default()), None, None);
        self.stopper = stop.as_ref().map(|text| self.walker(text)).transpose()?;
        self.stop = stop;
        Ok(())
    }

    /// Whether one can go back here.
    pub fn remembers(&self) -> bool {
        self.past.is_some()
    }

    fn walker(&self, stop: &str) -> Result<Stopper, String> {
        let level = self.sim.world().level;
        Stopper::new(Sim::new(&self.game, self.seed, level).map_err(|e| e.join("\n"))?, stop)
    }

    /// Writes down what is pressed. Somebody who went back and only looks sees the same again.
    fn note(&mut self, keys: Keys) -> Keys {
        self.lines = None;
        let Some(past) = self.past.as_mut().filter(|_| self.sim.world().over.is_none()) else { return keys };
        let idle = self.steps.is_some() && keys.held.is_empty() && keys.sets.is_empty();
        if let Some(old) = past.keys(self.sim.world().tick).filter(|_| idle) {
            return old.clone();
        }
        past.add(&self.sim, &keys);
        keys
    }

    /// Whether the tick that was just played has a place to stop. The world is then the one before that tick.
    fn stops(&mut self, tick: u32) -> bool {
        let (Some(past), Some(s), Some(_)) = (&self.past, &mut self.stopper, &self.stop) else { return false };
        let stops = s.played(past, tick);
        if stops {
            self.lines = Some(s.show(past).join("\n"));
            self.stand(tick);
        }
        stops
    }

    /// Lets the time stand still at a tick that was played. A world that a mistake broke is whole again there.
    fn stand(&mut self, tick: u32) {
        if self.past.as_ref().is_some_and(|past| past.to(&self.sim, tick)) {
            (self.steps, self.paused, self.due, self.after) = (Some(0), false, 0.0, 0);
            if std::mem::take(&mut self.broken) {
                self.mistake.clear();
            }
            self.moment += 1;
        }
    }

    /// Goes one tick back.
    pub fn back(&mut self) {
        let tick = self.sim.world().tick;
        // A broken tick began, and did not end.
        let to = if self.broken { Some(tick) } else { tick.checked_sub(1) };
        if let (Some(to), None, false) = (to, &self.link, self.wrong_files) {
            self.lines = None;
            self.stand(to);
        }
    }

    /// Shows the next line of a rule that runs, or the one before.
    pub fn line(&mut self, back: bool) {
        let (tick, keys, over) = (self.sim.world().tick, self.keys(), self.sim.world().over.is_some());
        if self.link.is_some() || self.past.is_none() || !self.mistake.is_empty() || over && !back {
            return;
        }
        let walker = self.stopper.take().map_or_else(|| self.walker("mistake"), Ok);
        let (Ok(mut s), Some(mut past)) = (walker, self.past.take()) else { return };
        past.reach(tick + 1, &keys);
        if self.lines.is_none() {
            s.enter(&past, tick);
        } else {
            s.go(&past, Unit::Line, back);
        }
        self.lines = Some(s.show(&past).join("\n"));
        let to = s.at.0;
        (self.stopper, self.past) = (Some(s), Some(past));
        self.stand(to);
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
        let texts = |l: &Live| crate::hud::lines(&l.game, &l.sim.world()).into_iter().map(|l| l.1).collect::<Vec<_>>();
        let lit = |l: &Live| l.chosen().and_then(|s| l.game.hud[s.0].button);
        l.advance(TICK);
        assert_eq!((texts(&l), lit(&l)), (vec!["rope!".to_string()], None));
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
            assert_eq!((lit(&l), texts(&l).len() - 4), (Some(light), bag), "{key}");
        }
        assert_eq!(texts(&l)[1], "shop!");
        l.click(0, Some(1));
        l.advance(TICK);
        assert_eq!((lit(&l), texts(&l).len()), (None, 4), "a finger closes it");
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

    const MENU: &str = r#"{ "smolengine": 1, "name": "T", "controls": { "open": "E", "done": "Q", "walk": ["D", "Right", "PadX"], "jump": ["Space", "PadA"] },
        "game": { "ticks": 0, "loud": 0.5, "on": false, "hard": "no", "which": 1, "walked": 0.0, "all": [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11] },
        "kinds": { "one": { "body": "none" } }, "levels": { "a": [{ "kind": "one", "at": [0, 0, 0] }] },
        "hud": [{ "menu": "set", "wide": 200, "column": [{ "text": "Loud", "slider": "loud" }, { "text": "On", "switch": "on" },
            { "text": "Hard", "choice": "hard", "among": ["no", "a bit", "yes"] },
            { "high": 60, "column": [{ "text": "n{each}", "each": "all", "pick": "which" }] }, { "text": "Done", "button": "done" }] }] }"#;
    const MENUS: &str = r#"fn one_tick(g, me) { g.ticks += 1; g.walked += amount("walk"); if pressed("open") { menu("set", true); } if pressed("done") { menu(""); } }"#;
    const SIZE: (u32, u32) = (1280, 720);

    fn values(l: &Live) -> [String; 5] {
        let w = l.sim.world();
        ["ticks", "loud", "on", "hard", "which"].map(|n| w.game[l.game.fields.iter().position(|f| f.0 == n).unwrap()].to_string())
    }

    /// The middle of a line, by its place in the HUD and in its list.
    fn middle(l: &Live, spot: Spot) -> (f32, f32) {
        let [x, y, w, h] = l.on_screen(|_, all| all.iter().find(|l| l.spot == spot).unwrap().at);
        (x + w / 2.0, y + h / 2.0)
    }

    #[test]
    fn a_menu_is_for_fingers_and_for_keys() {
        let mut l = Live::new(MENU, MENUS, None).unwrap();
        let tap = |l: &mut Live, key: &str| {
            l.key(key, true);
            l.key(key, false);
            l.advance(TICK);
        };
        tap(&mut l, "E");
        assert_eq!((values(&l), l.chosen()), (["1", "0.5", "false", "no", "1"].map(String::from), Some((1, 0))));
        // With keys: along the slider, and down to the others. Nothing of it lets the game go on.
        for (key, now) in [
            ("Right", "0.6 false no 1"),
            ("D", "0.7 false no 1"),
            ("Left", "0.6 false no 1"),
            ("Down", "0.6 false no 1"),
            ("Enter", "0.6 true no 1"),
            ("Down", "0.6 true no 1"),
            ("Left", "0.6 true yes 1"),
            ("Enter", "0.6 true no 1"),
            ("S", "0.6 true no 0"),
            ("Down", "0.6 true no 1"),
        ] {
            tap(&mut l, key);
            assert_eq!(values(&l).join(" "), format!("1 {now}"), "{key}");
        }
        // Held down it goes on by itself, and the list follows.
        l.key("Down", true);
        (0..70).for_each(|_| drop(l.advance(TICK)));
        l.key("Down", false);
        let now = values(&l)[4].parse::<u32>().unwrap();
        let shown = |l: &Live| {
            let (at, list) = l.on_screen(|_, all| {
                (all.iter().find(|l| l.spot == (5, now)).unwrap().at, all.iter().find(|l| l.spot.0 == 4).unwrap().at)
            });
            at[1] >= list[1] - 0.5 && at[1] + at[3] <= list[1] + list[3] + 0.5
        };
        assert!(now >= 7 && shown(&l));

        // With a finger: the slider, back in the choice, and a list that moves without choosing anything.
        let (x, y) = middle(&l, (1, 0));
        assert!(l.finger(1, Touch::Down, (x + 100.0, y), SIZE));
        assert!(l.finger(1, Touch::Move, (x + 5000.0, 0.0), SIZE));
        l.advance(TICK);
        l.finger(1, Touch::Up, (0.0, 0.0), SIZE);
        assert_eq!(values(&l)[1], "1");
        assert!(!l.finger(1, Touch::Move, (x, y), SIZE) || l.drag.is_none());
        // What is chosen is in view too if nobody scrolled, as when a rule or a play chose it.
        l.hands[0].scroll.clear();
        assert!(shown(&l));
        l.hands[0].scroll_to(4, 0.0);
        assert!(!shown(&l));
        let (x, y) = middle(&l, (5, 1));
        let before = values(&l)[4].clone();
        l.finger(1, Touch::Down, (x, y), SIZE);
        l.finger(1, Touch::Move, (x, y - 60.0), SIZE);
        l.finger(1, Touch::Up, (x, y - 60.0), SIZE);
        l.advance(TICK);
        assert_eq!((values(&l)[4].clone(), middle(&l, (5, 1)).1), (before, y - 60.0));
        assert!(l.wheel(-100.0, (x, y), SIZE) && !l.wheel(1.0, (1.0, 1.0), SIZE));
        assert_eq!(middle(&l, (5, 1)).1, y);
        l.finger(1, Touch::Down, (x, y), SIZE);
        l.finger(1, Touch::Up, (x, y + 2.0), SIZE);
        l.advance(TICK);
        assert_eq!((values(&l)[4].as_str(), values(&l)[0].as_str()), ("1", "1"));
        // A button lets the game go on, and what is not on the screen cannot be set.
        let at = middle(&l, (6, 0));
        l.finger(2, Touch::Down, at, SIZE);
        l.advance(TICK);
        l.put(2, 0);
        l.advance(TICK);
        assert_eq!((values(&l)[2].as_str(), values(&l)[0].as_str(), l.chosen()), ("true", "3", None));
        // A play does the same with words.
        let play = crate::run::Play::parse(
            "a",
            r#"{ "input": "tap open 1; set loud 0.9; set on true; set hard a bit 5; set which 3 6", "ticks": 9,
            "expect": ["loud == 0.9 && on && hard == \"a bit\" && which == 3 && ticks == 2"] }"#,
        )
        .unwrap();
        let r = crate::run::play(&l.game, &play).unwrap();
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        for (bad, says) in [
            ("set loud 3", "a number from 0 to 1"),
            ("set lound 1", "did you mean \"loud\""),
            ("set hard maybe", "one of no, a bit, yes"),
        ] {
            let e = crate::play::Inputs::of(&l.game, bad).unwrap_err().join("\n");
            assert!(e.contains(says), "{e}");
        }
    }

    #[test]
    fn a_stick_says_how_far() {
        let mut l = Live::new(MENU, MENUS, None).unwrap();
        let walked = |l: &mut Live| {
            l.advance(TICK);
            let w = l.sim.world();
            w.game[l.game.fields.iter().position(|f| f.0 == "walked").unwrap()].to_string()
        };
        l.lean("D", 0.2);
        assert_eq!(walked(&mut l), "0.2");
        l.key("D", true);
        assert_eq!(walked(&mut l), "0.4", "a stick says more than the key it presses");
        l.key("Right", true);
        assert_eq!(walked(&mut l), "1.4", "but another key for the same is all the way down");
        l.lean("D", 0.0);
        l.key("Right", false);
        assert_eq!(walked(&mut l), "2.4");
    }

    #[test]
    fn a_player_can_change_the_keys_in_a_pause() {
        let mut l = Live::new(MENU, MENUS, None).unwrap();
        let press = |l: &mut Live, text: &str| {
            let spot = l.on_screen(|s, all| {
                let i = all.iter().position(|l| l.text == text).unwrap_or_else(|| panic!("{text}"));
                all[..=i].iter().rev().find(|l| s.all[l.spot.0].pressed()).unwrap().spot
            });
            let at = middle(l, spot);
            assert!(l.finger(0, Touch::Down, at, SIZE));
            l.finger(0, Touch::Up, at, SIZE);
        };
        l.pause();
        press(&mut l, "Change keys");
        // What does not choose anything here does not go on either.
        assert!(l.key("E", true) && l.paused && l.finger(0, Touch::Down, (2.0, 2.0), SIZE));
        press(&mut l, "jump");
        assert_eq!(l.chooses(), [true, true]);
        l.key("F7", true);
        l.key("D", true);
        l.key("D", false);
        let keys = |l: &Live| l.controls.iter().map(|c| format!("{} {}", c.0, c.1.join("+"))).collect::<Vec<_>>().join(", ");
        assert_eq!(keys(&l), "done Q, jump D+PadA, open E, walk Right+PadX", "the other one has a second key");
        press(&mut l, "jump");
        l.key("PadX", true);
        press(&mut l, "done");
        l.key("E", true);
        assert_eq!(keys(&l), "done E, jump D+PadX, open Q, walk Right+PadA", "they change places");
        press(&mut l, "jump");
        l.key("Escape", true);
        assert!(!l.chooses()[1] && l.paused);
        l.key("Escape", true);
        press(&mut l, "Go on");
        assert!(!l.paused);
        l.key("Q", true);
        l.advance(TICK);
        assert_eq!(l.chosen(), Some((1, 0)), "Q opens it now");
        // They stay for the next time, also after a new start, and a file with anything else in it does no harm.
        let kept = l.own_keys();
        let mut other = Live::new(MENU, MENUS, None).unwrap();
        other.load_keys(&kept);
        other.restart();
        assert_eq!(keys(&other), keys(&l));
        for bad in ["", "[", r#"{ "jump": ["Nope"], "fly": ["X"] }"#] {
            other.load_keys(bad);
            assert_eq!(keys(&other), "done Q, jump Space+PadA, open E, walk D+Right+PadX", "{bad}");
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
