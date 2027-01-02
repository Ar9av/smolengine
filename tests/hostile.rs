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
    let rules = r#"fn a_start(g, me) { let o = nearest(me, "a"); join(me, o, "hinge x break 1000000"); join(me, o, "ball 1"); join(me, o, "hinge x 0 0 soft 30"); join(me, o, "rope 0.001 soft 30"); join(me, o, "ball 1 soft 0.1"); motor(me, 1000, "to"); }
        fn a_tick(g, me) { if joint(me) != () { limit(me, if tick() % 2 == 0 { 1000 } else { 0 }); } for i in 0..1000 { push(me, 1000000, 1000000, -1000000); } } fn a_break(g, me, other) { join(me, other, "rope 1000 break 0.001"); }"#;
    let sim = Sim::new(&Rc::new(Game::parse(json, rules).unwrap()), 1, 0).unwrap();
    for _ in 0..200 {
        sim.step(Keys::default()).unwrap();
    }
    assert!(sim.world().things.iter().all(|t| t.at.iter().chain(&t.vel).all(|n| n.is_finite())), "{:?}", sim.world().things);
}

/// Each of these looks at many things, which the limit for a tick has to count.
#[test]
fn looking_with_large_shapes_ends_in_time() {
    for look in [
        "overlaps(me, \"sphere 100\", 0, 0, 0)",
        "sweep(me, 1000, 0, 0, \"cylinder 100 100\")",
        "overlaps(me, \"cone 100 100\", 0, 0, 0, \"a\")",
    ] {
        let all = (0..4900).map(|i| format!(r#", {{ "kind": "a", "at": [{}, 0, {}] }}"#, i % 70, i / 70)).collect::<String>();
        let json = format!(
            r#"{{ "smolengine": 1, "name": "T", "kinds": {{ "a": {{ "shape": "turned 0 0 1 .5 .5 1 1 2 .2 3", "body": "fixed" }}, "b": {{ "body": "none" }} }},
            "levels": {{ "l": [{{ "kind": "b", "at": [0, 0, 0] }}{all}] }} }}"#
        );
        let rules = format!("fn b_tick(g, me) {{ if tick() > 1 {{ while true {{ {look}; }} }} }}");
        let sim = Sim::new(&Rc::new(Game::parse(&json, &rules).unwrap_or_else(|e| panic!("{e:?}"))), 1, 0).unwrap();
        (0..2).for_each(|_| sim.step(Keys::default()).unwrap());
        let start = std::time::Instant::now();
        let e = sim.step(Keys::default()).unwrap_err();
        assert!(e.contains("never ends"), "{e}");
        assert!(start.elapsed().as_secs_f32() < 3.0, "{look} {:?}", start.elapsed());
    }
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
            r#"{{ "smolengine": 1, "name": "T", "acoustics": true, "groups": {{ "music": 0.5, "talk": {{ "under": "music" }} }}, "sounds": {{ "hum": {sound}, "ping": "sine 440 .1" }}, "kinds": {{ "a": {{ "body": "none" }} }},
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
        (hum(r#", "group": "musik""#), "did you mean \"music\""),
    ] {
        let said = open(&sound, "").unwrap_err();
        assert!(said.contains(says), "{sound}: {said}");
    }
    for (more, says) in [
        (r#""acoustics": 1"#, "acoustics: must be true or false"),
        (r#""groups": { "a": 5 }"#, "groups.a.volume"),
        (r#""groups": { "a": { "under": "a" } }"#, "groups.a.under: unknown other group \"a\""),
        (r#""groups": { "a": { "under": "b", "to": 2 }, "b": 1 }"#, "groups.a.to"),
        (r#""groups": { "A b": "loud" }"#, "groups.A b"),
        (
            r#""groups": { "a": 1, "b": 1, "c": 1, "d": 1, "e": 1, "f": 1, "g": 1, "h": 1, "i": 1 }"#,
            "groups: a game can have up to 8",
        ),
    ] {
        let json = format!(r#"{{ "smolengine": 1, "name": "T", "levels": {{ "l": [] }}, {more} }}"#);
        let said = Game::parse(&json, "").unwrap_err().join("\n");
        assert!(said.contains(says), "{more}: {said}");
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
        ("volume(\"musik\", 1);", "did you mean \"music\""),
        ("volume(\"mu\" + \"sik\", 1);", "did you mean \"music\""),
        ("volume(\"music\", 5);", "from 0 to 4"),
        ("volume(\"music\", 0.0 / 0.0);", "not finite"),
        ("volume(\"music\");", "write volume("),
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
        smolengine::audio::heard(&sim, &sim.shared.events.borrow(), (0, None), (&[1.0; 8], 0), &mut Default::default());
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

/// Everybody falls down and gets up all the time, while blasts throw them. Only a few can be limp at once.
#[test]
fn a_crowd_that_goes_limp_does_not_stop_time() {
    let json = r#"{ "smolengine": 1, "name": "T", "gravity": 1000, "kinds": { "floor": { "shape": "box 90 1 90", "body": "fixed" },
        "a": { "shape": "capsule .3 1.8", "model": "a.glb", "body": "character" } },
        "levels": { "l": [{ "kind": "floor", "at": [0, -0.5, 0] }MORE] } }"#;
    let more: String = (0..60).map(|i| format!(r#", {{ "kind": "a", "at": [{}, 1, {}] }}"#, i % 8, i / 8)).collect();
    let rules = r#"fn a_tick(g, me) { limp(me, random() < 0.9); if random() < 0.1 { blast(me, 1000, 1000); }
        if random() < 0.01 { me.x = 1e30; } if random() < 0.01 { me.size = 0.001; } if random() < 0.005 { remove(me); } }"#;
    let game = Game::open(&json.replace("MORE", &more), rules, &|_| Ok(std::fs::read("games/stroll/assets/figure.glb").unwrap()));
    let game = Rc::new(game.map_err(|e| e.join("\n")).unwrap());
    let (sim, mut shapes) = (Sim::new(&game, 1, 0).unwrap(), Shapes::new(&game));
    let (start, mut most) = (std::time::Instant::now(), 0);
    for _ in 0..200 {
        // A rule may be told that this is too much, but nothing may panic.
        let _ = sim.step(Keys::default());
        most = most.max(sim.world().limps());
        Picture::new(&game, &mut shapes, &sim.world(), (100, 100), &Extra::default());
    }
    assert_eq!(most, smolengine::limp::MOST);
    // Few steps for the script, but many bodies: they count too.
    let rules = "fn a_tick(g, me) { for i in 0..200 { limp(me); limp(me, false); } }";
    let game = Game::open(&json.replace("MORE", &more), rules, &|_| Ok(std::fs::read("games/stroll/assets/figure.glb").unwrap()));
    let said = Sim::new(&Rc::new(game.unwrap()), 1, 0).unwrap().step(Keys::default()).unwrap_err();
    assert!(said.contains("never ends"), "{said}");
    assert!(sim.world().things.iter().all(|t| t.at.iter().chain(&t.vel).all(|n| n.is_finite())), "{:?}", sim.world().things);
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
}

/// Lines of the HUD without end, with long lists and wild pictures.
#[test]
fn a_hud_from_strangers_stays_small() {
    let file = std::fs::read("docs/games.png").unwrap();
    let open = |hud: &str, rules: &str| {
        let json = format!(
            r#"{{ "smolengine": 1, "name": "T", "controls": {{ "hop": "G" }}, "game": {{ "all": [], "n": 1 }}, "kinds": {{ "a": {{ "body": "none" }} }},
            "levels": {{ "l": [{{ "kind": "a", "at": [0, 0, 0] }}] }}, "hud": [{hud}] }}"#
        );
        Game::open(&json, rules, &|_| Ok(file.clone())).map(Rc::new).map_err(|e| e.join("\n"))
    };
    for (hud, says) in [
        (r#"{ "text": "x", "each": "n" }"#, "a list"),
        (r#"{ "text": "x", "each": "all", "button": "hop" }"#, "a list and a button"),
        (r#"{ "text": "{each}" }"#, "unknown game field"),
        (r#"{ "text": "x", "menu": "" }"#, "the name of a menu"),
        (r#"{ "text": "x", "menu": "m", "at": "top" }"#, "no \"at\""),
        (r#"{ "picture": "../a.png" }"#, "inside the game's folder"),
        (r#"{ "picture": "a.png", "size": 1e30 }"#, "hud[0].size"),
        (r#"{ "text": "x", "picture": 5 }"#, "hud[0].picture"),
        (r#"{ "text": "x", "slider": "n", "from": 3, "to": 1 }"#, "\"from\" below \"to\""),
        (r#"{ "text": "x", "slider": "n", "to": 1000000, "step": 0.01 }"#, "a thousandth"),
        (r#"{ "text": "x", "slider": "all" }"#, "a number"),
        (r#"{ "text": "x", "switch": "n" }"#, "true or false"),
        (r#"{ "text": "x", "choice": "n", "among": ["one"] }"#, "2 to 100"),
        (r#"{ "text": "x", "slider": "n", "button": "hop" }"#, "a button and a slider at once"),
        (r#"{ "text": "x", "pick": "n" }"#, "need \"each\""),
        (r#"{ "text": "x", "step": 1 }"#, "only for a \"slider\""),
        (r#"{ "row": [{ "text": "x", "at": "top" }] }"#, "hud[0].row[0].at"),
        (r#"{ "row": [], "text": "x" }"#, "holds lines"),
        (r#"{ "row": [{ "text": "x", "menu": "m" }] }"#, "the box around it"),
        (r#"{ "text": "x", "wide": "140%" }"#, "a part like"),
        (r#"{ "text": "x", "move": ["rest", 1] }"#, "hud[0].move"),
        (r##"{ "text": "x", "fill": "#1234567" }"##, "two more digits"),
        (r#"{ "text": "x", "picture": "{n}" }"#, "name some"),
    ] {
        let said = open(hud, "").unwrap_err();
        assert!(said.contains(says), "{hud}: {said}");
    }
    let many: Vec<String> = (0..110).map(|i| format!(r#"{{ "picture": "{i}.png" }}"#)).collect();
    assert!(open(&many.join(", "), "").unwrap_err().contains("100 different pictures"));
    let line = r#"{ "text": "EACH", "each": "all", "picture": "a.png", "size": 200 }"#.replace("EACH", &"{each}".repeat(100));
    let rules = r#"fn a_start(g, me) { let t = "{each}"; for i in 0..6 { t += t; } for i in 0..24 { g.all.push(t); } }"#;
    let start = std::time::Instant::now();
    let game = open(&vec![line; 500].join(", "), rules).unwrap();
    let sim = Sim::new(&game, 1, 0).unwrap();
    sim.step(Keys::default()).unwrap();
    let p = Picture::new(&game, &mut Shapes::new(&game), &sim.world(), (100, 100), &Extra::default());
    assert!(p.rects.len() < 100_000 && start.elapsed().as_secs() < 8, "{} {:?}", p.rects.len(), start.elapsed());
    // Boxes in boxes, each with a long list of boxes in it.
    let deep = |n: usize| {
        (0..n).fold(r#"{ "text": "EACH" }"#.to_string(), |all, i| {
            format!(r#"{{ "{}": [{all}, {all}], "each": "all", "pick": "n", "high": "rest" }}"#, ["row", "column", "grid"][i % 3])
        })
    };
    assert!(open(&deep(9), "").unwrap_err().contains("boxes can be 8 deep"));
    assert!(open(&vec![deep(7); 20].join(", "), "").unwrap_err().contains("up to 2000 lines and boxes"));
    let game = open(&deep(7).replace("EACH", &"{each}".repeat(100)), rules).unwrap();
    let sim = Sim::new(&game, 1, 0).unwrap();
    sim.step(Keys { sets: vec![(0, u32::MAX), (usize::MAX, 1)], ..Keys::default() }).unwrap();
    let start = std::time::Instant::now();
    let p = Picture::new(&game, &mut Shapes::new(&game), &sim.world(), (100, 100), &Extra::default());
    assert!(p.rects.len() < 100_000 && start.elapsed().as_secs() < 8, "{} {:?}", p.rects.len(), start.elapsed());
}

/// A few small files that name each other again and again stand for more things than there are atoms.
#[test]
fn small_files_cannot_fill_a_level() {
    let json =
        r#"{ "smolengine": 1, "name": "T", "kinds": { "a": { "body": "none" } }, "levels": { "l": [{ "file": "0.json" }] } }"#;
    let many = |one: &str| format!("[{}]", vec![one; 1000].join(","));
    let start = std::time::Instant::now();
    for (last, says) in [
        ("[]".to_string(), "up to 100000 things"),
        (many(r#"{ "kind": "a", "at": [0, 0, 0] }"#), "up to 100000 things"),
        (many(r#"{ "file": "./0.json" }"#), "holds itself"),
    ] {
        let load = |f: &str| match f.trim_start_matches("./") {
            "0.json" => Ok(many(r#"{ "file": "1.json" }"#).into_bytes()),
            "1.json" => Ok(many(r#"{ "file": "2.json" }"#).into_bytes()),
            _ => Ok(last.clone().into_bytes()),
        };
        let said = Game::open(json, "", &load).unwrap_err().join("\n");
        assert!(said.contains(says) && said.lines().count() <= 100, "{said}");
    }
    // Each names the next one.
    let load = |f: &str| {
        let n: usize = f.trim_end_matches(".json").parse().unwrap();
        Ok(if n < 50_000 { format!(r#"[{{ "file": "{}.json" }}]"#, n + 1) } else { "[]".into() }.into_bytes())
    };
    assert!(Game::open(json, "", &load).unwrap_err().join("\n").contains("up to 4 deep"));
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
}

/// Roads can cross themselves again and again, be as long as the largest hills, or have no length at all.
#[test]
fn the_worst_roads_are_refused_or_cost_little() {
    let open = |hills: &str, lines: &str| {
        let json = format!(
            r#"{{ "smolengine": 1, "name": "T", "kinds": {{ "land": {{ "shape": "hills {hills}", "body": "fixed", {lines} }}, "me": {{ "shape": "sphere 1", "body": "dynamic" }},
            "water": {{ "shape": "river", "body": "trigger", "liquid": 1 }} }},
            "levels": {{ "l": [{{ "kind": "land", "at": [0, 0, 0] }}, {{ "kind": "water", "at": [0, 0, 0] }}, {{ "kind": "me", "at": [0, 0] }}] }} }}"#
        );
        Game::parse(&json, "fn water_touch(g, me, other) {}").map(Rc::new).map_err(|e| e.join("\n"))
    };
    let line = |places: &dyn Fn(usize) -> [f32; 2], more: &str| {
        let all: Vec<String> = (0..50).map(|i| format!("{:?}", places(i))).collect();
        format!(r#"{{ "through": [{}]{more} }}"#, all.join(","))
    };
    let many = |name: &str, n: usize, one: &str| format!(r#""{name}": [{}]"#, vec![one; n].join(","));
    let (spot, across) =
        (|i: usize| [(i % 2) as f32 * 120.0, i as f32], |i: usize| [(i % 2) as f32 * 9000.0, i as f32 * 400.0 - 9000.0]);
    let side_by_side: Vec<String> =
        (0..30).map(|i| format!(r#"{{ "through": [[-2400, {0}], [2400, {0}]], "wide": 1 }}"#, i * 200 - 3000)).collect();
    for hills in ["2000 50 2000 3", "40960 50 40960 3"] {
        for (lines, says) in [
            (many("roads", 29, &line(&spot, r#", "wide": 500"#)), "close together"),
            (many("rivers", 1, &line(&across, r#", "wide": 90, "deep": 50"#)), ""),
            (many("ridges", 2, &line(&across, r#", "wide": 90, "high": -500"#)), ""),
            // As much water as there can be.
            (format!(r#""rivers": [{}]"#, side_by_side.join(",")), ""),
            (many("rivers", 31, r#"{ "through": [[0, 0], [9, 9]] }"#), "the limit is 30"),
            (many("roads", 1, r#"{ "through": [[0, 0]] }"#), "roads[0].through: needs 2 to 50 places"),
            (many("roads", 1, r#"{ "through": [[5, 5], [5, 5], [9, 9]] }"#), "at least 1 from the one before"),
            (many("roads", 1, r#"{ "through": [[0, 0], [1e30, 5]] }"#), "through[1]: must be [x, z]"),
            (
                many("roads", 1, r#"{ "through": [[0, 0], [5, 5]], "wide": 1e30 }"#),
                "roads[0].wide: must be a number from 1 to 500",
            ),
            (many("rivers", 1, r#"{ "through": [[0, 0], [5, 5]], "deep": -1 }"#), "rivers[0].deep"),
            (many("roads", 1, r#"{ "through": [[0, 0], [5, 5]], "deep": 1 }"#), "unknown setting \"deep\""),
            (r#""roads": 5"#.into(), "must be [ ... ]"),
            // There and back again, far outside of the hills.
            (many("rivers", 1, r#"{ "through": [[0, 0], [9, 9], [0, 0], [24000, 0]] }"#), ""),
        ] {
            let lines =
                if lines.contains("rivers") { lines } else { lines + r#", "rivers": [{ "through": [[0, 0], [50, 9]] }]"# };
            let start = std::time::Instant::now();
            let said = open(hills, &lines).and_then(|game| {
                let sim = Sim::new(&game, 1, 0).map_err(|e| e.join("\n"))?;
                Picture::new(&game, &mut Shapes::new(&game), &sim.world(), (100, 100), &Extra::default());
                (0..20).try_for_each(|_| sim.step(Keys::default()))?;
                assert!(sim.world().things.iter().all(|t| t.at.iter().all(|n| n.is_finite())));
                Ok(())
            });
            let said = said.err().unwrap_or_default();
            assert!(if says.is_empty() { said.is_empty() } else { said.contains(says) }, "{hills}: {says}: {said}");
            // A second when optimised. Small computers that run this without that need twelve.
            assert!(start.elapsed().as_secs() < 25, "{hills}: {says}: {:?}", start.elapsed());
        }
    }
    let wrong = |kinds: &str| {
        Game::parse(&format!(r#"{{ "smolengine": 1, "name": "T", "kinds": {{ {kinds} }}, "levels": {{ "l": [] }} }}"#), "")
            .unwrap_err()
            .join("\n")
    };
    assert!(wrong(r#""a": { "shape": "river", "body": "trigger" }"#).contains("no hills have \"rivers\""));
    assert!(
        wrong(r#""a": { "shape": "box 1 1 1", "body": "fixed", "roads": [] }"#).contains("a.roads: needs a shape with hills")
    );
    let apart = open("600 40 600 7", r#""rivers": [{ "through": [[0, 0], [50, 9]] }]"#).map(|_| ());
    assert_eq!(apart, Ok(()));
    let json = r#"{ "smolengine": 1, "name": "T", "kinds": { "land": { "shape": "hills 600 40 600 7", "body": "fixed", "rivers": [{ "through": [[0, 0], [50, 9]] }] },
        "brook": { "shape": "river", "body": "trigger" } }, "levels": { "l": [{ "kind": "land", "at": [0, 4, 0] }, { "kind": "brook", "at": [0, 0] }] } }"#;
    let said = Game::parse(json, "").unwrap_err().join("\n");
    assert!(said.contains(r#"brook must stand where its hills are: "at": [0, 4, 0]"#), "{said}");
}

/// Layers for more kinds than there can be, and a crowd in which every touch begins and ends with something new.
#[test]
fn touches_and_layers_stay_within_their_limits() {
    let kinds = |many: usize| {
        let names: Vec<String> = (0..many).map(|i| format!("\"k{i}\"")).collect();
        let all = names
            .iter()
            .map(|n| format!(r#"{n}: {{ "shape": "sphere .5", "body": "dynamic", "passes": [{}] }}"#, names.join(",")));
        let json = format!(
            r#"{{ "smolengine": 1, "name": "T", "kinds": {{ {} }}, "levels": {{ "l": [{{ "kind": "k0", "at": [0, 0, 0] }}] }} }}"#,
            all.collect::<Vec<_>>().join(",")
        );
        Game::parse(&json, "").map(|g| (0..many).all(|k| g.passes(0, k))).map_err(|e| e.join("\n"))
    };
    assert_eq!(kinds(31), Ok(true));
    assert!(kinds(32).unwrap_err().contains("up to 31 kinds"));
    let json = r#"{ "smolengine": 1, "name": "T", "kinds": { "a": { "shape": "sphere 2", "body": "trigger" } },
        "levels": { "l": [{ "kind": "a", "at": [0, 0, 0] }, { "kind": "a", "at": [1, 0, 0] }] } }"#;
    let rules = r#"fn a_leave(g, me, other) { if count("a") < 60 { create("a", other.x, 0, 0); } remove(me); remove(other); create("a", 0, 0, 0); }
        fn a_hit(g, me, other, speed) { if speed < 0 { let bad = [1][7]; } remove(other); create("a", speed * 9999, 0, 0); create("a", 0, 0, 0); }"#;
    let sim = Sim::new(&Rc::new(Game::parse(json, rules).unwrap()), 1, 0).unwrap();
    let start = std::time::Instant::now();
    let end = (0..2).find_map(|_| sim.step(Keys::default()).err());
    assert!(end.as_ref().is_none_or(|e| e.contains("without end") || e.contains("never ends")), "{end:?}");
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}

/// Maps that are too deep, too large, or asked for without end.
#[test]
fn maps_and_tables_stay_within_their_limits() {
    let open = |bag: &str, tables: &str, rule: &str| {
        let json = format!(
            r#"{{ "smolengine": 1, "name": "T", "game": {{ "bag": {bag} }}, "tables": {tables}, "kinds": {{ "a": {{ "body": "none" }} }},
            "levels": {{ "l": [{{ "kind": "a", "at": [0, 0, 0] }}] }} }}"#
        );
        let game = Game::parse(&json, &format!("fn a_tick(g, me) {{ {rule} }}")).map(Rc::new).map_err(|e| e.join("\n"))?;
        let sim = Sim::new(&game, 1, 0).map_err(|e| e.join("\n"))?;
        (0..3).try_for_each(|_| sim.step(Keys::default()))
    };
    let start = std::time::Instant::now();
    let (deep, many) = (format!("{}1{}", r#"{"a":"#.repeat(100), "}".repeat(100)), format!("[{}]", vec!["1"; 300].join(",")));
    let long = format!(r#"{{ "{}": 1 }}"#, "x".repeat(2000));
    let (most, over) =
        (format!(r#"{{ "a": [[{}]] }}"#, vec!["1"; 9_990].join(",")), format!(r#"{{ "a": [{}] }}"#, vec!["1"; 10_000].join(",")));
    let some = format!(r#"{{ "a": [{}] }}"#, vec!["1"; 500].join(","));
    for (bag, tables, rule, says) in [
        (&deep[..], "{}", "", "3 deep"),
        (&many, "{}", "", "up to 200"),
        (&long, "{}", "", "the limit is 1000"),
        ("{}", &deep, "", "8 deep"),
        ("{}", &over, "", "10000 values"),
        ("{}", "[]", "", "must be { ... }"),
        ("{}", "{}", "let m = #{}; for i in 0..50 { m = #{ m: m }; } g.bag = m;", "3 deep"),
        ("{}", "{}", "let t = \"0123456789\"; for i in 0..9 { t += t; } g.bag[t] = 1; g.bag[t + 1] = 1;", "letters"),
        ("{}", "{}", "for i in 0..200 { g.bag[`${i}`] = i; } while true { g.bag.a = 1; }", "up to 200"),
        ("{}", "{}", "for i in 0..199 { g.bag[`${i}`] = i; } while true { g.bag.a = 1; }", "never ends"),
        ("{}", &most, "while true { let n = tables().a.len(); }", "never ends"),
        ("{}", &most, "while true { let n = tables().values(); }", "never ends"),
        ("{}", &some, "while true { try { g.bag = tables(); } catch {} }", "never ends"),
    ] {
        let said = open(bag, tables, rule).unwrap_err();
        assert!(said.contains(says), "{rule}: {said:.300}");
        println!("{rule}: {:?}", start.elapsed());
    }
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}

/// Work that costs little script, on large tables, fields and slots.
#[test]
fn slots_and_names_are_counted() {
    let short = (0..2_000).map(|i| format!(r#""{i}":1"#)).collect::<Vec<_>>().join(",");
    let keys = (0..7_000).map(|i| format!(r#""a_rather_long_name_of_a_row_{i}":1"#)).collect::<Vec<_>>().join(",");
    let fields = (0..60).map(|i| format!(r#""f{i}":[{}]"#, vec!["1000000"; 200].join(","))).collect::<Vec<_>>().join(",");
    let names = (0..60).map(|i| format!(r#""f{i}""#)).collect::<Vec<_>>().join(",");
    let json = format!(
        r#"{{ "smolengine": 1, "name": "T", "game": {{ {fields} }}, "saved": [{names}], "tables": {{ "t": {{ {keys} }}, "short": {{ {short} }} }},
        "kinds": {{ "a": {{ "body": "none" }} }}, "levels": {{ "l": [{{ "kind": "a", "at": [0, 0, 0] }}] }} }}"#
    );
    let start = std::time::Instant::now();
    for rule in [
        "while true { tables().short.keys(); }",
        "let n = \"a_rather_long_name_of_a_rwo\"; while true { try { tables().t[n]; } catch {} }",
        "while true { save(\"a\"); }",
        "while true { load(\"a\"); }",
        "while true { slot(\"a\"); }",
        "let i = 0; while true { i += 1; ready(me, `${i}`, 9); cooldown(me, `${i}`); }",
    ] {
        let before = start.elapsed();
        let sim = Sim::new(&Rc::new(Game::parse(&json, &format!("fn a_tick(g, me) {{ {rule} }}")).unwrap()), 1, 0).unwrap();
        let said = sim.step(Keys::default()).unwrap_err();
        assert!(said.contains("never ends") || said.contains("already 10000"), "{rule}: {said:.300}");
        println!("{rule}: {:?}", start.elapsed() - before);
    }
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}

/// Solid parts that are large, tiny, far away or inside each other, in a heap of things that fall.
#[test]
fn solid_parts_stay_within_their_limits() {
    let start = std::time::Instant::now();
    let open = |parts: &str| {
        let things: Vec<String> = (0..12).map(|i| format!(r#"{{ "kind": "a", "at": [{}, {}, 0] }}"#, i % 3, 2 + i)).collect();
        let json = format!(
            r#"{{ "smolengine": 1, "name": "T", "kinds": {{ "a": {{ "body": "dynamic", "solid": true, "parts": [{parts}] }},
            "floor": {{ "shape": "box 60 1 60", "body": "fixed" }} }}, "levels": {{ "l": [{{ "kind": "floor", "at": [0, -0.5, 0] }}, {}] }} }}"#,
            things.join(",")
        );
        let rules = "fn a_hit(g, me, other, speed) { let p = probe(me, 0, -9, 0); } fn a_leave(g, me, other) { }";
        let game = Game::parse(&json, rules).map(Rc::new).map_err(|e| e.join("\n"))?;
        let sim = Sim::new(&game, 1, 0).map_err(|e| e.join("\n"))?;
        (0..30).try_for_each(|_| sim.step(Keys::default()))?;
        assert!(sim.world().things.iter().all(|t| t.at.iter().all(|v| v.is_finite())), "{parts}");
        Ok::<_, String>(())
    };
    for parts in [
        r#"{ "shape": "box .1 .1 .1", "copies": 100, "step": [0.05, 0, 0] }"#,
        r#"{ "shape": "sphere .5", "copies": 100 }"#,
        r#"{ "shape": "cone .5 1", "turn": [10, 20, 30] }, { "shape": "cylinder .01 9", "at": [0, 400, 0] }, { "shape": "capsule .2 1", "at": [0, -400, 0] }"#,
    ] {
        open(parts).unwrap();
    }
    // Sweeps of a hundred parts through things of a hundred parts, without end and as far as there are numbers.
    let many = r#"{ "kind": "a", "at": [0, 1, 0] }, "#.repeat(300);
    let json = format!(
        r#"{{ "smolengine": 1, "name": "T", "kinds": {{ "a": {{ "body": "fixed", "solid": true,
        "parts": [{{ "shape": "sphere .3", "copies": 100, "step": [0, 0.5, 0] }}] }}, "b": {{ "body": "none" }} }},
        "levels": {{ "l": [{many} {{ "kind": "b", "at": [0, 0, 0] }}] }} }}"#
    );
    for way in ["sweep(a, 5, 0, 0)", "sweep(a, 0, 1e30, 0)", "sweep(a, 1e-30, 0, 0)", "sweep(a, 999999, 999999, -999999)"] {
        let rule = format!("fn b_tick(g, me) {{ let a = nearest(me, \"a\"); while true {{ {way}; }} }}");
        let sim = Sim::new(&Rc::new(Game::parse(&json, &rule).unwrap()), 1, 0).unwrap();
        let said = sim.step(Keys::default()).unwrap_err();
        assert!(said.contains("never ends") || said.contains("too large"), "{way}: {said}");
    }
    // Every shape there is.
    let all = "box 1 1 1,sphere .5,capsule .3 1,cylinder .4 1,cone .4 1,plane 1 1,cloth 1 1,sheet 1 1,dome .5,rock 1 1 1,wedge 1 1 1,roof 1 1 1,prism 6 1 .5,\
               turned .3 0 .5 .4 .2 1.2,turned 0.1 0 0.1 0.01,box .01 .01 .01";
    for shape in all.split(',') {
        let said = open(&format!(r#"{{ "shape": "{shape}", "copies": 3, "step": [1, 0, 0], "turn": [20, 30, 40] }}"#));
        assert!(said.is_ok(), "{shape}: {said:?}");
    }
    for parts in [
        r#"{ "shape": "hills 9 9 9 1" }"#,
        r#"{ "shape": "box 1 1 1", "copies": 1000000 }"#,
        r#"{ "shape": "box 1 1 1", "at": [1e300, 0, 0] }"#,
        r#"{ "shape": "box 0 0 0" }"#,
        r#"{ "solid": true, "shape": "box 1 1 1" }"#,
    ] {
        open(parts).unwrap_err();
    }
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}

/// Lamps and beams that are too many, too wide or nowhere.
#[test]
fn lamps_from_strangers_cannot_break_a_picture() {
    let game = |kind: &str, things: &str, rules: &str| {
        let json = format!(
            r#"{{ "smolengine": 1, "name": "T", "look": {{ "style": "real", "fog": 30, "camera": [0, 5, 9] }}, "kinds": {{ "a": {{ "body": "none", {kind} }} }}, "levels": {{ "l": [{things}] }} }}"#
        );
        Game::parse(&json, rules).map(Rc::new).map_err(|e| e.join("\n"))
    };
    for (kind, says) in [
        (r#""beam": 40"#, "needs \"light\" beside it"),
        (r#""light": 9, "beam": 0"#, "a.beam"),
        (r#""light": 9, "beam": 180"#, "a.beam"),
        (r#""light": 9, "beam": -1e30"#, "a.beam"),
        (r#""light": 9, "beam": "wide""#, "a.beam"),
        (r#""light": 1e30, "beam": 9"#, "a.light"),
    ] {
        let said = game(kind, r#"{ "kind": "a", "at": [0, 0, 0] }"#, "").unwrap_err();
        assert!(said.contains(says), "{kind}: {said}");
    }
    let things: Vec<String> = (0..900).map(|i| format!(r#"{{ "kind": "a", "at": [{}, 1, {}] }}"#, i % 30, i / 30)).collect();
    let parts = r#""parts": [{ "shape": "sphere .1", "glow": 1, "copies": 100, "step": [0.1, 0, 0] }]"#;
    let rules = "fn a_tick(g, me) { me.size = (tick() % 3) * 0.01; me.light = 100; me.turn = tick() * 9999; if tick() == 20 { me.x = 900000; } }";
    let start = std::time::Instant::now();
    for beam in [1, 90, 170] {
        let kind = format!(r#""light": 100, "beam": {beam}, "bright": 10, "shadows": true, {parts}"#);
        let game = game(&kind, &things.join(","), rules).unwrap();
        let (sim, mut shapes) = (Sim::new(&game, 1, 0).unwrap(), Shapes::new(&game));
        for _ in 0..40 {
            sim.step(Keys::default()).unwrap();
            let p = Picture::new(&game, &mut shapes, &sim.world(), (100, 100), &Extra::default());
            assert!(p.globals.lights.as_flattened().iter().chain(&p.things).all(|n| n.is_finite()));
        }
    }
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}

/// Parts are made before anybody sees how many there are.
#[test]
fn a_million_parts_do_not_fill_the_memory() {
    let start = std::time::Instant::now();
    for shape in ["turned 1 1 1 2 1 3 1 4 1 5 1 6 1 7 1 8 1 9 1 10 1 11 1 12 1 13 1 14 1 15 1 16", "rock 1 2 3", "sphere 1"] {
        let part = format!(r#"{{ "shape": "{shape}", "copies": 100, "step": [1, 0, 0] }}"#);
        let kind = format!(r#"{{ "body": "none", "parts": [{}] }}"#, vec![part; 3000].join(","));
        let json = format!(
            r#"{{ "smolengine": 1, "name": "T", "kinds": {{ "a": {kind}, "b": {kind} }}, "levels": {{ "l": [{{ "kind": "a", "at": [0, 0, 0] }}] }} }}"#
        );
        let said = Game::parse(&json, "").unwrap_err().join("\n");
        assert!(said.contains("up to 1000000 corners"), "{said}");
    }
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}
