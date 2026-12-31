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
