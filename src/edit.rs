//! Changing a level with the mouse. It knows nothing about windows. Each change replaces a few characters of game.json,
//! so that the rest stays as somebody wrote it, and whoever edits the same file sees only what was meant.

use crate::aim::{STEEPEST, angles, way};
use crate::land::MOST_IN_STROKE;
use crate::live::Files;
use crate::picture::{Edit, camera, sizes, through};
use crate::sim::{Shapes, Thing, World, shapes};
use crate::world::{Body, Game, View};
use rapier3d::parry::bounding_volume::Aabb;
use rapier3d::parry::query::{Ray, RayCast};
use rapier3d::prelude::Vector;
use std::collections::{BTreeMap, BTreeSet};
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

const HELP: [&str; 4] = [
    "Drag: move   Shift and drag: up, down   R: turn",
    "Enter: a value, like color #ff8800   Control and click: one more",
    "C: copy   X: delete   N: add   Tab: add what   Z: back",
    "Right button: look   W A S D Q E: fly   B: brush   F2: play",
];

/// What a brush can do, by its key.
const BRUSH: [&str; 6] = ["raise", "lower", "flatten", "smooth", "plant", "clear"];

const BRUSH_HELP: [&str; 3] = [
    "Drag: paint   1 raise  2 lower  3 flatten  4 smooth  5 plant  6 clear",
    "[ and ]: how wide   - and =: how much   Tab: plant what   Z: back",
    "Right button: look   W A S D Q E: fly   B: no brush   F2: play",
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

/// For what a brush does nobody needs more.
fn tenth(n: f32) -> String {
    number((n * 10.0).round() / 10.0)
}

fn with(text: &str, span: &Span, new: &str) -> String {
    format!("{}{new}{}", &text[..span.start], &text[span.end..])
}

/// Gives a thing another value, or one that it did not have.
fn put(text: &str, thing: &Span, name: &str, value: &str) -> String {
    if let Some(old) = member(text, thing, name) {
        return with(text, &old, value);
    }
    let (to, comma) = parts(text, thing).last().map_or((thing.start + 1, ""), |p| (p.1.end, ", "));
    with(text, &(to..to), &format!("{comma}\"{name}\": {value}"))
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

/// A brush for the ground of hills, and for what grows there.
struct Brush {
    on: bool,
    /// A place in `BRUSH`.
    does: usize,
    wide: f32,
    /// How much higher or lower one stroke makes the ground.
    much: f32,
    /// What is being painted: places seen from the middle of the hills, which hills these are, and how high the ground was at
    /// the first.
    stroke: Vec<[f32; 2]>,
    hills: u32,
    high: f32,
}

/// A way back: game.json as it was, and for strokes their file, what has to be in it now, and what was in it.
struct Before {
    json: String,
    file: Option<(String, String, String)>,
}

pub struct Editor {
    pub game: Rc<Game>,
    /// The level as it is written: no rule has run.
    pub world: World,
    /// Counted as in the text.
    chosen: Option<usize>,
    /// What is chosen besides it.
    more: Vec<usize>,
    /// What somebody is typing: a name and its new value.
    pub typed: Option<String>,
    shapes: Shapes,
    sizes: Vec<Vector>,
    files: Files,
    json: String,
    rules: String,
    level: usize,
    back: Vec<Before>,
    forth: Vec<Before>,
    /// Files with strokes as they are now, until somebody writes them.
    unwritten: BTreeMap<String, String>,
    brush: Brush,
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
        let world = World::whole(&game, &shapes, level).map_err(|e| vec![e])?;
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
            more: Vec::new(),
            typed: None,
            files,
            json: json.to_string(),
            rules: rules.to_string(),
            level,
            back: Vec::new(),
            forth: Vec::new(),
            unwritten: BTreeMap::new(),
            brush: Brush { on: false, does: 0, wide: 30.0, much: 2.0, stroke: Vec::new(), hills: 0, high: 0.0 },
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
                let more = if self.more.is_empty() { String::new() } else { format!("{} and ", self.more.len()) };
                format!(
                    "{more}{} at {x}, {y}, {z}, turn {}",
                    self.game.kinds[t.kind].name,
                    number(self.turned(self.chosen.unwrap_or(0)))
                )
            }
            None => format!("Click something in level {}", self.game.levels[self.level].0),
        };
        let kind = self.game.kinds.get(self.kind).map_or("", |k| &k.name);
        if self.brush.on {
            let b = &self.brush;
            let what = match b.does {
                0 | 1 => format!(" by {}", number(b.much)),
                4 | 5 => format!(" {kind}"),
                _ => String::new(),
            };
            let now = format!("Brush: {}{what}, {} wide", BRUSH[b.does], number(b.wide));
            let first = if self.wrong.is_some() || !self.said.is_empty() { first } else { now };
            let lines = std::iter::once(first).chain(BRUSH_HELP.map(str::to_string)).collect();
            return Edit { eye: self.eye, target: self.target(), chosen: Vec::new(), dots: self.dots(), lines };
        }
        let next = if kind.is_empty() { String::new() } else { format!("N adds: {kind}") };
        let lines = match &self.typed {
            Some(typed) => {
                vec![first, self.names(), "kind glow 0.5 changes all of its kind   Escape: not".into(), format!("> {typed}_")]
            }
            None => [first, next].into_iter().chain(HELP.map(str::to_string)).collect(),
        };
        let chosen = self.every().into_iter().map(|i| self.nth(i)).collect();
        Edit { eye: self.eye, target: self.target(), chosen, dots: Vec::new(), lines }
    }

    /// Takes another text, if the game can be played with it.
    fn take(&mut self, json: String) -> bool {
        self.moment += 1;
        self.drag = None;
        let load = |path: &str| self.unwritten.get(path).map_or_else(|| (self.files)(path), |text| Ok(text.clone().into_bytes()));
        let made = Game::open(&json, &self.rules, &load).and_then(|game| {
            let shapes = shapes(&game);
            // By name, as there may be another one before it now.
            let name = &self.game.levels[self.level].0;
            let level = game.levels.iter().position(|l| l.0 == *name).unwrap_or(game.first);
            let world = World::whole(&game, &shapes, level).map_err(|e| vec![e])?;
            Ok((game, shapes, world))
        });
        match made {
            Ok((game, shapes, world)) => {
                self.sizes = sizes(&game);
                // By name, as there may be others before it now.
                self.kind = self.game.kinds.get(self.kind).and_then(|k| game.kind(&k.name)).unwrap_or(0);
                (self.game, self.shapes, self.world, self.json) = (Rc::new(game), shapes, world, json);
                self.level = self.world.level;
                let many = self.written().len();
                self.chosen = self.chosen.filter(|i| *i < many);
                self.more.retain(|i| *i < many);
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
        if let Ok(world) = World::whole(&self.game, &self.shapes, self.level) {
            self.world = world;
        }
    }

    fn change(&mut self, json: String) -> bool {
        json != self.json && self.change_both(json, None)
    }

    /// Another game.json, and perhaps another text in a file with strokes.
    fn change_both(&mut self, json: String, file: Option<(String, String)>) -> bool {
        if self.wrong.is_some() {
            self.undrag();
            return false;
        }
        let before = self.json.clone();
        let Some(file) = self.take_both(json, file) else { return false };
        self.back.push(Before { json: before, file });
        if self.back.len() > MOST_BACK {
            self.back.remove(0);
        }
        self.forth.clear();
        true
    }

    /// Gives the way back from these texts, if the game can be played with them.
    #[allow(clippy::type_complexity)]
    fn take_both(&mut self, json: String, file: Option<(String, String)>) -> Option<Option<(String, String, String)>> {
        let way = file.map(|(path, new)| {
            let old = self.text(&path).unwrap_or_else(|| "[]\n".to_string());
            let known = self.unwritten.insert(path.clone(), new.clone());
            ((path, new, old), known)
        });
        let well = self.take(json);
        match way {
            Some(((path, ..), known)) if !well => {
                // As it was before.
                self.unwritten.remove(&path);
                self.unwritten.extend(known.map(|known| (path, known)));
                None
            }
            way => well.then_some(way.map(|w| w.0)),
        }
    }

    /// What is in a file now.
    fn text(&self, path: &str) -> Option<String> {
        let disk = || (self.files)(path).ok().and_then(|b| String::from_utf8(b).ok());
        self.unwritten.get(path).cloned().or_else(disk)
    }

    /// Whether the brush is in use. Then each change can be one of the ground.
    pub fn brushing(&self) -> bool {
        self.brush.on
    }

    /// Files with strokes that are not written yet.
    pub fn unwritten(&self) -> &BTreeMap<String, String> {
        &self.unwritten
    }

    /// Somebody wrote them.
    pub fn written_all(&mut self) {
        self.unwritten.clear();
    }

    /// Somebody else changed the files. Going back would undo that too, so there is no way back from here.
    /// False when there is a mistake in them.
    pub fn changed(&mut self, json: &str, rules: &str) -> bool {
        let before = std::mem::replace(&mut self.rules, rules.to_string());
        let same = json == self.json;
        if !same {
            // Another thing may have its number now.
            (self.chosen, self.typed) = (None, None);
            self.more.clear();
            self.unwritten.clear();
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
        self.wrong.is_none() && (self.json != file || !self.unwritten.is_empty())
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

    /// All that is chosen, in the order of the text.
    fn every(&self) -> Vec<usize> {
        let all: BTreeSet<usize> =
            self.chosen.into_iter().chain(self.chosen.and(Some(&self.more)).into_iter().flatten().copied()).collect();
        all.into_iter().collect()
    }

    /// Changes the text of all that is chosen, from the last to the first, so that those before stay where they are in it.
    fn each(&mut self, edit: impl Fn(&Self, &str, usize, &Span) -> Option<String>) -> bool {
        let (all, mut json) = (self.written(), self.json.clone());
        for i in self.every().into_iter().rev() {
            json = all.get(i).and_then(|t| edit(self, &json, i, t)).unwrap_or(json);
        }
        self.change(json)
    }

    fn select(&mut self, i: Option<usize>) {
        self.said.clear();
        self.more.clear();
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
        crate::sort::sort_by(&mut all, |a, b| a.1.total_cmp(&b.1));
        all
    }

    pub fn point(&mut self, at: (f32, f32), size: (u32, u32)) {
        (self.pointer, self.size) = (at, size);
        if self.brush.on {
            self.moment += 1;
            return self.stroke();
        }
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
        // All that is chosen comes along, and the wheels of cars.
        let by = new - now;
        for n in self.every() {
            let n = self.nth(n);
            let many = self.wheels(self.world.things[n].kind);
            for i in n..=n + many {
                let t = &mut self.world.things[i];
                t.at = (Vector::from(t.at) + by).into();
            }
        }
        self.moment += 1;
    }

    fn on_hills(&self, i: usize) -> bool {
        let at = self.written().get(i).and_then(|t| member(&self.json, t, "at"));
        at.is_some_and(|at| parts(&self.json, &at).len() == 2)
    }

    /// The left button of the mouse went down.
    pub fn press(&mut self) {
        if self.brush.on {
            self.said.clear();
            let Some((hills, [x, high, z])) = self.ground().map(|(t, at)| (t.id, at)) else {
                return self.say("The brush is for hills, and there are none here".into());
            };
            (self.brush.stroke, self.brush.hills, self.brush.high) = (vec![[x, z]], hills, high);
            self.moment += 1;
            return;
        }
        let all = self.under();
        let here = all.iter().position(|h| Some(h.0) == self.chosen);
        let Some(&(i, far)) = all.get(here.unwrap_or(0)) else { return self.select(None) };
        let ray = self.ray();
        let next = here.and_then(|n| all.get(n + 1).or(all.first())).map(|h| h.0);
        let (mut more, one) = (self.every(), self.down.contains("Control"));
        let known = more.contains(&i);
        self.select(Some(i));
        if one || known {
            // One more, or one less. Without the key, all of them are taken.
            more.retain(|m| *m != i);
            if one && known {
                self.chosen = more.pop();
            }
            self.more = more;
        }
        if one {
            return;
        }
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
        if !self.brush.stroke.is_empty() {
            return self.paint();
        }
        let Some(drag) = self.drag.take() else { return false };
        if drag.down.is_some() {
            // A second click without moving means what is behind.
            if drag.behind.is_some() {
                self.select(drag.behind);
            }
            return false;
        }
        self.each(|e, json, i, t| e.placed(json, i, t, e.thing(i).at))
    }

    /// The text when a thing is there, with only the numbers changed that are new.
    fn placed(&self, json: &str, i: usize, thing: &Span, to: [f32; 3]) -> Option<String> {
        let at = member(json, thing, "at")?;
        let was = self.game.levels[self.level].1[i].at;
        let numbers: Vec<Span> = parts(json, &at).into_iter().map(|p| p.2).collect();
        let higher = (to[1] - was[1]).abs() > 0.0005;
        let mut json = json.to_string();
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
        Some(json)
    }

    /// What can get another value: fields, and some of what every thing has.
    fn names(&self) -> String {
        let fields = self.chosen.map(|i| &self.game.kinds[self.thing(i).kind].fields).into_iter().flatten();
        fields.fold("color, size, turn".to_string(), |all, f| format!("{all}, {}", f.0))
    }

    /// Letters that somebody types.
    pub fn write(&mut self, text: &str) {
        let Some(typed) = &mut self.typed else { return };
        typed.extend(text.chars().filter(|c| crate::text::can_show(*c)).take(200_usize.saturating_sub(typed.len())));
        self.moment += 1;
    }

    /// `color #ff8800` for all that is chosen, and `kind color #ff8800` for all of their kinds.
    fn set(&mut self, line: &str) -> bool {
        let (line, whole) = line.trim().strip_prefix("kind ").map_or((line.trim(), false), |l| (l.trim(), true));
        let (name, value) = line.split_once(' ').unwrap_or((line, ""));
        if value.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.' && whole) {
            self.say("Type a name and a value, like color #ff8800".into());
            return false;
        }
        // Words and colors need no quotes.
        let value = match serde_json::from_str::<serde_json::Value>(value) {
            Ok(_) => value.trim().to_string(),
            Err(_) => serde_json::Value::from(value.trim()).to_string(),
        };
        if !whole {
            return self.each(|_, json, _, thing| Some(put(json, thing, name, &value)));
        }
        let mut json = self.json.clone();
        for kind in self.every().into_iter().map(|i| self.thing(i).kind).collect::<BTreeSet<_>>() {
            let kind = &self.game.kinds[kind];
            let root = blank(&json, 0)..json.len();
            let all = member(&json, &root, "kinds").and_then(|all| member(&json, &all, &kind.name));
            let field = kind.fields.iter().any(|f| f.0 == name);
            // `emits.many` is a value of `emits`, and `parts.0.color` one of the first part.
            let mut path: Vec<&str> = name.split('.').collect();
            let last = path.pop().unwrap_or_default();
            let inside = |at: Span, step: &&str| match step.parse::<usize>() {
                Ok(n) => parts(&json, &at).into_iter().nth(n).map(|p| p.2),
                Err(_) => member(&json, &at, step),
            };
            let to = all.and_then(|k| if field { member(&json, &k, "fields") } else { path.iter().try_fold(k, inside) });
            let Some(to) = to.filter(|to| json[to.clone()].starts_with('{')) else {
                let (name, kind) = (path.join("."), &kind.name);
                self.say(format!("{name} of {kind} is not {{ ... }}, so it has no {last}"));
                return false;
            };
            json = put(&json, &to, last, &value);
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
        if let Some(mut line) = self.typed.take() {
            self.moment += 1;
            match name {
                "Enter" => return self.set(&line),
                "Escape" => return false,
                "Backspace" => {
                    line.pop();
                }
                _ => {}
            }
            self.typed = Some(line);
            return false;
        }
        self.down.insert(name.to_string());
        if self.drag.is_some() || !self.brush.stroke.is_empty() {
            return false;
        }
        if let Some(done) = self.brush.on.then(|| self.brush_key(name)).flatten() {
            return done;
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
            "B" => {
                self.brush.on = true;
                self.select(None);
                false
            }
            "Enter" if self.chosen.is_some() => {
                // Nobody hears these keys go up while somebody types.
                self.down.clear();
                self.typed = Some(String::new());
                self.say(String::new());
                false
            }
            "Z" => self.again(shift),
            "Tab" => {
                let many = self.game.kinds.iter().filter(|k| k.of.is_none()).count().max(1);
                self.kind = (self.kind + if shift { many - 1 } else { 1 }) % many;
                self.moment += 1;
                false
            }
            _ => false,
        }
    }

    /// The hills under the pointer, and where it is on them, seen from their middle.
    fn ground(&self) -> Option<(&Thing, [f32; 3])> {
        let ray = self.ray();
        let hit = |t: &'_ Thing| {
            let (land, pose) = (self.game.kinds[t.kind].land.as_ref()?, t.pose());
            let (from, way) = (pose.inverse_transform_point(ray.origin), pose.inverse_transform_vector(ray.dir * REACH));
            let p = from + way * land.cast(from, way)?;
            Some([p.x, land.at(p.x, p.z)?, p.z])
        };
        // A stroke stays on the hills where it began.
        let meant = |t: &&Thing| t.alive && (self.brush.stroke.is_empty() || t.id == self.brush.hills);
        self.world.things.iter().filter(meant).find_map(|t| Some((t, hit(t)?)))
    }

    /// The pointer moved while the brush is down.
    fn stroke(&mut self) {
        let Some(last) = self.brush.stroke.last().copied() else { return };
        let Some((_, [x, _, z])) = self.ground() else { return };
        // ponytail: a very long stroke gets coarser instead of becoming two.
        let many = self.brush.stroke.len();
        let apart = (self.brush.wide / 6.0).max(1.0) * (1 + many / 100) as f32;
        if many < MOST_IN_STROKE && (x - last[0]).hypot(z - last[1]) >= apart {
            self.brush.stroke.push([x, z]);
        }
    }

    /// Where the brush is, and what it has painted.
    fn dots(&self) -> Vec<Vector> {
        let Some((t, [x, _, z])) = self.ground() else { return Vec::new() };
        let around = (0..40).map(|i| (i as f32 * std::f32::consts::TAU / 40.0).sin_cos());
        let half = self.brush.wide / 2.0;
        let ring = around.map(|(s, c)| [x + s * half, z + c * half]);
        let on = |[x, z]: [f32; 2]| {
            let high = self.game.kinds[t.kind].land.as_ref()?.at(x, z)?;
            Some(t.pose().transform_point(Vector::new(x, high, z)))
        };
        ring.chain(self.brush.stroke.iter().copied()).filter_map(on).collect()
    }

    /// Writes down what was painted: one more line in a file, or in the list that game.json has.
    fn paint(&mut self) -> bool {
        let (does, much) = (self.brush.does, self.brush.much);
        let stroke = std::mem::take(&mut self.brush.stroke);
        let places: Vec<String> = stroke.iter().map(|[x, z]| format!("[{}, {}]", tenth(*x), tenth(*z))).collect();
        let what = match does {
            0 => format!(", \"by\": {}", number(much)),
            1 => format!(", \"by\": {}", number(-much)),
            2 => format!(", \"to\": {}", tenth(self.brush.high)),
            3 => ", \"smooth\": 1".to_string(),
            4 => String::new(),
            _ => ", \"much\": 0".to_string(),
        };
        let new = format!("{{ \"through\": [{}], \"wide\": {}{what} }}", places.join(", "), number(self.brush.wide));
        let Some(t) = self.world.find(self.brush.hills).map(|i| &self.world.things[i]) else { return false };
        let (json, level) = (&self.json, &self.game.levels[self.level].0);
        // Of the kind of these hills, or of what grows on them.
        let (hills, plant) = (&self.game.kinds[t.kind].name, &self.game.kinds[self.kind].name);
        let (owner, key, name) = if does < 4 {
            let all = member(json, &(blank(json, 0)..json.len()), "kinds");
            (all.and_then(|all| member(json, &all, hills)), "shaped", format!("{hills}-shape"))
        } else {
            let grows = |t: &Span| {
                let kind = member(json, t, "kind").and_then(|k| serde_json::from_str::<String>(&json[k]).ok());
                member(json, t, "scatter").is_some() && kind.as_ref() == Some(plant)
            };
            (self.parts().1.into_iter().find(grows), "where", format!("{level}-{plant}"))
        };
        let Some(owner) = owner else {
            let says = format!(
                "No {plant} is scattered here. Add {{ \"kind\": \"{plant}\", \"scatter\": 500 }} to {level}, or choose with Tab"
            );
            self.say(says);
            return false;
        };
        let add = |text: &str, list: &Span| {
            let all = parts(text, list).into_iter().map(|p| p.2).collect::<Vec<_>>();
            if all.is_empty() {
                with(text, list, &format!("[\n{new}\n]"))
            } else {
                insert(text, &(list.clone(), all), None, &new)
            }
        };
        let (json, file) = match member(json, &owner, key) {
            Some(list) if json[list.clone()].starts_with('[') => (add(json, &list), None),
            Some(path) => {
                let path: String = serde_json::from_str(&json[path]).unwrap_or_default();
                let Some(text) = self.text(&path).filter(|_| path.ends_with(".json")) else {
                    self.say(format!("{path} is a picture, and the brush needs a list: \"{key}\": \"levels/{name}.json\""));
                    return false;
                };
                (json.clone(), Some((path, add(&text, &(blank(&text, 0)..text.trim_end().len())))))
            }
            None => {
                let name: String = name.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
                // One that is not there yet, or that is empty since somebody went back.
                let free = |path: &String| self.text(path).is_none_or(|t| t.trim() == "[]");
                let mut paths =
                    (1..).map(|n| format!("levels/{name}{}.json", if n == 1 { String::new() } else { n.to_string() }));
                let path = paths.find(free).unwrap_or_default();
                let value = serde_json::Value::from(path.as_str()).to_string();
                (put(json, &owner, key, &value), Some((path, format!("[\n{new}\n]\n"))))
            }
        };
        self.change_both(json, file)
    }

    /// A key while the brush is in use. None: it means the same as without.
    fn brush_key(&mut self, name: &str) -> Option<bool> {
        let b = &mut self.brush;
        match name {
            "B" | "Escape" => b.on = false,
            "1" | "2" | "3" | "4" | "5" | "6" => b.does = name.parse::<usize>().unwrap_or(1) - 1,
            "BracketLeft" => b.wide = (b.wide / 1.25).max(4.0).round(),
            "BracketRight" => b.wide = (b.wide * 1.25).min(1000.0).ceil(),
            "Minus" => b.much = (b.much / 2.0).max(0.125),
            "Equal" => b.much = (b.much * 2.0).min(256.0),
            "Z" | "Tab" => return None,
            _ => return Some(false),
        }
        self.said.clear();
        self.moment += 1;
        Some(false)
    }

    fn nudge(&mut self, by: Vector) -> bool {
        self.each(|e, json, i, t| e.placed(json, i, t, (Vector::from(e.thing(i).at) + by).into()))
    }

    fn rotate(&mut self, by: f32) -> bool {
        self.each(|e, json, i, t| Some(put(json, t, "turn", &number((e.turned(i) + by).rem_euclid(360.0)))))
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
        let (every, mut json) = (self.every(), self.json.clone());
        for i in every.iter().rev() {
            let Some(all) = level(&json, &self.game.levels[self.level].0) else { return false };
            let Some(&n) = single(&json, &all.1).get(*i) else { return false };
            let thing = json[all.1[n].clone()].to_string();
            // Beside the old one, seen from the front.
            let beside = self.thing(*i).at[0] + (self.sizes[self.thing(*i).kind].x * 2.0).clamp(0.5, 10.0);
            let first = member(&thing, &(0..thing.len()), "at").and_then(|at| parts(&thing, &at).into_iter().next());
            let Some((_, x, _)) = first else { return false };
            json = insert(&json, &all, Some(n), &with(&thing, &x, &number(beside)));
        }
        if !self.change(json) {
            return false;
        }
        // Each new one stands after its old one.
        let mut new = every.iter().enumerate().map(|(k, i)| k + i + 1);
        self.select(new.next());
        self.more = new.collect();
        true
    }

    fn delete(&mut self) -> bool {
        let mut json = self.json.clone();
        for i in self.every().into_iter().rev() {
            let Some((_, all)) = level(&json, &self.game.levels[self.level].0) else { return false };
            let Some(&n) = single(&json, &all).get(i) else { return false };
            json = remove(&json, &all, n);
        }
        self.select(None);
        self.change(json)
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
        let Some(Before { json, file }) = from.pop() else { return false };
        if let Some((path, ..)) = file.as_ref().filter(|(path, now, _)| self.text(path).as_ref() != Some(now)) {
            // Going back would undo that too.
            let says = format!("Another program changed {path}, so there is no way back from here");
            self.back.clear();
            self.forth.clear();
            self.say(says);
            return false;
        }
        let now = self.json.clone();
        let Some(file) = self.take_both(json, file.map(|(path, _, old)| (path, old))) else { return false };
        if forward { &mut self.back } else { &mut self.forth }.push(Before { json: now, file });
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

    /// Values for one thing, for several, and for a kind, each with one step back.
    #[test]
    fn typed_values_change_only_what_was_meant() {
        let game = GAME.replace(r#""body": "none" }"#, r#""body": "none", "fields": { "n": 1, "say": "a" } }"#);
        let game = game.replace(r#"{ "kind": "me""#, r#"{ "kind": "hat", "at": [3, 0.5, 0], "size": 2 }, { "kind": "me""#);
        let mut e = editor(&game);
        let kind = e.game.kind("hat").unwrap();
        let set = |e: &mut Editor, line: &str| {
            e.key("Enter", true);
            // Letters are no commands now.
            for c in line.chars() {
                e.key(&c.to_uppercase().to_string(), true);
                e.write(&c.to_string());
            }
            e.write("\r#");
            e.key("Backspace", true);
            e.key("Enter", true)
        };
        assert!(!set(&mut e, "size 3") && e.json() == game, "nothing is chosen");
        e.select(Some(1));
        let (one, other) = (r#"[-3, 0.5, 0]"#, r#"[3, 0.5, 0], "size": 2"#);
        for (line, new) in [
            ("color #ff8800", game.replace(one, &format!(r##"{one}, "color": "#ff8800""##))),
            ("n 7", game.replace(one, &format!(r#"{one}, "n": 7"#))),
            ("say two words", game.replace(one, &format!(r#"{one}, "say": "two words""#))),
            ("kind n 7", game.replace(r#""n": 1"#, r#""n": 7"#)),
            ("kind glow 0.5", game.replace(r#""say": "a" } }"#, r#""say": "a" }, "glow": 0.5 }"#)),
        ] {
            assert!(set(&mut e, line), "{line}: {}", e.said);
            assert_eq!(e.json(), new, "{line}");
            assert!(e.key("Z", true) && e.json() == game && e.chosen == Some(1));
        }
        for (bad, says) in [
            ("n", "Type a name and a value"),
            ("colour #fff", "did you mean \"color\""),
            ("size \"a\" }, { \"kind\": \"me\"", "size"),
            ("a\"b 5", "Type a name"),
            ("size -5", "size"),
            ("kind body 5", "body"),
            ("emits.many 5", "Type a name"),
            ("kind emits.many 5", "emits of hat is not { ... }, so it has no many"),
            ("kind . 5", "is not { ... }"),
        ] {
            assert!(!set(&mut e, bad) && e.json() == game && e.said.contains(says), "{bad}: {}", e.said);
        }
        // Values inside of others, also of the first in a list.
        for (emits, line, new) in [
            (r#"{ "many": 9 }"#, "kind emits.many 20", r#"{ "many": 20 }"#),
            (r#"["fire", { "like": "smoke" }]"#, "kind emits.1.up 3", r#"["fire", { "like": "smoke", "up": 3 }]"#),
        ] {
            let with = |emits: &str| game.replace(r#""say": "a" } }"#, &format!(r#""say": "a" }}, "emits": {emits} }}"#));
            let mut e = editor(&with(emits));
            e.select(Some(1));
            assert!(set(&mut e, line) && e.json() == with(new), "{line}: {}", e.said);
        }
        // One more, with the key held, and then all of it at once.
        e.key("Control", true);
        e.point(pixel(&e, [3.0, 0.5, 0.5]), SIZE);
        e.press();
        e.release();
        e.key("Control", false);
        assert_eq!((e.every(), e.view().chosen.len()), (vec![1, 2], 2));
        assert!(set(&mut e, "size 1.5"));
        assert_eq!(e.json(), game.replace(one, &format!(r#"{one}, "size": 1.5"#)).replace(other, r#"[3, 0.5, 0], "size": 1.5"#));
        // Copies of both, which are chosen then.
        assert!(e.key("Z", true));
        e.more = vec![1];
        assert!(e.key("C", true) && e.every() == [2, 4] && e.json().matches("\"hat\", \"at\"").count() == 4, "{}", e.json());
        assert!(e.key("Z", true) && e.json() == game);
        e.select(Some(1));
        e.more = vec![2];
        assert!(e.key("Right", true) && e.key("R", true));
        assert!(
            e.json().contains(r#"[-2.9, 0.5, 0], "turn": 15"#) && e.json().contains(r#"[3.1, 0.5, 0], "size": 2, "turn": 15"#)
        );
        e.point(pixel(&e, [3.1, 0.5, 0.5]), SIZE);
        e.press();
        e.point(pixel(&e, [3.1, 0.5, 2.5]), SIZE);
        assert!(e.release() && e.every() == [1, 2]);
        let [a, b] = [1, 2].map(|i| e.thing(i).at);
        assert!(a[2] > 1.0 && (a[2] - b[2]).abs() < 0.001 && (b[0] - a[0] - 6.0).abs() < 0.001, "{a:?} {b:?}");
        assert!(e.key("X", true) && e.game.levels[0].1.iter().all(|p| p.kind != kind) && e.chosen.is_none());
        (0..4).for_each(|_| assert!(e.key("Z", true)));
        assert_eq!(e.json(), game);
        // Who types nothing and leaves changes nothing.
        e.select(Some(1));
        e.key("Enter", true);
        assert!(e.view().lines[1].contains("color, size, turn, n, say"), "{:?}", e.view().lines);
        e.key("Escape", true);
        assert!(e.typed.is_none() && e.key("R", true));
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
    /// Strokes go into files of their own, one line for each, and back out of them.
    #[test]
    fn a_brush_shapes_hills_and_paints_what_grows() {
        let json = r#"{ "smolengine": 1, "name": "T", "kinds": { "land": { "shape": "hills 300 8 300 4", "body": "fixed" },
            "tree": { "shape": "cylinder .2 3", "body": "fixed" } },
            "levels": { "my level": [{ "kind": "land", "at": [0, 2, 0] }, { "kind": "tree", "scatter": 400, "apart": 3 }] } }"#;
        let disk: Rc<std::cell::RefCell<BTreeMap<String, String>>> = Rc::default();
        let read = disk.clone();
        let files: Files = Rc::new(move |p| read.borrow().get(p).map(|t| t.clone().into_bytes()).ok_or("none".into()));
        let mut e = Editor::new(json, "", 0, files).unwrap();
        (e.eye, e.look) = (Vector::new(0.0, 90.0, 60.0), [180.0, -60.0]);
        let middle = (480.0, 270.0);
        e.point(middle, SIZE);
        let high = |e: &Editor| e.ground().unwrap().1[1];
        let trees =
            |e: &Editor| e.game.levels[0].1.iter().filter(|p| p.scattered).map(|p| [p.at[0], p.at[2]]).collect::<Vec<_>>();
        let drag = |e: &mut Editor| {
            e.point(middle, SIZE);
            e.press();
            e.point((560.0, 270.0), SIZE);
            e.point(middle, SIZE);
            assert!(!e.view().dots.is_empty() && e.view().chosen.is_empty());
            e.release()
        };
        let (flat, all) = (high(&e), trees(&e));
        e.key("B", true);
        e.key("Equal", true);
        assert!(drag(&mut e), "{}", e.view().lines[0]);
        assert!(
            (high(&e) - flat).abs() > 1.0 && e.json().contains(r#""body": "fixed", "shaped": "levels/land-shape.json" }"#),
            "{}",
            e.json()
        );
        let save = |e: &mut Editor| {
            disk.borrow_mut().extend(e.unwritten().clone());
            e.written_all();
        };
        save(&mut e);
        let once = high(&e);
        assert!(drag(&mut e));
        save(&mut e);
        let text = disk.borrow()["levels/land-shape.json"].clone();
        assert!(
            text.lines().count() == 4 && text.matches("\"by\": 4, ").count() == 0 && text.matches("\"by\": 4 }").count() == 2,
            "{text}"
        );
        assert!(high(&e) > once + 1.0);
        // Back over both, and forward again.
        assert!(e.key("Z", true) && high(&e) == once);
        save(&mut e);
        assert!(e.key("Z", true) && high(&e) == flat && e.json() == json);
        save(&mut e);
        assert!(!e.key("Z", true) && disk.borrow()["levels/land-shape.json"] == "[]\n");
        e.key("Shift", true);
        assert!(e.key("Z", true) && high(&e) == once);
        e.key("Shift", false);
        save(&mut e);
        // Smoother, and level: each changes the ground.
        for does in ["2", "3", "4"] {
            e.key(does, true);
            assert!(drag(&mut e), "{does}: {}", e.view().lines[0]);
            save(&mut e);
        }
        // What another program wrote is not undone.
        disk.borrow_mut().insert("levels/land-shape.json".into(), "[ ]".into());
        assert!(!e.key("Z", true) && e.view().lines[0].contains("Another program changed levels/land-shape.json"));
        // Plants: only those under the brush are left, where they were.
        e.key("5", true);
        assert!(!drag(&mut e) && e.view().lines[0].contains("No land is scattered here"), "{}", e.view().lines[0]);
        e.key("Tab", true);
        assert!(drag(&mut e), "{}", e.view().lines[0]);
        save(&mut e);
        assert!(
            disk.borrow().contains_key("levels/my-level-tree.json")
                && e.json().contains(r#""where": "levels/my-level-tree.json""#)
        );
        let some = trees(&e);
        assert!(
            !some.is_empty() && some.len() < all.len() / 4 && some.iter().all(|t| all.contains(t)),
            "{} {}",
            some.len(),
            all.len()
        );
        e.key("6", true);
        assert!(drag(&mut e), "{}", e.view().lines[0]);
        assert!(trees(&e).len() <= some.len() / 2, "{} of {}", trees(&e).len(), some.len());
        // A stroke that ends in the sky is still one.
        e.key("1", true);
        e.press();
        e.point((500.0, 300.0), SIZE);
        let look = std::mem::replace(&mut e.look, [180.0, 60.0]);
        e.point(middle, SIZE);
        assert!(e.ground().is_none() && e.release(), "{}", e.view().lines[0]);
        save(&mut e);
        e.look = look;
        // Strokes in game.json stay there, and a picture is left alone.
        let inside = json.replace(
            r#""body": "fixed" },
"#,
            r#""body": "fixed", "shaped": [] },
"#,
        );
        assert!(inside != json && e.changed(&inside, ""));
        e.key("1", true);
        assert!(drag(&mut e) && e.unwritten().is_empty() && e.json().contains("\"shaped\": [\n{ \"through\""), "{}", e.json());
    }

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
