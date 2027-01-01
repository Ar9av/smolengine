//! Rules from somebody else that try to get past the limits.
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
