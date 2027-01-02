//! The world in words, for an agent that cannot see it or does not want to pay for a picture.

use crate::hud::lines;
use crate::play::TICKS_PER_SECOND;
use crate::sim::{Over, Thing, World};
use crate::world::{Body, Game, How, Shown, Value};

/// Things listed one by one for each kind. The rest are only counted.
const LISTED: usize = 12;

pub fn describe(game: &Game, w: &World) -> String {
    let state = match &w.over {
        None => "playing".to_string(),
        Some(Over::Won) => "won".to_string(),
        Some(Over::Lost(why)) => format!("lost: {why}"),
    };
    let seconds = f64::from(w.tick) / f64::from(TICKS_PER_SECOND);
    let mut out = format!("tick {} ({seconds:.1} s), level \"{}\", {state}\n", w.tick, game.levels[w.level].0);
    out.extend(fields(game, w).map(|line| line + "\n"));
    for (s, here) in game.spots[w.level].iter().zip(&w.near.spots) {
        let (name, [x, z], is) = (&s.name, s.at, if here.1 { "here" } else { "not here, as nobody is near" });
        out += &format!("{name} at ({x}, {z}): {is}\n");
    }
    for (h, text) in lines(game, w) {
        let bar = h.bar.map_or(String::new(), |(field, of)| format!(" (a bar: {} of {of})", w.game[field]));
        let button = h.button.map_or(String::new(), |b| format!(" (a button for {})", game.controls[b].0));
        let picture = h.picture.as_ref().map_or(String::new(), |p| match &p.0 {
            Shown::One(i) => format!(" (with {})", game.icons[*i].path),
            Shown::Named(name) => format!(" (with the picture {name})"),
        });
        let sets = h.sets.as_ref().map_or(String::new(), |s| {
            let (name, now) = (&game.fields[s.field].0, &w.game[s.field]);
            match &s.how {
                How::Slide([from, to, _]) => format!(" (a slider: {name} is {now}, from {from} to {to})"),
                How::Switch => format!(" (a switch: {name} is {now})"),
                How::Choice(all) => format!(" (a choice: {name} is {now}, of {})", all.join(", ")),
                How::Pick(_) => format!(" (sets {name}, which is {now})"),
            }
        });
        let at = h.menu.map_or(h.at.as_str(), |_| "menu");
        out += &format!("on screen, {at}: {text}{bar}{sets}{button}{picture}\n");
    }
    // Positions are easier to use from where the player is.
    let hero = w.player(game);
    for (i, kind) in game.kinds.iter().enumerate() {
        let all: Vec<&Thing> = w.alive(i).map(|n| &w.things[n]).collect();
        if all.is_empty() && kind.of.is_some() {
            continue;
        }
        let parts = || (!kind.solid.is_empty()).then(|| format!(" ({} solid parts)", kind.solid.len()));
        let shape = kind.shape.as_ref().map(|s| format!(" ({s})")).or_else(parts).unwrap_or_default();
        out += &match all.len() {
            0 => format!("{}: none\n", kind.name),
            1 => format!("{}{shape}:", kind.name),
            n => format!("{}{shape}: {n}\n", kind.name),
        };
        for t in all.iter().take(LISTED) {
            out += &format!("{}{}\n", if all.len() > 1 { " " } else { "" }, one(game, hero, t));
        }
        if all.len() > LISTED {
            out += &format!("  and {} more\n", all.len() - LISTED);
        }
    }
    out
}

/// A thing in one line, after its name.
fn one(game: &Game, hero: Option<&Thing>, t: &Thing) -> String {
    let kind = &game.kinds[t.kind];
    let mut text = format!(" at {}", point(t.at));
    if let Some(h) = hero.filter(|h| h.id != t.id) {
        text += &format!(", {} from {}", point([0, 1, 2].map(|k| t.at[k] - h.at[k])), game.kinds[h.kind].name);
    }
    if t.vel.iter().any(|v| v.abs() > 0.005) {
        text += &format!(", moving {}", point(t.vel));
    }
    if t.turn.abs() > 0.005 {
        text += &format!(", turn {:.0}", t.turn);
    }
    if kind.body == Body::Character {
        text += if t.grounded { ", on the ground" } else { ", in the air" };
    }
    for (item, far) in kind.figure.iter().filter(|_| !t.limp).flat_map(|f| f.misses(&t.motion)) {
        text += &format!(", its other hand does not reach {}: {far:.2} away", game.kinds[item].name);
    }
    if !kind.fields.is_empty() {
        let names: Vec<&str> = kind.fields.iter().map(|f| f.0.as_str()).collect();
        text += &format!(", {}", pairs(&names, &t.fields));
    }
    text
}

/// What one reads in the window while the time stands still: the values of the game, and of one thing.
pub fn stopped(game: &Game, w: &World, which: Option<usize>, back: bool) -> String {
    let keys = if back { "F7: back, F4: one tick, F8: one line, F9: a line back" } else { "F4: one tick" };
    let mut out = format!("tick {}. {keys}, F6: go on\n", w.tick);
    out.extend(fields(game, w).map(|line| line + "\n"));
    match which {
        Some(i) => out += &thing(game, w, i).replacen(" at", ": at", 1),
        None => out += "Point at a thing to see its values",
    }
    out
}

/// The values of the game.
pub fn fields(game: &Game, w: &World) -> Option<String> {
    let names: Vec<&str> = game.fields.iter().map(|f| f.0.as_str()).collect();
    (!names.is_empty()).then(|| format!("game: {}", pairs(&names, &w.game)))
}

/// One thing with its name.
pub fn thing(game: &Game, w: &World, i: usize) -> String {
    format!("{}{}", game.kinds[w.things[i].kind].name, one(game, w.player(game), &w.things[i]))
}

fn pairs(names: &[&str], values: &[Value]) -> String {
    let all: Vec<String> = names.iter().zip(values).map(|(n, v)| format!("{n} {v}")).collect();
    all.join(", ")
}

pub fn point(p: [f32; 3]) -> String {
    // Adding zero turns -0 into 0.
    let [x, y, z] = p.map(|n| (n * 100.0).round() / 100.0 + 0.0);
    format!("({x}, {y}, {z})")
}
