//! The world without pictures: rules, movement, rewinding, and mistakes that must be reported.
use smolengine::play::Inputs;
use smolengine::sim::{Over, Sim, World};
use smolengine::world::{Game, Value};
use std::rc::Rc;

/// A game with a floor, whose top is at y = 0, and the kinds and things given.
fn game(kinds: &str, things: &str, rules: &str) -> Rc<Game> {
    let json = format!(
        r#"{{ "smolengine": 1, "name": "test", "controls": {{ "left": "A", "right": "D", "jump": "Space" }}, "game": {{ "score": 0 }},
        "sounds": {{ "ping": "sine 880 .1" }}, "kinds": {{ "floor": {{ "shape": "box 40 1 10", "body": "fixed" }}, {kinds} }},
        "levels": {{ "one": [ {{ "kind": "floor", "at": [0, -0.5, 0] }}, {things} ] }} }}"#
    );
    Rc::new(Game::parse(&json, rules).unwrap_or_else(|e| panic!("{e:#?}")))
}

fn sim(kinds: &str, things: &str, rules: &str) -> Sim {
    Sim::new(&game(kinds, things, rules), 1, 0).unwrap_or_else(|e| panic!("{e:#?}"))
}

fn run(s: &Sim, input: &str, ticks: u32) {
    let input = Inputs::parse(input, &["left", "right", "jump"]).unwrap();
    for _ in 0..ticks {
        let tick = s.world().tick;
        s.step(input.keys(tick)).unwrap();
    }
}

fn at(s: &Sim, thing: usize) -> [f32; 3] {
    s.world().things[thing].at
}

const HERO: &str = r#""hero": { "shape": "capsule .4 1.6", "body": "character" }"#;
const WALK: &str = r#"fn hero_tick(g, me) {
  me.vx = (held("right") - held("left")) * 5;
  if pressed("jump") && me.grounded { me.vy = 8; }
}"#;

#[test]
fn a_character_stands_from_the_first_tick() {
    let s = sim(HERO, r#"{ "kind": "hero", "at": [0, 0.8, 0] }"#, WALK);
    for tick in 0..60 {
        run(&s, "", 1);
        let (y, grounded) = (at(&s, 1)[1], s.world().things[1].grounded);
        assert!(grounded && (0.8..0.82).contains(&y), "tick {tick}: y {y}, grounded {grounded}");
    }
}

#[test]
fn a_character_neither_sinks_nor_creeps() {
    let kinds = format!(r#"{HERO}, "ramp": {{ "shape": "wedge 4 2 4", "body": "fixed" }}"#);
    let s = sim(
        &kinds,
        r#"{ "kind": "hero", "at": [0, 0.81, 0] }, { "kind": "hero", "at": [8, 2.5, 0] }, { "kind": "ramp", "at": [8, 1, 0] }"#,
        "",
    );
    run(&s, "", 60);
    let before = (at(&s, 1), at(&s, 2));
    run(&s, "", 3000);
    let far = |a: [f32; 3], b: [f32; 3]| (0..3).map(|i| (a[i] - b[i]).abs()).fold(0.0, f32::max);
    assert!(far(before.0, at(&s, 1)) < 0.001, "on the floor: {:?} to {:?}", before.0, at(&s, 1));
    assert!(far(before.1, at(&s, 2)) < 0.001 && at(&s, 2)[1] > 1.5, "on a ramp: {:?} to {:?}", before.1, at(&s, 2));
}

#[test]
fn ramps_are_climbed_unless_they_are_steep() {
    for (ramp, climbs) in [("wedge 4 2 4", true), ("wedge 4 6 4", false)] {
        let kinds = format!(r#"{HERO}, "ramp": {{ "shape": "{ramp}", "body": "fixed" }}"#);
        let height: f32 = if climbs { 1.0 } else { 3.0 };
        let s = sim(
            &kinds,
            &format!(r#"{{ "kind": "hero", "at": [0, 0.81, 3.5] }}, {{ "kind": "ramp", "at": [0, {height}, 0] }}"#),
            "fn hero_tick(g, me) { me.vz = -3; }",
        );
        run(&s, "", 95);
        assert_eq!(at(&s, 1)[1] > 2.0, climbs, "{ramp}: {:?}", at(&s, 1));
    }
}

/// The physics engine's first answer here is a way out at the far edge of the floor.
#[test]
fn characters_stand_on_the_widest_floors() {
    for (floor, middle, hero, height, x, turn) in [
        ("plane 200 200", 0.0, "box .3 .3 .3", 0.15, 0.5, 0),
        ("plane 500 500", 0.0, "box .3 .3 .3", 0.15, 0.0, 0),
        ("cylinder 250 1", -0.5, "cone .5 1.6", 0.8, 0.0, 45),
    ] {
        let json = format!(
            r#"{{ "smolengine": 1, "name": "wide", "kinds": {{ "floor": {{ "shape": "{floor}", "body": "fixed" }},
            "hero": {{ "shape": "{hero}", "body": "character" }} }}, "levels": {{ "one": [
            {{ "kind": "floor", "at": [0, {middle}, 0], "turn": {turn} }}, {{ "kind": "hero", "at": [{x}, {height}, {x}] }} ] }} }}"#
        );
        let s = Sim::new(&Rc::new(Game::parse(&json, "").unwrap()), 1, 0).unwrap();
        run(&s, "", 90);
        let w = s.world();
        assert!(w.things[1].grounded && (w.things[1].at[1] - height).abs() < 0.02, "{hero} on {floor}: {:?}", w.things[1].at);
    }
}

/// Every kind of level starts on a floor, and an earlier version fell through some wide ones.
#[test]
fn characters_stand_on_floors_of_every_size() {
    for (radius, height) in [(0.4, 1.6), (0.5, 2.0), (0.3, 1.0), (0.4, 1.8)] {
        for width in [6, 10, 20, 40, 80, 100, 120, 200, 400] {
            for (x, above) in [(0.0, 0.0), (0.0, 0.01), (0.0, 0.05), (1.3, 0.0)] {
                let y = height / 2.0 + above;
                let json = format!(
                    r#"{{ "smolengine": 1, "name": "floor", "kinds": {{ "floor": {{ "shape": "box {width} 1 {width}", "body": "fixed" }},
                    "hero": {{ "shape": "capsule {radius} {height}", "body": "character" }} }},
                    "levels": {{ "one": [ {{ "kind": "floor", "at": [0, -0.5, 0] }}, {{ "kind": "hero", "at": [{x}, {y}, 0] }} ] }} }}"#
                );
                let g = Rc::new(Game::parse(&json, "").unwrap());
                let s = Sim::new(&g, 1, 0).unwrap();
                let case = format!("capsule {radius} {height} at {x}, {y} on a floor {width} wide");
                assert!(s.world().stuck_together(&g, &s.shared.shapes).is_empty(), "{case} is called stuck");
                run(&s, "", 20);
                let w = s.world();
                assert!(w.things[1].grounded && (w.things[1].at[1] - height / 2.0).abs() < 0.02, "{case}: {:?}", w.things[1]);
            }
        }
    }
}

#[test]
fn steep_sides_hold_a_character_that_fits_between_them() {
    let valley = r#"{ "kind": "ramp", "at": [0, 3, -2] }, { "kind": "ramp", "at": [0, 3, 2], "turn": 180 }"#;
    let gap = |half: f32| {
        format!(r#"{{ "kind": "slab", "at": [{}, 1, 0] }}, {{ "kind": "slab", "at": [{}, 1, 0] }}"#, 2.0 + half, -2.0 - half)
    };
    let kinds = format!(
        r#"{HERO}, "ramp": {{ "shape": "wedge 4 6 4", "body": "fixed" }}, "slab": {{ "shape": "box 4 1 4", "body": "fixed" }}"#
    );
    for (things, lowest) in [(valley.to_string(), 0.8), (gap(0.3), 1.8), (gap(0.35), 1.8), (gap(0.39), 1.8)] {
        let s = sim(&kinds, &format!(r#"{{ "kind": "hero", "at": [0.1, 4, 0.1] }}, {things}"#), WALK);
        run(&s, "", 200);
        let before = at(&s, 1);
        assert!(before[1] > lowest && s.world().things[1].grounded, "{things}: {before:?}");
        run(&s, "", 100);
        assert!((at(&s, 1)[1] - before[1]).abs() < 0.01, "{things}: it moved from {before:?} to {:?}", at(&s, 1));
        run(&s, "tap jump 300", 15);
        assert!(at(&s, 1)[1] > before[1] + 0.5, "{things}: it should be able to jump out");
    }
}

#[test]
fn a_steep_ramp_does_not_shake_who_pushes_against_it() {
    let kinds = format!(r#"{HERO}, "ramp": {{ "shape": "wedge 4 4.2 4", "body": "fixed" }}"#);
    let things = r#"{ "kind": "hero", "at": [0, 0.81, 3.5] }, { "kind": "ramp", "at": [0, 2.1, 0] }"#;
    let s = sim(&kinds, things, "fn hero_tick(g, me) { me.vz = -3; }");
    run(&s, "", 60);
    for tick in 0..120 {
        run(&s, "", 1);
        assert!(at(&s, 1)[1] < 0.9, "tick {tick}: {:?}", at(&s, 1));
    }
}

#[test]
fn a_step_behind_a_thin_wall_does_not_let_anyone_through() {
    let kinds = format!(
        r#"{HERO}, "wall": {{ "shape": "box .1 4 4", "body": "fixed" }}, "step": {{ "shape": "box 4 .2 4", "body": "fixed" }}"#
    );
    let things =
        r#"{ "kind": "hero", "at": [0, 0.81, 0] }, { "kind": "wall", "at": [5, 2, 0] }, { "kind": "step", "at": [7.1, 0.1, 0] }"#;
    for speed in [5, 20, 40, 60, 100, 200] {
        let s = sim(&kinds, things, &format!("fn hero_tick(g, me) {{ me.vx = {speed}; }}"));
        run(&s, "", 80);
        assert!(at(&s, 1)[0] < 4.6, "speed {speed}: {:?}", at(&s, 1));
    }
}

#[test]
fn a_wall_beside_a_slope_does_not_lift_the_feet() {
    let kinds = format!(
        r#"{HERO}, "ramp": {{ "shape": "wedge 4 4 8", "body": "fixed" }}, "wall": {{ "shape": "box 1 9 20", "body": "fixed" }}"#
    );
    let things =
        r#"{ "kind": "hero", "at": [0, 4.6, -2.5] }, { "kind": "ramp", "at": [0, 2, 0] }, { "kind": "wall", "at": [1, 4, 0] }"#;
    let s = sim(&kinds, things, "fn hero_tick(g, me) { me.vz = 3; me.vx = 2; }");
    run(&s, "", 30);
    let in_air = (0..60)
        .filter(|_| {
            run(&s, "", 1);
            !s.world().things[1].grounded
        })
        .count();
    assert!(in_air < 5 && at(&s, 1)[1] < 3.0, "in the air for {in_air} of 60 ticks, at {:?}", at(&s, 1));
}

#[test]
fn characters_see_each_other_where_they_are_now() {
    // Walking into each other: they stop, two radiuses apart, and do not shake.
    for speed in [2, 5, 8] {
        let rules = format!(
            "fn hero_start(g, me) {{ me.dir = if me.x < 0 {{ 1 }} else {{ -1 }}; }} fn hero_tick(g, me) {{ me.vx = me.dir * {speed}; }}"
        );
        let hero = r#""hero": { "shape": "capsule .4 1.6", "body": "character", "fields": { "dir": 0 } }"#;
        let s = sim(hero, r#"{ "kind": "hero", "at": [-3, 0.81, 0] }, { "kind": "hero", "at": [3, 0.81, 0] }"#, &rules);
        run(&s, "", 120);
        for _ in 0..60 {
            run(&s, "", 1);
            let apart = at(&s, 2)[0] - at(&s, 1)[0];
            assert!((0.8..0.83).contains(&apart), "speed {speed}: {apart} apart");
        }
    }
    // Made at the same place: they move apart, not away together.
    let s = sim(HERO, r#"{ "kind": "hero", "at": [0, 0.81, 0] }, { "kind": "hero", "at": [0, 0.81, 0] }"#, "");
    run(&s, "", 120);
    let (a, b) = (at(&s, 1), at(&s, 2));
    assert!(s.world().distance(1, 2) > 0.79 && a.iter().chain(&b).all(|n| n.abs() < 3.0), "{a:?} {b:?}");
    // Moved by a rule from beside a crate: the crate stays.
    let kinds = format!(r#"{HERO}, "crate": {{ "shape": "box 1 1 1", "body": "dynamic" }}"#);
    let s = sim(
        &kinds,
        r#"{ "kind": "hero", "at": [0, 0.81, 0] }, { "kind": "crate", "at": [1.2, 0.5, 0] }"#,
        "fn hero_tick(g, me) { if tick() == 30 { me.x = 10; } }",
    );
    run(&s, "", 60);
    assert!((at(&s, 2)[0] - 1.2).abs() < 0.05 && at(&s, 1)[0] > 9.0, "{:?}", at(&s, 2));
}

/// A bullet moves further in one tick than its own size.
#[test]
fn fast_triggers_touch_what_they_pass() {
    let kinds = r#""bullet": { "shape": "sphere .1", "body": "trigger" }, "wall": { "shape": "box .2 4 4", "body": "fixed" }, "bat": { "shape": "sphere .2", "body": "trigger" }"#;
    let rules = r#"fn bullet_start(g, me) { me.vx = 90; } fn bullet_touch(g, me, other) { if other.kind == "bat" { g.score += 1; } if other.kind == "wall" { g.score += 10; remove(me); } }"#;
    let s = sim(
        kinds,
        r#"{ "kind": "bullet", "at": [0.3, 2, 0] }, { "kind": "wall", "at": [9, 2, 0] }, { "kind": "bat", "at": [4.05, 2, 0] }, { "kind": "bat", "at": [5, 2, 3] }"#,
        rules,
    );
    run(&s, "", 30);
    assert_eq!(s.world().game[0], Value::Int(11), "it passes one bat and hits the wall, once each");
}

#[test]
fn a_trigger_that_turns_around_leaves_what_it_hit() {
    let kinds = r#""ball": { "shape": "sphere .3", "body": "trigger" }, "wall": { "shape": "box 1 4 4", "body": "fixed" }"#;
    let things =
        r#"{ "kind": "ball", "at": [0, 2, 0] }, { "kind": "wall", "at": [-5, 2, 0] }, { "kind": "wall", "at": [5, 2, 0] }"#;
    for speed in [5, 8, 12, 20, 40] {
        let rules = format!(
            "fn ball_start(g, me) {{ me.vx = {speed}; }} fn ball_touch(g, me, other) {{ g.score += 1; me.vx = -me.vx; }}"
        );
        let s = sim(kinds, things, &rules);
        run(&s, "", 600);
        let Value::Int(touches) = s.world().game[0] else { panic!() };
        // The walls are 8.4 apart for the middle of the ball.
        let expected = f64::from(speed) * 10.0 / 8.4;
        assert!((touches as f64 - expected).abs() < 2.0 + expected * 0.1, "speed {speed}: {touches} touches, not {expected}");
    }
}

#[test]
fn a_thin_goal_line_sees_whatever_crosses_it() {
    for (body, shape) in [("dynamic", "sphere .2"), ("character", "capsule .2 .8"), ("moving", "box .3 .3 .3")] {
        for start in 0..10 {
            let kinds = format!(
                r#""ball": {{ "shape": "{shape}", "body": "{body}" }}, "line": {{ "shape": "box .1 9 9", "body": "trigger" }}"#
            );
            let things = format!(r#"{{ "kind": "ball", "at": [0.{start}, 2, 0] }}, {{ "kind": "line", "at": [9, 2, 0] }}"#);
            let rules = "fn ball_tick(g, me) { me.vx = 100; if tick() == 20 { me.x = -50; } } fn line_touch(g, me, other) { if other.kind == \"ball\" { g.score += 1; } }";
            let s = sim(&kinds, &things, rules);
            run(&s, "", 15);
            let touches = s.world().game[0].clone();
            assert!([Value::Int(1), Value::Int(2)].contains(&touches), "{body} from 0.{start}: {touches:?}");
            // Put back by a rule, it does not cross the line on the way.
            run(&s, "", 15);
            assert_eq!(s.world().game[0], touches, "{body} from 0.{start}");
        }
    }
}

/// Thousands of things with long texts would fill a small server.
#[test]
fn a_thing_keeps_only_short_texts() {
    let kinds = r#""note": { "body": "none", "fields": { "text": "" } }"#;
    let write = |n: u32| {
        let rules = format!("fn note_tick(g, me) {{ let s = \"a\"; s.pad({n}, \"b\"); me.text = s; }}");
        sim(kinds, r#"{ "kind": "note", "at": [0, 0, 0] }"#, &rules).step(Default::default())
    };
    assert_eq!(write(1000), Ok(()));
    assert!(write(1001).unwrap_err().contains("cannot set \"text\": it has 1001 letters, and a thing's field holds up to 1000"));
}

#[test]
fn nothing_is_too_fast_for_a_wall() {
    let kinds = format!(r#"{HERO}, "wall": {{ "shape": "box .2 4 4", "body": "fixed" }}"#);
    let s = sim(
        &kinds,
        r#"{ "kind": "hero", "at": [0, 0.81, 0] }, { "kind": "wall", "at": [9, 2, 0] }"#,
        "fn hero_tick(g, me) { me.vx = 300; }",
    );
    run(&s, "", 30);
    assert!((at(&s, 1)[0] - 8.5).abs() < 0.05, "{:?}", at(&s, 1));
}

const JUMPS: &str = r#"fn hero_tick(g, me) {
  me.vx = (held("right") - held("left")) * 5;
  if jump(me, "jump", 1.6) { g.score += 1; }
}"#;

/// The highest point above the start, over some ticks.
fn rise(s: &Sim, thing: usize, input: &str, ticks: u32) -> f32 {
    let from = at(s, thing)[1];
    (0..ticks).map(|_| (run(s, input, 1), at(s, thing)[1] - from).1).fold(0.0, f32::max)
}

#[test]
fn a_jump_rises_exactly_as_high_as_it_says() {
    for (gravity, height) in [(20.0, 1.6), (20.0, 0.05), (9.8, 3.0), (60.0, 2.5), (1.0, 0.5), (200.0, 0.3), (20.0, 40.0)] {
        let json = format!(
            r#"{{ "smolengine": 1, "name": "t", "gravity": {gravity}, "controls": {{ "jump": "Space" }}, "kinds": {{ {HERO},
            "floor": {{ "shape": "box 9 1 9", "body": "fixed" }} }}, "levels": {{ "one": [
            {{ "kind": "floor", "at": [0, -0.5, 0] }}, {{ "kind": "hero", "at": [0, 0.81, 0] }} ] }} }}"#
        );
        let rules = format!(r#"fn hero_tick(g, me) {{ jump(me, "jump", {height}); }}"#);
        let s = Sim::new(&Rc::new(Game::parse(&json, &rules).unwrap()), 1, 0).unwrap();
        run(&s, "", 5);
        let top = rise(&s, 1, "tap jump 10", 400);
        assert!((top - height).abs() < 0.002 * height + 0.001, "gravity {gravity}: {height} became {top}");
        assert!(s.world().things[1].grounded, "landed again");
    }
}

#[test]
fn a_jump_forgives_a_little_and_never_happens_twice() {
    let score = |s: &Sim| s.world().game[0].clone();
    let hero = r#"{ "kind": "hero", "at": [0, 0.81, 0] }"#;
    // The first jump lands on tick 57. A second press just before that waits for the ground; an earlier one is forgotten.
    let s = sim(HERO, hero, JUMPS);
    run(&s, "tap jump 10", 11);
    let landed = (11..200).find(|_| (run(&s, "", 1), s.world().things[1].grounded).1).unwrap();
    for (early, jumps) in [(0, 2), (5, 2), (12, 1), (30, 1)] {
        let s = sim(HERO, hero, JUMPS);
        run(&s, &format!("tap jump 10; tap jump {}", landed - early), 200);
        assert_eq!(score(&s), Value::Int(jumps), "pressed {early} ticks before landing on tick {landed}");
    }
    // Pressed again just after the start: the feet left the ground a moment ago, but the jump is used up.
    let s = sim(HERO, hero, JUMPS);
    run(&s, "tap jump 10; tap jump 12; tap jump 14", 40);
    assert_eq!(score(&s), Value::Int(1));

    // Off the edge of the floor, which is at x = 20.
    let edge = r#"{ "kind": "hero", "at": [19, 0.81, 0] }"#;
    let s = sim(HERO, edge, JUMPS);
    let left = (0..60).find(|_| (run(&s, "hold right 0-60", 1), s.world().tick > 2 && !s.world().things[1].grounded).1).unwrap();
    for (late, jumps) in [(1, 1), (6, 1), (8, 0), (20, 0)] {
        let s = sim(HERO, edge, JUMPS);
        run(&s, &format!("hold right 0-60; tap jump {}", left + late), 60);
        assert_eq!(score(&s), Value::Int(jumps), "pressed {late} ticks after leaving on tick {left}");
    }
}

#[test]
fn a_jump_works_from_a_lift_and_stops_at_a_ceiling() {
    let kinds = format!(
        r#"{HERO}, "lift": {{ "shape": "box 4 .4 4", "body": "moving" }}, "roof": {{ "shape": "box 4 1 4", "body": "fixed" }}"#
    );
    let rules = format!("{JUMPS} fn lift_tick(g, me) {{ me.vy = 2; }}");
    let s = sim(&kinds, r#"{ "kind": "hero", "at": [0, 1.21, 0] }, { "kind": "lift", "at": [0, 0.2, 0] }"#, &rules);
    run(&s, "", 20);
    let top = rise(&s, 1, "tap jump 20", 20);
    assert!((top - 1.6).abs() < 0.05, "from a lift: {top}");
    // The head starts 1 below the roof.
    let s = sim(&kinds, r#"{ "kind": "hero", "at": [0, 0.81, 0] }, { "kind": "roof", "at": [0, 3.1, 0] }"#, JUMPS);
    run(&s, "", 5);
    let top = rise(&s, 1, "tap jump 5", 60);
    assert!((top - 1.0).abs() < 0.03 && s.world().things[1].grounded, "under a roof: {top}");
}

#[test]
fn a_jump_leaves_springs_teleports_and_other_controls_alone() {
    let spring = format!(r#"{HERO}, "spring": {{ "shape": "box 1 .2 1", "body": "trigger" }}"#);
    let things = r#"{ "kind": "hero", "at": [0, 0.81, 0] }, { "kind": "spring", "at": [2, 0.1, 0] }"#;
    let rules = format!(
        "{JUMPS} fn spring_touch(g, me, other) {{ if other.kind == \"hero\" && other.vy <= 0 {{ other.vy = leap(6); }} }}"
    );
    for late in 0..10 {
        let s = sim(&spring, things, &rules);
        let thrown = (0..60).find(|_| (run(&s, "hold right 0-60", 1), s.world().things[1].vel[1] > 1.0).1).unwrap();
        let s = sim(&spring, things, &rules);
        let top = rise(&s, 1, &format!("hold right 0-{}; tap jump {}", thrown + 12, thrown + late), 100);
        assert!((5.95..6.05).contains(&top), "pressed {late} ticks after the spring: {top}");
    }

    let s = sim(
        HERO,
        r#"{ "kind": "hero", "at": [0, 0.81, 0] }"#,
        &format!("{JUMPS} fn floor_tick(g, me) {{ if tick() == 30 {{ let h = nearest(me, \"hero\"); h.y = 20.0; }} }}"),
    );
    run(&s, "tap jump 30; tap jump 33", 60);
    assert_eq!(s.world().game[0], Value::Int(0), "no jump in the air after being put there");

    // Pressed just before landing, it is the jump of that control.
    let two = r#"fn hero_tick(g, me) { jump(me, "jump", 1.0); jump(me, "right", 3.0); }"#;
    let hero = r#"{ "kind": "hero", "at": [0, 2.8, 0] }"#;
    let s = sim(HERO, hero, two);
    let landed = (0..60).find(|_| (run(&s, "", 1), s.world().things[1].grounded).1).unwrap();
    let s = sim(HERO, hero, two);
    let keys = format!("tap right {}", landed - 2);
    run(&s, &keys, landed + 1);
    let top = rise(&s, 1, &keys, 60);
    assert!((top - 3.0).abs() < 0.01, "{top}");
}

#[test]
fn a_fast_lift_does_not_shake_who_jumped_from_it() {
    for speed in [-4, -1, 2, 4] {
        let kinds = format!(r#"{HERO}, "lift": {{ "shape": "box 4 .4 4", "body": "moving" }}"#);
        let s = sim(
            &kinds,
            r#"{ "kind": "hero", "at": [0, 61.21, 0] }, { "kind": "lift", "at": [0, 60.2, 0] }"#,
            &format!("{JUMPS} fn lift_tick(g, me) {{ me.vy = {speed}; }}"),
        );
        // Long enough to catch up with a lift that goes down, and later short enough that a fast one does not catch the jumper.
        run(&s, "", 60);
        let top = rise(&s, 1, "tap jump 60", 22);
        assert!((top - 1.6).abs() < 0.02, "lift at {speed}: {top}");
        // Caught by the lift again, it stays there.
        run(&s, "", 60);
        for _ in 0..30 {
            run(&s, "", 1);
            assert!(s.world().things[1].grounded, "lift at {speed}");
        }
    }
}

#[test]
fn rewinding_in_the_middle_of_a_jump_replays_exactly() {
    // The second press waits for the ground, so the copy must remember it.
    let keys = "hold right 0-100; tap jump 10; tap jump 54; tap jump 100";
    let s = sim(HERO, r#"{ "kind": "hero", "at": [0, 0.81, 0] }"#, JUMPS);
    for stop in [12, 30, 55, 56, 58] {
        let now = s.world().tick;
        run(&s, keys, stop - now);
        let saved = s.snapshot();
        run(&s, keys, 150);
        let first = s.world().hash();
        s.restore(&saved);
        run(&s, keys, 150);
        assert_eq!(first, s.world().hash(), "from tick {stop}");
        s.restore(&saved);
    }
}

#[test]
fn a_ray_sees_the_first_solid_thing_even_before_physics_ran() {
    let kinds = r#""eye": { "body": "none", "fields": { "saw": "" } }, "wall": { "shape": "box 1 4 4", "body": "fixed" },
        "gate": { "shape": "box 1 4 4", "body": "moving" }, "mist": { "shape": "box 1 4 4", "body": "trigger" }"#;
    let things = r#"{ "kind": "eye", "at": [0, 2, 0] }, { "kind": "mist", "at": [2, 2, 0] }, { "kind": "wall", "at": [8, 2, 0] },
        { "kind": "gate", "at": [5, 2, 9] }"#;
    let rules = r#"fn see(me, far) { let t = ray(me, far, 0, 0); me.saw += if t == () { "-" } else { t.kind + " " }; }
        fn eye_start(g, me) {
            see(me, 7.4); see(me, 7.6);
            let gate = nearest(me, "gate");
            gate.z = 0.0; see(me, 7.6);
            remove(gate); see(me, 7.6);
        }"#;
    let s = sim(kinds, things, rules);
    run(&s, "", 1);
    assert_eq!(s.world().things[1].fields[0], Value::Text("-wall gate wall ".into()));
}

#[test]
fn walls_stop_and_low_steps_do_not() {
    let kinds = format!(
        r#"{HERO}, "wall": {{ "shape": "box 1 4 4", "body": "fixed" }}, "step": {{ "shape": "box 4 .2 4", "body": "fixed" }}"#
    );
    let s = sim(
        &kinds,
        r#"{ "kind": "hero", "at": [0, 0.81, 0] }, { "kind": "wall", "at": [3, 2, 0] }, { "kind": "step", "at": [-4, 0.1, 0] }"#,
        WALK,
    );
    run(&s, "hold right 0-2s", 120);
    assert!((at(&s, 1)[0] - 2.1).abs() < 0.05, "the wall stops it at 3 - 0.5 - 0.4, got {}", at(&s, 1)[0]);
    run(&s, "hold left 120-240", 80);
    assert!((at(&s, 1)[1] - 1.0).abs() < 0.05 && at(&s, 1)[0] < -3.0, "it is up on the step: {:?}", at(&s, 1));
}

#[test]
fn a_lift_carries_who_stands_on_it() {
    let kinds = format!(r#"{HERO}, "lift": {{ "shape": "box 3 .5 3", "body": "moving" }}"#);
    let rules = format!("{WALK}\nfn lift_tick(g, me) {{ me.vx = 1; me.vy = if me.y < 3.0 {{ 2 }} else {{ 0 }}; }}");
    let s = sim(&kinds, r#"{ "kind": "hero", "at": [0, 1.07, 0] }, { "kind": "lift", "at": [0, 0, 0] }"#, &rules);
    run(&s, "", 150);
    let (hero, lift) = (at(&s, 1), at(&s, 2));
    assert!((lift[0] - 2.5).abs() < 0.1 && lift[1] >= 3.0, "{lift:?}");
    assert!((hero[0] - lift[0]).abs() < 0.1 && (hero[1] - lift[1] - 1.05).abs() < 0.05, "hero {hero:?} on lift {lift:?}");
}

#[test]
fn crates_fall_and_can_be_pushed() {
    let kinds = format!(r#"{HERO}, "crate": {{ "shape": "box 1 1 1", "body": "dynamic" }}"#);
    let s = sim(&kinds, r#"{ "kind": "hero", "at": [0, 0.81, 0] }, { "kind": "crate", "at": [2, 3, 0] }"#, WALK);
    run(&s, "", 90);
    assert!((at(&s, 2)[1] - 0.5).abs() < 0.02 && (at(&s, 2)[0] - 2.0).abs() < 0.01, "it landed: {:?}", at(&s, 2));
    run(&s, "hold right 90-200", 100);
    assert!(at(&s, 2)[0] > 3.0, "it was pushed: {:?}", at(&s, 2));
}

#[test]
fn touch_rules_run_for_both_and_for_every_body() {
    let kinds = format!(
        r#"{HERO}, "coin": {{ "shape": "sphere .3", "body": "trigger", "fields": {{ "hits": 0 }} }}, "bat": {{ "shape": "sphere .3", "body": "trigger", "fields": {{ "hits": 0 }} }}"#
    );
    let rules = r#"
        fn hero_touch(g, me, other) { if other.kind == "floor" { g.score += 1; } if other.kind == "coin" { g.score += 100; } }
        fn coin_touch(g, me, other) { if other.kind == "hero" { remove(me); } }
        fn bat_touch(g, me, other) { me.hits += 1; other.hits += 1; }"#;
    let s = sim(
        &kinds,
        r#"{ "kind": "coin", "at": [0, 0.9, 0] }, { "kind": "hero", "at": [0, 0.81, 0] }, { "kind": "bat", "at": [5, 3, 0] }, { "kind": "coin", "at": [5, 3.4, 0] }"#,
        rules,
    );
    run(&s, "", 10);
    let w = s.world();
    assert_eq!(w.game[0], Value::Int(110), "10 ticks on the floor, and one coin even though it removed itself first");
    assert_eq!(w.things.len(), 4, "the floor, hero, bat and far coin are left");
    assert!(w.things[2].fields == [Value::Int(10)] && w.things[3].fields == [Value::Int(10)], "{:?}", w.things);
}

const PILE: &str = r#""ball": { "shape": "sphere .3", "body": "dynamic", "bounce": 0.6 }, "crate": { "shape": "box .6 .6 .6", "body": "dynamic" }"#;
/// Makes, removes and kicks things at random, so a rewind has everything to get wrong.
const CHAOS: &str = r#"
    fn hero_tick(g, me) {
      me.vx = (held("right") - held("left")) * 5;
      if tick() % 7 == 0 && count("ball") < 40 { let b = create("ball", random() * 4 - 2, 5, random()); b.vx = random() * 6 - 3; }
      if tick() % 50 == 0 { create("crate", random() * 2, 4, 0); }
    }
    fn ball_touch(g, me, other) { if other.kind == "crate" && random() < 0.05 { g.score += 1; remove(me); } }"#;

fn chaos() -> Sim {
    sim(&format!("{HERO}, {PILE}"), r#"{ "kind": "hero", "at": [-3, 0.81, 0] }"#, CHAOS)
}

#[test]
fn the_same_keys_give_the_same_world() {
    let play = |keys: &str| {
        let s = chaos();
        run(&s, keys, 400);
        s.world().hash()
    };
    assert_eq!(play("hold right 20-200"), play("hold right 20-200"));
    assert_ne!(play("hold right 20-200"), play("hold right 20-201"), "one more tick of a key must show in the hash");
}

#[test]
fn rewinding_in_the_middle_of_a_collision_replays_exactly() {
    let s = chaos();
    let keys = "hold right 20-200; hold left 210-500";
    run(&s, keys, 150);
    let middle: World = s.snapshot();
    run(&s, keys, 350);
    let (end, score) = (s.world().hash(), s.world().game[0].clone());
    assert_ne!(score, Value::Int(0), "nothing was removed, so this proves too little");
    for _ in 0..2 {
        s.restore(&middle);
        assert_eq!(s.world().hash(), middle.hash());
        run(&s, keys, 350);
        assert_eq!(s.world().hash(), end);
    }
}

#[test]
fn rewinding_forgets_what_happened_later() {
    let s =
        sim(HERO, r#"{ "kind": "hero", "at": [0, 0.81, 0] }"#, "fn hero_tick(g, me) { if tick() % 5 == 0 { sound(\"ping\"); } }");
    run(&s, "", 3);
    let start = s.snapshot();
    let ticks = |s: &Sim| s.shared.events.borrow().iter().map(|e| e.tick).collect::<Vec<_>>();
    run(&s, "", 10);
    assert_eq!(ticks(&s), [0, 5, 10]);
    s.restore(&start);
    assert_eq!(ticks(&s), [0]);
    run(&s, "", 10);
    assert_eq!(ticks(&s), [0, 5, 10]);
}

#[test]
fn rewinding_to_the_start_of_a_level_remembers_that_it_began() {
    let s = sim(HERO, r#"{ "kind": "hero", "at": [0, 0.81, 0] }"#, "fn hero_tick(g, me) { if tick() == 5 { level(\"one\"); } }");
    run(&s, "", 6);
    let (then, events) = (s.snapshot(), s.shared.events.borrow().clone());
    assert_eq!(events.len(), 1, "{events:?}");
    run(&s, "", 10);
    s.restore(&then);
    assert_eq!(*s.shared.events.borrow(), events);
}

#[test]
fn levels_change_and_keep_the_game_fields() {
    let json = r#"{ "smolengine": 1, "name": "two", "game": { "score": 0 }, "first": "one", "kinds": { "door": {} },
        "levels": { "one": [{ "kind": "door", "at": [1, 0, 0] }], "two": [{ "kind": "door", "at": [2, 0, 0] }, { "kind": "door", "at": [3, 0, 0] }] } }"#;
    let g = Rc::new(
        Game::parse(
            json,
            r#"fn door_tick(g, me) { g.score += 1; if g.score == 5 { level("two"); } if g.score > 20 { win(); } }"#,
        )
        .unwrap(),
    );
    let s = Sim::new(&g, 1, g.first).unwrap();
    run(&s, "", 5);
    assert_eq!((s.world().things.len(), s.world().level, s.world().game[0].clone()), (2, 1, Value::Int(5)));
    run(&s, "", 50);
    assert_eq!((s.world().over.clone(), s.world().tick), (Some(Over::Won), 13), "the world stops when the game is over");
}

/// The rules a fresh agent wrote from the guide alone, on the real engine. The checks are those in gate/README.md.
mod gate {
    use super::*;

    fn start(score: i64, hp: i64, speed: i64, need: i64, things: &str) -> Sim {
        let json = format!(
            r#"{{ "smolengine": 1, "name": "gate", "game": {{ "score": {score} }}, "sounds": {{ "ping": "sine 880 .1" }}, "levels": {{ "one": [{things}] }}, "kinds": {{
            "player": {{ "shape": "sphere .5", "body": "trigger", "fields": {{ "hp": {hp}, "safe_until": 0 }} }}, "coin": {{ "shape": "sphere .5", "body": "trigger" }},
            "bat": {{ "shape": "sphere .5", "body": "trigger" }}, "guard": {{ "shape": "sphere .5", "body": "moving", "fields": {{ "speed": {speed} }} }},
            "spikes": {{ "shape": "box 1 1 1", "body": "fixed" }}, "gate": {{ "shape": "box 1 1 1", "body": "moving", "fields": {{ "need": {need}, "start_y": 0.0 }} }},
            "nest": {{ "fields": {{ "timer": 0 }} }} }} }}"#
        );
        let g = Game::parse(&json, include_str!("gate/game.rhai")).unwrap_or_else(|e| panic!("{e:#?}"));
        Sim::new(&Rc::new(g), 1, 0).unwrap_or_else(|e| panic!("{e:#?}"))
    }

    fn count(s: &Sim, kind: &str) -> usize {
        s.world().alive(s.shared.game.kind(kind).unwrap()).count()
    }

    #[test]
    fn coin() {
        let s = start(0, 5, 2, 3, r#"{ "kind": "coin", "at": [0, 0, 0] }, { "kind": "bat", "at": [0, 0, 0] }"#);
        run(&s, "", 3);
        assert_eq!((s.world().game[0].clone(), count(&s, "coin")), (Value::Int(0), 1), "a bat takes nothing");
        let s = start(0, 5, 2, 3, r#"{ "kind": "coin", "at": [0, 0, 0] }, { "kind": "player", "at": [0, 0, 0] }"#);
        run(&s, "", 3);
        let sounds = s.shared.events.borrow().iter().filter(|e| e.what == smolengine::sim::What::Sound("ping".into())).count();
        assert_eq!((s.world().game[0].clone(), count(&s, "coin"), sounds), (Value::Int(1), 0, 1));
    }

    #[test]
    fn patrol() {
        let s = start(0, 5, 5, 3, r#"{ "kind": "guard", "at": [0, 0, 0] }"#);
        let xs: Vec<f32> = (0..600)
            .map(|_| {
                run(&s, "", 1);
                at(&s, 0)[0]
            })
            .collect();
        let (low, high) = (xs.iter().copied().fold(0.0, f32::min), xs.iter().copied().fold(0.0, f32::max));
        assert!((-3.1..=-2.9).contains(&low) && (2.9..=3.1).contains(&high), "{low} to {high}");
    }

    #[test]
    fn spikes() {
        for (hp, over) in [(5, None), (3, Some(Over::Lost("spikes".into())))] {
            let s = start(0, hp, 2, 3, r#"{ "kind": "player", "at": [0, 0, 0] }, { "kind": "spikes", "at": [0, -0.9, 0] }"#);
            run(&s, "", 150);
            assert_eq!((s.world().things[0].fields[0].clone(), s.world().over.clone()), (Value::Int(hp - 3), over));
        }
    }

    #[test]
    fn rising_gate() {
        for (score, rise) in [(2, 0.0), (3, 3.0)] {
            let s = start(score, 5, 2, 3, r#"{ "kind": "gate", "at": [4, 1.5, 0] }"#);
            run(&s, "", 200);
            assert!((at(&s, 0)[1] - 1.5 - rise).abs() <= 0.05, "score {score}: {:?}", at(&s, 0));
        }
    }

    #[test]
    fn nest() {
        let s = start(0, 5, 2, 3, r#"{ "kind": "nest", "at": [2, 5, 0] }"#);
        run(&s, "", 400);
        assert_eq!(count(&s, "bat"), 3);
        s.shared.world.borrow_mut().remove(1);
        run(&s, "", 90);
        assert_eq!(count(&s, "bat"), 3);
    }
}
