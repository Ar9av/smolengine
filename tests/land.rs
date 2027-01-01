//! Hills, what stands and grows on them, and the camera that goes with who walks there.
use smolengine::picture::camera;
use smolengine::play::Inputs;
use smolengine::sim::{Sim, World};
use smolengine::world::{Body, Game, Value};
use std::rc::Rc;

fn open(look: &str, kinds: &str, things: &str, rules: &str) -> Result<Game, Vec<String>> {
    let json = format!(
        r#"{{ "smolengine": 1, "name": "land", "controls": {{ "up": "W", "right": "D" }}, "look": {{ {look} }}, "game": {{ "hits": 0 }},
        "kinds": {{ "land": {{ "shape": "hills 300 40 300 7 0 0 10", "body": "fixed" }},
          "hero": {{ "shape": "capsule .4 1.6", "body": "character" }}, {kinds} }},
        "levels": {{ "one": [ {{ "kind": "land", "at": [0, 3, 0] }}, {{ "kind": "hero", "at": [0, 0] }}, {things} ] }} }}"#
    );
    Game::parse(&json, rules)
}

fn sim(kinds: &str, things: &str, rules: &str) -> Sim {
    Sim::new(&Rc::new(open("", kinds, things, rules).unwrap_or_else(|e| panic!("{e:#?}"))), 1, 0)
        .unwrap_or_else(|e| panic!("{e:#?}"))
}

fn run(s: &Sim, input: &str, ticks: u32) {
    let input = Inputs::parse(input, &["up", "right"]).unwrap();
    for _ in 0..ticks {
        let tick = s.world().tick;
        s.step(input.keys(tick)).unwrap();
    }
}

/// How far the middle of a thing is above the ground.
fn above(s: &Sim, w: &World, i: usize) -> f32 {
    let [x, y, z] = w.things[i].at;
    y - w.height(&s.shared.game, x, z).expect("still over the land")
}

const WALK: &str = r#"fn hero_tick(g, me) { ahead(me, held("up") * 8); me.turn += held("right"); }"#;

#[test]
fn a_character_walks_over_hills_without_sinking_or_flying() {
    let s = sim(r#""x": {}"#, r#"{ "kind": "x", "at": [5, 5] }"#, WALK);
    for tick in 0..900 {
        run(&s, "hold up 0-900; hold right 300-380", 1);
        let (high, grounded) = (above(&s, &s.world(), 1), s.world().things[1].grounded);
        assert!((0.75..1.3).contains(&high), "tick {tick}: {high}");
        assert!(tick < 5 || grounded, "tick {tick} in the air at {high}");
    }
    let [x, _, z] = s.world().things[1].at;
    assert!(x.hypot(z) > 60.0, "{x} {z}");
}

/// Hills have no inside that would push things out.
#[test]
fn nothing_falls_through_hills() {
    let kinds = r#""ball": { "shape": "sphere .3", "body": "dynamic" }, "crate": { "shape": "box 1 1 1", "body": "dynamic" }"#;
    let many: Vec<String> = (0..60)
        .map(|i| {
            format!(
                r#"{{ "kind": "{}", "at": [{}, {}, {}] }}"#,
                ["ball", "crate"][i % 2],
                (i % 8 * 9) as i32 - 30,
                40 + i,
                (i / 8 * 9) as i32 - 30
            )
        })
        .collect();
    let s = sim(kinds, &many.join(","), "fn ball_start(g, me) { me.vy = -300; } fn crate_start(g, me) { me.vy = -90; }");
    run(&s, "", 600);
    let w = s.world();
    for i in 2..w.things.len() {
        assert!(above(&s, &w, i) > 0.1, "{i} at {:?}", w.things[i].at);
    }
}

#[test]
fn touch_rules_see_what_grows_and_rewinding_replays_it() {
    let kinds = r#""tree": { "shape": "cylinder .6 6", "body": "fixed" }, "coin": { "shape": "sphere .5", "body": "trigger" }"#;
    let things = r#"{ "kind": "tree", "scatter": 500, "apart": 5 }, { "kind": "coin", "scatter": 300 }"#;
    let rules = format!("{WALK} fn hero_touch(g, me, other) {{ if other.kind != \"land\" {{ g.hits += 1; }} }}");
    let s = sim(kinds, things, &rules);
    run(&s, "hold up 0-1800; hold right 300-380", 300);
    let then = s.snapshot();
    run(&s, "hold up 0-1800; hold right 300-380", 900);
    let (hash, hits) = (s.world().hash(), s.world().game[0].clone());
    assert!(matches!(hits, Value::Int(n) if n > 2), "{hits:?}");
    s.restore(&then);
    run(&s, "hold up 0-1800; hold right 300-380", 900);
    assert_eq!(s.world().hash(), hash);
}

#[test]
fn what_grows_stands_in_the_ground_apart_from_each_other_and_off_level_places() {
    let things = r#"{ "kind": "tree", "scatter": 400, "apart": 4, "size": [0.5, 2] }, { "kind": "tree", "at": [60, 60] }"#;
    let g = open("", r#""tree": { "shape": "box 1 6 1", "body": "fixed" }"#, things, "").unwrap();
    let land = g.kinds.iter().find_map(|k| k.land.as_ref()).unwrap();
    let trees: Vec<_> = g.levels[0].1.iter().filter(|p| p.scattered).collect();
    assert_eq!(trees.len(), 400);
    for (i, p) in trees.iter().enumerate() {
        let (size, ground) = (p.paint.unwrap().looks[3], land.at(p.at[0], p.at[2]).unwrap() + 3.0);
        assert!(p.at[1] - 3.0 * size <= ground + 1e-3 && p.at[1] + 3.0 * size > ground, "{:?}", p.at);
        assert!(p.at[0].hypot(p.at[2]) > 10.0);
        for q in &trees[i + 1..] {
            assert!((p.at[0] - q.at[0]).hypot(p.at[2] - q.at[2]) >= 4.0);
        }
    }
    let again = open("", r#""tree": { "shape": "box 1 6 1", "body": "fixed" }"#, things, "").unwrap();
    assert!(again.levels[0].1.iter().zip(&g.levels[0].1).all(|(a, b)| a.at == b.at && a.turn == b.turn));
}

#[test]
fn the_camera_goes_with_who_it_follows() {
    for (view, far) in [("behind", 9.0..12.0), ("eyes", 0.5..0.7)] {
        let look = format!(r#""view": "{view}""#);
        let s = Sim::new(&Rc::new(open(&look, r#""x": {}"#, r#"{ "kind": "x", "at": [5, 5] }"#, WALK).unwrap()), 1, 0).unwrap();
        run(&s, "hold right 0-90", 200);
        let w = s.world();
        let (eye, target) = camera(&s.shared.game, &w, 0, None);
        let way = target - eye;
        assert!((w.things[1].turn - 90.0).abs() < 2.0);
        assert!(way.x > way.z.abs() * 20.0, "{view} looks along {way}");
        let away = (eye - rapier3d::glamx::Vec3::from(w.things[1].at)).length();
        assert!(far.contains(&away), "{view}: {away}");
    }
}

#[test]
fn mistakes_with_hills_are_reported() {
    let wrong = |kinds: &str, things: &str, rules: &str, says: &str| {
        let said = open("", kinds, things, rules).err().or_else(|| {
            let g = Rc::new(open("", kinds, things, rules).unwrap());
            Sim::new(&g, 1, 0).err()
        });
        let said = said.unwrap_or_default().join("\n");
        assert!(said.contains(says), "{things}: \"{said}\" does not say \"{says}\"");
    };
    let x = r#""x": { "shape": "box 1 1 1", "body": "fixed" }"#;
    wrong(x, r#"{ "kind": "x", "at": [900, 0] }"#, "", "levels.one[2].at: must be [x, y, z], or [x, z] where");
    wrong(x, r#"{ "kind": "x", "scatter": 5, "at": 3, "in": [1, 2] }"#, "", "from one corner to the other");
    wrong(x, r#"{ "kind": "x", "scatter": -5 }"#, "", "scatter");
    wrong(
        r#""x": { "shape": "hills 5 5 5 5", "body": "fixed" }"#,
        r#"{ "kind": "x", "at": [0, 0, 0] }"#,
        "",
        "hills takes width and depth",
    );
    wrong(
        r#""x": { "shape": "hills 50 5 50 5", "body": "dynamic" }"#,
        r#"{ "kind": "x", "at": [0, 0, 0] }"#,
        "",
        "hills never move",
    );
    let many = [r#"{ "kind": "land", "at": [0, 0, 0] }"#; 9].join(",");
    wrong(x, &many, "", "the limit is 8");
    let g = open("", x, r#"{ "kind": "x", "scatter": 9000, "apart": 50 }"#, "").unwrap();
    assert!(g.notes[0].contains("of 9000 x found a place"), "{:?}", g.notes);
    assert!(g.kinds.iter().any(|k| k.body == Body::Fixed));
}
