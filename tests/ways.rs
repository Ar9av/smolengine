//! Ways over more than the ground: gaps, edges, ladders and doors. And walkers who do not stand in each other's way.

use smolengine::play::Inputs;
use smolengine::sim::Sim;
use smolengine::world::{Game, Value};
use std::rc::Rc;

/// A game with two floors, 4 apart, whose tops are at 0 and at `high`. The hero begins on the first and wants to get to the flag.
fn open(high: f32, kinds: &str, things: &str, rules: &str) -> Result<Sim, String> {
    let json = format!(
        r##"{{ "smolengine": 1, "name": "T", "gravity": 20, "game": {{ "log": "", "found": true }},
        "kinds": {{ "floor": {{ "shape": "box 8 1 8", "body": "fixed" }}, "flag": {{ "shape": "box .2 .2 .2", "body": "none" }},
            "hero": {{ "shape": "capsule .3 1.8", "body": "character" }} {kinds} }},
        "levels": {{ "a": [{{ "kind": "floor", "at": [0, -0.5, 0] }}, {{ "kind": "floor", "at": [0, {}, 12] }},
            {{ "kind": "hero", "at": [1, 0.91, -2] }}, {{ "kind": "flag", "at": [2, {}, 14] }} {things}] }} }}"##,
        high - 0.5,
        high + 0.5
    );
    let rules = format!("fn hero_tick(g, me) {{ if !route(me, nearest(me, \"flag\"), 4) {{ g.found = false; }} }} {rules}");
    let game = Game::open(&json, &rules, &|_| Err("no files".into())).map_err(|e| e.join("\n"))?;
    Sim::new(&Rc::new(game), 1, 0).map_err(|e| e.join("\n"))
}

/// How high the hero got.
fn run(s: &Sim, ticks: u32) -> f32 {
    let input = Inputs::parse("", &[]).unwrap();
    let mut top = f32::MIN;
    for n in 0..ticks {
        s.step(input.keys(n)).unwrap();
        top = top.max(s.world().things[2].at[1]);
    }
    top
}

fn there(s: &Sim) -> bool {
    let w = s.world();
    let [a, b] = [w.things[2].at, w.things[3].at];
    (a[0] - b[0]).hypot(a[2] - b[2]) < 1.5 && (a[1] - b[1]).abs() < 1.0
}

fn link(by: &str, to: &str, more: &str) -> String {
    format!(r#", "way": {{ "links": [{{ "by": "{by}", "from": [0, 0, 0], "to": {to} {more} }}] }}"#)
}

/// The second floor begins at z = 8, so the foot of a wall needs ground before it.
const FOOT: &str = r#", { "kind": "floor", "at": [0, -0.5, 4] }, { "kind": "way", "at": [-1, 0, 7.5] }"#;

#[test]
fn a_way_leads_over_a_gap() {
    let s = open(0.0, "", "", "").unwrap();
    run(&s, 300);
    assert!(!there(&s) && s.world().game[0] == Value::Bool(false), "there is no way without a link");
    let s = open(0.0, &link("jump", "[0, 0, 5]", ""), r#", { "kind": "way", "at": [-1, 0, 3.5] }"#, "").unwrap();
    let top = run(&s, 300);
    assert!(there(&s) && top > 1.3 && top < 2.5, "{top} {:?}", s.world().things[2].at);
    assert_eq!(s.world().game[0], Value::Bool(true));
    // It goes with the thing, also when that is turned.
    let turned = r#", { "kind": "way", "at": [-1, 0, 3.5], "turn": -90 }"#;
    let s = open(0.0, &link("jump", "[5, 0, 0]", ""), turned, "").unwrap();
    run(&s, 300);
    assert!(there(&s), "{:?}", s.world().things[2].at);
}

#[test]
fn a_way_leads_up_an_edge_and_on_a_ladder() {
    let s = open(1.5, &link("climb", "[0, 1.5, 1]", ""), FOOT, "").unwrap();
    run(&s, 400);
    assert!(there(&s), "{:?}", s.world().things[2].at);
    // Up, and down again, because it leads both ways.
    let back = "fn flag_tick(g, me) { if tick() == 500 { me.x = 1; me.y = 0.5; me.z = -2; } }";
    let s = open(4.0, &link("ladder", "[0, 4, 1.2]", r#", "both": true"#), FOOT, back).unwrap();
    run(&s, 490);
    assert!(there(&s), "{:?}", s.world().things[2].at);
    run(&s, 510);
    assert!(there(&s) && s.world().things[2].at[1] < 1.0, "{:?}", s.world().things[2].at);
}

#[test]
fn the_world_can_go_back_into_the_middle_of_a_ladder() {
    let s = open(4.0, &link("ladder", "[0, 4, 1.2]", ""), FOOT, "").unwrap();
    while s.world().things[2].at[1] < 2.0 {
        run(&s, 1);
        assert!(s.world().tick < 400, "he never climbs: {:?}", s.world().things[2].at);
    }
    let half = s.snapshot();
    run(&s, 200);
    let hash = s.world().hash();
    s.restore(&half);
    run(&s, 200);
    assert_eq!(s.world().hash(), hash);
}

#[test]
fn who_walks_knocks_at_a_door() {
    let kind = r#", "half": { "shape": "box 3.2 3 .4", "body": "fixed" }, "door": { "shape": "box 1.6 3 .3", "body": "moving", "door": true,
        "fields": { "locked": false } }"#;
    let things = r#", { "kind": "floor", "at": [0, -0.5, 4] }, { "kind": "half", "at": [-2.4, 1.5, 4] },
        { "kind": "half", "at": [2.4, 1.5, 4] }, { "kind": "door", "at": [0, 1.5, 4], "locked": false }"#;
    let rules = "fn door_knock(g, me, other) { g.log += \"k\"; glide(me, 1.6, me.y, me.z, 0.5); }";
    let s = open(0.0, kind, things, rules).unwrap();
    run(&s, 400);
    assert!(there(&s), "{:?} {:?}", s.world().things[2].at, s.world().game);
    assert!(matches!(&s.world().game[1], Value::Text(t) if (1..5).contains(&t.len())), "{:?}", s.world().game);
    // A door that is locked is a wall.
    let kind = kind.replace(r#""door": true"#, r#""door": "!locked""#);
    let s = open(0.0, &kind, &things.replace(r#""locked": false"#, r#""locked": true"#), rules).unwrap();
    run(&s, 400);
    assert!(!there(&s) && s.world().game[..] == [Value::Bool(false), Value::Text(String::new())], "{:?}", s.world().game);
    let error = open(0.0, &kind, things, "").err().unwrap();
    assert!(error.contains("write fn door_knock(g, me, other)"), "{error}");
}

/// Two groups of `many` that change places, and a wall between them with a gap so wide. Gives the tick in which the last one is
/// there, and how many ticks somebody wanted to go and stood.
fn crowd(avoids: bool, many: usize, gap: f32) -> (u32, usize) {
    let wide = ((20.0 - gap) / 2.0).max(0.1);
    let json = format!(
        r##"{{ "smolengine": 1, "name": "T", "gravity": 20, "game": {{ "there": 0 }},
        "kinds": {{ "floor": {{ "shape": "box 40 1 40", "body": "fixed" }}, "wall": {{ "shape": "box {wide} 3 .6", "body": "fixed" }},
            "walker": {{ "shape": "capsule .3 1.8", "body": "character", "avoids": {avoids}, "fields": {{ "tx": 0.0, "tz": 0.0, "done": false }} }} }},
        "levels": {{ "a": [{{ "kind": "floor", "at": [0, -0.5, 0] }} {}] }} }}"##,
        if gap < 20.0 {
            let x = (gap + wide) / 2.0;
            format!(r#", {{ "kind": "wall", "at": [{x}, 1.5, 0] }}, {{ "kind": "wall", "at": [-{x}, 1.5, 0] }}"#)
        } else {
            String::new()
        }
    );
    let rules = format!(
        "fn floor_start(g, me) {{
            for n in 0..{many} {{
                let x = (n % 4) * 1.6 - 2.4; let z = 5 + (n / 4) * 1.6;
                let a = create(\"walker\", x, 0.91, z); a.tx = x; a.tz = -z;
                let b = create(\"walker\", x, 0.91, -z); b.tx = x; b.tz = z;
            }}
        }}
        fn walker_tick(g, me) {{
            if me.done {{ me.vx = 0; me.vz = 0; return; }}
            route(me, me.tx, 0.91, me.tz, 3);
            if abs(me.x - me.tx) + abs(me.z - me.tz) < 1 {{ me.done = true; g.there += 1; }}
        }}"
    );
    let game = Game::open(&json, &rules, &|_| Err("no files".into())).unwrap();
    let s = Sim::new(&Rc::new(game), 1, 0).unwrap();
    let (input, mut stood) = (Inputs::parse("", &[]).unwrap(), 0);
    for tick in 0..3000 {
        let was: Vec<_> = s.world().things.iter().map(|t| t.at).collect();
        s.step(input.keys(0)).unwrap();
        let w = s.world();
        if w.game[0] == Value::Int(many as i64 * 2) {
            return (tick, stood);
        }
        let still = |t: &smolengine::sim::Thing, a: &[f32; 3]| t.fields.first() == Some(&Value::Bool(false)) && t.at == *a;
        stood += w.things.iter().zip(&was).skip(5).filter(|(t, a)| still(t, a)).count();
    }
    (3000, stood)
}

#[test]
fn a_crowd_does_not_get_stuck() {
    // Two that meet head on, 24 in the open, and 24 in a gap that two can just pass.
    assert_eq!(crowd(false, 1, 20.0).0, 3000);
    for (many, gap, most) in [(1, 20.0, 250), (12, 20.0, 800), (12, 1.4, 1500)] {
        let (ticks, stood) = crowd(true, many, gap);
        assert!(ticks < most && stood < 50, "{many} through {gap}: {ticks} ticks, and {stood} times somebody stood");
    }
}

#[test]
fn mistakes_in_ways_are_found() {
    let no = |kind: &str, text: &str| {
        let e = open(0.0, &format!(r#", "way": {{ {kind} }}"#), "", "").err().unwrap_or_default();
        assert!(e.contains(text), "{kind}: {e}");
    };
    no(r#""links": [{ "by": "jmup", "from": [0, 0, 0], "to": [0, 0, 3] }]"#, "did you mean \"jump\"");
    no(r#""links": [{ "by": "jump", "from": [0, 0, 0], "to": [0, 0, 0] }]"#, "must be from 0.3 to 100");
    no(r#""links": [{ "by": "jump", "from": [0, 0, 0] }]"#, "must be [x, y, z]");
    no(r#""links": [{ "by": "climb", "from": [0, 2, 0], "to": [0, 0, 1] }]"#, "a climb leads up");
    no(r#""links": [{ "by": "climb", "from": [0, 0, 0], "to": [0, 1, 1], "both": true }]"#, "a climb leads up only");
    let many = vec![r#"{ "by": "jump", "from": [0, 0, 0], "to": [0, 0, 3] }"#; 17].join(",");
    no(&format!(r#""links": [{many}]"#), "the limit is 16");
    no(r#""door": true"#, "needs the body \"fixed\" or \"moving\"");
    no(r#""shape": "box 1 1 1", "body": "fixed", "door": "opne""#, "unknown name");
    no(r#""avoids": true"#, "needs the body \"character\" or \"moving\"");
}

#[test]
fn too_many_links_in_a_level_are_reported() {
    let note = |many: usize| {
        let link = r#"{ "by": "jump", "from": [0, 0, 0], "to": [0, 0, 3], "both": true }"#;
        let kind = format!(r#", "way": {{ "links": [{}] }}"#, vec![link; 10].join(","));
        let s = open(0.0, &kind, &r#", { "kind": "way", "at": [0, 0, 5] }"#.repeat(many), "").unwrap();
        let play = smolengine::run::Play { ticks: Some(2), ..Default::default() };
        smolengine::run::play(&s.shared.game, &play).unwrap().notes.join("\n").contains("more than 200 links")
    };
    assert!(!note(10) && note(11));
}
