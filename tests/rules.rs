//! Ways around walls, sight, timers, lists, and things that other things remember.
use smolengine::play::Inputs;
use smolengine::sim::{Sim, What};
use smolengine::world::{Game, Value};
use std::rc::Rc;

/// Fields are kept in the order of their names.
const BAG: usize = 0;
const N: usize = 2;

fn open(kinds: &str, things: &str, rules: &str) -> Result<Sim, Vec<String>> {
    let json = format!(
        r#"{{ "smolengine": 1, "name": "test", "controls": {{ "up": "W" }}, "game": {{ "n": 0, "bag": [], "best": null }},
        "kinds": {{ "floor": {{ "shape": "box 60 1 60", "body": "fixed" }}, "wall": {{ "shape": "box 20 3 1", "body": "fixed" }},
          "side": {{ "shape": "box 1 3 20", "body": "fixed" }}, "ramp": {{ "shape": "wedge 4 2 6", "body": "fixed" }},
          "block": {{ "shape": "box 6 2 6", "body": "fixed" }}, "flag": {{}},
          "hero": {{ "shape": "capsule .4 1.6", "body": "character", "fields": {{ "goal": null, "names": ["a", 2], "time": 0 }} }}{kinds} }},
        "levels": {{ "one": [ {{ "kind": "floor", "at": [0, -0.5, 0] }}, {things} ] }} }}"#
    );
    Sim::new(&Rc::new(Game::parse(&json, rules)?), 1, 0)
}

fn sim(things: &str, rules: &str) -> Sim {
    open("", things, rules).unwrap_or_else(|e| panic!("{e:#?}"))
}

fn run(s: &Sim, ticks: u32) {
    for _ in 0..ticks {
        s.step(Inputs::parse("", &[]).unwrap().keys(0)).unwrap();
    }
}

const ROUTE: &str = r#"fn hero_tick(g, me) { if tick() > 0 { g.n = if route(me, nearest(me, "flag"), 5) { 1 } else { 0 }; } }"#;

/// How near the hero (the second thing) comes to the flag (the third), and the answer of `route`.
fn arrives(things: &str, ticks: u32) -> (f32, String) {
    let s = sim(things, ROUTE);
    run(&s, ticks);
    let w = s.world();
    (w.distance(1, 2), w.game[N].to_string())
}

#[test]
fn a_way_leads_around_walls_and_up_ramps() {
    let both = r#"{ "kind": "hero", "at": [0, 0.8, 8] }, { "kind": "flag", "at": [0, 0.8, -8] }"#;
    let (far, found) = arrives(&format!(r#"{both}, {{ "kind": "wall", "at": [0, 1.5, 0] }}"#), 420);
    assert!(far < 0.3 && found == "1", "around a wall: {far} {found}");
    // A room that is open only on the side that looks away.
    let room = r#"{ "kind": "wall", "at": [0, 1.5, 0] }, { "kind": "side", "at": [-10, 1.5, -10] }, { "kind": "side", "at": [10, 1.5, -10] }"#;
    let (far, found) = arrives(&format!("{both}, {room}"), 720);
    assert!(far < 0.3 && found == "1", "into a room: {far} {found}");
    // Up a ramp at the back of a block.
    let up = r#"{ "kind": "hero", "at": [0, 0.8, 9] }, { "kind": "flag", "at": [0, 2.8, 0] },
        { "kind": "block", "at": [0, 1, 0] }, { "kind": "ramp", "at": [0, 1, -6], "turn": 180 }"#;
    let (far, found) = arrives(up, 600);
    assert!(far < 0.4 && found == "1", "up a ramp: {far} {found}");
    // Under a bridge, which it must not take for the ground.
    let under = r#"{ "kind": "hero", "at": [0, 0.8, 12] }, { "kind": "flag", "at": [0, 0.8, -12] }, { "kind": "wall", "at": [0, 4, 0] },
        { "kind": "side", "at": [-10.5, 1.5, 0] }, { "kind": "side", "at": [10.5, 1.5, 0] }"#;
    let (far, found) = arrives(under, 330);
    assert!(far < 0.3 && found == "1", "under a bridge: {far} {found}");
}

#[test]
fn without_a_way_it_goes_as_near_as_it_can() {
    let shut = r#"{ "kind": "hero", "at": [0, 0.8, 8] }, { "kind": "flag", "at": [0, 0.8, -8] }, { "kind": "wall", "at": [0, 1.5, 0] },
        { "kind": "side", "at": [-10, 1.5, -10] }, { "kind": "side", "at": [10, 1.5, -10] }, { "kind": "wall", "at": [0, 1.5, -20] }"#;
    let s = sim(shut, ROUTE);
    run(&s, 300);
    let (at, found) = (s.world().things[1].at, s.world().game[N].to_string());
    assert!(found == "0" && at[2] < 2.0 && at[2] > 0.5, "{at:?} {found}");
    let then = s.snapshot();
    run(&s, 100);
    let hash = s.world().hash();
    s.restore(&then);
    run(&s, 100);
    assert_eq!(s.world().hash(), hash);
}

#[test]
fn nobody_walks_off_an_edge_to_get_there() {
    let edge = r#"{ "kind": "hero", "at": [0, 0.8, 28] }, { "kind": "flag", "at": [0, 0.8, 40] }"#;
    let s = sim(edge, ROUTE);
    run(&s, 300);
    assert!(s.world().things[1].at[1] > 0.7);
}

#[test]
fn a_crowd_takes_turns_to_look_for_a_way() {
    let walls = r#"{ "kind": "wall", "at": [0, 1.5, 4] }, { "kind": "side", "at": [-10, 1.5, -6] }, { "kind": "side", "at": [10, 1.5, -6] }"#;
    let heroes: Vec<String> =
        (0..40).map(|i| format!(r#", {{ "kind": "hero", "at": [{}, 0.8, {}] }}"#, i % 10 * 2 - 9, i / 10 * 2 + 8)).collect();
    let things = format!(r#"{{ "kind": "flag", "at": [0, 0.8, 0] }}, {walls}{}"#, heroes.concat());
    let s = sim(&things, r#"fn hero_tick(g, me) { route(me, nearest(me, "flag"), 6); }"#);
    let mut most = 0;
    for _ in 0..800 {
        run(&s, 1);
        most = most.max(s.shared.steps.get());
    }
    assert!(most < 40_000, "{most} steps in one tick");
    let w = s.world();
    let inside = w.things.iter().filter(|t| t.at[2] < 3.5 && t.at[0].abs() < 9.5 && t.at[2] > -16.0).count();
    assert!(inside >= 38, "only {inside} came in");
}

#[test]
fn a_patrol_goes_around_the_wall_from_place_to_place() {
    let things = r#"{ "kind": "hero", "at": [0, 0.8, 8] }, { "kind": "wall", "at": [0, 1.5, 0] }"#;
    // The bag holds which end it goes to, and how often it passed the end of the wall.
    let rules = r#"fn hero_start(g, me) { g.bag = [0, 0]; }
      fn hero_tick(g, me) {
        let to = if g.bag[0] == 0 { -4 } else { 4 };
        if !route(me, 0, 0, to, 6) { g.n = -100; }
        if abs(me.z) < 0.06 && abs(me.x) > 10 { g.bag[1] += 1; }
        if abs(me.z - to) < 0.3 && abs(me.x) < 0.3 { g.n += 1; g.bag[0] = 1 - g.bag[0]; }
      }"#;
    let s = sim(things, rules);
    run(&s, 900);
    let w = s.world();
    assert!(w.game[N].to_string().parse::<i32>().unwrap() >= 3, "{} ends, at {:?}", w.game[N], w.things[1].at);
    assert_ne!(w.game[BAG].to_string().split(", ").nth(1), Some("0"), "not through the wall");
}

#[test]
fn things_are_told_hear_noises_and_have_states() {
    let kinds = r#", "bomb": {}, "bat": { "fields": { "hp": 9, "state": "nap", "from": 0.0 } }"#;
    let things =
        r#"{ "kind": "bomb", "at": [3, 0, 0] }, { "kind": "bat", "at": [1, 0, 0] }, { "kind": "bat", "at": [-9, 0, 0] }"#;
    let rules = r#"
        fn bomb_tick(g, me) {
          if tick() == 5 { noise(me, 8); remove(me); }
          if tick() == 2 { for other in around(me, 50) { tell(other, "hurt", 4); } tell(nearest(me, "bat"), "ping"); }
        }
        fn bat_hurt(g, me, n) { me.hp -= n; }
        fn bat_ping(g, me) { g.n += 1; tell(me, "ping"); }
        fn bat_nap(g, me) { me.y += 1; }
        fn bat_hear(g, me, other) { me.from = other.x; me.state = "hunt"; }
        fn bat_hunt(g, me) { me.x += 1; }"#;
    let s = open(kinds, things, rules).unwrap_or_else(|e| panic!("{e:#?}"));
    run(&s, 10);
    let then = s.snapshot();
    run(&s, 10);
    let hash = s.world().hash();
    s.restore(&then);
    run(&s, 10);
    assert_eq!(s.world().hash(), hash);
    let w = s.world();
    let bat = |i: usize| (w.things[i].fields.iter().map(|f| f.to_string()).collect::<Vec<_>>().join(" "), w.things[i].at);
    // From the seventh tick on it hunts. The noise still had a place, although the bomb was gone.
    assert_eq!(bat(1), ("3 5 hunt".into(), [15.0, 6.0, 0.0]));
    assert_eq!(bat(2), ("0 5 nap".into(), [-9.0, 20.0, 0.0]));
    assert_eq!(w.game[N].to_string(), "18", "who tells itself something hears it once in each tick");
}

#[test]
fn sight_ends_at_walls_and_at_the_side() {
    let things = r#"{ "kind": "hero", "at": [0, 0.8, 8] }, { "kind": "flag", "at": [0, 0.8, 2] }, { "kind": "wall", "at": [0, 1.5, 0] }, { "kind": "flag", "at": [0, 0.8, -8] }"#;
    let rules = r#"fn hero_tick(g, me) {
        let all = all("flag");
        g.bag = [sees(me, all[0]), sees(me, all[1]), sees(me, all[0], 90)];
        me.turn += 180;
    }"#;
    let s = sim(things, rules);
    run(&s, 1);
    assert_eq!(s.world().game[BAG].to_string(), "true, false, false", "it looks the other way");
    run(&s, 1);
    assert_eq!(s.world().game[BAG].to_string(), "true, false, true");
}

#[test]
fn probes_measure_and_a_look_around_sorts() {
    let things = r#"{ "kind": "hero", "at": [0, 3, 0] }, { "kind": "flag", "at": [5, 3, 0] }, { "kind": "flag", "at": [-2, 3, 0] },
        { "kind": "flag", "at": [9, 3, 0] }, { "kind": "ramp", "at": [0, 1, -8] }, { "kind": "flag", "at": [2, 3, 0] }"#;
    let rules = r#"fn hero_start(g, me) {
        let down = probe(me, 0, -9, 0);
        let slope = probe(me, 0, -4, -8);
        g.bag = [down.thing.kind, down.y, down.distance, down.normal.y, probe(me, 0, 9, 0) == (), slope.thing.kind, slope.normal.z > 0.1];
        for f in around(me, 6, "flag") { g.bag.push(f.x); }
        g.n = around(me, 2.5).len();
    }"#;
    let s = sim(things, rules);
    run(&s, 1);
    let bag = s.world().game[BAG].to_string();
    assert_eq!(bag, "floor, 0, 3, 1, true, ramp, true, -2, 2, 5", "of two that are equally close, the older one is first");
    assert_eq!(s.world().game[N].to_string(), "2");
    let asked = s.rules.question("around(hero, 6, \"flag\").len() == 3 && probe(hero, 0, -9, 0).distance > 2").unwrap();
    assert!(s.rules.is_true(&asked).unwrap());
}

#[test]
fn timers_lists_and_kept_things() {
    let things =
        r#"{ "kind": "hero", "at": [0, 0.8, 0] }, { "kind": "flag", "at": [1, 0, 0] }, { "kind": "flag", "at": [5, 0, 0] }"#;
    let rules = r#"
        fn hero_start(g, me) { me.goal = nearest(me, "flag"); g.best = me; after(me, 1, "late"); me.names.push("key"); }
        fn hero_tick(g, me) {
          if every(0.5) { me.time += 1; }
          if me.names.contains("key") && tick() == 30 { me.names.remove(0); g.bag.push(me.goal); }
          if me.goal != () && me.goal.x == 1.0 && tick() == 40 { remove(me.goal); }
        }
        fn hero_late(g, me) { g.n = tick(); if me.goal == () { g.n += 1000; } after(me, 0.1, "late"); }"#;
    let s = sim(things, rules);
    run(&s, 31);
    assert_eq!(s.world().game[BAG].to_string(), "a thing");
    assert_eq!(s.world().things[1].fields[1].to_string(), "2, key");
    run(&s, 30);
    assert_eq!(s.world().game[N].to_string(), "1060", "after a second, and by then the flag is gone");
    let then = s.snapshot();
    run(&s, 6);
    assert_eq!(s.world().game[N].to_string(), "1066", "and again");
    assert_eq!(s.world().things[1].fields[2].to_string(), "3", "at 0, 30 and 60");
    let hash = s.world().hash();
    s.restore(&then);
    run(&s, 6);
    assert_eq!(s.world().hash(), hash);
}

#[test]
fn mistakes_say_what_to_write() {
    let hero = r#"{ "kind": "hero", "at": [0, 0.8, 0] }"#;
    let wrong = |body: &str, says: &str| {
        let said = open("", hero, &format!("fn hero_tick(g, me) {{ {body} }}"));
        let said = said.and_then(|s| s.step(Inputs::parse("", &[]).unwrap().keys(0)).map_err(|e| vec![e]));
        let said = said.err().unwrap_or_default().join("\n");
        assert!(said.contains(says), "`{body}` says \"{said}\", not \"{says}\"");
    };
    wrong(r#"after(me, 1, "boom");"#, "no rule has this name: write one like fn block_boom(g, me)");
    wrong("me.time = me;", "declare it as null to keep one");
    wrong("me.goal = 3;", "it holds a thing, not a number");
    wrong("let l = []; l.pad(300, 1); me.names = l;", "a list in a field holds up to 200");
    wrong("me.names = [[1]];", "no other lists");
    wrong("me.time = ();", "it holds a number, not nothing");
    wrong("while true { after(me, 1, \"late\"); } } fn hero_late(g, me) {", "already wait for their time");
    wrong("let a = probe(me, 0, -2, 0).normel;", "normel");
    wrong("around(me, 5, \"flog\");", "did you mean \"flag\"?");
    wrong("around(me, -1);", "around takes a number from 0");
    wrong(r#"tell(me, "hit", 3);"#, "no rule has this name: write one like fn block_hit(g, me, value)");
    wrong(r#"tell(me, "hit", 3); } fn hero_hit(g, me) {"#, "needs the rule fn hero_hit(g, me, value)");
    wrong("noise(me, 5); } fn hero_hear(g, me) {", "write it as fn hero_hear(g, me, other)");
    wrong("route(me, 3);", "write route(me, other, 3) or route(me, x, y, z, 3)");
    let states = |rules: &str| {
        let bat = r#", "bat": { "fields": { "state": "nap" } }"#;
        let said = open(bat, r#"{ "kind": "bat", "at": [0, 0, 0] }"#, rules);
        let said = said.and_then(|s| s.step(Inputs::parse("", &[]).unwrap().keys(0)).map_err(|e| vec![e]));
        said.err().unwrap_or_default().join("\n")
    };
    let typo = states("fn bat_nap(g, me) {} fn bat_hnut(g, me) {}");
    assert!(typo.contains("nothing ever calls bat_hnut"), "{typo}");
    let typo = states(r#"fn bat_nap(g, me) {} fn bat_tick(g, me) { me.state = "hnut"; }"#);
    assert!(typo.contains("needs the rule fn bat_hnut(g, me)"), "{typo}");
    // Games that call such functions themselves go on as before.
    assert_eq!(states(r#"fn bat_tick(g, me) { bat_nap(g, me); me.state = "other"; } fn bat_nap(g, me) {}"#), "");
    wrong("every(0);", "every takes a number from 0.01");
    let long = r#"let l = []; l.pad(200, "0123456789"); me.names = l;"#;
    wrong(long, "has 2000 letters");
}

/// A game with maps in its fields, and a table. What the rule printed.
fn shop(rule: &str) -> Result<(Sim, String), String> {
    let json = r##"{ "smolengine": 1, "name": "T", "game": { "bag": { "gold": 3 }, "last": "", "waves": [] }, "saved": ["bag", "waves"],
        "tables": { "swords": { "iron": { "damage": 5, "name": "Iron", "tags": ["old", "sharp"] }, "gold": { "damage": 2.5 } },
          "waves": [{ "bat": 3 }, { "bat": 5, "boss": true }], "map": [[1, 2], [3, 4]], "fists": 1 },
        "kinds": { "hero": { "body": "none", "fields": { "worn": {}, "friend": { "who": null, "since": { "day": 1 } } } } },
        "hud": [{ "text": "{bag}" }], "levels": { "l": [{ "kind": "hero", "at": [0, 0, 0], "worn": { "head": "hat" } }] } }"##;
    let game = Game::parse(json, &format!("fn hero_tick(g, me) {{ {rule} }}")).map_err(|e| e.join("\n"))?;
    let s = Sim::new(&Rc::new(game), 1, 0).map_err(|e| e.join("\n"))?;
    s.step(Inputs::parse("", &[]).unwrap().keys(0))?;
    let events = s.shared.events.take();
    let said = events.iter().filter_map(|e| if let What::Print(t) = &e.what { Some(t.as_str()) } else { None });
    let said = said.collect::<Vec<_>>().join("|");
    Ok((s, said))
}

#[test]
fn fields_hold_maps_and_tables_are_read() {
    let says = |rule: &str, says: &str| match shop(rule) {
        Ok((_, said)) => assert_eq!(said, says, "{rule}"),
        Err(said) => assert!(said.contains(says), "`{rule}` says \"{said}\", not \"{says}\""),
    };
    // Maps: what is in them, something new, and maps in maps and lists.
    let (s, _) = shop(
        r#"g.bag.gold += 2; g.bag["key"] = true; g.bag.bow = #{ arrows: 7 }; g.bag.bow.arrows -= 1; if "key" in g.bag { me.worn.feet = "boots"; }
        me.friend.who = me; me.friend.since.day += 1; g.waves.push(#{ bats: 2 }); g.waves[0].bats += 1; g.bag.remove("none");"#,
    )
    .unwrap();
    let values = |w: &[Value]| w.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" / ");
    assert_eq!(values(&s.world().game), "bow arrows 6, gold 5, key true /  / bats 3");
    assert_eq!(values(&s.world().things[0].fields), "since day 2, who a thing / feet boots, head hat");
    assert!(s.rules.is_true(&s.rules.question("bag.bow.arrows == 6 && hero.worn.head == \"hat\"").unwrap()).unwrap());
    let kept = smolengine::saved::text(&s.shared.game, &s.world().game);
    assert_eq!(kept, r#"{"bag":{"bow":{"arrows":6},"gold":5,"key":true},"waves":[{"bats":3}]}"#);
    let (again, _) = shop("").unwrap();
    assert_eq!(again.put(&kept), Vec::<String>::new());
    assert_eq!(again.world().game, s.world().game);
    let was = s.world().hash();
    s.shared.world.borrow_mut().game[0] = again.shared.game.fields[0].1.clone();
    assert_ne!(s.world().hash(), was);
    says("print(g.bag.silver);", "silver");
    says("if g.bag.get(\"silver\") == () { print(g.bag.len()); }", "1");
    says("g.bag = 3;", "it holds a map, not a number");
    // What is in a list of maps has its own names too, without any map in the rules or the tables.
    let json = r#"{ "smolengine": 1, "name": "T", "game": { "bag": [{ "title": "Rope", "count": 2 }], "chosen": 0 },
        "kinds": { "hero": { "body": "none" } }, "levels": { "l": [{ "kind": "hero", "at": [0, 0, 0] }] } }"#;
    Game::parse(json, "fn hero_tick(g, me) { g.bag[g.chosen].count -= 1; }").unwrap();
    says("g.last = #{ a: 1 };", "it holds text, not a map");
    says("g.bag.a = #{ b: #{ c: #{ d: 1 } } };", "a map in a field holds up to 200 values, in all, and can be 3 deep");
    says("for i in 0..201 { g.bag[`n${i}`] = i; }", "a map in a field holds up to 200 values");
    says("g.bag.a = [1, [2]];", "no other lists directly");
    says("g.bag.gold = 1.0 / 0.0;", "not finite");
    // Tables.
    says("let t = tables().swords; print(t.iron.damage + t[\"gold\"].damage);", "7.5");
    says("print(tables().swords.iron.tags.len()); print(tables().swords.len()); print(tables().fists);", "2|2|1");
    says("for name in tables().swords.keys() { print(name + \" \" + tables().swords[name].damage); }", "gold 2.5|iron 5");
    says("for s in tables().swords.values() { print(s.damage); }", "2.5|5");
    says("for w in tables().waves { print(w.bat); } print(tables().map[1][0]); print(tables().waves[1].boss);", "3|5|3|true");
    says("print(\"iron\" in tables().swords); print(tables().swords.get(\"wood\") == ());", "true|true");
    says("g.bag = tables().swords.iron; g.bag.damage += 1; print(g.bag.damage); print(tables().swords.iron.damage);", "6|5");
    says("let t = tables(); t.swords.iron.damage = 50;", "tables can only be read");
    says("tables().waves.push(1);", "tables can only be read");
    says("print(tables().sword.iron.damage);", "did you mean \"swords\"?");
    says("if tick() > 9 { print(tables().swords.irom.damage); }", "did you mean \"iron\"?");
    says("if tick() > 9 { print(tables().swords.iron.damige); }", "did you mean \"damage\"?");
    says("let n = \"wood\"; print(tables().swords[n].damage);", "row \"wood\"");
}

#[test]
fn waits_and_effects_end_by_themselves() {
    let rules = r#"
        fn hero_tick(g, me) {
            if ready(me, "dash", 0.5) { g.bag.push(tick()); effect(me, "dash", 0.1); }
            if left(me, "dash") > 0 { g.n += 1; }
            if tick() == 0 { effect(me, "poison", 1, 3); effect(me, "slow", 1); }
            if tick() == 30 { effect(me, "poison", 1, 3); effect(me, "slow", 0.1); }
            if tick() == 31 { for i in 0..5 { effect(me, "poison", 1, 3); } }
            if [0, 29, 30, 31, 60, 89, 90, 91].contains(tick()) { print(`${tick()} ${stacks(me, "poison")} ${left(me, "poison").round().to_int()} ${stacks(me, "slow")}`); }
            if tick() == 100 { effect(me, "slow", 9); effect(me, "slow", 0); print(left(me, "slow") == 0); print(cooldown(me, "dash")); }
            if tick() == 110 { remove(me); }
        }"#;
    let s = sim(r#"{ "kind": "hero", "at": [0, 0.8, 0] }"#, rules);
    run(&s, 101);
    let events = s.shared.events.take();
    let said: Vec<String> = events.into_iter().filter_map(|e| if let What::Print(t) = e.what { Some(t) } else { None }).collect();
    let want = ["0 1 1 1", "29 1 1 1", "30 2 1 1", "31 3 1 1", "60 3 1 0", "89 3 0 0", "90 3 0 0", "91 0 0 0", "true"];
    assert_eq!((&said[..9], &said[9][..5]), (&want.map(String::from)[..], "0.333"), "{said:?}");
    assert_eq!(s.world().game[BAG].to_string(), "0, 30, 60, 90");
    assert_eq!(s.world().game[N].to_string(), "24", "six ticks for each dash");
    assert!(s.rules.is_true(&s.rules.question("left(hero, \"dash\") == 0 && cooldown(hero, \"dash\") > 0.3").unwrap()).unwrap());
    let then = s.snapshot();
    run(&s, 9);
    let hash = s.world().hash();
    s.restore(&then);
    assert_ne!(s.world().hash(), hash);
    run(&s, 9);
    assert_eq!(s.world().hash(), hash);
    run(&s, 5);
    let wrong = |body: &str, says: &str| {
        let said = open("", r#"{ "kind": "hero", "at": [0, 0.8, 0] }"#, &format!("fn hero_tick(g, me) {{ {body} }}"));
        let said = said.and_then(|s| s.step(Inputs::parse("", &[]).unwrap().keys(0)).map_err(|e| vec![e]));
        let said = said.err().unwrap_or_default().join("\n");
        assert!(said.contains(says) && said.is_empty() == says.is_empty(), "`{body}` says \"{said}\", not \"{says}\"");
    };
    wrong(r#"effect(me, "slow", 3); if left(me, "slwo") > 0 { }"#, "did you mean \"slow\"?");
    wrong(r#"if ready(me, "slow", 3) { } if left(me, "slow") > 0 { }"#, "no effect(...) begins this");
    wrong(r#"let n = "slow"; effect(me, n, 3); if left(me, "slow") > 0 { }"#, "");
    wrong(r#"ready(me, "a", -1);"#, "takes a number from 0.01");
    wrong(r#"let n = ""; for i in 0..200 { n += "x"; } ready(me, n, 3); if ready(me, n, 3) { throw "twice"; }"#, "");
    wrong(r#"effect(me, "a", 3, 1000);"#, "stacks from 1 to 100");
    wrong(r#"effect(me, "a", 0.0 / 0.0);"#, "not finite");
    wrong(r#"ready(me, "a");"#, "write ready(me, \"dash\", 2)");
    wrong("for i in 0..20000 { effect(me, `${i}`, 9); }", "already 10000 effects");
}
