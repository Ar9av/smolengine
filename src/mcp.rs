//! The same commands for agents that speak MCP: one JSON message a line, in and out. No network.

use crate::Out;
use serde_json::{Value as Json, json};
use std::io::{BufRead, Read, Write};
use std::sync::mpsc;
use std::time::Duration;

/// Runs what would be typed on the command line.
pub type Run = fn(&[String], &mut Out) -> Result<bool, Vec<String>>;

/// The newest is offered to a client that asks for one we do not know.
const VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2024-11-05"];

/// The longest message.
const LONGEST: u64 = 1 << 20;
/// Many clients give up after a minute, and then do not learn why.
const PATIENCE: Duration = Duration::from_secs(55);

const START: &str = "Smolengine makes small 3D games from a folder of text. Call guide first: it is one page and all you need. \
Then write the files yourself, use check to find mistakes, and play to see what happens.";

fn tools() -> Json {
    let text = |about: &str| json!({ "type": "string", "description": about });
    let texts = |about: &str| json!({ "type": "array", "items": { "type": "string" }, "description": about });
    let whole = |about: &str| json!({ "type": "integer", "description": about });
    let yes = |about: &str| json!({ "type": "boolean", "description": about });
    let folder = text("Full path of the folder with game.json and game.rhai");
    json!([
        { "name": "guide", "description": "How to write a game, on one page.",
          "inputSchema": { "type": "object", "properties": {
            "topic": { "type": "string", "enum": ["look", "world", "physics", "move", "feel"], "description": "Leave out for the main page" } } },
          "annotations": { "readOnlyHint": true } },
        { "name": "check", "description": "Finds mistakes in a game without playing it.",
          "inputSchema": { "type": "object", "properties": { "folder": folder }, "required": ["folder"] },
          "annotations": { "readOnlyHint": true } },
        { "name": "play", "description": "Plays a game without a window and says what happened. With only a folder, runs all its saved plays.",
          "inputSchema": { "type": "object", "required": ["folder"], "properties": {
            "folder": folder,
            "input": text("Keys, like \"hold right 3s; tap jump 45\", or the name of a saved play"),
            "find": texts("Instead of input: search for keys that make these true in turn, like [\"score == 1\", \"won\"]"),
            "save": text("With find: keep the keys as this play"),
            "from": text("With find: press this first"),
            "until": texts("Stop when these became true in turn; fails if they never do"),
            "while": text("Must stay true all the time"),
            "expect": texts("Must be true at the end"),
            "film": yes("Also give a picture of six moments"),
            "at": { "type": "array", "items": { "type": "integer" }, "description": "Film these ticks instead" },
            "labels": yes("Names in the film"),
            "why": texts("Say which rule changed these and when, like [\"score\", \"player.vy\"]"),
            "stop": text("Show the line that first makes this true, like \"player.hp < 1\", with its values, its callers and the last changes; also a line (\"42\", \"42 if speed > 3\"), a rule (\"bat_touch\"), \"tick 90\" or \"mistake\""),
            "go": text("With stop: go on or back from there and show that too, like \"back line 3, line, rule, tick 10, next\""),
            "vary": { "type": "object", "additionalProperties": { "type": "array" },
                "description": "Play with other values and compare, like {\"player.jump\": [1.2, 1.6], \"seed\": [1, 2, 3]}" },
            "feel": yes("Say how late keys are seen, and what happens without sound or effect"),
            "cost": yes("Say how many script steps each rule takes"),
            "level": text("Start in this level"),
            "seed": whole("For random()"),
            "ticks": whole("The most to run; 60 are a second") } } }
    ])
}

/// What would be typed on the command line for a call.
fn typed(tool: &str, a: &Json) -> Result<Vec<String>, String> {
    let known = tools();
    let schema =
        known.as_array().into_iter().flatten().find(|t| t["name"] == tool).ok_or(format!("there is no tool \"{tool}\""))?;
    let known = &schema["inputSchema"]["properties"];
    let empty = serde_json::Map::new();
    let given = a.as_object().unwrap_or(&empty);
    if let Some(odd) = given.keys().find(|k| known[k.as_str()].is_null()) {
        let names = known.as_object().into_iter().flat_map(|k| k.keys()).map(String::as_str);
        return Err(smolengine::world::unknown("argument", odd, names));
    }
    let mut out = vec![if a["find"].is_null() { tool } else { "find" }.to_string()];
    let mut word = |name: &str, needed: bool| match a[name].as_str() {
        Some(w) if w.starts_with("--") => Err(format!("{name} cannot begin with --")),
        Some(w) => {
            out.push(w.to_string());
            Ok(())
        }
        None if needed || !a[name].is_null() => Err(format!("{name} must be text")),
        None => Ok(()),
    };
    if tool == "guide" {
        word("topic", false)?;
        return Ok(out);
    }
    word("folder", true)?;
    if a["find"].is_null() {
        word("input", false)?;
    }
    // For JSON, 60.0 is a whole number too.
    let plain = |v: &Json| match v.as_f64().filter(|n| n.fract() == 0.0 && n.abs() < 1e15) {
        Some(n) => format!("{n:.0}"),
        None => v.as_str().map_or_else(|| v.to_string(), str::to_string),
    };
    // One value where a list belongs is clear enough.
    let list = |v: &Json| v.as_array().cloned().unwrap_or_else(|| vec![v.clone()]).iter().map(plain).collect::<Vec<_>>();
    for (name, v) in given.iter().filter(|(_, v)| !v.is_null()) {
        let mut option = |value: String| out.extend([format!("--{name}"), value]);
        match name.as_str() {
            "folder" => {}
            "input" if a["find"].is_null() => {}
            "input" => return Err("give input or find, not both; keys to press before a search go in from".into()),
            "find" => out.extend(list(v)),
            "until" | "expect" | "why" => list(v).into_iter().for_each(option),
            "at" => option(list(v).join(",")),
            "vary" => {
                let changes = v.as_object().ok_or("vary must be like {\"player.jump\": [1.2, 1.6]}")?;
                changes.iter().for_each(|(k, v)| option(format!("{k}={}", if v.is_array() { v.clone() } else { json!([v]) })));
            }
            "labels" | "feel" | "cost" | "film" if !v.is_boolean() => return Err(format!("{name} must be true or false")),
            "film" if v == true => option("film.png".into()),
            "labels" | "feel" | "cost" if v == true => out.push(format!("--{name}")),
            "labels" | "feel" | "cost" | "film" => {}
            _ => option(plain(v)),
        }
    }
    Ok(out)
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let n = three.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - three.len()));
        (0..4).for_each(|i| out.push(if i <= three.len() { LETTERS[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' }));
    }
    out
}

fn call(run: Run, params: &Json) -> Json {
    let mut out = Out { keep: true, ..Out::default() };
    let tool = params["name"].as_str().unwrap_or("");
    let done = typed(tool, &params["arguments"]).map_err(|e| vec![e]).and_then(|args| run(&args, &mut out));
    let good = done.unwrap_or_else(|mistakes| {
        mistakes.iter().for_each(|m| out.say(m));
        false
    });
    let mut content = vec![json!({ "type": "text", "text": out.text.trim_end() })];
    if let Some(png) = out.picture {
        content.push(json!({ "type": "image", "mimeType": "image/png", "data": base64(&png) }));
    }
    json!({ "content": content, "isError": !good })
}

/// A call that took too long, by its tool and arguments, and where its answer will come.
type Busy = Option<((Json, Json), mpsc::Receiver<Json>)>;

/// Does the work aside, so that a game that takes too long does not silence the server. It ends by itself some time later, and
/// its answer is there for who asks the same again.
fn in_time(run: Run, params: &Json, busy: &mut Busy, patience: Duration) -> Json {
    let wrong = |text: &str| json!({ "content": [{ "type": "text", "text": text }], "isError": true });
    let asked = (params["name"].clone(), params["arguments"].clone());
    if asked.0 == "guide" {
        return call(run, params);
    }
    let (answer, late) = match busy.take() {
        Some((before, answer)) if before == asked => (answer, true),
        Some((before, answer)) if matches!(answer.try_recv(), Err(mpsc::TryRecvError::Empty)) => {
            *busy = Some((before, answer));
            return wrong("the call before this one is still at work: wait a little, then ask again");
        }
        _ => {
            let (done, answer) = mpsc::channel();
            let params = params.clone();
            // As much room as the main thread has.
            let work = std::thread::Builder::new().stack_size(8 << 20).spawn(move || drop(done.send(call(run, &params))));
            if work.is_err() {
                return wrong("this computer cannot start another thread");
            }
            (answer, false)
        }
    };
    let Ok(mut said) = answer.recv_timeout(patience) else {
        *busy = Some((asked, answer));
        return wrong(
            "this takes longer than 55 s and goes on: ask exactly the same again for its answer, or ask for less next time",
        );
    };
    if let Some(content) = said["content"].as_array_mut().filter(|_| late) {
        let note = "This is the answer to your earlier call. If you changed files since then, ask once more.";
        content.push(json!({ "type": "text", "text": note }));
    }
    said
}

/// The answer to one line, or nothing when none is wanted.
fn reply(run: Run, line: &[u8], busy: &mut Busy) -> Option<Json> {
    let error = |id: &Json, code: i32, message: &str| json!({ "id": id, "error": { "code": code, "message": message } });
    let Ok(m) = serde_json::from_slice::<Json>(line) else {
        return Some(error(&Json::Null, -32700, "this line is not JSON, or longer than 1 MB"));
    };
    let Some(method) = m["method"].as_str() else {
        // An answer to something that we asked. We never ask, but it is not wrong.
        let answer = m.get("result").or(m.get("error")).is_some();
        return (!answer).then(|| error(&Json::Null, -32600, "this is not a request: it needs a method, and one request a line"));
    };
    // Without an id it is news, not a question.
    let id = m.get("id")?;
    let params = &m["params"];
    let result = match method {
        "initialize" => {
            let version = VERSIONS.iter().find(|v| params["protocolVersion"] == **v).unwrap_or(&VERSIONS[0]);
            json!({ "protocolVersion": version, "capabilities": { "tools": {} }, "instructions": START,
                "serverInfo": { "name": "smolengine", "version": env!("CARGO_PKG_VERSION") } })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" if !tools().as_array().is_some_and(|t| t.iter().any(|t| t["name"] == params["name"])) => {
            return Some(error(id, -32602, &format!("there is no tool {}", params["name"])));
        }
        "tools/call" => in_time(run, params, busy, PATIENCE),
        _ => return Some(error(id, -32601, &format!("there is no method {method}"))),
    };
    Some(json!({ "id": id, "result": result }))
}

/// Answers until the client closes the line.
pub fn serve(run: Run) {
    let (mut from, mut to) = (std::io::stdin().lock(), std::io::stdout().lock());
    let (mut line, mut busy) = (Vec::new(), None);
    loop {
        line.clear();
        if !matches!(from.by_ref().take(LONGEST).read_until(b'\n', &mut line), Ok(1..)) {
            return;
        }
        if line.trim_ascii().is_empty() {
            continue;
        }
        if let Some(mut answer) = reply(run, &line, &mut busy) {
            answer["jsonrpc"] = "2.0".into();
            if writeln!(to, "{answer}").and_then(|()| to.flush()).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_answer_waits_for_who_asks_again() {
        let slow: Run = |args, out| {
            std::thread::sleep(Duration::from_millis(if args[0] == "check" { 400 } else { 0 }));
            out.say(format!("did {}", args[0]));
            Ok(true)
        };
        let ask =
            |tool: &str| json!({ "name": tool, "arguments": if tool == "guide" { json!({}) } else { json!({ "folder": "x" }) } });
        let (mut busy, short) = (None, Duration::from_millis(50));
        let mut said = |tool: &str, time| in_time(slow, &ask(tool), &mut busy, time).to_string();
        assert!(said("check", short).contains("ask exactly the same again"));
        assert!(said("play", short).contains("still at work"));
        assert!(said("guide", short).contains("did guide"));
        let late = said("check", Duration::from_secs(20));
        assert!(late.contains("did check") && late.contains("earlier call"), "{late}");
        assert!(said("play", Duration::from_secs(20)).contains("did play"));
    }

    #[test]
    fn base64_matches_known_texts() {
        for (from, to) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] {
            assert_eq!(super::base64(from.as_bytes()), to);
        }
    }
}
