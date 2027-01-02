//! A gamepad in the window. What its buttons and sticks mean is the same as in a browser, where web/player.js does it: it presses
//! the keys of the game, so every game can be played with one. How each system tells what is down is at the end.

use crate::live::Live;
use std::collections::BTreeSet;

/// What is down: the two sticks, where right and down are positive, and how far each button is pressed, from 0 to 1. The buttons have
/// the numbers that they have in a browser: 0 is A or the cross, 9 is Start, and 12 to 15 are the cross with the four ways.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub sticks: [f32; 4],
    pub buttons: [f32; 16],
}

impl State {
    fn on(&self, button: usize) -> bool {
        self.buttons[button] > 0.25
    }
}

/// What a gamepad does to the game.
#[derive(Debug, PartialEq)]
pub enum Act {
    Key(String, bool),
    /// How far down a stick or a trigger is that stands for a key.
    Lean(String, f32),
    Steer(f32, f32),
    Pause,
    Again,
}

/// The buttons that are easy to reach first.
const EASY: [usize; 11] = [0, 2, 3, 1, 7, 6, 5, 4, 10, 11, 8];
/// So far a stick counts as a key.
const STICK: f32 = 0.4;
/// Keys with which a game says itself what a button does.
const PAD: [(&str, usize); 11] = [
    ("PadA", 0),
    ("PadB", 1),
    ("PadX", 2),
    ("PadY", 3),
    ("PadL1", 4),
    ("PadR1", 5),
    ("PadL2", 6),
    ("PadR2", 7),
    ("PadSelect", 8),
    ("PadL3", 10),
    ("PadR3", 11),
];
/// The ways come after the buttons, as parts that can be down: left, right, up and down. Each with its letter and its arrow.
const WAYS: usize = 16;
const KEYS: [[&str; 3]; 4] = [["left", "A", "Left"], ["right", "D", "Right"], ["up", "W", "Up"], ["down", "S", "Down"]];
/// The button for each way.
const CROSS: [usize; 4] = [14, 15, 12, 13];

type Controls = Vec<(String, Vec<String>)>;

/// What the game is doing, as far as it matters to a gamepad.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mode {
    pub steers: bool,
    /// It can start again.
    pub over: bool,
    /// Something on the screen can be chosen.
    pub chooses: bool,
    /// The next key is for a control.
    pub listens: bool,
}

#[derive(Default)]
pub struct Pad {
    /// The controls that `does` was made for.
    known: Controls,
    /// The key that each part stands for.
    does: [Option<String>; WAYS + 4],
    held: BTreeSet<String>,
    /// Parts that were down, one bit for each.
    old: u32,
    /// What means nothing until it goes up.
    stale: u32,
    mode: Mode,
    leans: BTreeSet<String>,
}

/// The control for each of the four ways, if the game has one.
fn ways(mine: &[&(String, Vec<String>)]) -> [Option<String>; 4] {
    let mut ways: [Option<String>; 4] = Default::default();
    for (i, [way, letter, arrow]) in KEYS.iter().enumerate() {
        let has = |key: &str| mine.iter().find(|c| c.1.iter().any(|k| k == key) && !ways.iter().flatten().any(|w| *w == c.0));
        ways[i] = mine.iter().find(|c| c.0 == *way).or_else(|| has(arrow)).or_else(|| has(letter)).map(|c| c.0.clone());
    }
    // A letter alone may stand for something else, such as attack, when nothing goes the other way.
    for pair in [0, 2] {
        if ways[pair].is_some() != ways[pair + 1].is_some() {
            for i in [pair, pair + 1] {
                let arrow = |w: &String| mine.iter().any(|c| c.0 == *w && c.1.iter().any(|k| k == KEYS[i][2]));
                ways[i].take_if(|w| w != KEYS[i][0] && !arrow(w));
            }
        }
    }
    ways
}

impl Pad {
    /// Which key each part stands for: the ways, A for what Space does, the right trigger for the mouse, and then the rest. `now` are
    /// the controls with the keys that the player gave them.
    pub fn hold(&mut self, controls: &[(String, Vec<String>)], menus: &[String], now: &Controls) {
        self.known = now.clone();
        // The second player has controls of their own, and no gamepad.
        let second = |c: &str| c.strip_suffix('2').is_some_and(|first| controls.iter().any(|o| o.0 == first));
        let mine: Vec<_> = controls.iter().filter(|c| !c.1.is_empty() && !second(&c.0)).collect();
        let ways = ways(&mine);
        let key = |control: &str| now.iter().find(|c| c.0 == control).and_then(|c| c.1.first()).cloned();
        self.does = Default::default();
        for (i, w) in ways.iter().enumerate() {
            self.does[WAYS + i] = w.as_ref().and_then(|w| key(w));
        }
        let late = |c: &(String, Vec<String>)| menus.contains(&c.0);
        let space = |c: &(String, Vec<String>)| c.1.iter().any(|k| k == "Space");
        // Up may also be what Space does, such as a jump. Then A does it too.
        let way = |c: &(String, Vec<String>)| self.does.iter().flatten().any(|k| c.1.contains(k));
        let other = || mine.iter().copied().filter(|c| space(c) || !way(c));
        let mut rest: Vec<_> = other().filter(|c| !late(c)).chain(other().filter(|c| late(c))).collect();
        let mut free = EASY.to_vec();
        let mut put = |rest: &mut Vec<&(String, Vec<String>)>, control: &str, button: Option<usize>| {
            let Some(at) = free.iter().position(|f| Some(*f) == button) else { return };
            if let Some(k) = key(control) {
                self.does[free.remove(at)] = Some(k);
            }
            rest.retain(|c| c.0 != control);
        };
        for c in rest.clone() {
            let own = now.iter().find(|n| n.0 == c.0).and_then(|n| n.1.iter().find_map(|k| PAD.iter().find(|p| p.0 == k)));
            put(&mut rest, &c.0, own.map(|p| p.1));
        }
        for (key, button) in [("Space", 0), ("Mouse", 7)] {
            if let Some(c) = rest.iter().copied().find(|c| c.1.iter().any(|k| k == key)) {
                put(&mut rest, &c.0, Some(button));
            }
        }
        for c in rest.clone() {
            // The easiest one that is left.
            let next = EASY.into_iter().find(|b| self.does[*b].is_none());
            if let (Some(b), Some(k)) = (next, key(&c.0)) {
                self.does[b] = Some(k);
            }
        }
    }

    /// What happens before the next picture, `seconds` after the last one. Without a gamepad, all keys go up.
    pub fn read(&mut self, state: Option<&State>, seconds: f32, mode: Mode) -> Vec<Act> {
        let mut out = Vec::new();
        let none = State::default();
        let s = state.unwrap_or(&none);
        let [x, y, right, down] = s.sticks;
        let far = [-x, x, -y, y];
        let ways = (0..4).filter(|i| far[*i] > STICK || s.on(CROSS[*i])).map(|i| WAYS + i);
        let now = ways.chain(EASY.into_iter().chain([9]).filter(|b| s.on(*b))).fold(0, |all, n| all | 1 << n);
        let down_in = |all: u32| (0..WAYS + 4).filter(move |n| all >> n & 1 == 1);
        // The other stick looks around, slowly near its middle.
        let turn = |n: f32| if n.abs() < 0.15 { 0.0 } else { n * n.abs() * 200.0 * seconds.min(0.1) };
        if mode.steers && (turn(right) != 0.0 || turn(down) != 0.0) {
            out.push(Act::Steer(turn(right), -turn(down)));
        }
        // What is down while a menu opens or closes, or the game ends, means nothing until it goes up.
        let same = |m: Mode| Mode { steers: false, ..m };
        if same(self.mode) != same(mode) {
            self.stale = now;
        }
        self.mode = mode;
        self.stale &= now;
        let fresh = |pad: &Self, n: usize| (now & !pad.old & !pad.stale) >> n & 1 == 1;
        if fresh(self, 9) {
            out.push(Act::Pause);
        }
        if mode.over && !mode.chooses && fresh(self, 0) {
            out.push(Act::Again);
            self.stale |= 1;
        }
        // The next button is for a control that the player chose in a pause.
        if let Some(name) = PAD.iter().find(|p| mode.listens && fresh(self, p.1)) {
            out.push(Act::Key(name.0.into(), true));
            self.stale = now;
        }
        let menu = |n: usize| {
            Some(["MenuLeft", "MenuRight", "MenuUp", "MenuDown", "MenuGo"][if n == 0 { 4 } else { n.checked_sub(WAYS)? }])
        };
        let key = |n: usize| if mode.chooses { menu(n).map(String::from) } else { self.does[n].clone() };
        let want: BTreeSet<String> = down_in(now & !self.stale).filter_map(key).collect();
        out.extend(self.held.difference(&want).map(|k| Act::Key(k.clone(), false)));
        out.extend(want.difference(&self.held).map(|k| Act::Key(k.clone(), true)));
        // A stick or a trigger says how far, which the other buttons cannot.
        let mut parts: Vec<(String, f32)> = Vec::new();
        if state.is_some() && !mode.chooses {
            let way = |i: usize| (WAYS + i, ((far[i] - 0.1) / 0.85).clamp(0.0, 1.0));
            for (n, part) in (0..4).map(way).chain([6, 7].map(|b| (b, s.buttons[b]))) {
                if let Some(k) = &self.does[n] {
                    let part = if self.stale >> n & 1 == 1 { 0.0 } else { part };
                    match parts.iter_mut().find(|p| p.0 == *k) {
                        Some(p) => p.1 = p.1.max(part),
                        None => parts.push((k.clone(), part)),
                    }
                }
            }
            // What another button presses too is all the way down.
            let whole = down_in(now).filter(|n| *n < WAYS && ![6, 7].contains(n));
            for n in whole.chain((0..4).filter(|i| s.on(CROSS[*i])).map(|i| WAYS + i)) {
                parts.retain(|p| Some(&p.0) != self.does[n].as_ref());
            }
        }
        let before = std::mem::replace(&mut self.leans, parts.iter().map(|p| p.0.clone()).collect());
        out.extend(before.into_iter().filter(|k| !parts.iter().any(|p| p.0 == *k)).map(|k| Act::Lean(k, 0.0)));
        out.extend(parts.into_iter().map(|(k, part)| Act::Lean(k, part)));
        (self.old, self.held) = (now, want);
        out
    }

    /// Plays with what is down now.
    pub fn play(&mut self, live: &mut Live, state: Option<&State>, seconds: f32) {
        if self.known != live.controls {
            let hud = live.game.hud.iter().filter(|h| h.menu.is_some()).filter_map(|h| h.button);
            let menus: Vec<String> = hud.map(|b| live.game.controls[b].0.clone()).collect();
            self.hold(&live.game.controls, &menus, &live.controls);
        }
        let [chooses, listens] = live.chooses();
        let mode = Mode { steers: live.steers(), over: live.can_again(), chooses, listens };
        for act in self.read(state, seconds, mode) {
            match act {
                Act::Key(key, down) => _ = live.key(&key, down),
                Act::Lean(key, part) => live.lean(&key, part),
                Act::Steer(x, y) => live.steer(x, y),
                Act::Pause => live.toggle_pause(),
                Act::Again => live.again(),
            }
        }
    }
}

/// Apple's GameController, asked for when the window opens: a program that only plays in a terminal does not need it.
#[cfg(target_os = "macos")]
mod system {
    use super::State;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Bool, Sel};
    use objc2::{msg_send, sel};
    use std::ffi::{CStr, c_char, c_int, c_void};
    use std::ptr::null_mut;

    type Thing = Retained<AnyObject>;

    unsafe extern "C" {
        fn dlopen(name: *const c_char, how: c_int) -> *mut c_void;
        fn dlsym(from: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    pub struct Pads {
        /// The parts of the system for gamepads and for shaking, if this one has them.
        open: [*mut c_void; 2],
        /// What shakes, and the gamepad that it belongs to.
        engine: Option<(Thing, Thing)>,
    }

    /// Another part of a thing, if it has one of this name.
    fn part(of: &AnyObject, name: Sel) -> Option<Thing> {
        // SAFETY: only names of parts that are things are given here, and the thing is asked whether it knows the name.
        unsafe {
            let knows: Bool = msg_send![of, respondsToSelector: name];
            if knows.as_bool() { msg_send![of, performSelector: name] } else { None }
        }
    }

    pub(super) fn state(pad: &AnyObject) -> State {
        // SAFETY: what has such a name in GCExtendedGamepad is a button or an axis, and both have a `value`.
        let value = |of: &AnyObject, name| part(of, name).map_or(0.0, |p| unsafe { msg_send![&*p, value] });
        let stick = |name| part(pad, name).map_or([0.0; 2], |s| [value(&s, sel!(xAxis)), -value(&s, sel!(yAxis))]);
        let cross = part(pad, sel!(dpad));
        let way = |name| cross.as_ref().map_or(0.0, |c| value(c, name));
        let ([x, y], [right, down]) = (stick(sel!(leftThumbstick)), stick(sel!(rightThumbstick)));
        let b = |name| value(pad, name);
        State {
            sticks: [x, y, right, down],
            buttons: [
                b(sel!(buttonA)),
                b(sel!(buttonB)),
                b(sel!(buttonX)),
                b(sel!(buttonY)),
                b(sel!(leftShoulder)),
                b(sel!(rightShoulder)),
                b(sel!(leftTrigger)),
                b(sel!(rightTrigger)),
                b(sel!(buttonOptions)),
                b(sel!(buttonMenu)),
                b(sel!(leftThumbstickButton)),
                b(sel!(rightThumbstickButton)),
                way(sel!(up)),
                way(sel!(down)),
                way(sel!(left)),
                way(sel!(right)),
            ],
        }
    }

    impl Default for Pads {
        fn default() -> Self {
            let all = [
                c"/System/Library/Frameworks/GameController.framework/GameController",
                c"/System/Library/Frameworks/CoreHaptics.framework/CoreHaptics",
            ];
            // SAFETY: these are parts of the system. They stay open until the program ends. 1 is RTLD_LAZY.
            Self { open: all.map(|name| unsafe { dlopen(name.as_ptr(), 1) }), engine: None }
        }
    }

    impl Pads {
        /// The first gamepad with all that one needs.
        fn first(&self) -> Option<(Thing, Thing)> {
            // SAFETY: `controllers` is a list of GCController, and is asked only for places that it has.
            unsafe {
                let all: Thing = msg_send![AnyClass::get(c"GCController")?, controllers];
                let n: usize = msg_send![&*all, count];
                (0..n).find_map(|i| {
                    let one: Thing = msg_send![&*all, objectAtIndex: i];
                    let pad = part(&one, sel!(extendedGamepad))?;
                    Some((one, pad))
                })
            }
        }

        pub fn read(&mut self) -> Option<State> {
            Some(state(&self.first()?.1))
        }

        /// One of the words that Apple's functions want.
        fn word(&self, from: usize, name: &CStr) -> Option<&'static AnyObject> {
            // SAFETY: each of these names is a constant text, so there is a pointer to one that always stays.
            unsafe {
                let place = dlsym(Some(self.open[from]).filter(|o| !o.is_null())?, name.as_ptr());
                place.cast::<*const AnyObject>().as_ref()?.as_ref()
            }
        }

        /// One long shake.
        pub(super) fn pattern(&self, much: f32, seconds: f32) -> Option<Thing> {
            let strong = self.word(1, c"CHHapticEventParameterIDHapticIntensity")?;
            let long = self.word(1, c"CHHapticEventTypeHapticContinuous")?;
            // SAFETY: the forms of these functions are those in Apple's headers. `new` gives a thing that is ours, or nothing.
            unsafe {
                let list = |of: &AnyObject| -> Option<Thing> { msg_send![AnyClass::get(c"NSArray")?, arrayWithObject: of] };
                let part: Option<Thing> = {
                    let new: objc2::rc::Allocated<AnyObject> = msg_send![AnyClass::get(c"CHHapticEventParameter")?, alloc];
                    msg_send![new, initWithParameterID: strong, value: much]
                };
                let event: Option<Thing> = {
                    let new: objc2::rc::Allocated<AnyObject> = msg_send![AnyClass::get(c"CHHapticEvent")?, alloc];
                    let parts = list(&*part?)?;
                    msg_send![new, initWithEventType: long, parameters: &*parts, relativeTime: 0.0f64, duration: f64::from(seconds)]
                };
                let none: Thing = msg_send![AnyClass::get(c"NSArray")?, array];
                let new: objc2::rc::Allocated<AnyObject> = msg_send![AnyClass::get(c"CHHapticPattern")?, alloc];
                msg_send![new, initWithEvents: &*list(&*event?)?, parameters: &*none, error: null_mut::<*mut AnyObject>()]
            }
        }

        pub fn shake(&mut self, much: f32, seconds: f32) {
            self.try_shake(much, seconds);
        }

        /// Nothing where the gamepad cannot shake.
        fn try_shake(&mut self, much: f32, seconds: f32) -> Option<()> {
            let (one, _) = self.first()?;
            let pattern = self.pattern(much, seconds)?;
            let whole = self.word(0, c"GCHapticsLocalityDefault")?;
            let no = null_mut::<*mut AnyObject>();
            // SAFETY: as above.
            unsafe {
                if self.engine.as_ref().is_none_or(|e| !std::ptr::eq(&*e.0, &*one)) {
                    let engine: Option<Thing> = msg_send![&*part(&one, sel!(haptics))?, createEngineWithLocality: whole];
                    self.engine = Some((one, engine?));
                }
                let engine = &*self.engine.as_ref()?.1;
                // It goes to sleep when nothing shakes for a while.
                let well: Bool = msg_send![engine, startAndReturnError: no];
                let player: Option<Thing> = msg_send![engine, createPlayerWithPattern: &*pattern, error: no];
                let _: Bool = msg_send![&*player.filter(|_| well.as_bool())?, startAtTime: 0.0f64, error: no];
            }
            Some(())
        }
    }
}

/// What the events of Linux mean, apart from the system, so that every computer can test it. Numbers are those of
/// linux/input-event-codes.h.
#[cfg(any(target_os = "linux", test))]
mod events {
    use super::State;

    /// The kinds of events: a button, and something that has a place.
    const BUTTON: u16 = 1;
    const PLACE: u16 = 3;

    /// `by_place` is true for gamepads whose makers call the upper button north, and not X: those of Sony and Nintendo.
    pub fn take(s: &mut State, ranges: &[[i32; 2]; 18], by_place: bool, (kind, code, value): (u16, u16, i32)) {
        let button = match code {
            0x130 | 0x131 => code - 0x130,
            0x133 | 0x134 => (2 + (code - 0x133)) ^ u16::from(by_place),
            0x136..=0x13b => code - 0x136 + 4,
            0x13d | 0x13e => code - 0x13d + 10,
            0x220..=0x223 => code - 0x220 + 12,
            _ => u16::MAX,
        };
        // Triggers mostly say how far they are, too, and that counts.
        let far = |axis: usize| ranges[axis] != [0; 2];
        if kind == BUTTON && !(button == 6 && far(2) || button == 7 && far(5)) {
            if let Some(b) = s.buttons.get_mut(usize::from(button)) {
                *b = f32::from(u8::from(value != 0));
            }
        } else if let Some([from, to]) = ranges.get(usize::from(code)).filter(|r| kind == PLACE && r[1] > r[0]) {
            let part = ((value - from) as f32 / (to - from) as f32).clamp(0.0, 1.0);
            let both = |s: &mut State, a: usize| (s.buttons[a], s.buttons[a + 1]) = ((value < 0).into(), (value > 0).into());
            match code {
                0 | 1 => s.sticks[usize::from(code)] = part * 2.0 - 1.0,
                3 | 4 => s.sticks[usize::from(code) - 1] = part * 2.0 - 1.0,
                2 => s.buttons[6] = part,
                5 => s.buttons[7] = part,
                16 => both(s, 14),
                17 => both(s, 12),
                _ => {}
            }
        }
    }
}

/// Straight from /dev/input, where each gamepad is a file. Who sits at the computer may read it.
#[cfg(target_os = "linux")]
mod system {
    use super::{State, events};
    use std::fs::{File, OpenOptions};
    use std::io::{ErrorKind, Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    use std::time::{Duration, Instant};

    /// O_NONBLOCK, and what ioctl calls a question about these files.
    const AT_ONCE: i32 = 0o4000;
    const READ: u64 = 2 << 30;
    const WRITE: u64 = 1 << 30;

    unsafe extern "C" {
        fn ioctl(file: i32, what: std::ffi::c_ulong, ...) -> i32;
    }

    /// Asks a file for so many bytes.
    fn ask<const N: usize>(f: &File, number: u64) -> Option<[u8; N]> {
        let mut out = [0; N];
        // SAFETY: the system writes at most N bytes, as the question says.
        let well = unsafe { ioctl(f.as_raw_fd(), (READ | (N as u64) << 16 | 0x45 << 8 | number) as _, out.as_mut_ptr()) };
        (well >= 0).then_some(out)
    }

    struct Pad {
        file: File,
        state: State,
        ranges: [[i32; 2]; 18],
        by_place: bool,
        /// The number of the shaking that it knows.
        shakes: i16,
    }

    #[derive(Default)]
    pub struct Pads {
        pad: Option<Pad>,
        /// When somebody looked for one the last time.
        looked: Option<Instant>,
    }

    fn open(path: &std::path::Path) -> Option<Pad> {
        // Shaking needs more than reading.
        let with = |write| OpenOptions::new().read(true).write(write).custom_flags(AT_ONCE).open(path).ok();
        let file = with(true).or_else(|| with(false))?;
        // Every gamepad has the lowest of the four buttons, and nothing else has it.
        let buttons: [u8; 0x60] = ask(&file, 0x21)?;
        if buttons[0x130 / 8] & 1 == 0 {
            return None;
        }
        let id: [u8; 8] = ask(&file, 0x02)?;
        let maker = u16::from_ne_bytes([id[2], id[3]]);
        let mut pad =
            Pad { file, state: State::default(), ranges: [[0; 2]; 18], by_place: [0x054c, 0x057e].contains(&maker), shakes: -1 };
        for axis in [0u16, 1, 2, 3, 4, 5, 16, 17] {
            // Where it is now, and then the least and the most.
            let Some(all) = ask::<24>(&pad.file, 0x40 + u64::from(axis)) else { continue };
            let [now, from, to] = [0, 4, 8].map(|i| i32::from_ne_bytes([all[i], all[i + 1], all[i + 2], all[i + 3]]));
            pad.ranges[usize::from(axis)] = [from, to];
            events::take(&mut pad.state, &pad.ranges, pad.by_place, (3, axis, now));
        }
        Some(pad)
    }

    impl Pads {
        pub fn read(&mut self) -> Option<State> {
            if self.pad.is_none() && self.looked.is_none_or(|l| l.elapsed() > Duration::from_secs(2)) {
                self.looked = Some(Instant::now());
                let mut all: Vec<_> = std::fs::read_dir("/dev/input").ok()?.flatten().map(|f| f.path()).collect();
                all.retain(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("event")));
                all.sort();
                self.pad = all.iter().find_map(|p| open(p));
            }
            let pad = self.pad.as_mut()?;
            // ponytail: after a pause of many seconds the system may have thrown some events away. SYN_DROPPED would tell.
            let mut all = [0; size_of::<usize>() * 2 + 8];
            loop {
                match pad.file.read(&mut all) {
                    Ok(n) if n == all.len() => {
                        let e = &all[size_of::<usize>() * 2..];
                        let [kind, code] = [0, 2].map(|i| u16::from_ne_bytes([e[i], e[i + 1]]));
                        let value = i32::from_ne_bytes([e[4], e[5], e[6], e[7]]);
                        events::take(&mut pad.state, &pad.ranges, pad.by_place, (kind, code, value));
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => return Some(pad.state.clone()),
                    // Somebody pulled it out.
                    _ => {
                        self.pad = None;
                        return None;
                    }
                }
            }
        }

        pub fn shake(&mut self, much: f32, seconds: f32) {
            let Some(pad) = &mut self.pad else { return };
            // `ff_effect` in linux/input.h: FF_RUMBLE, its number, and from byte 10 how long, from byte 16 how strong both motors are.
            let mut effect = [0u8; 16 + size_of::<usize>() * 4];
            effect[..2].copy_from_slice(&0x50u16.to_ne_bytes());
            effect[2..4].copy_from_slice(&pad.shakes.to_ne_bytes());
            effect[10..12].copy_from_slice(&((seconds * 1000.0) as u16).to_ne_bytes());
            let strong = ((much * 65535.0) as u16).to_ne_bytes();
            effect[16..18].copy_from_slice(&strong);
            effect[18..20].copy_from_slice(&strong);
            // SAFETY: the system reads the effect, and writes its number there.
            let well =
                unsafe { ioctl(pad.file.as_raw_fd(), (WRITE | (effect.len() as u64) << 16 | 0x4580) as _, effect.as_mut_ptr()) };
            if well >= 0 {
                pad.shakes = i16::from_ne_bytes([effect[2], effect[3]]);
                // An event that says: play it once. The time at the front counts for nothing.
                let mut play = [0u8; size_of::<usize>() * 2 + 8];
                let e = &mut play[size_of::<usize>() * 2..];
                e[..2].copy_from_slice(&0x15u16.to_ne_bytes());
                e[2..4].copy_from_slice(&pad.shakes.to_ne_bytes());
                e[4..].copy_from_slice(&1i32.to_ne_bytes());
                let _ = pad.file.write(&play);
            }
        }
    }
}

/// What XInput says, apart from the system.
#[cfg(any(windows, test))]
fn xinput(buttons: u16, triggers: [u8; 2], sticks: [i16; 4]) -> State {
    // The bit of each button, in the order of a browser. 6 and 7 are the triggers.
    const BITS: [u16; 16] = [0x1000, 0x2000, 0x4000, 0x8000, 0x100, 0x200, 0, 0, 0x20, 0x10, 0x40, 0x80, 1, 2, 4, 8];
    let mut all = BITS.map(|b| f32::from(u8::from(buttons & b != 0)));
    (all[6], all[7]) = (f32::from(triggers[0]) / 255.0, f32::from(triggers[1]) / 255.0);
    let [x, y, right, down] = sticks.map(|s| (f32::from(s) / 32767.0).max(-1.0));
    State { sticks: [x, -y, right, -down], buttons: all }
}

/// XInput is a part of Windows since Windows 8. It knows gamepads that are made for it, and no others.
#[cfg(windows)]
mod system {
    use super::{State, xinput};
    use std::time::{Duration, Instant};

    #[repr(C)]
    #[derive(Default)]
    struct Now {
        number: u32,
        buttons: u16,
        triggers: [u8; 2],
        sticks: [i16; 4],
    }

    #[link(name = "xinput1_4", kind = "raw-dylib")]
    unsafe extern "system" {
        fn XInputGetState(which: u32, now: *mut Now) -> u32;
        fn XInputSetState(which: u32, motors: *const [u16; 2]) -> u32;
    }

    #[derive(Default)]
    pub struct Pads {
        which: Option<u32>,
        /// Asking for one that is not there takes long.
        looked: Option<Instant>,
        /// When to stop shaking.
        until: Option<Instant>,
    }

    impl Pads {
        fn motors(&self, much: f32) {
            if let Some(which) = self.which {
                // SAFETY: two numbers, which the system only reads.
                unsafe { XInputSetState(which, &[(much * 65535.0) as u16; 2]) };
            }
        }

        pub fn read(&mut self) -> Option<State> {
            if self.until.take_if(|u| *u < Instant::now()).is_some() {
                self.motors(0.0);
            }
            let mut now = Now::default();
            // SAFETY: the system fills in `now`, which has the form of XINPUT_STATE.
            let mut there = |which: &u32| unsafe { XInputGetState(*which, &mut now) } == 0;
            self.which.take_if(|w| !there(w));
            if self.which.is_none() {
                if self.looked.is_some_and(|l| l.elapsed() < Duration::from_secs(2)) {
                    return None;
                }
                self.looked = Some(Instant::now());
                self.which = (0..4).find(there);
            }
            self.which.map(|_| xinput(now.buttons, now.triggers, now.sticks))
        }

        pub fn shake(&mut self, much: f32, seconds: f32) {
            self.motors(much);
            self.until = Some(Instant::now() + Duration::from_secs_f32(seconds));
        }
    }
}

/// Other systems have none yet.
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod system {
    #[derive(Default)]
    pub struct Pads;

    impl Pads {
        pub fn read(&mut self) -> Option<super::State> {
            None
        }
        pub fn shake(&mut self, _: f32, _: f32) {}
    }
}
pub use system::Pads;

#[cfg(test)]
mod tests {
    use super::*;

    fn controls(text: &str) -> Controls {
        let one = |c: &str| c.split_once(' ').map(|(name, keys)| (name.to_string(), keys.split(' ').map(String::from).collect()));
        text.split(", ").filter_map(one).collect()
    }

    fn pad(text: &str) -> Pad {
        let mut pad = Pad::default();
        pad.hold(&controls(text), &["buy".into()], &controls(text));
        pad
    }

    /// What happens when these buttons are down and the sticks are there.
    fn now(pad: &mut Pad, buttons: &[usize], sticks: [f32; 4], mode: Mode) -> String {
        let mut s = State { sticks, ..State::default() };
        buttons.iter().for_each(|b| s.buttons[*b] = 0.5);
        say(pad.read(Some(&s), 0.1, mode))
    }

    fn say(acts: Vec<Act>) -> String {
        let one = |a| match a {
            Act::Key(k, down) => Some(format!("{}{k}", if down { "+" } else { "-" })),
            Act::Steer(x, y) => Some(format!("steer {} {}", x.round(), y.round())),
            Act::Pause => Some("pause".into()),
            Act::Again => Some("again".into()),
            Act::Lean(..) => None,
        };
        acts.into_iter().filter_map(one).collect::<Vec<_>>().join(" ")
    }

    const PLAY: Mode = Mode { steers: false, over: false, chooses: false, listens: false };
    const MENU: Mode = Mode { chooses: true, ..PLAY };
    const MID: [f32; 4] = [0.0; 4];

    /// The same cases as in tests/pad.mjs for the browser.
    #[test]
    fn plays_like_a_gamepad_in_the_browser() {
        let p = &mut pad("a E1, b E2, c E3, d E4, e E5, f E6, g E7, h E8, i E9, roll R PadB, zoom PadL2");
        assert_eq!(now(p, &[1], MID, PLAY), "+R");
        assert_eq!(now(p, &[6], MID, PLAY), "-R +PadL2");
        assert_eq!(now(p, &[0, 2, 3, 7, 5, 4, 10, 11, 8], MID, PLAY), "-PadL2 +E1 +E2 +E3 +E4 +E5 +E6 +E7 +E8 +E9");
        now(p, &[], MID, PLAY);
        assert_eq!(now(p, &[2], MID, PLAY), "+E2", "the easiest ones first");

        let p = &mut pad("left A, up Space Up W, use E");
        assert_eq!(now(p, &[0], MID, PLAY), "+Space");
        assert_eq!(now(p, &[0], [0.0, -1.0, 0.0, 0.0], PLAY), "", "one key, however it is pressed");
        assert_eq!(now(p, &[2], MID, PLAY), "-Space +E");
        assert_eq!(now(p, &[], MID, PLAY), "-E");

        let p = &mut pad("buy B, fire Mouse, hop W Space, left A, right D, use E");
        assert_eq!(now(p, &[], MID, PLAY), "");
        assert_eq!(now(p, &[0], [0.9, 0.0, 0.0, 0.0], PLAY), "+D +W");
        assert_eq!(now(p, &[0], [0.9, 0.0, 0.0, 0.0], PLAY), "", "a key that stays down is said once");
        assert_eq!(now(p, &[15, 7, 2], MID, PLAY), "-W +E +Mouse");
        assert_eq!(now(p, &[3], [0.0, 1.0, 0.0, 0.0], PLAY), "-D -E -Mouse +B", "up alone is no way here");
        assert_eq!(now(p, &[9], MID, PLAY), "pause -B");
        assert_eq!(now(p, &[9], [0.0, 0.0, 1.0, 0.0], PLAY), "", "only some games turn");
        let turns = Mode { steers: true, ..PLAY };
        assert_eq!(now(p, &[], [0.1, 0.1, 1.0, -0.5], turns), "steer 20 5");
        // A menu opens while A is down.
        assert_eq!(now(p, &[0], MID, turns), "+W");
        assert_eq!(now(p, &[0], MID, MENU), "-W");
        assert_eq!(now(p, &[0, 13], MID, MENU), "+MenuDown");
        assert_eq!(now(p, &[], MID, MENU), "-MenuDown");
        assert_eq!(now(p, &[0], MID, MENU), "+MenuGo");
        assert_eq!(now(p, &[0], MID, PLAY), "-MenuGo", "who presses the last button does not hop");
        assert_eq!(now(p, &[], MID, PLAY), "");
        assert_eq!(now(p, &[0], MID, PLAY), "+W");
        let over = Mode { over: true, ..PLAY };
        assert_eq!(now(p, &[0], MID, over), "-W");
        now(p, &[], MID, over);
        assert_eq!(now(p, &[0], MID, over), "again");
        now(p, &[], MID, PLAY);
        now(p, &[0], MID, PLAY);
        assert_eq!(say(p.read(None, 0.1, PLAY)), "-W", "a gamepad that is gone lets go");
    }

    #[test]
    fn a_stick_says_how_far_and_a_button_is_all_the_way_down() {
        let p = &mut pad("go G PadR2, hop Space, left A, right D");
        let leans = |p: &mut Pad, buttons: &[usize], x: f32| {
            let mut s = State { sticks: [x, 0.0, 0.0, 0.0], ..State::default() };
            buttons.iter().for_each(|b| s.buttons[*b] = 0.5);
            let one = |a| if let Act::Lean(k, part) = a { Some(format!("{k} {part:.2}")) } else { None };
            p.read(Some(&s), 0.1, PLAY).into_iter().filter_map(one).collect::<Vec<_>>().join(", ")
        };
        assert_eq!(leans(p, &[7], 0.3), "A 0.00, D 0.24, G 0.50");
        assert_eq!(leans(p, &[15], 0.3), "D 0.00, A 0.00, G 0.00");
        let gone: Vec<Act> = p.read(None, 0.1, PLAY);
        assert!(gone.contains(&Act::Lean("A".into(), 0.0)) && gone.contains(&Act::Lean("G".into(), 0.0)), "{gone:?}");
        assert_eq!(p.read(None, 0.1, PLAY), [], "nothing is said about sticks that are not there");
    }

    /// The player gives hopping another key and the button X, and the second player has none.
    #[test]
    fn a_gamepad_in_a_game_does_what_the_player_chose() {
        const JSON: &str = r#"{ "smolengine": 1, "name": "T", "controls": { "left": "A", "right": "D", "hop": "Space", "hop2": "Up" }, "game": { "far": 0.0, "hops": 0 },
            "kinds": { "one": { "body": "none" } }, "levels": { "a": [{ "kind": "one", "at": [0, 0, 0] }] } }"#;
        let rules = r#"fn one_tick(g, me) { g.far = amount("right"); if pressed("hop") { g.hops += 1; } if pressed("hop2") { g.hops += 100; } }"#;
        let mut live = Live::new(JSON, rules, None).unwrap();
        let mut p = Pad::default();
        let mut press = |live: &mut Live, buttons: &[usize], x: f32| {
            let mut s = State { sticks: [x, 0.0, 0.0, 0.0], ..State::default() };
            buttons.iter().for_each(|b| s.buttons[*b] = 1.0);
            p.play(live, Some(&s), 1.0 / 60.0);
            live.advance(1.0 / 60.0);
            let g = live.sim.world().game.clone();
            format!("{g:?}")
        };
        let far = press(&mut live, &[0], 0.57);
        assert!(far.contains("0.53") && far.contains("Int(1)"), "{far}");
        press(&mut live, &[], 0.0);
        live.load_keys(r#"{ "hop": ["J", "PadX"] }"#);
        press(&mut live, &[0], 0.0);
        let before = press(&mut live, &[], 0.0);
        let after = press(&mut live, &[2], 0.0);
        assert!(before.contains("Int(1)") && after.contains("Int(2)"), "{before} {after}");
        press(&mut live, &[9], 0.0);
        assert!(live.paused);
        // The button that lets the game go on does nothing else.
        press(&mut live, &[], 0.0);
        press(&mut live, &[0], 0.0);
        assert!(!live.paused && press(&mut live, &[0], 0.0) == after);
    }

    /// A gamepad as Linux tells of it: a stick from 0 to 255, a trigger, the cross, and the two buttons that makers name differently.
    #[test]
    fn events_of_linux_mean_the_same() {
        let mut s = State::default();
        let mut ranges = [[0; 2]; 18];
        for (axis, range) in [(0, [0, 255]), (1, [-32768, 32767]), (2, [0, 1023]), (4, [0, 255]), (16, [-1, 1]), (17, [-1, 1])] {
            ranges[axis] = range;
        }
        let mut take = |by_place, all: &[(u16, u16, i32)]| {
            all.iter().for_each(|e| events::take(&mut s, &ranges, by_place, *e));
            s.clone()
        };
        let now = take(
            false,
            &[(3, 0, 255), (3, 1, -32768), (3, 2, 512), (1, 0x138, 1), (3, 4, 0), (3, 16, -1), (3, 17, 1), (0, 0, 0)],
        );
        assert_eq!(now.sticks, [1.0, -1.0, 0.0, -1.0]);
        assert!((now.buttons[6] - 0.5).abs() < 0.01 && now.buttons[12..] == [0.0, 1.0, 1.0, 0.0], "{now:?}");
        let on = |s: &State| (0..12).filter(|i| s.on(*i) && *i != 6).collect::<Vec<_>>();
        let keys = [0x130, 0x131, 0x136, 0x139, 0x13a, 0x13b, 0x13d, 0x13e].map(|k| (1, k, 1));
        assert_eq!(on(&take(false, &keys)), [0, 1, 4, 7, 8, 9, 10, 11]);
        let up = keys.map(|k| (1, k.1, 0));
        assert!(on(&take(false, &up)).is_empty());
        assert_eq!(on(&take(false, &[(1, 0x133, 1)])), [2], "X of a gamepad for Windows");
        take(false, &[(1, 0x133, 0)]);
        assert_eq!(on(&take(true, &[(1, 0x133, 1)])), [3], "the triangle is above");
        // Numbers that no gamepad has.
        let before = take(true, &[]);
        assert_eq!(take(true, &[(1, 0xffff, 1), (3, 0xffff, 5), (9, 1, 1), (3, 5, 9), (1, 0x135, 1)]), before);
    }

    #[test]
    fn xinput_means_the_same() {
        let s = xinput(0x1000 | 0x10 | 8, [255, 0], [32767, 32767, 0, -32768]);
        assert_eq!(s.sticks, [1.0, -1.0, 0.0, 1.0]);
        assert_eq!((0..16).filter(|i| s.on(*i)).collect::<Vec<_>>(), [0, 6, 9, 15]);
    }

    /// Apple can make a gamepad that is only a note of one, and that is read like a real one.
    #[cfg(target_os = "macos")]
    #[test]
    fn reads_a_gamepad_of_the_mac_and_knows_how_to_shake_it() {
        use objc2::rc::Retained;
        use objc2::runtime::{AnyClass, AnyObject};
        use objc2::{msg_send, sel};
        let mut pads = Pads::default();
        // Nobody says whether there is one here, but asking does no harm, and nor does shaking none.
        pads.read();
        pads.shake(0.0, 0.1);
        // SAFETY: these functions are in Apple's headers with these forms.
        unsafe {
            let one: Retained<AnyObject> = msg_send![AnyClass::get(c"GCController").unwrap(), controllerWithExtendedGamepad];
            let pad: Retained<AnyObject> = msg_send![&*one, extendedGamepad];
            let part = |name| -> Retained<AnyObject> { msg_send![&*pad, performSelector: name] };
            assert_eq!(system::state(&pad), State::default());
            let _: () = msg_send![&*part(sel!(buttonX)), setValue: 1.0f32];
            let _: () = msg_send![&*part(sel!(rightTrigger)), setValue: 0.5f32];
            let _: () = msg_send![&*part(sel!(leftThumbstick)), setValueForXAxis: 0.25f32, yAxis: 1.0f32];
            let _: () = msg_send![&*part(sel!(dpad)), setValueForXAxis: -1.0f32, yAxis: 0.0f32];
            let now = system::state(&pad);
            assert_eq!(now.sticks, [0.25, -1.0, 0.0, 0.0], "up is below 0, as in a browser");
            assert_eq!((now.buttons[2], now.buttons[7], now.buttons[14], now.buttons[0]), (1.0, 0.5, 1.0, 0.0));
        }
        assert!(pads.pattern(0.5, 0.2).is_some());
    }
}
