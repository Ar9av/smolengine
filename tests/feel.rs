//! Effects, soft moves, models, buttons, and the report about how a game feels.

use smolengine::feel::feel;
use smolengine::live::Live;
use smolengine::play::Keys;
use smolengine::run::{Play, check_game, play};
use smolengine::sim::Sim;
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
    says(r#""texture": "old.jpg""#, "old.jpg: this is a JPEG picture: save it as PNG");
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
    let g = with_model(&with(&pixel([9, 8, 7])), "assets/ship.glb").unwrap();
    let ship = g.kinds.iter().find(|k| k.name == "ship").unwrap().mesh();
    assert_eq!((g.textures.len(), g.textures[0].size, ship.vertices[0].skin), (1, 0.0, [-1.0, 100.0, 0.5, 1.0]));
    let said = with_model(&with(&[0xff, 0xd8, 0xff]), "assets/ship.glb").unwrap_err().join("\n");
    assert!(said.contains("a picture in it: this is a JPEG"), "{said}");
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
