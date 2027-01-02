//! Joints and motors, cars, water, blasts, and things that break.
use smolengine::play::Inputs;
use smolengine::sim::{Sim, What};
use smolengine::world::{Game, Value};
use std::rc::Rc;

/// A wide floor whose top is at 0.
fn open(kinds: &str, things: &str, rules: &str) -> Result<Sim, Vec<String>> {
    let json = format!(
        r##"{{ "smolengine": 1, "name": "test", "controls": {{ "gas": "W", "back": "S", "left": "A" }}, "game": {{ "n": 0 }},
        "kinds": {{ "floor": {{ "shape": "box 400 1 400", "body": "fixed" }}, "post": {{ "shape": "box .2 .2 .2", "body": "fixed" }},
          "crate": {{ "shape": "box 1 1 1", "body": "dynamic" }}, "tire": {{ "shape": "cylinder .4 .3", "body": "none" }},
          "car": {{ "shape": "box 1.8 .6 4", "body": "dynamic", "wheels": {{ "kind": "tire", "at": [0.9, -0.3, 1.3] }} }}, {kinds} }},
        "levels": {{ "one": [ {{ "kind": "floor", "at": [0, -0.5, 0] }}, {things} ] }} }}"##
    );
    Sim::new(&Rc::new(Game::parse(&json, rules)?), 1, 0)
}

fn sim(kinds: &str, things: &str, rules: &str) -> Sim {
    open(kinds, things, rules).unwrap_or_else(|e| panic!("{e:#?}"))
}

fn run(s: &Sim, input: &str, ticks: u32) {
    let input = Inputs::parse(input, &["gas", "back", "left"]).unwrap();
    for _ in 0..ticks {
        let tick = s.world().tick;
        s.step(input.keys(tick)).unwrap();
    }
}

fn at(s: &Sim, i: usize) -> [f32; 3] {
    s.world().things[i].at
}

const X: &str = r#""x": {}"#;
const PAIR: &str = r#"{ "kind": "post", "at": [0, 8, 0] }, { "kind": "crate", "at": [0, 8, 0] }"#;

/// What holds a crate to a post, with a place for the joint.
fn joined(how: &str, place: &str, more: &str) -> Sim {
    let rules = format!(r#"fn crate_start(g, me) {{ me.x = {place}; join(me, nearest(me, "post"), "{how}", 0, 8, 0); {more} }}"#);
    sim(X, PAIR, &rules)
}

#[test]
fn each_joint_leaves_only_its_own_way_to_move() {
    let weld = joined("weld", "2", "");
    run(&weld, "", 300);
    let [x, y, _] = at(&weld, 2);
    assert!((x - 2.0).abs() < 0.05 && (y - 8.0).abs() < 0.1, "weld {x} {y}");

    for how in ["ball", "hinge z"] {
        let s = joined(how, "2", "");
        let mut low = 8.0_f32;
        for _ in 0..200 {
            run(&s, "", 1);
            let [x, y, z] = at(&s, 2);
            assert!((x.hypot(y - 8.0) - 2.0).abs() < 0.05 && z.abs() < 0.05, "{how}: {x} {y} {z}");
            low = low.min(y);
        }
        assert!(low < 6.1, "{how} only swung down to {low}");
    }

    let limited = joined("hinge z -30 30", "2", "");
    run(&limited, "", 300);
    assert!((at(&limited, 2)[1] - 7.0).abs() < 0.1, "stops at 30 degrees: {:?}", at(&limited, 2));

    let slide = joined("slide y -3 1", "2", "");
    run(&slide, "", 300);
    let [x, y, z] = at(&slide, 2);
    assert!((x - 2.0).abs() < 0.05 && (y - 5.0).abs() < 0.1 && z.abs() < 0.05, "slide {x} {y} {z}");

    let rope = joined("rope 3", "1", "");
    run(&rope, "", 1200);
    let [x, y, _] = at(&rope, 2);
    assert!(x.hypot(y - 8.0) < 3.1 && y < 6.0, "rope {x} {y}");

    let spring = joined("spring 2", "0", "me.y = 7;");
    run(&spring, "", 1200);
    assert!((4.5..6.0).contains(&at(&spring, 2)[1]), "spring {:?}", at(&spring, 2));
}

#[test]
fn motors_turn_and_cutting_lets_go() {
    let s = joined("hinge y", "0", "motor(me, 90);");
    run(&s, "", 180);
    // 90 degrees in a second: after three it looks the other way around.
    let turn = s.world().things[2].turn;
    assert!((turn.abs() - 270.0).abs().min((turn + 90.0).abs()) < 8.0, "{turn}");
    let s = sim(
        X,
        PAIR,
        r#"fn crate_tick(g, me) { if tick() == 0 { join(me, nearest(me, "post"), "weld"); } if tick() == 60 { cut(me); } }"#,
    );
    run(&s, "", 60);
    assert!(at(&s, 2)[1] > 7.9);
    run(&s, "", 200);
    assert!((at(&s, 2)[1] - 0.5).abs() < 0.02);
}

#[test]
fn a_motor_goes_to_an_angle_and_a_ball_leans_only_so_far() {
    let door = joined("hinge y", "0", "motor(me, -60, \"to\");");
    run(&door, "", 120);
    assert!((door.world().things[2].turn + 60.0).abs() < 0.1, "{}", door.world().things[2].turn);
    let arm = joined("slide x", "0", "motor(me, 3, \"to\");");
    run(&arm, "", 120);
    assert!((at(&arm, 2)[0] - 3.0).abs() < 0.01, "{:?}", at(&arm, 2));
    let lamp = joined("ball 40", "2", "");
    run(&lamp, "", 400);
    let down = (8.0 - at(&lamp, 2)[1]) / 2.0;
    assert!((down - 40_f32.to_radians().sin()).abs() < 0.01, "it hangs at {:?}", at(&lamp, 2));
}

#[test]
fn a_motor_is_as_strong_as_it_says_and_a_joint_tells_how_it_is() {
    // A crate with the weight 20 at the end of an arm of 2 turns with a force of 40.
    let holds = |how: &str, motor: &str| {
        let s = joined(how, "2", motor);
        run(&s, "", 200);
        at(&s, 2)[1]
    };
    assert!((holds("hinge z", "motor(me, 0, \"to\", 60);") - 8.0).abs() < 0.3);
    assert!(holds("hinge z -80 80", "motor(me, 0, \"to\", 20);") < 7.0);
    assert!((holds("slide y -3 3", "motor(me, 1, \"to\", 30);") - 9.0).abs() < 0.2);
    assert!((holds("slide y -3 3", "motor(me, 1, \"to\", 10);") - 5.0).abs() < 0.1);
    let tells = |how: &str, place: &str, motor: &str, ticks: u32| {
        let rules = format!(
            r#"fn crate_start(g, me) {{ me.x = {place}; join(me, nearest(me, "post"), "{how}", 0, 8, 0); {motor} }}
            fn crate_tick(g, me) {{ let j = joint(me); print(if j == () {{ "none" }} else {{ `${{j.thing.kind}} ${{j.at.round()}} ${{(j.strain * 10).round()}}` }}); }}"#
        );
        let s = sim(X, PAIR, &rules);
        run(&s, "", ticks);
        said(&s).pop().unwrap().1
    };
    assert_eq!(tells("hinge y", "0", "motor(me, -60, \"to\");", 100), "post -60.0 0.0");
    assert_eq!(tells("slide x", "0", "motor(me, 3, \"to\");", 100), "post 3.0 0.0");
    assert_eq!(tells("ball 40", "2", "", 400), "post 40.0 0.0");
    assert_eq!(tells("rope 3", "0", "", 400), "post 3.0 0.0");
    assert_eq!(tells("weld break 40", "0", "", 100), "post 0.0 5.0", "it holds half of what it can");
    assert_eq!(tells("weld break 19", "0", "", 100), "none");
}

#[test]
fn a_joint_breaks_above_a_force_and_both_hear_of_it() {
    // A crate of 1 unit has the mass 1, and gravity is 20.
    let hang = |how: &str, more: &str| {
        let rules = format!(
            r#"fn crate_start(g, me) {{ if me.y == 8 {{ join(me, nearest(me, "post"), "{how}"); {more} }} }}
            fn crate_break(g, me, other) {{ if other.kind == "post" {{ g.n += 1; }} }} fn post_break(g, me, other) {{ g.n += 10; }}"#
        );
        let s = sim(X, PAIR, &rules);
        run(&s, "", 100);
        (s.world().joints(), s.world().game[0].to_string(), at(&s, 2)[1] < 1.0)
    };
    for how in ["weld", "ball", "hinge x"] {
        assert_eq!(hang(&format!("{how} break 21"), ""), (1, "0".into(), false), "{how} holds");
        assert_eq!(hang(&format!("{how} break 19"), ""), (0, "11".into(), true), "{how} breaks");
    }
    // A blow is over in a moment, and the harder it is the more it breaks.
    let blow = "let b = create(\"crate\", -3, 8.1, 0); b.vx = SPEED;";
    assert_eq!(hang("weld break 2000", &blow.replace("SPEED", "10")).0, 1);
    assert_eq!(hang("weld break 2000", &blow.replace("SPEED", "40")).0, 0);
    // What moves by itself still gets where it was going.
    let kinds = r#""lift": { "shape": "box 2 1 2", "body": "moving" }"#;
    let things = format!(r#"{PAIR}, {{ "kind": "lift", "at": [9, 1, 0] }}, {{ "kind": "crate", "at": [9, 2, 0] }}"#);
    let rules = r#"fn crate_start(g, me) { if me.y == 8 { join(me, nearest(me, "post"), "weld break 500"); } }
        fn lift_tick(g, me) { me.vy = 1; me.turn += 1; }"#;
    let s = sim(kinds, &things, rules);
    run(&s, "", 120);
    assert!((at(&s, 3)[1] - 3.0).abs() < 0.01 && (at(&s, 4)[1] - 4.0).abs() < 0.05, "{:?} {:?}", at(&s, 3), at(&s, 4));
}

const DRIVE: &str = r#"fn car_tick(g, me) { drive(me, held("gas") - held("back"), held("left")); }"#;

#[test]
fn a_car_stands_drives_turns_and_brakes() {
    let s = sim(X, r#"{ "kind": "car", "at": [0, 0.7, 0] }"#, DRIVE);
    run(&s, "", 120);
    let [x, y, z] = at(&s, 1);
    assert!(x.abs() < 0.01 && z.abs() < 0.01 && (y - 0.7).abs() < 0.08, "it stands at {x} {y} {z}");
    run(&s, "hold gas 120-360", 240);
    let [x, y, z] = at(&s, 1);
    assert!(z > 35.0 && x.abs() < 0.5 && (0.5..0.9).contains(&y), "straight on to {x} {y} {z}");
    let w = s.world();
    let wheel = w.things.iter().filter(|t| t.kind != w.things[1].kind).map(|t| t.at[1]).fold(0.0, f32::max);
    assert!((wheel - 0.4).abs() < 0.1, "the wheels are on the ground: {wheel}");
    drop(w);
    run(&s, "hold gas 360-420; hold left 360-420", 60);
    assert!((15.0..100.0).contains(&s.world().things[1].turn), "turned to {}", s.world().things[1].turn);
    run(&s, "hold back 420-560", 140);
    let speed = s.world().things[1].vel;
    assert!(speed[2] < 1.0, "{speed:?}");
}

/// A car with its own wheels, and what its rule prints when the gear changes.
fn racer(wheels: &str, place: &str, rules: &str) -> Sim {
    let kinds = format!(
        r#""racer": {{ "shape": "box 1.8 .6 4", "body": "dynamic", "fields": {{ "gear": 1 }}, "wheels": {{ "kind": "tire", "at": [0.9, -0.3, 1.3], {wheels} }} }},
        "ice": {{ "shape": "box 60 .2 400", "body": "fixed" }}"#
    );
    sim(&kinds, &format!(r#"{{ "kind": "racer", "at": [{place}] }}, {{ "kind": "ice", "at": [100, 0, 0] }}"#), rules)
}

#[test]
fn an_engine_shifts_through_its_gears() {
    let rules = r#"fn racer_tick(g, me) {
            drive(me, held("gas") - held("back"), 0);
            if tick() == 700 { gear(me, 2); }
            let now = engine(me);
            if now.gear != me.gear { me.gear = now.gear; print(now.gear); }
            g.n = now.turns;
        }"#;
    let s = racer(r#""gears": [8, 14, 20, 27]"#, "0, 0.7, -190", rules);
    let speed = || s.world().things[1].vel[2];
    run(&s, "hold gas 0-900", 60);
    let first = speed();
    run(&s, "hold gas 0-900", 240);
    let (then, fast) = (s.snapshot(), speed());
    run(&s, "hold gas 0-900", 60);
    assert!(
        (5.0..8.5).contains(&first) && speed() - fast < first / 2.0,
        "the first gear pulls hardest: {first}, {fast} to {}",
        speed()
    );
    run(&s, "hold gas 0-900", 240);
    assert!((25.5..27.1).contains(&speed()), "{}", speed());
    let (hash, top) = (s.world().hash(), s.world().game[0].to_string());
    assert!(top.parse::<f32>().unwrap() > 0.94, "{top}");
    let gears: Vec<_> = said(&s).into_iter().map(|p| p.1).collect();
    assert_eq!(gears, ["2", "3", "4"], "one after the other, and not back and forth");
    s.restore(&then);
    run(&s, "hold gas 0-900", 300);
    assert_eq!(s.world().hash(), hash, "a copy of the world knows the gear");
    run(&s, "hold gas 0-700", 200);
    assert!(speed() < 24.0, "held in the second gear it does not pull at this speed: {}", speed());
    run(&s, "hold back 800-1300", 400);
    assert!((-8.1..-6.0).contains(&speed()), "backward it has only one gear: {}", speed());
    // Before the second gear was held, it went down by itself.
    assert_eq!(said(&s).last().map(|p| p.1.as_str()), Some("-1"));
}

#[test]
fn springs_wheels_ground_and_a_hand_brake_change_how_a_car_drives() {
    let rules = r#"fn racer_tick(g, me) {
            let t = tick();
            drive(me, if t < 120 { 1 } else { 0 }, held("left") * 0.5, held("gas"));
            g.n = max(g.n, engine(me).slides);
        }"#;
    let drives = |wheels: &str, x: &str, input: &str, ticks: u32| {
        let s = racer(wheels, &format!("{x}, 0.85, -60"), rules);
        run(&s, input, ticks);
        let slid = s.world().game[0].to_string().parse::<f32>().unwrap();
        (s, slid)
    };
    // On softer springs the front goes down deeper when it brakes.
    let dives = |wheels: &str| {
        let s = racer(wheels, "0, 0.7, 0", "fn racer_tick(g, me) { drive(me, if tick() < 120 { 1 } else { -1 }, 0); }");
        run(&s, "", 60);
        let lowest = |_| {
            run(&s, "", 1);
            (s.world().things[1].pose().rotation * rapier3d::math::Vector::Z).y
        };
        (60..150).map(lowest).fold(0.0, f32::min)
    };
    let (soft, usual, hard) = (dives(r#""stiff": 0.6"#), dives(r#""stiff": 1"#), dives(r#""stiff": [3, 3], "damping": 1.5"#));
    assert!(soft < usual * 1.15 && usual < hard * 1.5, "{soft} {usual} {hard}");
    // Ice: the same way of braking takes longer.
    let stops = |wheels: &str| {
        let s = racer(
            wheels,
            "100, 0.8, 0",
            "fn racer_tick(g, me) { if tick() == 0 { me.vz = 20; } drive(me, if me.vz > 0 { -1 } else { 0 }, 0); }",
        );
        run(&s, "", 90);
        s.world().things[1].vel[2]
    };
    let (road, ice) = (stops(r#""grip": 1"#), stops(r#""on": { "ice": 0.1 }"#));
    assert!(road < 1.0 && ice > 10.0, "{road} {ice}");
    // The hand brake lets the back slide out of a bend.
    let bend = |input: &str| drives(r#""drives": "back""#, "0", input, 170);
    let (grips, slides) = (bend("hold left 120-170"), bend("hold left 120-170; hold gas 125-170"));
    assert!(slides.1 > grips.1 + 2.0, "{} {}", grips.1, slides.1);
    // Left is left, whatever axle steers, and a fork lift turns on a smaller place.
    let turned =
        |steers: &str| drives(&format!(r#""steers": "{steers}""#), "0", "hold left 60-150", 150).0.world().things[1].turn;
    let (front, back, all) = (turned("front"), turned("back"), turned("all"));
    assert!(front > 10.0 && back > 10.0 && all > front * 1.3, "{front} {back} {all}");
}

#[test]
fn a_parked_car_stays_on_a_slope_and_takes_its_wheels_along_when_removed() {
    let ramp = r#""ramp": { "shape": "wedge 30 6 30", "body": "fixed" }"#;
    let rules = format!("{DRIVE} fn ramp_tick(g, me) {{ if tick() == 400 {{ remove(all(\"car\")[0]); }} }}");
    let s = sim(ramp, r#"{ "kind": "ramp", "at": [0, 3, 0] }, { "kind": "car", "at": [0, 4.3, 0] }"#, &rules);
    run(&s, "", 100);
    let before = at(&s, 2);
    run(&s, "", 290);
    let after = at(&s, 2);
    assert!((before[2] - after[2]).abs() < 0.2, "{before:?} {after:?}");
    run(&s, "", 30);
    assert_eq!(s.world().things.len(), 2);
}

#[test]
fn light_things_swim_level_and_heavy_ones_sink() {
    let kinds = r#""lake": { "shape": "plane 50 50", "body": "trigger", "liquid": 2 },
        "raft": { "shape": "box 4 .5 3", "body": "dynamic" }, "anvil": { "shape": "box 1 1 1", "body": "dynamic", "mass": 9 }"#;
    let things = r#"{ "kind": "lake", "at": [0, 6, 0] }, { "kind": "crate", "at": [5, 8, 0] }, { "kind": "raft", "at": [0, 9, 0], "turn": 30 },
        { "kind": "anvil", "at": [-5, 8, 0] }"#;
    let s = sim(kinds, things, "fn crate_tick(g, me) { g.n = depth(me); }");
    run(&s, "", 900);
    assert!((at(&s, 2)[1] - 6.0).abs() < 0.1, "a crate of half the weight of water is half under: {:?}", at(&s, 2));
    let w = s.world();
    let up = w.things[3].pose().rotation * rapier3d::math::Vector::Y;
    assert!(up.y > 0.999 && (w.things[3].at[1] - 6.0).abs() < 0.1, "{up} {:?}", w.things[3].at);
    assert!(w.things[4].at[1] < 0.6);
}

#[test]
fn a_push_is_a_force_and_things_can_have_their_own_gravity() {
    let kinds = r#""light": { "shape": "box 1 1 1", "body": "dynamic", "gravity": 0.25 }, "balloon": { "shape": "sphere .5", "body": "dynamic", "gravity": -0.1 },
        "hero": { "shape": "capsule .4 1.6", "body": "character", "gravity": 0.25 }"#;
    let things = r#"{ "kind": "light", "at": [0, 9, 0] }, { "kind": "balloon", "at": [3, 9, 0] }, { "kind": "hero", "at": [6, 9, 0] },
        { "kind": "crate", "at": [9, 9, 0] }, { "kind": "crate", "at": [12, 39, 0] }, { "kind": "hero", "at": [15, 0.81, 0] }"#;
    // The first crate is held against its weight of 20. The second is pushed once, in the tick in which it begins.
    let rules = r#"fn crate_tick(g, me) { if me.x == 9 { push(me, 0, 20, 0); } else if tick() == 0 { push(me, 0, 0, 600); } }
        fn hero_tick(g, me) { if me.x == 15 { jump(me, "gas", 2); g.n = max(g.n, me.y); } }"#;
    let s = sim(kinds, things, rules);
    run(&s, "tap gas", 60);
    let fell = |i: usize| 9.0 - at(&s, i)[1];
    // Half of 20 * 0.25, after one second.
    assert!((fell(1) - 2.5).abs() < 0.1 && (fell(3) - 2.5).abs() < 0.1, "{} {}", fell(1), fell(3));
    assert!((fell(2) + 1.0).abs() < 0.1 && fell(4).abs() < 0.01, "{} {}", fell(2), fell(4));
    assert!((s.world().things[5].vel[2] - 10.0).abs() < 0.01, "600 for a sixtieth of a second: {:?}", s.world().things[5].vel);
    run(&s, "", 60);
    let Value::Float(high) = s.world().game[0] else { panic!() };
    assert!((high - 2.81).abs() < 0.03, "a jump is as high as it says: {high}");
}

#[test]
fn flows_carry_what_is_in_them() {
    let kinds = r#""belt": { "shape": "box 40 .2 2", "body": "trigger", "flow": [3, 0, 0] }, "up": { "shape": "box 4 30 4", "body": "trigger", "flow": [0, 6, 0] },
        "river": { "shape": "plane 60 10", "body": "trigger", "liquid": 2, "flow": [0, 0, 2] }, "wall": { "shape": "box 1 4 4", "body": "fixed" },
        "hero": { "shape": "capsule .4 1.6", "body": "character" }"#;
    let things = r#"{ "kind": "belt", "at": [0, 0.1, 0] }, { "kind": "crate", "at": [0, 0.5, 0] }, { "kind": "hero", "at": [-4, 0.81, 0] },
        { "kind": "belt", "at": [0, 0.1, 20], "turn": 180 }, { "kind": "crate", "at": [0, 0.5, 20] }, { "kind": "hero", "at": [-4, 0.81, 20] },
        { "kind": "wall", "at": [-8, 2, 20] }, { "kind": "up", "at": [60, 15, 0] }, { "kind": "crate", "at": [60, 1, 0] }, { "kind": "hero", "at": [61.5, 1, 0] },
        { "kind": "river", "at": [0, 4, 60], "turn": 90 }, { "kind": "crate", "at": [0, 4, 60] }, { "kind": "hero", "at": [0, 1, 64] }"#;
    let rules = "fn hero_tick(g, me) { me.vx = 0; if depth(me) > 0 { me.vy = 1; } }";
    let s = sim(kinds, things, rules);
    run(&s, "", 120);
    let near = |i: usize, place: [f32; 3], off: f32| {
        let at = at(&s, i);
        assert!((0..3).all(|n| (at[n] - place[n]).abs() < off), "{i} is at {at:?}, not at {place:?}");
    };
    near(2, [5.6, 0.5, 0.0], 0.3);
    near(3, [2.0, 0.81, 0.0], 0.05);
    near(5, [-5.6, 0.5, 20.0], 0.3);
    // Carried against a wall, and not through it.
    near(6, [-7.1, 0.81, 20.0], 0.05);
    assert!(at(&s, 9)[1] > 10.0 && at(&s, 10)[1] > 10.0, "{:?} {:?}", at(&s, 9), at(&s, 10));
    near(12, [3.8, 4.0, 60.0], 0.3);
    let [x, y, _] = at(&s, 13);
    assert!((x - 4.0).abs() < 0.1 && y > 2.0, "a swimmer goes up by itself, and along with the river: {x} {y}");
}

#[test]
fn a_blast_throws_what_is_loose_and_walls_break_into_pieces() {
    let kinds = r#""wall": { "shape": "box 4 2 1", "body": "fixed" }, "brick": { "shape": "box 1 .5 1", "body": "dynamic" }"#;
    let things =
        r#"{ "kind": "wall", "at": [0, 1, 0] }, { "kind": "crate", "at": [0, 0.5, 3] }, { "kind": "crate", "at": [0, 0.5, 30] }"#;
    let rules = r#"fn wall_tick(g, me) { if tick() == 10 { g.n = blast(me, 8, 20).len(); let all = shatter(me, "brick"); g.n += all.len() * 100; } }"#;
    let s = sim(kinds, things, rules);
    run(&s, "", 11);
    assert_eq!(s.world().game[0].to_string(), "1602", "the floor, one crate and 16 bricks");
    let start = s.snapshot();
    run(&s, "", 200);
    let (near, far, hash) = (at(&s, 1), at(&s, 2), s.world().hash());
    assert!(near[2] > 6.0 && (far[2] - 30.0).abs() < 0.01, "{near:?} {far:?}");
    s.restore(&start);
    run(&s, "", 200);
    assert_eq!(s.world().hash(), hash);
}

#[test]
fn rewinding_replays_cars_and_joints() {
    let things = format!(r#"{{ "kind": "car", "at": [0, 0.7, 3] }}, {PAIR}, {{ "kind": "crate", "at": [0, 0.5, 20] }}"#);
    let s = sim(X, &things, &format!(r#"{DRIVE} fn crate_start(g, me) {{ join(me, nearest(me, "post"), "rope 30"); }}"#));
    run(&s, "hold gas 0-400; hold left 50-90", 70);
    let then = s.snapshot();
    run(&s, "hold gas 0-400; hold left 50-90", 300);
    let hash = s.world().hash();
    s.restore(&then);
    run(&s, "hold gas 0-400; hold left 50-90", 300);
    assert_eq!(s.world().hash(), hash);
}

#[test]
fn mistakes_say_what_to_write() {
    let wrong = |kinds: &str, things: &str, rules: &str, says: &str| {
        let said = open(kinds, things, rules).map(|s| s.step(Inputs::parse("", &[]).unwrap().keys(0)).err().unwrap_or_default());
        let said = said.unwrap_or_else(|e| e.join("\n"));
        assert!(said.contains(says), "\"{said}\" does not say \"{says}\"");
    };
    let each = |body: &str| format!("fn crate_start(g, me) {{ {body} }}");
    wrong(X, PAIR, &each(r#"join(me, nearest(me, "post"), "glue");"#), "\"glue\" is no joint: write \"weld\"");
    wrong(X, PAIR, &each(r#"join(me, nearest(me, "post"), "hinge");"#), "is no joint");
    wrong(X, PAIR, &each(r#"join(nearest(me, "floor"), nearest(me, "post"), "weld");"#), "must be \"dynamic\"");
    wrong(X, PAIR, &each("join(me, me, \"weld\");"), "does nothing");
    wrong(X, PAIR, &each("motor(me, 5);"), "has a motor");
    wrong(
        X,
        PAIR,
        &each(r#"join(me, nearest(me, "post"), "hinge y"); motor(me, 5, "to", -1);"#),
        "the strength of a motor takes a number from 0",
    );
    wrong(X, PAIR, &each("motor(me, 5, \"at\");"), "write motor(me, 45, \"to\")");
    for how in [
        "weld break",
        "weld break nan",
        "weld break -1",
        "break 5",
        "ball 400",
        "hinge y soft 3",
        "weld soft 3",
        "spring 2 soft 3",
        "rope 3 soft",
        "rope 3 soft 90",
        "weld break 5 6",
        "rope break 5",
    ] {
        wrong(X, PAIR, &each(&format!(r#"join(me, nearest(me, "post"), "{how}");"#)), "is no joint: write");
    }
    wrong(X, PAIR, &each(r#"join(me, nearest(me, "post"), "weld"); limit(me, 3);"#), "joined with a \"hinge\"");
    wrong(
        X,
        PAIR,
        &each(r#"join(me, nearest(me, "post"), "hinge y"); limit(me, 90, -90);"#),
        "limit takes a number from -1000 to -90, not 90",
    );
    wrong(X, PAIR, &each(r#"join(me, nearest(me, "post"), "rope 3"); limit(me, -1);"#), "limit takes a number from 0");
    for shape in ["hills 9 9 9 9", "sphere 101", "sphere", "box 1 1 .001", "turned 1 0 1 1"] {
        wrong(X, PAIR, &each(&format!(r#"sweep(me, 0, 0, 1, "{shape}");"#)), "is no shape to look with");
    }
    wrong(X, PAIR, &each(r#"overlaps(me, "sphere 1", 0, 0, 0, "tire");"#), "nothing overlaps that");
    wrong(X, PAIR, &each(r#"overlaps(me, "sphere 1", 0, 0, 0, "crat");"#), "did you mean");
    wrong(X, PAIR, "fn crate_break(g, me) {}", "write it as fn crate_break(g, me, other)");
    wrong(X, PAIR, &each("drive(me, 1, 0);"), "has no \"wheels\"");
    wrong(X, PAIR, &each(r#"spin(nearest(me, "post"), 0, 9, 0);"#), "spin needs the body");
    wrong(X, PAIR, &each(r#"push(nearest(me, "post"), 0, 9, 0);"#), "push needs the body");
    wrong(X, PAIR, &each("push(me, 0.0 / 0.0, 0, 0);"), "not finite");
    wrong(X, PAIR, &each(r#"shatter(nearest(me, "post"), "floor");"#), "cannot break into floor");
    let breaks = |kind: &str| format!(r#""x": {{ {kind} }}"#);
    let vase = r#""shape": "box 1 1 1", "body": "dynamic""#;
    wrong(&breaks(&format!(r#"{vase}, "breaks": {{ "blow": 0 }}"#)), PAIR, "", "blow: must be a number from 0.1 to 1000");
    wrong(&breaks(&format!(r#"{vase}, "breaks": {{ "pieces": 900 }}"#)), PAIR, "", "pieces: must be a number from 2 to 100");
    wrong(&breaks(&format!(r#"{vase}, "breaks": {{ "holds": "bottom" }}"#)), PAIR, "", "nothing else stays where it is");
    wrong(&breaks(&format!(r#"{vase}, "breaks": {{ "peices": 9 }}"#)), PAIR, "", "did you mean \"pieces\"?");
    wrong(&breaks(r#""shape": "plane 9 9", "body": "fixed", "breaks": 5"#), PAIR, "", "needs a solid thing");
    wrong(X, PAIR, &each("shatter(me);"), "has no \"breaks\"");
    wrong(
        &breaks(&format!(r#"{vase}, "breaks": 5"#)),
        PAIR,
        &each(r#"create("x piece", 0, 1, 0);"#),
        "only comes from something that breaks",
    );
    wrong(X, PAIR, &each("while true { join(me, nearest(me, \"post\"), \"rope 3\"); }"), "already 5000 joints");
    let car = |wheels: &str| format!(r#""bus": {{ "shape": "box 1 1 1", "body": "dynamic", "wheels": {wheels} }}"#);
    wrong(&car(r#"{ "kind": "tyre", "at": [1, 0, 1] }"#), PAIR, "", "did you mean \"tire\"?");
    wrong(&car(r#"{ "kind": "post", "at": [1, 0, 1] }"#), PAIR, "", "must have a \"cylinder\"");
    let more = |how: &str| car(&format!(r#"{{ "kind": "tire", "at": [1, 0, 1], {how} }}"#));
    wrong(&more(r#""gears": [8, 6]"#), PAIR, "", "the highest speed in each gear, each above the one before it");
    wrong(&more(r#""gears": []"#), PAIR, "", "must be 1 to 10 numbers");
    wrong(&more(r#""gears": [8], "speed": 9"#), PAIR, "", "the last gear says how fast it goes");
    wrong(&more(r#""drives": "frnt""#), PAIR, "", "did you mean \"front\"?");
    wrong(&more(r#""stiff": [1, 2, 3]"#), PAIR, "", "or two: in front and behind");
    wrong(&more(r#""damping": 90"#), PAIR, "", "must be a number from 0.1 to 5");
    wrong(&more(r#""on": { "flor": 0.2 }"#), PAIR, "", "did you mean \"floor\"?");
    wrong(X, PAIR, &each("engine(me);"), "has no \"wheels\"");
    let car_rule = |body: &str| format!("fn car_start(g, me) {{ {body} }}");
    wrong(X, r#"{ "kind": "car", "at": [0, 1, 0] }"#, &car_rule("gear(me, 1);"), "have no \"gears\"");
    wrong(r#""x": { "shape": "box 1 1 1", "body": "fixed", "gravity": 2 }"#, PAIR, "", "nothing else falls");
    wrong(r#""x": { "shape": "box 1 1 1", "body": "fixed", "flow": [1, 0, 0] }"#, PAIR, "", "needs the body \"trigger\"");
    wrong(r#""x": { "shape": "box 1 1 1", "body": "trigger", "flow": [99, 0, 0] }"#, PAIR, "", "each from -30 to 30");
    wrong(r#""x": { "shape": "box 1 1 1", "body": "fixed", "mass": 3 }"#, PAIR, "", "needs the body \"dynamic\"");
}

/// The physics engine lets what lies still sleep. Another thing does the pushing here.
#[test]
fn pushes_and_flows_wake_what_sleeps() {
    let kinds = r#""wind": { "shape": "box 4 4 4", "body": "trigger", "flow": [0, 0, 3] }, "leaf": { "shape": "sheet 1 1", "body": "soft" },
        "fan": { "shape": "box 4 4 4", "body": "trigger", "flow": [0, 0, 3] }"#;
    let things = r#"{ "kind": "crate", "at": [0, 0.5, 0] }, { "kind": "crate", "at": [20, 0.5, 0] }, { "kind": "leaf", "at": [20, 0.1, 1] },
        { "kind": "fan", "at": [40, 2, 0] }"#;
    let rules = r#"fn floor_tick(g, me) {
            if tick() == 200 { push(nearest(me, "crate"), 0, 0, 600); create("wind", 20, 2, 0); }
            if tick() == 300 { create("crate", 40, 0.5, 0); }
        }"#;
    let s = sim(kinds, things, rules);
    run(&s, "", 200);
    let before = at(&s, 3);
    run(&s, "", 1);
    let speed = s.world().things[1].vel[2];
    assert!((8.0..10.1).contains(&speed), "pushed once: {speed}");
    run(&s, "", 1);
    assert!(s.world().things[1].vel[2] < speed, "and no more after that");
    run(&s, "", 198);
    let [pushed, blown, leaf, fanned] = [at(&s, 1)[2], at(&s, 2)[2], at(&s, 3)[2] - before[2], at(&s, 6)[2]];
    assert!(pushed < 20.0 && s.world().things[1].vel[2].abs() < 0.01, "it lies still again, at {pushed}");
    assert!(blown > 1.5 && leaf > 0.5 && fanned > 1.5, "{blown} {leaf} {fanned}");
}

/// What the rules printed, and when.
fn said(s: &Sim) -> Vec<(u32, String)> {
    let events = s.shared.events.borrow();
    events.iter().filter_map(|e| if let What::Print(t) = &e.what { Some((e.tick, t.clone())) } else { None }).collect()
}

/// Two rules for a kind that print `hit <other> <speed>` and `leave <other>`.
fn tells(kind: &str) -> String {
    format!(
        r#"fn {kind}_hit(g, me, other, speed) {{ print("hit " + other.kind + " " + speed.round().to_int()); }}
        fn {kind}_leave(g, me, other) {{ print("leave " + other.kind); }} "#
    )
}

#[test]
fn a_touch_begins_and_ends_once_and_says_how_hard() {
    const BALLS: &str = r#""ball": { "shape": "sphere .5", "body": "dynamic" }, "man": { "shape": "capsule .4 1.6", "body": "character" },
        "zone": { "shape": "box 2 4 2", "body": "trigger" }, "shot": { "shape": "sphere .1", "body": "trigger" },
        "lift": { "shape": "box 3 1 3", "body": "moving" }, "tile": { "shape": "box 2 1 2", "body": "fixed" }"#;
    let prints = |things: &str, rules: &str, ticks: u32| {
        let s = sim(BALLS, things, rules);
        run(&s, "", ticks);
        said(&s)
    };
    let texts = |all: &[(u32, String)]| all.iter().map(|a| a.1.clone()).collect::<Vec<_>>();
    // From 5 units up with a gravity of 20: the root of 200 is 14.1.
    for (kind, high) in [("ball", 5.5), ("man", 5.8), ("crate", 5.5)] {
        let all = prints(&format!(r#"{{ "kind": "{kind}", "at": [0, {high}, 0] }}"#), &tells(kind), 400);
        assert_eq!(texts(&all), ["hit floor 14"], "{kind}: {all:?}");
        assert!((41..=45).contains(&all[0].0), "{kind}: {all:?}");
    }
    // Along a floor of tiles nothing hits hard, and a wall does. It leaves the wall when it turns back.
    let tiles = r#"{ "kind": "man", "at": [0, 1.81, 0] }, { "kind": "tile", "at": [0, 0.5, 0] }, { "kind": "tile", "at": [2, 0.5, 0] },
        { "kind": "crate", "at": [0, 40, 9] }, { "kind": "tile", "at": [4, 0.5, 0] }, { "kind": "tile", "at": [4, 1.5, 0] }"#;
    let rules = tells("man") + "fn man_tick(g, me) { me.vx = if tick() < 60 { 5 } else { -5 }; if tick() > 70 { me.vx = 0; } }";
    let all = texts(&prints(tiles, &rules, 120));
    assert_eq!(all, ["hit tile 0", "hit tile 1", "leave tile", "hit tile 5", "leave tile"], "{all:?}");
    // Fast through a zone, a lift that comes down on somebody, and things that are removed by a tick rule and by a touch rule.
    let zone = r#"{ "kind": "shot", "at": [-9, 3, 0] }, { "kind": "zone", "at": [0, 3, 0] }"#;
    let rules = tells("zone") + "fn shot_tick(g, me) { me.vx = 50; }";
    let all = prints(zone, &rules, 60);
    assert_eq!(texts(&all), ["hit shot 50", "leave shot"], "{all:?}");
    let zone = r#"{ "kind": "shot", "at": [0, 3, 0] }, { "kind": "zone", "at": [0, 3, 0] }"#;
    for rule in [
        "fn shot_tick(g, me) { if tick() == 9 { remove(me); } }",
        "fn shot_touch(g, me, other) { if tick() == 9 { remove(me); } }",
    ] {
        let all = prints(zone, &(tells("zone") + rule), 30);
        assert_eq!(all, [(0, "hit shot 0".to_string()), (9, "leave shot".to_string())], "{rule}");
    }
    let lift =
        r#"{ "kind": "lift", "at": [0, 3, 0] }, { "kind": "tile", "at": [0, 0.5, 0] }, { "kind": "post", "at": [0, 1.1, 0] }"#;
    let all = texts(&prints(lift, &(tells("lift") + "fn lift_tick(g, me) { me.vy = if tick() < 27 { -3 } else { 3 }; }"), 90));
    assert_eq!(all, ["hit post 3", "leave post"], "{all:?}");
    // Hills, those that are stored and those that are worked out where somebody is.
    for wide in [400, 5000] {
        let kinds = format!(r#"{BALLS}, "land": {{ "shape": "hills {wide} .1 {wide} 7", "body": "fixed" }}"#);
        let (things, rules) = (r#"{ "kind": "land", "at": [0, 9, 0] }, { "kind": "ball", "at": [3, 14.5, 3] }"#, tells("ball"));
        let s = sim(&kinds, things, &rules);
        run(&s, "", 300);
        assert_eq!(texts(&said(&s)), ["hit land 14"], "{wide}");
    }
    // A copy of the world knows who touches whom.
    let s = sim(BALLS, zone, &(tells("zone") + "fn shot_tick(g, me) { if tick() > 30 { me.vx = 9; } }"));
    run(&s, "", 20);
    let (then, hash) = (s.snapshot(), {
        run(&s, "", 60);
        s.world().hash()
    });
    s.restore(&then);
    run(&s, "", 60);
    assert_eq!((s.world().hash(), texts(&said(&s))), (hash, vec!["hit shot 0".to_string(), "leave shot".to_string()]));
    // Functions that had these names before go on.
    let all = prints(
        zone,
        r#"fn zone_tick(g, me) { if tick() == 2 { tell(me, "hit", 3); } } fn zone_hit(g, me, value) { print("old"); }"#,
        9,
    );
    assert_eq!(texts(&all), ["old"]);
    let wrong = open(BALLS, zone, "fn zone_hit(g, me, other) {}").err().unwrap().join("\n");
    assert!(wrong.contains("write it as fn zone_hit(g, me, other, speed)"), "{wrong}");
}

#[test]
fn kinds_go_through_what_they_pass() {
    let kinds = r#""glass": { "shape": "box 1 4 20", "body": "fixed" }, "wall": { "shape": "box 1 4 20", "body": "fixed" },
        "man": { "shape": "capsule .4 1.6", "body": "character", "passes": ["glass"] }, "ball": { "shape": "sphere .5", "body": "dynamic", "passes": ["glass"] },
        "flag": { "shape": "box 1 1 1", "body": "soft", "passes": ["floor"] },
        "cart": { "shape": "box 1.8 .6 4", "body": "dynamic", "wheels": { "kind": "tire", "at": [0.9, -0.3, 1.3] }, "passes": ["glass"] },
        "far": { "body": "none" }"#;
    let rules = r#"fn man_tick(g, me) {
            if tick() == 3 { let p = probe(me, 20, 0, 0); print(ray(me, 20, 0, 0).kind + " " + p.thing.kind + " " + p.distance.round().to_int()); print(`${ray(nearest(me, "crate"), 20, 0, 0).kind}`); }
            if tick() > 3 { route(me, 5, 0.8, 0, 4); } }
        fn man_hit(g, me, other, speed) { print("hit " + other.kind); }
        fn ball_tick(g, me) { me.vx = 4; }"#;
    let things = r#"{ "kind": "man", "at": [0, 0.81, 0] }, { "kind": "ball", "at": [0, 0.5, 4] }, { "kind": "glass", "at": [3, 2, 0] },
        { "kind": "wall", "at": [8, 2, 0] }, { "kind": "crate", "at": [0, 0.5, -4] }, { "kind": "flag", "at": [0, 1, 20] }, { "kind": "cart", "at": [3, 0.9, 7.5] }"#;
    let s = sim(kinds, things, rules);
    run(&s, "", 150);
    let all: Vec<String> = said(&s).into_iter().map(|a| a.1).collect();
    assert_eq!(all, ["hit floor", "wall wall 8", "glass", "hit glass"], "{all:?}");
    assert!((at(&s, 1)[0] - 5.0).abs() < 0.3, "walks through: {:?}", at(&s, 1));
    assert!((at(&s, 2)[0] - 7.0).abs() < 0.1, "rolls through, up to the wall: {:?}", at(&s, 2));
    assert!(at(&s, 6)[1] < -5.0, "falls through the floor: {:?}", at(&s, 6));
    assert!(at(&s, 7)[1] < 1.1, "its wheels stand on the floor and not on the glass: {:?}", at(&s, 7));
    // Nobody is stuck in what does not stop it.
    assert!(s.world().stuck_together(&s.shared.game, &s.shared.shapes).is_empty());
    let wrong = |kind: &str| open(&format!(r#""a": {{ {kind} }}"#), PAIR, "").err().unwrap_or_default().join("\n");
    assert!(wrong(r#""shape": "box 1 1 1", "body": "fixed", "passes": ["crat"]"#).contains("did you mean \"crate\"?"));
    assert!(wrong(r#""shape": "box 1 1 1", "body": "trigger", "passes": ["crate"]"#).contains("needs a solid body"));
    assert!(wrong(r#""shape": "box 1 1 1", "body": "fixed", "passes": "crate""#).contains("must be [ ... ]"));
}

#[test]
fn parts_can_be_solid() {
    let kinds = r#""gate": { "body": "fixed", "solid": true, "parts": [{ "shape": "box 1 3 1", "at": [-1.5, 1.5, 0], "copies": 2, "step": [3, 0, 0] },
            { "shape": "box 4 .5 1", "at": [0, 3.25, 0] }, { "shape": "ring .5 .1", "at": [0, 1, 0] }] },
        "slant": { "body": "fixed", "solid": true, "parts": [{ "shape": "box 4 2 .2", "at": [0, 1, 0], "turn": 45 }] },
        "table": { "body": "dynamic", "solid": true, "bounce": 0, "parts": [{ "shape": "box 2 .2 2", "at": [0, 1, 0] },
            { "shape": "box .2 1 .2", "at": [-0.9, 0.5, -0.9], "copies": 2, "step": [1.8, 0, 0] }, { "shape": "box .2 1 .2", "at": [-0.9, 0.5, 0.9], "copies": 2, "step": [1.8, 0, 0] }] },
        "zone": { "body": "trigger", "solid": true, "parts": [{ "shape": "box 1 1 1", "at": [-3, 0, 0], "copies": 2, "step": [6, 0, 0] }] },
        "land": { "shape": "hills 300 20 300 7", "body": "fixed" }, "pea": { "shape": "sphere .2", "body": "dynamic" },
        "man": { "shape": "capsule .4 1.6", "body": "character" }, "eye": { "body": "none" }"#;
    // Through the gate, and not through its post.
    let walk = r#"{ "kind": "gate", "at": [0, 0, 0] }, { "kind": "man", "at": [0, 0.81, 4] }, { "kind": "man", "at": [1.5, 0.81, 4] }, { "kind": "eye", "at": [0, 1, 3] },
        { "kind": "slant", "at": [20, 0, 0] }, { "kind": "man", "at": [20, 0.81, 4] }"#;
    let rules = r#"fn man_tick(g, me) { me.vz = -4; }
        fn eye_start(g, me) { print(ray(me, 0, 0, -9) == ()); let p = probe(me, 1.5, 0, -2.7); print(p.thing.kind); print(p.normal.z > 0.99);
            me.x = 20; let n = probe(me, 0, 0, -9).normal; print((n.x * 100).round().to_int()); print((n.z * 100).round().to_int()); }"#;
    let s = sim(kinds, walk, rules);
    run(&s, "", 120);
    let all: Vec<String> = said(&s).into_iter().map(|a| a.1).collect();
    assert_eq!(all, ["true", "gate", "true", "71", "71"]);
    assert!(at(&s, 2)[2] < -3.5 && (at(&s, 3)[2] - 0.91).abs() < 0.02, "{:?} {:?}", at(&s, 2), at(&s, 3));
    // Along a part that is turned, which ends at 21.4, he slides to the side that it turns him to, and then goes on.
    let [x, y, z] = at(&s, 6);
    assert!((21.6..22.1).contains(&x) && (y - 0.81).abs() < 0.02 && z < -1.5, "slides: {x} {y} {z}");
    // A table stands on its legs, over a ball, and can be pushed over; one on hills comes to rest and is touched there.
    let table = r#"{ "kind": "pea", "at": [0, 0.2, 0] }, { "kind": "table", "at": [0, 0.5, 0] }, { "kind": "crate", "at": [0, 3, 0] },
        { "kind": "table", "at": [30, 2, 0], "turn": 30 }, { "kind": "zone", "at": [30, 0.5, 0] }"#;
    let s = sim(kinds, table, &(tells("zone") + "fn table_start(g, me) { if me.x > 9 { spin(me, 200, 50, 100); } }"));
    run(&s, "", 300);
    assert!(
        at(&s, 2)[1].abs() < 0.02 && (at(&s, 3)[1] - 1.6).abs() < 0.03 && at(&s, 1)[0].abs() < 0.1,
        "{:?} {:?}",
        at(&s, 2),
        at(&s, 3)
    );
    assert!(s.world().things[4].rot.is_some_and(|r| r[3].abs() < 0.99) && at(&s, 4)[1] > 0.05, "fell over: {:?}", at(&s, 4));
    let hash = s.world().hash();
    let again = sim(kinds, table, &(tells("zone") + "fn table_start(g, me) { if me.x > 9 { spin(me, 200, 50, 100); } }"));
    run(&again, "", 300);
    assert_eq!(again.world().hash(), hash);
    let hills = r#"{ "kind": "land", "at": [200, 0, 200] }, { "kind": "table", "at": [200, 20, 200] }"#;
    let s = sim(kinds, hills, &tells("table"));
    run(&s, "", 900);
    let ([x, y, z], all) = (at(&s, 2), said(&s));
    let ground = s.world().height(&s.shared.game, x, z).unwrap();
    assert!((y - ground).abs() < 1.5 && all.iter().any(|a| a.1.starts_with("hit land")), "{y} {ground} {all:?}");
    let wrong = |kind: &str| open(&format!(r#""a": {{ {kind} }}"#), PAIR, "").err().unwrap_or_default().join("\n");
    let part = r#""parts": [{ "shape": "box 1 1 1" }]"#;
    assert_eq!(wrong(&format!(r#""body": "dynamic", "solid": true, {part}"#)), "");
    assert!(
        wrong(&format!(r#""shape": "box 1 1 1", "body": "character", "solid": true, {part}"#))
            .contains("needs the body \"fixed\"")
    );
    assert!(wrong(&format!(r#""solid": true, {part}"#)).contains("needs the body"));
    assert!(wrong(&format!(r#""body": "fixed", "solid": 1, {part}"#)).contains("must be true or false"));
    assert!(wrong(r#""shape": "box 1 1 1", "body": "fixed", "solid": true"#).contains("needs \"parts\""));
    assert!(wrong(r#""body": "fixed", "solid": true, "parts": [{ "shape": "ring 1 .1" }]"#).contains("needs \"parts\""));
    let many = r#""body": "fixed", "solid": true, "parts": [{ "shape": "box 1 1 1", "copies": 100 }, { "shape": "box 1 1 1" }]"#;
    assert!(wrong(many).contains("up to 100 parts"));
}

#[test]
fn a_sweep_meets_what_a_ray_goes_past() {
    let kinds = r#""gate": { "body": "fixed", "solid": true, "parts": [{ "shape": "box 1 3 1", "at": [-0.9, 1.5, 0], "copies": 2, "step": [1.8, 0, 0] }] },
        "slant": { "body": "fixed", "solid": true, "parts": [{ "shape": "box 4 2 .2", "at": [0, 1, 0], "turn": 45 }] },
        "box": { "shape": "box 1 1 1", "body": "dynamic", "passes": ["ghost"] }, "ghost": { "shape": "box 9 9 .5", "body": "fixed" },
        "man": { "shape": "capsule .4 1.6", "body": "character" }, "wide": { "shape": "hills 500 30 500 7", "body": "fixed" },
        "eye": { "body": "none" }"#;
    let rules = r#"fn look(hit) { if hit == () { print("()"); } else { print(`${hit.thing.kind} ${(hit.distance * 100).round().to_int()} ${(hit.normal.x * 100).round().to_int()} ${(hit.normal.z * 100).round().to_int()}`); } }
        fn box_tick(g, me) { if tick() == 60 { print(ray(me, 0, 0, -9) == ()); look(sweep(me, 0, 0, -9)); look(sweep(me, 0, 0, -3)); look(sweep(me, 2, 0, 0)); look(sweep(me, 0, 0, 9)); look(sweep(me, 0, 0, 0)); look(sweep(me, 0, 4, 0)); look(sweep(me, 0, -4, 0)); } }
        fn man_tick(g, me) { if tick() == 60 { look(sweep(me, 0, 0, -6)); } }"#;
    let level = r#"{ "kind": "gate", "at": [0, 0, 0] }, { "kind": "box", "at": [0, 0.5, 5] }, { "kind": "man", "at": [0, 0.81, 9] }, { "kind": "ghost", "at": [0, 2, 7] },
        { "kind": "slant", "at": [20, 0, 0] }, { "kind": "man", "at": [20, 0.81, 5] }"#;
    let s = sim(kinds, level, rules);
    run(&s, "", 61);
    let all: Vec<String> = said(&s).into_iter().map(|a| a.1).collect();
    // The box meets both posts, 4 away; the man behind the ghost, which passes it, is 9 - 0.4 - 5.5 away.
    assert_eq!(all[..3], ["true", "gate 400 0 100", "()"], "{all:?}");
    assert_eq!(all[3..7], ["()", "man 310 0 -100", "()", "()"], "{all:?}");
    assert_eq!(all[7..9], ["floor 0 0 0", "ghost 135 0 100"], "{all:?}");
    // 5 - 0.1 / sin 45 - 0.4 / sin 45 = 4.29
    assert_eq!(all[9], "slant 429 71 71", "{all:?}");
    // On wide hills, which are only there in tiles.
    let hills = r#"{ "kind": "wide", "at": [200, 40, 200] }, { "kind": "man", "at": [200, 80, 200] }"#;
    let s = sim(
        kinds,
        hills,
        "fn man_tick(g, me) { if tick() == 600 { let hit = sweep(me, 0, -5, 0); print(hit.thing.kind); print(hit.distance < 0.2); me.y += 3; let hit = sweep(me, 0, -5, 0); print(hit.thing.kind); print(hit.distance > 2.9 && hit.distance < 3.2); } }",
    );
    run(&s, "", 601);
    let all: Vec<String> = said(&s).into_iter().map(|a| a.1).collect();
    assert_eq!(all, ["wide", "true", "wide", "true"]);
    let s = sim(kinds, r#"{ "kind": "eye", "at": [0, 1, 0] }"#, "fn eye_tick(g, me) { sweep(me, 1, 0, 0); }");
    assert!(s.step(Default::default()).unwrap_err().contains("eye has no shape for sweep"));
}

#[test]
fn soft_ends_give_way_and_swing_back() {
    // An arm of 2 that falls until the hinge stops it at 30 degrees: how far it went, and where it is in the end.
    let falls = |how: &str, more: &str| {
        let s = joined(how, "2", more);
        let mut most = 0.0_f32;
        let now = |s: &Sim| -s.world().held_by(2).unwrap().1;
        for _ in 0..600 {
            run(&s, "", 1);
            most = most.max(now(&s));
            let [x, y, z] = at(&s, 2);
            assert!((x.hypot(y - 8.0) - 2.0).abs() < 0.05 && z.abs() < 0.05, "{how}: the hinge itself stays hard: {x} {y} {z}");
        }
        (most, now(&s))
    };
    let (hard, soft, softer) =
        (falls("hinge z -30 30", ""), falls("hinge z -30 30 soft 3", ""), falls("hinge z -30 30 soft 1", ""));
    assert!(hard.0 < 32.0 && (29.0..31.0).contains(&hard.1), "{hard:?}");
    assert!((36.0..50.0).contains(&soft.0) && (30.0..34.0).contains(&soft.1), "{soft:?}");
    assert!(softer.0 > soft.0 + 8.0 && softer.1 > soft.1 + 3.0, "{soft:?} {softer:?}");
    // The ends of a slide, a ball and a rope.
    let down = |how: &str| {
        let s = joined(how, "0", "");
        let low = (0..600).fold(8.0_f32, |low, _| {
            run(&s, "", 1);
            low.min(at(&s, 2)[1])
        });
        (8.0 - low, 8.0 - at(&s, 2)[1])
    };
    for (hard, soft) in [("slide y -2 0", "slide y -2 0 soft 1.5"), ("rope 2", "rope 2 soft 1.5")] {
        let (hard, soft) = (down(hard), down(soft));
        assert!(hard.0 < 2.1 && soft.0 > 2.4 && (2.05..2.6).contains(&soft.1), "{soft:?} {hard:?}");
    }
    // A ball leans 40 degrees from how it was joined: here an arm that points up and is pushed a little.
    let leans = |how: &str| {
        let rules = format!(
            r#"fn crate_start(g, me) {{ me.y = 10.0; join(me, nearest(me, "post"), "{how}", 0, 8, 0); me.vx = 1.0; me.vz = 0.5; }}"#
        );
        let s = sim(X, PAIR, &rules);
        let most = (0..600).fold(0.0_f32, |most, _| {
            run(&s, "", 1);
            most.max(s.world().held_by(2).unwrap().1)
        });
        (most, s.world().held_by(2).unwrap().1)
    };
    let (hard, soft) = (leans("ball 40"), leans("ball 40 soft 2"));
    assert!(hard.0 < 50.0 && (39.0..44.0).contains(&hard.1), "{hard:?}");
    assert!(soft.0 > hard.0 && soft.0 < 90.0 && (41.0..46.0).contains(&soft.1), "{soft:?}");
    // Two loose things push each other, and both together go nowhere.
    let pair = r#"{ "kind": "a", "at": [0, 9, 0] }, { "kind": "b", "at": [3, 9, 0] }"#;
    let kinds = r#""a": { "shape": "box 1 1 1", "body": "dynamic", "gravity": 0 }, "b": { "shape": "box 2 1 1", "body": "dynamic", "gravity": 0, "mass": 3 }"#;
    for how in ["hinge z -10 10 soft 4", "slide x -1 1 soft 4", "ball 10 soft 4", "rope 3.5 soft 4"] {
        let s = sim(
            kinds,
            pair,
            &format!(r#"fn a_start(g, me) {{ join(me, nearest(me, "b"), "{how}", 1, 9, 0); me.vx = -3.0; me.vy = 3.0; }}"#),
        );
        run(&s, "", 300);
        let w = s.world();
        let (a, b) = (&w.things[1], &w.things[2]);
        let whole = [0, 1, 2].map(|i| (a.vel[i] + 3.0 * b.vel[i]) / 3.0);
        assert!((whole[0] + 1.0).abs() < 0.05 && (whole[1] - 1.0).abs() < 0.05 && whole[2].abs() < 0.05, "{how}: {whole:?}");
    }
}

#[test]
fn rules_change_how_far_a_joint_goes() {
    let with = |how: &str, place: &str, rule: &str| {
        let rules = format!(
            r#"fn crate_start(g, me) {{ me.x = {place}; join(me, nearest(me, "post"), "{how}", 0, 8, 0); }} fn crate_tick(g, me) {{ {rule} }}"#
        );
        sim(X, PAIR, &rules)
    };
    for how in ["hinge z -30 30", "hinge z -30 30 soft 9", "hinge z"] {
        let s = with(how, "2", "if tick() == 200 { limit(me, -60, 10); } if tick() == 400 { limit(me, -5, 5); }");
        for (ticks, angle) in [(200, if how == "hinge z" { f32::NAN } else { 30.0 }), (200, 60.0), (300, 5.0)] {
            run(&s, "", ticks);
            let now = -s.world().held_by(2).unwrap().1;
            assert!(angle.is_nan() || (now - angle).abs() < 2.0, "{how}: {now}, not {angle}");
        }
    }
    // A winch: 0.02 in each tick.
    let s = with("rope 5", "0", "if tick() >= 200 && tick() < 350 { limit(me, 5 - (tick() - 200) * 0.02); }");
    run(&s, "", 200);
    assert!((at(&s, 2)[1] - 3.0).abs() < 0.1);
    run(&s, "", 200);
    assert!((at(&s, 2)[1] - 6.0).abs() < 0.1, "{:?}", at(&s, 2));
    let s = with("spring 1", "0", "if tick() == 200 { limit(me, 4); }");
    run(&s, "", 200);
    let before = at(&s, 2)[1];
    run(&s, "", 400);
    assert!((before - at(&s, 2)[1] - 3.0).abs() < 0.1, "{before} {:?}", at(&s, 2));
    // The soft end itself counts: nothing else holds on this rope, on which 20 hangs.
    for (how, place, holds) in [
        ("rope 2 soft 2 break 5", "0", false),
        ("rope 2 soft 2 break 200", "0", true),
        ("slide y -2 0 soft 2 break 5", "0", false),
        ("slide y -2 0 soft 2 break 200", "0", true),
    ] {
        let s = with(how, place, "");
        run(&s, "", 400);
        assert_eq!(s.world().joints() == 1, holds, "{how}");
        if holds {
            let strain = s.world().held_by(2).unwrap().2;
            assert!((strain - 0.1).abs() < 0.02, "{how}: {strain}");
        }
    }
    // A long beam that hangs on its end moves there more easily than its weight says.
    for how in ["rope 2 soft 2", "rope 2 soft 15", "rope 2 soft 30"] {
        let rules = format!(r#"fn post_start(g, me) {{ join(me, nearest(me, "beam"), "{how}", 4.9, 6, 0); }}"#);
        let s = sim(
            r#""beam": { "shape": "box 10 .3 .3", "body": "dynamic" }"#,
            r#"{ "kind": "post", "at": [4.9, 8, 0] }, { "kind": "beam", "at": [0, 6, 0] }"#,
            &rules,
        );
        for tick in 0..1500 {
            run(&s, "", 1);
            let fast = s.world().things[2].vel.iter().map(|v| v * v).sum::<f32>().sqrt();
            assert!(fast < 20.0, "{how}: {fast} at tick {tick}");
        }
    }
    // What breaks has no ends any more, and neither has what is cut.
    let s = with("hinge z -30 30 soft 3 break 5", "2", "");
    run(&s, "", 200);
    assert!(s.world().joints() == 0 && at(&s, 2)[1] < 1.0, "{:?}", at(&s, 2));
    let s = with("hinge z -30 30 soft 3", "2", "if tick() == 100 { cut(me); }");
    run(&s, "", 99);
    assert_eq!(s.world().joints(), 1);
    run(&s, "", 10);
    assert_eq!(s.world().joints(), 0);
}

#[test]
fn rules_look_with_shapes_of_their_own() {
    let kinds = r#""coin": { "shape": "sphere .3", "body": "trigger" }, "eye": { "body": "none" }, "air": { "shape": "box 1 1 1", "body": "none" },
        "wide": { "shape": "hills 500 30 500 7", "body": "fixed" }"#;
    let level = r#"{ "kind": "eye", "at": [0, 3, 0] }, { "kind": "post", "at": [2, 3, 0] }, { "kind": "post", "at": [0, 3, 4] }, { "kind": "coin", "at": [0.5, 3, 0] },
        { "kind": "crate", "at": [0, 0.5, 0] }, { "kind": "crate", "at": [1, 0.5, 0] }"#;
    let names = r#"fn names(all) { let s = ""; for a in all { s += a.kind + " "; } print(s); }"#;
    let look = r#"names(overlaps(me, "sphere 2", 0, 3, 0)); names(overlaps(me, "box 1 1 1", 2, 0.5, 0)); names(overlaps(me, "box 1.1 1 1", 2, 0.5, 0));
        names(overlaps(me, "box 1 1 1", 0, 3, 0, "coin")); names(overlaps(me, "box 2 2 2", 0, 0, 0)); names(overlaps(me, "box 1 1 9", 0, 3, 0)); me.turn = 90;
        names(overlaps(me, "box 1 1 9", 0, 3, 0)); me.turn = 0;
        print(sweep(me, 0, 0, 9, "sphere .05").thing.kind); print(sweep(me, 3, 0, 3, "sphere .1") == ());
        let hit = sweep(me, 3, 0, 3, "sphere 1.5"); print(hit.thing.kind); print((hit.distance * 100).round().to_int());"#;
    // Before the physics engine knows anything, and when all of it lies still.
    for tick in ["eye_start(g, me) { if true", "eye_tick(g, me) { if tick() == 90"] {
        let s = sim(kinds, level, &format!("{names} fn {tick} {{ {look} }} }}"));
        run(&s, "", 91);
        let all: Vec<String> = said(&s).into_iter().map(|a| a.1).collect();
        assert_eq!(all[..3], ["post ", "", "crate "], "{all:?}");
        assert_eq!(all[3..7], ["coin ", "crate crate floor ", "post ", "post "], "{all:?}");
        // 2 along x is as close as it comes to the first post, at (2, 0): it starts 2 away from it and has a radius of 1.5.
        assert_eq!(all[7..10], ["post", "true", "post"], "{all:?}");
        assert!((30..90).contains(&all[10].parse::<i32>().unwrap()), "{all:?}");
    }
    let hills = r#"{ "kind": "wide", "at": [200, 40, 200] }, { "kind": "crate", "at": [200, 80, 200] }"#;
    let rules = format!(
        "{names} fn crate_tick(g, me) {{ if tick() == 600 {{ let y = height(me.x, me.z); names(overlaps(me, \"sphere 9\", me.x, y + 2, me.z)); names(overlaps(me, \"sphere 1\", me.x, y + 30, me.z)); }} }}"
    );
    let s = sim(kinds, hills, &rules);
    run(&s, "", 601);
    let all: Vec<String> = said(&s).into_iter().map(|a| a.1).collect();
    assert_eq!(all, ["wide ", ""]);
}

/// The example of the guide: a hammer, a crane with a winch, a gate with soft ends, and a bell for hard blows.
#[test]
fn the_yard_works() {
    use smolengine::run::{Play, play};
    let game = Rc::new(Game::parse(include_str!("yard/game.json"), include_str!("yard/game.rhai")).unwrap());
    let r = play(&game, &Play::parse("all.json", include_str!("yard/plays/all.json")).unwrap()).unwrap();
    assert!(r.failures.is_empty(), "{:?}", r.failures);
}

#[test]
fn a_blow_counts_how_heavy_both_are() {
    let kinds = r#""plate": { "shape": "box 3 .2 3", "body": "fixed" }, "light": { "shape": "box 1 1 1", "body": "dynamic", "mass": 0.5 },
        "heavy": { "shape": "box 1 1 1", "body": "dynamic", "mass": 20 }"#;
    let rules = "fn plate_hit(g, me, other, speed) { print(`${other.kind} ${blow(me, other, speed)} ${speed}`); } fn heavy_hit(g, me, other, speed) { if other.kind == \"light\" { print(`both ${blow(me, other, speed)} ${speed}`); } }";
    let level = r#"{ "kind": "plate", "at": [0, 0.1, 0] }, { "kind": "light", "at": [-1, 3, 0] }, { "kind": "heavy", "at": [1, 3, 0] }, { "kind": "plate", "at": [9, 0.1, 0] }, { "kind": "light", "at": [9, 0.7, 0] }, { "kind": "heavy", "at": [9, 4, 0] }"#;
    let s = sim(kinds, level, rules);
    run(&s, "", 120);
    let mut factors: Vec<(String, f32)> = Vec::new();
    for (_, line) in said(&s) {
        let all: Vec<&str> = line.split(' ').collect();
        let [blow, speed] = [1, 2].map(|i| all[i].parse::<f32>().unwrap());
        if speed > 1.0 {
            factors.push((all[0].into(), blow / speed));
        }
    }
    let of = |name: &str| factors.iter().find(|f| f.0 == name).unwrap_or_else(|| panic!("{name}: {factors:?}")).1;
    // On something fixed the whole mass counts, and between two loose things the smaller one mostly: 1 / (1 / 20 + 1 / 0.5).
    assert!(
        (of("light") - 0.5).abs() < 0.01 && (of("heavy") - 20.0).abs() < 0.1 && (of("both") - 0.4878).abs() < 0.01,
        "{factors:?}"
    );
}

#[test]
fn cars_have_two_to_eight_wheels() {
    let of = |x: &str, axles: &str| {
        let kinds = format!(
            r#""truck": {{ "shape": "box 1.8 .6 5", "body": "dynamic", "wheels": {{ "kind": "tire", "at": [{x}, -0.3, 2] {axles} }} }}"#
        );
        open(
            &kinds,
            r#"{ "kind": "truck", "at": [0, 1, 0] }"#,
            "fn truck_tick(g, me) { drive(me, 1, if tick() > 200 { 0.5 } else { 0 }); }",
        )
    };
    for (x, axles, wheels) in
        [("0", "", 2), ("0.9", "", 4), ("0.9", r#", "axles": [-1, -2]"#, 6), ("0.9", r#", "axles": [1, -1, -2]"#, 8)]
    {
        let s = of(x, axles).unwrap();
        run(&s, "", 200);
        assert_eq!(s.world().things.len(), 2 + wheels);
        let [x, y, z] = at(&s, 1);
        assert!(z > 20.0 && x.abs() < 0.2 && (0.5..1.2).contains(&y), "{wheels} wheels go straight on: {x} {y} {z}");
        // Every one stands on the floor.
        for n in 2..2 + wheels {
            assert!((at(&s, n)[1] - 0.4).abs() < 0.15, "{wheels} wheels: {:?}", at(&s, n));
        }
        run(&s, "", 200);
        let r = s.world().things[1].rot.unwrap();
        // How far its side leans from level, which a motorbike does into the bend, and that it took the turn.
        let leans = 2.0 * (r[0] * r[1] + r[2] * r[3]);
        assert!(
            if wheels == 2 { (-0.6..-0.1).contains(&leans) } else { leans.abs() < 0.2 } && at(&s, 1)[0].abs() > 2.0,
            "{wheels} wheels: {r:?} {:?}",
            at(&s, 1)
        );
    }
    for axles in ["[]", "[3]", "[-1, -1, -1, -1]", r#"["a"]"#, "3", "[2]", "[-1e300]"] {
        let said = of("0.9", &format!(r#", "axles": {axles}"#)).err().unwrap_or_default().join("");
        assert!(said.contains("axles: must be 1 to 3 numbers"), "{axles}: {said}");
    }
}

/// One as short as a real motorbike, on full gas and when it rolls out.
#[test]
fn a_short_motorbike_goes_where_it_is_steered() {
    let bike = r#""bike": { "shape": "box .4 .7 1.8", "body": "dynamic", "wheels": { "kind": "tire", "at": [0, -0.3, 0.7] } }"#;
    for (gas, ticks) in [(1, 360), (0, 200)] {
        let rule = format!(
            "fn bike_tick(g, me) {{ drive(me, if tick() < 60 {{ 1 }} else {{ {gas} }}, if tick() > 60 {{ 0.5 }} else {{ 0 }}); print(me.turn); }}"
        );
        let s = open(bike, r#"{ "kind": "bike", "at": [0, 1, 0] }"#, &rule).unwrap();
        run(&s, "", ticks);
        let turns: Vec<f32> = said(&s).into_iter().map(|a| a.1.parse().unwrap()).collect();
        let steps: Vec<f32> = turns.windows(2).map(|t| (t[1] - t[0] + 540.0).rem_euclid(360.0) - 180.0).collect();
        let (all, most) = (steps.iter().sum::<f32>(), steps.iter().fold(0.0_f32, |m, s| m.max(s.abs())));
        assert!(all > 20.0 && most < 3.0 && steps.iter().all(|s| *s > -0.2), "gas {gas}: {all} in all, {most} at once");
        let t = &s.world().things[1];
        let speed = t.vel[0].hypot(t.vel[2]);
        let r = t.rot.unwrap();
        let upright = 1.0 - 2.0 * (r[0] * r[0] + r[2] * r[2]);
        assert!(upright > 0.8 && (gas == 0 || speed > 6.0), "gas {gas}: upright {upright}, speed {speed}");
    }
}

/// Kinds that break, and a ball that is heavier than a brick.
const BREAKS: &str = r#""wall": { "shape": "box 6 3 .4", "pattern": "bricks", "body": "fixed", "breaks": { "blow": 4, "holds": "bottom", "pieces": 80 } },
    "vase": { "shape": "box 1 1 1", "body": "dynamic", "mass": 2, "breaks": 9, "label": { "text": "Vase" } }, "pane": { "shape": "box 3 2 .05", "body": "fixed", "breaks": { "blow": 2, "seconds": 1 } },
    "ball": { "shape": "sphere .6", "body": "dynamic", "mass": 6 }"#;

/// Where the pieces of a kind are.
fn pieces(s: &Sim, kind: &str) -> Vec<[f32; 3]> {
    let (w, name) = (s.world(), format!("{kind} piece"));
    w.things.iter().filter(|t| t.alive && s.shared.game.kinds[t.kind].name == name).map(|t| t.at).collect()
}

/// A ball goes through a wall. What it did not hit stands, what nothing holds falls, and a copy of the world does the same.
#[test]
fn a_ball_breaks_a_hole_into_a_wall() {
    let things = r#"{ "kind": "wall", "at": [0, 1.5, 0] }, { "kind": "ball", "at": [0.5, 1.6, -9] }"#;
    let rules = r#"fn ball_start(g, me) { me.vz = 24; me.vy = 3; }
        fn wall_break(g, me, other) { g.n += 1; print("broken by " + other.kind); }"#;
    let s = sim(BREAKS, things, rules);
    run(&s, "", 10);
    let start = s.snapshot();
    run(&s, "", 290);
    let hash = s.world().hash();
    assert_eq!(said(&s).iter().map(|p| p.1.as_str()).collect::<Vec<_>>(), ["broken by ball"], "once, and not for each piece");
    let all = pieces(&s, "wall");
    let stand = all.iter().filter(|p| p[2] == 0.0).count();
    assert!((20..=80).contains(&all.len()) && stand > all.len() / 2 && stand < all.len() - 3, "{stand} of {} stand", all.len());
    let hole = all.iter().filter(|p| p[2] == 0.0 && (p[0] - 0.5).abs() < 0.5 && (p[1] - 1.7).abs() < 0.3).count();
    let ball = s.world().things.iter().find(|t| s.shared.game.kinds[t.kind].name == "ball").map(|t| t.at[2]);
    assert!(hole == 0 && ball > Some(5.0), "the ball is through, at {ball:?}");
    s.restore(&start);
    run(&s, "", 290);
    assert_eq!(s.world().hash(), hash, "the same again");
    // After 8 seconds the loose ones are gone. The others stay.
    run(&s, "", 400);
    assert_eq!(pieces(&s, "wall").len(), stand);
    // A rule breaks all of it, whatever holds it.
    let rules = r#"fn wall_start(g, me) { after(me, 0.1, "go"); } fn wall_go(g, me) { shatter(me, 0, 1, -1, 12); }"#;
    let s = sim(BREAKS, r#"{ "kind": "wall", "at": [0, 1.5, 0] }"#, rules);
    run(&s, "", 200);
    let all = pieces(&s, "wall");
    let moved = all.iter().filter(|p| p[2] > 0.01).count();
    assert!(all.len() > 20 && moved > all.len() * 3 / 4, "{moved} of {}", all.len());
}

#[test]
fn hard_blows_blasts_and_rules_break_things() {
    // From 1 unit up it is 6 fast, and from 5 up 14.
    let falls = |high: f32| {
        let s = sim(BREAKS, &format!(r#"{{ "kind": "vase", "at": [0, {high}, 0] }}"#), "");
        run(&s, "", 70);
        pieces(&s, "vase").len()
    };
    assert_eq!(falls(1.5), 0, "a soft fall does not break it");
    let game = sim(BREAKS, r#"{ "kind": "vase", "at": [0, 1, 0] }"#, "").shared.game.clone();
    assert!(game.kinds.iter().all(|k| k.label.is_empty() == (k.name != "vase")), "a name tag does not stay above each piece");
    assert!((10..=16).contains(&falls(5.5)), "{:?}", falls(5.5));
    // A blast breaks the near pane and not the far one, and gives the pieces a push. These last a second.
    let things =
        r#"{ "kind": "pane", "at": [0, 1, 0] }, { "kind": "pane", "at": [0, 1, 60] }, { "kind": "post", "at": [0, 1, 2] }"#;
    let rules = "fn post_tick(g, me) { if tick() == 5 { g.n = blast(me, 6, 20).len(); } }";
    let s = sim(BREAKS, things, rules);
    run(&s, "", 20);
    let all = pieces(&s, "pane");
    assert!(all.len() > 8 && all.iter().all(|p| p[2] < 0.1), "{all:?}");
    run(&s, "", 70);
    assert!(pieces(&s, "pane").is_empty() && s.world().things.iter().filter(|t| t.at[2] == 60.0).count() == 1);
    // A piece does not break again, and there are never more than 300.
    let many = (0..40).map(|i| format!(r#"{{ "kind": "vase", "at": [{}, 0.6, 5] }}"#, i * 2)).collect::<Vec<_>>().join(", ");
    let rules = "fn vase_tick(g, me) { for p in shatter(me, me.x, me.y, me.z, 4) { shatter(p); } }";
    let s = sim(BREAKS, &many, rules);
    run(&s, "", 3);
    let now = pieces(&s, "vase").len();
    assert!((200..=300).contains(&now), "{now}");
    // A piece has room for as many others as it is big, and not as the whole wall was.
    let kinds = format!(r#"{BREAKS}, "chip": {{ "shape": "box .2 .2 .2", "body": "dynamic" }}"#);
    let rules = "fn wall_tick(g, me) { g.n = shatter(shatter(me)[0], \"chip\").len(); }";
    let s = sim(&kinds, r#"{ "kind": "wall", "at": [0, 1.5, 0] }"#, rules);
    run(&s, "", 1);
    let chips = s.world().things.iter().filter(|t| t.alive && s.shared.game.kinds[t.kind].name == "chip").count();
    assert!((1..30).contains(&chips), "{chips}");
}
