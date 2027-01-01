//! Ways around walls, sight, timers, lists, and things that other things remember.
use smolengine::play::Inputs;
use smolengine::sim::Sim;
use smolengine::world::Game;
use std::rc::Rc;

/// Fields are kept in the order of their names.
const BAG: usize = 0;
const N: usize = 2;

fn open(kinds: &str, things: &str, rules: &str) -> Result<Sim, Vec<String>> {
    let json = format!(
        r#"{{ "smolengine": 1, "name": "test", "controls": {{ "up": "W" }}, "game": {{ "n": 0, "bag": [], "best": null }},
        "kinds": {{ "floor": {{ "shape": "box 60 1 60", "body": "fixed" }}, "wall": {{ "shape": "box 20 3 1", "body": "fixed" }},
          "side": {{ "shape": "box 1 3 20", "body": "fixed" }}, "ramp": {{ "shape": "wedge 4 2 6", "body": "fixed" }},
          "block": {{ "shape": "box 6 2 6", "body": "fixed" }}, "flag": {{}},
          "hero": {{ "shape": "capsule .4 1.6", "body": "character", "fields": {{ "goal": null, "names": ["a", 2], "time": 0 }} }}{kinds} }},
        "levels": {{ "one": [ {{ "kind": "floor", "at": [0, -0.5, 0] }}, {things} ] }} }}"#
    );
    Sim::new(&Rc::new(Game::parse(&json, rules)?), 1, 0)
}

fn sim(things: &str, rules: &str) -> Sim {
    open("", things, rules).unwrap_or_else(|e| panic!("{e:#?}"))
}

fn run(s: &Sim, ticks: u32) {
    for _ in 0..ticks {
        s.step(Inputs::parse("", &[]).unwrap().keys(0)).unwrap();
    }
}

const ROUTE: &str = r#"fn hero_tick(g, me) { if tick() > 0 { g.n = if route(me, nearest(me, "flag"), 5) { 1 } else { 0 }; } }"#;

/// How near the hero (the second thing) comes to the flag (the third), and the answer of `route`.
fn arrives(things: &str, ticks: u32) -> (f32, String) {
    let s = sim(things, ROUTE);
    run(&s, ticks);
    let w = s.world();
    (w.distance(1, 2), w.game[N].to_string())
}

#[test]
fn a_way_leads_around_walls_and_up_ramps() {
    let both = r#"{ "kind": "hero", "at": [0, 0.8, 8] }, { "kind": "flag", "at": [0, 0.8, -8] }"#;
    let (far, found) = arrives(&format!(r#"{both}, {{ "kind": "wall", "at": [0, 1.5, 0] }}"#), 420);
    assert!(far < 0.3 && found == "1", "around a wall: {far} {found}");
    // A room that is open only on the side that looks away.
    let room = r#"{ "kind": "wall", "at": [0, 1.5, 0] }, { "kind": "side", "at": [-10, 1.5, -10] }, { "kind": "side", "at": [10, 1.5, -10] }"#;
    let (far, found) = arrives(&format!("{both}, {room}"), 720);
    assert!(far < 0.3 && found == "1", "into a room: {far} {found}");
    // Up a ramp at the back of a block.
    let up = r#"{ "kind": "hero", "at": [0, 0.8, 9] }, { "kind": "flag", "at": [0, 2.8, 0] },
        { "kind": "block", "at": [0, 1, 0] }, { "kind": "ramp", "at": [0, 1, -6], "turn": 180 }"#;
    let (far, found) = arrives(up, 600);
    assert!(far < 0.4 && found == "1", "up a ramp: {far} {found}");
    // Under a bridge, which it must not take for the ground.
    let under = r#"{ "kind": "hero", "at": [0, 0.8, 12] }, { "kind": "flag", "at": [0, 0.8, -12] }, { "kind": "wall", "at": [0, 4, 0] },
        { "kind": "side", "at": [-10.5, 1.5, 0] }, { "kind": "side", "at": [10.5, 1.5, 0] }"#;
    let (far, found) = arrives(under, 330);
    assert!(far < 0.3 && found == "1", "under a bridge: {far} {found}");
}

#[test]
fn without_a_way_it_goes_as_near_as_it_can() {
    let shut = r#"{ "kind": "hero", "at": [0, 0.8, 8] }, { "kind": "flag", "at": [0, 0.8, -8] }, { "kind": "wall", "at": [0, 1.5, 0] },
        { "kind": "side", "at": [-10, 1.5, -10] }, { "kind": "side", "at": [10, 1.5, -10] }, { "kind": "wall", "at": [0, 1.5, -20] }"#;
    let s = sim(shut, ROUTE);
    run(&s, 300);
    let (at, found) = (s.world().things[1].at, s.world().game[N].to_string());
    assert!(found == "0" && at[2] < 2.0 && at[2] > 0.5, "{at:?} {found}");
    let then = s.snapshot();
    run(&s, 100);
    let hash = s.world().hash();
    s.restore(&then);
    run(&s, 100);
    assert_eq!(s.world().hash(), hash);
}

#[test]
fn nobody_walks_off_an_edge_to_get_there() {
    let edge = r#"{ "kind": "hero", "at": [0, 0.8, 28] }, { "kind": "flag", "at": [0, 0.8, 40] }"#;
    let s = sim(edge, ROUTE);
    run(&s, 300);
    assert!(s.world().things[1].at[1] > 0.7);
}

#[test]
fn a_crowd_takes_turns_to_look_for_a_way() {
    let walls = r#"{ "kind": "wall", "at": [0, 1.5, 4] }, { "kind": "side", "at": [-10, 1.5, -6] }, { "kind": "side", "at": [10, 1.5, -6] }"#;
    let heroes: Vec<String> =
        (0..40).map(|i| format!(r#", {{ "kind": "hero", "at": [{}, 0.8, {}] }}"#, i % 10 * 2 - 9, i / 10 * 2 + 8)).collect();
    let things = format!(r#"{{ "kind": "flag", "at": [0, 0.8, 0] }}, {walls}{}"#, heroes.concat());
    let s = sim(&things, r#"fn hero_tick(g, me) { route(me, nearest(me, "flag"), 6); }"#);
    let mut most = 0;
    for _ in 0..800 {
        run(&s, 1);
        most = most.max(s.shared.steps.get());
    }
    assert!(most < 40_000, "{most} steps in one tick");
    let w = s.world();
    let inside = w.things.iter().filter(|t| t.at[2] < 3.5 && t.at[0].abs() < 9.5 && t.at[2] > -16.0).count();
    assert!(inside >= 38, "only {inside} came in");
}

#[test]
fn sight_ends_at_walls_and_at_the_side() {
    let things = r#"{ "kind": "hero", "at": [0, 0.8, 8] }, { "kind": "flag", "at": [0, 0.8, 2] }, { "kind": "wall", "at": [0, 1.5, 0] }, { "kind": "flag", "at": [0, 0.8, -8] }"#;
    let rules = r#"fn hero_tick(g, me) {
        let all = all("flag");
        g.bag = [sees(me, all[0]), sees(me, all[1]), sees(me, all[0], 90)];
        me.turn += 180;
    }"#;
    let s = sim(things, rules);
    run(&s, 1);
    assert_eq!(s.world().game[BAG].to_string(), "true, false, false", "it looks the other way");
    run(&s, 1);
    assert_eq!(s.world().game[BAG].to_string(), "true, false, true");
}

#[test]
fn probes_measure_and_a_look_around_sorts() {
    let things = r#"{ "kind": "hero", "at": [0, 3, 0] }, { "kind": "flag", "at": [5, 3, 0] }, { "kind": "flag", "at": [-2, 3, 0] },
        { "kind": "flag", "at": [9, 3, 0] }, { "kind": "ramp", "at": [0, 1, -8] }, { "kind": "flag", "at": [2, 3, 0] }"#;
    let rules = r#"fn hero_start(g, me) {
        let down = probe(me, 0, -9, 0);
        let slope = probe(me, 0, -4, -8);
        g.bag = [down.thing.kind, down.y, down.distance, down.normal.y, probe(me, 0, 9, 0) == (), slope.thing.kind, slope.normal.z > 0.1];
        for f in around(me, 6, "flag") { g.bag.push(f.x); }
        g.n = around(me, 2.5).len();
    }"#;
    let s = sim(things, rules);
    run(&s, 1);
    let bag = s.world().game[BAG].to_string();
    assert_eq!(bag, "floor, 0, 3, 1, true, ramp, true, -2, 2, 5", "of two that are equally close, the older one is first");
    assert_eq!(s.world().game[N].to_string(), "2");
    let asked = s.rules.question("around(hero, 6, \"flag\").len() == 3 && probe(hero, 0, -9, 0).distance > 2").unwrap();
    assert!(s.rules.is_true(&asked).unwrap());
}

#[test]
fn timers_lists_and_kept_things() {
    let things =
        r#"{ "kind": "hero", "at": [0, 0.8, 0] }, { "kind": "flag", "at": [1, 0, 0] }, { "kind": "flag", "at": [5, 0, 0] }"#;
    let rules = r#"
        fn hero_start(g, me) { me.goal = nearest(me, "flag"); g.best = me; after(me, 1, "late"); me.names.push("key"); }
        fn hero_tick(g, me) {
          if every(0.5) { me.time += 1; }
          if me.names.contains("key") && tick() == 30 { me.names.remove(0); g.bag.push(me.goal); }
          if me.goal != () && me.goal.x == 1.0 && tick() == 40 { remove(me.goal); }
        }
        fn hero_late(g, me) { g.n = tick(); if me.goal == () { g.n += 1000; } after(me, 0.1, "late"); }"#;
    let s = sim(things, rules);
    run(&s, 31);
    assert_eq!(s.world().game[BAG].to_string(), "a thing");
    assert_eq!(s.world().things[1].fields[1].to_string(), "2, key");
    run(&s, 30);
    assert_eq!(s.world().game[N].to_string(), "1060", "after a second, and by then the flag is gone");
    let then = s.snapshot();
    run(&s, 6);
    assert_eq!(s.world().game[N].to_string(), "1066", "and again");
    assert_eq!(s.world().things[1].fields[2].to_string(), "3", "at 0, 30 and 60");
    let hash = s.world().hash();
    s.restore(&then);
    run(&s, 6);
    assert_eq!(s.world().hash(), hash);
}

#[test]
fn mistakes_say_what_to_write() {
    let hero = r#"{ "kind": "hero", "at": [0, 0.8, 0] }"#;
    let wrong = |body: &str, says: &str| {
        let said = open("", hero, &format!("fn hero_tick(g, me) {{ {body} }}"));
        let said = said.and_then(|s| s.step(Inputs::parse("", &[]).unwrap().keys(0)).map_err(|e| vec![e]));
        let said = said.err().unwrap_or_default().join("\n");
        assert!(said.contains(says), "`{body}` says \"{said}\", not \"{says}\"");
    };
    wrong(r#"after(me, 1, "boom");"#, "no rule has this name: write one like fn block_boom(g, me)");
    wrong("me.time = me;", "declare it as null to keep one");
    wrong("me.goal = 3;", "it holds a thing, not a number");
    wrong("let l = []; l.pad(300, 1); me.names = l;", "a list in a field holds up to 200");
    wrong("me.names = [[1]];", "no other lists");
    wrong("me.time = ();", "it holds a number, not nothing");
    wrong("while true { after(me, 1, \"late\"); } } fn hero_late(g, me) {", "already wait for their time");
    wrong("let a = probe(me, 0, -2, 0).normel;", "normel");
    wrong("around(me, 5, \"flog\");", "did you mean \"flag\"?");
    wrong("around(me, -1);", "around takes a number from 0");
    wrong("every(0);", "every takes a number from 0.01");
    let long = r#"let l = []; l.pad(200, "0123456789"); me.names = l;"#;
    wrong(long, "has 2000 letters");
}
