//! Cloth and jelly: what holds them, what they hold, and that they always move the same way.
use smolengine::play::Inputs;
use smolengine::sim::Sim;
use smolengine::world::Game;
use std::rc::Rc;

fn open(kinds: &str, things: &str, rules: &str) -> Result<Sim, Vec<String>> {
    let json = format!(
        r##"{{ "smolengine": 1, "name": "test", "controls": {{ "walk": "D" }}, "game": {{ "n": 0, "name": "" }},
        "kinds": {{ "floor": {{ "shape": "box 60 1 60", "body": "fixed" }}, "post": {{ "shape": "box .2 .2 .2", "body": "fixed" }},
          "man": {{ "shape": "capsule .4 1.7", "body": "character" }}, "crate": {{ "shape": "box .6 .6 .6", "body": "dynamic" }},
          "lift": {{ "shape": "box 1 .2 1", "body": "moving" }}, {kinds} }},
        "levels": {{ "one": [ {{ "kind": "floor", "at": [0, -0.5, 0] }}, {things} ] }} }}"##
    );
    Sim::new(&Rc::new(Game::parse(&json, rules)?), 1, 0)
}

fn sim(kinds: &str, things: &str, rules: &str) -> Sim {
    open(kinds, things, rules).unwrap_or_else(|e| panic!("{e:#?}"))
}

fn run(s: &Sim, input: &str, ticks: u32) {
    let input = Inputs::parse(input, &["walk"]).unwrap();
    for _ in 0..ticks {
        let tick = s.world().tick;
        s.step(input.keys(tick)).unwrap();
    }
}

fn at(s: &Sim, i: usize) -> [f32; 3] {
    s.world().things[i].at
}

/// The lowest and the highest place of its points.
fn reach(s: &Sim, i: usize) -> [[f32; 3]; 2] {
    let w = s.world();
    let all = w.points(&w.things[i]).unwrap();
    let most = |f: fn(f32, f32) -> f32| [0, 1, 2].map(|a| all.iter().map(|p| p[a]).reduce(f).unwrap());
    [most(f32::min), most(f32::max)]
}

const WALK: &str = r#"fn man_tick(g, me) { me.vx = 3 * held("walk"); }"#;

#[test]
fn pins_hold_and_the_rest_falls() {
    for (pins, shape, stays) in [
        ("top", "cloth 2 2", true),
        ("left", "cloth 2 2", true),
        ("corners", "sheet 2 2", true),
        ("edges", "sheet 2 2", true),
        ("bottom", "box 1 1 1", true),
        ("", "cloth 2 2", false),
        ("", "sheet 2 2", false),
        ("", "box 1 1 1", false),
        ("", "sphere .5", false),
    ] {
        let pins_ = if pins.is_empty() { String::new() } else { format!(r#", "pins": "{pins}""#) };
        let s =
            sim(&format!(r#""it": {{ "shape": "{shape}", "body": "soft"{pins_} }}"#), r#"{ "kind": "it", "at": [0, 4, 0] }"#, "");
        let before = reach(&s, 1);
        run(&s, "", 240);
        let [low, high] = reach(&s, 1);
        assert!(low[1] > -0.02, "{shape}, {pins}: through the floor to {low:?}");
        if stays {
            assert!(high[1] > 3.9, "{shape}, {pins}: fell to {high:?}");
        } else {
            assert!(low[1] < 0.1 && high[1] < 2.1, "{shape}: lies at {low:?} to {high:?}");
        }
        if shape.starts_with("box") || shape.starts_with("sphere") {
            let (was, is) = (before[1][1] - before[0][1], high[1] - low[1]);
            assert!(is > was * 0.7 && is < was * 1.1, "{shape} kept its shape: {was} {is}");
        }
    }
}

#[test]
fn characters_push_cloth_aside_and_stand_on_sheets_and_jelly() {
    let man = |x: f32, y: f32| format!(r#"{{ "kind": "man", "at": [{x}, {y}, 0] }}"#);
    // Turned, so that it hangs across the way.
    let curtain = r#""it": { "shape": "cloth 3 3", "body": "soft", "pins": "top" }"#;
    let s = sim(curtain, &format!(r#"{}, {{ "kind": "it", "at": [0, 1.7, 0], "turn": 90 }}"#, man(-2.0, 0.86)), WALK);
    let mut far = 0.0_f32;
    for _ in 0..90 {
        run(&s, "hold walk 0-999", 1);
        far = far.max(reach(&s, 2)[1][0]);
    }
    assert!(at(&s, 1)[0] > 2.3, "the man went through: {:?}", at(&s, 1));
    assert!(far > 0.6, "and took the curtain along: {far}");

    for (kind, low, high) in [
        (r#""it": { "shape": "sheet 4 4", "body": "soft", "pins": "edges" }"#, 1.5, 2.9),
        (r#""it": { "shape": "box 2 2 2", "body": "soft" }"#, 2.0, 2.9),
        (r#""it": { "shape": "sphere 1.5", "body": "soft" }"#, 2.0, 4.0),
    ] {
        let s = sim(kind, &format!(r#"{{ "kind": "it", "at": [0, 1.95, 0] }}, {}"#, man(0.0, 5.0)), WALK);
        run(&s, "", 200);
        let y = at(&s, 2)[1];
        assert!((low..high).contains(&y) && s.world().things[2].grounded, "{kind}: the man is at {y}");
        // Under his feet it gives way.
        let empty = sim(kind, r#"{ "kind": "it", "at": [0, 1.95, 0] }"#, "");
        run(&empty, "", 200);
        assert!(at(&s, 1)[1] < at(&empty, 1)[1] - 0.005, "{kind}: {} {}", at(&s, 1)[1], at(&empty, 1)[1]);
    }
    // A sheet that nothing holds does not lift anybody.
    let s = sim(
        r#""it": { "shape": "sheet 3 3", "body": "soft" }"#,
        &format!(r#"{}, {{ "kind": "it", "at": [0, 3, 0] }}"#, man(0.0, 0.86)),
        WALK,
    );
    run(&s, "", 200);
    assert!((at(&s, 1)[1] - 0.86).abs() < 0.02, "{:?}", at(&s, 1));
}

#[test]
fn rules_hear_what_soft_things_touch() {
    let kinds = r#""it": { "shape": "box 1 1 1", "body": "soft" }, "other": { "shape": "sphere .5", "body": "soft" },
        "land": { "shape": "hills 20 2 20 3", "body": "fixed" }, "zone": { "shape": "box 2 2 2", "body": "trigger" },
        "bed": { "shape": "sheet 3 3", "body": "soft", "pins": "edges" }"#;
    let rules = r#"fn it_touch(g, me, other) { if !g.name.contains(other.kind) { g.name += other.kind + " "; } }"#;
    for (things, ticks, heard) in [
        (r#"{ "kind": "it", "at": [0, 3, 0] }"#, 100, "floor "),
        (r#"{ "kind": "it", "at": [0, 3, 0] }, { "kind": "zone", "at": [0, 3, 0] }"#, 2, "zone "),
        (r#"{ "kind": "it", "at": [0, 8, 0] }, { "kind": "land", "at": [0, 3, 0] }"#, 100, "land "),
        (r#"{ "kind": "it", "at": [0, 8, 0] }, { "kind": "bed", "at": [0, 5, 0] }"#, 100, "bed "),
        (r#"{ "kind": "it", "at": [0, 6, 0] }, { "kind": "other", "at": [0, 7, 0] }"#, 120, "floor other "),
        (r#"{ "kind": "it", "at": [0, 0.5, 0] }, { "kind": "crate", "at": [0, 2, 0] }"#, 60, "floor crate "),
        (r#"{ "kind": "it", "at": [0, 9, 0] }, { "kind": "crate", "at": [2, 9, 0] }"#, 20, ""),
    ] {
        let s = sim(kinds, things, rules);
        run(&s, "", ticks);
        let text = format!("{:?}", s.world().game[1]);
        let mut words: Vec<&str> = text.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty() && *w != "Text").collect();
        let mut wanted: Vec<&str> = heard.split_whitespace().collect();
        words.sort_unstable();
        wanted.sort_unstable();
        assert_eq!(words, wanted, "{things}");
    }
}

#[test]
fn rules_move_hang_cut_and_remove_soft_things() {
    let kind = r#""it": { "shape": "box 1 1 1", "body": "soft" }"#;
    let things = r#"{ "kind": "it", "at": [0, 0.5, 0] }"#;
    let s = sim(kind, things, "fn it_tick(g, me) { if tick() == 30 { me.x = 5; me.vy = 10; } }");
    run(&s, "", 31);
    assert!((at(&s, 1)[0] - 5.0).abs() < 0.1, "{:?}", at(&s, 1));
    run(&s, "", 20);
    assert!(at(&s, 1)[1] > 2.0, "thrown up: {:?}", at(&s, 1));

    // A flag goes with a lift, and falls once it is cut off.
    let flag = r#""it": { "shape": "cloth 1 1", "body": "soft", "pins": "top" }"#;
    let things = r#"{ "kind": "lift", "at": [0, 4, 0] }, { "kind": "it", "at": [0, 3.3, 0] }"#;
    let rules = r#"fn it_start(g, me) { join(me, nearest(me, "lift"), "weld"); }
        fn lift_tick(g, me) { me.vx = if tick() < 120 { 2 } else { 0 }; if tick() == 180 { cut(nearest(me, "it")); } }"#;
    let s = sim(flag, things, rules);
    run(&s, "", 170);
    assert!((at(&s, 1)[0] - 4.0).abs() < 0.1 && (at(&s, 2)[0] - 4.0).abs() < 0.5, "{:?} {:?}", at(&s, 1), at(&s, 2));
    assert!(reach(&s, 2)[1][1] > 3.5, "still hangs: {:?}", reach(&s, 2));
    run(&s, "", 150);
    assert!(reach(&s, 2)[1][1] < 1.2, "fell: {:?}", reach(&s, 2));

    // What it hangs on can go away, and so can the flag.
    let s = sim(
        flag,
        things,
        r#"fn it_start(g, me) { join(me, nearest(me, "lift"), "weld"); }
        fn lift_tick(g, me) { if tick() == 20 { remove(me); } } fn it_tick(g, me) { if tick() == 200 { remove(me); } }"#,
    );
    run(&s, "", 190);
    assert!(reach(&s, 1)[1][1] < 1.2, "fell: {:?}", reach(&s, 1));
    run(&s, "", 30);
    assert_eq!(s.world().things.iter().filter(|t| t.alive).count(), 1);

    // A blast throws it, and water lifts it.
    let s = sim(
        kind,
        r#"{ "kind": "it", "at": [1, 0.5, 0] }, { "kind": "post", "at": [0, 0.1, 0] }"#,
        "fn post_tick(g, me) { if tick() == 5 { blast(me, 6, 15); } }",
    );
    run(&s, "", 20);
    assert!(at(&s, 1)[0] > 2.0 && at(&s, 1)[1] > 1.0, "{:?}", at(&s, 1));
    let lake = r#"{ "kind": "it", "at": [0, 6, 0] }, { "kind": "lake", "at": [0, 4, 0] }"#;
    for shape in ["box 1 1 1", "sphere .5", "cloth 1 1", "sheet 2 2"] {
        let s = sim(
            &format!(
                r#""it": {{ "shape": "{shape}", "body": "soft" }}, "lake": {{ "shape": "plane 20 20", "body": "trigger", "liquid": 2 }}"#
            ),
            lake,
            "",
        );
        run(&s, "", 500);
        assert!((at(&s, 1)[1] - 4.0).abs() < 0.6, "{shape} floats: {:?}", at(&s, 1));
    }
}

#[test]
fn rays_and_pointing_find_soft_things_where_they_are() {
    let kinds = r#""it": { "shape": "cloth 2 2", "body": "soft", "pins": "top" }"#;
    let things = r#"{ "kind": "man", "at": [0, 1, 4] }, { "kind": "it", "at": [0, 1.2, 0] }"#;
    let rules = r#"fn man_tick(g, me) { let hit = ray(me, 0, 0, -8); if hit != () && hit.kind == "it" { g.n += 1; } }"#;
    let s = sim(kinds, things, rules);
    run(&s, "", 30);
    assert_eq!(format!("{:?}", s.world().game[0]), format!("{:?}", smolengine::world::Value::Int(30)));
}

#[test]
fn soft_things_move_the_same_way_after_a_snapshot() {
    let kinds = r#""a": { "shape": "box 1 1 1", "body": "soft", "stiff": 0.1 }, "b": { "shape": "sphere .5", "body": "soft" },
        "c": { "shape": "cloth 2 2", "body": "soft", "pins": "left" }"#;
    let things = r#"{ "kind": "a", "at": [0, 3, 0] }, { "kind": "b", "at": [0.2, 5, 0] }, { "kind": "c", "at": [3, 3, 0] }, { "kind": "crate", "at": [0, 7, 0] }"#;
    let s = sim(kinds, things, "");
    run(&s, "", 50);
    let then = s.snapshot();
    run(&s, "", 200);
    let end = s.world().hash();
    s.restore(&then);
    run(&s, "", 200);
    assert_eq!(s.world().hash(), end);
    let again = sim(kinds, things, "");
    run(&again, "", 250);
    assert_eq!(again.world().hash(), end);
}

/// Rules may join in every tick, and turning is not for cloth.
#[test]
fn joining_again_and_again_ties_each_point_once() {
    let rules = r#"fn flag_tick(g, me) { let p = nearest(me, "post"); for i in 0..50 { join(me, p, "weld", 0, 5, 0); } seek(me, p, 0); }
        fn sail_tick(g, me) { join(me, nearest(me, "post"), "weld"); }"#;
    let kinds =
        r#""flag": { "shape": "cloth 2 2", "body": "soft" }, "sail": { "shape": "cloth 2 2", "body": "soft", "pins": "top" }"#;
    let things =
        r#"{ "kind": "post", "at": [0, 5, 3] }, { "kind": "flag", "at": [0, 4, 0] }, { "kind": "sail", "at": [5, 4, 0] }"#;
    let s = sim(kinds, things, rules);
    run(&s, "", 30);
    let w = s.world();
    for (i, most) in [(2, 1), (3, 12)] {
        assert!((1..=most).contains(&w.tied(&w.things[i])), "{}", w.tied(&w.things[i]));
        assert_eq!(w.things[i].pose().rotation, rapier3d::math::Rotation::IDENTITY);
    }
}

/// The cloth does not creep away from what it hangs on.
#[test]
fn joining_in_every_tick_is_as_joining_once() {
    let kinds = r#""sail": { "shape": "cloth 2 2", "body": "soft", "pins": "top" }"#;
    let things = r#"{ "kind": "post", "at": [0, 5, 0] }, { "kind": "sail", "at": [0, 4, 0] }"#;
    let [once, always] = ["start", "tick"].map(|when| {
        let s = sim(kinds, things, &format!(r#"fn sail_{when}(g, me) {{ join(me, nearest(me, "post"), "weld"); }}"#));
        run(&s, "", 600);
        reach(&s, 2)
    });
    assert_eq!(once, always);
    assert!((once[1][1] - 5.0).abs() < 0.05, "{once:?}");
}

/// Light cloth in a strong wind does not shake.
#[test]
fn light_cloth_is_not_faster_than_the_wind() {
    let json = r##"{ "smolengine": 1, "name": "T", "wind": [30, 0, 5], "kinds": { "flag": { "shape": "cloth 2 2", "body": "soft",
        "mass": 0.01, "pins": "left" } }, "levels": { "a": [{ "kind": "flag", "at": [0, 4, 0] }] } }"##;
    let s = Sim::new(&Rc::new(Game::parse(json, "").unwrap()), 1, 0).unwrap();
    for _ in 0..240 {
        s.step(Default::default()).unwrap();
        let w = s.world();
        assert!(w.things[0].vel.iter().all(|v| v.abs() < 45.0), "{:?}", w.things[0].vel);
    }
}

/// In another program, too: nothing may hide outside of the copy.
#[test]
fn a_copy_goes_on_the_same_way_elsewhere() {
    let read = |f: &str| std::fs::read_to_string(format!("tests/cloth/{f}")).unwrap();
    let game = Rc::new(Game::parse(&read("game.json"), &read("game.rhai")).unwrap());
    let input = Inputs::of(&game, "hold up 30-110; hold right 130-200").unwrap();
    let play = |s: &Sim, from: u32, to: u32| (from..to).for_each(|t| s.step(input.keys(t)).unwrap());
    let (first, second) = (Sim::new(&game, 1, 0).unwrap(), Sim::new(&game, 1, 0).unwrap());
    play(&first, 0, 190);
    second.restore(&first.snapshot());
    play(&second, 190, 480);
    assert_eq!(format!("{:016x}", second.world().hash()), "9028f33c7c6b6ee3");
}

#[test]
fn mistakes_with_soft_things_are_explained() {
    let it = r#"{ "kind": "it", "at": [0, 2, 0] }, { "kind": "post", "at": [0, 3, 0] }"#;
    for (kind, rules, says) in [
        (r#"{ "shape": "cone 1 1", "body": "soft" }"#, "", "a cone cannot be soft, only: cloth, sheet, box, sphere"),
        (
            r#"{ "shape": "box 1 1 1", "body": "soft", "pins": "corners" }"#,
            "",
            "only a cloth or a sheet has pins at its corners or edges",
        ),
        (r#"{ "shape": "box 1 1 1", "body": "dynamic", "stiff": 1 }"#, "", "needs the body \"soft\""),
        (r#"{ "shape": "cloth 1 1", "body": "soft", "pins": "midle" }"#, "", "unknown place for pins"),
        (r#"{ "shape": "cloth 1 1", "body": "soft", "stiff": 2 }"#, "", "kinds.it.stiff"),
        (r#"{ "shape": "box 1 1 1", "body": "soft", "parts": [{ "shape": "box 1 1 1" }] }"#, "", "leave out \"parts\""),
        (r#"{ "shape": "box 1 1 1", "body": "soft" }"#, "fn it_tick(g, me) { me.turn = 3; }", "cannot be turned"),
        (
            r#"{ "shape": "box 1 1 1", "body": "soft" }"#,
            r#"fn it_start(g, me) { join(me, nearest(me, "post"), "weld"); }"#,
            "has no \"pins\"",
        ),
        (
            r#"{ "shape": "box 1 1 1", "body": "soft" }"#,
            r#"fn it_start(g, me) { join(me, nearest(me, "post"), "hinge y"); }"#,
            "only be joined with \"weld\"",
        ),
        (
            r#"{ "shape": "cloth 9 9", "body": "soft" }"#,
            r#"fn post_tick(g, me) { create("it", 0, 5, 0); }"#,
            "no room for more soft things",
        ),
    ] {
        let said = match open(&format!(r#""it": {kind}"#), it, rules) {
            Err(all) => all.join("\n"),
            Ok(s) => (0..60).find_map(|_| s.step(Inputs::parse("", &[]).unwrap().keys(0)).err()).unwrap_or_default(),
        };
        assert!(said.contains(says), "{kind} {rules}: {said:?}");
    }
}
