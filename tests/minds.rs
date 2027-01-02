//! What somebody knows of others: by sight, by noise, by touch, by pain, and from friends. And what he does about it.

use smolengine::play::Inputs;
use smolengine::run::Play;
use smolengine::sim::Sim;
use smolengine::why::why;
use smolengine::world::{Game, Value};
use std::rc::Rc;

/// A floor, a wall at z = 5, the hero behind it at z = 10, and a guard at 0 who looks to the wall.
fn game(guard: &str, kinds: &str, things: &str, rules: &str) -> Result<Rc<Game>, String> {
    let json = format!(
        r##"{{ "smolengine": 1, "name": "T", "gravity": 20, "game": {{ "log": "" }},
        "kinds": {{ "floor": {{ "shape": "box 60 1 60", "body": "fixed" }}, "wall": {{ "shape": "box 6 3 .4", "body": "fixed" }},
            "hero": {{ "shape": "capsule .3 1.8", "body": "character" }},
            "guard": {{ "shape": "capsule .3 1.8", "body": "character", {guard} }} {kinds} }},
        "levels": {{ "a": [{{ "kind": "floor", "at": [0, -0.5, 0] }}, {{ "kind": "wall", "at": [0, 1.5, 5] }},
            {{ "kind": "hero", "at": [0, 0.91, 10] }}, {{ "kind": "guard", "at": [0, 0.91, 0] }} {things}] }} }}"##
    );
    Game::open(&json, rules, &|_| Err("no files".into())).map(Rc::new).map_err(|e| e.join("\n"))
}

fn run(s: &Sim, ticks: u32) {
    let input = Inputs::parse("", &[]).unwrap();
    (0..ticks).for_each(|n| s.step(input.keys(n)).unwrap());
}

/// A field of the thing in this place of the level.
fn field(s: &Sim, thing: usize, name: &str) -> Value {
    let w = s.world();
    let t = &w.things[thing];
    let names = &s.shared.game.kinds[t.kind].fields;
    t.fields[names.iter().position(|f| f.0 == name).unwrap()].clone()
}

fn by(s: &Sim, thing: usize) -> String {
    let Value::Text(t) = field(s, thing, "knows_by") else { panic!() };
    t
}

const SENSES: &str = r#""senses": { "of": "hero", "sight": 20, "forgets": 1 }"#;

#[test]
fn a_guard_sees_hears_feels_and_forgets() {
    let walks =
        "fn hero_tick(g, me) { if tick() == 60 { me.x = 8; } if tick() == 120 { me.x = 0; } if tick() == 240 { noise(me, 12); } }
        fn guard_notice(g, me, other) { g.log += `${other.kind} ${me.knows_by};`; }";
    let s = Sim::new(&game(SENSES, "", "", walks).unwrap(), 1, 0).unwrap();
    run(&s, 59);
    assert_eq!((by(&s, 3).as_str(), field(&s, 3, "knows")), ("", Value::Thing(None)), "there is a wall");
    run(&s, 30);
    assert_eq!(by(&s, 3), "sight");
    assert!(matches!(field(&s, 3, "knows_x"), Value::Float(x) if x == 8.0));
    assert!(matches!(field(&s, 3, "knows_far"), Value::Float(d) if (12.0..13.5).contains(&d)));
    // He still knows for a second where the hero was, and no longer.
    run(&s, 70);
    assert!(by(&s, 3) == "sight" && matches!(field(&s, 3, "knows_x"), Value::Float(x) if x == 8.0));
    run(&s, 60);
    assert_eq!(field(&s, 3, "knows"), Value::Thing(None));
    run(&s, 30);
    assert_eq!(by(&s, 3), "noise");
    assert_eq!(s.world().game[0], Value::Text("hero sight;hero noise;".into()));
    // Behind his back he feels only who touches him, and what a rule tells him.
    let behind = "fn hero_tick(g, me) { if tick() == 5 { me.z = -6; } if tick() == 30 { me.z = -0.62; } }";
    let s = Sim::new(&game(SENSES, "", "", behind).unwrap(), 1, 0).unwrap();
    run(&s, 29);
    assert_eq!(by(&s, 3), "");
    run(&s, 5);
    assert_eq!(by(&s, 3), "touch");
    let hurt = "fn hero_tick(g, me) { if tick() == 5 { notice(nearest(me, \"guard\"), me, \"pain\"); } }";
    let s = Sim::new(&game(SENSES, "", "", hurt).unwrap(), 1, 0).unwrap();
    run(&s, 7);
    assert_eq!(by(&s, 3), "pain");
}

#[test]
fn a_group_shares_what_one_of_them_knows() {
    let senses = r#""senses": { "of": "hero", "sight": 20, "shares": 12 }"#;
    // One who sees him, one near to that who looks away, and one too far from both.
    let things = r#", { "kind": "guard", "at": [8, 0.91, 0] }, { "kind": "guard", "at": [-4, 0.91, -14], "turn": 180 }"#;
    let s = Sim::new(&game(senses, "", things, "").unwrap(), 1, 0).unwrap();
    run(&s, 30);
    assert_eq!([3, 4, 5].map(|n| by(&s, n)), ["told", "sight", ""]);
    assert!(matches!(field(&s, 3, "knows_z"), Value::Float(z) if z == 10.0));
}

const THINKS: &str = r#""senses": { "of": "hero", "sight": 20, "forgets": 1 }, "fields": { "near": false }, "thinks": [
    { "do": "fight", "when": "knows", "thinks": [{ "do": "strike", "when": "near", "for": 0.5 }, { "do": "chase" }] },
    { "steps": ["walk", { "do": "rest", "for": 0.25 }] }]"#;
const RULES: &str = "fn hero_tick(g, me) { if tick() == 60 { me.x = 8; } }
    fn guard_fight(g, me) { if me.state_for == 0 { g.log += \"F\"; } } fn guard_chase(g, me) { if me.state_for == 0 { g.log += \"c\"; } me.near = tick() == 90; }
    fn guard_strike(g, me) { if me.state_for == 0 { g.log += \"s\"; } me.near = false; }
    fn guard_walk(g, me) { if me.state_for == 0 { g.log += \"w\"; } if me.state_for > 0.24 { done(me); } } fn guard_rest(g, me) { if me.state_for == 0 { g.log += \"r\"; } }";

#[test]
fn what_he_does_follows_from_a_list_in_the_game_file() {
    let game = game(THINKS, "", "", RULES).unwrap();
    let s = Sim::new(&game, 1, 0).unwrap();
    run(&s, 59);
    // A rest of 15 ticks, and a walk until its rule says that it is done.
    assert_eq!(s.world().game[0], Value::Text("wrwr".into()));
    run(&s, 41);
    assert_eq!(field(&s, 3, "state"), Value::Text("strike".into()));
    // A strike takes its time, although its reason is gone.
    let half = s.snapshot();
    run(&s, 15);
    assert_eq!(field(&s, 3, "state"), Value::Text("strike".into()));
    run(&s, 15);
    assert_eq!(field(&s, 3, "state"), Value::Text("chase".into()));
    assert_eq!(s.world().game[0], Value::Text("wrwrFcFsFc".into()));
    let hash = s.world().hash();
    s.restore(&half);
    run(&s, 30);
    assert_eq!(s.world().hash(), hash);
    let play = Play { ticks: Some(150), ..Play::default() };
    let said = why(&game, &play, 150, "guard.state").unwrap().join("\n");
    assert!(said.contains("thinks of guard: fight (knows), in it strike (near)"), "{said}");
}

#[test]
fn mistakes_in_minds_are_found() {
    let no = |guard: &str, rules: &str, text: &str| {
        let e = game(guard, "", "", rules).map(|g| Sim::new(&g, 1, 0).map(drop));
        let e = match e {
            Ok(Ok(())) => panic!("nothing is wrong: {guard}"),
            Ok(Err(e)) => e.join("\n"),
            Err(e) => e,
        };
        assert!(e.contains(text), "{e}");
    };
    no(r#""senses": { "of": "heroo" }"#, "", "did you mean \"hero\"");
    no(r#""senses": {}"#, "", "needs \"of\"");
    no(r#""senses": { "of": "hero", "sight": 1e9 }"#, "", "must be a number from 0 to 1000");
    no(r#""senses": { "of": "hero" }, "fields": { "knows": 1 }"#, "", "this name is taken: it comes with \"senses\"");
    no(r#""thinks": [{ "do": "rest" }]"#, "", "write fn guard_rest(g, me)");
    no(r#""thinks": []"#, "", "must be a list like");
    no(r#""thinks": [{ "do": "tick" }]"#, "", "runs by itself");
    no(r#""thinks": [{ "when": "state_for > 1" }]"#, "", "needs \"do\"");
    no(r#""thinks": [{ "do": "a", "when": "knows" }]"#, "", "unknown name");
    no(r#""thinks": [{ "do": "a" }, { "do": "b" }]"#, "", "never have their turn");
    no(r#""thinks": [{ "steps": [{ "do": "a", "when": "state_for > 1" }] }]"#, "", "unknown setting");
    let deep = (0..40).fold(r#"{ "do": "a" }"#.to_string(), |inside, _| format!(r#"{{ "thinks": [{inside}] }}"#));
    no(&format!(r#""thinks": [{deep}]"#), "", "up to 6 lists inside each other");
    let many = vec![r#"{ "do": "a", "when": "state_for > 1" }"#; 70].join(",");
    no(&format!(r#""thinks": [{many}]"#), "", "up to 64 of these");
}

#[test]
fn of_many_the_nearest_is_seen() {
    // Each at a place of its own beside the wall, and the nearest is neither the first nor the last of them.
    let far = [14, 11, 16, 9, 13, 18, 12, 7, 17, 10, 15, 8];
    let things: String = far.iter().map(|z| format!(r#", {{ "kind": "hero", "at": [{}, 0.91, {z}] }}"#, z - 20)).collect();
    let senses = r#""senses": { "of": "hero", "sight": 40, "angle": 360 }"#;
    let s = Sim::new(&game(senses, "", &things, "").unwrap(), 1, 0).unwrap();
    run(&s, 12);
    let nearest = far.map(|z| f64::from((z - 20) * (z - 20) + z * z).sqrt()).into_iter().fold(f64::MAX, f64::min);
    assert!(matches!(field(&s, 3, "knows_far"), Value::Float(d) if (d - nearest).abs() < 0.1), "{:?}", field(&s, 3, "knows_far"));
}
