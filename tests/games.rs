//! Every game in this repository: it checks without a mistake, one play wins, another loses, and a broken rule is noticed.
use smolengine::run::{Play, check_game, play};
use smolengine::world::Game;
use std::{fs, rc::Rc};

/// A mistake for each game that an agent could make, and that a winning play must notice.
const BREAK: [(&str, &str, &str); 9] = [
    ("biplane", "g.far >= g.goal", "g.far >= g.goal * 2"),
    ("blocks", "g.lines += 1", "g.lines += 0"),
    ("lanes", "me.lane = to;", "me.lane = 0;"),
    ("last-light", "jump(me, \"jump\", me.jump)", "jump(me, \"jump\", 0.3)"),
    ("marble", "x * me.top", "-x * me.top"),
    ("pier", "x * me.top", "-x * me.top"),
    ("starter", "score += 1", "score += 0"),
    ("topple", "* me.power;", "* 5;"),
    ("two-friends", "me.low + 3", "me.low + 0.5"),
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
                let game = Rc::new(Game::parse(&json, &rules).unwrap());
                let plays = ["win", "lose"].map(|p| (p.to_string(), read(&format!("plays/{p}.json"))));
                let said = check_game(&game, &plays).unwrap().to_string();
                assert!(!said.contains("note:"), "{name}: {said}");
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
                let broken = Rc::new(Game::parse(&json, &rules.replace(from, to)).unwrap());
                assert!(!play(&broken, &win).unwrap().failures.is_empty(), "{name}: `{to}` was not noticed");
            });
        }
    });
}
