//! The sample game works, and the usual mistakes in it are all reported with what to write instead.
use smolengine::run::{Play, check, play};
use smolengine::world::Game;
use std::rc::Rc;

const JSON: &str = include_str!("../games/starter/game.json");
const RULES: &str = include_str!("../games/starter/game.rhai");
const WIN: &str = include_str!("../games/starter/plays/win.json");
const LOSE: &str = include_str!("../games/starter/plays/lose.json");

fn plays() -> Vec<(String, String)> {
    vec![("lose".into(), LOSE.into()), ("win".into(), WIN.into())]
}

/// The guide is all an agent gets, so what it shows must work exactly as written.
#[test]
fn the_example_in_the_guide_works() {
    let guide = include_str!("../GUIDE.md");
    let blocks: Vec<&str> = guide.split("```").skip(1).step_by(2).collect();
    let json: Vec<&str> = blocks.iter().filter_map(|b| b.strip_prefix("json")).collect();
    let [game, one] = json[..] else { panic!("the guide should show one game and one play") };
    let rules = blocks.iter().find(|b| b.contains("fn player_tick")).unwrap();
    let plays = [("guide".to_string(), one.to_string())];
    check(game, rules, &plays).unwrap_or_else(|e| panic!("{e:#?}"));
    let r = play(&Rc::new(Game::parse(game, rules).unwrap()), &Play::parse("guide", one).unwrap()).unwrap();
    assert!(r.failures.is_empty(), "{r:#?}");
}

/// The start game with one edit. The text to replace must be there.
fn edited(text: &str, from: &str, to: &str) -> String {
    assert!(text.contains(from), "`{from}` is not in the sample game any more");
    text.replacen(from, to, 1)
}

#[test]
fn the_sample_game_is_clean_and_its_plays_pass() {
    let said = check(JSON, RULES, &plays()).unwrap_or_else(|e| panic!("{e:#?}"));
    assert!(said.starts_with("ok: Ember Steps") && !said.contains("note"), "{said}");
    let game = Rc::new(Game::parse(JSON, RULES).unwrap());
    for (name, text) in plays() {
        let r = play(&game, &Play::parse(&name, &text).unwrap()).unwrap();
        assert!(r.failures.is_empty(), "{name}: {:?}", r.failures);
    }
}

#[test]
fn the_report_measures_jumps_and_falls() {
    let game = Rc::new(Game::parse(JSON, RULES).unwrap());
    let story = |text: &str| play(&game, &Play::parse("x", text).unwrap()).unwrap().story.join("\n");
    let won = story(WIN);
    assert!(
        won.contains(
            "player jumped at tick 50 from (2.17, 0.81, 0): rose 1.6, crossed 3.25, landed on floor at tick 88, 1 higher"
        ),
        "{won}"
    );
    let lost = story(LOSE);
    assert!(
        lost.contains("without a jump, never landed") && lost.contains("it hit floor at (8, 0.5, 0) with the feet 2."),
        "{lost}"
    );
}

#[test]
fn the_report_tells_falls_throws_and_teleports_apart() {
    let story = |rules: &str, high: f32, input: &str| {
        let json = format!(
            r#"{{ "smolengine": 1, "name": "T", "controls": {{ "right": "D", "jump": "Space" }}, "kinds": {{
            "player": {{ "shape": "capsule .4 1.6", "body": "character" }}, "tile": {{ "shape": "box 1 1 1", "body": "fixed" }},
            "far": {{ "shape": "box 1 1 1", "body": "fixed" }}, "big": {{ "shape": "box 90 1 9", "body": "fixed" }} }},
            "levels": {{ "a": [ {{ "kind": "player", "at": [0, 0.81, 0] }}, {{ "kind": "tile", "at": [0, -0.5, 0] }},
            {{ "kind": "tile", "at": [1, -0.5, 0] }}, {{ "kind": "far", "at": [9, -0.5, 0] }},
            {{ "kind": "big", "at": [0, {high}, 0] }} ] }} }}"#
        );
        let game = Rc::new(Game::parse(&json, rules).unwrap());
        let p = Play { input: input.into(), ticks: Some(400), seed: 1, ..Play::default() };
        play(&game, &p).unwrap().story.join("\n")
    };
    let walk = r#"fn player_tick(g, me) { me.vx = held("right") * 5; jump(me, "jump", 1.6); }"#;
    let s = story(walk, -200.0, "hold right 0-60");
    assert!(s.contains("without a jump") && s.contains("landed on big at tick") && s.contains("199.41 lower"), "{s}");
    let s = story(walk, -900.0, "hold right 0-60; tap jump 15");
    assert!(s.contains("player jumped at tick 15") && s.contains("far at (9, -0.5, 0)"), "not the tiles it came from: {s}");
    let put =
        |y: f32| format!("{walk} fn big_tick(g, me) {{ if tick() == 30 {{ let p = nearest(me, \"player\"); p.y = {y:.1}; }} }}");
    let s = story(&put(20.0), -9.0, "tap jump 33");
    assert!(s.contains("player was put in the air at tick 30 from (0, 19.99, 0): rose 0, crossed 0, landed on tile"), "{s}");
    let s = story(&put(2.0), -9.0, "");
    assert!(s.contains("was put in the air"), "a fall of 1.2 takes a while: {s}");
    let s = story("fn player_tick(g, me) { if pressed(\"jump\") { me.vy = leap(2); } }", -9.0, "tap jump 5");
    assert!(s.contains("player went up at tick 5 from (0, 0.81, 0): rose 2, crossed 0, landed on tile"), "{s}");
}

/// Without this an agent replays a route again and again to find out where it went.
#[test]
fn the_report_tells_where_the_keys_took_the_player() {
    let r = quick(JSON, RULES, Play { input: "hold right 30; wait 10; hold left 12; tap jump".into(), ..Play::default() });
    let line = r.story.iter().find(|l| l.starts_with("where it was")).unwrap();
    for place in ["by tick: 30 (0.5, ", ", 40 (0.5, ", ", 52 (-0.5, ", ", 53 (-0.5, "] {
        assert!(line.contains(place), "{place}: {line}");
    }

    // Nobody is anywhere after the player is gone, and one that comes later is another one.
    let rules = RULES.to_string()
        + "fn floor_tick(g, me) { let p = nearest(me, \"player\"); if tick() == 20 && p != () { remove(p); } if tick() == 50 && p == () { create(\"player\", 1, 3, 0); } }";
    let r =
        quick(JSON, &rules, Play { input: "hold right 10; wait 20; hold left 10; wait 30; tap right".into(), ..Play::default() });
    let line = r.story.iter().find(|l| l.starts_with("where it was")).unwrap();
    assert!(
        line.contains(": 10 (") && !line.contains("30 (") && !line.contains("40 (") && line.contains("a new one: 70 ("),
        "{line}"
    );
}

/// Every rule in the guides is read with the game of the main guide, so that none of them can go out of date.
#[test]
fn the_rules_in_the_other_guides_are_right() {
    let json = include_str!("../GUIDE.md").split("```json").nth(1).unwrap().split("```").next().unwrap();
    let extra = r#""kinds": { "eye": {}, "ghost": { "shape": "sphere .5", "body": "trigger" }, "bullet": { "shape": "sphere .1", "body": "trigger" }, "spring": { "shape": "box 1 1 1", "body": "trigger" },
        "guard": { "shape": "box 1 1 1", "body": "moving", "fields": { "speed": 2, "prey": null, "lost": 0, "state": "", "hp": 20, "x0": 0.0, "z0": 0.0 } },
        "lift": { "shape": "box 1 1 1", "body": "moving", "fields": { "up": false } },
        "shop": { "shape": "box 1 1 1", "body": "trigger", "fields": { "sells": "iron" } }, "bat": { "shape": "sphere .3", "body": "trigger", "fields": { "hp": 9 } },
        "sword": { "shape": "box 1 .1 .1", "body": "trigger", "fields": { "name": "iron" } }, "snake": { "shape": "box 1 .2 .2", "body": "trigger" },
        "door": { "shape": "box 1 2 1", "body": "trigger", "fields": { "inside": 0 } },"#;
    let player = r#""speed": 5, "hopping": false, "stood": true, "hp": 9, "bag": { "gold": 30 },"#;
    let json = json.replacen(r#""kinds": {"#, extra, 1).replacen(r#""speed": 5,"#, player, 1);
    let json = json.replacen(r#""sounds": {"#, r#""sounds": { "hop": "sine 300 .1", "bang": "noise .1", "land": "noise .1", "music": { "sound": "noise 1", "loop": true }, "engine": { "sound": "saw 70 .5", "loop": true },"#, 1);
    let json = json.replacen(r#""controls": {"#, r#""controls": { "fire": "Mouse", "dash": "E", "save": "K", "load": "L","#, 1);
    let game = r#""saved": ["coins", "reached", "x", "z"], "tables": { "swords": { "iron": { "damage": 5, "cost": 30 } } },
        "game": { "says": "", "dash": 0.0, "coins": 0, "reached": "cave", "x": 0.0, "z": 0.0, "one": "empty","#;
    let json = json.replacen(r#""game": {"#, game, 1);
    let mut found = 0;
    for guide in [include_str!("../guide/move.md"), include_str!("../guide/look.md"), include_str!("../guide/feel.md")] {
        for rules in guide.split("```").skip(1).step_by(2).filter(|b| b.trim_start().starts_with("fn ")) {
            // Those of a guard that senses and thinks belong to what the guide writes above them.
            let json = if rules.contains("fn guard_chase") {
                let guard = guide.split("\"guard\": { ..., \"senses\"").nth(1).unwrap().split("```").next().unwrap();
                let begin = json.find("\"guard\": {").unwrap();
                let end = begin + json[begin..].find('\n').unwrap();
                let guard =
                    format!("\"guard\": {{ \"shape\": \"box 1 1 1\", \"body\": \"moving\", \"senses\"{},", guard.trim_end());
                json.replacen(&json[begin..end], &guard.replace("\"hero\"", "\"player\""), 1)
            } else {
                json.clone()
            };
            check(&json, rules, &[]).unwrap_or_else(|e| panic!("{rules}: {e:#?}"));
            found += 1;
        }
    }
    assert_eq!(found, 15);
}

#[test]
fn the_scene_in_the_guide_is_right() {
    let json = include_str!("../guide/look.md").split("```json").nth(1).unwrap().split("```").next().unwrap();
    check(json, "", &[]).unwrap();
}

#[test]
fn the_large_world_in_the_guide_is_right() {
    let all: Vec<&str> = include_str!("../guide/world.md").split("```").collect();
    let said = check(all[1].trim_start_matches("json"), all[3], &[]).unwrap();
    assert!(!said.contains("found a place"), "{said}");
}

#[test]
fn the_physics_in_the_guide_is_right() {
    let main = include_str!("../GUIDE.md").split("```json").nth(1).unwrap().split("```").next().unwrap();
    let all: Vec<&str> = include_str!("../guide/physics.md").split("```").collect();
    let kinds = format!("\"kinds\": {{ {},", all[1].trim_start_matches("json"));
    check(&main.replacen("\"kinds\": {", &kinds, 1), all[3], &[]).unwrap_or_else(|e| panic!("{e:#?}"));
}

#[test]
fn mistakes_in_rules_say_where_and_what_to_write() {
    for (from, to, expected) in [
        (
            "coin_touch",
            "coin_tuoch",
            "game.rhai:11: nothing ever calls coin_tuoch: unknown rule \"coin_tuoch\", did you mean \"coin_touch\"?",
        ),
        ("g.score >= g.need", "g.scoer >= g.need", "game.rhai:16: unknown game field \"scoer\", did you mean \"score\"?"),
        ("me.turn += 3.0", "me.trun += 3.0", "game.rhai:8: unknown field on coin \"trun\", did you mean \"turn\"?"),
        ("sound(\"fall\")", "sound(\"fal\")", "game.rhai:4: unknown sound \"fal\", did you mean \"fall\"?"),
        ("held(\"right\")", "held(\"rihgt\")", "game.rhai:2: unknown control \"rihgt\", did you mean \"right\"?"),
        ("other.kind == \"player\"", "other.kind == \"plyer\"", "game.rhai:12: unknown kind \"plyer\", did you mean \"player\"?"),
        ("jump(me, \"jump\", me.jump)", "jump(me, \"jmp\", 2)", "game.rhai:3: unknown control \"jmp\", did you mean \"jump\"?"),
        ("remove(me)", "destroy(me)", "game.rhai:12: unknown function \"destroy\""),
        ("remove(me)", "remove()", "game.rhai:12: remove takes 1 values, not 0: write remove(me)"),
        ("lose(\"fell\")", "lose()", "game.rhai:4: lose takes 1 values, not 0: write lose(\"fell\")"),
        ("(g, me, other)", "(g, me)", "only a touch rule has it: fn coin_touch(g, me, other)"),
        ("coin_tick(g, me)", "coin_tick(g, me, other)", "write it as fn coin_tick(g, me)"),
        ("fn coin_tick(g, me) {", "let speed = 3;\nfn coin_tick(g, me) {", "only functions go at the top level"),
        ("me.turn += 3.0", "me.turn += speed", "a rule sees only its parameters"),
        ("jump(me, \"jump\", me.jump);", "if pressed(\"jump\") == 1 { me.vy = 8; }", "game.rhai:3: pressed is true or false"),
        (
            "jump(me, \"jump\", me.jump);",
            "if held(\"jump\") == true { me.vy = 8; }",
            "game.rhai:3: held(...) is 1 or 0, so write held(...) == 1",
        ),
        ("me.turn += 3.0", "me.turn += 3.0 ** 2", "write pow(x, 2)"),
        (
            "other.kind == \"player\"",
            "other == \"player\"",
            "game.rhai:12: other is a thing, not a text: write other.kind == \"player\"",
        ),
        ("other.kind == \"player\"", "other.kind in [\"plyer\", \"coin\"]", "unknown kind \"plyer\", did you mean \"player\"?"),
        ("me.turn += 3.0", "if me.grounded { me.turn += 3.0; }", "only a \"character\" has it, and coin is not one"),
        ("coin_tick", "coin_update", "nothing ever calls coin_update"),
        ("me.turn += 3.0;", "if me.turn > 9 { g.score == 1; }", "game.rhai:8: == only compares"),
        ("me.turn += 3.0", "me.turn = sin(PI)", "write PI()"),
        (
            "fn coin_tick(g, me) {",
            "fn hurt(who, n) { who.y -= n; }\nfn coin_tick(g, me) { me.hurt(1);",
            "write hurt(me, ...), not me.hurt(...)",
        ),
        ("coin_tick", "bat_tick", "nothing ever calls bat_tick"),
        ("g.score += 1;", "g.score += 1", "game.rhai:12: "),
    ] {
        let said = check(JSON, &edited(RULES, from, to), &plays()).expect_err(to).join("\n");
        assert!(said.contains(expected), "`{to}` should say `{expected}`, but says:\n{said}");
    }
}

#[test]
fn mistakes_while_running_say_when() {
    for (from, to, expected) in [
        ("me.turn += 3.0", "me.turn = 1.0 / (tick() - 5)", "(in coin_tick, tick 5)"),
        ("me.turn += 3.0", "me.turn = \"left\"", "game.rhai:8: cannot set \"turn\": needs a number"),
        ("me.turn += 3.0", "let s = \"ab\"; loop { s += s; }", "a text holds up to 10000 letters"),
        ("me.turn += 3.0", "let s = []; loop { s += [s, s]; }", "is too large"),
        ("me.turn += 3.0", "let s = #{}; for i in 0..99999 { s[`k${i}`] = i; }", "is too large"),
        (
            "fn coin_tick(g, me) {",
            "fn down(n) { down(n + 1); }\nfn coin_tick(g, me) { down(1);",
            "functions call each other more than 32 deep",
        ),
        ("me.turn += 3.0", "[].pad(9000000000000000000, 0)", "is too large"),
        ("me.turn += 3.0", "\"a\".pad(9000000000000000000, \"b\")", "is too large"),
        ("me.turn += 3.0", "blob(9000000000000000000)", "is too large"),
        (
            "me.turn += 3.0",
            "for i in 0..3000 { create(\"door\", 0, 0, 0); } loop { all(\"coin\"); count(\"coin\"); nearest(me, \"door\"); }",
            "never ends",
        ),
        ("me.turn += 3.0", "me[\"x\"] = 1.0", "is set with a dot, like me.x = 1"),
        ("me.turn += 3.0", "g.need = me", "not a thing"),
        ("me.turn += 3.0", "loop { print(\"hello\"); }", "this looks like a loop that never ends"),
        ("me.turn += 3.0", "loop { }", "this looks like a loop that never ends (in coin_tick, tick 0)"),
        (
            "me.turn += 3.0",
            "for i in 0..9999 { me.turn += 1; }",
            "over the limit of 20000 (budget.script in game.json) at tick 1",
        ),
        ("jump(me, \"jump\", me.jump);", "if held(\"jump\") { me.vy = 8; }", "write held(...) == 1"),
        ("jump(me, \"jump\", me.jump)", "jump(me, \"jump\", 0)", "a jump rises by 0.01 to 1000 units, not 0"),
        ("me.turn += 3.0", "jump(me, \"jump\", 1)", "only a \"character\" can jump, and coin is not one"),
    ] {
        let said = check(JSON, &edited(RULES, from, to), &plays()).expect_err(to).join("\n");
        assert!(said.contains(expected), "`{to}` should say `{expected}`, but says:\n{said}");
    }
}

#[test]
fn mistakes_in_the_game_file_say_where_and_what_to_write() {
    for (from, to, expected) in [
        ("\"glow\"", "\"glwo\"", "game.json: kinds.coin: unknown setting \"glwo\", did you mean \"glow\"?"),
        (
            "cylinder .3 .08",
            "cylindr .3 .08",
            "game.json: kinds.coin.shape: unknown shape \"cylindr\", did you mean \"cylinder\"?",
        ),
        ("capsule .4 1.6", "capsule .4", "kinds.player.shape"),
        ("box 6 1 4", "box 900 1 4", "each from 0.001 to 500"),
        ("\"body\": \"character\"", "\"body\": \"charcter\"", "did you mean \"character\"?"),
        ("\"kind\": \"coin\"", "\"kind\": \"cion\"", "game.json: levels.cave[3]: unknown kind \"cion\", did you mean \"coin\"?"),
        ("\"at\": [0, 1, 0]", "\"at\": [0, 1]", "game.json: levels.cave[3].at: must be [x, y, z]"),
        (
            "\"at\": [-2, 1, 0]",
            "\"at\": [-2, 0, 0]",
            "game.json: levels.cave: floor at (0, -0.5, 0) starts inside player at (-2, 0, 0)",
        ),
        ("\"at\": [-2, 1, 0]", "\"at\": [-2, 1, 0], \"sped\": 9", "did you mean \"speed\"?"),
        ("sine 880>1760 .15", "sin 880>1760 .15", "game.json: sounds.ping"),
        ("{score} /", "{scoer} /", "game.json: hud[0].text: unknown game field \"scoer\", did you mean \"score\"?"),
        ("\"first\": \"cave\"", "\"first\": \"cvae\"", "did you mean \"cave\"?"),
        ("\"left\": \"A\"", "\"left\": \"Lft\"", "game.json: controls.left: unknown key \"Lft\", did you mean \"Left\"?"),
        ("\"speed\": 5", "\"tag\": 5", "a word the rules language keeps for itself"),
        ("\"speed\": 5, ", "", "unknown field on player \"speed\""),
        ("\"door\": {", "\"coin\": {", "game.json:14: \"coin\" is here twice"),
        ("{ \"kind\": \"coin\", \"at\"", "{ \"kind\": \"coin\", \"at\": [0, 0, 0], \"at\"", "\"at\" is here twice"),
        ("{need}", "{need", "a { needs a } after the name"),
        ("[-1, 2, 1]", "[0, 0, 0]", "game.json: look.sun: is where the sunlight comes from"),
        ("\"left\": \"A\"", "\"left\": []", "game.json: controls.left: needs at least one key"),
        ("\"box 6 1 4\"", "[6, 1, 4]", "game.json: kinds.floor.shape: must be text, like \"box 1 1 1\""),
        ("#ff8a3d", "orange", "must be a color like \"#ff8a3d\""),
        ("\"draws\": 50", "\"draws\": 3", "4 kinds drawn at once, over the limit of 3 (budget.draws in game.json)"),
        ("\"script\": 20000", "\"script\": 9000000", "game.json: budget.script: must be a number from 1 to 500000"),
        ("\"name\"", "name", "game.json: not valid JSON"),
    ] {
        let said = check(&edited(JSON, from, to), RULES, &plays()).expect_err(to).join("\n");
        assert!(said.contains(expected), "`{to}` should say `{expected}`, but says:\n{said}");
    }
}

#[test]
fn mistakes_in_plays_say_what_to_write() {
    for (from, to, expected) in [
        ("tap jump", "tap jmp", "plays/win.json: `tap jmp 50`: unknown control \"jmp\", did you mean \"jump\"?"),
        ("score == 3", "scoer == 3", "plays/win.json: expect: `scoer == 3`: unknown name \"scoer\", did you mean \"score\"?"),
        ("score == 3", "player.yy > 3", "unknown field on player \"yy\""),
        ("score == 3", "win()", "a question can only look"),
        (
            "\"until\": \"over\", \"expect\": [\"won\", \"score == 3\"]",
            "\"seed\": 2",
            "plays/win.json: expect: this or \"until\" is needed",
        ),
        ("\"until\"", "\"untill\"", "plays/win.json: untill: unknown setting \"untill\", did you mean \"until\"?"),
    ] {
        let said = check(JSON, RULES, &[("win".into(), edited(WIN, from, to))]).expect_err(to).join("\n");
        assert!(said.contains(expected), "`{to}` should say `{expected}`, but says:\n{said}");
    }
}

#[test]
fn a_failed_play_shows_what_was_true_instead() {
    let game = Rc::new(Game::parse(JSON, RULES).unwrap());
    let wrong = Play {
        input: "hold right 0-1s".into(),
        until: vec!["score == 2".into()],
        expect: vec!["count(\"coin\") == 0".into(), "coin.y < 2".into(), "lost".into()],
        ticks: Some(100),
        ..Play::default()
    };
    let r = play(&game, &wrong).unwrap();
    let said = r.failures.join("\n");
    for expected in
        ["`score == 2` was never true by tick 100", "score is 1", "count(\"coin\") is 2", "coin.y is 2.6", "compare it"]
    {
        assert!(said.contains(expected), "no `{expected}` in:\n{said}");
    }
    let lost =
        play(&game, &Play { input: "hold left 0-1s; hold right 1s-5s".into(), ticks: Some(400), ..Play::default() }).unwrap();
    assert!(lost.result.contains("lost") && lost.end.contains("lost: fell"), "{lost:?}");
}

#[test]
fn a_play_points_out_what_is_usually_not_meant() {
    let wall = edited(JSON, "{ \"kind\": \"coin\", \"at\": [0, 1, 0] }", "{ \"kind\": \"floor\", \"at\": [4, 0.5, 0] }");
    let hole = edited(JSON, "\"at\": [-2, 1, 0]", "\"at\": [-9, -5, 0]");
    for (json, expected) in [(wall, "player did not move from tick"), (hole, "lost within the first second")] {
        let game = Rc::new(Game::parse(&json, RULES).unwrap());
        let r = play(&game, &Play { input: "hold right 0-3s".into(), ..Play::default() }).unwrap();
        assert!(r.notes.iter().any(|n| n.contains(expected)), "no `{expected}` in {:?}", r.notes);
    }
}

fn quick(json: &str, rules: &str, play_: Play) -> smolengine::run::Report {
    play(&Rc::new(Game::parse(json, rules).unwrap_or_else(|e| panic!("{e:?}"))), &play_).unwrap_or_else(|e| panic!("{e:?}"))
}

#[test]
fn a_play_fails_when_it_goes_over_a_budget() {
    let rules = edited(RULES, "me.turn += 3.0", "if tick() == 70 { for i in 0..30 { create(\"door\", 0, 0, 0); } }");
    let json = edited(JSON, "\"triangles\": 50000", "\"triangles\": 1000");
    let r = quick(&json, &rules, Play { ticks: Some(90), ..Play::default() });
    // Too many triangles only make it slow, so this is a warning.
    let says = |all: &[String]| all.iter().any(|n| n.contains("budget.triangles"));
    assert!(!says(&r.failures) && says(&r.notes), "{r:?}");
    // Asking `until` after each tick runs script too, and must not hide what the rules used.
    let rules = edited(RULES, "me.turn += 3.0", "if tick() == 70 { for i in 0..9999 { me.turn += 1; } }");
    let r = quick(JSON, &rules, Play { until: vec!["over".into()], ticks: Some(90), ..Play::default() });
    assert!(r.failures.iter().any(|f| f.contains("budget.script") && f.contains("tick 71")), "{r:?}");
    let r = quick(JSON, RULES, Play::parse("win", WIN).unwrap());
    assert!(r.failures.is_empty() && r.script > 20, "{r:?}");
}

#[test]
fn until_waits_for_a_thing_that_comes_later() {
    let rules = edited(RULES, "me.turn += 3.0", "if tick() == 50 && count(\"door\") == 0 { create(\"door\", 0, 9, 0); }");
    let json = edited(JSON, "{ \"kind\": \"door\"", "{ \"kind\": \"coin\"");
    let until = |text: &str| Play { until: vec![text.into()], ticks: Some(90), ..Play::default() };
    let r = quick(&json, &rules, until("door.y > 4"));
    assert!(r.failures.is_empty() && r.result.contains("tick 51"), "{r:?}");
    let r = quick(&json, &rules, until("level == \"cave\" && score == 0"));
    assert!(r.failures.is_empty() && r.result.contains("tick 1 "), "{r:?}");
    let r = quick(&json, &rules, until("door.y > 40"));
    assert!(r.failures[0].contains("never true by tick 90 (1.5 s): door.y is 9"), "{r:?}");
    let r = quick(&json, RULES, until("door.y > 4"));
    assert!(r.failures[0].contains("door.y is nothing, no such thing is there"), "{r:?}");
}

#[test]
fn a_report_says_everything_that_matters_and_not_more() {
    // Restarting the same level is told, and only the first character is followed.
    let rules = edited(RULES, "me.turn += 3.0", "if tick() % 20 == 5 { level(\"cave\"); } print(tick())");
    let guard = "{ \"kind\": \"player\", \"at\": [2, 9, 0] }, { \"kind\": \"coin\"";
    let json = JSON.replacen("{ \"kind\": \"coin\"", guard, 1);
    let r = quick(&json, &rules, Play { input: "hold right 0-1s".into(), ticks: Some(60), ..Play::default() });
    let said = r.story.join("\n");
    assert!(said.contains("level \"cave\" at tick 5, 25, 45"), "{said}");
    assert_eq!(said.matches("player went from").count(), 1, "{said}");
    // The first and the last lines that were printed, not the middle.
    assert!(said.contains("printed at tick 0: 0") && said.contains("printed at tick 59: 59"), "{said}");
    assert!(said.contains("more printed lines"), "{said}");
    // Only so much is kept, and the report says so.
    let r = quick(
        JSON,
        &edited(RULES, "me.turn += 3.0", "for i in 0..400 { burst(me); }"),
        Play { ticks: Some(99), ..Play::default() },
    );
    assert!(r.notes.iter().any(|n| n.contains("later sounds and prints are missing")), "{:?}", r.notes);
    // Keys after the last tick do nothing.
    let r = quick(JSON, RULES, Play { input: "hold right 0-3s".into(), ticks: Some(60), ..Play::default() });
    assert!(r.notes.iter().any(|n| n.contains("the keys go on to tick 180")), "{:?}", r.notes);
}

#[test]
fn check_points_out_a_level_that_wins_itself() {
    let said = check(JSON, &edited(RULES, "me.turn += 3.0", "win()"), &plays()).unwrap();
    assert!(said.contains("note: level \"cave\": won without any keys"), "{said}");
}

/// Refusing a rule that is right would be worse than missing one that is wrong.
#[test]
fn ordinary_rules_are_not_refused() {
    let rules = r#"
        fn is_low(c) { c.y < 1.0 }
        fn not_used_yet(a) { a + 1 }
        fn heal(n) { this.jump += n; }
        fn far(a, b) { distance(a, b) > 3.0 }
        fn best(list) { let top = (); for t in list { if top == () || t.x > top.x { top = t; } } top }
        fn player_start(g, me) { me.speed = 3; }
        fn player_tick(g, me) {
          let d = #{ dx: 1, list: [1, 2, 3] };
          d.extra = d.dx + d.list.len();
          me.vx = (held("right") - held("left")) * me.speed;
          me.heal(0);
          let coins = all("coin").filter(|c| c.y > 1.5);
          for c in coins { if far(me, c) { c.turn += 1; } }
          let b = best(all("coin"));
          if b != () && b.kind == "coin" { b.turn = min(b.turn, 90); }
          let n = nearest(me, "coin");
          if n != () && distance(me, n) < 0.5 { print(`near ${n.x} at ${tick()}`); }
          switch g.score { 0 => (), 1 | 2 => { me.jump = 9; } _ => win() }
          let s = "a,b".split(","); if s.len() != 2 || s[0] != "a" { lose("text"); }
          me.turn = to_degrees(atan(1, 1)) + pow(2, 3) + max(1, 2.5) + abs(-1) + sqrt(4) + (7 % 4) + round(2.4);
          let nested = [#{ kind: "boss", pos: #{ q: 1 } }];
          if nested[0].kind == "boss" && nested[0].pos.q == 1 { d.b = 2; }
          try { throw "odd"; } catch (e) { print(e); }
          let same = d.b == 2;
          if floor(3) + round(2) == 5 && (d.b == 2) == same { d.b = 3; }
          for me in all("coin") { me.turn += 0; me.y += 0; }
          let low = all("coin").filter(Fn("is_low")).len();
          if "coin" in ["coin", "bat"] && type_of(me.x) == "f64" { g.score += 0; }
        }
        fn coin_touch(g, me, other) { if other.kind == "player" && other.jump > 0 { g.score += 1; me.remove(); } }"#;
    check(JSON, rules, &plays()).unwrap_or_else(|e| panic!("{e:#?}"));
}

#[test]
fn a_fraction_field_stays_a_fraction() {
    let json = edited(JSON, "\"speed\": 5", "\"speed\": 5.0");
    let rules = "fn player_tick(g, me) { me.speed = 3; if me.speed / 2 == 1.5 { win(); } }";
    let r = play(&Rc::new(Game::parse(&json, rules).unwrap()), &Play::default()).unwrap();
    assert!(r.result.starts_with("won"), "{}", r.result);
}

/// A play must end the same way on every computer, so these numbers hold on Mac, Linux and the web alike.
/// They change when the physics or the sample games change: then check a second system before writing the new ones.
#[test]
fn every_computer_ends_in_the_same_world() {
    let busy = (include_str!("busy/game.json"), include_str!("busy/game.rhai"), include_str!("busy/plays/long.json"));
    for ((json, rules, text), hash) in [((JSON, RULES, WIN), 0xdbfb_67b1_058d_89fd), (busy, 0x9ad7_f92c_88aa_8afa)] {
        let game = Rc::new(Game::parse(json, rules).unwrap());
        let r = play(&game, &Play::parse("play", text).unwrap()).unwrap();
        assert_eq!((r.hash, &r.failures), (hash, &Vec::new()), "{:016x}", r.hash);
    }
}
