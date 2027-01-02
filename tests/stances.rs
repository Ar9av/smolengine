//! What somebody does with the whole body: stances with their own height and movements, climbing, movements that go somewhere,
//! and hands that reach for something. And lifts, which stop before they press anybody into a ceiling.

use rapier3d::glamx::Vec3;
use smolengine::play::Inputs;
use smolengine::sim::{Sim, What};
use smolengine::world::{Game, Value};
use std::rc::Rc;

const LOW: &str =
    r#""fields": { "low": false }, "stances": [{ "name": "upright" }, { "name": "crouched", "when": "low", "high": 1 }]"#;
const DUCK: &str = "fn hero_tick(g, me) { me.low = held(\"duck\") == 1; me.vz = held(\"ahead\") * 2; }";

/// A game with a floor, whose top is at y = 0. The hero is 1.8 high, and `more` says what else he is.
fn open(more: &str, kinds: &str, things: &str, rules: &str) -> Result<Sim, String> {
    let json = format!(
        r##"{{ "smolengine": 1, "name": "T", "gravity": 20, "controls": {{ "ahead": "W", "duck": "C", "up": "E" }}, "game": {{ "log": "" }},
        "kinds": {{ "floor": {{ "shape": "box 40 1 40", "body": "fixed" }}, "box": {{ "shape": "box 4 1 4", "body": "fixed" }},
            "hero": {{ "shape": "capsule .3 1.8", "body": "character" {more} }} {kinds} }},
        "levels": {{ "a": [{{ "kind": "floor", "at": [0, -0.5, 0] }}, {{ "kind": "hero", "at": [0, 0.91, 0] }} {things}] }} }}"##
    );
    let load = |_: &str| Ok(std::fs::read("games/stroll/assets/figure.glb").unwrap());
    let game = Game::open(&json, rules, &load).map_err(|e| e.join("\n"))?;
    Sim::new(&Rc::new(game), 1, 0).map_err(|e| e.join("\n"))
}

fn run(s: &Sim, input: &str, ticks: u32) {
    let input = Inputs::parse(input, &["ahead", "duck", "up"]).unwrap();
    (0..ticks).for_each(|n| s.step(input.keys(n)).unwrap());
}

fn hero(s: &Sim) -> [f32; 3] {
    s.world().things[1].at
}

fn stance(s: &Sim) -> Value {
    s.world().things[1].fields.last().unwrap().clone()
}

fn text(t: &str) -> Value {
    Value::Text(t.into())
}

#[test]
fn nothing_that_moves_presses_anybody_into_something_else() {
    let lift = r#", "lift": { "shape": "box 4 .4 4", "body": "moving" }"#;
    let things = |lift: f32, roof: f32| {
        format!(r#", {{ "kind": "lift", "at": [0, {lift}, 0] }}, {{ "kind": "box", "at": [0, {roof}, 0] }}"#)
    };
    for rules in [
        "fn lift_tick(g, me) { me.vy = 2; }",
        "fn lift_tick(g, me) { me.vy = 20; }",
        "fn lift_start(g, me) { glide(me, 0, 9, 0, 2); }",
        "fn lift_tick(g, me) { me.vy = 2; } fn hero_tick(g, me) { if tick() == 40 { me.vy = 9; } }",
    ] {
        // He starts on the lift, and the roof is at 4.
        let s = open("", lift, &things(0.0, 4.5), &format!("{rules} fn hero_start(g, me) {{ me.y = 1.11; }}")).unwrap();
        for tick in 0..300 {
            run(&s, "", 1);
            let (head, lift) = (hero(&s)[1] + 0.9, s.world().things[2].at[1] + 0.2);
            assert!(head < 4.02 && lift < head - 1.8 + 0.02, "{rules}, tick {tick}: head {head}, lift {lift}");
        }
        assert!(hero(&s)[1] + 0.9 > 3.5, "it came up to the roof: {rules}");
        // It goes on when he is gone.
        s.shared.world.borrow_mut().things[1].at = [9.0, 0.91, 0.0];
        run(&s, "", 300);
        assert!(s.world().things[2].at[1] > 8.0, "{rules}");
    }
    let s = open("", lift, &things(4.0, 20.0), "fn lift_tick(g, me) { me.vy = -3; }").unwrap();
    run(&s, "", 200);
    let (head, lift) = (hero(&s)[1] + 0.9, s.world().things[2].at[1] - 0.2);
    assert!(hero(&s)[1] > 0.89 && lift > head - 0.02 && lift < head + 0.2, "one that comes down rests on him: {lift}, {head}");
}

#[test]
fn who_crouches_fits_under_what_is_low_and_gets_up_after_it() {
    let beam = r#", { "kind": "box", "at": [0, 1.7, 4] }"#;
    let s = open(&format!(", {LOW}"), "", beam, DUCK).unwrap();
    run(&s, "hold ahead 200", 200);
    assert!(hero(&s)[2] < 1.8, "upright it is a wall: {:?}", hero(&s));
    run(&s, "hold ahead,duck 90", 90);
    let inside = hero(&s);
    assert!(
        inside[2] > 2.5 && (inside[1] - 0.91).abs() < 0.01,
        "low he goes under it, with his feet where they were: {inside:?}"
    );
    // He lets go of the key under it.
    run(&s, "", 30);
    assert_eq!(stance(&s), text("crouched"), "nobody stands up through a ceiling");
    run(&s, "hold ahead 160", 160);
    assert_eq!(stance(&s), text("upright"));
    assert!(hero(&s)[2] > 6.3 && (hero(&s)[1] - 0.91).abs() < 0.01);
    // A ball flies over who is low, and hits who stands.
    let ray = "fn box_tick(g, me) { let hit = ray(me, 0, 0, -6); g.log = if hit == () { \"\" } else { hit.kind }; }";
    let s = open(&format!(", {LOW}"), "", r#", { "kind": "box", "at": [0, 1.5, 5] }"#, &format!("{DUCK} {ray}")).unwrap();
    run(&s, "", 20);
    assert_eq!(s.world().game[0], text("hero"));
    run(&s, "hold duck 20", 20);
    assert_eq!(s.world().game[0], text(""));
}

#[test]
fn a_climb_ends_on_the_edge_or_does_not_begin() {
    let rules = "fn hero_tick(g, me) { me.vz = held(\"ahead\") * 2; if pressed(\"up\") { g.log = `${climb(me, 2)}`; } }";
    let goes = |more: &str, kinds: &str, things: &str| {
        let s = open(more, kinds, things, rules).unwrap();
        run(&s, "hold ahead 60", 60);
        let from = hero(&s);
        run(&s, "tap up", 1);
        let began = s.world().game[0] == text("true");
        let mut last = hero(&s);
        for _ in 0..100 {
            run(&s, "", 1);
            let now = hero(&s);
            assert!(Vec3::from(now).distance(last.into()) < 0.12, "no jump from {last:?} to {now:?}");
            last = now;
        }
        (began, from, last, s)
    };
    let (began, from, to, s) = goes("", "", r#", { "kind": "box", "at": [0, 1, 3] }"#);
    assert!(began && (to[1] - 2.41).abs() < 0.03 && to[2] > from[2] + 0.5 && s.world().things[1].grounded, "{from:?} to {to:?}");
    let same = |n: (bool, [f32; 3], [f32; 3], Sim)| !n.0 && (n.1[1] - n.2[1]).abs() < 0.01;
    assert!(same(goes("", "", r#", { "kind": "box", "at": [0, 1.7, 3] }"#)), "too high");
    assert!(same(goes("", "", "")), "nothing there");
    assert!(
        same(goes("", "", r#", { "kind": "box", "at": [0, 1, 3] }, { "kind": "box", "at": [0, 3.3, 3] }"#)),
        "no room on top"
    );
    assert!(
        same(goes("", "", r#", { "kind": "box", "at": [0, 1, 3] }, { "kind": "box", "at": [0, 3, -0.5] }"#)),
        "no room above"
    );
    // What he climbs on can be on its way.
    let (_, _, to, s) =
        goes("", r#", "ship": { "shape": "box 4 1 4", "body": "moving" }"#, r#", { "kind": "ship", "at": [0, 1, 3] }"#);
    assert!((to[1] - 2.41).abs() < 0.03);
    s.shared.world.borrow_mut().things[1].at = [0.0, 0.91, 0.6];
    run(&s, "", 20);
    s.shared.world.borrow_mut().things[2].vel = [0.5, 0.0, 0.0];
    run(&s, "tap up", 120);
    let (me, ship) = (hero(&s), s.world().things[2].at);
    assert!((me[1] - 2.41).abs() < 0.03 && ship[0] > 0.9 && (me[0] - ship[0]).abs() < 0.2, "{me:?} on {ship:?}");
}

const ROLLS: &str = r#", "model": "a.glb", "moves": { "roll": { "move": "Roll", "root": 3, "at": { "low": 0.1, "up": [0.5, 0.7] } } },
    "fields": { "tired": 0 }, "stances": [{ "name": "upright" }, { "name": "rolling", "act": "roll", "high": 0.9, "to": { "sits": { "when": "ended && tired > 2" } } },
        { "name": "sits", "moves": { "idle": "Crouch_Idle" }, "to": { "upright": "seconds > 0.5" } }]"#;
const TURNS: &str = "fn hero_tick(g, me) { if tick() == 5 { me.stance = \"rolling\"; } }
    fn hero_low(g, me) { g.log += `low ${tick()} `; } fn hero_up(g, me) { g.log += `up ${tick()} `; }";

#[test]
fn a_movement_can_carry_who_does_it_and_tell_more_than_once() {
    let s = open(ROLLS, "", "", TURNS).unwrap();
    run(&s, "", 30);
    assert_eq!(stance(&s), text("rolling"));
    run(&s, "", 70);
    let to = hero(&s);
    assert!((to[2] - 3.0).abs() < 0.02 && to[0].abs() < 1e-4 && (to[1] - 0.91).abs() < 0.01, "3 ahead: {to:?}");
    assert_eq!((stance(&s), s.world().game[0].clone()), (text("upright"), text("low 11 up 35 up 47 ")));
    assert!(s.shared.events.borrow().iter().any(|e| e.what == What::Act(2, "rolling".into())));
    // Turned around, it goes the other way, and a wall stops it.
    let wall = r#", { "kind": "box", "at": [0, 0.5, -3.5] }"#;
    let s = open(ROLLS, "", wall, &format!("fn hero_start(g, me) {{ me.turn = 180; }} {TURNS}")).unwrap();
    run(&s, "", 100);
    assert!((hero(&s)[2] + 1.2).abs() < 0.03, "{:?}", hero(&s));
    // Who is tired sits for half a second, as the game file says.
    let s = open(ROLLS, "", "", &format!("fn hero_start(g, me) {{ me.tired = 3; }} {TURNS}")).unwrap();
    run(&s, "", 70);
    assert_eq!(stance(&s), text("sits"));
    run(&s, "", 30);
    assert_eq!(stance(&s), text("upright"));
}

#[test]
fn a_hand_goes_to_a_place_and_back() {
    let rules = "fn hero_start(g, me) { reach(me, \"hand\", -0.35, 1.25, 0.35); }
        fn hero_tick(g, me) { if tick() == 60 { reach(me, \"hand\", ()); reach(me, \"left hand\", nearest(me, \"box\"), 0.3, 0.6, -2); } }";
    let s = open(r#", "model": "a.glb""#, "", r#", { "kind": "box", "at": [0, 0.5, 2.4] }"#, rules).unwrap();
    let hands = || {
        let (w, g, mut rows) = (s.world(), &s.shared.game, Vec::new());
        let t = &w.things[1];
        g.kinds[t.kind].figure.as_ref().unwrap().pose(&t.motion, 0, None, &mut rows);
        [11, 14].map(|b: usize| Vec3::new(rows[b * 12 + 3], rows[b * 12 + 7], rows[b * 12 + 11]) + Vec3::from(t.at))
    };
    run(&s, "", 1);
    let rest = hands();
    run(&s, "", 50);
    let there = hands();
    assert!(there[0].distance(Vec3::new(-0.35, 1.25, 0.35)) < 0.02, "{there:?}");
    assert!(there[1].distance(rest[1]) < 0.05, "the other one stays");
    run(&s, "", 50);
    let there = hands();
    assert!(there[0].distance(rest[0]) < 0.08 && there[1].distance(Vec3::new(0.3, 1.1, 0.4)) < 0.02, "{rest:?} {there:?}");
}

#[test]
fn check_says_what_is_wrong_with_a_stance() {
    for (more, rules, wanted) in [
        (r#""stances": [{ "name": "a" }, { "name": "b" }]"#, "", "stances.b: nothing leads here"),
        (
            r#""stances": [{ "name": "a" }, { "name": "b", "when": "lwo" }], "fields": { "low": true }"#,
            "",
            "did you mean \"low\"",
        ),
        (
            r#""stances": [{ "name": "a" }, { "name": "b", "when": "low > 1" }], "fields": { "low": true }"#,
            "",
            "write low or !low",
        ),
        (r#""stances": [{ "name": "a" }, { "name": "b", "when": "fast" }]"#, "", "compare it with a number"),
        (r#""stances": [{ "name": "a" }, { "name": "b", "when": "ended" }]"#, "", "needs \"act\""),
        (r#""stances": [{ "name": "a" }, { "name": "b", "when": "fast > 1", "high": 0.2 }]"#, "", "must be a number from 0.6"),
        (r#""stances": [{ "name": "a" }, { "name": "b", "when": "fast > 1", "act": "jup" }]"#, "", "unknown movement \"jup\""),
        (r#""stances": [{ "name": "a", "to": { "c": "fast > 1" } }]"#, "", "\"c\""),
        (r#""stances": [{ "name": "a" }], "fields": { "fast": 1 }"#, "", "give it another"),
        (
            r#""stances": [{ "name": "a" }, { "name": "b", "when": "fast > 1" }]"#,
            "fn hero_tick(g, me) { if me.stance == \"c\" { } }",
            "unknown stance \"c\"",
        ),
        (
            r#""stances": [{ "name": "a" }, { "name": "b", "when": "fast > 1" }]"#,
            "fn hero_tick(g, me) { me.stance = \"c\"; }",
            "unknown stance \"c\"",
        ),
        (
            r#""model": "a.glb", "stances": [{ "name": "a" }, { "name": "b", "when": "fast > 1", "moves": { "idle": "Crouch" } }]"#,
            "",
            "unknown movement \"Crouch\"",
        ),
        (
            r#""model": "a.glb", "moves": { "steps": [{ "move": "Walk" , "ahead": 1 }, { "move": "Run", "ahead": 1 }] }"#,
            "",
            "same speed",
        ),
        (r#""model": "a.glb", "moves": { "wave": { "move": "Wave", "root": true } }"#, "", "stays in its place"),
        (r#""model": "a.glb", "moves": { "wave": { "move": "Wave", "at": { "ping": [0.1, 9] } } }"#, "", "at.ping"),
        (r#""model": "a.glb", "moves": { "wave": { "move": "Wave", "at": { "ping": 0.1 } } }"#, "", "write fn hero_ping(g, me)"),
        ("\"model\": \"a.glb\"", "fn hero_tick(g, me) { reach(me, \"foot\", ()); }", "unknown hand \"foot\""),
    ] {
        let said = open(&format!(", {more}"), "", "", rules).err().unwrap_or_default();
        assert!(said.contains(wanted), "{more} {rules}\n  wanted: {wanted}\n  said: {said}");
    }
}

#[test]
fn movements_blend_by_speed_and_direction_and_the_second_hand_helps() {
    let steps =
        r#", "model": "a.glb", "moves": { "steps": [{ "move": "Walk", "ahead": 1.4 }, { "move": "Crouch_Left", "left": 1 }] }"#;
    let bones = |more: &str, rules: &str| {
        let s = open(more, r#", "stick": { "shape": "box .05 .6 .05", "body": "none" }"#, "", rules).unwrap();
        run(&s, "", 60);
        let (w, g, mut rows) = (s.world(), &s.shared.game, Vec::new());
        let t = &w.things[1];
        g.kinds[t.kind].figure.as_ref().unwrap().pose(&t.motion, 0, None, &mut rows);
        [1, 11, 14].map(|b: usize| Vec3::new(rows[b * 12 + 3], rows[b * 12 + 7], rows[b * 12 + 11]))
    };
    // How high the hips are: the one to the left is a low one.
    let hips = |x: f32, z: f32| bones(steps, &format!("fn hero_tick(g, me) {{ me.vx = {x:?}; me.vz = {z:?}; }}"))[0].y;
    let (ahead, left, both, right) = (hips(0.0, 1.4), hips(1.0, 0.0), hips(0.5, 0.7), hips(-1.0, 0.0));
    // In the middle between the two it is as far from standing, so that is a third of it.
    assert!(ahead - left > 0.3 && (both - (2.0 * ahead + left) / 3.0).abs() < 0.04, "{ahead} {left} {both}");
    assert!(right > ahead - 0.05, "nothing is there for the right, so he stands: {right}");
    let holds = |second: &str| {
        let more = format!(r#", "model": "a.glb", "carries": {{ "stick": {{ "on": "hand", "at": [0, 0, 0] {second} }} }}"#);
        let [_, right, left] = bones(&more, "fn hero_start(g, me) { reach(me, \"hand\", -0.1, 1.1, 0.4); }");
        right.distance(left)
    };
    assert!(
        holds("") > 0.4 && holds(r#", "second": [0.15, 0, 0]"#) < 0.35,
        "{} {}",
        holds(""),
        holds(r#", "second": [0.15, 0, 0]"#)
    );
}
