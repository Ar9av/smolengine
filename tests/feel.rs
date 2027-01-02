//! Effects, soft moves, models, buttons, and the report about how a game feels.

use smolengine::feel::feel;
use smolengine::figure::Motion;
use smolengine::live::Live;
use smolengine::play::Keys;
use smolengine::run::{Play, check_game, play};
use smolengine::sim::{Sim, What};
use smolengine::world::Game;
use std::rc::Rc;

const KINDS: &str = r##""hero": { "shape": "capsule .4 1.6", "body": "character", "fields": { "stood": false } },
    "coin": { "shape": "sphere .3", "body": "trigger" }, "floor": { "shape": "box 40 1 4", "body": "fixed" },
    "lift": { "shape": "box 2 .4 2", "body": "moving", "fields": { "up": false } }"##;

fn json(kinds: &str, things: &str) -> String {
    format!(
        r##"{{ "smolengine": 1, "name": "T", "controls": {{ "right": "D", "jump": "Space" }}, "game": {{ "score": 0, "clock": 0 }},
        "sounds": {{ "ping": "sine 880 .1" }}, "kinds": {{ {KINDS} {kinds} }},
        "hud": [{{ "text": "{{score}}", "bar": "score", "of": 4, "at": "top left" }}, {{ "text": "Hop", "button": "jump", "at": "bottom right" }}],
        "levels": {{ "a": [ {{ "kind": "floor", "at": [0, -0.5, 0] }}, {things} ] }} }}"##
    )
}

fn game(things: &str, rules: &str) -> Rc<Game> {
    Rc::new(Game::parse(&json("", things), rules).unwrap_or_else(|e| panic!("{e:#?}")))
}

fn one(input: &str, ticks: u32) -> Play {
    Play { input: input.into(), ticks: Some(ticks), ..Play::default() }
}

/// Where the first thing of a kind is.
fn at(sim: &Sim, kind: &str) -> [f32; 3] {
    let w = sim.world();
    w.things.iter().find(|t| sim.shared.game.kinds[t.kind].name == kind).unwrap().at
}

const HERO: &str = r#"{ "kind": "hero", "at": [0, 0.8, 0] }"#;

#[test]
fn a_glide_arrives_exactly_and_carries_who_stands_on_it() {
    let g = game(
        r#"{ "kind": "lift", "at": [0, 0.2, 0] }, { "kind": "hero", "at": [0, 1.2, 0] }"#,
        "fn lift_tick(g, me) { if !me.up && glide(me, 2, 3.2, 0, 1) { me.up = true; } }",
    );
    let sim = Sim::new(&g, 1, 0).unwrap();
    let mut before = 0.2;
    for tick in 0..60 {
        sim.step(Keys::default()).unwrap();
        let y = at(&sim, "lift")[1];
        assert!(y >= before - 1e-4 && y - before < 0.08, "tick {tick}: softly from {before} to {y}");
        before = y;
    }
    for _ in 0..30 {
        sim.step(Keys::default()).unwrap();
    }
    let (lift, hero) = (at(&sim, "lift"), at(&sim, "hero"));
    assert!((lift[0] - 2.0).abs() < 1e-3 && (lift[1] - 3.2).abs() < 1e-3, "{lift:?}");
    assert!((hero[1] - 4.2).abs() < 0.05 && (hero[0] - 2.0).abs() < 0.1, "{hero:?}");
}

#[test]
fn a_glide_continues_after_going_back_in_time() {
    let g = game(r#"{ "kind": "lift", "at": [0, 0.2, 0] }"#, "fn lift_tick(g, me) { glide(me, 5, 3, 0, 1); }");
    let sim = Sim::new(&g, 1, 0).unwrap();
    let run = |n: u32| (0..n).for_each(|_| sim.step(Keys::default()).unwrap());
    run(20);
    let saved = sim.snapshot();
    run(25);
    let hash = sim.world().hash();
    sim.restore(&saved);
    run(25);
    assert_eq!(sim.world().hash(), hash);
}

#[test]
fn putting_a_gliding_thing_elsewhere_ends_the_glide() {
    let rules = "fn lift_tick(g, me) { if tick() == 0 { glide(me, 0, 5, 0, 1); } if tick() == 30 { me.x = 9; } }";
    let expect = vec!["abs(lift.x - 9.0) < 0.1".into(), "lift.vx == 0".into()];
    let g = game(r#"{ "kind": "lift", "at": [0, 0.2, 0] }"#, rules);
    let r = play(&g, &Play { expect, ..one("", 40) }).unwrap();
    assert!(r.failures.is_empty(), "{:?}", r.failures);
}

#[test]
fn seek_and_toward_stop_where_they_should() {
    let g = game(
        r#"{ "kind": "hero", "at": [-3, 0.8, 0] }, { "kind": "coin", "at": [2, 0.8, 0] }"#,
        r#"fn hero_tick(g, me) { seek(me, nearest(me, "coin"), 3); g.score = toward(g.score, 2, 0.3); }"#,
    );
    let expect = vec!["abs(hero.x - 2.0) < 0.01".into(), "score == 2".into()];
    let r = play(&g, &Play { expect, ..one("", 150) }).unwrap();
    assert!(r.failures.is_empty(), "{:?}", r.failures);
}

#[test]
fn effects_change_nothing_but_the_picture() {
    let rules = |more: &str| format!("fn hero_tick(g, me) {{ me.vx = held(\"right\") * 4; {more} g.score = random(); }}");
    let with = rules("burst(me); flash(me); squash(me, 0.6); shake(0.3);");
    let hash = |rules: &str| play(&game(HERO, rules), &one("hold right 1s", 90)).unwrap().hash;
    assert_eq!(hash(&rules("")), hash(&with));
    for (bad, says) in [
        ("squash(me, 0);", "squash takes a number from 0.2 to 3, not 0"),
        ("shake(9);", "shake takes a number from 0 to 5, not 9"),
        ("glide(me, 1, 1, 1, 1);", "can glide, not hero"),
        ("glide(me, 1, 1, 1);", "glide(me, x, y, z, 1.5)"),
    ] {
        let said = match Game::parse(&json("", HERO), &rules(bad)) {
            Err(e) => e,
            Ok(g) => play(&Rc::new(g), &one("", 5)).map_or_else(|e| e, |r| r.failures),
        };
        assert!(said.join("\n").contains(says), "{bad}: {said:?}");
    }
}

/// What is heard is worked out from the world each time, so loops end with their thing, and never twice.
#[test]
fn sounds_have_places_and_loops_end_with_their_things() {
    let json = r##"{ "smolengine": 1, "name": "T", "controls": { "gone": "G", "next": "N", "hush": "H", "win": "W" }, "look": { "follow": "ear" },
        "sounds": { "hum": { "sound": "sine 100 .5", "loop": true, "far": 10, "volume": 0.5 }, "music": { "sound": "sine 300 1", "loop": true }, "ping": "sine 880 .1" },
        "kinds": { "ear": { "body": "none" }, "car": { "shape": "box 1 1 1", "body": "moving" } },
        "levels": { "a": [{ "kind": "ear", "at": [0, 0, 0] }, { "kind": "car", "at": [-12, 0, 0] }], "b": [{ "kind": "ear", "at": [0, 0, 0] }] }, "first": "a" }"##;
    let rules = r#"fn ear_start(g, me) { sound("music"); }
        fn ear_tick(g, me) { if pressed("next") { level("b"); } if pressed("win") { win(); } }
        fn car_tick(g, me) { me.vx = 6; sound(me, "hum", 1.0 + tick() / 60.0);
            if pressed("gone") { sound(me, "ping"); remove(me); } if pressed("hush") { hush("music"); } }"#;
    let start = || Live::new(json, rules, None).unwrap();
    let after = |l: &mut Live, seconds: f64| {
        let mut events = Vec::new();
        (0..(seconds * 60.0) as u32).for_each(|_| events.extend(l.advance(1.0 / 60.0)));
        l.heard(&events)
    };
    let tap = |l: &mut Live, key: &str| {
        l.key(key, true);
        let now = after(l, 1.0 / 60.0);
        l.key(key, false);
        now
    };
    let mut l = start();
    let [_, on] = after(&mut l, 0.1);
    assert!(on.len() == 1 && on[0].sides == [1.0; 2], "the car is 11 away, and heard up to 10: {on:?}");
    let [_, left] = after(&mut l, 0.8);
    let [_, near] = after(&mut l, 1.1);
    let of = |all: &[smolengine::audio::Voice]| *all.iter().find(|v| v.sound == 0).unwrap();
    let (far, close) = (of(&left), of(&near));
    assert!(far.sides[0] > far.sides[1] * 3.0 && far.sides[0] < 0.1, "{far:?}");
    assert!(close.sides[0] > 0.45 && close.sides[1] > 0.45 && close.pitch > far.pitch + 0.8, "{close:?}");
    let [_, right] = after(&mut l, 0.8);
    assert!(of(&right).sides[1] > of(&right).sides[0] * 2.0, "{right:?}");
    // Back in time, the same loops are on.
    let then = l.sim.snapshot();
    let [starts, on] = tap(&mut l, "G");
    assert!(starts.len() == 1 && starts[0].sides[1] > starts[0].sides[0], "heard from where it was: {starts:?}");
    assert!(on.len() == 1 && on[0].sound == 1, "{on:?}");
    l.sim.restore(&then);
    assert_eq!(l.heard(&[])[1], right);
    // Music goes on in the next level, also when its rule is called again there.
    let [starts, on] = tap(&mut l, "N");
    assert!(starts.is_empty() && on.len() == 1 && on[0].sound == 1);
    assert_eq!(after(&mut l, 0.5)[1], on);
    l.restart();
    assert!(l.heard(&[])[1].is_empty());
    // After the end only music, and nothing in a pause.
    let mut l = start();
    after(&mut l, 2.0);
    assert!(tap(&mut l, "W")[1].len() == 1 && !l.quiet());
    let mut l = start();
    after(&mut l, 2.0);
    assert!(tap(&mut l, "H")[1].iter().all(|v| v.sound == 0) && !l.quiet());
    l.toggle_pause();
    assert!(l.quiet());

    let game = Rc::new(Game::parse(json, rules).unwrap());
    let r = play(&game, &one("tap hush 30; tap gone 120", 200)).unwrap();
    for says in [
        "loop \"hum\" of car at tick 0, 0% to 45% loud, left to middle, 1 to 2.9 times as high",
        "loop \"music\" at tick 0",
        "hush \"music\" at tick 30",
        "sound \"ping\" of car at tick 120, 100% loud",
    ] {
        assert!(r.story.iter().any(|s| s.starts_with(says)), "{says}: {:#?}", r.story);
    }
    // Only to be heard.
    let silent = Rc::new(
        Game::parse(json, &rules.replace(r#"sound(me, "hum", 1.0 + tick() / 60.0);"#, "").replace(r#"sound("music");"#, ""))
            .unwrap(),
    );
    assert_eq!(play(&silent, &one("tap hush 30; tap gone 120", 200)).unwrap().hash, r.hash);
}

/// Three shots and back: the camera never jumps, except where a shot takes no time, and the world does not notice.
#[test]
fn shots_glide_from_one_to_the_next_and_back_to_the_player() {
    let json = r#"{ "smolengine": 1, "name": "T", "look": { "follow": "hero", "view": "behind" }, "kinds": { "hero": { "body": "none" } },
        "levels": { "a": [{ "kind": "hero", "at": [0, 1, 0] }] } }"#;
    let rules = "fn hero_tick(g, me) { me.x += 0.05; let t = tick();
        if t >= 10 && t < 60 { shot(0, 3, 8, 0, 1, 0, 0.5); } if t == 60 { shot(0, 3, -8, 0, 1, 0, 1); }
        if t == 90 { shot(20, 30, 0, 20, 0, 0, 1); } if t == 200 { shot(5, 5, 5, 0, 0, 0, 0); shot(5, 5, 9, 0, 0, 0, 1); }
        if t >= 300 { shot(); } }";
    let run = |rules: &str| {
        let sim = Sim::new(&Rc::new(Game::parse(json, rules).unwrap()), 1, 0).unwrap();
        let mut seen = Vec::new();
        for _ in 0..400 {
            sim.step(Keys::default()).unwrap();
            seen.push(smolengine::picture::camera(&sim.shared.game, &sim.world(), 0, None));
        }
        let hash = sim.world().hash();
        (seen, hash)
    };
    let (usual, before) = run("fn hero_tick(g, me) { me.x += 0.05; }");
    let (seen, after) = run(rules);
    assert_eq!(before, after);
    let apart = |a: usize, b: usize| (seen[a].0 - seen[b].0).length();
    let near = |tick: usize, at: [f32; 3]| (0..3).all(|i| (seen[tick].0.to_array()[i] - at[i]).abs() < 0.01);
    assert!(seen[..10] == usual[..10] && seen[370..] == usual[370..]);
    assert!(near(50, [0.0, 3.0, 8.0]), "said on every tick, it still arrives: {:?}", seen[50]);
    assert!(near(180, [20.0, 30.0, 0.0]) && near(290, [5.0, 5.0, 9.0]), "{:?}", seen[180]);
    for t in 1..400 {
        let (eye, target) = seen[t];
        assert!(eye.is_finite() && (eye - target).length() > 5.0, "{t}: {eye} {target}");
        // Half a turn in 30 ticks is 9 degrees in the fastest one.
        let turned = (target - eye).normalize().dot((seen[t - 1].1 - seen[t - 1].0).normalize());
        let calm = apart(t - 1, t) < 1.5 && (target - seen[t - 1].1).length() < 1.5 && turned > 9.5f32.to_radians().cos();
        assert!(calm || t == 200, "{t}: {:?} to {eye} {target}", seen[t - 1]);
    }
    assert!(apart(199, 200) > 10.0 && near(200, [5.0, 5.0, 5.0]), "{:?}", seen[200]);
}

#[test]
fn the_report_finds_late_keys_and_silent_moments() {
    let things = format!(r#"{HERO}, {{ "kind": "coin", "at": [2, 0.8, 0] }}"#);
    let felt = |coin: &str, hero: &str| {
        let rules = format!(
            "fn coin_touch(g, me, other) {{ if other.kind == \"hero\" {{ g.score += 1; {coin} remove(me); }} }}
            fn hero_tick(g, me) {{ {hero} }}"
        );
        feel(&game(&things, &rules), &one("hold right 60; wait 20; tap jump; wait 60", 150), 150).unwrap().join("\n")
    };
    let hero = r#"me.vx = held("right") * 4; if jump(me, "jump", 1.6) { sound("ping"); } g.clock += 1;"#;
    let good = felt(r#"sound("ping"); burst(me);"#, hero);
    assert!(good.contains("feel: right is seen or heard 1 tick after"), "{good}");
    assert!(good.contains("feel: score changed: burst of coin, sound \"ping\""), "{good}");
    assert!(good.contains("feel: hero jumped: sound \"ping\""), "{good}");
    assert!(!good.contains("clock"), "a clock needs no sound: {good}");
    let bad = felt("", r#"if held("right") == 1 && tick() > 20 { me.vx = 4; } else { me.vx = 0; }"#);
    assert!(bad.contains("right is seen or heard 22 ticks after it is pressed, which feels late"), "{bad}");
    assert!(bad.contains("feel: jump pressed at tick 80 changed nothing"), "{bad}");
    assert!(bad.contains("feel: score changed in silence, 1 of 1 times"), "{bad}");
    assert!(bad.contains("feel: coin removed in silence, 1 of 1 times"), "{bad}");
    // At even times, but still not a clock. And a mistake after the end of the play is not its mistake.
    let rules = "fn hero_tick(g, me) { if tick() % 20 == 19 { g.score += 1; } if tick() == 85 { let a = [1]; g.score = a[7]; } }";
    let even = feel(&game(&things, rules), &one("tap jump 80", 82), 82).unwrap().join("\n");
    assert!(even.contains("feel: score changed in silence, 4 of 4 times"), "{even}");
}

#[test]
fn a_button_on_the_screen_is_the_control() {
    let mut l = Live::new(&json("", HERO), "fn hero_tick(g, me) { jump(me, \"jump\", 1.6); }", None).unwrap();
    l.advance(0.1);
    l.click(1, l.game.controls.iter().position(|c| c.0 == "jump"));
    l.click(2, None);
    l.click(1, None);
    l.advance(0.1);
    assert!(l.sim.world().things.iter().any(|t| t.vel[1] > 1.0), "a click shorter than a tick still counts");
    let wrong = json("", HERO).replace("\"button\": \"jump\"", "\"button\": \"jmup\"");
    let both = json("", HERO).replace("\"bar\": \"score\"", "\"button\": \"jump\", \"bar\": \"score\"");
    assert!(Game::parse(&both, "").unwrap_err().join("\n").contains("a bar and a button at once"));
    let said = Game::parse(&wrong.replace("\"bar\": \"score\"", "\"bar\": \"scoer\""), "").unwrap_err().join("\n");
    assert!(said.contains("did you mean \"jump\"") && said.contains("did you mean \"score\""), "{said}");
}

/// A `.glb` with one green box from (0, 0, 0) to the size, moved by its node.
fn glb(size: [f32; 3], more: &str) -> Vec<u8> {
    let corner = |i: usize| (0..3).flat_map(move |n| (if i >> n & 1 == 1 { size[n] } else { 0.0f32 }).to_le_bytes());
    let corners: Vec<u8> = (0..8).flat_map(corner).collect();
    let sides: [u16; 36] =
        [0, 2, 1, 1, 2, 3, 4, 5, 6, 5, 7, 6, 0, 1, 4, 1, 5, 4, 2, 6, 3, 3, 6, 7, 0, 4, 2, 2, 4, 6, 1, 3, 5, 3, 7, 5];
    let data = [corners, sides.iter().flat_map(|i| i.to_le_bytes()).collect()].concat();
    let mut text = format!(
        r#"{{ "asset": {{ "version": "2.0" }}, "scene": 0, "scenes": [{{ "nodes": [0] }}],
        "nodes": [{{ "mesh": 0, "translation": [50, 9, 0] }}],
        "meshes": [{{ "primitives": [{{ "attributes": {{ "POSITION": 0 }}, "indices": 1, "material": 0 }}] }}],
        "materials": [{{ "pbrMetallicRoughness": {{ "baseColorFactor": [0, 1, 0, 1] }} }}],
        "buffers": [{{ "byteLength": 168 }}],
        "bufferViews": [{{ "buffer": 0, "byteLength": 96 }}, {{ "buffer": 0, "byteOffset": 96, "byteLength": 72 }}],
        "accessors": [{{ "bufferView": 0, "componentType": 5126, "count": 8, "type": "VEC3" }},
            {{ "bufferView": 1, "componentType": 5123, "count": 36, "type": "SCALAR" }}] {more} }}"#
    );
    while !text.len().is_multiple_of(4) {
        text.push(' ');
    }
    let word = |n: usize| (n as u32).to_le_bytes();
    let all = 28 + text.len() + data.len();
    [b"glTF", &word(2)[..], &word(all), &word(text.len()), b"JSON", text.as_bytes(), &word(data.len()), b"BIN\0", &data].concat()
}

fn with_model(bytes: &[u8], model: &str) -> Result<Game, Vec<String>> {
    let kinds = format!(r#", "ship": {{ "shape": "box 2 2 2", "model": "{model}", "body": "fixed" }}"#);
    Game::open(&json(&kinds, r#"{ "kind": "ship", "at": [0, 1, 0] }"#), "", &|path| {
        if path == "assets/ship.glb" { Ok(bytes.to_vec()) } else { Err("no such file".into()) }
    })
}

#[test]
fn a_model_fills_its_shape_and_changes_nothing_else() {
    let g = Rc::new(with_model(&glb([4.0, 4.0, 4.0], ""), "assets/ship.glb").unwrap());
    let mesh = g.kinds.iter().find(|k| k.name == "ship").unwrap().mesh();
    assert_eq!((mesh.indices.len(), mesh.vertices[0].color), (36, [0.0, 1.0, 0.0, 1.0]));
    for v in &mesh.vertices {
        assert!(v.at.iter().all(|a| (a.abs() - 1.0).abs() < 1e-5), "the corners of the shape: {:?}", v.at);
        assert!(v.at.iter().zip(v.normal).map(|(a, n)| a * n).sum::<f32>() > 0.9, "sides look outward");
    }
    let mut plain = (*g).clone();
    plain.kinds.iter_mut().for_each(|k| k.model = None);
    let one = one("", 30);
    assert_eq!(play(&g, &one).unwrap().hash, play(&Rc::new(plain), &one).unwrap().hash);
    assert!(!check_game(&g, &[]).unwrap().contains("smaller than its shape"));
    let flat = Rc::new(with_model(&glb([4.0, 1.0, 4.0], ""), "assets/ship.glb").unwrap());
    let said = check_game(&flat, &[]).unwrap();
    assert!(said.contains("\"box 2 0.5 2\" fits it"), "{said}");
}

/// A `.glb` with a box 1 wide and 2 high. Its upper half hangs on a bone in the middle, which bends to the side by 90 degrees in
/// one second, and for `Wave` the other way. A cube stands on the middle bone without a skin.
fn bending(how: &str) -> Vec<u8> {
    let bytes = |all: &[f32]| all.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
    let corner = |i: usize| [(i & 1) as f32, (i >> 1 & 1) as f32 * 2.0, (i >> 2) as f32];
    let corners: Vec<f32> = (0..8).flat_map(corner).collect();
    let sides: [u16; 36] =
        [0, 2, 1, 1, 2, 3, 4, 5, 6, 5, 7, 6, 0, 1, 4, 1, 5, 4, 2, 6, 3, 3, 6, 7, 0, 4, 2, 2, 4, 6, 1, 3, 5, 3, 7, 5];
    let joints: Vec<u8> = (0..8).flat_map(|i| [(i >> 1 & 1) as u8, 0, 0, 0]).collect();
    let moved = |y: f32| [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, y, 0.0, 1.0];
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let turned = |z: f32| bytes(&[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, z, half]);
    let data: [(Vec<u8>, usize, usize, &str); 8] = [
        (bytes(&corners), 5126, 8, "VEC3"),
        (sides.iter().flat_map(|i| i.to_le_bytes()).collect(), 5123, 36, "SCALAR"),
        (joints, 5121, 8, "VEC4"),
        (bytes(&[1.0, 0.0, 0.0, 0.0].repeat(8)), 5126, 8, "VEC4"),
        (bytes(&[moved(0.0), moved(-1.0)].concat()), 5126, 2, "MAT4"),
        (bytes(&[0.0, 1.0]), 5126, 2, "SCALAR"),
        (turned(half), 5126, 2, "VEC4"),
        (turned(-half), 5126, 2, "VEC4"),
    ];
    let (mut views, mut lists, mut all) = (Vec::new(), Vec::new(), Vec::new());
    for (i, (part, kind, count, shape)) in data.iter().enumerate() {
        views.push(format!(r#"{{ "buffer": 0, "byteOffset": {}, "byteLength": {} }}"#, all.len(), part.len()));
        lists.push(format!(r#"{{ "bufferView": {i}, "componentType": {kind}, "count": {count}, "type": "{shape}" }}"#));
        all.extend(part);
    }
    let clip = |name: &str, out: usize| {
        format!(
            r#"{{ "name": "{name}", "channels": [{{ "sampler": 0, "target": {{ "node": 2, "path": "rotation" }} }}],
            "samplers": [{{ "input": 5, "output": {out}, "interpolation": "{how}" }}] }}"#
        )
    };
    let mut text = format!(
        r#"{{ "scenes": [{{ "nodes": [0, 1] }}], "nodes": [{{ "mesh": 0, "skin": 0, "translation": [50, 9, 0] }},
            {{ "children": [2] }}, {{ "translation": [0, 1, 0], "children": [3] }}, {{ "mesh": 1, "scale": [0.5, 0.25, 0.5] }}],
        "meshes": [{{ "primitives": [{{ "attributes": {{ "POSITION": 0, "JOINTS_0": 2, "WEIGHTS_0": 3 }}, "indices": 1 }}] }},
            {{ "primitives": [{{ "attributes": {{ "POSITION": 0 }}, "indices": 1 }}] }}],
        "skins": [{{ "joints": [1, 2], "inverseBindMatrices": 4 }}], "animations": [{}, {}],
        "buffers": [{{ "byteLength": {} }}], "bufferViews": [{}], "accessors": [{}] }}"#,
        clip("Idle", 6),
        clip("Wave", 7),
        all.len(),
        views.join(","),
        lists.join(",")
    );
    while !text.len().is_multiple_of(4) {
        text.push(' ');
    }
    let word = |n: usize| (n as u32).to_le_bytes();
    let long = 28 + text.len() + all.len();
    [b"glTF", &word(2)[..], &word(long), &word(text.len()), b"JSON", text.as_bytes(), &word(all.len()), b"BIN\0", &all].concat()
}

fn with_moves(bytes: &[u8], moves: &str) -> Result<Game, Vec<String>> {
    let kinds = format!(r#", "ship": {{ "shape": "box 2 2 2", "model": "a.glb", "body": "fixed", "moves": {{ {moves} }} }}"#);
    Game::open(&json(&kinds, r#"{ "kind": "ship", "at": [0, 1, 0] }"#), "", &|_| Ok(bytes.to_vec()))
}

/// Where each corner is after so many ticks.
fn stands(g: &Game, ticks: u32, act: bool) -> Vec<[f32; 3]> {
    let kind = g.kinds.iter().find(|k| k.name == "ship").unwrap();
    let (figure, mut m, mut rows) = (kind.figure.as_ref().unwrap(), Motion::new(0, 0.0, kind.figure.as_ref()), Vec::new());
    if act {
        m.act(figure, figure.moves.len() - 1, true);
    }
    (1..=ticks).for_each(|_| m.step(figure, 0.0, [0.0; 2], None));
    figure.pose(&m, 0, None, &mut rows);
    let row = |v: [f32; 3], r: &[f32]| v[0] * r[0] + v[1] * r[1] + v[2] * r[2] + r[3];
    let part = |v, hold: &[u8; 8], n: usize, side: usize| {
        row(v, &rows[hold[n] as usize * 12 + side * 4..][..4]) * f32::from(hold[n + 4]) / 255.0
    };
    let corner = |v, hold: &[u8; 8]| [0, 1, 2].map(|side| (0..4).map(|n| part(v, hold, n, side)).sum());
    kind.mesh().vertices.iter().zip(figure.holds.iter()).map(|(v, hold)| corner(v.at, hold)).collect()
}

#[test]
fn models_bend_as_their_file_says() {
    let near = |now: &[[f32; 3]], x: f32, y: f32| {
        now.iter().any(|v| (v[0] - x).abs() < 0.01 && (v[1] - y).abs() < 0.01 && (v[2].abs() - 0.5).abs() < 0.01)
    };
    let g = with_moves(&bending("LINEAR"), r#""wave": "Wave""#).unwrap();
    // At first as high as its shape, and in its middle. The node of something with a skin does not count.
    let first = stands(&g, 0, false);
    assert!(near(&first, -0.5, -1.0) && near(&first, 0.5, 1.0) && near(&first, 0.0, 0.5), "{first:?}");
    // After half a second by 45 degrees around the middle of its left side, which is at (-0.5, 0).
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let now = stands(&g, 30, false);
    assert!(near(&now, -0.5, -1.0) && near(&now, -0.5 - half, half) && near(&now, -0.5, 2.0 * half), "{now:?}");
    // The cube went along, and `wave` stays at its end.
    assert!(near(&now, -0.5 - half * 0.5, half * 0.5), "{now:?}");
    assert!(near(&stands(&g, 200, true), 0.5, 0.0) && near(&stands(&g, 200, true), 0.5, -1.0));
    let steps = with_moves(&bending("STEP"), "").unwrap();
    assert_eq!(stands(&steps, 30, false), stands(&steps, 0, false));
    // Without what the game does not use, it is the same.
    let light = smolengine::squeeze::lighter(&bending("LINEAR"), &["Idle"].into()).unwrap();
    // The corners may come in another order, and a little off.
    let close = |a: &[f32; 3], b: &[f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.002);
    let same = |a: &[[f32; 3]], b: &[[f32; 3]]| a.len() == b.len() && a.iter().all(|v| b.iter().any(|w| close(v, w)));
    assert!(same(
        &stands(&with_moves(&light, "").unwrap(), 30, false),
        &stands(&with_moves(&bending("LINEAR"), "").unwrap(), 30, false)
    ));
    // A movement without a name is used as well.
    let mut nameless = bending("LINEAR");
    let at = nameless.windows(6).position(|w| w == b"\"name\"").unwrap();
    nameless[at + 1] = b'N';
    let light_too = smolengine::squeeze::lighter(&nameless, &[""].into()).unwrap();
    assert!(same(&stands(&with_moves(&light_too, r#""idle": "0""#).unwrap(), 30, false), &stands(&g, 30, false)));
    assert!(with_moves(&light, r#""wave": "Wave""#).unwrap_err()[0].contains("nothing that is drawn moves in it"));
    let wrong = with_moves(&bending("LINEAR"), r#""wave": "Wove""#).unwrap_err().join("\n");
    assert!(wrong.contains("did you mean \"Wave\""), "{wrong}");
    // Small files that would take long.
    let refused = |from: &str, to: &str, says: &str| {
        let good = bending("LINEAR");
        let end = 20 + u32::from_le_bytes(good[12..16].try_into().unwrap()) as usize;
        let text = String::from_utf8(good[20..end].to_vec()).unwrap();
        assert!(text.contains(from));
        let text = text.replace(from, to);
        let long = (text.len() as u32).to_le_bytes();
        let said = with_moves(&[&good[..12], &long, b"JSON", text.as_bytes(), &good[end..]].concat(), "").unwrap_err();
        assert!(said[0].contains(says), "{said:?}");
    };
    refused(r#""animations": ["#, &format!(r#""animations": [{}"#, "{},".repeat(1000)), "more than 1000 movements");
    let matrices = r#""count": 2, "type": "MAT4""#;
    refused(matrices, &matrices.replace('2', "256"), "more than 255 bones");
    // Broken files may look odd or be refused, but nothing may break.
    let good = bending("LINEAR");
    for n in 0..good.len() {
        assert!(with_moves(&good[..n], r#""wave": "Wave""#).is_err(), "cut at {n}");
        let mut odd = good.clone();
        odd[n] ^= 0x55;
        let _ = with_moves(&odd, r#""wave": "Wave""#).map(|g| stands(&g, 30, true));
        let _ = smolengine::squeeze::lighter(&odd, &["Idle"].into());
    }
}

#[test]
fn a_short_press_does_not_make_a_figure_twitch() {
    let g = with_moves(&bending("LINEAR"), r#""walk": "Wave""#).unwrap();
    let kind = g.kinds.iter().find(|k| k.name == "ship").unwrap();
    let (figure, mut m, mut last) = (kind.figure.as_ref().unwrap(), Motion::new(0, 0.0, kind.figure.as_ref()), Vec::new());
    for tick in 1..60 {
        // Walks for 6 ticks, stands for 3, walks again for 2.
        m.step(figure, 0.0, [0.0, if (31..37).contains(&tick) || (40..42).contains(&tick) { 1.0 } else { 0.0 }], None);
        let mut now = Vec::new();
        figure.pose(&m, 0, None, &mut now);
        let far = now.iter().zip(&last).map(|(a, b): (&f32, &f32)| (a - b).abs()).fold(0.0, f32::max);
        assert!(far < 0.25, "tick {tick}: {far}");
        last = now;
    }
}

#[test]
fn a_figure_walks_only_as_far_as_it_gets() {
    let text = json("", r#"{ "kind": "hero", "at": [0, 0.8, 0] }, { "kind": "lift", "at": [2, 0.5, 0] }"#)
        .replace("\"body\": \"character\"", "\"body\": \"character\", \"model\": \"a.glb\"");
    let rules = "fn hero_tick(g, me) { me.vx = 2.0; }";
    let game = Rc::new(Game::open(&text, rules, &|_| Ok(bending("LINEAR"))).unwrap());
    let sim = Sim::new(&game, 1, 0).unwrap();
    let speed = |ticks: u32| {
        (0..ticks).for_each(|_| sim.step(Keys::default()).unwrap());
        sim.world().things.iter().map(|t| t.motion.went[0].hypot(t.motion.went[1])).fold(0.0, f32::max)
    };
    assert!((speed(10) - 2.0).abs() < 0.01);
    assert!(speed(60) < 0.01, "a wall is in the way");
}

#[test]
fn acting_changes_nothing_but_the_picture() {
    let rules = |act: &str| format!("fn hero_tick(g, me) {{ me.vx = held(\"right\") * 4; {act} }}");
    let game = |act: &str| {
        let text = json("", HERO).replace("\"body\": \"character\"", "\"body\": \"character\", \"model\": \"a.glb\"");
        let text = text.replace("\"model\": \"a.glb\"", "\"model\": \"a.glb\", \"moves\": { \"wave\": \"Wave\" }");
        Game::open(&text, &rules(act), &|_| Ok(bending("LINEAR")))
    };
    let run = |act: &str| play(&Rc::new(game(act).unwrap()), &one("hold right 1s", 90)).unwrap();
    let with = run("if tick() == 20 { act(me, \"wave\"); } if tick() == 50 { act(me, \"wave\", true); }");
    assert_eq!(run("").hash, with.hash);
    assert!(with.story.join("\n").contains("wave of hero at tick 20, 50"), "{:?}", with.story);
    let said = check_game(&Rc::new(game("if tick() == 999 { act(me, \"wove\"); }").unwrap()), &[]).unwrap_err().join("\n");
    assert!(said.contains("unknown movement \"wove\"") && said.contains("wave"), "{said}");
    let plain = Rc::new(Game::parse(&json("", HERO), &rules("act(me, \"wave\");")).unwrap());
    assert!(play(&plain, &one("", 5)).is_err(), "no model moves here");
}

/// A PNG with one pixel.
fn pixel(color: [u8; 3]) -> Vec<u8> {
    let part = |name: &[u8], data: &[u8]| [&(data.len() as u32).to_be_bytes(), name, data, &[0; 4]].concat();
    let data = miniz_oxide::deflate::compress_to_vec_zlib(&[&[0], &color[..]].concat(), 6);
    let head = part(b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0]);
    [b"\x89PNG\r\n\x1a\n".to_vec(), head, part(b"IDAT", &data), part(b"IEND", &[])].concat()
}

#[test]
fn textures_come_from_files_and_models() {
    let open = |kinds: &str| {
        Game::open(&json(kinds, r#"{ "kind": "a", "at": [0, 1, 0] }"#), "", &|path| match path {
            "red.png" => Ok(pixel([255, 0, 0])),
            "old.jpg" => Ok(vec![0xff, 0xd8, 0xff]),
            "disc.jpg" => Ok(include_bytes!("pictures/usual.jpg").to_vec()),
            _ => Err("no such file".into()),
        })
    };
    let g = open(
        r#", "a": { "shape": "box 1 1 1", "texture": "red.png", "body": "fixed" },
        "b": { "shape": "box 1 1 1", "body": "fixed", "parts": [
            { "shape": "box 1 1 1", "texture": { "color": "red.png", "rough": "red.png", "size": 2 } },
            { "shape": "box 1 1 1", "texture": "red.png" }, { "shape": "box 1 1 1" }] }"#,
    )
    .unwrap();
    let skins = |name: &str| {
        let mesh = g.kinds.iter().find(|k| k.name == name).unwrap().mesh().into_owned();
        mesh.vertices.chunks(24).map(|v| v[0].skin[1..3].to_vec()).collect::<Vec<_>>()
    };
    assert_eq!((g.textures.len(), skins("a")), (2, vec![vec![100.0, 0.7]]), "the same look is kept once");
    assert_eq!(skins("b"), [[101.0, 1.0], [100.0, 0.7], [0.0, 0.7]]);
    let says = |texture: &str, what: &str| {
        let said = open(&format!(r#", "a": {{ "shape": "box 1 1 1", "body": "fixed", {texture} }}"#)).unwrap_err().join("\n");
        assert!(said.contains(what), "{said}");
    };
    says(r#""texture": "old.jpg""#, "old.jpg: it is cut off or broken");
    says(r#""texture": "blue.png""#, "cannot read blue.png");
    says(r#""texture": "../red.png""#, "inside the game's folder");
    says(r#""texture": { "size": 1 }"#, "needs a file");
    says(r#""texture": { "colour": "red.png" }"#, "unknown setting");
    says(r#""texture": "red.png", "pattern": "grass""#, "only one can be drawn");

    // A model with its own picture. Two bytes for each corner say where in the picture it is.
    let with = |picture: &[u8]| {
        let plain = glb([1.0; 3], "");
        let long = u32::from_le_bytes(plain[12..16].try_into().unwrap()) as usize;
        let text = String::from_utf8(plain[20..20 + long].to_vec()).unwrap();
        let mut text = text
            .replace(r#""POSITION": 0"#, r#""POSITION": 0, "TEXCOORD_0": 2"#)
            .replace(r#""baseColorFactor""#, r#""baseColorTexture": { "index": 0 }, "roughnessFactor": 0.5, "baseColorFactor""#)
            .replace(r#""byteOffset": 96, "byteLength": 72 }"#, &format!(r#""byteOffset": 96, "byteLength": 72 }}, {{ "buffer": 0, "byteOffset": 168, "byteLength": {} }}"#, picture.len()))
            .replace(r#""count": 36, "type": "SCALAR" }"#, r#""count": 36, "type": "SCALAR" }, { "bufferView": 0, "componentType": 5121, "normalized": true, "count": 8, "type": "VEC2" }"#)
            .replace(r#""scene": 0"#, r#""scene": 0, "textures": [{ "source": 0 }], "images": [{ "bufferView": 2 }]"#);
        while !text.len().is_multiple_of(4) {
            text.push(' ');
        }
        [&plain[..12], &(text.len() as u32).to_le_bytes(), b"JSON", text.as_bytes(), &plain[20 + long..], picture].concat()
    };
    let g = open(r#", "a": { "shape": "box 1 1 1", "texture": "disc.jpg", "body": "fixed" }"#).unwrap();
    assert_eq!(g.textures.len(), 1);
    with_model(&with(include_bytes!("pictures/usual.jpg")), "assets/ship.glb").unwrap();
    let g = with_model(&with(&pixel([9, 8, 7])), "assets/ship.glb").unwrap();
    let ship = g.kinds.iter().find(|k| k.name == "ship").unwrap().mesh();
    assert_eq!((g.textures.len(), g.textures[0].size, ship.vertices[0].skin), (1, 0.0, [-1.0, 100.0, 0.5, 1.0]));
    let said = with_model(&with(&[0xff, 0xd8, 0xff]), "assets/ship.glb").unwrap_err().join("\n");
    assert!(said.contains("a picture in it: it is cut off"), "{said}");
}

#[test]
fn wrong_models_are_refused_by_name() {
    let good = glb([1.0; 3], "");
    let says = |bytes: &[u8], path: &str, what: &str| {
        let said = with_model(bytes, path).unwrap_err().join("\n");
        assert!(said.contains(what), "{said}");
    };
    says(&good, "../ship.glb", "inside the game's folder");
    says(&good, "/etc/passwd", "inside the game's folder");
    says(&good, "assets/shop.glb", "cannot read assets/shop.glb: no such file");
    says(b"solid", "assets/ship.glb", "not a .glb file");
    says(&glb([0.0; 3], ""), "assets/ship.glb", "no size");
    let packed = glb([1.0; 3], r#", "extensionsRequired": ["KHR_draco_mesh_compression"]"#);
    says(&packed, "assets/ship.glb", "KHR_draco_mesh_compression");
    // Small files that would unfold into millions of triangles.
    let text = |from: &str, to: &str| {
        let g = String::from_utf8_lossy(&glb([0.0; 3], "")).into_owned();
        assert!(g.contains(from));
        let json = g[g.find('{').unwrap()..=g.rfind('}').unwrap()].replace(from, to);
        let long = (json.len() as u32).to_le_bytes();
        [b"glTF", &2u32.to_le_bytes()[..], &[0; 4], &long, b"JSON", json.as_bytes(), &[0; 8], &good[good.len() - 168..]].concat()
    };
    let node = r#"{ "mesh": 0, "translation": [50, 9, 0] }"#;
    let itself = format!(r#"{{ "children": [{}] }}"#, vec!["0"; 200].join(","));
    says(&text(node, &itself), "assets/ship.glb", "more than 10000 parts");
    let part = r#"{ "attributes": { "POSITION": 0 }, "indices": 1, "material": 0 }"#;
    assert!(with_model(&text(part, &vec![part; 5000].join(",")), "assets/ship.glb").is_ok());
    says(&text(part, &vec![part; 10_000].join(",")), "assets/ship.glb", "more than 10000 parts");
    // Cut anywhere, or with any byte changed, it may be refused or look odd, but nothing may break.
    for n in 0..good.len() {
        assert!(with_model(&good[..n], "assets/ship.glb").is_err(), "cut at {n}");
        let mut odd = good.clone();
        odd[n] ^= 0x55;
        let _ = with_model(&odd, "assets/ship.glb");
    }
}

#[test]
fn a_rule_shakes_the_gamepad_and_two_controls_with_one_key_are_told() {
    let sim = |rule: &str| Sim::new(&game(HERO, &format!("fn hero_tick(g, me) {{ {rule} }}")), 1, 0).unwrap();
    let s = sim("rumble(0.5, 0.2); rumble(1, 1, 2);");
    s.step(Keys::default()).unwrap();
    let shakes: Vec<_> = s
        .shared
        .events
        .borrow()
        .iter()
        .filter_map(|e| if let What::Rumble(how, who) = e.what { Some((how, who)) } else { None })
        .collect();
    assert_eq!(shakes, [([0.5, 0.2], 0), ([1.0, 1.0], 1)]);
    for bad in ["rumble(2, 1);", "rumble(1, 60);", "rumble(1, 1, 3);"] {
        assert!(sim(bad).step(Keys::default()).is_err(), "{bad}");
    }
    let notes = |json: &str| Game::parse(json, "").unwrap().notes.join("\n");
    let twice =
        json("", HERO).replace(r#""controls": {"#, r#""controls": { "roll": ["R", "PadA"], "hit": ["F", "PadA"], "kick": "F","#);
    let said = notes(&twice);
    assert!(said.contains("have the same key F") && said.contains("same key PadA: a gamepad then uses another"), "{said}");
    assert_eq!(notes(&json("", HERO)), "");
}
