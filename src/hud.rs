//! Where everything is that a game puts on the screen: lines in the corners, menus, and boxes in boxes. One list of places serves
//! the picture, the fingers and the keys, so what one sees is what one presses.

use crate::sim::World;
use crate::text::{Flat, HIGH};
use crate::world::{Form, Game, How, Hud, Long, Shown, Value, fill};
use std::cell::{Cell, RefCell};

/// A line of the HUD by its place in the list, and which value of its own list it shows.
pub type Spot = (usize, u32);

/// What the player is about to do on the screen. It is no part of the world, so the other computer does not know it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hands {
    /// What a key would press.
    pub light: Option<Spot>,
    /// How far down each box is scrolled, in pixels.
    pub scroll: Vec<(usize, f32)>,
}

impl Hands {
    /// How far somebody scrolled a box, if he did.
    fn down(&self, which: usize) -> Option<f32> {
        self.scroll.iter().find(|s| s.0 == which).map(|s| s.1)
    }

    pub fn scroll_to(&mut self, which: usize, to: f32) {
        self.scroll.retain(|s| s.0 != which);
        self.scroll.push((which, to));
    }
}

/// Lines, and what fills them: those of the game, those above a thing, or those of a pause.
pub struct Scene<'a> {
    pub game: &'a Game,
    pub all: &'a [Hud],
    pub fields: &'a [(String, Value)],
    pub values: &'a [Value],
    pub menu: Option<usize>,
    /// When lines changed, in the order of their places, and the tick now.
    pub stirred: Option<&'a [(Spot, String, Option<u32>)]>,
    pub now: u32,
}

/// How long a bar or a slider is, in dots, and a switch.
const BAR: f32 = 62.0;
const SWITCH: f32 = 20.0;
/// The box of a line, in dots: how high, and the space beside the text.
const BOX: f32 = 14.0;
const BUTTON: f32 = 20.0;
pub const PAD: f32 = 5.0;
/// From the edge of the screen.
const EDGE: f32 = 4.0;
/// Between two lines in a box.
const GAP: f32 = 4.0;
/// For the bar beside a list that is longer than its box.
const SCROLL: f32 = 6.0;
/// Around a menu.
const AROUND: f32 = 8.0;
/// Lines that stand on the screen themselves, and how many of them one list can have. In a box there is room for more.
const MOST_LINES: usize = 200;
const MOST_EACH: usize = 20;
// ponytail: a list ends after so many without a word; draw only those in view if games want longer ones.
const MOST_IN_BOXES: usize = 3000;
/// For so many ticks, a line that `pops` is larger.
const POP: f32 = 16.0;

const PLATE: [f32; 4] = [0.02, 0.02, 0.06, 0.66];
const PANEL: [f32; 4] = [0.035, 0.04, 0.085, 0.93];
const PRESSED: [f32; 4] = [1.0, 1.0, 1.0, 0.09];
const LIGHT: [f32; 4] = [0.27, 0.5, 0.98, 1.0];

/// A line with its text, and its box in pixels: left, top, width and height.
pub struct Line<'a> {
    pub hud: &'a Hud,
    pub spot: Spot,
    pub text: String,
    pub at: [f32; 4],
    /// Nothing of it is seen or pressed outside of this: left, top, right, bottom.
    pub clip: [f32; 4],
    /// How many of its list are not there, because the screen is too small for them.
    more: usize,
    /// Of `Game::icons`.
    picture: Option<usize>,
    inside: Vec<Line<'a>>,
    /// Where what is in it ends in the list of all.
    to: usize,
    /// The size of a dot here, how much of it is seen, and on which side its text is.
    dot: f32,
    seen: f32,
    align: f32,
    /// For a box that scrolls: how high all in it is, and how high the part that one sees.
    scroll: Option<[f32; 3]>,
    /// What was worked out for a width, because a box asks several times.
    known: RefCell<Vec<(u32, u32, f32)>>,
}

impl Hud {
    /// Whether it does something when it is pressed.
    pub fn pressed(&self) -> bool {
        self.button.is_some() || self.sets.is_some()
    }

    fn plate(&self) -> bool {
        self.pressed() || self.style.fill.is_some() || self.style.border.is_some()
    }

    /// Whether something to slide, switch or read stands at its right.
    fn control(&self) -> bool {
        self.bar.is_some() || self.sets.as_ref().is_some_and(|s| !matches!(s.how, How::Pick(_)))
    }
}

fn nothing(v: &Value) -> bool {
    match v {
        Value::Bool(b) => !b,
        Value::Int(n) => *n == 0,
        Value::Float(n) => *n == 0.0,
        Value::Text(t) => t.is_empty(),
        Value::Thing(t) => t.is_none(),
        Value::List(all) => all.is_empty(),
        Value::Map(all) => all.is_empty(),
    }
}

fn number(v: Option<&Value>) -> f64 {
    match v {
        Some(Value::Int(n)) => *n as f64,
        Some(Value::Float(n)) => *n,
        _ => 0.0,
    }
}

/// A text with the value of a list for {each}, or a part of it for {each.name}.
fn with(text: &str, each: &Value) -> String {
    let short = |v: &Value| v.to_string().chars().take(200).collect::<String>();
    let (mut out, mut rest) = (String::new(), text);
    while let Some((before, after)) = rest.split_once("{each") {
        out += before;
        rest = match after.split_once('}').filter(|(name, _)| name.is_empty() || name.starts_with('.')) {
            Some(("", on)) => {
                out += &short(each);
                on
            }
            Some((name, on)) => {
                if let Value::Map(all) = each {
                    out += &all.get(&name[1..]).map(short).unwrap_or_default();
                }
                on
            }
            None => {
                out += "{each";
                after
            }
        };
    }
    (out + rest).chars().take(1000).collect()
}

impl<'a> Scene<'a> {
    pub fn new(game: &'a Game, w: &'a World) -> Self {
        Self {
            game,
            all: &game.hud,
            fields: &game.fields,
            values: &w.game,
            menu: w.menu.map(|m| m.0),
            stirred: Some(&w.show.stirred),
            now: w.tick,
        }
    }

    /// One line, or one for each value of its list.
    fn grow(&self, which: usize, each: Option<(u32, &Value)>, left: &Cell<usize>) -> Vec<Line<'a>> {
        let h = &self.all[which];
        if h.when.is_some_and(|f| self.values.get(f).is_none_or(nothing)) {
            return Vec::new();
        }
        let one = |each: Option<(u32, &Value)>| {
            left.set(left.get().checked_sub(1)?);
            let text = |t: &str| {
                let text = fill(t, self.fields, self.values);
                each.map_or(text.clone(), |(_, v)| with(&text, v))
            };
            let picture = h.picture.as_ref().and_then(|p| match &p.0 {
                Shown::One(i) => Some(*i),
                Shown::Named(t) => self.game.pictures.get(&text(t)).copied(),
            });
            Some(Line {
                hud: h,
                spot: (which, each.map_or(0, |e| e.0)),
                text: text(&h.text),
                at: [0.0; 4],
                clip: [0.0; 4],
                more: 0,
                picture,
                inside: h.inside.iter().flat_map(|i| self.grow(*i, each, left)).collect(),
                to: 0,
                dot: 0.0,
                seen: 1.0,
                align: 0.0,
                scroll: None,
                known: RefCell::default(),
            })
        };
        match h.each.map(|f| self.values.get(f)) {
            None => one(each).into_iter().collect(),
            Some(Some(Value::List(all))) => {
                let only = h.only.map(|f| number(self.values.get(f)));
                let all = (0..).zip(all).filter(|(i, _)| only.is_none_or(|n| n == f64::from(*i)));
                all.take(if h.within { MOST_IN_BOXES } else { MOST_EACH }).filter_map(|e| one(Some(e))).collect()
            }
            Some(_) => Vec::new(),
        }
    }

    /// All that stands on the screen itself now, with what is in it. Those of a menu are only there while it is open, at the end.
    fn roots(&self) -> Vec<Line<'a>> {
        let left = Cell::new(MOST_IN_BOXES);
        let here = |menu: bool| (0..self.all.len()).filter(move |i| !self.all[*i].within && self.all[*i].menu.is_some() == menu);
        let open = here(true).filter(|i| self.all[*i].menu == self.menu);
        here(false).chain(open).flat_map(|i| self.grow(i, None, &left)).take(MOST_LINES).collect()
    }

    /// How long ago a line changed, in seconds. None: it never did.
    fn since(&self, spot: Spot) -> Option<f32> {
        let all = self.stirred?;
        let when = all[all.binary_search_by(|s| s.0.cmp(&spot)).ok()?].2?;
        Some(self.now.saturating_sub(when) as f32 / 60.0)
    }

    /// How much of a line is seen that `fades`.
    fn faded(&self, l: &Line) -> f32 {
        let long = l.hud.style.fades;
        if long == 0.0 { 1.0 } else { self.since(l.spot).map_or(0.0, |s| ((long - s) / 0.4).clamp(0.0, 1.0)) }
    }
}

/// The lines of the HUD now, with their texts: one for each value of a list, and those of a menu only while it is open, at the end.
pub fn lines<'a>(game: &'a Game, w: &'a World) -> Vec<(&'a Hud, String)> {
    fn flat<'a>(l: Line<'a>, out: &mut Vec<(&'a Hud, String)>) {
        if l.hud.form == Form::Line {
            out.push((l.hud, l.text));
        }
        l.inside.into_iter().for_each(|l| flat(l, out));
    }
    let scene =
        Scene { game, all: &game.hud, fields: &game.fields, values: &w.game, menu: w.menu.map(|m| m.0), stirred: None, now: 0 };
    let mut out = Vec::new();
    scene.roots().into_iter().for_each(|l| flat(l, &mut out));
    out
}

/// Keeps when a line that `pops` or `fades` changed. This is only for the picture, so it is no part of the hash.
pub fn stir(game: &Game, w: &mut World) {
    if !game.hud.iter().any(|h| h.style.pops || h.style.fades > 0.0) {
        return;
    }
    fn says(l: &Line, values: &[Value]) -> String {
        let bar = l.hud.bar.map_or(String::new(), |b| format!(" {}", number(values.get(b.0))));
        l.inside.iter().fold(format!("{}{bar}", l.text), |all, l| format!("{all}\n{}", says(l, values)))
    }
    fn all<'l, 'a>(from: &'l [Line<'a>], out: &mut Vec<&'l Line<'a>>) {
        for l in from {
            if l.hud.style.pops || l.hud.style.fades > 0.0 {
                out.push(l);
            }
            all(&l.inside, out);
        }
    }
    let mut stirred = std::mem::take(&mut w.show.stirred);
    let roots = Scene::new(game, w).roots();
    let mut now = Vec::new();
    all(&roots, &mut now);
    for l in now {
        let text = says(l, &w.game);
        match stirred.binary_search_by(|s| s.0.cmp(&l.spot)) {
            Ok(i) if stirred[i].1 == text => {}
            Ok(i) => stirred[i] = (l.spot, text, Some(w.tick)),
            Err(i) => stirred.insert(i, (l.spot, text, None)),
        }
    }
    w.show.stirred = stirred;
}

/// What is known while the places are worked out.
struct Space<'s, 'a> {
    scene: &'s Scene<'a>,
    flat: &'s Flat,
    hands: &'s Hands,
    dot: f32,
    upright: bool,
}

/// How what is in a box is seen, unless it says that itself.
#[derive(Clone, Copy)]
struct Seen {
    clip: [f32; 4],
    much: f32,
    align: Option<f32>,
}

impl<'a> Space<'_, 'a> {
    fn width(&self, text: &str, dot: f32) -> f32 {
        self.flat.width(text) / self.flat.dot * dot
    }

    /// The size of a dot of its letters.
    fn letters(&self, h: &Hud) -> f32 {
        self.dot * h.style.letters.map_or(1.0, |n| n / 7.0)
    }

    /// More space on each side of a button, in dots. Texts are small on an upright phone, but thumbs are not.
    fn spare(&self, h: &Hud) -> f32 {
        if h.pressed() && self.upright { 8.0 } else { 0.0 }
    }

    /// The space between its edge and what is in it, beside and above.
    fn pad(&self, h: &Hud) -> [f32; 2] {
        let usual = match h.form {
            Form::Line if !h.within => [PAD + self.spare(h), 3.5],
            Form::Line if h.plate() => [PAD, 3.5],
            Form::Line => [0.0; 2],
            _ if !h.within && h.at != "menu" => [7.0; 2],
            _ if h.plate() => [PAD; 2],
            _ => [0.0; 2],
        };
        h.style.pad.map_or(usual, |p| [p; 2]).map(|p| p * self.dot)
    }

    fn gap(&self, h: &Hud) -> f32 {
        h.style.gap.unwrap_or(GAP) * self.dot
    }

    /// How wide and high its picture is, with the space after it.
    fn picture(&self, l: &Line) -> [f32; 2] {
        let icon = l.picture.and_then(|i| self.scene.game.icons.get(i)).zip(l.hud.picture.as_ref());
        let gap = if l.text.is_empty() && !l.hud.control() { 0.0 } else { PAD * self.dot };
        icon.map_or([0.0; 2], |(i, p)| [i.wide * p.1 * self.dot + gap, p.1 * self.dot])
    }

    /// How wide that is which one slides, switches or reads, with the space before it.
    fn control(&self, l: &Line) -> f32 {
        let wide = match l.hud.sets.as_ref().map(|s| &s.how) {
            _ if l.hud.bar.is_some() => BAR * self.dot,
            Some(How::Slide(_)) => BAR * self.dot,
            Some(How::Switch) => SWITCH * self.dot,
            Some(How::Choice(all)) => {
                let widest = all.iter().map(|t| self.width(t, self.letters(l.hud))).fold(0.0, f32::max);
                widest + 24.0 * self.dot
            }
            _ => return 0.0,
        };
        wide + if l.text.is_empty() { 0.0 } else { PAD * self.dot }
    }

    /// The text of a line, broken so that the line is not wider than this, and the size of the line.
    fn line(&self, l: &Line, wide: f32) -> (Vec<String>, [f32; 2]) {
        let (h, d, t, [x, y]) = (l.hud, self.dot, self.letters(l.hud), self.pad(l.hud));
        let [picture, tall] = self.picture(l);
        let other = 2.0 * x + picture + self.control(l);
        let rows = if l.text.trim().is_empty() {
            Vec::new()
        } else if !l.text.contains('\n') && self.width(&l.text, t) + other <= wide + 0.5 {
            vec![l.text.clone()]
        } else {
            self.flat.wrap(&l.text, ((wide - other).max(24.0 * d) / t * self.flat.dot).min(1e6))
        };
        let long = rows.iter().map(|r| self.width(r, t)).fold(0.0, f32::max);
        // Plain text in a box has room for what hangs below its letters.
        let hangs = if h.within && !h.plate() && !h.control() { 3.0 } else { 0.0 };
        let text = if rows.is_empty() { 0.0 } else { (7.0 + hangs + (rows.len() - 1) as f32 * HIGH) * t };
        let least = match (h.pressed(), h.within) {
            (true, false) => BUTTON + 2.0 * self.spare(h),
            (true, true) => {
                if self.upright {
                    26.0
                } else {
                    18.0
                }
            }
            (false, false) => BOX,
            (false, true) => {
                if h.control() {
                    7.0
                } else {
                    0.0
                }
            }
        };
        let tall = if tall == 0.0 { 0.0 } else { tall + if h.within { 2.0 * y } else { 4.0 * d } };
        (rows, [long + other, (text + 2.0 * y).max(tall).max(least * d)])
    }

    /// How wide it would like to be, and never more than `most`.
    fn natural(&self, l: &Line, most: f32) -> f32 {
        let (h, pad) = (l.hud, 2.0 * self.pad(l.hud)[0]);
        let inner = most - pad;
        let of = |c: &Line| match c.hud.style.wide {
            Some(Long::Dots(n)) => n * self.dot,
            Some(Long::Part(p)) if most < f32::MAX => p * inner,
            _ => self.natural(c, inner),
        };
        let gaps = l.inside.len().saturating_sub(1) as f32 * self.gap(h);
        let wants = l.inside.iter().map(of);
        let wide = match h.form {
            Form::Line => return self.line(l, most).1[0].min(most),
            Form::Row
                if most < f32::MAX && l.inside.iter().any(|c| matches!(c.hud.style.wide, Some(Long::Part(_) | Long::Rest))) =>
            {
                return most;
            }
            Form::Row => wants.sum::<f32>() + gaps,
            Form::Column => wants.fold(0.0, f32::max),
            Form::Grid(0) if most < f32::MAX => return most,
            Form::Grid(n) => {
                let n = n.clamp(1, l.inside.len().max(1)) as f32;
                wants.fold(0.0, f32::max) * n + (n - 1.0) * self.gap(h)
            }
        };
        (wide + pad).min(most)
    }

    /// With less than this, it is hard to read.
    fn least(&self, l: &Line) -> f32 {
        let (h, d, pad) = (l.hud, self.dot, 2.0 * self.pad(l.hud)[0]);
        if let Some(Long::Dots(n)) = h.style.wide {
            return n * d;
        }
        let all = || l.inside.iter().map(|c| self.least(c));
        let widest = || all().fold(0.0, f32::max);
        match h.form {
            Form::Line => {
                let text = self.width(&l.text, self.letters(h));
                pad + self.picture(l)[0] + self.control(l) + text.min(40.0 * d)
            }
            // It can go below each other, but that is no help for the short ones of a list.
            Form::Row => {
                pad + widest().max((all().sum::<f32>() + self.gap(h) * all().count().saturating_sub(1) as f32).min(110.0 * d))
            }
            _ => pad + widest(),
        }
    }

    /// How wide each is in a row. None: there is too little room, so they go below each other.
    fn shares(&self, l: &Line, inner: f32) -> Option<Vec<f32>> {
        let free = inner - self.gap(l.hud) * l.inside.len().saturating_sub(1) as f32;
        let mut wide = Vec::new();
        let (mut can, mut rest) = (Vec::new(), 0);
        for c in &l.inside {
            // Two lists beside each other want more than two words.
            let least = self.least(c).max(if c.hud.form == Form::Line { 0.0 } else { 120.0 * self.dot });
            let now = match c.hud.style.wide {
                Some(Long::Dots(n)) => n * self.dot,
                Some(Long::Part(p)) if p * free < least - 0.5 => return None,
                Some(Long::Part(p)) => p * free,
                Some(Long::Rest) => {
                    rest += 1;
                    least
                }
                None => self.natural(c, f32::MAX),
            };
            can.push(if c.hud.style.wide.is_none() { (now - self.least(c)).max(0.0) } else { 0.0 });
            wide.push(now);
        }
        let over = wide.iter().sum::<f32>() - free;
        let give = can.iter().sum::<f32>();
        if over > give + 0.5 {
            return None;
        }
        if over > 0.0 && give > 0.0 {
            wide.iter_mut().zip(&can).for_each(|(w, c)| *w -= over * c / give);
        }
        // They are as wide as each other if none needs more.
        let rests = || (0..wide.len()).filter(|i| l.inside[*i].hud.style.wide == Some(Long::Rest));
        let more = (-over).max(0.0) / rest.max(1) as f32;
        let each = rests().map(|i| wide[i]).sum::<f32>() / rest.max(1) as f32 + more;
        let (even, all) = (rests().all(|i| wide[i] <= each), rests().collect::<Vec<_>>());
        all.into_iter().for_each(|i| wide[i] = if even { each } else { wide[i] + more });
        Some(wide)
    }

    /// How wide something is that has a line of its own in a box.
    fn across(&self, l: &Line, inner: f32, stacked: bool) -> f32 {
        match l.hud.style.wide {
            Some(Long::Dots(n)) => (n * self.dot).min(inner),
            // In a row it was a part of less.
            Some(Long::Part(p)) if !stacked => p * inner,
            _ => inner,
        }
    }

    /// How many beside each other in a grid.
    fn columns(&self, l: &Line, inner: f32) -> usize {
        let Form::Grid(n) = l.hud.form else { return 1 };
        let (gap, many) = (self.gap(l.hud), l.inside.len().max(1));
        let most = |f: &dyn Fn(&Line) -> f32| l.inside.iter().map(f).fold(1.0, f32::max);
        let fits = |wide: f32| (((inner + gap + 0.5) / (wide + gap)) as usize).max(1);
        let n = if n == 0 { fits(most(&|c| self.natural(c, f32::MAX))) } else { n.min(fits(most(&|c| self.least(c)))) };
        n.min(many)
    }

    /// How high it is with this width, in a box of this height.
    fn tall(&self, l: &Line, wide: f32, high: f32) -> f32 {
        let key = (wide.to_bits(), high.to_bits());
        if let Some(k) = l.known.borrow().iter().find(|k| (k.0, k.1) == key) {
            return k.2;
        }
        let tall = match l.hud.style.high {
            Some(Long::Dots(n)) => n * self.dot,
            Some(Long::Part(p)) => p * high,
            _ if l.hud.form == Form::Line => self.line(l, wide).1[1],
            _ => {
                let [x, y] = self.pad(l.hud);
                let inner = [0.0, 0.0, wide - 2.0 * x, high - 2.0 * y];
                self.arrange(l, inner, false).iter().map(|a| a[1] + a[3]).fold(0.0, f32::max) + 2.0 * y
            }
        };
        l.known.borrow_mut().push((key.0, key.1, tall));
        tall
    }

    /// Whether it can be less high than it wants, because something in it scrolls.
    fn gives(&self, l: &Line) -> bool {
        l.hud.style.high == Some(Long::Rest) || l.hud.style.high.is_none() && l.inside.iter().any(|c| self.gives(c))
    }

    /// The boxes of all that is in a box whose inside is here. With `fit`, they take just the height that there is, if they can.
    fn arrange(&self, l: &Line, [x, y, wide, high]: [f32; 4], fit: bool) -> Vec<[f32; 4]> {
        let gap = self.gap(l.hud);
        let many = l.inside.len();
        if let Form::Grid(_) = l.hud.form {
            let n = self.columns(l, wide);
            let each = (wide - gap * (n - 1) as f32) / n as f32;
            let mut out = Vec::new();
            let mut top = y;
            for row in l.inside.chunks(n) {
                let tall = row.iter().map(|c| self.tall(c, each, high)).fold(0.0, f32::max);
                out.extend((0..row.len()).map(|i| [x + i as f32 * (each + gap), top, each, tall]));
                top += tall + gap;
            }
            return out;
        }
        let shares = if l.hud.form == Form::Row { self.shares(l, wide) } else { None };
        if let Some(shares) = shares {
            let tall: Vec<f32> = l.inside.iter().zip(&shares).map(|(c, w)| self.tall(c, *w, high)).collect();
            let highest = tall.iter().copied().fold(0.0, f32::max);
            let row = if fit { high } else { highest };
            let free = wide - shares.iter().sum::<f32>() - gap * many.saturating_sub(1) as f32;
            let mut left = x + free.max(0.0) * l.align;
            let place = |((c, w), t): ((&Line, &f32), &f32)| {
                // Boxes that one sees are as high as each other, and everything else stands in the middle.
                let whole = c.hud.form != Form::Line && (c.hud.plate() || self.gives(c));
                let t = if whole { row } else { t.min(row) };
                let at = [left, y + (row - t) / 2.0, *w, t];
                left += w + gap;
                at
            };
            return l.inside.iter().zip(&shares).zip(&tall).map(place).collect();
        }
        let stacked = l.hud.form == Form::Row;
        let wides: Vec<f32> = l.inside.iter().map(|c| self.across(c, wide, stacked)).collect();
        let mut tall: Vec<f32> = l.inside.iter().zip(&wides).map(|(c, w)| self.tall(c, *w, high)).collect();
        let over = tall.iter().sum::<f32>() + gap * many.saturating_sub(1) as f32 - high;
        let rest = |c: &Line| c.hud.style.high == Some(Long::Rest);
        if fit {
            let who: Vec<usize> =
                (0..many).filter(|i| if over > 0.0 { self.gives(&l.inside[*i]) } else { rest(&l.inside[*i]) }).collect();
            let all = who.iter().map(|i| tall[*i]).sum::<f32>();
            for i in &who {
                let part = if over > 0.0 { tall[*i] / all.max(1.0) } else { 1.0 / who.len() as f32 };
                tall[*i] = (tall[*i] - over * part).max(40.0 * self.dot);
            }
        }
        let mut top = y;
        let place = |((c, w), t): ((&Line, &f32), &f32)| {
            let at = [x + (wide - w) * c.hud.style.align.unwrap_or(l.align), top, *w, *t];
            top += t + gap;
            at
        };
        l.inside.iter().zip(&wides).zip(&tall).map(place).collect()
    }

    /// Whether this line of a list is the one that is chosen, or has it inside.
    fn chosen(&self, l: &Line) -> bool {
        let sets = l.hud.sets.as_ref().filter(|s| matches!(s.how, How::Pick(_)));
        sets.is_some_and(|s| s.now(self.scene.values) == l.spot.1) || l.inside.iter().any(|l| self.chosen(l))
    }

    /// Puts a line and all that is in it at the end of the list.
    fn place(&self, mut l: Line<'a>, at: [f32; 4], seen: Seen, out: &mut Vec<Line<'a>>) {
        let h = l.hud;
        let align = h.style.align.or(seen.align);
        let much = seen.much * (1.0 - h.style.clear) * self.scene.faded(&l);
        if much <= 0.0 {
            return;
        }
        let usual =
            if h.button.is_some() && !h.control() || h.menu.is_some() && !h.within && h.form == Form::Line { 0.5 } else { 0.0 };
        (l.at, l.clip, l.seen, l.dot) = (at, seen.clip, much, self.dot);
        l.align = align.unwrap_or(usual);
        let [px, py] = self.pad(h);
        let mut inner = [at[0] + px, at[1] + py, at[2] - 2.0 * px, at[3] - 2.0 * py];
        let mut places = self.arrange(&l, inner, true);
        let mut clip = seen.clip;
        let full = |places: &[[f32; 4]]| places.iter().map(|a| a[1] + a[3]).fold(0.0, f32::max) - at[1] - py;
        if full(&places) > inner[3] + 1.0 {
            inner[2] -= SCROLL * self.dot;
            places = self.arrange(&l, inner, true);
            let full = full(&places);
            // A list that nobody scrolled shows what is chosen in it, whoever chose that.
            let chosen =
                || l.inside.iter().zip(&places).find(|i| self.chosen(i.0)).map(|i| i.1[1] + i.1[3] - inner[1] - inner[3]);
            let down = self.hands.down(l.spot.0).or_else(chosen).unwrap_or(0.0).clamp(0.0, (full - inner[3]).max(0.0));
            l.scroll = Some([full, inner[3], down]);
            places.iter_mut().for_each(|a| a[1] -= down);
            clip = [clip[0], clip[1].max(inner[1]), clip[2], clip[3].min(inner[1] + inner[3])];
        }
        let inside = std::mem::take(&mut l.inside);
        let own = out.len();
        out.push(l);
        for (l, at) in inside.into_iter().zip(places) {
            self.place(l, at, Seen { clip, much, align }, out);
        }
        out[own].to = out.len();
    }
}

/// Without lines that have nothing to see.
fn full<'a>(all: Vec<Line<'a>>) -> Vec<Line<'a>> {
    let one = |mut l: Line<'a>| {
        l.inside = full(std::mem::take(&mut l.inside));
        let h = l.hud;
        let there = !l.text.trim().is_empty() || h.control() || l.picture.is_some() || !l.inside.is_empty();
        // An empty place in a grid of pictures is still a place.
        (there || h.form == Form::Line && h.within && (h.style.high.is_some() || h.picture.is_some())).then_some(l)
    };
    all.into_iter().filter_map(one).collect()
}

/// Where each line of the HUD is, each box before what is in it.
pub fn places<'a>(scene: &Scene<'a>, size: (u32, u32), caption: bool, hands: &Hands) -> Vec<Line<'a>> {
    let flat = Flat::new(size, scene.game.theme.smooth);
    let (wide, high, d) = (size.0 as f32, size.1 as f32, flat.dot);
    let space = Space { scene, flat: &flat, hands, dot: d, upright: size.0 < size.1 };
    let edge = EDGE * d;
    // A caption has the lowest line for itself.
    let floor = if caption { high - 13.0 * d } else { high };
    let mut dots = Vec::new();
    let mut all = full(scene.roots());
    all.retain(|l| scene.faded(l) > 0.0);
    for l in &mut all {
        // A menu has a box around it.
        let around = if l.hud.at == "menu" { AROUND * d } else { 0.0 };
        let [free, tall] = [wide, floor].map(|n| n - 2.0 * (edge + around));
        // What is too high for the screen is smaller, unless it can scroll.
        let (mut s, mut n) = (Space { ..space }, 0);
        loop {
            let w = match l.hud.style.wide {
                None => s.natural(l, free),
                Some(Long::Dots(n)) => (n * s.dot).min(free),
                Some(Long::Part(p)) => p * free,
                Some(Long::Rest) => free,
            };
            l.at = [0.0, 0.0, w, s.tall(l, w, tall)];
            if l.at[3] <= tall || n == 7 || l.hud.form == Form::Line || s.gives(l) {
                break;
            }
            (s.dot, n) = (s.dot * 0.93, n + 1);
            forget(l);
        }
        l.at[3] = l.at[3].min(tall);
        dots.push(s.dot);
    }
    // A list that is too long for the screen ends with how many more there are, so that it pushes nothing else out.
    while let Some(last) = {
        let same = |i: &usize, j: &usize| all[*i].spot.0 == all[*j].spot.0;
        let room = |at: &str| all.iter().filter(|l| l.hud.at == at).map(|l| l.at[3] + 2.0 * d).sum::<f32>() + 20.0 * d <= floor;
        // The longest gives first, and keeps one line.
        let long = |i: &usize| (0..all.len()).filter(|j| same(i, j)).count();
        let lists = (0..all.len()).filter(|i| all[*i].hud.each.is_some() && long(i) > 1 && !room(&all[*i].hud.at));
        lists.max_by_key(|i| (long(i), *i))
    } {
        let more = all.remove(last).more + 1;
        dots.remove(last);
        let (text, before) = (format!("... {} more", more + 1), &mut all[last - 1]);
        before.at[2] += flat.width(&text) - flat.width(&before.text);
        (before.text, before.more) = (text, more);
    }
    // The lines of a menu are all as wide.
    let widest = all.iter().filter(|l| l.hud.at == "menu").map(|l| l.at[2]).fold(0.0, f32::max);
    all.iter_mut().filter(|l| l.hud.at == "menu").for_each(|l| l.at[2] = widest);
    // Lines in the same place go below each other.
    let below = |before: &[Line], at: &str| -> f32 { before.iter().filter(|l| l.hud.at == at).map(|l| l.at[3] + 2.0 * d).sum() };
    for i in 0..all.len() {
        let (at, [_, _, long, tall]) = (all[i].hud.at.as_str(), all[i].at);
        let x = match at {
            a if a.ends_with("left") => edge,
            a if a.ends_with("right") => wide - edge - long,
            _ => (wide - long) / 2.0,
        };
        let whole = below(&all, at) - 2.0 * d;
        let y = match at {
            a if a.starts_with("top") => edge,
            a if a.starts_with("bottom") => floor - edge - whole,
            _ => (high - whole) / 2.0,
        };
        all[i].at = [x.round(), (y + below(&all[..i], at)).round(), long.round(), tall];
    }
    // On a narrow screen, those in the middle make room for those at the sides.
    for (at, way) in [("top", 1.0), ("bottom", -1.0)] {
        let sides: Vec<[f32; 4]> = all.iter().filter(|l| l.hud.at.starts_with(at) && l.hud.at != at).map(|l| l.at).collect();
        let hits =
            |[x, y, w, h]: [f32; 4]| sides.iter().any(|s| x < s[0] + s[2] && s[0] < x + w && y < s[1] + s[3] && s[1] < y + h);
        while let Some(size) = all.iter().filter(|l| l.hud.at == at).find(|l| hits(l.at)).map(|l| l.at[3]) {
            all.iter_mut().filter(|l| l.hud.at == at).for_each(|l| l.at[1] += way * size.max(1.0));
        }
    }
    let mut out = Vec::new();
    let seen = Seen { clip: [0.0, 0.0, wide, high], much: 1.0, align: None };
    for (l, dot) in all.into_iter().zip(dots) {
        let [x, y, w, h] = l.at;
        let moved = |n: usize, whole: f32| match l.hud.style.shift[n] {
            Some(Long::Dots(n)) => n * d,
            Some(Long::Part(p)) => p * whole,
            _ => 0.0,
        };
        // Wherever it is moved, it stays on the screen.
        let x = (x + moved(0, wide)).min(wide - w).max(0.0);
        let y = (y + moved(1, high)).min(high - h).max(0.0);
        Space { dot, ..space }.place(l, [x, y, w, h], seen, &mut out);
    }
    out
}

/// What was worked out for another size does not count any more.
fn forget(l: &Line) {
    l.known.borrow_mut().clear();
    l.inside.iter().for_each(forget);
}

/// Above a place on the screen, in the middle.
pub fn above(scene: &Scene, [x, y]: [f32; 2], much: f32, flat: &mut Flat) {
    let hands = Hands::default();
    let size = [flat.clip[2], flat.clip[3]];
    let mut out = Vec::new();
    let space = Space { scene, flat, hands: &hands, dot: flat.dot, upright: false };
    for l in full(scene.grow(0, None, &Cell::new(100))) {
        let w = match l.hud.style.wide {
            Some(Long::Dots(n)) => n * space.dot,
            _ => space.natural(&l, size[0] * 0.5),
        };
        let h = space.tall(&l, w, size[1] * 0.5);
        let seen = Seen { clip: flat.clip, much, align: Some(l.hud.style.align.unwrap_or(0.5)) };
        // Nothing of it is cut off at the sides while the thing itself is in view.
        let x = if (0.0..size[0]).contains(&x) { x.min(size[0] - w / 2.0).max(w / 2.0) } else { x };
        space.place(l, [(x - w / 2.0).round(), (y - h).round(), w, h], seen, &mut out);
    }
    draw(scene, &out, &hands, false, flat);
}

/// The part of a line that one slides, switches or reads.
fn control(l: &Line, scene: &Scene, flat: &Flat) -> [f32; 4] {
    let hands = Hands::default();
    let space = Space { scene, flat, hands: &hands, dot: l.dot, upright: flat.clip[2] < flat.clip[3] };
    let ([x, y, w, h], pad) = (l.at, space.pad(l.hud)[0]);
    let own = space.control(l) - if l.text.is_empty() { 0.0 } else { PAD * l.dot };
    let free = w - 2.0 * pad - space.picture(l)[0];
    let slides = l.hud.bar.is_some() || l.hud.sets.as_ref().is_some_and(|s| matches!(s.how, How::Slide(_)));
    let wide = match l.text.is_empty() {
        true if slides => free,
        // A wide line has a long slider, but all in one box begin at the same place.
        false if slides && l.hud.within => own.max(free * 0.5).min(free),
        _ => own,
    };
    [x + w - pad - wide, y, wide, h]
}

/// What is at a pixel.
pub struct Hit {
    pub spot: Spot,
    pub button: Option<usize>,
    /// How far along its control, from 0 to 1. Below 0: before it.
    pub along: f32,
}

/// What one can press at a pixel. What lies over others is last.
pub fn at(scene: &Scene, all: &[Line], size: (u32, u32), (x, y): (f32, f32)) -> Option<Hit> {
    let l = all.iter().rev().filter(|l| l.hud.pressed() && l.more == 0).find(|l| inside(l, x, y))?;
    let [left, _, wide, _] = control(l, scene, &Flat::new(size, scene.game.theme.smooth));
    Some(Hit { spot: l.spot, button: l.hud.button, along: (x - left) / wide.max(1.0) })
}

/// How far along the control of a line a pixel is, however high it is.
pub fn along(scene: &Scene, all: &[Line], size: (u32, u32), line: usize, x: f32) -> Option<f32> {
    let l = all.iter().find(|l| l.spot.0 == line)?;
    let [left, _, wide, _] = control(l, scene, &Flat::new(size, scene.game.theme.smooth));
    Some((x - left) / wide.max(1.0))
}

fn inside(l: &Line, x: f32, y: f32) -> bool {
    let ([left, top, wide, high], c) = (l.at, l.clip);
    (left.max(c[0])..(left + wide).min(c[2])).contains(&x) && (top.max(c[1])..(top + high).min(c[3])).contains(&y)
}

/// The box at a pixel that scrolls, how far it can, and how far it is now.
pub fn scrolls(all: &[Line], (x, y): (f32, f32)) -> Option<(usize, f32, f32)> {
    let l = all.iter().rev().filter(|l| inside(l, x, y)).find(|l| l.scroll.is_some())?;
    l.scroll.map(|[full, seen, down]| (l.spot.0, (full - seen).max(0.0), down))
}

/// What the keys can reach: all that one can press in an open menu, each with its box.
pub fn reached(all: &[Line]) -> Vec<(Spot, [f32; 4])> {
    all.iter().filter(|l| l.hud.menu.is_some() && l.hud.pressed() && l.more == 0).map(|l| (l.spot, l.at)).collect()
}

/// How a menu begins that waits: the first one has the light.
pub fn first(game: &Game, w: &World, size: (u32, u32)) -> Hands {
    let (scene, hands) = (Scene::new(game, w), Hands::default());
    let waits = w.over.is_none() && w.menu.is_some_and(|m| m.1);
    let all = if waits { reached(&places(&scene, size, false, &hands)) } else { Vec::new() };
    Hands { light: begins(&scene, &all), ..hands }
}

/// What has the light at first: in a list, the one that is chosen already.
pub fn begins(scene: &Scene, all: &[(Spot, [f32; 4])]) -> Option<Spot> {
    let first = all.first()?.0;
    let now = scene.all[first.0].sets.as_ref().filter(|s| matches!(s.how, How::Pick(_))).map(|s| (first.0, s.now(scene.values)));
    now.filter(|n| all.iter().any(|a| a.0 == *n)).or(Some(first))
}

/// The next one from here in one of the four ways. After the last comes the first, but only up and down.
pub fn next(all: &[(Spot, [f32; 4])], from: Spot, [right, down]: [f32; 2]) -> Option<Spot> {
    let here = all.iter().find(|a| a.0 == from)?.1;
    let way = |to: &[f32; 4]| {
        // Between the edges, so that what is beside something wide is beside it.
        let gap = |n: usize| (to[n] - here[n] - here[n + 2]).max(here[n] - to[n] - to[n + 2]).max(0.0);
        let middle = |n: usize| to[n] + to[n + 2] / 2.0 - here[n] - here[n + 2] / 2.0;
        let (along, beside) = if down == 0.0 { (middle(0) * right, gap(1)) } else { (middle(1) * down, gap(0)) };
        (along, beside + middle(usize::from(down == 0.0)).abs() * 0.05)
    };
    let others = || all.iter().filter(|a| a.0 != from).map(|a| (a.0, way(&a.1)));
    let ahead = others().filter(|o| o.1.0 > 1.0 && (down != 0.0 || o.1.1 < here[3]));
    let near = ahead.min_by(|a, b| (a.1.0 + a.1.1 * 3.0).total_cmp(&(b.1.0 + b.1.1 * 3.0)));
    let round = || others().min_by(|a, b| (a.1.0 + a.1.1 * 3.0).total_cmp(&(b.1.0 + b.1.1 * 3.0))).filter(|_| down != 0.0);
    near.or_else(round).map(|o| o.0)
}

/// Scrolls so that this line is in view.
pub fn reveal(all: &[Line], spot: Spot, hands: &mut Hands) {
    let Some(i) = all.iter().position(|l| l.spot == spot) else { return };
    let Some(b) = all[..i].iter().rev().find(|b| b.scroll.is_some() && b.to > i) else { return };
    let (Some([full, seen, now]), [_, top, _, high]) = (b.scroll, all[i].at) else { return };
    let clip = [all[i].clip[1], all[i].clip[3]];
    let by = (top - clip[0]).min(0.0) + (top + high - clip[1]).max(0.0);
    hands.scroll_to(b.spot.0, (now + by).clamp(0.0, (full - seen).max(0.0)));
}

/// The color of a text as it is on the screen.
pub fn seen(color: u32) -> [f32; 4] {
    let part = |by: u32| (color >> by & 255) as f32 / 255.0;
    [part(16), part(8), part(0), 1.0]
}

fn clear([r, g, b, a]: [f32; 4], much: f32) -> [f32; 4] {
    [r, g, b, a * much]
}

/// The box behind menus and everything else that stands over the game.
pub fn panel(game: &Game, at: [f32; 4], flat: &mut Flat) {
    let (t, d) = (&game.theme, flat.dot);
    let round = t.round.map_or(8.0, |r| r * 1.6) * d;
    flat.shade(at, round, 0.5);
    flat.round(at, round, t.fill.unwrap_or(PANEL));
    flat.frame(at, round, t.border.unwrap_or([1.0, 1.0, 1.0, 0.16]));
}

/// With `waits`, all but the menu is darker, because nothing else counts now.
pub fn draw(scene: &Scene, all: &[Line], hands: &Hands, waits: bool, flat: &mut Flat) {
    let (theme, whole, dot) = (&scene.game.theme, flat.clip, flat.dot);
    let bright = theme.light.unwrap_or(LIGHT);
    let first = all.iter().position(|l| l.hud.at == "menu" && !l.hud.within);
    let dark = all.iter().position(|l| l.hud.menu.is_some()).filter(|_| waits);
    let mut began = Vec::new();
    for (i, l) in all.iter().enumerate() {
        let (h, [x, y, w, tall], d, style) = (l.hud, l.at, l.dot, &l.hud.style);
        if dark == Some(i) {
            (flat.seen, flat.clip) = (1.0, whole);
            flat.rect(0.0, 0.0, whole[2], whole[3], [0.01, 0.01, 0.03, 0.42]);
        }
        if first == Some(i) {
            let more = AROUND * dot;
            let end = all.iter().filter(|l| l.hud.at == "menu" && !l.hud.within).map(|l| l.at[1] + l.at[3]).fold(0.0, f32::max);
            (flat.seen, flat.clip) = (1.0, whole);
            panel(scene.game, [x - more, y - more, w + 2.0 * more, end - y + 2.0 * more], flat);
        }
        began.push(flat.rects.len());
        // What is scrolled away is not even worked out.
        if y > l.clip[3] || y + tall < l.clip[1] {
            continue;
        }
        (flat.seen, flat.clip, flat.dot) = (l.seen, l.clip, d);
        let space = Space { scene, flat, hands, dot: d, upright: whole[2] < whole[3] };
        let (pad, t, rows, picture) = (space.pad(h)[0], space.letters(h), space.line(l, w).0, space.picture(l));
        let long = rows.iter().map(|r| space.width(r, t)).fold(0.0, f32::max);
        let area = control(l, scene, flat);
        let color = seen(h.color);
        let lit = hands.light == Some(l.spot) && h.pressed();
        let chosen = h.sets.as_ref().is_some_and(|s| matches!(s.how, How::Pick(_)) && s.now(scene.values) == l.spot.1);
        // A menu is a box already.
        let root = !h.within && h.at != "menu";
        if root || h.plate() {
            let round = style.round.or(theme.round).unwrap_or(if h.form == Form::Line { 4.0 } else { 6.0 }) * d;
            let usual = match (h.pressed(), root) {
                (true, false) => PRESSED,
                (true, true) => PLATE,
                (false, true) if h.form != Form::Line && style.fill.is_none() => theme.fill.unwrap_or(PANEL),
                (false, true) => theme.fill.unwrap_or(PLATE),
                _ => [0.0; 4],
            };
            if root && h.form != Form::Line && style.fill.is_none_or(|f| f[3] > 0.5) {
                flat.shade(l.at, round, 0.4);
            }
            flat.round(l.at, round, style.fill.unwrap_or(usual));
            if chosen || lit {
                flat.round(
                    l.at,
                    round,
                    clear(
                        bright,
                        if lit && h.button.is_some() {
                            0.75
                        } else if chosen {
                            0.34
                        } else {
                            0.1
                        },
                    ),
                );
            }
            let edge = if lit || chosen {
                Some(clear(bright, if lit { 0.95 } else { 0.3 }))
            } else {
                let usual = if h.button.is_some() { 0.34 } else { 0.16 };
                style.border.or(theme.border).or((root || h.button.is_some()).then(|| clear(color, usual)))
            };
            if let Some(edge) = edge {
                flat.frame(l.at, round, edge);
            }
        }
        if let Some([full, high, down]) = l.scroll.filter(|s| s[0] > s[1]) {
            let [px, py] = Space { scene, flat, hands, dot: d, upright: whole[2] < whole[3] }.pad(h);
            let (left, top) = (x + w - px - 2.5 * d, y + py);
            flat.round([left, top, 2.5 * d, high], 1.25 * d, [1.0, 1.0, 1.0, 0.08]);
            let part = (high * high / full).max(10.0 * d).min(high);
            flat.round([left, top + (high - part) * down / (full - high), 2.5 * d, part], 1.25 * d, [1.0, 1.0, 1.0, 0.4]);
        }
        if h.form != Form::Line {
            continue;
        }
        let free = (w - 2.0 * pad - picture[0] - long).max(0.0);
        let mut from = x + pad + if h.control() { 0.0 } else { free * l.align };
        if let (Some(i), [wide, size]) = (l.picture, picture) {
            let wide = wide - if l.text.is_empty() && !h.control() { 0.0 } else { PAD * d };
            let round = style.round.filter(|_| !h.plate()).unwrap_or(0.0) * d;
            flat.picture([from.round(), (y + (tall - size) / 2.0).round(), wide.round(), size.round()], round, i, [1.0; 4]);
            from += picture[0];
        }
        flat.dot = t;
        let high = (7.0 + rows.len().saturating_sub(1) as f32 * HIGH) * t;
        for (n, row) in rows.iter().enumerate() {
            // Broken text has its rows on the same side.
            let left = from + if h.control() { 0.0 } else { (long - flat.width(row)) * l.align };
            flat.text(left, y + (tall - high) / 2.0 + n as f32 * HIGH * t, row, color);
        }
        flat.dot = d;
        let [cx, _, cw, _] = area;
        let bar = |flat: &mut Flat, high: f32, full: f32, color: [f32; 4]| {
            let (at, high) = (y + (tall - high * d) / 2.0, high * d);
            flat.round([cx, at, cw, high], high / 2.0, [1.0, 1.0, 1.0, 0.18]);
            if full > 0.0 {
                flat.round([cx, at, (cw * full).max(high), high], high / 2.0, color);
            }
        };
        if let Some((field, of)) = h.bar {
            let full = (number(scene.values.get(field)) as f32 / of).clamp(0.0, 1.0);
            // Red when little is left.
            bar(flat, 6.0, full, if full > 0.3 { color } else { [1.0, 0.35, 0.25, 1.0] });
        }
        let Some(sets) = &h.sets else { continue };
        let (now, many) = (sets.now(scene.values), sets.many(scene.values).max(2));
        match &sets.how {
            How::Slide(_) => {
                let (part, knob) = (now as f32 / (many - 1) as f32, 9.0 * d);
                let middle = cx + knob / 2.0 + (cw - knob) * part;
                bar(flat, 4.0, (middle - cx) / cw, bright);
                let at = [middle - knob / 2.0, y + (tall - knob) / 2.0, knob, knob];
                flat.shade([at[0] + 3.0 * d, at[1] + 2.0 * d, knob - 6.0 * d, knob - 6.0 * d], knob, 0.35);
                flat.round(at, knob, [1.0; 4]);
            }
            How::Switch => {
                let (at, high) = (y + (tall - 11.0 * d) / 2.0, 11.0 * d);
                flat.round([cx, at, cw, high], high, if now == 1 { bright } else { [1.0, 1.0, 1.0, 0.2] });
                let left = if now == 1 { cx + cw - high } else { cx };
                flat.round([left + 1.5 * d, at + 1.5 * d, 8.0 * d, 8.0 * d], high, [1.0; 4]);
            }
            How::Choice(all) => {
                let text = all.get(now as usize).map_or("", String::as_str);
                flat.dot = t;
                let (top, wide) = (y + (tall - 7.0 * t) / 2.0, flat.width(text));
                flat.text(cx + (cw - wide) / 2.0, top, text, color);
                let arrow = flat.width("<");
                flat.text(cx + d, top, "<", clear(color, 0.6));
                flat.text(cx + cw - arrow - d, top, ">", clear(color, 0.6));
            }
            How::Pick(_) => {}
        }
    }
    began.push(flat.rects.len());
    (flat.seen, flat.clip, flat.dot) = (1.0, whole, dot);
    for (i, l) in all.iter().enumerate().filter(|(_, l)| l.hud.style.pops) {
        let Some(part) = scene.since(l.spot).map(|s| 1.0 - s * 60.0 / POP).filter(|p| *p > 0.0) else { continue };
        let (large, [x, y, w, h]) = (1.0 + 0.3 * part * part, l.at);
        let middle = [x + w / 2.0, y + h / 2.0];
        for r in &mut flat.rects[began[i]..began[l.to.max(i + 1)]] {
            [0, 1].into_iter().for_each(|n| r.at[n] = middle[n] + (r.at[n] - middle[n]) * large);
            (r.at[2], r.at[3], r.form[0]) = (r.at[2] * large, r.at[3] * large, r.form[0] * large);
            // A picture keeps its number there.
            r.form[1] *= if r.form[1] > 0.0 { large } else { 1.0 };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::Keys;
    use crate::sim::Sim;
    use std::rc::Rc;

    #[test]
    fn a_long_list_pushes_no_button_off_the_screen() {
        let json = r#"{ "smolengine": 1, "name": "T", "controls": { "leave": "Q" }, "game": { "all": [0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19] },
            "kinds": { "one": { "body": "none" } }, "levels": { "a": [{ "kind": "one", "at": [0, 0, 0] }] },
            "hud": [{ "text": "Bag", "menu": "bag" }, { "text": "n{each}", "each": "all", "menu": "bag" }, { "text": "Leave", "button": "leave", "menu": "bag" }] }"#;
        let game = Rc::new(Game::parse(json, r#"fn one_start(g, me) { menu("bag", true); }"#).unwrap());
        let s = Sim::new(&game, 1, 0).unwrap();
        s.step(Keys::default()).unwrap();
        for (size, some) in [((1280, 720), true), ((400, 300), true), ((1280, 4000), false)] {
            let w = s.world();
            let scene = Scene::new(&game, &w);
            let all = places(&scene, size, false, &Hands::default());
            let (first, last) = (&all[0], &all[all.len() - 1]);
            assert!(first.at[1] > 0.0 && last.at[1] + last.at[3] < size.1 as f32 && last.text == "Leave", "{size:?}");
            let more = &all[all.len() - 2];
            assert_eq!(more.text, if some { format!("... {} more", 20 - (all.len() - 3)) } else { "n19".into() });
        }
    }

    /// A game with one thing, and with this among the rest of game.json.
    fn game(kind: &str, at: &str, rest: &str, rules: &str) -> Rc<Game> {
        let json = format!(
            r#"{{ "smolengine": 1, "name": "T", "look": {{ "camera": [0, 0, 10] }}, "kinds": {{ "one": {{ "body": "none", "shape": "box 1 1 1"{kind} }} }},
            "levels": {{ "a": [{{ "kind": "one", "at": {at} }}] }}, {rest} }}"#
        );
        let file = std::fs::read("docs/games.png").unwrap();
        Rc::new(Game::open(&json, rules, &|_| Ok(file.clone())).unwrap_or_else(|e| panic!("{e:#?}")))
    }

    #[test]
    fn the_bag_of_the_guide_fits_every_screen() {
        let guide = include_str!("../guide/look.md").split("### Boxes").nth(1).unwrap();
        let part = guide.split("```").nth(1).unwrap().trim_start_matches("json");
        let text = "Somebody scratched a small star into it, and nobody knows why. ".repeat(3);
        let bag =
            (0..30).map(|i| format!(r#"{{ "name": "Señor Iglesias' key {i}", "icon": "key", "count": {i}, "text": "{text}" }}"#));
        let bag = bag.collect::<Vec<_>>().join(", ");
        let rest = format!(r#""controls": {{ "apply": "F", "close": "Q" }}, "game": {{ "chosen": 1, "bag": [{bag}] }}, {part}"#);
        let game = game(
            "",
            "[0, 0, 0]",
            &rest,
            r#"fn one_start(g, me) { menu("bag", true); } fn one_tick(g, me) { if pressed("close") { menu(""); } }"#,
        );
        crate::run::check_game(&game, &[]).unwrap();
        let sim = Sim::new(&game, 1, 0).unwrap();
        sim.step(Keys::default()).unwrap();
        let w = sim.world();
        for size in [(1280, 720), (400, 800), (2560, 1080), (320, 240)] {
            let all = places(&Scene::new(&game, &w), size, false, &Hands::default());
            let within = |a: [f32; 4], b: [f32; 4], n: usize| a[n] >= b[n] - 1.0 && a[n] + a[n + 2] <= b[n] + b[n + 2] + 1.0;
            assert!((0..2).all(|n| within(all[0].at, [0.0, 0.0, size.0 as f32, size.1 as f32], n)), "{size:?} {:?}", all[0].at);
            for (i, l) in all.iter().enumerate() {
                let (mut j, mut before) = (i + 1, Vec::<[f32; 4]>::new());
                while j < l.to {
                    let c = all[j].at;
                    assert!(
                        within(c, l.at, 0) && (within(c, l.at, 1) || l.scroll.is_some()),
                        "{size:?}: {} {c:?} in {:?}",
                        all[j].text,
                        l.at
                    );
                    let hits = |b: &[f32; 4]| (0..2).all(|n| c[n] + 1.0 < b[n] + b[n + 2] && b[n] + 1.0 < c[n] + c[n + 2]);
                    assert!(!before.iter().any(hits), "{size:?}: {} {c:?} lies on another one", all[j].text);
                    before.push(c);
                    j = all[j].to.max(j + 1);
                }
            }
            assert!(all.iter().any(|l| l.scroll.is_some()) && all.iter().filter(|l| l.text.contains("star")).count() == 1);
        }
    }

    #[test]
    fn a_line_grows_or_goes_when_it_changes_and_the_world_stays_the_same() {
        let run = |more: &str| {
            let hud = format!(r#""game": {{ "n": 0 }}, "hud": [{{ "text": "n {{n}}"{more} }}]"#);
            let game = game("", "[0, 0, 0]", &hud, "fn one_tick(g, me) { if tick() == 20 { g.n += 1; } }");
            let sim = Sim::new(&game, 1, 0).unwrap();
            let high = |_| {
                sim.step(Keys::default()).unwrap();
                let (w, mut flat, hands) = (sim.world(), Flat::new((640, 360), false), Hands::default());
                let scene = Scene::new(&game, &w);
                draw(&scene, &places(&scene, (640, 360), false, &hands), &hands, false, &mut flat);
                flat.rects.iter().map(|r| r.at[3]).fold(0.0, f32::max)
            };
            let all: Vec<f32> = (0..90).map(high).collect();
            (all, sim.world().hash())
        };
        let (usual, hash) = run("");
        let (pops, same) = run(r#", "pops": true"#);
        assert!(pops[10] == usual[10] && pops.iter().any(|h| *h > usual[10] * 1.1) && pops[89] == usual[89] && same == hash);
        let (fades, same) = run(r#", "fades": 0.5"#);
        assert!(fades[10] == 0.0 && fades[25] == usual[25] && fades[89] == 0.0 && same == hash, "{fades:?}");
    }

    #[test]
    fn a_label_stands_above_its_thing_while_it_is_near() {
        // The camera looks at the middle between the two.
        let at = r#"[-3, 0, 0] }, { "kind": "one", "at": [3, 0, 0]"#;
        let boxes = |far: u32| {
            let label =
                format!(r#", "fields": {{ "life": 3 }}, "label": {{ "text": "Wolf", "bar": "life", "of": 5, "far": {far} }}"#);
            let game = game(&label, at, r#""game": {}"#, "");
            let (sim, mut shapes) = (Sim::new(&game, 1, 0).unwrap(), crate::picture::Shapes::new(&game));
            crate::picture::Picture::new(&game, &mut shapes, &sim.world(), (640, 360), &crate::picture::Extra::default()).rects
        };
        let near = boxes(5);
        assert!(near.iter().all(|r| r[1] < 180.0 && (r[0] - 320.0).abs() > 20.0), "{near:?}");
        assert!([-1.0, 1.0].iter().all(|side| near.iter().filter(|r| (r[0] - 320.0) * side > 0.0).count() >= 6), "{near:?}");
        assert!(boxes(1).is_empty(), "too far away");
    }
}
