//! What stays when a game is closed: the fields of `game` that `saved` in game.json names, as a small piece of JSON. Rules know
//! nothing about it. The values are put in before the first tick, like the seed, so the same keys still give the same world.
//! Slots are more such pieces, which rules write and read. They are a part of the world, and are kept with the rest.

use crate::world::{Game, Reader, Value, unknown};
use serde_json::{Map, Value as Json};
use std::collections::BTreeMap;

/// The most bytes. They also go to a second computer, in one line with what else it has to know.
pub const LONGEST: usize = 16 << 10;

/// What `save` put away, as `text` writes it.
pub type Slots = BTreeMap<String, String>;
pub const MOST_SLOTS: usize = 8;
const LONGEST_NAME: usize = 40;
/// Comes before the name of a slot, and can be in no name of a field.
const SLOT: char = '@';

/// Nothing for things, because they are gone by then, and for numbers that are none.
fn json(v: &Value) -> Option<Json> {
    Some(match v {
        Value::Bool(b) => (*b).into(),
        Value::Int(n) => (*n).into(),
        Value::Float(n) => serde_json::Number::from_f64(*n)?.into(),
        Value::Text(t) => t.as_str().into(),
        Value::Thing(_) => return None,
        Value::List(all) => Json::Array(all.iter().map(json).collect::<Option<_>>()?),
        Value::Map(all) => Json::Object(all.iter().map(|(k, v)| Some((k.clone(), json(v)?))).collect::<Option<_>>()?),
    })
}

/// The values to keep, like `{"coins":3}`.
pub fn text(game: &Game, values: &[Value]) -> String {
    let all = game.saved.iter().filter_map(|i| Some((game.fields[*i].0.clone(), json(&values[*i])?)));
    Json::Object(all.collect::<Map<_, _>>()).to_string()
}

/// The values and the slots, like `{"coins":3,"@one":{"coins":1}}`.
pub fn all(game: &Game, values: &[Value], slots: &Slots) -> String {
    let mut out = text(game, values);
    for (name, slot) in slots {
        out.pop();
        let comma = if out.len() > 1 { "," } else { "" };
        out += &format!("{comma}{}:{slot}}}", Json::from(format!("{SLOT}{name}")));
    }
    out
}

/// Puts the values into a slot. False when there would be more than can be kept, and then it stays as it was.
pub fn save(game: &Game, values: &[Value], slots: &mut Slots, name: &str) -> Result<bool, String> {
    if name.is_empty() || name.chars().count() > LONGEST_NAME {
        return Err(format!("the name of a slot has 1 to {LONGEST_NAME} letters, like save(\"one\")"));
    }
    if slots.len() >= MOST_SLOTS && !slots.contains_key(name) {
        return Err(format!("there are already {MOST_SLOTS} slots: {}", slots.keys().cloned().collect::<Vec<_>>().join(", ")));
    }
    let before = slots.insert(name.into(), text(game, values));
    let fits = all(game, values, slots).len() <= LONGEST;
    if !fits {
        slots.remove(name);
        slots.extend(before.map(|b| (name.into(), b)));
    }
    Ok(fits)
}

/// Both, where the newer ones count. A field that game.json does not name for a while is not lost.
pub fn join(old: &str, new: &str) -> String {
    let read = |t: &str| serde_json::from_str::<Map<String, Json>>(t).unwrap_or_default();
    let mut all = read(old);
    all.extend(read(new));
    Json::Object(all).to_string()
}

/// Puts kept values into the fields of a game that begins. What does not fit it any more stays as game.json says, and is told.
pub fn put(game: &Game, text: &str, values: &mut [Value], slots: &mut Slots) -> Vec<String> {
    let (mut r, root) = match Reader::open("saved", text) {
        Ok(all) => all,
        Err(e) => return e,
    };
    let names = || game.saved.iter().map(|i| game.fields[*i].0.as_str());
    for (name, v) in &root {
        if let Some(slot) = name.strip_prefix(SLOT) {
            // What is in it is looked at when it is loaded.
            if v.is_object() && slot.chars().count() <= LONGEST_NAME && slots.len() < MOST_SLOTS {
                slots.insert(slot.into(), v.to_string());
            } else {
                r.say(name, format!("is no slot: a map, a name of up to {LONGEST_NAME} letters, and up to {MOST_SLOTS} of them"));
            }
            continue;
        }
        let Some(i) = game.saved.iter().find(|i| game.fields[**i].0 == *name) else {
            r.say(name, unknown("name in the list \"saved\" of game.json", name, names()));
            continue;
        };
        let (before, new) = (r.said.len(), r.value(name, v));
        if let Err(e) = values[*i].accepts(&new) {
            r.say(name, e);
        } else if json(&new).is_none() {
            r.say(name, "things cannot be kept");
        } else if r.said.len() == before {
            values[*i] = new.like(&game.fields[*i].1);
        }
    }
    r.said
}
