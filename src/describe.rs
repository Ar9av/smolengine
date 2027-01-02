//! The world in words, for an agent that cannot see it or does not want to pay for a picture.

use crate::picture::lines;
use crate::play::TICKS_PER_SECOND;
use crate::sim::{Over, Thing, World};
use crate::world::{Body, Game, Value};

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
    let names: Vec<&str> = game.fields.iter().map(|f| f.0.as_str()).collect();
    if !names.is_empty() {
        out += &format!("game: {}\n", pairs(&names, &w.game));
    }
    for (h, text) in lines(game, w) {
        let bar = h.bar.map_or(String::new(), |(field, of)| format!(" (a bar: {} of {of})", w.game[field]));
        let button = h.button.map_or(String::new(), |b| format!(" (a button for {})", game.controls[b].0));
        let picture = h.picture.as_ref().map_or(String::new(), |p| format!(" (with {})", p.0.path));
        out += &format!("on screen, {}: {text}{bar}{button}{picture}\n", h.at);
    }
    // Positions are easier to use from where the player is.
    let hero = w.player(game);
    for (i, kind) in game.kinds.iter().enumerate() {
        let all: Vec<&Thing> = w.alive(i).map(|n| &w.things[n]).collect();
        let parts = || (!kind.solid.is_empty()).then(|| format!(" ({} solid parts)", kind.solid.len()));
        let shape = kind.shape.as_ref().map(|s| format!(" ({s})")).or_else(parts).unwrap_or_default();
        out += &match all.len() {
            0 => format!("{}: none\n", kind.name),
            1 => format!("{}{shape}:", kind.name),
            n => format!("{}{shape}: {n}\n", kind.name),
        };
        let names: Vec<&str> = kind.fields.iter().map(|f| f.0.as_str()).collect();
        for t in all.iter().take(LISTED) {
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
            if !names.is_empty() {
                text += &format!(", {}", pairs(&names, &t.fields));
            }
            out += &format!("{}{text}\n", if all.len() > 1 { " " } else { "" });
        }
        if all.len() > LISTED {
            out += &format!("  and {} more\n", all.len() - LISTED);
        }
    }
    out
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
