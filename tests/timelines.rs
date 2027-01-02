//! Timelines: what happens when, written in game.json. They wait, go backward, loop, and can be skipped.
use smolengine::play::{Inputs, Keys};
use smolengine::sim::{Sim, What};
use smolengine::world::{Game, Value};
use std::rc::Rc;

/// The door is the second thing, and the lamp the third. `of_door` and `of_game` are timelines.
fn open(of_door: &str, of_game: &str, rules: &str) -> Result<Sim, String> {
    let json = format!(
        r##"{{ "smolengine": 1, "name": "T", "controls": {{ "open": "E", "jump": "Space" }}, "sounds": {{ "bell": "sine 440 .1", "hum": {{ "sound": "sine 90 .5", "loop": true }} }},
        "game": {{ "log": "", "n": 0, "says": "", "part": 0.0 }}, "timelines": {{ {of_game} }},
        "kinds": {{ "hero": {{ "shape": "capsule .3 1.8", "body": "character" }}, "floor": {{ "shape": "box 40 1 40", "body": "fixed" }}, "ball": {{ "shape": "sphere .5", "body": "dynamic" }},
          "door": {{ "shape": "box 2 1 2", "body": "moving", "fields": {{ "open": false }}, "timelines": {{ {of_door} }} }}, "lamp": {{ "shape": "sphere .5", "body": "none", "light": 2, "color": "#000000" }} }},
        "levels": {{ "a": [{{ "kind": "floor", "at": [0, -0.5, 0] }}, {{ "kind": "door", "at": [0, 1, 0] }}, {{ "kind": "lamp", "at": [5, 1, 0] }}, {{ "kind": "lamp", "at": [6, 2, 0] }},
          {{ "kind": "hero", "at": [-5, 0.91, 0] }}] }} }}"##
    );
    let game = Game::parse(&json, rules).map_err(|e| e.join("\n"))?;
    Sim::new(&Rc::new(game), 1, 0).map_err(|e| e.join("\n"))
}

fn run(s: &Sim, input: &str, ticks: u32) {
    let input = Inputs::parse(input, &["open", "jump"]).unwrap();
    (0..ticks).for_each(|n| s.step(input.keys(n)).unwrap());
}

fn field(s: &Sim, name: &str) -> String {
    let i = s.shared.game.fields.iter().position(|f| f.0 == name).unwrap();
    s.world().game[i].to_string()
}

fn high(s: &Sim, i: usize) -> f32 {
    s.world().things[i].at[1]
}

const OPEN: &str = r#""open": { "y": [1, "+3"] }"#;

#[test]
fn one_line_opens_a_door_and_closes_it_again() {
    let rules = r#"fn door_tick(g, me) { if pressed("open") { me.open = !me.open; timeline(me, "open", if me.open { 1 } else { -1 }); }
        g.n = if playing(me, "open") { 1 } else { 0 }; }"#;
    let s = open(OPEN, "", rules).unwrap();
    run(&s, "tap open", 31);
    assert!((high(&s, 1) - 2.5).abs() < 0.1 && field(&s, "n") == "1", "half the way: {}", high(&s, 1));
    // In the middle it turns around.
    run(&s, "tap open", 20);
    assert!(high(&s, 1) < 1.5, "{}", high(&s, 1));
    run(&s, "tap open", 120);
    assert_eq!((high(&s, 1), field(&s, "n")), (4.0, "0".into()));
    // Long after its end it still knows where it was.
    run(&s, "tap open", 120);
    assert_eq!((high(&s, 1), s.world().things[1].vel), (1.0, [0.0; 3]));
    run(&s, "tap open", 120);
    assert_eq!(high(&s, 1), 4.0);
}

#[test]
fn every_kind_of_track_gets_to_its_keys() {
    let all = r##""all": { "lamp.color": [[0, "#000000"], [1, "#ff8000", "straight"]], "lamp.light": [1, 8, "spring"], "lamp.at": [1, ["+1", 5, 0]], "lamp.turn": [[0, 0], [1, 90, [[0.5, 2], [1, 1]]]],
        "game.n": [[0, 0], [1, 100, "straight"]], "game.says": [[0, "one"], [0.5, "two"]], "game.part": [1, 0.3], "door.open": [0.5, true],
        "look.fog": [1, 50], "shot": [[0, [0, 5, 9, 0, 0, 0]], [1, [9, 5, 0, 0, 0, 0]]], "sound": [0.5, "bell"], "hero.x": [[0, "+0"], [1, "+2"]] }"##;
    let s = open("", all, r#"fn door_start(g, me) { timeline("all"); }"#).unwrap();
    run(&s, "", 31);
    let (camera, _) = smolengine::picture::camera(&s.shared.game, &s.world(), 0, None);
    assert!((camera.x - camera.z).abs() < 0.3 && camera.x > 6.0, "the camera goes around what it looks at: {camera}");
    {
        let w = s.world();
        let paint = w.things[2].paint.unwrap();
        assert_eq!((paint.color, w.things[2].turn), (0x804000, 180.0));
        assert_eq!([field(&s, "n"), field(&s, "says"), w.things[1].fields[0].to_string()], ["50", "two", "true"]);
        assert!(s.shared.events.borrow().iter().any(|e| e.tick == 30 && matches!(e.what, What::Sound(0, None, _))));
        assert!(w.things[4].motion.went[0] > 1.0, "a character walks there: {:?}", w.things[4].motion.went);
    }
    run(&s, "", 60);
    let w = s.world();
    let paint = w.things[2].paint.unwrap();
    assert_eq!((paint.color, paint.looks[1], w.things[2].at, w.things[3].at), (0xff8000, 8.0, [6.0, 5.0, 0.0], [7.0, 5.0, 0.0]));
    assert_eq!((field(&s, "n"), w.game[2].clone()), ("100".into(), Value::Float(0.3)));
    assert!((w.things[4].at[0] + 3.0).abs() < 0.1, "{:?}", w.things[4].at);
    assert_eq!(smolengine::picture::camera(&s.shared.game, &w, 0, None).0.to_array(), [9.0, 5.0, 0.0]);
}

/// The rules put off others, and those again others.
const SCENE: &str = r#""scene": { "skip": "jump", "holds": true, "door.y": [[0, 1], [1, 2], [3, 5]], "game.says": [[0, "a"], [2, "b"], [3, ""]], "door.call": [[0, "one"], [1, "two"], [3, "three"]] }"#;
const RULES: &str = r#"fn door_tick(g, me) { if tick() == 0 { timeline("scene"); } if pressed("jump") { g.log += "J"; } }
    fn door_one(g, me) { g.log += "1"; after(me, 1.5, "late"); after(me, 4, "last"); }
    fn door_two(g, me) { g.log += `2${g.says}`; after(me, 0.2, "soon"); }
    fn door_three(g, me) { g.log += `3${g.says}`; after(me, 1, "last"); }
    fn door_soon(g, me) { g.log += "s"; after(me, 0.1, "again"); }
    fn door_again(g, me) { g.log += "a"; }
    fn door_late(g, me) { g.log += "l"; me.open = true; }
    fn door_last(g, me) { g.log += "L"; }"#;

#[test]
fn who_skips_a_scene_comes_to_the_same_end() {
    let end = |keys: &str, ticks: u32| {
        let s = open("", SCENE, RULES).unwrap();
        run(&s, keys, ticks);
        let w = s.world();
        (field(&s, "log"), field(&s, "says"), w.things[1].at, w.things[1].fields.clone(), w.things[1].vel)
    };
    let seen = end("", 182);
    assert_eq!((seen.0.as_str(), seen.1.as_str(), seen.2), ("12asal3", "", [0.0, 5.0, 0.0]));
    for at in [1, 2, 30, 60, 61, 75, 120, 179] {
        assert_eq!(end(&format!("tap jump {at}"), at + 1), seen, "skipped at tick {at}");
        // What was to come a second after the end still does, once.
        let later = end(&format!("tap jump {at}"), at + 1 + 62);
        assert_eq!(later.0, format!("{}LL", seen.0), "after that, skipped at tick {at}");
    }
    assert_eq!(end("", 300).0, "12asal3LL");
    // The key does nothing for the rules before the end, and then it does again.
    assert_eq!(end("tap jump 5; tap jump 100", 102).0, "12asal3LLJ");
}

#[test]
fn a_timeline_waits_goes_backward_and_loops() {
    let swing = r#""swing": { "loop": "back", "y": [[0, 1], [0.5, 3, "straight"]], "call": [0.5, "top"] }, "round": { "loop": true, "turn": [[0, 0], [0.5, 90, "straight"]], "call": [[0, "begins"]] }"#;
    let rules = r#"fn door_start(g, me) { timeline(me, "swing"); } fn door_top(g, me) { g.log += "t"; } fn door_begins(g, me) { g.log += "b"; }
        fn door_tick(g, me) { if pressed("open") { timeline(me, "swing", 0); timeline(me, "round"); } }"#;
    let s = open(swing, "", rules).unwrap();
    run(&s, "", 31);
    assert!((high(&s, 1) - 3.0).abs() < 1e-4, "{}", high(&s, 1));
    run(&s, "", 30);
    assert!((high(&s, 1) - 1.0).abs() < 1e-4, "{}", high(&s, 1));
    run(&s, "", 15);
    assert_eq!((high(&s, 1), field(&s, "log").as_str()), (2.0, "t"));
    run(&s, "tap open", 46);
    assert!((high(&s, 1) - 2.0).abs() < 1e-4, "it waits: {}", high(&s, 1));
    assert_eq!((s.world().things[1].turn, field(&s, "log").as_str()), (45.0, "tbb"));
}

#[test]
fn a_timeline_is_a_part_of_the_world() {
    let s = open("", SCENE, RULES).unwrap();
    run(&s, "", 70);
    let then = s.snapshot();
    run(&s, "tap jump 20", 100);
    let hash = s.world().hash();
    s.restore(&then);
    run(&s, "", 100);
    assert_ne!(s.world().hash(), hash);
    s.restore(&then);
    run(&s, "tap jump 20", 100);
    assert_eq!(s.world().hash(), hash);
    // Nothing is left of one whose thing is gone.
    let rules = r#"fn door_start(g, me) { timeline(me, "open"); after(me, 0.2, "goes"); } fn door_goes(g, me) { remove(me); }"#;
    let s = open(OPEN, "", rules).unwrap();
    run(&s, "", 100);
    assert_eq!(s.world().count(s.shared.game.kind("door").unwrap()), 0);
}

#[test]
fn a_rule_can_skip_and_a_play_can_ask() {
    let s = open(OPEN, SCENE, &RULES.replace("if pressed(\"jump\")", "if tick() == 9 { skip(\"scene\"); } if pressed(\"jump\")"))
        .unwrap();
    let asks = s.rules.question(r#"playing("scene")"#).unwrap();
    run(&s, "", 9);
    assert!(s.rules.is_true(&asks).unwrap());
    run(&s, "", 1);
    assert!(!s.rules.is_true(&asks).unwrap());
    assert!(s.rules.question(r#"timeline("scene")"#).is_err() && s.rules.question(r#"skip("scene")"#).is_err());
}

#[test]
fn mistakes_in_timelines_are_found() {
    for (of_door, of_game, rules, says) in [
        (r#""a": {}"#, "", "", "kinds.door.timelines.a: needs a track"),
        (r#""a": { "why": [1, 2] }"#, "", "", "kinds.door.timelines.a.why: unknown track for door \"why\""),
        (r#""a": { "y": [1, 2, "sprin"] }"#, "", "", "did you mean \"spring\""),
        (r#""a": { "y": [1, 2, [[0.5, 1]]] }"#, "", "", "up to 32 points"),
        (r#""a": { "y": [[1, 2], [1, 3]] }"#, "", "", "in the order of time"),
        (r#""a": { "y": [1e9, 2] }"#, "", "", "from 0 to 3600 seconds"),
        (r#""a": { "y": [1, 1e9] }"#, "", "", "needs a number from"),
        (r#""a": { "y": [1, "+1e9"] }"#, "", "", "needs a number from"),
        (r#""a": { "y": [1, "+nan"] }"#, "", "", "needs a number from"),
        (r#""a": { "y": [] }"#, "", "", "must be [seconds, value]"),
        (r#""a": { "y": [1] }"#, "", "", "must be [seconds, value]"),
        (r#""a": { "open": [1, 5] }"#, "", "", "holds true or false"),
        (r#""a": { "open": [1, true, "spring"] }"#, "", "", "leave out the curve"),
        (r#""a": { "act": [1, "wave"] }"#, "", "", "has no \"model\""),
        (r#""a": { "sound": [1, "bel"] }"#, "", "", "did you mean \"bell\""),
        (r#""a": { "call": [1, "opens"] }"#, "", "", "write fn door_opens(g, me)"),
        (r#""a": { "loop": true, "y": [0, 2] }"#, "", "", "needs a time above 0"),
        (r#""a": { "loop": 3, "y": [1, 2] }"#, "", "", "a.loop: must be true"),
        ("", r#""a": { "y": [1, 2] }"#, "", "write \"shot\", \"sound\""),
        ("", r#""a": { "dor.y": [1, 2] }"#, "", "did you mean \"door\""),
        ("", r#""a": { "game.m": [1, 2] }"#, "", "unknown game field \"m\""),
        ("", r#""a": { "look.fogg": [1, 2] }"#, "", "did you mean \"fog\""),
        ("", r#""a": { "look.sky": [1, 2] }"#, "", "needs a color"),
        ("", r#""a": { "shot": [1, [0, 0, 0, 0, 0, 0]] }"#, "", "what it looks at"),
        ("", r#""a": { "ball.y": [1, 2] }"#, "", "moved by the physics"),
        ("", r#""a": { "hero.y": [1, 2] }"#, "", "stands on the ground"),
        ("", r#""a": { "skip": "jum", "game.n": [1, 2] }"#, "", "did you mean \"jump\""),
        (OPEN, "", r#"fn door_tick(g, me) { timeline(me, "opn"); }"#, "did you mean \"open\""),
        (OPEN, "", r#"fn door_tick(g, me) { timeline("open"); }"#, "unknown timeline of the game \"open\""),
        (OPEN, "", r#"fn hero_tick(g, me) { timeline(me, "open"); }"#, "unknown timeline of hero \"open\""),
        (OPEN, "", r#"fn door_tick(g, me) { timeline(me, "open", 0.0 / 0.0); }"#, "not finite"),
        (OPEN, "", r#"fn door_tick(g, me) { timeline(me, "open", 1000); }"#, "from -100 to 100"),
        (
            OPEN,
            "",
            r#"fn hero_tick(g, me) { for i in 0..50 { timeline(create("door", tick() * 3, 9, i * 3), "open", 0); } }"#,
            "1000 timelines are under way",
        ),
        // One that puts itself off again and again within the scene that is skipped, and one that begins itself.
        (
            "",
            r#""a": { "door.call": [[0, "b"], [3600, "b"]] }"#,
            r#"fn door_start(g, me) { timeline("a"); skip("a"); } fn door_b(g, me) { after(me, 0.02, "b"); }"#,
            "more than 1000 rules",
        ),
    ] {
        let s = open(of_door, of_game, rules).and_then(|s| (0..1100).try_for_each(|_| s.step(Keys::default())));
        assert!(s.as_ref().is_err_and(|e| e.contains(says)), "{of_door}{of_game}{rules}: {s:?}");
    }
    // This one is fine: each time begins in the next tick.
    let s = open(
        "",
        r#""a": { "door.call": [0, "b"] }"#,
        r#"fn door_start(g, me) { timeline("a"); } fn door_b(g, me) { g.n += 1; timeline("a"); }"#,
    )
    .unwrap();
    run(&s, "", 50);
    assert!(field(&s, "n").parse::<u32>().unwrap() > 20, "{}", field(&s, "n"));
}
