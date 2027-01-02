//! `why`, `vary`, and the agent server, through the program itself.

use serde_json::{Value as Json, json};
use smolengine::pack;
use std::io::Write;
use std::process::{Command, Stdio};

const STARTER: &str = "games/starter";

fn program(args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_smolengine"));
    c.args(args).current_dir(env!("CARGO_MANIFEST_DIR"));
    c
}

/// What it says, and whether it was content.
fn run(args: &[&str]) -> (String, bool) {
    let out = program(args).output().unwrap();
    (String::from_utf8(out.stdout).unwrap() + String::from_utf8(out.stderr).unwrap().as_str(), out.status.success())
}

#[test]
fn why_names_the_rule_and_the_tick() {
    let (said, good) = run(&["play", STARTER, "win", "--why", "score", "--why", "player.vy", "--why", "won", "--why", "need"]);
    assert!(good, "{said}");
    assert!(said.contains("why score: 0 at the start\nwhy score: tick "), "{said}");
    assert!(said.contains(": coin_touch with player at (") && said.contains("from 2 to 3"), "{said}");
    assert!(said.contains(": player_tick: from 0 to ") && said.contains(": movement: from "), "{said}");
    assert!(said.contains(": door_touch with player at (") && said.contains("from false to true"), "{said}");
    assert!(said.contains("why need: nothing changed it in "), "{said}");
    // Looking must not change the play, nor what it costs.
    let last = |s: &str| s.lines().find(|l| l.contains("world hash")).unwrap().to_string();
    assert_eq!(last(&said), last(&run(&["play", STARTER, "win"]).0));
    let (said, good) = run(&["play", STARTER, "win", "--why", "scoer"]);
    assert!(!good && said.contains("did you mean \"score\""), "{said}");
}

/// The table adds up to what the report says anyway, and asking changes nothing.
#[test]
fn cost_counts_the_steps_of_each_rule() {
    let rules = "fn one_tick(g, me) { g.tiny = all(\"one\").len; if tick() == 7 { for i in 0..100 { g.tiny += i; } } }";
    let g = tiny("cost", "", rules);
    let (said, good) = run(&["play", &g, "", "--ticks", "20", "--cost"]);
    assert!(good, "{said}");
    let line = said.lines().find(|l| l.starts_with("cost: one_tick")).unwrap();
    let n: Vec<u64> = line.split_whitespace().skip(2).map_while(|n| n.parse().ok()).collect();
    let worst = said.split("most script steps in one tick: ").nth(1).unwrap().split(',').next().unwrap();
    assert!(n.len() == 3 && n[0] == 20 && n[2].to_string() == worst && n[1] > n[2] && n[2] > 200, "{said}");
    let plain = run(&["play", &g, "", "--ticks", "20"]).0;
    let without: Vec<&str> = said.lines().filter(|l| !l.starts_with("cost: ")).collect();
    assert_eq!(without, plain.lines().collect::<Vec<_>>());
    let (said, _) = run(&["play", "games/starter", "win", "--cost", "--vary", "need=3"]);
    assert!(said.contains("--vary only compares"), "{said}");
}

#[test]
fn vary_compares_every_combination() {
    let (said, good) = run(&["play", STARTER, "win", "--vary", "player.jump=0.2,1.6", "--vary", "need=3,9"]);
    let lines: Vec<&str> = said.lines().collect();
    assert!(good && lines.len() == 5, "{said}");
    assert!(lines[0].starts_with("player.jump  need  result") && lines[0].contains("score"), "{said}");
    assert!(lines[1].starts_with("0.2          3     ") && lines[1].contains("FAILED"), "{said}");
    assert!(lines[3].starts_with("1.6          3     won at tick") && !lines[3].contains("FAILED"), "{said}");
    assert!(lines[4].starts_with("1.6          9     ") && !lines[4].contains("won at"), "{said}");
    for (bad, says) in [
        ("plyer.jump=1,2", "did you mean \"player\""),
        ("player.jump", "should be like"),
        ("game.scoer=1", "did you mean \"score\""),
        ("player.bdy=1,2", "did you mean \"body\""),
        ("graviti=1,2", "did you mean \"gravity\""),
        (
            "seed=[1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,41,42,43,44,45,46,47,48,49,50,51,52,53,54,55,56,57,58,59,60,61,62,63,64,65]",
            "65 games",
        ),
    ] {
        let (said, good) = run(&["play", STARTER, "win", "--vary", bad]);
        assert!(!good && said.contains(says), "{bad}: {said}");
    }
}

/// A game with these fields and rules for one thing, in a folder of its own.
fn tiny(name: &str, fields: &str, rules: &str) -> String {
    let folder = format!("{}/{name}", env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(&folder).unwrap();
    let json = r#"{ "smolengine": 1, "name": "T", "controls": { "left": "A", "right": "D" }, "game": { "score": 0, "tiny": 0.0 },
      "kinds": { "one": { "body": "moving", "shape": "box 1 1 1", "fields": { FIELDS } } },
      "levels": { "a": [{ "kind": "one", "at": [0, 0, 0] }] } }"#;
    std::fs::write(format!("{folder}/game.json"), json.replace("FIELDS", fields)).unwrap();
    std::fs::write(format!("{folder}/game.rhai"), rules).unwrap();
    folder
}

#[test]
fn small_changes_and_fractions_are_kept() {
    // Rounded to what the report shows, this change would be none.
    let g = tiny("small", "\"speed\": 5.0", "fn one_tick(g, me) { if tick() == 9 { g.tiny += 0.004; } me.x = me.speed / 2; }");
    let (said, _) = run(&["play", &g, "", "--ticks", "20", "--why", "tiny"]);
    assert!(said.contains("why tiny: tick 9: one_tick: from 0 to 0.004"), "{said}");
    // 5 in place of 5.0 would divide as whole numbers do.
    let (said, _) = run(&["play", &g, "", "--ticks", "20", "--vary", "one.speed=5,5.0,6", "--expect", "one.x == 2.5"]);
    let good: Vec<bool> = said.lines().skip(1).map(|l| !l.contains("FAILED")).collect();
    assert_eq!(good, [true, true, false], "{said}");
    let (said, good) = run(&["play", &g, "", "--vary", "one.speed=5", "--vary", "one.speed=6"]);
    assert!(!good && said.contains("is there twice"), "{said}");
}

#[test]
fn find_does_not_take_a_loss_for_a_step() {
    // Left is nearer, but that point also ends the game.
    let rules = "fn one_tick(g, me) { me.vx = (held(\"right\") - held(\"left\")) * 5; if g.score == 1 && me.x > 6 { win(); }
      if g.score == 0 && me.x < -1 { g.score = 1; lose(\"trap\"); } if g.score == 0 && me.x > 4 { g.score = 1; } }";
    let g = tiny("trap", "\"n\": 0", rules);
    let (said, good) = run(&["find", &g, "score == 1", "won"]);
    assert!(good && said.contains("found: won"), "{said}");
    let (said, good) = run(&["find", &g, "score == 1", "lost == \"trap\""]);
    assert!(good && said.contains("found: lost"), "{said}");
}

/// Sends these lines and gives back all answers.
fn talk(lines: &[String]) -> Vec<Json> {
    talk_bytes((lines.join("\n") + "\n").as_bytes())
}

fn talk_bytes(lines: &[u8]) -> Vec<Json> {
    let mut child = program(&["mcp"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(lines).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap().lines().map(|l| serde_json::from_str(l).expect("only messages on stdout")).collect()
}

fn ask(tool: &str, arguments: Json) -> (String, bool, usize) {
    let call = json!({ "jsonrpc": "2.0", "id": "x", "method": "tools/call", "params": { "name": tool, "arguments": arguments } });
    let answers = talk(&[call.to_string()]);
    let r = &answers[0]["result"];
    (r["content"][0]["text"].as_str().unwrap().into(), r["isError"] == false, r["content"].as_array().unwrap().len())
}

#[test]
fn the_server_speaks_the_protocol() {
    let hello = json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } } });
    let answers = talk(&[
        hello.to_string(),
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.into(),
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#.into(),
        "nonsense".into(),
        r#"{"jsonrpc":"2.0","id":2,"method":"resources/list"}"#.into(),
        r#"{"jsonrpc":"2.0","id":3,"method":"ping"}"#.into(),
    ]);
    assert_eq!(answers.len(), 5, "news gets no answer");
    assert!(answers.iter().all(|a| a["jsonrpc"] == "2.0"));
    assert_eq!((&answers[0]["result"]["protocolVersion"], &answers[0]["id"]), (&json!("2025-06-18"), &json!(0)));
    let tools = answers[1]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.iter().map(|t| t["name"].as_str().unwrap()).collect::<Vec<_>>(), ["guide", "check", "play"]);
    // An agent carries this in every request.
    assert!(answers[1].to_string().len() < 4000, "{} letters", answers[1].to_string().len());
    assert_eq!((&answers[2]["error"]["code"], &answers[3]["error"]["code"]), (&json!(-32700), &json!(-32601)));
    assert_eq!(answers[4]["result"], json!({}));
    // Bytes that are not text, too many letters, a batch, and a tool that is not there: the server goes on after each.
    let ping = b"{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"ping\"}\n";
    let wrong = br#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"paly"}}"#;
    let long = [b"\"".to_vec(), vec![b'a'; 1_100_000], b"\"\n".to_vec()].concat();
    let answers = talk_bytes(&[b"\xff\xfe{}\n[{}]\n", &wrong[..], b"\n", &long, ping].concat());
    let codes: Vec<i64> = answers.iter().filter_map(|a| a["error"]["code"].as_i64()).collect();
    assert_eq!(codes, [-32700, -32600, -32602, -32700, -32700]);
    assert_eq!(answers.last().unwrap()["id"], 3);
}

#[test]
fn the_server_plays_like_the_command_line() {
    let folder = json!({ "folder": STARTER });
    assert_eq!(ask("guide", json!({})).0, include_str!("../GUIDE.md").trim_end());
    assert!(ask("guide", json!({ "topic": "feel" })).0.contains("--feel"));
    assert_eq!(ask("check", folder.clone()).0, run(&["check", STARTER]).0.trim_end());
    assert_eq!(ask("play", folder).0, run(&["play", STARTER]).0.trim_end());
    let (said, good, _) =
        ask("play", json!({ "folder": STARTER, "input": "win", "why": ["score"], "feel": true, "labels": false }));
    assert!(good && said.contains("why score: tick") && said.contains("feel: "), "{said}");
    let (said, good, _) =
        ask("play", json!({ "folder": STARTER, "input": "win", "ticks": 600.0, "vary": { "player.jump": [0.2, 1.6] } }));
    assert!(good && said.lines().count() == 3, "{said}");
    let (said, good, _) = ask("play", json!({ "folder": STARTER, "find": "score == 1", "while": "score < 2" }));
    assert!(good && said.contains("keys: "), "{said}");
    // A mistake in a game is an answer, and the server goes on.
    let (said, good, _) = ask("play", json!({ "folder": STARTER, "input": "tap jmup" }));
    assert!(!good && said.contains("did you mean \"jump\""), "{said}");
    for (arguments, says) in [
        (json!({ "folder": STARTER, "untill": "won" }), "did you mean \"until\""),
        (json!({ "input": "" }), "folder must be text"),
        (json!({ "folder": STARTER, "input": "--film" }), "cannot begin with --"),
        (json!({ "folder": STARTER, "input": "win", "find": ["won"] }), "not both"),
        (json!({ "folder": "no/such" }), "cannot read"),
    ] {
        let (said, good, _) = ask("play", arguments);
        assert!(!good && said.contains(says), "{said}");
    }
    if cfg!(target_os = "macos") {
        let (said, good, parts) = ask("play", json!({ "folder": STARTER, "input": "win", "film": true, "at": [10, 60] }));
        assert!(good && parts == 2 && said.contains("filmed ticks [10, 60]"), "{said}");
    }
}

/// A game can come from anybody, so its links must not lead out of its folder, nor to something without an end.
#[cfg(unix)]
#[test]
fn links_do_not_lead_out_of_the_folder() {
    let folder = concat!(env!("CARGO_TARGET_TMPDIR"), "/links");
    let _ = std::fs::remove_dir_all(folder);
    std::fs::create_dir_all(format!("{folder}/plays")).unwrap();
    let json = std::fs::read_to_string("games/starter/game.json").unwrap();
    std::fs::write(format!("{folder}/game.json"), json.replace("sine 880>1760 .15", "a.wav")).unwrap();
    std::fs::copy("games/starter/game.rhai", format!("{folder}/game.rhai")).unwrap();
    std::fs::write(concat!(env!("CARGO_TARGET_TMPDIR"), "/outside.json"), "{}").unwrap();
    let link = |to: &str, name: &str| {
        let name = format!("{folder}/{name}");
        let _ = std::fs::remove_file(&name);
        std::os::unix::fs::symlink(to, name).unwrap();
    };
    link("../outside.json", "a.wav");
    let (said, good) = run(&["check", folder]);
    assert!(!good && said.contains("outside the game's folder"), "{said}");
    // A folder stands for everything that is not a plain file. A device without an end could take all memory if this breaks.
    link("plays", "a.wav");
    let (said, good) = run(&["check", folder]);
    assert!(!good && said.contains("it is not a file"), "{said}");
    std::fs::copy("games/starter/game.json", format!("{folder}/game.json")).unwrap();
    link("../../outside.json", "plays/win.txt");
    std::fs::rename(format!("{folder}/plays/win.txt"), format!("{folder}/plays/win.json")).unwrap();
    let (said, good) = run(&["find", folder, "score == 1", "--save", "win"]);
    assert!(!good && said.contains("outside the game's folder"), "{said}");
    // The folder of the plays can be a link too, and so can the rules.
    std::fs::rename(format!("{folder}/plays"), format!("{folder}/old")).unwrap();
    let away = concat!(env!("CARGO_TARGET_TMPDIR"), "/away");
    std::fs::create_dir_all(away).unwrap();
    link("../away", "plays");
    let (said, good) = run(&["find", folder, "score == 1", "--save", "win"]);
    assert!(!good && said.contains("is a link, so nothing is written there"), "{said}");
    assert!(!std::path::Path::new(away).join("win.json").exists());
    link("../outside.json", "game.rhai");
    let (said, good) = run(&["check", folder]);
    assert!(!good && said.contains("outside the game's folder"), "{said}");
}

/// The link holds the game, without what only people need, and it ends every play as before.
#[test]
fn a_link_holds_the_whole_game() {
    let (said, good) = run(&["share", "games/last-light", "--at", "https://example.com/"]);
    assert!(good, "{said}");
    let link = said.lines().find_map(|l| l.strip_prefix("https://example.com/#1")).unwrap();
    assert!(link.len() < 3000 && link.ends_with('e') && !link.contains(['+', '/', '=']), "{said}");
    let (said, good) = run(&["share", "games/last-light"]);
    assert!(good && said.contains("https://smolengine.com/play/#1"), "{said}");
    let (said, good) = run(&["share", "games/last-light", "--at", "example.com"]);
    assert!(!good && said.contains("--at needs"), "{said}");
    for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/games")).unwrap() {
        let folder = entry.unwrap().path();
        let text = |file: &str| std::fs::read_to_string(folder.join(file)).unwrap();
        let (json, rules) = (text("game.json"), text("game.rhai"));
        let (small, few) = (pack::shorter(&json, true), pack::shorter(&rules, false));
        assert!(small.len() < json.len() && few.len() <= rules.len());
        for name in ["win", "lose"] {
            let ends = |json: &str, rules: &str| {
                let load = |file: &str| std::fs::read(folder.join(file)).map_err(|e| e.to_string());
                let game = std::rc::Rc::new(smolengine::world::Game::open(json, rules, &load).unwrap());
                let play = smolengine::run::Play::parse(name, &text(&format!("plays/{name}.json"))).unwrap();
                smolengine::run::play(&game, &play).unwrap().hash
            };
            assert_eq!(ends(&json, &rules), ends(&small, &few), "{folder:?} {name}");
        }
    }
}

fn unzipped(file: &str) -> Vec<u8> {
    miniz_oxide::inflate::decompress_to_vec_zlib(&std::fs::read(file).unwrap()).unwrap()
}

/// For the browser, the folder has the player and the packed game.
#[test]
fn exports_a_page_for_the_browser() {
    let to = concat!(env!("CARGO_TARGET_TMPDIR"), "/page");
    let _ = std::fs::remove_dir_all(to);
    let (said, good) = run(&["export", "games/last-light", to, "--web"]);
    if !good {
        assert!(said.contains("run once: sh "), "{said}");
        return;
    }
    let files = pack::unpack(&unzipped(&format!("{to}/game.bin"))).unwrap();
    assert_eq!(files.keys().collect::<Vec<_>>(), ["game.json", "game.rhai"]);
    let (said, good) = run(&["export", "games/last-light", to, "--web"]);
    assert!(!good && said.contains("is already there"), "{said}");
    // Pictures get smaller for the web, but not those that the world follows from.
    let to = concat!(env!("CARGO_TARGET_TMPDIR"), "/drawn");
    let _ = std::fs::remove_dir_all(to);
    assert!(run(&["export", "tests/drawn", to, "--web"]).1);
    let files = pack::unpack(&unzipped(&format!("{to}/game.bin"))).unwrap();
    for name in ["assets/island.png", "assets/woods.png"] {
        assert!(files[name] == std::fs::read(format!("tests/drawn/{name}")).unwrap(), "{name}");
    }
}

/// The exported folder holds only what the game uses, and nothing that was there is replaced.
#[test]
fn exports_what_the_game_uses() {
    let to = concat!(env!("CARGO_TARGET_TMPDIR"), "/export");
    let _ = std::fs::remove_dir_all(to);
    let (said, good) = run(&["export", "games/last-light", to]);
    if cfg!(target_env = "musl") {
        assert!(!good && said.contains("no graphics"), "{said}");
        return;
    }
    assert!(good, "{said}");
    let mac = cfg!(target_os = "macos");
    let inside = if mac { "Last Light.app/Contents/Resources/game.data" } else { "Last Light/game.data" };
    let mut files: Vec<_> = std::fs::read_dir(format!("{to}/{inside}")).unwrap().map(|f| f.unwrap().file_name()).collect();
    files.sort();
    assert_eq!(files, ["game.json", "game.rhai"]);
    let program = if mac { "Last Light.app/Contents/MacOS/Last Light" } else { "Last Light/Last Light" };
    let program = format!("{to}/{program}{}", std::env::consts::EXE_SUFFIX);
    // With words after it, it is still the whole engine.
    let checked = std::process::Command::new(program).args(["check", &format!("{to}/{inside}")]).output().unwrap();
    assert!(checked.status.success(), "{checked:?}");
    if mac {
        let app = format!("{to}/Last Light.app");
        assert!(Command::new("/usr/bin/codesign").args(["--verify", "--strict", &app]).status().unwrap().success());
    }
    let (said, good) = run(&["export", "games/last-light", to]);
    assert!(!good && said.contains("is already there"), "{said}");
}
