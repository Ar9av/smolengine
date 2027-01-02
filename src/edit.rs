//! Changing a level with the mouse. It knows nothing about windows. Each change replaces a few characters of game.json,
//! so that the rest stays as somebody wrote it, and whoever edits the same file sees only what was meant.

use crate::aim::{STEEPEST, angles, way};
use crate::live::Files;
use crate::picture::{Edit, camera, sizes, through};
use crate::sim::{Shapes, Thing, World, shapes};
use crate::world::{Body, Game, View};
use rapier3d::parry::bounding_volume::Aabb;
use rapier3d::parry::query::{Ray, RayCast};
use rapier3d::prelude::Vector;
use std::collections::BTreeSet;
use std::ops::Range;
use std::rc::Rc;

/// Where something stands in a text.
type Span = Range<usize>;

/// How often one can go back.
const MOST_BACK: usize = 200;

/// The mouse moves things by these steps, so that they stay in line with each other.
const STEP: f32 = 0.1;

/// A hand on the mouse is never quite still.
const STILL: f32 = 4.0;

const REACH: f32 = 2000.0;

const HELP: [&str; 3] = [
    "Drag: move   Shift and drag: up, down   R: turn",
    "C: copy   X: delete   N: add   Tab: add what   Z: back",
    "Right button: look   W A S D Q E: fly   F2: play",
];

fn blank(text: &str, from: usize) -> usize {
    from + text[from..].bytes().take_while(u8::is_ascii_whitespace).count()
}

/// Where the value ends that begins here. The text was read as JSON before, so it has no mistakes.
fn end(text: &str, from: usize) -> usize {
    let (mut deep, mut quoted, mut skip) = (0, false, false);
    for (i, b) in text.bytes().enumerate().skip(from) {
        match b {
            _ if std::mem::take(&mut skip) => continue,
            b'\\' => skip = quoted,
            b'"' => quoted = !quoted,
            _ if quoted => {}
            b'{' | b'[' => deep += 1,
            b'}' | b']' if deep > 0 => deep -= 1,
            b'}' | b']' | b',' | b':' | b' ' | b'\t' | b'\r' | b'\n' if deep == 0 => return i,
            _ => continue,
        }
        if deep == 0 && !quoted && b != b'\\' {
            return i + 1;
        }
    }
    text.len()
}

/// What an object or a list holds: the name, all of it, and its value.
fn parts(text: &str, whole: &Span) -> Vec<(String, Span, Span)> {
    let (mut all, mut at) = (Vec::new(), blank(text, whole.start + 1));
    let object = text[whole.clone()].starts_with('{');
    while at + 1 < whole.end {
        let start = at;
        let mut name = String::new();
        if object {
            let to = end(text, at);
            name = serde_json::from_str(&text[at..to]).unwrap_or_default();
            at = blank(text, blank(text, to) + 1);
        }
        let to = end(text, at);
        all.push((name, start..to, at..to));
        at = blank(text, blank(text, to) + 1);
    }
    all
}

/// The value with a name. Of two with the same name, the last one counts.
fn member(text: &str, whole: &Span, name: &str) -> Option<Span> {
    parts(text, whole).into_iter().rev().find(|p| p.0 == name).map(|p| p.2)
}

/// The list of a level, and everything in it.
fn level(text: &str, name: &str) -> Option<(Span, Vec<Span>)> {
    let root = blank(text, 0)..text.len();
    let list = member(text, &member(text, &root, "levels")?, name)?;
    let all = parts(text, &list).into_iter().map(|p| p.2).collect();
    Some((list, all))
}

/// Which of them are single things, in the order in which a world has them. Those of other files come after them.
fn single(text: &str, all: &[Span]) -> Vec<usize> {
    let has = |i: usize, name: &str| member(text, &all[i], name).is_some();
    (0..all.len()).filter(|i| !has(*i, "scatter") && (has(*i, "kind") || !has(*i, "file"))).collect()
}

fn number(n: f32) -> String {
    // Adding nothing turns -0 into 0.
    format!("{}", (f64::from(n) * 1000.0).round() / 1000.0 + 0.0)
}

fn with(text: &str, span: &Span, new: &str) -> String {
    format!("{}{new}{}", &text[..span.start], &text[span.end..])
}

/// Gives a thing another value, or one that it did not have.
fn put(text: &str, thing: &Span, name: &str, value: &str) -> String {
    if let Some(old) = member(text, thing, name) {
        return with(text, &old, value);
    }
    let to = parts(text, thing).last().map_or(thing.start + 1, |p| p.1.end);
    with(text, &(to..to), &format!(", \"{name}\": {value}"))
}

/// Adds a thing after this one, with the same space before it as others have.
fn insert(text: &str, (list, all): &(Span, Vec<Span>), after: Option<usize>, new: &str) -> String {
    let Some(i) = after.or(all.len().checked_sub(1)) else {
        let at = list.start + 1;
        return with(text, &(at..at), new);
    };
    let (from, to) = if i > 0 { (all[i - 1].end, all[i].start) } else { (list.start + 1, all[0].start) };
    let space: String = text[from..to].chars().filter(|c| *c != ',').collect();
    with(text, &(all[i].end..all[i].end), &format!(",{}{new}", if space.is_empty() { " " } else { &space }))
}

fn remove(text: &str, all: &[Span], i: usize) -> String {
    let cut = match i {
        0 if all.len() > 1 => all[0].start..all[1].start,
        0 => all[0].clone(),
        _ => all[i - 1].end..all[i].end,
    };
    with(text, &cut, "")
}

/// A thing that hangs on the mouse.
struct Drag {
    /// Where it was taken, and where the thing was then.
    from: Vector,
    at: Vector,
    /// Up and down instead of along the ground.
    up: bool,
    /// Where the mouse went down. It counts only once it has moved.
    down: Option<(f32, f32)>,
    /// What lies behind it there, for a second click.
    behind: Option<usize>,
}

pub struct Editor {
    pub game: Rc<Game>,
    /// The level as it is written: no rule has run.
    pub world: World,
    /// Counted as in the text.
    chosen: Option<usize>,
    shapes: Shapes,
    sizes: Vec<Vector>,
    files: Files,
    json: String,
    rules: String,
    level: usize,
    back: Vec<String>,
    forth: Vec<String>,
    drag: Option<Drag>,
    /// What is added next.
    kind: usize,
    eye: Vector,
    look: [f32; 2],
    far: f32,
    down: BTreeSet<String>,
    pointer: (f32, f32),
    size: (u32, u32),
    said: String,
    /// What is wrong in the file that somebody else wrote. Until it is repaired nothing changes here, as writing would undo their work.
    wrong: Option<String>,
    moment: u32,
}

impl Editor {
    pub fn new(json: &str, rules: &str, level: usize, files: Files) -> Result<Self, Vec<String>> {
        let game = Rc::new(Game::open(json, rules, &*files)?);
        let shapes = shapes(&game);
        let level = level.min(game.levels.len() - 1);
        let world = World::new(&game, &shapes, 1, level).map_err(|e| vec![e])?;
        let (mut eye, target) = camera(&game, &world, 0, None);
        let to = (target - eye).normalize_or(Vector::NEG_Z);
        let mut far = (target - eye).length();
        // Out of the head of the player.
        if game.look.view != View::Fixed && (game.aims || game.look.view == View::Eyes) {
            (eye, far) = (eye - to * 8.0 + Vector::Y * 3.0, 10.0);
        }
        Ok(Self {
            sizes: sizes(&game),
            shapes,
            world,
            chosen: None,
            files,
            json: json.to_string(),
            rules: rules.to_string(),
            level,
            back: Vec::new(),
            forth: Vec::new(),
            drag: None,
            kind: 0,
            eye,
            look: angles(to),
            far: far.clamp(5.0, 60.0),
            down: BTreeSet::new(),
            pointer: (0.0, 0.0),
            size: (1, 1),
            said: String::new(),
            wrong: None,
            moment: 0,
            game,
        })
    }

    /// game.json as it is now.
    pub fn json(&self) -> &str {
        &self.json
    }

    /// The same number as before means the same picture as before.
    pub fn moment(&self) -> u32 {
        self.moment
    }

    fn target(&self) -> Vector {
        self.eye + way(self.look) * Vector::Z * self.far
    }

    /// What the picture shows besides the level.
    pub fn view(&self) -> Edit {
        let first = match self.chosen.map(|i| self.thing(i)) {
            _ if self.wrong.is_some() => {
                format!("Nothing can change until this is repaired: {}", self.wrong.as_deref().unwrap_or_default())
            }
            _ if !self.said.is_empty() => self.said.clone(),
            Some(t) => {
                let [x, y, z] = t.at.map(number);
                format!(
                    "{} at {x}, {y}, {z}, turn {}",
                    self.game.kinds[t.kind].name,
                    number(self.turned(self.chosen.unwrap_or(0)))
                )
            }
            None => format!("Click something in level {}", self.game.levels[self.level].0),
        };
        let next = self.game.kinds.get(self.kind).map_or(String::new(), |k| format!("N adds: {}", k.name));
        let lines = [first, next].into_iter().chain(HELP.map(str::to_string)).collect();
        Edit { eye: self.eye, target: self.target(), chosen: self.chosen.map(|i| self.nth(i)), lines }
    }

    /// Takes another text, if the game can be played with it.
    fn take(&mut self, json: String) -> bool {
        self.moment += 1;
        self.drag = None;
        let made = Game::open(&json, &self.rules, &*self.files).and_then(|game| {
            let shapes = shapes(&game);
            // By name, as there may be another one before it now.
            let name = &self.game.levels[self.level].0;
            let level = game.levels.iter().position(|l| l.0 == *name).unwrap_or(game.first);
            let world = World::new(&game, &shapes, 1, level).map_err(|e| vec![e])?;
            Ok((game, shapes, world))
        });
        match made {
            Ok((game, shapes, world)) => {
                self.sizes = sizes(&game);
                // By name, as there may be others before it now.
                self.kind = self.game.kinds.get(self.kind).and_then(|k| game.kind(&k.name)).unwrap_or(0);
                (self.game, self.shapes, self.world, self.json) = (Rc::new(game), shapes, world, json);
                self.level = self.world.level;
                self.chosen = self.chosen.filter(|i| *i < self.written().len());
                self.said.clear();
                true
            }
            Err(e) => {
                self.said = e.first().cloned().unwrap_or_default();
                self.undrag();
                false
            }
        }
    }

    /// What was dragged goes back to where it was.
    fn undrag(&mut self) {
        self.moment += 1;
        if let Ok(world) = World::new(&self.game, &self.shapes, 1, self.level) {
            self.world = world;
        }
    }

    fn change(&mut self, json: String) -> bool {
        if self.wrong.is_some() {
            self.undrag();
            return false;
        }
        let before = self.json.clone();
        if json == before || !self.take(json) {
            return false;
        }
        self.back.push(before);
        if self.back.len() > MOST_BACK {
            self.back.remove(0);
        }
        self.forth.clear();
        true
    }

    /// Somebody else changed the files. Going back would undo that too, so there is no way back from here.
    /// False when there is a mistake in them.
    pub fn changed(&mut self, json: &str, rules: &str) -> bool {
        let before = std::mem::replace(&mut self.rules, rules.to_string());
        let same = json == self.json;
        if !same {
            // Another thing may have its number now.
            self.chosen = None;
        }
        let well = self.take(json.to_string());
        if !well {
            self.rules = before;
        } else if !same {
            self.back.clear();
            self.forth.clear();
        }
        self.wrong = (!well).then(|| std::mem::take(&mut self.said));
        well
    }

    /// Whether something here is not in the file yet.
    pub fn differs(&self, file: &str) -> bool {
        self.wrong.is_none() && self.json != file
    }

    /// Says something in the first line, until the next change.
    pub fn say(&mut self, what: String) {
        self.said = what;
        self.moment += 1;
    }

    fn parts(&self) -> (Span, Vec<Span>) {
        level(&self.json, &self.game.levels[self.level].0).unwrap_or((0..0, Vec::new()))
    }

    /// Where the things of this level stand in the text, apart from those that `scatter` puts somewhere.
    fn written(&self) -> Vec<Span> {
        let all = self.parts().1;
        single(&self.json, &all).into_iter().map(|i| all[i].clone()).collect()
    }

    /// A car adds so many things of its own behind itself.
    fn wheels(&self, kind: usize) -> usize {
        self.game.kinds[kind].wheels.as_ref().map_or(0, |w| w.places.len())
    }

    /// Where the world has a thing of the text: the wheels of cars stand between them.
    fn nth(&self, i: usize) -> usize {
        let before = &self.game.levels[self.level].1[..i];
        i + before.iter().map(|p| self.wheels(p.kind)).sum::<usize>()
    }

    /// As it is written: cloth in the world has no direction of its own.
    fn turned(&self, i: usize) -> f32 {
        self.game.levels[self.level].1[i].turn
    }

    fn thing(&self, i: usize) -> &Thing {
        &self.world.things[self.nth(i)]
    }

    fn select(&mut self, i: Option<usize>) {
        self.said.clear();
        // What stands in another file is not in this text.
        self.chosen = i.filter(|i| *i < self.written().len());
        if let Some(i) = i {
            self.kind = self.thing(i).kind;
            if self.chosen.is_none() {
                let name = &self.game.kinds[self.kind].name;
                self.said = format!("This {name} comes from another file that the level names, and can only be changed there");
            }
        }
        self.moment += 1;
    }

    /// The way from the eye through the pointer.
    fn ray(&self) -> Ray {
        Ray::new(self.eye, through(self.eye, self.target(), self.size, self.pointer))
    }

    /// What is under the pointer, and how far away. The nearest comes first.
    fn under(&self) -> Vec<(usize, f32)> {
        let ray = self.ray();
        let hit = |i: usize| {
            let t = self.thing(i);
            let half = self.sizes[t.kind].max(Vector::splat(0.15));
            match self.world.outside(&self.shapes, self.nth(i)) {
                Some((pose, shape)) => shape.cast_ray(&pose, &ray, REACH, true),
                // What nobody can touch still has a size.
                None => Aabb::from_half_extents(Vector::ZERO, half).cast_ray(&t.pose(), &ray, REACH, true),
            }
        };
        // Those of other files too, as they can hide others.
        let many = self.game.levels[self.level].1.iter().take_while(|p| !p.scattered).count();
        // What surrounds the eye, like a large trigger, is not meant.
        let mut all: Vec<(usize, f32)> = (0..many).filter_map(|i| Some((i, hit(i)?))).filter(|h| h.1 > 0.0).collect();
        all.sort_by(|a, b| a.1.total_cmp(&b.1));
        all
    }

    pub fn point(&mut self, at: (f32, f32), size: (u32, u32)) {
        (self.pointer, self.size) = (at, size);
        let up = self.down.contains("Shift");
        let Some(i) = self.chosen.filter(|_| self.drag.is_some()) else { return };
        let ray = self.ray();
        let now = Vector::from(self.thing(i).at);
        let Some(drag) = &mut self.drag else { return };
        if let Some(from) = drag.down {
            if (from.0 - at.0).hypot(from.1 - at.1) < STILL {
                return;
            }
            drag.down = None;
        }
        if drag.up != up {
            // The rest goes another way, from where it is now.
            *drag = Drag { from: drag.from + now - drag.at, at: now, up, down: None, behind: None };
        }
        // It stays on a plane through where it was taken: the ground, or one that faces the eye.
        let plane = if up { Vector::new(ray.dir.x, 0.0, ray.dir.z).normalize_or(Vector::Z) } else { Vector::Y };
        let part = (drag.from - ray.origin).dot(plane) / ray.dir.dot(plane);
        if !(0.0..REACH).contains(&part) {
            return;
        }
        let moved = ray.origin + ray.dir * part - drag.from;
        let moved = if up { Vector::Y * moved.y } else { moved.with_y(0.0) };
        let (start, by) = (drag.at, (moved / STEP).round() * STEP);
        let mut new = start + by;
        // What stands on hills goes up and down with them.
        if !up && self.on_hills(i) {
            let high = |p: Vector| self.world.height(&self.game, p.x, p.z);
            new.y += high(new).zip(high(start)).map_or(0.0, |(new, old)| new - old);
        }
        // The wheels of a car come along.
        let (n, by) = (self.nth(i), new - now);
        let many = self.wheels(self.world.things[n].kind);
        for i in n..=n + many {
            let t = &mut self.world.things[i];
            t.at = (Vector::from(t.at) + by).into();
        }
        self.moment += 1;
    }

    fn on_hills(&self, i: usize) -> bool {
        let at = self.written().get(i).and_then(|t| member(&self.json, t, "at"));
        at.is_some_and(|at| parts(&self.json, &at).len() == 2)
    }

    /// The left button of the mouse went down.
    pub fn press(&mut self) {
        let all = self.under();
        let here = all.iter().position(|h| Some(h.0) == self.chosen);
        let Some(&(i, far)) = all.get(here.unwrap_or(0)) else { return self.select(None) };
        let ray = self.ray();
        let next = here.and_then(|n| all.get(n + 1).or(all.first())).map(|h| h.0);
        self.select(Some(i));
        if self.chosen.is_none() {
            return;
        }
        let at = self.thing(i).at.into();
        // The whole ground would slip away under the mouse too easily. The arrow keys still move it.
        if self.game.kinds[self.thing(i).kind].land.is_some() {
            return;
        }
        let (from, up) = (ray.origin + ray.dir * far, self.down.contains("Shift"));
        self.drag = Some(Drag { from, at, up, down: Some(self.pointer), behind: next });
    }

    /// It went up again. True when the text has changed, here and in all that follows.
    pub fn release(&mut self) -> bool {
        let (Some(drag), Some(i)) = (self.drag.take(), self.chosen) else { return false };
        if drag.down.is_some() {
            // A second click without moving means what is behind.
            if drag.behind.is_some() {
                self.select(drag.behind);
            }
            return false;
        }
        let to = self.thing(i).at;
        self.place(i, to)
    }

    /// Writes where a thing is now, and only the numbers that are new.
    fn place(&mut self, i: usize, to: [f32; 3]) -> bool {
        let Some(at) = self.written().get(i).and_then(|t| member(&self.json, t, "at")) else { return false };
        let was = self.game.levels[self.level].1[i].at;
        let numbers: Vec<Span> = parts(&self.json, &at).into_iter().map(|p| p.2).collect();
        let higher = (to[1] - was[1]).abs() > 0.0005;
        let mut json = self.json.clone();
        if numbers.len() == 2 && higher && to[0] == was[0] && to[2] == was[2] {
            // It no longer stands on the hills.
            json = with(
                &json,
                &at,
                &format!("[{}, {}, {}]", json[numbers[0].clone()].to_owned(), number(to[1]), &json[numbers[1].clone()]),
            );
        } else {
            let which: &[usize] = if numbers.len() == 2 { &[0, 2] } else { &[0, 1, 2] };
            for (span, k) in numbers.iter().zip(which).rev().filter(|(_, k)| (to[**k] - was[**k]).abs() > 0.0005) {
                json = with(&json, span, &number(to[*k]));
            }
        }
        self.change(json)
    }

    /// The mouse moved by so many dots while its right button was down.
    pub fn turn(&mut self, x: f32, y: f32) {
        let [turn, tilt] = self.look;
        self.look = [(turn - x * 0.2).rem_euclid(360.0), (tilt - y * 0.2).clamp(-STEEPEST, STEEPEST)];
        self.moment += 1;
    }

    /// The wheel: nearer to what one looks at.
    pub fn wheel(&mut self, lines: f32) {
        self.eye += way(self.look) * Vector::Z * lines.clamp(-20.0, 20.0);
        self.moment += 1;
    }

    /// Lets time pass: the eye flies while its keys are down.
    pub fn fly(&mut self, seconds: f32) {
        let held = |plus: &str, minus: &str| f32::from(self.down.contains(plus)) - f32::from(self.down.contains(minus));
        let to = way(self.look) * Vector::new(held("A", "D"), 0.0, held("W", "S")) + Vector::Y * held("E", "Q");
        if to != Vector::ZERO {
            let fast = if self.down.contains("Shift") { 40.0 } else { 10.0 };
            self.eye += to * fast * seconds.min(0.1);
            self.moment += 1;
        }
    }

    pub fn let_go(&mut self) {
        self.down.clear();
    }

    /// A key, with the names of `controls`.
    pub fn key(&mut self, name: &str, down: bool) -> bool {
        if !down {
            self.down.remove(name);
            return false;
        }
        self.down.insert(name.to_string());
        if self.drag.is_some() {
            return false;
        }
        let shift = self.down.contains("Shift");
        let step = |x: f32, y: f32, z: f32| Vector::new(x, y, z) * STEP;
        match name {
            "Left" => self.nudge(step(-1.0, 0.0, 0.0)),
            "Right" => self.nudge(step(1.0, 0.0, 0.0)),
            "Up" if shift => self.nudge(step(0.0, 1.0, 0.0)),
            "Down" if shift => self.nudge(step(0.0, -1.0, 0.0)),
            "Up" => self.nudge(step(0.0, 0.0, -1.0)),
            "Down" => self.nudge(step(0.0, 0.0, 1.0)),
            "R" => self.rotate(if shift { -15.0 } else { 15.0 }),
            "C" => self.copy(),
            "X" | "Delete" | "Backspace" => self.delete(),
            "N" => self.add(),
            "Z" => self.again(shift),
            "Tab" => {
                let many = self.game.kinds.len().max(1);
                self.kind = (self.kind + if shift { many - 1 } else { 1 }) % many;
                self.moment += 1;
                false
            }
            _ => false,
        }
    }

    fn nudge(&mut self, by: Vector) -> bool {
        let Some(i) = self.chosen else { return false };
        let at = Vector::from(self.thing(i).at);
        self.place(i, (at + by).into())
    }

    fn rotate(&mut self, by: f32) -> bool {
        let Some(i) = self.chosen else { return false };
        let turn = (self.turned(i) + by).rem_euclid(360.0);
        let Some(thing) = self.written().get(i).cloned() else { return false };
        self.change(put(&self.json, &thing, "turn", &number(turn)))
    }

    /// Adds a text after the chosen thing, or at the end, and chooses what it makes.
    fn insert(&mut self, after: Option<usize>, new: &str) -> bool {
        let parts = self.parts();
        let all = single(&self.json, &parts.1);
        let after = after.map(|i| all[i]);
        let Some(n) = after.map(|a| a + 1).or(Some(parts.1.len())) else { return false };
        let json = insert(&self.json, &parts, after, new);
        let done = self.change(json);
        if done {
            let i = all.iter().filter(|a| **a < n).count();
            self.select(Some(i));
        }
        done
    }

    fn copy(&mut self) -> bool {
        let Some(i) = self.chosen else { return false };
        let Some(thing) = self.written().get(i).map(|t| self.json[t.clone()].to_string()) else { return false };
        let whole = 0..thing.len();
        // Beside the old one, seen from the front.
        let beside = self.thing(i).at[0] + (self.sizes[self.thing(i).kind].x * 2.0).clamp(0.5, 10.0);
        let first = member(&thing, &whole, "at").and_then(|at| parts(&thing, &at).into_iter().next());
        let Some((_, x, _)) = first else { return false };
        self.insert(Some(i), &with(&thing, &x, &number(beside)))
    }

    fn delete(&mut self) -> bool {
        let Some(i) = self.chosen.take() else { return false };
        let all = self.parts().1;
        let Some(&n) = single(&self.json, &all).get(i) else { return false };
        self.change(remove(&self.json, &all, n))
    }

    /// Puts a new thing where the pointer is, on top of what is there.
    fn add(&mut self) -> bool {
        let Some(kind) = self.game.kinds.get(self.kind) else { return false };
        let (ray, half) = (self.ray(), self.sizes[self.kind]);
        let hit = self.under().into_iter().next();
        let far = hit.map(|h| h.1).or_else(|| Some(-ray.origin.y / ray.dir.y).filter(|far| (0.0..200.0).contains(far)));
        let p = ray.origin + ray.dir * far.unwrap_or(self.far);
        let [x, z] = [p.x, p.z].map(|n| number((n / STEP).round() * STEP));
        let hills = hit.is_some_and(|(i, _)| self.game.kinds[self.thing(i).kind].land.is_some());
        // A character that touches the floor at the start would be stuck in it.
        let gap = if matches!(kind.body, Body::Character | Body::Dynamic | Body::Soft) { 0.02 } else { 0.0 };
        let at = if hills { format!("[{x}, {z}]") } else { format!("[{x}, {}, {z}]", number(p.y + half.y + gap)) };
        let new = format!("{{ \"kind\": {}, \"at\": {at} }}", serde_json::Value::from(kind.name.as_str()));
        self.insert(None, &new)
    }

    /// Goes back to the text before, or forward again.
    fn again(&mut self, forward: bool) -> bool {
        if self.wrong.is_some() {
            return false;
        }
        let from = if forward { &mut self.forth } else { &mut self.back };
        let Some(json) = from.pop() else { return false };
        let now = self.json.clone();
        if !self.take(json) {
            return false;
        }
        if forward { &mut self.back } else { &mut self.forth }.push(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_values_in_every_way_to_write_them() {
        let text = " {\"a\\\"}\" : [1,{\"b\":\"]\\\\\"} , -2.5e3 ],\r\n\t\"c\":{} ,\"d\": [ ], \"c\" : true}\n";
        let all = parts(text, &(1..text.len()));
        let seen: Vec<(&str, &str)> = all.iter().map(|p| (p.0.as_str(), &text[p.2.clone()])).collect();
        assert_eq!(seen, [("a\"}", "[1,{\"b\":\"]\\\\\"} , -2.5e3 ]"), ("c", "{}"), ("d", "[ ]"), ("c", "true")]);
        let list: Vec<&str> = parts(text, &all[0].2).into_iter().map(|p| &text[p.2]).collect();
        assert_eq!(list, ["1", "{\"b\":\"]\\\\\"}", "-2.5e3"]);
        assert!(parts(text, &all[1].2).is_empty() && parts(text, &all[2].2).is_empty());
        assert_eq!(&text[member(text, &(1..text.len()), "c").unwrap()], "true");
    }

    #[test]
    fn adds_and_removes_with_the_same_spaces() {
        let list = |text: &str| {
            let all = 0..text.len();
            (all.clone(), parts(text, &all).into_iter().map(|p| p.2).collect::<Vec<_>>())
        };
        for (text, more, less) in [
            ("[]", "[9]", ""),
            ("[1]", "[1, 9]", "[]"),
            ("[\n  1,\n  2\n]", "[\n  1,\n  2,\n  9\n]", "[\n  2\n]"),
            ("[ 1 , 2 ]", "[ 1 , 2,  9 ]", "[ 2 ]"),
        ] {
            assert_eq!(insert(text, &list(text), None, "9"), more);
            if !less.is_empty() {
                assert_eq!(remove(text, &list(text).1, 0), less);
                let long = insert(text, &list(text), None, "9");
                let all = list(&long).1;
                assert_eq!(remove(&long, &all, all.len() - 1), text);
            }
        }
        assert_eq!(put("{ \"a\": 1 }", &(0..10), "turn", "15"), "{ \"a\": 1, \"turn\": 15 }");
        assert_eq!([2.6, -0.00001, 1.0, 0.1 + 0.2, -3.1239].map(number), ["2.6", "0", "1", "0.3", "-3.124"]);
    }

    /// Every game of this repository, every thing in it: a change touches what it means to, and going back gives every byte.
    #[test]
    fn only_what_was_meant_changes_in_every_game() {
        let folders = std::fs::read_dir("games").unwrap().map(|f| f.unwrap().path()).filter(|p| p.join("game.json").exists());
        std::thread::scope(|s| {
            for folder in folders {
                s.spawn(move || {
                    let read = |f: &str| std::fs::read_to_string(folder.join(f)).unwrap();
                    let (json, rules, from) = (read("game.json"), read("game.rhai"), folder.clone());
                    let files: Files = Rc::new(move |f| std::fs::read(from.join(f)).map_err(|e| e.to_string()));
                    let levels = Game::open(&json, &rules, &*files).unwrap().levels.len();
                    for level in 0..levels {
                        let mut e = Editor::new(&json, &rules, level, files.clone()).unwrap();
                        let things = e.written().len();
                        for i in (0..things).step_by((things / 2).max(1)) {
                            let was = e.thing(i).clone();
                            let kind = |e: &Editor, i: usize| e.game.kinds[e.thing(i).kind].name.clone();
                            e.select(Some(i));
                            assert!(e.key("Right", true), "{folder:?} {i}: {}", e.said);
                            let now = e.thing(i).at;
                            assert!(
                                (now[0] - was.at[0] - 0.1).abs() < 0.001 && (now[2] - was.at[2]).abs() < 0.001,
                                "{folder:?} {i}: {:?} {now:?}",
                                was.at
                            );
                            // All before and after one number is the same.
                            let same = |a: &mut dyn Iterator<Item = (u8, u8)>| a.take_while(|(a, b)| a == b).count();
                            let first = same(&mut json.bytes().zip(e.json().bytes()));
                            let last = same(&mut json.bytes().rev().zip(e.json().bytes().rev()));
                            assert!(first + last + 12 >= json.len(), "{folder:?} {i}: more than a number changed");
                            assert!(e.key("R", true) && e.key("C", true), "{folder:?} {i}: {}", e.said);
                            assert_eq!((e.chosen, e.written().len()), (Some(i + 1), things + 1));
                            assert_eq!((kind(&e, i), e.thing(i + 1).turn), (kind(&e, i + 1), e.thing(i).turn));
                            assert!(e.key("X", true) && e.written().len() == things && e.chosen.is_none());
                            let end = e.json().to_string();
                            for _ in 0..4 {
                                assert!(e.key("Z", true));
                            }
                            assert_eq!(e.json(), json, "{folder:?} {i}");
                            e.key("Shift", true);
                            for _ in 0..4 {
                                assert!(e.key("Z", true));
                            }
                            e.key("Shift", false);
                            assert!(!e.key("Z", false) && e.json() == end);
                            (0..4).for_each(|_| assert!(e.key("Z", true)));
                            assert_eq!(e.json(), json);
                        }
                    }
                });
            }
        });
    }

    /// What grows on wide hills is in no text, so nothing can be done with it, and the rest works as always.
    #[test]
    fn a_forest_on_wide_hills_is_left_alone() {
        let json = std::fs::read_to_string("tests/wide/game.json").unwrap();
        let mut e = Editor::new(&json, "", 0, Rc::new(|_| Err("none".into()))).unwrap();
        let (things, all) = (e.written().len(), e.world.things.len());
        assert!(all > things + 10_000);
        for (x, y) in (0..24).flat_map(|x| (0..14).map(move |y| (x as f32 * 40.0 + 5.0, y as f32 * 40.0 + 5.0))) {
            e.point((x, y), SIZE);
            e.press();
            assert!(e.chosen.is_none_or(|i| i < things) && !e.release() && e.json() == json, "{x} {y}");
        }
        let car = (0..things).find(|i| e.game.kinds[e.thing(*i).kind].name == "car").unwrap();
        e.select(Some(car));
        assert!(e.key("Right", true) && e.json() != json);
        assert!(e.key("C", true) && e.written().len() == things + 1);
        assert!(e.key("X", true) && e.written().len() == things);
        (0..3).for_each(|_| assert!(e.key("Z", true)));
        assert_eq!(e.json(), json);
    }

    const SIZE: (u32, u32) = (960, 540);
    const GAME: &str = r##"{ "smolengine": 1, "name": "T", "look": { "camera": [0, 6, 10] }, "kinds": {
        "floor": { "shape": "box 20 1 20", "body": "fixed" }, "hat": { "shape": "box 1 1 1", "body": "none" }, "me": { "shape": "capsule .4 1.6", "body": "character" } },
        "levels": { "a": [{ "kind": "floor", "at": [0, -0.5, 0] }, { "kind": "hat", "at": [-3, 0.5, 0] }, { "kind": "me", "at": [0, 0.85, 0] }] } }"##;

    fn editor(json: &str) -> Editor {
        let mut e = Editor::new(json, "", 0, Rc::new(|_| Err("none".into()))).unwrap();
        e.point((0.0, 0.0), SIZE);
        e
    }

    /// Where a place is on the screen.
    fn pixel(e: &Editor, at: [f32; 3]) -> (f32, f32) {
        let to = Vector::from(at) - e.eye;
        let spot = |x: f32, y: f32| through(e.eye, e.target(), SIZE, (x, y));
        let (mut best, mut low) = ((0.0, 0.0), f32::MAX);
        for (x, y) in (0..96).flat_map(|x| (0..54).map(move |y| (x as f32 * 10.0 + 5.0, y as f32 * 10.0 + 5.0))) {
            let off = (spot(x, y) - to.normalize()).length();
            if off < low {
                (best, low) = ((x, y), off);
            }
        }
        best
    }

    #[test]
    fn the_mouse_moves_things_along_the_ground_and_up() {
        let mut e = editor(GAME);
        e.point(pixel(&e, [-3.0, 0.5, 0.5]), SIZE);
        e.press();
        assert_eq!(e.chosen, Some(1), "a thing without a body can be chosen too");
        // A hand that shakes moves nothing.
        e.point((e.pointer.0 + 2.0, e.pointer.1), SIZE);
        assert!(!e.release() && e.json() == GAME);

        e.press();
        e.point(pixel(&e, [2.0, 0.5, 2.5]), SIZE);
        assert!(e.release(), "{}", e.said);
        let [x, y, z] = e.thing(1).at;
        assert!((x - 2.0).abs() < 0.3 && y == 0.5 && (z - 2.0).abs() < 0.4, "{x} {y} {z}");
        assert!(((x * 10.0).round() - x * 10.0).abs() < 0.001, "in steps: {x}");

        e.key("Shift", true);
        e.press();
        e.point((e.pointer.0 + 40.0, e.pointer.1 - 100.0), SIZE);
        assert!(e.release());
        let now = e.thing(1).at;
        assert!(now[0] == x && now[2] == z && now[1] > 1.5, "only up: {now:?}");
        e.key("Shift", false);
        assert!(e.key("Z", true) && e.key("Z", true) && !e.key("Z", true));
        assert_eq!(e.json(), GAME);
    }

    #[test]
    fn new_things_stand_on_what_the_pointer_is_on() {
        let mut e = editor(GAME);
        e.point(pixel(&e, [4.0, 0.0, 2.0]), SIZE);
        e.kind = 1;
        assert!(e.key("N", true), "{}", e.said);
        let t = e.thing(3);
        assert!(e.chosen == Some(3) && t.kind == 1 && t.at[1] == 0.5 && (t.at[0] - 4.0).abs() < 0.2, "{:?}", t.at);
        assert!(e.json().contains(r#"[0, 0.85, 0] }, { "kind": "hat", "at": ["#), "{}", e.json());
        // Tab goes on to the next kind, and a second click finds what is behind.
        e.key("Tab", true);
        assert!(e.view().lines[1].contains("me"));
        for want in [0, 3, 0] {
            e.press();
            e.release();
            assert_eq!(e.chosen, Some(want));
        }
        e.point((1.0, 1.0), SIZE);
        e.press();
        assert_eq!(e.chosen, None, "the sky");
    }

    /// Those of other files can be seen, but nothing that is done to them reaches the text.
    #[test]
    fn what_stands_in_other_files_stays_as_it_is() {
        let kinds = r#""wheel": { "shape": "cylinder .3 .2", "body": "none" }, "car": { "shape": "box 1 .5 2", "body": "dynamic",
            "wheels": { "kind": "wheel", "at": [0.5, -0.2, 0.7] } }, "hat": {"#;
        let json = GAME
            .replace(r#""a": ["#, r#""a": [{ "file": "a.json", "at": [3, 0, 0] }, "#)
            .replace(r#""hat": {"#, kinds)
            .replace(r#"{ "kind": "hat""#, r#"{ "kind": "car", "at": [-6, 1, 0] }, { "kind": "hat""#);
        let file = br#"[{ "kind": "hat", "at": [0, 0.5, 0] }, { "kind": "car", "at": [4, 1, 3] }]"#.to_vec();
        let mut e = Editor::new(&json, "", 0, Rc::new(move |_| Ok(file.clone()))).unwrap();
        assert_eq!((e.written().len(), e.world.things.len()), (4, 6 + 8));
        e.point(pixel(&e, [3.0, 0.5, 0.5]), SIZE);
        e.press();
        assert!(e.chosen.is_none() && e.view().lines[0].starts_with("This hat comes from another file"), "{:?}", e.view().lines);
        e.point(pixel(&e, [0.0, 0.5, 3.0]), SIZE);
        assert!(!e.release());
        for key in ["Right", "R", "C", "X"] {
            assert!(!e.key(key, true) && e.json() == json, "{key}");
        }
        // Each of its own is still the one that is meant.
        for (i, new) in ["[0.1, -0.5, 0]", "[-5.9, 1, 0]", "[-2.9, 0.5, 0]", "[0.1, 0.85, 0]"].into_iter().enumerate() {
            e.select(Some(i));
            assert!(e.key("Right", true) && e.json().contains(new), "{i}: {}", e.json());
            assert!(e.key("Z", true) && e.json() == json);
        }
        e.point(pixel(&e, [3.0, 1.0, 0.0]), SIZE);
        e.kind = e.game.kind("hat").unwrap();
        assert!(e.key("N", true) && e.chosen == Some(4) && (e.thing(4).at[1] - 1.5).abs() < 0.3, "on top: {:?}", e.thing(4).at);
        assert!(e.key("X", true) && e.json() == json);
    }

    #[test]
    fn hills_carry_things_and_mistakes_change_nothing() {
        let hills = GAME
            .replace("box 20 1 20", "hills 40 6 40 3")
            .replace("[-3, 0.5, 0]", "[-3, 0]")
            .replace(r#"{ "kind": "me""#, r#"{ "kind": "hat", "scatter": 5 }, { "kind": "me""#);
        let mut e = editor(&hills);
        assert_eq!((e.world.things.len(), e.written().len()), (8, 3));
        e.point(pixel(&e, [5.0, 0.0, 3.0]), SIZE);
        e.press();
        e.point(pixel(&e, [0.0, 0.0, 3.0]), SIZE);
        assert!(e.chosen == Some(0) && !e.release() && e.json() == hills, "the ground stays");
        e.select(Some(1));
        let low = |e: &Editor| {
            let [x, y, z] = e.thing(1).at;
            y - e.world.height(&e.game, x, z).unwrap()
        };
        let before = low(&e);
        for _ in 0..8 {
            assert!(e.key("Right", true));
        }
        assert!(e.json().contains("\"at\": [-2.2, 0]") && (low(&e) - before).abs() < 0.6);
        // Up means that it leaves the ground.
        e.key("Shift", true);
        assert!(e.key("Up", true));
        e.key("Shift", false);
        assert_eq!(parts(e.json(), &member(e.json(), &e.written()[1], "at").unwrap()).len(), 3);
        // The third single thing is the fourth in the list.
        e.select(Some(2));
        assert!(e.key("X", true) && e.json().contains("scatter") && !e.json().contains("\"kind\": \"me\""));

        let mut e = editor(&hills);
        e.select(Some(0));
        // Without hills nothing can stand on them.
        assert!(!e.key("X", true) && e.json() == hills);
        assert!(e.view().lines[0].contains("hills"), "{}", e.view().lines[0]);
        // Another program wrote the file: that counts, and there is no way back.
        assert!(e.key("N", true) || !e.said.is_empty());
        e.changed(GAME, "");
        assert!(e.json() == GAME && !e.key("Z", true) && e.json() == GAME);
        // With a mistake in it nothing here may change, or writing would undo what the other one did.
        assert!(e.key("N", true) && !e.changed("{", ""));
        for key in ["N", "Z"] {
            assert!(!e.key(key, true) && e.view().lines[0].starts_with("Nothing can change"), "{:?}", e.view().lines);
        }
        assert!(e.changed(GAME, "") && e.key("N", true));
    }

    /// Another program puts things, levels and kinds before those that are here, and cloth is turned as it is written.
    #[test]
    fn what_was_meant_is_found_by_name() {
        let json = r#"{ "smolengine": 1, "name": "T", "first": "a", "kinds": { "flag": { "shape": "cloth 2 2", "body": "soft" } },
            "levels": { "a": [{ "kind": "flag", "at": [0, 2, 0], "turn": 45 }], "c": [{ "kind": "flag", "at": [1, 2, 0] }] } }"#;
        let mut e = Editor::new(json, "", 0, Rc::new(|_| Err(String::new()))).unwrap();
        e.select(Some(0));
        for turn in [60, 75, 90] {
            assert!(e.key("R", true) && e.json().contains(&format!("\"turn\": {turn} ")), "{}", e.json());
            assert!(e.view().lines[0].ends_with(&format!("turn {turn}")), "{:?}", e.view().lines);
        }
        // The same text, or other rules, change nothing here.
        let now = e.json().to_string();
        assert!(e.changed(&now, "fn flag_tick(g, me) {}") && e.chosen == Some(0) && e.key("Z", true));
        let mut e = Editor::new(json, "", 1, Rc::new(|_| Err(String::new()))).unwrap();
        e.select(Some(0));
        let more = json.replace(r#""c": ["#, r#""b": [], "c": [{ "kind": "flag", "at": [9, 2, 0] }, "#);
        assert!(e.changed(&more, "") && !e.key("X", true) && e.json() == more);
        assert_eq!(e.view().lines[0], "Click something in level c");
    }

    #[test]
    fn the_eye_flies_and_turns() {
        let mut e = editor(GAME);
        let (from, was) = (e.eye, e.moment());
        e.fly(0.1);
        assert_eq!(e.moment(), was, "nothing is drawn again while nothing happens");
        e.key("W", true);
        e.fly(0.1);
        assert!((e.eye - from).length() > 0.9 && e.eye.z < from.z);
        e.key("W", false);
        e.key("D", true);
        let from = e.eye;
        e.fly(0.1);
        assert!(e.eye.x > from.x + 0.9, "D goes to the right");
        let x = e.target().x - e.eye.x;
        e.turn(50.0, 0.0);
        assert!(e.target().x - e.eye.x > x, "the mouse to the right looks to the right");
        e.wheel(2.0);
        e.let_go();
        assert!(e.down.is_empty());
    }
}
