//! Plays the same keys with other numbers, all at once, and compares how it ends.

use crate::run::{Play, Report, play};
use crate::world::{Game, unknown};
use serde_json::{Map, Value as Json};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The most games in one table.
const MOST: usize = 64;

/// What to change, and the values to try, such as `player.jump` and 1.2, 1.4, 1.6.
pub type Change = (String, Vec<Json>);

/// Reads `player.jump=1.2,1.4,1.6`. A value with a comma in it needs a list: `look.camera=[[0,4,14],[0,20,1]]`.
pub fn parse(text: &str) -> Result<Change, String> {
    let form = || format!("\"{text}\" should be like player.jump=1.2,1.4,1.6");
    let (name, values) = text.split_once('=').ok_or_else(form)?;
    let values = match serde_json::from_str(values) {
        Ok(Json::Array(list)) => list,
        _ => {
            let one = |v: &str| serde_json::from_str(v.trim()).unwrap_or_else(|_| Json::from(v.trim()));
            values.split(',').map(one).collect()
        }
    };
    if values.is_empty() || name.trim().is_empty() { Err(form()) } else { Ok((name.trim().into(), values)) }
}

/// A field that holds a fraction still does with the value 5, or its rules would begin to round.
fn like(old: &Json, value: &Json) -> Json {
    value.as_i64().filter(|_| old.is_f64()).map_or_else(|| value.clone(), |n| Json::from(n as f64))
}

/// Changes one setting: `gravity`, `need` or `game.need`, `look.fog`, `player.speed`, `coin.shape`, `seed`.
fn set(root: &mut Map<String, Json>, seed: &mut u64, name: &str, value: &Json) -> Result<(), String> {
    let object = |root: &mut Map<String, Json>, key: &str, name: &str| {
        let inner = root.entry(key).or_insert_with(|| Json::Object(Map::new()));
        inner.as_object_mut().map(|o| {
            let value = o.get(name).map_or(value.clone(), |old| like(old, value));
            o.insert(name.into(), value)
        });
    };
    let Some((first, rest)) = name.split_once('.') else {
        if name == "seed" {
            *seed = value.as_u64().ok_or("seed needs whole numbers")?;
        } else if root.get("game").is_some_and(|g| g.get(name).is_some()) {
            object(root, "game", name);
        } else {
            root.insert(name.into(), value.clone());
        }
        return Ok(());
    };
    let kinds = root.get_mut("kinds").and_then(Json::as_object_mut);
    if let Some(kind) = kinds.and_then(|k| k.get_mut(first)).and_then(Json::as_object_mut) {
        let Some(field) = kind.get_mut("fields").and_then(|f| f.get_mut(rest)) else {
            kind.insert(rest.into(), value.clone());
            return Ok(());
        };
        *field = like(field, value);
        // A level can give one thing its own value, which would hide the change.
        let levels = root.get_mut("levels").and_then(Json::as_object_mut);
        for thing in levels.into_iter().flat_map(Map::values_mut).filter_map(Json::as_array_mut).flatten() {
            if thing["kind"] == first && thing.get(rest).is_some() {
                thing[rest] = value.clone();
            }
        }
        return Ok(());
    }
    if first == "game" && root.get("game").is_none_or(|g| g.get(rest).is_none()) {
        let known = root.get("game").and_then(Json::as_object).into_iter().flat_map(Map::keys);
        return Err(unknown("game field", rest, known.map(String::as_str)));
    }
    if !["game", "look", "budget"].contains(&first) {
        let known = root.get("kinds").and_then(Json::as_object).into_iter().flat_map(Map::keys);
        return Err(unknown("kind", first, known.map(String::as_str)));
    }
    object(root, first, rest);
    Ok(())
}

/// Plays once for every combination of the values. The answer is a table, one line for each.
pub fn vary(
    json: &str,
    rules: &str,
    load: &(dyn Fn(&str) -> Result<Vec<u8>, String> + Sync),
    one: &Play,
    changes: &[Change],
) -> Result<String, Vec<String>> {
    let all = changes.iter().map(|c| c.1.len()).try_fold(1usize, |a, n| a.checked_mul(n)).unwrap_or(usize::MAX);
    if all > MOST {
        return Err(vec![format!("vary: these are {all} games, and the limit is {MOST}")]);
    }
    // `score` is short for `game.score`, but `seed` is not a field.
    let full = |c: &Change| if c.0.contains('.') || c.0 == "seed" { c.0.clone() } else { format!("game.{}", c.0) };
    if let Some(twice) = changes.iter().enumerate().find(|(i, c)| changes[..*i].iter().any(|b| full(b) == full(c))) {
        return Err(vec![format!("vary: {} is there twice: write all its values in one list", twice.1.0)]);
    }
    let root: Json = serde_json::from_str(json).map_err(|e| vec![format!("game.json: {e}")])?;
    // The last one changes fastest, as when counting.
    let picked = |mut n: usize| {
        let mut row = vec![&Json::Null; changes.len()];
        for (slot, (_, values)) in row.iter_mut().zip(changes).rev() {
            (*slot, n) = (&values[n % values.len()], n / values.len());
        }
        row
    };
    let run = |n: usize| -> Result<Report, Vec<String>> {
        let (mut root, mut one) = (root.clone(), one.clone());
        let map = root.as_object_mut().ok_or_else(|| vec!["game.json must be an object".to_string()])?;
        for ((name, _), value) in changes.iter().zip(picked(n)) {
            set(map, &mut one.seed, name, value).map_err(|e| vec![format!("vary: {e}")])?;
        }
        play(&Rc::new(Game::open(&root.to_string(), rules, load)?), &one)
    };
    let (next, threads) = (AtomicUsize::new(0), std::thread::available_parallelism().map_or(1, |n| n.get()));
    let mut done: Vec<(usize, Result<Report, Vec<String>>)> = std::thread::scope(|s| {
        let work = || {
            let mut mine = Vec::new();
            loop {
                let n = next.fetch_add(1, Ordering::Relaxed);
                if n >= all {
                    return mine;
                }
                mine.push((n, run(n)));
            }
        };
        let threads: Vec<_> = (0..threads.min(all)).map(|_| s.spawn(work)).collect();
        threads.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
    });
    done.sort_by_key(|d| d.0);
    // A name that is wrong is wrong in every line.
    if done.iter().all(|d| d.1.is_err()) {
        return Err(done.into_iter().find_map(|d| d.1.err()).unwrap_or_default());
    }

    let mut head: Vec<String> = changes.iter().map(|c| c.0.clone()).collect();
    head.push("result".into());
    let good = || done.iter().filter_map(|d| d.1.as_ref().ok());
    // Only what differs is worth a column.
    let first = good().next().map(|r| r.last.clone()).unwrap_or_default();
    let columns: Vec<&String> =
        first.iter().filter(|(n, v)| good().any(|r| !r.last.contains(&(n.clone(), v.clone())))).map(|c| &c.0).collect();
    head.extend(columns.iter().map(|c| c.to_string()));
    let mut table = vec![head];
    for (n, r) in &done {
        let mut row: Vec<String> = picked(*n).iter().map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string)).collect();
        match r {
            Err(e) => row.push(e.first().cloned().unwrap_or_default()),
            Ok(r) => {
                row.push(r.failures.first().map_or_else(|| r.result.clone(), |f| format!("{}, FAILED {f}", r.result)));
                let value = |c: &String| r.last.iter().find(|l| l.0 == *c).map_or(String::new(), |l| l.1.clone());
                row.extend(columns.iter().map(|c| value(c)));
            }
        }
        table.push(row);
    }
    let long = |c: usize| table.iter().filter_map(|r| r.get(c)).map(|v| v.chars().count()).max().unwrap_or(0);
    let wide: Vec<usize> = (0..table[0].len()).map(long).collect();
    let line = |r: &Vec<String>| r.iter().zip(&wide).map(|(v, w)| format!("{v:w$}")).collect::<Vec<_>>().join("  ");
    Ok(table.iter().map(|r| line(r).trim_end().to_string()).collect::<Vec<_>>().join("\n"))
}
