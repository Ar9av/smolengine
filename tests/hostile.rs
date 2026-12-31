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
