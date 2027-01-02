//! Hills, what stands and grows on them, and the camera that goes with who walks there.
use smolengine::picture::camera;
use smolengine::play::{Inputs, Keys};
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

/// Hills wider than 4096 are only worked out near what moves. This is 18 km from their middle.
#[test]
fn wide_hills_hold_what_moves_far_from_their_middle() {
    let json = r#"{ "smolengine": 1, "name": "wide", "controls": { "up": "W", "right": "D" }, "game": { "hits": 0, "found": false, "seen": "" },
        "kinds": { "land": { "shape": "hills 40960 300 40960 5", "body": "fixed" }, "hero": { "shape": "capsule .4 1.6", "body": "character" },
          "fox": { "shape": "box .6 .6 .6", "body": "character" }, "fast": { "shape": "sphere .3", "body": "dynamic" },
          "ball": { "shape": "sphere .5", "body": "dynamic", "friction": 0 }, "wall": { "shape": "box 12 4 1", "body": "fixed" } },
        "levels": { "one": [ { "kind": "land", "at": [0, 3, 0] }, { "kind": "hero", "at": [18000, 18000] }, { "kind": "fox", "at": [18060, 18050] },
          { "kind": "wall", "at": [18035, 18030], "turn": 40 }, { "kind": "fast", "at": [18031, 300, 17990] }, { "kind": "fast", "at": [18032, 300, 17995] },
          { "kind": "ball", "at": [17981, 17960] } ] } }"#;
    let rules = r#"
        fn hero_tick(g, me) {
          ahead(me, held("up") * 8); me.turn += held("right");
          if tick() == 5 {
            g.seen = ray(me, 0, -50, 0).kind;
            let p = probe(me, 0, -50, 0);
            // Straight up from the slope, and as high as the hills are.
            if abs(p.y - height(p.x, p.z)) > 0.05 || p.normal.y < 0.5 || p.normal.y > 1 { g.seen = "wrong"; }
          }
        }
        fn hero_touch(g, me, other) { if other.kind == "land" { g.hits += 1; } }
        fn fast_start(g, me) { me.vy = -300; }
        fn ball_start(g, me) { me.vx = 6; }
        fn fox_tick(g, me) { if route(me, nearest(me, "hero"), 5) { g.found = true; } }"#;
    let game = Game::parse(json, rules).unwrap_or_else(|e| panic!("{e:#?}"));
    let s = Sim::new(&Rc::new(game), 1, 0).unwrap();
    let input = "hold up 0-900; hold right 300-380";
    let (mut last, mut crossed) = ([0.0; 3], 0);
    for tick in 0..600 {
        run(&s, input, 1);
        let w = s.world();
        let high = above(&s, &w, 1);
        assert!((0.75..1.3).contains(&high), "tick {tick}: {high}");
        // No square kicks a ball that comes from the one before: one ends here.
        let (at, now) = (w.things[6].at[0], w.things[6].vel);
        crossed += i32::from((at - 17984.0).abs() < 0.5);
        let kick = (now[0] - last[0]).hypot(now[1] - last[1]).hypot(now[2] - last[2]);
        assert!((at - 17984.0).abs() > 1.0 || kick < 0.5, "tick {tick}: from {last:?} to {now:?}");
        last = now;
    }
    assert!(crossed > 2, "{crossed}");
    let w = s.world();
    assert!((1..w.things.len()).all(|i| above(&s, &w, i) > 0.1));
    assert!(
        w.game[0] == Value::Bool(true) && matches!(w.game[1], Value::Int(500..=600)) && w.game[2] == Value::Text("land".into()),
        "{:?}",
        w.game
    );
    drop(w);
    let then = s.snapshot();
    run(&s, input, 300);
    let hash = s.world().hash();
    s.restore(&then);
    run(&s, input, 300);
    assert_eq!(s.world().hash(), hash);
}

#[test]
fn mistakes_with_wide_hills_are_reported() {
    let wrong = |shape: &str, things: &str, says: &str| {
        let json = format!(
            r#"{{ "smolengine": 1, "name": "wide", "kinds": {{ "land": {{ "shape": "{shape}", "body": "fixed" }}, "more": {{ "shape": "hills 64 5 64 1", "body": "fixed" }} }},
            "levels": {{ "one": [ {things} ] }} }}"#
        );
        let said = Game::parse(&json, "").err().unwrap_or_default().join("\n");
        assert!(said.contains(says), "{shape} {things}: {said}");
    };
    wrong("hills 50000 100 50000 1", r#"{ "kind": "land", "at": [0, 0, 0] }"#, "40960");
    wrong("hills 5000 100 5000 1", r#"{ "kind": "land", "at": [0, 0, 0] }"#, "the only kind of hills");
}

#[test]
fn mistakes_with_wide_forests_are_reported() {
    let said = |body: &str, scatter: &str, rules: &str| {
        let json = format!(
            r#"{{ "smolengine": 1, "name": "wide", "kinds": {{ "land": {{ "shape": "hills 40960 100 40960 1", "body": "fixed" }},
              "tree": {{ "shape": "box 1 4 1", "body": "{body}" }} }},
            "levels": {{ "one": [ {{ "kind": "land", "at": [0, 0, 0] }}, {{ "kind": "tree", "scatter": {scatter} }} ] }} }}"#
        );
        Game::parse(&json, rules).and_then(|g| Sim::new(&Rc::new(g), 1, 0)).err().unwrap_or_default().join("\n")
    };
    for (body, scatter, rules, says) in [
        ("fixed", "1000000", "", ""),
        ("fixed", "1000000", "fn tree_touch(g, me, other) { }", ""),
        ("dynamic", "1000000", "", "only what has the body"),
        ("fixed", "1000000", "fn tree_tick(g, me) { }", "cannot have a start or tick rule"),
        ("fixed", "1000000", "fn tree_start(g, me) { }", "cannot have a start or tick rule"),
        ("fixed", "20000000, \"apart\": 9", "", "so many never find a place"),
        ("fixed", "20000000, \"in\": [0, 0, 9000, 9000], \"apart\": 1", "", "within 1100 units"),
        ("fixed", "30000000", "", "scatter"),
        // Dense, but not many.
        ("fixed", "3000, \"in\": [0, 0, 100, 100], \"apart\": 1", "", ""),
        ("fixed", "90000, \"in\": [0, 0, 99, 99], \"apart\": 0.1", "", "inside of each other"),
        ("fixed", "1000, \"in\": [22000, 0, 24000, 9]", "", "so many never find a place"),
    ] {
        let begin = std::time::Instant::now();
        let said = said(body, scatter, rules);
        assert!(begin.elapsed().as_secs_f32() < 3.0, "{scatter} took {:?}", begin.elapsed());
        assert!(if says.is_empty() { said.is_empty() } else { said.contains(says) }, "{body} {scatter} {rules}: {said}");
    }
}

/// On wide hills only what grows near a player is there. Who comes back finds all as it was left.
#[test]
fn a_wide_forest_comes_back_as_it_was_left() {
    let json = r##"{ "smolengine": 1, "name": "wide", "look": { "follow": "bird" }, "game": { "left": 0 },
        "kinds": { "land": { "shape": "hills 40960 300 40960 5", "body": "fixed" }, "bird": { "shape": "box 1 1 1", "body": "moving" },
          "tree": { "shape": "cylinder .4 6", "body": "fixed", "fields": { "hurt": 0 } }, "bush": { "shape": "sphere 1", "body": "none" } },
        "levels": { "one": [ { "kind": "land", "at": [0, 0, 0] }, { "kind": "bird", "at": [-9000, 200, 7000] },
          { "kind": "tree", "scatter": 2000000, "apart": 8, "size": [0.8, 1.5] }, { "kind": "bush", "scatter": 1000000, "high": [-60, 20] } ] } }"##;
    let rules = r##"
        fn bird_tick(g, me) {
          if tick() == 5 { remove(nearest(me, "tree")); }
          if tick() == 6 { let t = nearest(me, "tree"); t.hurt = 3; }
          if tick() == 7 { let b = nearest(me, "bush"); b.color = "#ff0000"; }
          me.vx = if tick() < 10 || tick() >= 1210 { 0 } else if tick() < 610 { 400 } else { -400 };
        }"##;
    let s = Sim::new(&Rc::new(Game::parse(json, rules).unwrap_or_else(|e| panic!("{e:#?}"))), 1, 0).unwrap();
    // What is near the place where the bird began, and the trees and bushes in all.
    let near = || {
        let w = s.world();
        let here = w.things.iter().filter(|t| t.kind != 0 && (t.at[0] + 9000.0).hypot(t.at[2] - 7000.0) < 900.0);
        let mut all: Vec<String> =
            here.map(|t| format!("{} {:?} {} {:?} {:?}", t.kind, t.at, t.turn, t.fields, t.paint)).collect();
        all.sort();
        (all, w.things.len())
    };
    let first = near();
    run(&s, "", 10);
    let left = near();
    assert!(first.0.len() > 3000 && left.0.len() == first.0.len() - 1, "{} {}", first.0.len(), left.0.len());
    run(&s, "", 400);
    let then = s.snapshot();
    let mut most = 0;
    for _ in 0..200 {
        run(&s, "", 1);
        most = most.max(s.world().things.len());
    }
    assert!(near().0.len() <= 2, "what was changed stays, the rest is gone: {:?}", near().0);
    assert!(most < first.1 * 5 / 4, "{most} and {} at first", first.1);
    run(&s, "", 800);
    let back = near().0;
    assert_eq!(back.len(), left.0.len());
    assert!(back == left.0, "{:?}", back.iter().zip(&left.0).find(|(a, b)| a != b));
    let hash = s.world().hash();
    s.restore(&then);
    run(&s, "", 1000);
    assert_eq!(s.world().hash(), hash);
    // Put elsewhere, all around it is there at once, and here too when it comes back.
    let put = |x: f32| {
        s.shared.world.borrow_mut().things[1].at[0] = x;
        run(&s, "", 2);
    };
    put(12000.0);
    assert!(near().0.len() <= 2 && near().1 > first.1 / 2, "{}", near().1);
    put(-9000.0);
    assert!(near().0 == left.0);
}

/// A rule that lifts the hills does not change what grows, where it is forgotten and grown again.
#[test]
fn a_wide_forest_stays_when_a_rule_moves_the_hills() {
    let json = r#"{ "smolengine": 1, "name": "wide", "look": { "follow": "bird" },
        "kinds": { "land": { "shape": "hills 40960 300 40960 5", "body": "fixed" }, "bird": { "shape": "box 1 1 1", "body": "moving" },
          "tree": { "shape": "cylinder .4 6", "body": "fixed" } },
        "levels": { "one": [ { "kind": "land", "at": [0, 0, 0] }, { "kind": "bird", "at": [0, 300, 0] },
          { "kind": "tree", "scatter": 5000000, "apart": 6, "high": [-150, 10] } ] } }"#;
    let trees = |rules: &str| {
        let s = Sim::new(&Rc::new(Game::parse(json, rules).unwrap_or_else(|e| panic!("{e:#?}"))), 1, 0).unwrap();
        run(&s, "", 700);
        s.world().things.iter().map(|t| t.at).skip(1).collect::<Vec<_>>()
    };
    let fly = "me.vx = if tick() < 350 { 400 } else { -400 };";
    let still = trees(&format!("fn bird_tick(g, me) {{ {fly} }}"));
    assert!(still.len() > 1000);
    for lift in [160, -160] {
        let rules = format!("fn bird_tick(g, me) {{ if tick() == 5 {{ let l = nearest(me, \"land\"); l.y = {lift}; }} {fly} }}");
        assert!(trees(&rules) == still, "{lift}");
    }
}

/// A game on hills that are level at 0 0, with files that its level can name.
fn from_files(things: &str, files: &[(&str, &str)]) -> Result<Game, String> {
    let json = format!(
        r#"{{ "smolengine": 1, "name": "files", "kinds": {{ "land": {{ "shape": "hills 300 40 300 7 0 0 30", "body": "fixed" }},
          "house": {{ "shape": "box 4 3 6", "body": "fixed", "fields": {{ "file": "", "doors": 1 }} }}, "tree": {{ "shape": "cylinder .3 4", "body": "fixed" }} }},
        "levels": {{ "one": [ {{ "kind": "land", "at": [0, 3, 0] }}, {things} ] }} }}"#
    );
    let load = |f: &str| files.iter().find(|n| n.0 == f).map(|n| n.1.as_bytes().to_vec()).ok_or("no such file".to_string());
    Game::open(&json, "", &load).map_err(|e| e.join("\n"))
}

#[test]
fn a_level_takes_things_from_files_and_moves_them() {
    let village = r#"[ { "kind": "house", "at": [10, 2, 0], "turn": 30, "doors": 2 }, { "kind": "tree", "at": [0, 5] }, { "file": "levels/yard.json", "at": [10, 0, 10] } ]"#;
    let yard = r#"[ { "kind": "tree", "at": [0, 1, 1] }, { "kind": "tree", "scatter": 9, "in": [0, 0, 20, 4], "apart": 1 } ]"#;
    let files = [("levels/village.json", village), ("levels/yard.json", yard)];
    let things = r#"{ "file": "levels/village.json", "at": [25, 0, 0] }, { "file": "levels/village.json", "at": [60, -50], "turn": 90 },
        { "kind": "house", "at": [-9, 9, 9], "file": "a field of this kind" }"#;
    let g = from_files(things, &files).unwrap_or_else(|e| panic!("{e}"));
    let land = g.kinds.iter().find_map(|k| k.land.as_ref()).unwrap();
    let all = &g.levels[0].1;
    // Its own come first, then those of the files in their order, and what was scattered.
    let near = |i: usize, at: [f32; 3], turn: f32| {
        let p = &all[i];
        assert!(
            p.at.iter().zip(at).all(|(a, b)| (a - b).abs() < 0.01) && p.turn == turn,
            "{i}: {:?} {}, not {at:?}",
            p.at,
            p.turn
        );
    };
    assert_eq!((all.len(), all.iter().filter(|p| p.scattered).count()), (26, 18));
    near(1, [-9.0, 9.0, 9.0], 0.0);
    near(2, [35.0, 2.0, 0.0], 30.0);
    near(4, [35.0, 1.0, 11.0], 0.0);
    // A quarter turn around up takes x to -z. Heights count from the ground where the file was put.
    let ground = land.at(60.0, -50.0).unwrap() + 3.0;
    near(5, [60.0, ground + 2.0, -60.0], 120.0);
    near(7, [71.0, ground + 1.0, -60.0], 90.0);
    let tree = all[6].at;
    assert!((tree[0] - 65.0).abs() < 0.01 && (tree[1] - 2.0 - land.at(tree[0], tree[2]).unwrap() - 3.0).abs() < 0.3, "{tree:?}");
    for p in &all[8..17] {
        assert!((35.0..55.0).contains(&p.at[0]) && (10.0..14.0).contains(&p.at[2]), "{:?}", p.at);
    }
    for p in &all[17..] {
        assert!((70.0..74.0).contains(&p.at[0]) && (-80.0..-60.0).contains(&p.at[2]), "{:?}", p.at);
    }
}

#[test]
fn a_place_comes_and_goes_and_remembers() {
    let root = format!("{}/tests/valley", env!("CARGO_MANIFEST_DIR"));
    let load = |f: &str| std::fs::read(format!("{root}/{f}")).map_err(|e| e.to_string());
    let text = |f: &str| String::from_utf8(load(f).unwrap()).unwrap();
    let game = Rc::new(Game::open(&text("game.json"), &text("game.rhai"), &load).unwrap_or_else(|e| panic!("{e:?}")));
    let kind = |name: &str| game.kinds.iter().position(|k| k.name == name).unwrap();
    let sim = Sim::new(&game, 1, 0).unwrap();
    let all = |kind| {
        let w = sim.world();
        let found = w.things.iter().filter(|t| t.kind == kind && t.alive).map(|t| (t.id, t.at, t.fields.clone()));
        found.collect::<Vec<_>>()
    };
    let go = |keys: &[&str], ticks: u32| {
        let keys = Keys { held: keys.iter().map(|k| k.to_string()).collect(), ..Keys::default() };
        (0..ticks).for_each(|_| sim.step(keys.clone()).unwrap());
    };
    assert!(all(kind("house")).is_empty());
    go(&["ahead"], 800);
    let (houses, coins, crates) = (all(kind("house")), all(kind("coin")), all(kind("crate")));
    assert_eq!((houses.len(), coins.len(), crates.len()), (3, 1, 1));
    let before = sim.snapshot();
    go(&["back"], 1000);
    assert!([all(kind("house")), all(kind("coin")), all(kind("crate"))].iter().all(Vec::is_empty));
    let far = sim.snapshot();
    go(&["ahead"], 650);
    // The same numbers, so whoever wrote one down still finds them, and the crate is not back where the file says.
    assert_eq!((all(kind("house")), all(kind("coin"))), (houses, coins));
    let [was, is] = [&crates[0], &all(kind("crate"))[0]];
    assert!(was.0 == is.0 && was.1[0] > 158.0 && is.1[0] > 158.0, "{was:?} {is:?}");
    assert!(sim.world().things.iter().is_sorted_by_key(|t| t.id));
    // A rewind to either side of it plays the same again.
    let end = sim.world().hash();
    sim.restore(&far);
    go(&["ahead"], 650);
    assert_eq!(sim.world().hash(), end);
    sim.restore(&before);
    go(&["back"], 1000);
    go(&["ahead"], 650);
    assert_eq!(sim.world().hash(), end);
}

/// Somebody whose rules always wait for something goes too, and time stands still for them. Without a player nothing comes or goes.
#[test]
fn a_place_goes_with_its_timers_and_waits_for_the_next_player() {
    let json = r#"{ "smolengine": 1, "name": "T", "controls": { "walk": "W", "die": "X" }, "look": { "follow": "hero" },
        "kinds": { "hero": { "body": "none" }, "guard": { "body": "none", "fields": { "shots": 0, "turns": 0 } }, "home": { "body": "none" } },
        "levels": { "l": [ { "kind": "hero", "at": [500, 0, 0] }, { "file": "a.json", "at": [500, 0, 0], "near": 50 }, { "file": "b.json", "near": 50 } ] } }"#;
    let rules = r#"fn guard_start(g, me) { after(me, 1, "turn"); }
        fn guard_turn(g, me) { me.turns += 1; after(me, 1, "turn"); }
        fn guard_tick(g, me) { if ready(me, "shoot", 2) { me.shots += 1; } }
        fn hero_tick(g, me) { if held("walk") == 1 { me.x = 900.0; } else { me.x = 500.0; } if held("die") == 1 { remove(me); } }"#;
    let load = |f: &str| {
        Ok(format!(r#"[{{ "kind": "{}", "at": [0, 0, 0] }}]"#, if f == "a.json" { "guard" } else { "home" }).into_bytes())
    };
    let game = Rc::new(Game::open(json, rules, &load).unwrap_or_else(|e| panic!("{e:?}")));
    let sim = Sim::new(&game, 1, 0).unwrap();
    let go = |key: &str, ticks: u32| {
        let keys = Keys { held: vec![key.to_string()], ..Keys::default() };
        (0..ticks).for_each(|_| sim.step(keys.clone()).unwrap());
    };
    let all = |name: &str| {
        let w = sim.world();
        let found = w.things.iter().filter(|t| t.alive && game.kinds[t.kind].name == name).map(|t| format!("{:?}", t.fields));
        found.collect::<Vec<_>>()
    };
    go("", 90);
    let before = all("guard");
    assert!(before.len() == 1 && before[0].matches("Int(1)").count() == 2, "{before:?}");
    go("walk", 600);
    assert!(all("guard").is_empty());
    // Half a second of each is left.
    go("", 25);
    assert_eq!(all("guard"), before);
    go("", 10);
    assert!(all("guard")[0].matches("Int(2)").count() == 2, "{:?}", all("guard"));
    go("die", 60);
    assert!(all("hero").is_empty() && all("guard").len() == 1 && all("home").is_empty());
}

/// Somebody in the middle of what they do one after another, and a door that opens, go on from there.
#[test]
fn a_place_goes_with_what_its_things_are_doing() {
    let json = r#"{ "smolengine": 1, "name": "T", "controls": { "walk": "W" }, "look": { "follow": "hero" },
        "kinds": { "hero": { "body": "none" },
          "guard": { "body": "none", "thinks": [{ "steps": [{ "do": "a", "for": 1 }, { "do": "b", "for": 2 }, { "do": "c", "for": 1 }] }] },
          "door": { "shape": "box 1 2 .2", "body": "moving", "timelines": { "open": { "y": [2, "+4"] } } } },
        "levels": { "l": [ { "kind": "hero", "at": [500, 0, 0] }, { "file": "a.json", "at": [500, 0, 0], "near": 50 } ] } }"#;
    let rules = r#"fn guard_a(g, me) { } fn guard_b(g, me) { } fn guard_c(g, me) { } fn door_start(g, me) { timeline(me, "open"); }
        fn hero_tick(g, me) { me.x = if held("walk") == 1 { 900.0 } else { 500.0 }; }"#;
    let load = |_: &str| Ok(br#"[{ "kind": "guard", "at": [0, 0, 0] }, { "kind": "door", "at": [0, 1, 9] }]"#.to_vec());
    let game = Rc::new(Game::open(json, rules, &load).unwrap_or_else(|e| panic!("{e:?}")));
    let sim = Sim::new(&game, 1, 0).unwrap();
    let go = |key: &str, ticks: u32| {
        let keys = Keys { held: vec![key.to_string()], ..Keys::default() };
        (0..ticks).for_each(|_| sim.step(keys.clone()).unwrap());
    };
    let is = || {
        let w = sim.world();
        let all: Vec<_> = w.things.iter().filter(|t| t.alive && t.at[0] == 500.0 && game.kinds[t.kind].name != "hero").collect();
        (
            all.len(),
            all.iter().map(|t| format!("{:?}", t.fields)).collect::<String>(),
            all.iter().map(|t| t.at[1]).fold(0.0, f32::max),
        )
    };
    go("", 90);
    let (many, doing, high) = is();
    assert!(many == 2 && doing.contains("\"b\"") && (2.5..4.5).contains(&high), "{doing} {high}");
    go("walk", 600);
    assert_eq!(is().0, 0);
    go("", 10);
    let (many, doing, later) = is();
    assert!(many == 2 && doing.contains("\"b\"") && later > high && later < 4.9, "{doing} {high} {later}");
    go("", 110);
    assert!(is().1.contains("\"c\"") && (is().2 - 5.0).abs() < 1e-3, "{:?}", is());
}

/// Hills of this size with strokes, and trees with others.
fn brushed(wide: u32, shaped: &str, grows: &str) -> Result<Game, String> {
    let json = format!(
        r#"{{ "smolengine": 1, "name": "T", "kinds": {{ "land": {{ "shape": "hills {wide} 30 {wide} 4", "body": "fixed", "shaped": {shaped} }},
          "ball": {{ "shape": "sphere .5", "body": "dynamic" }}, "tree": {{ "shape": "cylinder .2 3", "body": "fixed" }} }},
        "levels": {{ "one": [ {{ "kind": "land", "at": [0, 2, 0] }}, {{ "kind": "ball", "at": [0, 300, 0] }},
          {{ "kind": "tree", "scatter": 900, "apart": 3, "in": [-200, -200, 200, 200] {grows} }} ] }} }}"#
    );
    let load = |f: &str| {
        if f == "a.json" { Ok(br#"[{ "through": [[0, 0]], "wide": 60, "by": 25 }]"#.to_vec()) } else { Err("none".into()) }
    };
    Game::open(&json, "", &load).map_err(|e| e.join("\n"))
}

#[test]
fn strokes_shape_hills_of_every_size() {
    for wide in [600, 9000] {
        let at = |shaped: &str, places: &[[f32; 2]]| {
            let game = brushed(wide, shaped, "").unwrap_or_else(|e| panic!("{e}"));
            let land = game.kinds.iter().find_map(|k| k.land.as_ref()).unwrap();
            places.iter().map(|[x, z]| land.at(*x, *z).unwrap()).collect::<Vec<_>>()
        };
        let places = [[0.0, 0.0], [20.0, 0.0], [31.0, 0.0], [100.0, 7.0]];
        let was = at("[]", &places);
        // A file and a list in game.json are the same. Nothing changes outside.
        for shaped in [r#""a.json""#, r#"[{ "through": [[0, 0]], "wide": 60, "by": 25 }]"#] {
            let is = at(shaped, &places);
            assert!((is[0] - was[0] - 25.0).abs() < 0.3 && is[1] > was[1] + 3.0 && is[2..] == was[2..], "{was:?} {is:?}");
        }
        // One after the other: the second one sees what the first one did.
        let level = at(
            r#"[{ "through": [[0, 0]], "wide": 90, "by": -40 }, { "through": [[-20, 0], [100, 0]], "wide": 30, "to": 9.5 }]"#,
            &places,
        );
        assert!(level[..2].iter().chain(&level[3..]).all(|h| (h - 9.5).abs() < 0.3), "{level:?}");
        let bumps = |shaped: &str| {
            let h = at(shaped, &(0..30).map(|i| [i as f32 * 2.0 - 30.0, 0.0]).collect::<Vec<_>>());
            h.windows(3).map(|h| (h[0] + h[2] - 2.0 * h[1]).abs()).sum::<f32>()
        };
        let rough = r#"{ "through": [[0, 0]], "wide": 8, "by": 9 }, { "through": [[15, 0]], "wide": 8, "by": -9 }"#;
        let (before, after) = (
            bumps(&format!("[{rough}]")),
            bumps(&format!(r#"[{rough}, {{ "through": [[-40, 0], [40, 0]], "wide": 60, "smooth": 1 }}]"#)),
        );
        assert!(after < before / 2.0, "{before} {after}");
        // What falls on it lies on it.
        let game = Rc::new(brushed(wide, r#"[{ "through": [[0, 0]], "wide": 200, "to": 120 }]"#, "").unwrap());
        let sim = Sim::new(&game, 1, 0).unwrap();
        (0..600).for_each(|_| sim.step(Keys::default()).unwrap());
        let ball = sim.world().things.iter().find(|t| game.kinds[t.kind].name == "ball").unwrap().at;
        assert!((ball[1] - 122.5).abs() < 0.2, "{ball:?}");
    }
}

#[test]
fn strokes_show_what_grows_there_and_leave_it_where_it_is() {
    let trees = |grows: &str| {
        let game = brushed(600, "[]", grows).unwrap_or_else(|e| panic!("{e}"));
        game.levels[0].1.iter().filter(|p| p.scattered).map(|p| p.at).collect::<Vec<_>>()
    };
    let all = trees("");
    let far = |p: &[f32; 3], x: f32| (p[0] - x).hypot(p[2]);
    let one = trees(r#", "where": [{ "through": [[50, 0]], "wide": 80 }]"#);
    let want = all.iter().filter(|p| far(p, 50.0) < 18.0).count();
    assert!(want > 2 && one.iter().filter(|p| far(p, 50.0) < 18.0).count() == want && one.iter().all(|p| far(p, 50.0) < 42.0));
    // More of it elsewhere changes nothing here, and the first one that takes away leaves the rest.
    let two = trees(r#", "where": [{ "through": [[50, 0]], "wide": 80 }, { "through": [[-100, 0]], "wide": 80, "much": 0.5 }]"#);
    assert!(two.len() > one.len() && one.iter().all(|p| two.contains(p)) && two.iter().all(|p| all.contains(p)));
    let less = trees(r#", "where": [{ "through": [[50, 0]], "wide": 80, "much": 0 }]"#);
    assert!(less.len() > all.len() / 2 && less.iter().all(|p| all.contains(p) && far(p, 50.0) > 18.0));
}

#[test]
fn mistakes_in_strokes_are_reported() {
    let point = r#"{ "through": [[0, 0]], "by": 1 }"#;
    let many = |one: &str, n: usize| format!("[{}]", vec![one; n].join(", "));
    for (shaped, says) in [
        (r#"[{ "through": [[0, 0]] }]"#.to_string(), r#"kinds.land.shaped[0]: needs one of "by": 3"#),
        (r#"[{ "through": [[0, 0]], "by": 1, "to": 2 }]"#.into(), "shaped[0]: needs one of"),
        (r#"[{ "through": [], "by": 1 }]"#.into(), "shaped[0].through: needs 1 to 200 places"),
        (format!(r#"[{{ "through": {}, "by": 1 }}]"#, many("[0, 0]", 201)), "shaped[0].through: needs 1 to 200 places"),
        (r#"[{ "through": [[0, 50000]], "by": 1 }]"#.into(), "shaped[0].through[0]: must be [x, z]"),
        (r#"[{ "through": [[0, 0]], "wide": 1, "by": 1 }]"#.into(), "shaped[0].wide: must be a number from 4 to 1000"),
        (r#"[{ "through": [[0, 0]], "by": 501 }]"#.into(), "shaped[0].by: must be a number from -500 to 500"),
        (r#"[{ "through": [[0, 0]], "much": 1 }]"#.into(), r#"unknown setting "much""#),
        (many(point, 5001), "has 5001 strokes, and the limit is 5000"),
        (many(r#"{ "through": [[-9000, -9000], [9000, 9000]], "by": 1 }"#, 9), "are too much work"),
        (r#""b.json""#.into(), "cannot read b.json"),
        (r#""a.png""#.into(), "must be a .json file"),
    ] {
        let said = brushed(9000, &shaped, "").unwrap_err();
        assert!(said.contains(says), "{says}: {said}");
    }
    let said = brushed(600, "[]", r#", "where": "a.json""#).unwrap_err();
    assert!(said.contains(r#"a.json: [0]: unknown setting "by""#), "{said}");
}

#[test]
fn mistakes_in_places_that_come_and_go_are_found() {
    for (file, near, says) in [
        (r#"[ { "kind": "house", "at": [0, 0, 0] } ]"#, "5", "levels.one[1].near: must be a number from 10 to 2000"),
        (r#"[ { "kind": "house", "at": [0, 0, 0] } ]"#, "\"far\"", "levels.one[1].near: must be a number from 10 to 2000"),
        (
            r#"[ { "kind": "house", "at": [90, 0, 0] } ]"#,
            "50",
            r#"a.json: "near" is 50, but a house in it is 90 away from its "at""#,
        ),
        (r#"[ { "kind": "land", "at": [0, 0, 0] } ]"#, "50", "a.json: hills and their water cannot come and go"),
    ] {
        let things = format!(r#"{{ "file": "a.json", "at": [5, 0, 0], "near": {near} }}"#);
        let said = from_files(&things, &[("a.json", file)]).unwrap_err();
        assert!(said.contains(says), "{file}: {said}");
    }
    let many = vec![r#"{ "file": "a.json", "near": 50 }"#; 1001].join(", ");
    assert!(from_files(&many, &[("a.json", "[]")]).unwrap_err().contains("up to 1000 files with \"near\""));
    let json = r#"{ "smolengine": 1, "name": "T", "kinds": { "a": { "shape": "box 1 1 1" } }, "look": { "follow": "a" },
        "levels": { "l": [{ "file": "a.json", "near": 50 }] } }"#;
    let load = |_: &str| Ok(br#"[{ "kind": "a", "at": [0, 0, 0] }]"#.to_vec());
    assert!(
        Game::open(json, "", &load)
            .unwrap_err()
            .join("\n")
            .contains("the camera follows the a, so it must be in the level itself")
    );
}

#[test]
fn mistakes_in_files_of_a_level_name_the_file() {
    for (file, says) in [
        (r#"[ { "kind": "hause", "at": [0, 0, 0] } ]"#, r#"a.json: [0]: unknown kind "hause", did you mean "house"?"#),
        (
            r#"[ { "kind": "house", "at": [0, 0, 0] }, { "kind": "house", "at": [0], "doors": "two" } ]"#,
            "a.json: [1].doors: it holds a number",
        ),
        (r#"[ { "kind": "house", "at": [900, 0] } ]"#, "a.json: [0].at: must be [x, y, z], or [x, z] where"),
        (r#"[ { "kind": "house", "at": [25000, 0, 0] } ]"#, "a.json: [0].at: is more than 25000 from the middle"),
        (r#"[ { "kind": "tree", "scatter": 5, "in": 3 } ]"#, "a.json: [0].in: must be [x, z, x, z]"),
        (r#"[ { "kind": "tree", "scatter": 5, "at": [0, 0], "at": 1 } ]"#, r#"a.json: 1: "at" is here twice"#),
        (r#"[ { "file": "b.json", "size": 3 } ]"#, r#"a.json: [0]: unknown setting "size""#),
        (r#"[ { "file": "../b.json" } ]"#, "a.json: [0].file: must be a file inside the game's folder"),
        (r#"[ { "file": "b.txt" } ]"#, "a.json: [0].file: must be a .json file"),
        (r#"[ { "file": "c.json" } ]"#, "a.json: [0].file: cannot read c.json: no such file"),
        (r#"[ { "file": "b.json" } ]"#, "b.json: [0]: a.json holds itself: a.json > b.json > a.json"),
        ("[", "a.json: not valid JSON"),
        ("{}", "a.json: must be a list"),
    ] {
        let files = [("a.json", file), ("b.json", r#"[ { "file": "a.json" } ]"#)];
        let said =
            from_files(r#"{ "file": "a.json", "at": [5, 0, 0] }, { "file": "a.json", "at": [6, 0, 0] }"#, &files).unwrap_err();
        assert!(said.lines().filter(|l| l.contains(says)).count() == 1, "{file}: {said}");
    }
}

#[test]
fn a_river_carries_water_and_a_road_goes_over_it() {
    for size in ["600 40 600 7", "20480 90 20480 7"] {
        let json = format!(
            r#"{{ "smolengine": 1, "name": "roads", "kinds": {{
              "land": {{ "shape": "hills {size}", "body": "fixed",
                "roads": [{{ "through": [[-120, 20], [0, 0], [120, 30]], "wide": 6 }}],
                "rivers": [{{ "through": [[10, -140], [0, 0], [-20, 140]], "wide": 12, "deep": 3 }}] }},
              "brook": {{ "shape": "river", "body": "trigger", "liquid": 2 }},
              "crate": {{ "shape": "box 1 1 1", "body": "dynamic" }}, "man": {{ "shape": "capsule .4 1.6", "body": "character" }},
              "tree": {{ "shape": "cylinder .3 4", "body": "fixed" }} }},
            "levels": {{ "one": [ {{ "kind": "land", "at": [0, 5, 0] }}, {{ "kind": "brook", "at": [0, 5, 0] }},
              {{ "kind": "crate", "at": [5, -70] }}, {{ "kind": "man", "at": [-100, 17] }}, {{ "kind": "crate", "at": [60, -60] }},
              {{ "kind": "tree", "scatter": 1500, "in": [-140, -140, 140, 140], "apart": 2 }} ] }},
            "game": {{ "wet": 0.0, "dry": 0.0, "lowest": 99.0 }} }}"#
        );
        let rules = r#"fn man_tick(g, me) {
            // `route` takes the shortest way, which can be through the water, so it is told where the road crosses.
            if me.x < -1 { route(me, 0, height(0, 0), 0, 8); } else { route(me, 100, height(100, 25), 25, 8); }
            let crates = all("crate");
            g.wet = depth(crates[0]); g.dry = depth(crates[1]);
            g.lowest = min(g.lowest, me.y - height(me.x, me.z)); if depth(me) > 0 { lose("wet"); } }"#;
        let game = Rc::new(Game::parse(&json, rules).unwrap_or_else(|e| panic!("{e:#?}")));
        let land = game.kinds.iter().find_map(|k| k.land.as_ref()).unwrap();
        let trees: Vec<_> = game.levels[0].1.iter().filter(|p| p.scattered).map(|p| p.at).collect();
        assert!(trees.len() > 1000 || !size.starts_with('6'), "{}", trees.len());
        assert!(trees.iter().all(|p| land.free(p[0], p[2], 1.0)), "{size}: a tree on the road or in the river");
        let s = Sim::new(&game, 1, 0).unwrap();
        run(&s, "", 2400);
        let w = s.world();
        let value = |name: &str| match w.game[game.fields.iter().position(|f| f.0 == name).unwrap()] {
            Value::Float(n) => n as f32,
            _ => f32::NAN,
        };
        let man = w.things.iter().find(|t| game.kinds[t.kind].name == "man").unwrap().at;
        assert!(man[0] > 95.0 && value("lowest") > 0.6, "{size}: {man:?} {}", value("lowest"));
        assert!(w.over.is_none(), "{size}: it got wet on the road");
        let crates: Vec<_> = w.things.iter().filter(|t| game.kinds[t.kind].name == "crate").map(|t| t.at).collect();
        let top = land.water(crates[0][0], crates[0][2]).expect("still in the river") + 5.0;
        assert!((crates[0][1] - top).abs() < 0.3, "{size}: {crates:?} swims at {top}");
        assert!(value("dry") == 0.0);
    }
}

/// Two pictures give the land its form and say where plants grow, on hills that are stored and on wide ones.
#[test]
fn hills_and_plants_follow_pictures() {
    let load = |path: &str| std::fs::read(format!("tests/drawn/{path}")).map_err(|e| e.to_string());
    let open = |size: u32, land: &str, plant: &str, many: u32| {
        let json = format!(
            r#"{{ "smolengine": 1, "name": "drawn", "kinds": {{
              "land": {{ "shape": "hills {size} 200 {size} 7", "body": "fixed"{land} }},
              "hero": {{ "shape": "capsule .4 1.6", "body": "character" }}, "tree": {{ "shape": "cylinder .6 6", "body": "fixed" }} }},
            "levels": {{ "one": [ {{ "kind": "land", "at": [0, 0, 0] }}, {{ "kind": "hero", "at": [0, 0] }},
              {{ "kind": "tree", "scatter": {many}, "apart": 4{plant} }} ] }} }}"#
        );
        Game::open(&json, "", &load)
    };
    let island = r#", "heights": "assets/island.png""#;
    let woods = r#", "where": "assets/woods.png""#;
    let grey = |path| smolengine::texture::Grey::new(&load(path).unwrap()).unwrap();
    let (high, grows) = (grey("assets/island.png"), grey("assets/woods.png"));
    for (size, many) in [(1200, 2000), (8192, 200_000)] {
        let game = open(size, island, woods, many).unwrap_or_else(|e| panic!("{e:#?}"));
        let side = size as f32;
        let s = Sim::new(&Rc::new(game), 1, 0).unwrap();
        let (w, all) = (s.world(), [side, 200.0, side]);
        for (x, z) in (0..400).map(|i| ((i % 20) as f32 / 20.0 - 0.48, (i / 20) as f32 / 20.0 - 0.48)) {
            let (x, z) = (x * side, z * side);
            let (is, wanted) = (w.height(&s.shared.game, x, z).unwrap(), (high.over(all, x, z) - 0.5) * 200.0);
            assert!((is - wanted).abs() < 1.5, "{size} at {x} {z}: {is}, not {wanted}");
        }
        let trees: Vec<[f32; 3]> = w.things.iter().filter(|t| t.kind == 2).map(|t| t.at).collect();
        assert!(trees.iter().all(|t| grows.over(all, t[0], t[2]) > 0.0));
        // Of wide hills only those around the player are there.
        assert!(if size == 1200 { trees.len() == 2000 } else { (1000..100_000).contains(&trees.len()) }, "{}", trees.len());
    }
    let says = |land: &str, plant: &str| open(1200, land, plant, 100).unwrap_err().join("\n");
    assert!(says(r#", "heights": "assets/none.png""#, "").contains("cannot read assets/none.png"));
    assert!(says(r#", "heights": "game.json""#, "").contains("not a PNG"));
    assert!(says(island, r#", "in": [-599, -599, -590, -590], "where": "assets/woods.png""#).contains("black"));
}
