//! Finding keys that make something true.
use smolengine::find::{Found, Search, find};
use smolengine::run::{Play, play};
use smolengine::world::Game;
use std::rc::Rc;

/// A walled strip: a key on the left, a door on the right that wants it, and a bat that comes when the player is near.
const GAME: &str = r#"{ "smolengine": 1, "name": "Door",
  "controls": { "left": "A", "right": "D", "jump": "Space" },
  "game": { "keys": 0, "lives": 3, "clock": 0 },
  "kinds": {
    "player": { "shape": "capsule .4 1.6", "body": "character" },
    "bat": { "shape": "sphere .4", "body": "trigger", "fields": { "angry": false } },
    "gem": { "shape": "sphere .3", "body": "trigger" }, "door": { "shape": "box .5 2 2", "body": "trigger" },
    "floor": { "shape": "box 20 1 4", "body": "fixed" }, "wall": { "shape": "box 1 9 4", "body": "fixed" }
  },
  "levels": { "one": [
    { "kind": "floor", "at": [0, -0.5, 0] }, { "kind": "wall", "at": [-10, 4, 0] }, { "kind": "wall", "at": [10, 4, 0] },
    { "kind": "player", "at": [0, 0.8, 0] }, { "kind": "gem", "at": [-6, 2.6, 0] }, { "kind": "door", "at": [9, 1, 0] },
    { "kind": "bat", "at": [4, 3, 0] } ] } }"#;
const RULES: &str = r#"
fn player_tick(g, me) { me.vx = (held("right") - held("left")) * 5; jump(me, "jump", 1.6); g.clock += 1; }
fn gem_touch(g, me, other) { if other.kind == "player" { g.keys += 1; remove(me); } }
fn door_touch(g, me, other) { if other.kind == "player" && g.keys > 0 { win(); } }
fn bat_tick(g, me) { me.angry = distance(me, nearest(me, "player")) < 3.5; }
fn bat_touch(g, me, other) { if other.kind == "player" { g.lives -= 1; other.x = 0.0; } }"#;

fn look(rules: &str, goals: &[&str], change: impl Fn(&mut Search)) -> Result<Found, String> {
    let game = Rc::new(Game::parse(GAME, rules).unwrap());
    let mut search = Search { goals: goals.iter().map(|g| g.to_string()).collect(), seed: 1, ..Search::default() };
    change(&mut search);
    find(&game, &search).map_err(|e| e.join("\n"))
}

#[test]
fn finds_a_detour_and_saves_it_as_a_play() {
    // The door is of no use before the gem, which is the other way and needs a jump.
    let found = look(RULES, &["won"], |s| s.stay = Some("lives == 3".into())).unwrap();
    let again = look(RULES, &["won"], |s| s.stay = Some("lives == 3".into())).unwrap();
    assert_eq!(found.play.input, again.play.input);
    let saved = Play::parse("plays/win.json", &found.play.json()).unwrap();
    let r = play(&Rc::new(Game::parse(GAME, RULES).unwrap()), &saved).unwrap();
    assert!(r.failures.is_empty() && r.result.starts_with("won") && r.ticks == found.at[0], "{r:?} {found:?}");
}

#[test]
fn reaches_goals_in_order() {
    // The second is true at the start too, so only the first makes it mean something.
    let found = look(RULES, &["bat.angry", "!bat.angry && lives == 3"], |_| {}).unwrap();
    assert!(found.at[0] < found.at[1] && found.play.json().contains(r#""until": ["bat.angry", "!bat.angry"#), "{found:?}");
}

#[test]
fn a_saved_play_checks_every_goal() {
    let found = look(RULES, &["bat.angry", "!bat.angry"], |s| s.stay = Some("lives == 3".into())).unwrap();
    let saved = Play::parse("plays/escape.json", &found.play.json()).unwrap();
    let with = |rules: &str| play(&Rc::new(Game::parse(GAME, rules).unwrap()), &saved).unwrap().failures;
    assert_eq!(with(RULES), Vec::<String>::new());
    // A bat that never gets angry, and a game that takes a life on the way.
    assert!(with(&RULES.replace("< 3.5", "< 0.0"))[0].contains("until: `bat.angry` was never true"));
    assert!(with(&RULES.replace("g.clock += 1;", "g.clock += 1; if g.clock == 5 { g.lives = 2; }"))[0].starts_with("while: "));
}

/// One press is one step, and the door is eight steps away. The first character is a guard, and nothing is called player.
#[test]
fn finds_single_presses_and_who_the_keys_move() {
    let rules = r#"
fn hero_tick(g, me) { if pressed("right") { me.x += 1.0; } if pressed("left") { me.x -= 1.0; } if me.x > 7.5 { win(); } }"#;
    let game = r#"{ "smolengine": 1, "name": "Steps", "controls": { "left": "A", "right": "D" },
  "kinds": { "guard": { "shape": "sphere .4", "body": "character" }, "hero": { "shape": "box 1 1 1", "body": "none" },
    "floor": { "shape": "box 40 1 4", "body": "fixed" } },
  "levels": { "one": [ { "kind": "floor", "at": [0, -0.5, 0] }, { "kind": "guard", "at": [-9, 0.4, 0] }, { "kind": "hero", "at": [0, 0.5, 0] } ] } }"#;
    let search = Search { goals: vec!["won".into()], seed: 1, ..Search::default() };
    let found = find(&Rc::new(Game::parse(game, rules).unwrap()), &search);
    assert!(found.is_ok(), "{found:?}");
}

#[test]
fn says_that_nothing_follows_the_end() {
    let e = look(RULES, &["won", "keys == 9"], |_| {}).unwrap_err();
    assert!(e.contains("the game is over at") && e.contains("cannot follow"), "{e}");
}

#[test]
fn goes_on_from_given_keys() {
    let found = look(RULES, &["keys == 1"], |s| s.from = "hold right 1s; tap jump".into()).unwrap();
    assert!(found.play.input.starts_with("hold right 1s; tap jump; ") && found.at[0] > 61, "{found:?}");
}

#[test]
fn says_how_far_it_got() {
    let e = look(RULES, &["keys == 1", "player.x > 12"], |s| s.most = Some(50_000)).unwrap_err();
    for part in ["not found: `player.x > 12`", "`keys == 1` was reached at", "the player got to x", "keys was 1"] {
        assert!(e.contains(part), "{part}: {e}");
    }
}

#[test]
fn refuses_questions_that_mean_nothing() {
    for (goals, stay, part) in [
        (&["lives == 3"][..], None, "true before any key"),
        (&[], None, "what should become true"),
        (&["wno"], None, "wno"),
        (&["lives"], None, "not true or false"),
        (&["won"], Some("lives == 2"), "false at tick 0"),
    ] {
        let e = look(RULES, goals, |s| s.stay = stay.map(str::to_string)).unwrap_err();
        assert!(e.contains(part), "{part}: {e}");
    }
}

#[test]
fn reports_a_rule_that_fails_on_the_way() {
    let rules = RULES
        .replace("g.lives -= 1;", "g.lives -= 1; nearest(me, \"gem\").z = \"x\";")
        .replace("nearest(me, \"gem\").z", "let gem = nearest(me, \"gem\"); gem.z");
    let e = look(&rules, &["lives == 1"], |_| {}).unwrap_err();
    assert!(e.contains("a rule fails: game.rhai:6") && e.contains("keys that lead there: hold "), "{e}");
}

#[test]
fn goes_back_when_a_goal_was_reached_in_a_fall() {
    // The ball is fastest at the gem when it can no longer stop before the edge, and the way on is back.
    let game = r#"{ "smolengine": 1, "name": "Ball", "controls": { "left": "A", "right": "D" }, "game": { "gems": 0 },
      "kinds": { "ball": { "shape": "sphere .5", "body": "dynamic" }, "gem": { "shape": "sphere .3", "body": "trigger" },
        "floor": { "shape": "box 20 1 4", "body": "fixed" } },
      "levels": { "one": [ { "kind": "floor", "at": [0, -0.5, 0] }, { "kind": "ball", "at": [0, 0.5, 0] },
        { "kind": "gem", "at": [-9.2, 0.5, 0] }, { "kind": "gem", "at": [9, 0.5, 0] } ] } }"#;
    let rules = r#"fn ball_tick(g, me) { me.vx = toward(me.vx, (held("right") - held("left")) * 9, 0.2); if me.y < -4 { lose("fell"); } }
      fn gem_touch(g, me, other) { if other.kind == "ball" { g.gems += 1; remove(me); } }"#;
    let goals = vec!["gems == 1 && ball.x < 0".to_string(), "gems == 2".into()];
    let search = Search { goals, seed: 1, ..Search::default() };
    let found = find(&Rc::new(Game::parse(game, rules).unwrap()), &search);
    assert!(found.is_ok(), "{found:?}");
}

#[test]
fn a_goal_reached_by_winning_too_early_is_tried_another_way() {
    // The door also gives a key, but then the game is over before the bat can come.
    let rules = RULES.replace("&& g.keys > 0 { win(); }", "{ g.keys += 1; win(); }");
    let found = look(&rules, &["keys == 1", "lives == 2"], |_| {}).unwrap();
    assert_eq!(found.at.len(), 2);
}
