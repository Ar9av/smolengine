//! Rules from somebody else that try to get past the limits.
use smolengine::picture::{Extra, Picture, Shapes};
use smolengine::play::Keys;
use smolengine::sim::Sim;
use smolengine::world::Game;
use std::rc::Rc;

fn first_tick(rule: &str) -> Result<(), String> {
    let json = r#"{ "smolengine": 1, "name": "T", "kinds": { "a": { "body": "none" } }, "levels": { "l": [{ "kind": "a", "at": [0, 0, 0] }] } }"#;
    let game = Rc::new(Game::parse(json, &format!("fn f(x) {{ x }}\nfn a_tick(g, me) {{ {rule} }}")).map_err(|e| e.join("\n"))?);
    Sim::new(&game, 1, 0).map_err(|e| e.join("\n"))?.step(Keys::default())
}

#[test]
fn the_strongest_pushes_and_joints_do_not_stop_the_physics() {
    let json = r#"{ "smolengine": 1, "name": "T", "kinds": { "a": { "shape": "sphere .01", "body": "dynamic", "mass": 0.001, "gravity": -10 },
        "b": { "shape": "box 500 500 500", "body": "trigger", "liquid": 100, "flow": [30, -30, 30] }, "h": { "shape": "box 1 1 1", "body": "character", "gravity": 10 } },
        "gravity": 1000, "levels": { "l": [{ "kind": "a", "at": [0, 0, 0] }, { "kind": "a", "at": [1, 0, 0] }, { "kind": "h", "at": [3, 0, 0] }, { "kind": "b", "at": [0, 0, 0] }] } }"#;
    let rules = r#"fn a_start(g, me) { let o = nearest(me, "a"); join(me, o, "hinge x break 1000000"); join(me, o, "ball 1"); motor(me, 1000, "to"); }
        fn a_tick(g, me) { for i in 0..1000 { push(me, 1000000, 1000000, -1000000); } } fn a_break(g, me, other) { join(me, other, "rope 1000 break 0.001"); }"#;
    let sim = Sim::new(&Rc::new(Game::parse(json, rules).unwrap()), 1, 0).unwrap();
    for _ in 0..200 {
        sim.step(Keys::default()).unwrap();
    }
    assert!(sim.world().things.iter().all(|t| t.at.iter().chain(&t.vel).all(|n| n.is_finite())), "{:?}", sim.world().things);
}

#[test]
fn messages_cannot_grow_without_end() {
    let two = |rule: &str| {
        let json = r#"{ "smolengine": 1, "name": "T", "kinds": { "a": { "body": "none" } },
            "levels": { "l": [{ "kind": "a", "at": [0, 0, 0] }, { "kind": "a", "at": [1, 0, 0] }] } }"#;
        let rules = format!("fn a_tick(g, me) {{ {rule} }} fn a_hear(g, me, other) {{ noise(me, 9); noise(me, 9); }}");
        let sim = Sim::new(&Rc::new(Game::parse(json, &rules).unwrap()), 1, 0).unwrap();
        (0..100).find_map(|_| sim.step(Keys::default()).err()).unwrap_or_default()
    };
    for (rule, says) in [
        ("if tick() == 0 { noise(me, 9); }", "already told 10000 times"),
        (r#"while true { tell(me, "hear", me); }"#, "already told 10000 times"),
        (r#"let t = "0123456789"; for i in 0..9 { t += t; } tell(me, "hear", t);"#, "up to 1000 letters"),
        (r#"tell(me, "hear", 0.0 / 0.0);"#, "not finite"),
        ("noise(me, 0.0 / 0.0);", "not finite"),
    ] {
        let said = two(rule);
        assert!(said.contains(says), "{rule}: {said}");
    }
}

#[test]
fn names_as_text_do_not_get_past_the_check() {
    let start = std::time::Instant::now();
    for rule in [
        r#"Fn("sleep").call(5);"#,
        r#"Fn("sleep").call(5.0);"#,
        r#"let a = Fn("timestamp").call();"#,
        r#"Fn("eval").call("1");"#,
        r#"let a = Fn("**").call(2.0, 3.0);"#,
        r#"let a = Fn("f"); for i in 0..60 { a = a.curry(a); }"#,
        r#"let a = Fn("f"); for i in 0..60 { a = Fn("curry").call(a, a); }"#,
    ] {
        let said = first_tick(rule);
        println!("{rule}: {said:?}");
        assert!(said.is_err(), "{rule}");
    }
    assert!(start.elapsed().as_secs() < 4);
    // Functions that take something with them still work.
    first_tick("let n = 2; let twice = |x| x * n; if twice.call(4) != 8 { let bad = [1][7]; }").unwrap();
}

/// Many things that hum, in numbers that are none.
#[test]
fn sounds_stay_within_their_limits() {
    let open = |sound: &str, rule: &str| {
        let json = format!(
            r#"{{ "smolengine": 1, "name": "T", "sounds": {{ "hum": {sound}, "ping": "sine 440 .1" }}, "kinds": {{ "a": {{ "body": "none" }} }},
            "levels": {{ "l": [{{ "kind": "a", "at": [0, 0, 0] }}] }} }}"#
        );
        Game::parse(&json, &format!("fn a_tick(g, me) {{ {rule} }}")).map(Rc::new).map_err(|e| e.join("\n"))
    };
    let hum = |more: &str| format!(r#"{{ "sound": "sine 440 .1", "loop": true{more} }}"#);
    for (sound, says) in [
        (hum(r#", "far": 1e30"#), "sounds.hum.far"),
        (hum(r#", "far": 0"#), "sounds.hum.far"),
        (hum(r#", "volume": -1"#), "sounds.hum.volume"),
        (hum(r#", "volum": 1"#), "did you mean \"volume\""),
        (r#"{ "loop": 1, "sound": "sine 440 .1" }"#.into(), "sounds.hum.loop: must be true or false"),
        (r#"{ "loop": true }"#.into(), "sounds.hum: is missing"),
        ("5".into(), "sounds.hum: must be text"),
    ] {
        let said = open(&sound, "").unwrap_err();
        assert!(said.contains(says), "{sound}: {said}");
    }
    for (rule, says) in [
        ("sound(me, \"hum\", 0.0 / 0.0);", "not finite"),
        ("sound(\"hum\", 1, 1.0 / 0.0);", "not finite"),
        ("sound(me, \"hun\");", "did you mean \"hum\""),
        ("hush(\"hun\");", "did you mean \"hum\""),
        ("hush(\"ping\");", "ends by itself"),
        ("sound();", "write sound("),
        ("shot(1, 2, 3, 1, 2, 3, 1);", "two places"),
        ("shot(0.0 / 0.0, 2, 3, 1, 2, 3, 1);", "not finite"),
        ("shot(1e30, 2, 3, 1, 2, 3, 1);", "too large"),
        ("shot(1, 2, 3, 0, 0, 0, 601);", "from 0 to 600"),
        ("shot(1, 2, 3, 0, 0, 0, 1, 3);", "players 1 and 2"),
        ("shot(1, 2, 3);", "write shot("),
        ("sound(me, \"hum\", 1, 1, 1);", "write sound("),
    ] {
        let said = open(&hum(""), rule).and_then(|g| Sim::new(&g, 1, 0).map_err(|e| e.join("\n"))?.step(Keys::default()));
        assert!(said.as_ref().is_err_and(|e| e.contains(says)), "{rule}: {said:?}");
    }
    let start = std::time::Instant::now();
    let many = r#"if tick() < 90 { for i in 0..100 { sound(create("a", 1e6, 0, i), "hum", 1e300, -1e300); } } for i in 0..100 { hush("hum"); sound("hum"); }"#;
    let game = open(&hum(""), many).unwrap();
    let sim = Sim::new(&game, 1, 0).unwrap();
    for _ in 0..3 {
        // It ends with a mistake, or goes on: both in good time.
        let _ = sim.step(Keys::default());
        smolengine::audio::heard(&game, &sim.world(), &sim.shared.events.borrow(), 0, None);
    }
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}

/// A few KB can hold a large empty picture, and the game can name it on thousands of things.
#[test]
fn a_large_picture_is_read_once() {
    let part = |name: &[u8], data: &[u8]| [&(data.len() as u32).to_be_bytes(), name, data, &[0; 4]].concat();
    let head = part(b"IHDR", &[0, 0, 1, 0, 0, 0, 1, 0, 8, 6, 0, 0, 0]);
    let data = miniz_oxide::deflate::compress_to_vec_zlib(&vec![0; (256 * 4 + 1) * 256], 1);
    let png = [b"\x89PNG\r\n\x1a\n".to_vec(), head, part(b"IDAT", &data)].concat();
    let open = |texture: &dyn Fn(usize) -> String| {
        let parts: Vec<_> = (0..2000).map(|i| format!(r#"{{ "shape": "box 1 1 1", "texture": {} }}"#, texture(i))).collect();
        let json = r#"{ "smolengine": 1, "name": "T", "kinds": { "a": { "shape": "box 1 1 1", "body": "none", "parts": [PARTS] } }, "levels": { "l": [{ "kind": "a", "at": [0, 0, 0] }] } }"#;
        let read = std::cell::Cell::new(0);
        let load = |_: &str| {
            read.set(read.get() + 1);
            Ok(png.clone())
        };
        (Game::open(&json.replace("PARTS", &parts.join(",")), "", &load), read.get())
    };
    let (game, read) = open(&|_| r#""a.png""#.into());
    assert_eq!((game.unwrap().textures.len(), read), (1, 1));
    let (game, read) = open(&|i| format!(r#"{{ "color": "a.png", "size": {} }}"#, i % 999 + 1));
    assert!(game.unwrap_err().join("\n").contains("up to 16 textures") && read == 16, "{read}");
}

/// A short game can ask for very many things, and for rules that look at all of them again and again.
#[test]
fn many_things_cannot_fill_the_memory_or_stop_time() {
    let open = |shape: &str, apart: f32, rule: &str| {
        let json = format!(
            r#"{{ "smolengine": 1, "name": "T", "kinds": {{ "land": {{ "shape": "hills 2000 1 32 3", "body": "fixed" }},
            "me": {{ "body": "none" }}, "a": {{ "shape": "{shape}", "body": "fixed" }} }}, "levels": {{ "l": [
            {{ "kind": "land", "at": [0, 0, 0] }}, {{ "kind": "me", "at": [-1000, 2, 0] }}, {{ "kind": "a", "scatter": 9000, "apart": {apart} }}] }} }}"#
        );
        let game =
            Game::parse(&json, &format!("fn me_tick(g, me) {{ if tick() == 20 {{ {rule} }} }} fn a_hear(g, me, other) {{}}"));
        game.map_err(|e| e.join("\n")).map(Rc::new)
    };
    let said = open("box 490 1 490", 0.5, "").map(|game| game.levels[0].1.len());
    assert!(matches!(&said, Err(e) if e.contains("inside of each other")), "{said:?}");
    let start = std::time::Instant::now();
    for rule in [
        "ray(me, 2000, 0, 0)",
        "probe(me, 2000, 0, 0)",
        "blast(me, 1, 0)",
        "around(me, 1)",
        "noise(me, 1)",
        "sees(me, nearest(me, \"a\"))",
    ] {
        let game = open("box .2 9 30", 1.0, &format!("for i in 0..20000 {{ {rule}; }}")).unwrap();
        let sim = Sim::new(&game, 1, 0).unwrap();
        let said = (0..30).find_map(|_| sim.step(Keys::default()).err());
        assert!(said.is_some_and(|e| e.contains("never ends")), "{rule}");
    }
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}

/// A model and a game from somebody else, where anything can be broken.
#[test]
fn a_broken_figure_cannot_stop_the_program() {
    let model = std::fs::read("games/stroll/assets/figure.glb").unwrap();
    let game = |kind: &str, rules: &str, model: &[u8]| {
        let json = format!(
            r#"{{ "smolengine": 1, "name": "T", "kinds": {{ "hat": {{ "shape": "box .1 .1 .1", "body": "none" }}, "floor": {{ "shape": "box 90 1 90", "body": "fixed" }},
            "a": {{ "shape": "capsule .3 1.8", "model": "a.glb", "body": "character", {kind} }} }},
            "levels": {{ "l": [{{ "kind": "floor", "at": [0, -0.5, 0] }}, {{ "kind": "a", "at": [0, 1, 0] }}] }} }}"#
        );
        Game::open(&json, rules, &|_| Ok(model.to_vec())).map(Rc::new).map_err(|e| e.join("\n"))
    };
    let good = r#""moves": { "slash": { "move": "Wave", "at": 0.1 } }, "carries": { "hat": "hand" }"#;
    let rules = r#"fn a_slash(g, me) { carry(me, "hat", tick() % 2 == 0); }
        fn a_tick(g, me) { act(me, "slash"); gaze(me, nearest(me, "a")); me.vx = 2.0 * sin(tick()); me.vz = 3; }"#;
    for (kind, says) in [
        (r#""carries": 5"#, "a.carries"),
        (r#""carries": { "a": "hand" }"#, "a.carries"),
        (r#""carries": { "no": "hand" }"#, "no"),
        (r#""carries": { "hat": "nose" }"#, "unknown place"),
        (r#""carries": { "hat": { "on": "hand", "at": [1e30, 0, 0] } }"#, "a.carries.hat.at"),
        (r#""moves": { "slash": { "move": "Wave", "at": 1e30 } }"#, "a.moves.slash.at"),
        (r#""moves": { "slash": { "move": "Wave", "at": -1 } }"#, "a.moves.slash.at"),
        (r#""moves": { "slash": { "move": 5, "whole": 5 } }"#, "a.moves.slash"),
    ] {
        let said = game(kind, "", &model).unwrap_err();
        assert!(said.contains(says), "{kind}: {said}");
    }
    for rule in ["gaze(me, 1.0 / 0.0);", "carry(me, \"a\");", "act(me, \"\");"] {
        let game = game(good, &format!("fn a_slash(g, me) {{ }} fn a_tick(g, me) {{ {rule} }}"), &model);
        assert!(game.and_then(|g| Sim::new(&g, 1, 0).map_err(|e| e.join("\n"))?.step(Keys::default())).is_err(), "{rule}");
    }
    let (mut n, mut ran) = (1_u32, 0);
    for _ in 0..300 {
        let mut bad = model.clone();
        for _ in 0..3 {
            n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let at = 20 + (n >> 4) as usize % (bad.len() - 24);
            // Huge, tiny, no number, or a byte of the text.
            bad[at..at + 4].copy_from_slice(&[f32::MAX, 1e-38, f32::NAN, 7.0][n as usize >> 30].to_le_bytes());
        }
        let Ok(game) = game(good, rules, &bad) else { continue };
        ran += 1;
        let sim = Sim::new(&game, 1, 0).unwrap();
        let mut shapes = Shapes::new(&game);
        for _ in 0..30 {
            sim.step(Keys::default()).unwrap();
            Picture::new(&game, &mut shapes, &sim.world(), (100, 100), &Extra::default());
        }
    }
    assert!(ran > 20, "{ran}");
}

/// Everybody acts and looks at somebody on every tick.
#[test]
fn a_crowd_of_figures_does_not_stop_time() {
    let json = r#"{ "smolengine": 1, "name": "T", "kinds": { "floor": { "shape": "box 90 1 90", "body": "fixed" },
        "a": { "shape": "capsule .3 1.8", "model": "a.glb", "body": "none", "moves": { "slash": { "move": "Wave", "at": 0.1 } } } },
        "levels": { "l": [{ "kind": "floor", "at": [0, -0.5, 0] }MORE] } }"#;
    let more: String = (0..900).map(|i| format!(r#", {{ "kind": "a", "at": [{}, 1, {}] }}"#, i % 30, i / 30)).collect();
    let rules =
        r#"fn a_slash(g, me) { } fn a_start(g, me) { gaze(me, nearest(me, "a")); } fn a_tick(g, me) { act(me, "slash"); }"#;
    let game = Game::open(&json.replace("MORE", &more), rules, &|_| Ok(std::fs::read("games/stroll/assets/figure.glb").unwrap()));
    let sim = Sim::new(&Rc::new(game.map_err(|e| e.join("\n")).unwrap()), 1, 0).unwrap();
    let start = std::time::Instant::now();
    (0..60).for_each(|_| sim.step(Keys::default()).unwrap());
    assert!(start.elapsed().as_secs() < 4, "{:?}", start.elapsed());
}
