//! Joints and motors, cars, water, blasts, and things that break.
use smolengine::play::Inputs;
use smolengine::sim::Sim;
use smolengine::world::Game;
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
    wrong(X, PAIR, &each("drive(me, 1, 0);"), "has no \"wheels\"");
    wrong(X, PAIR, &each(r#"spin(nearest(me, "post"), 0, 9, 0);"#), "spin needs the body");
    wrong(X, PAIR, &each(r#"shatter(nearest(me, "post"), "floor");"#), "cannot break into floor");
    wrong(X, PAIR, &each("while true { join(me, nearest(me, \"post\"), \"rope 3\"); }"), "already 5000 joints");
    let car = |wheels: &str| format!(r#""bus": {{ "shape": "box 1 1 1", "body": "dynamic", "wheels": {wheels} }}"#);
    wrong(&car(r#"{ "kind": "tyre", "at": [1, 0, 1] }"#), PAIR, "", "did you mean \"tire\"?");
    wrong(&car(r#"{ "kind": "post", "at": [1, 0, 1] }"#), PAIR, "", "must have a \"cylinder\"");
    wrong(r#""x": { "shape": "box 1 1 1", "body": "fixed", "mass": 3 }"#, PAIR, "", "needs the body \"dynamic\"");
}
