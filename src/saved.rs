//! What stays when a game is closed: the fields of `game` that `saved` in game.json names, as a small piece of JSON. Rules know
//! nothing about it. The values are put in before the first tick, like the seed, so the same keys still give the same world.

use crate::world::{Game, Reader, Value, unknown};
use serde_json::{Map, Value as Json};

/// The most bytes. They also go to a second computer, in one line with what else it has to know.
pub const LONGEST: usize = 16 << 10;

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

/// Both, where the newer ones count. A field that game.json does not name for a while is not lost.
pub fn join(old: &str, new: &str) -> String {
    let read = |t: &str| serde_json::from_str::<Map<String, Json>>(t).unwrap_or_default();
    let mut all = read(old);
    all.extend(read(new));
    Json::Object(all).to_string()
}

/// Puts kept values into the fields of a game that begins. What does not fit it any more stays as game.json says, and is told.
pub fn put(game: &Game, text: &str, values: &mut [Value]) -> Vec<String> {
    let (mut r, root) = match Reader::open("saved", text) {
        Ok(all) => all,
        Err(e) => return e,
    };
    let names = || game.saved.iter().map(|i| game.fields[*i].0.as_str());
    for (name, v) in &root {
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
