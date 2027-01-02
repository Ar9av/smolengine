//! Every game in this repository: it checks without a mistake, one play wins, another loses, and a broken rule is noticed.
use smolengine::run::{Play, check_game, play};
use smolengine::world::Game;
use std::{fs, rc::Rc};

/// A mistake for each game that an agent could make, and that a winning play must notice.
const BREAK: [(&str, &str, &str); 12] = [
    ("biplane", "g.far >= g.goal", "g.far >= g.goal * 2"),
    ("blocks", "g.lines += 1", "g.lines += 0"),
    ("lanes", "me.lane = to;", "me.lane = 0;"),
    ("last-light", "jump(me, \"jump\", me.jump)", "jump(me, \"jump\", 0.3)"),
    ("marble", "x * me.top", "-x * me.top"),
    ("moth-watch", "g.caught += 1", "g.caught += 0"),
    ("pier", "x * me.top", "-x * me.top"),
    ("starter", "score += 1", "score += 0"),
    ("stroll", "g.greeted += 1", "g.greeted += 0"),
    ("topple", "* me.power;", "* 5;"),
    ("two-friends", "me.low + 3", "me.low + 0.5"),
    ("valley-run", "g.lit += 1", "g.lit += 0"),
];

#[test]
fn every_game_is_won_lost_and_breaks_loudly() {
    let mut names: Vec<String> = fs::read_dir("games")
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| !n.starts_with('.'))
        .collect();
    names.sort();
    assert_eq!(names, BREAK.map(|b| b.0));
    std::thread::scope(|s| {
        for (name, from, to) in BREAK {
            s.spawn(move || {
                let read = |f: &str| fs::read_to_string(format!("games/{name}/{f}")).unwrap();
                let (json, rules) = (read("game.json"), read("game.rhai"));
                let load = |f: &str| fs::read(format!("games/{name}/{f}")).map_err(|e| e.to_string());
                let open = |rules: &str| Rc::new(Game::open(&json, rules, &load).unwrap());
                let game = open(&rules);
                let plays = ["win", "lose"].map(|p| (p.to_string(), read(&format!("plays/{p}.json"))));
                let said = check_game(&game, &plays).unwrap().to_string();
                // Which movements a model has, how steep hills are, or what is kept, is no mistake.
                let fine = ["idle is", "can be walked on", "kept for the next game"];
                let bad = |l: &str| l.starts_with("note:") && !fine.iter().any(|f| l.contains(f));
                assert!(!said.lines().any(bad), "{name}: {said}");
                let [win, lose] = plays.map(|(p, text)| Play::parse(&p, &text).unwrap());
                let (won, lost) = (play(&game, &win).unwrap(), play(&game, &lose).unwrap());
                assert!(won.failures.is_empty() && won.result.starts_with("won"), "{name}: {} {:?}", won.result, won.failures);
                assert!(
                    lost.failures.is_empty() && lost.result.starts_with("lost"),
                    "{name}: {} {:?}",
                    lost.result,
                    lost.failures
                );
                assert!(rules.contains(from), "{name}: {from}");
                let broken = open(&rules.replace(from, to));
                assert!(!play(&broken, &win).unwrap().failures.is_empty(), "{name}: `{to}` was not noticed");
            });
        }
    });
}

/// The same numbers on every computer. tests/limits.sh compares a Mac with a browser, and CI runs this on Linux.
#[test]
fn recorded_plays_end_in_the_same_worlds_everywhere() {
    for (game, name, hash) in [
        ("tests/busy", "long", "9ad7f92c88aa8afa"),
        ("games/starter", "win", "dbfb67b1058d89fd"),
        ("tests/math", "all", "5786f3cd464079c1"),
        ("tests/stones", "fall", "9dd129fc46d168b9"),
        ("tests/wild", "all", "416fbb7a12b6523f"),
        ("tests/cloth", "all", "9028f33c7c6b6ee3"),
        ("games/moth-watch", "win", "755dfde831d5a385"),
        ("tests/forest", "all", "322634444730cc40"),
        ("tests/wide", "corner", "e24cd17df1b2cee6"),
        ("tests/drawn", "up", "5914bd8c33b11a30"),
        ("tests/powers", "all", "f24441ed35e8bccd"),
        ("tests/roads", "all", "953a42f8681535f8"),
        ("tests/broken", "all", "4a4b809229eda144"),
        ("tests/valley", "there-and-back", "e85675d5e67727d8"),
        ("tests/scene", "all", "0ffaa7a26cbe0dcb"),
        ("tests/fighters", "all", "91d7aa791e05e7a7"),
        ("tests/patrol", "all", "c72b157d058997ff"),
    ] {
        let load = |file: &str| fs::read(format!("{}/{game}/{file}", env!("CARGO_MANIFEST_DIR"))).map_err(|e| e.to_string());
        let read = |file: &str| String::from_utf8(load(file).unwrap()).unwrap();
        let world = Rc::new(Game::open(&read("game.json"), &read("game.rhai"), &load).unwrap());
        let script = Play::parse(name, &read(&format!("plays/{name}.json"))).unwrap();
        assert_eq!(format!("{:016x}", play(&world, &script).unwrap().hash), hash, "{game} {name}");
    }
}
