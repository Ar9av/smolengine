//! What stays when a game is closed.

use smolengine::live::Live;
use smolengine::run::{Play, play};
use smolengine::world::Game;
use std::rc::Rc;

const TICK: f64 = 1.0 / 60.0;
const JSON: &str = r#"{ "smolengine": 1, "name": "T", "controls": { "add": "A" }, "saved": ["coins", "time", "name", "done", "open"],
  "game": { "coins": 0, "lives": 3, "time": 0.0, "name": "", "open": [false, false], "done": false },
  "kinds": { "one": { "body": "none" } }, "levels": { "a": [{ "kind": "one", "at": [0, 0, 0] }] } }"#;
const RULES: &str = r#"fn one_tick(g, me) {
  if pressed("add") { g.coins += 1; g.lives -= 1; g.time += 0.1; g.name = "Ann \"x\""; g.open[1] = true; }
}"#;

/// The fields by name, which is the order that they have.
fn fields(l: &Live) -> String {
    l.sim.world().game.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("|")
}

fn tap(l: &mut Live) {
    l.key("A", true);
    l.advance(TICK);
    l.key("A", false);
    l.advance(TICK);
}

#[test]
fn what_is_saved_stays_and_the_rest_begins_again() {
    let mut l = Live::new(JSON, RULES, None).unwrap();
    l.load("");
    l.advance(TICK);
    assert_eq!(l.saved(), None, "nothing was reached yet");
    tap(&mut l);
    tap(&mut l);
    let kept = l.saved().unwrap();
    assert_eq!(kept, r#"{"coins":2,"done":false,"name":"Ann \"x\"","open":[false,true],"time":0.2}"#);
    assert_eq!(l.saved(), None, "only when it changed");
    l.restart();
    let after = "2|false|3|Ann \"x\"|false, true|0.2";
    assert_eq!(fields(&l), after, "a restart keeps it");
    // Another day.
    let mut l = Live::new(JSON, RULES, None).unwrap();
    l.load(&kept);
    assert_eq!((fields(&l), l.saved()), (after.to_string(), None));
    // While somebody works on the game: a field is new, and one is not saved any more.
    let json = JSON.replace(r#"["coins", "#, r#"["more", "#).replace(r#""coins": 0"#, r#""coins": 0, "more": 7"#);
    l.edit(&json, RULES);
    assert_eq!((l.mistake.as_str(), fields(&l)), ("", "0|false|3|7|Ann \"x\"|false, true|0.2".to_string()));
}

/// What is too long is not written, but starting again does not lose it. Nor does a field that is not named for a while.
#[test]
fn nothing_is_lost_when_it_is_too_long_or_not_named() {
    let json = r#"{ "smolengine": 1, "name": "T", "controls": { "walk": "D" }, "game": { "a": [], "b": [], "coins": 0 },
        "saved": ["a", "b", "coins"], "kinds": { "one": { "body": "none" } }, "levels": { "l": [{ "kind": "one", "at": [0, 0, 0] }] } }"#;
    let rules = r#"fn one_tick(g, me) { let s = "0123456789012345678901234567890123456789012345678901234567890123456789";
        if g.a.len() < 130 { g.a.push(s); } else if g.b.len() < 130 { g.b.push(s); } else { g.coins = 40; } }"#;
    let mut l = Live::new(json, rules, None).unwrap();
    l.load("");
    let mut last = String::new();
    for _ in 0..300 {
        l.advance(1.0 / 60.0);
        last = l.saved().unwrap_or(last);
    }
    let coins = |l: &Live| l.sim.world().game[2].to_string();
    assert!(last.len() > 16_000 && last.len() <= smolengine::saved::LONGEST && coins(&l) == "40");
    l.new_game(2);
    assert!(l.saved().is_none() && coins(&l) == "40");
    // Somebody takes the name out of the list, plays, and puts it back.
    l.edit(&json.replace(r#", "coins"]"#, "]"), "");
    l.advance(0.1);
    assert_eq!(coins(&l), "0");
    l.edit(json, "");
    assert_eq!(coins(&l), "40");
}

#[test]
fn what_does_not_fit_is_left_out() {
    let many = format!(r#"{{"name":"{}"}}"#, "x".repeat(20_000));
    let deep = "[".repeat(9000);
    for text in [
        "",
        "{",
        "[]",
        "null",
        &many,
        &deep,
        r#"{"lives":9,"coins":"many","time":null,"name":4,"open":{"a":1},"done":1,"other":2}"#,
        r#"{"open":[null]}"#,
        r#"{"open":[[1]]}"#,
        r#"{"name":["a"]}"#,
    ] {
        let mut l = Live::new(JSON, RULES, None).unwrap();
        l.load(text);
        l.advance(TICK);
        assert_eq!(fields(&l), "0|false|3||false, false|0", "{text:.60}");
    }
    let mut l = Live::new(JSON, RULES, None).unwrap();
    l.load(r#"{"lives":9,"coins":4}"#);
    assert_eq!(fields(&l), "4|false|3||false, false|0", "the good part counts");
    let wrong = |from: &str, to: &str| Game::parse(&JSON.replacen(from, to, 1), RULES).err().unwrap().join(" ");
    let said = wrong(r#"["coins","#, r#"["coin","#);
    assert!(said.contains("did you mean \"coins\"?"), "{said}");
    let said = wrong(r#""done": false"#, r#""done": null"#);
    assert!(said.contains("things cannot be kept"), "{said}");
}

#[test]
fn a_play_can_begin_with_saved_values() {
    let g = Rc::new(Game::parse(JSON, RULES).unwrap());
    let file = r#"{ "input": "tap add", "expect": ["coins == 11", "lives == 2"], "saved": { "coins": 10 } }"#;
    let p = Play::parse("a.json", file).unwrap();
    let r = play(&g, &p).unwrap();
    assert!(r.failures.is_empty() && r.notes.iter().any(|n| n.contains(r#""coins":11"#)), "{:?} {:?}", r.failures, r.notes);
    assert_eq!(Play::parse("a.json", &p.json()).unwrap().saved, p.saved);
    let wrong = play(&g, &Play { saved: Some(r#"{"lives":1}"#.into()), ..p }).err().unwrap();
    assert!(wrong[0].contains("lives"), "{wrong:?}");
}

/// As the guide says it.
#[test]
fn a_game_goes_on_in_the_last_level() {
    let json = JSON
        .replace(r#""saved": ["#, r#""saved": ["reached", "#)
        .replace(r#""game": {"#, r#""game": { "reached": "","#)
        .replace(r#""kinds": {"#, r#""first": "a", "kinds": { "begin": { "body": "none" }, "#)
        .replace(r#""a": ["#, r#""hall": [{ "kind": "one", "at": [0, 0, 0] }], "a": [{ "kind": "begin", "at": [0, 0, 0] }, "#);
    let rules = r#"fn begin_start(g, me) { if g.reached != "" { level(g.reached); } }
        fn begin_tick(g, me) { if pressed("add") { g.reached = "hall"; level("hall"); } }"#;
    let mut l = Live::new(&json, rules, None).unwrap();
    let name = |l: &Live| l.game.levels[l.sim.world().level].0.clone();
    l.advance(TICK);
    assert_eq!(name(&l), "a");
    tap(&mut l);
    assert_eq!(name(&l), "hall");
    let kept = l.saved().unwrap();
    let mut l = Live::new(&json, rules, None).unwrap();
    l.load(&kept);
    l.advance(TICK);
    assert_eq!((name(&l).as_str(), l.mistake.as_str()), ("hall", ""));
}
