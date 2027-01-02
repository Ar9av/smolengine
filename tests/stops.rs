//! Stops in rules and time that goes back: `--stop`, `--go`, and F7 to F9 in the window.

use smolengine::live::Live;
use smolengine::play::{Inputs, Keys};
use smolengine::run::Play;
use smolengine::stop::{Past, stop};
use smolengine::world::Game;
use std::{fs, rc::Rc};

fn read(folder: &str, rules: impl Fn(String) -> String) -> Rc<Game> {
    let text = |f: &str| fs::read_to_string(format!("{folder}/{f}")).unwrap();
    let load = |f: &str| fs::read(format!("{folder}/{f}")).map_err(|e| e.to_string());
    Rc::new(Game::open(&text("game.json"), &rules(text("game.rhai")), &load).unwrap())
}

/// What `play tests/stops "wait 2s" --stop ... --go ...` adds to the report, with other rules if need be.
fn said(from: &str, to: &str, at: &str, go: &str) -> String {
    let game = read("tests/stops", |rules| {
        assert!(rules.contains(from), "{from}");
        rules.replacen(from, to, 1)
    });
    let play = Play { seed: 1, ..Play::default() };
    stop(&game, &play, 120, at, go).unwrap_or_else(|e| e).join("\n")
}

fn has(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(text.contains(part), "`{part}` is not in:\n{text}");
    }
}

/// Everything else here needs this: a world from the past goes the same way again.
#[test]
fn a_world_from_the_past_has_the_same_future() {
    for name in ["moth-watch", "topple", "valley-run", "last-light"] {
        let folder = format!("games/{name}");
        let game = read(&folder, |r| r);
        let play = Play::parse("win", &fs::read_to_string(format!("{folder}/plays/win.json")).unwrap()).unwrap();
        let input = Inputs::of(&game, &play.input).unwrap();
        let sim = play.begin(&game).unwrap();
        let (mut past, mut hashes) = (Past::default(), Vec::new());
        while sim.world().over.is_none() && sim.world().tick < 2000 {
            let keys = input.keys(sim.world().tick);
            past.add(&sim, &keys);
            hashes.push(sim.world().hash());
            sim.step(keys).unwrap();
        }
        let (end, last) = (past.end(), sim.world().hash());
        for tick in [end - 1, 3, end / 2, end / 2 + 1, 64, 0] {
            assert!(past.to(&sim, tick));
            assert_eq!(sim.world().hash(), hashes[tick as usize], "{name}, tick {tick} of {end}");
        }
        assert!(past.to(&sim, end) && !past.to(&sim, end + 1));
        assert_eq!(sim.world().hash(), last, "{name}");
    }
}

#[test]
fn says_which_line_makes_a_condition_true() {
    let text = said("", "", "player.hp < 1", "line, back line, back rule, back tick 2, tick 2, next");
    has(
        &text,
        &[
            "stop: tick 66 (1.1 s): before line 8 in stone_touch",
            "stop: >    8      who.hp -= much;",
            "stop: this line makes `player.hp < 1` true",
            "stop: who is player at (0, 0.51, 0), on the ground, armor 1, hp 4",
            "stop: much is 5",
            "stop: hurt was called in line 27 by stone_touch",
            "stop: game: hits 2, score 0",
            "stop: then line:\nstop: tick 66 (1.1 s): before line 28 in stone_touch",
            "stop: then back line:\nstop: tick 66 (1.1 s): before line 8 in stone_touch",
            "stop: then back rule:\nstop: tick 66 (1.1 s): before line 16 in stone_tick",
            "stop: then back tick 2:\nstop: tick 64 (1.1 s): before line 12 in player_tick",
            "stop: then tick 2:\nstop: tick 66 (1.1 s): before line 12 in player_tick",
            "stop: then next:\nstop: tick 66 (1.1 s): before line 8 in stone_touch",
            "why player.hp: tick 39: stone_touch with player at (0, 0.51, 0): from 7 to 4",
        ],
    );
    // The line that takes what a function gives back, and not the last one of that function.
    let text = said("hurt(other, much);", "other.hp -= harm(me.fall, 1);", "player.hp < 1", "");
    has(&text, &["before line 27 in stone_touch", "this line makes"]);
    // The last line of a rule, after which there is no other.
    has(&said("    remove(me);\n}", "    remove(me); g.score = 9;\n}", "score == 9", ""), &["before line 28 in stone_touch"]);
    has(&said("", "", "stone.y < 2", ""), &["after movement", "became true here, not by a line of a rule"]);
    has(&said("", "", "hits == 0", ""), &["tick 0 (0.0 s)", "`hits == 0` is true from the start"]);
    has(&said("", "", "count(\"stone\") == 0", ""), &["> ", "remove(me);"]);
    has(&said("", "", "hits == 50", ""), &["never in the 120 ticks of this play; --ticks makes the play longer"]);
}

#[test]
fn stops_at_lines_rules_ticks_and_mistakes() {
    has(&said("", "", "27", "next"), &["tick 39", "much is 3", "then next:\nstop: tick 66"]);
    has(&said("", "", "27 if much > 3 && other.hp == 4", ""), &["tick 66", "much is 5"]);
    has(&said("", "", "26 if much > 3", ""), &["it ran 3 times in 120 ticks, and the test was true before none of them"]);
    has(&said("", "", "hurt if much == 5", ""), &["tick 66", "before line 8"]);
    has(&said("", "", "stone_touch", "rule"), &["tick 39 (0.7 s): before line 24", "then rule:\nstop: tick 40"]);
    has(&said("", "", "tick 5", "back tick 9"), &["tick 5 (0.1 s): before line 12", "the play begins after 5 of these steps"]);
    let broken = said("speed * 1.0", "[1.0, 2.0][speed.to_int() - 4]", "mistake", "");
    has(&broken, &["tick 66", "before line 3 in stone_touch", "the play ends here: game.rhai:3: Array index 2", "speed is 6"]);
    has(&said("speed * 1.0", "[1.0][speed.to_int() - 4]", "hits == 9", ""), &["which ends with a mistake"]);
    // Shorter than it is, and only the newest of two values with one name.
    has(&said("raw - armor", "let raw = [0]; raw.pad(900, 7); raw = 2; raw", "5", ""), &["nothing runs in line 5", "4"]);
    has(
        &said("let raw = speed * 1.0;", "let long = []; long.pad(900, 7); let raw = 2;\n", "harm", "line"),
        &["7, 7...", "raw is 2"],
    );
}

/// What anybody may type. Nothing of it changes the game, and each mistake says what to write.
#[test]
fn odd_places_and_steps_get_an_answer() {
    for (at, says) in [
        ("", "Stop at a condition"),
        ("99", "nothing runs in line 99"),
        ("99999999999999999999", "compare it"),
        ("27 if", "Stop at a condition"),
        ("27 if nope > 1", "unknown name \"nope\""),
        ("27 if remove(other)", "remove() is for rules, a question can only look"),
        ("27 if other.hp = 1", "`other.hp = 1`"),
        ("hp < 1", "unknown name \"hp\""),
        ("tick 99999", "never in the 120 ticks"),
        ("remove(player) == ()", "remove() is for rules"),
        ("stone_tuch", "unknown name"),
        ("player.hp", "compare it"),
    ] {
        has(&said("", "", at, ""), &["stop: ", says]);
    }
    for go in ["back", "line 0", "line -1", "sideways", "line 99999999999", "back next", "tick x"] {
        has(&said("", "", "27", go), &["is no step: write line, rule, tick"]);
    }
    has(&said("", "", "27", &"line,".repeat(30)), &["--go takes up to 20 steps"]);
    has(&said("", "", "27", "line 100000"), &["the play ends after"]);
    // A tick that takes almost too long takes no longer because somebody looks: the same one is the first that fails.
    let slow = "let raw = speed * 1.0; let n = 0; while n < speed * 10200.0 { let m = n; n = m + 1; }";
    let slow = [said("let raw = speed * 1.0;", slow, "mistake", ""), said("let raw = speed * 1.0;", slow, "hits == 2", "")];
    has(&slow[0], &["a loop that never ends", "tick 66", "speed is 6"]);
    has(&slow[1], &["tick 66", "before line 25"]);
    // A loop that never ends is a mistake like others.
    has(&said("raw - armor", "loop { raw += 1.0; }", "mistake", ""), &["a loop that never ends", "raw is "]);
}

const TICK: f64 = 1.0 / 60.0;

fn live(stop: Option<&str>) -> Live {
    let text = |f: &str| fs::read_to_string(format!("tests/stops/{f}")).unwrap();
    let mut live = Live::new(&text("game.json"), &text("game.rhai"), None).unwrap();
    live.remember(stop.map(str::to_string)).unwrap();
    live
}

#[test]
fn a_window_goes_back_and_plays_on_from_there() {
    let mut l = live(None);
    l.key("D", true);
    (0..30).for_each(|_| drop(l.advance(TICK)));
    l.key("D", false);
    (0..40).for_each(|_| drop(l.advance(TICK)));
    let (tick, hash) = (l.sim.world().tick, l.sim.world().hash());
    (0..50).for_each(|_| l.back());
    assert_eq!((l.sim.world().tick, l.steps), (tick - 50, Some(0)));
    let back = l.sim.world().hash();
    for _ in 0..50 {
        l.step();
        l.advance(TICK);
    }
    assert_eq!((l.sim.world().tick, l.sim.world().hash()), (tick, hash), "whoever only looks sees the same again");
    (0..50).for_each(|_| l.back());
    assert_eq!(l.sim.world().hash(), back);
    // Other keys from here are another future.
    l.steps = None;
    (0..50).for_each(|_| drop(l.advance(TICK)));
    assert_ne!(l.sim.world().hash(), hash);
    (0..500).for_each(|_| l.back());
    assert_eq!(l.sim.world().tick, 0);
}

#[test]
fn a_window_walks_through_lines_and_stops_where_somebody_wants() {
    let mut l = live(Some("player.hp < 1"));
    (0..200).for_each(|_| drop(l.advance(TICK)));
    assert_eq!((l.sim.world().tick, l.steps), (66, Some(0)), "it stands still before that tick");
    has(l.lines.as_ref().unwrap(), &["before line 8 in stone_touch", "hp 4"]);
    l.line(false);
    has(l.lines.as_ref().unwrap(), &["before line 28 in stone_touch", "hp -1"]);
    l.line(true);
    l.line(true);
    has(l.lines.as_ref().unwrap(), &["before line 27"]);
    l.step();
    l.advance(TICK);
    has(l.lines.as_ref().unwrap(), &["before line 8"]);
    l.steps = None;
    (0..200).for_each(|_| drop(l.advance(TICK)));
    assert!(l.lines.is_none() && l.sim.world().tick > 250, "it does not stop there again");
    // Over the end of a tick, the world goes along.
    l.line(false);
    let tick = l.sim.world().tick;
    has(l.lines.as_ref().unwrap(), &["before line 12 in player_tick"]);
    l.line(false);
    assert_eq!(l.sim.world().tick, tick + 1);
}

/// Repairing a rule is not needed to look at the world before it broke.
#[test]
fn a_broken_world_is_whole_again_one_step_back() {
    let text = |f: &str| fs::read_to_string(format!("tests/stops/{f}")).unwrap();
    let rules = text("game.rhai").replace("speed * 1.0", "[1.0, 2.0][speed.to_int() - 4]");
    let mut l = Live::new(&text("game.json"), &rules, None).unwrap();
    l.remember(None).unwrap();
    (0..90).for_each(|_| drop(l.advance(TICK)));
    assert!(l.mistake.contains("Array index"), "{}", l.mistake);
    l.back();
    assert_eq!((l.mistake.as_str(), l.sim.world().tick), ("", 66));
    l.step();
    l.advance(TICK);
    assert!(l.mistake.contains("Array index"));
    // New rules take over in the tick that broke.
    l.back();
    l.edit(&text("game.json"), &text("game.rhai"));
    l.steps = None;
    (0..30).for_each(|_| drop(l.advance(TICK)));
    assert_eq!((l.mistake.as_str(), l.sim.world().tick), ("", 96));
}

/// An hour of a small game fits into memory, and every tick of it can be reached.
#[test]
fn old_worlds_get_fewer() {
    let game = read("tests/stops", |r| r);
    let sim = Play { seed: 1, ..Play::default() }.begin(&game).unwrap();
    let mut past = Past::default();
    let mut most = 0;
    for _ in 0..60_000 {
        past.add(&sim, &Keys::default());
        sim.step(Keys::default()).unwrap();
        most = most.max(past.kept());
    }
    assert!((10..=60).contains(&most), "{most} worlds are kept");
    let hash = sim.world().hash();
    assert!(past.to(&sim, 31_000) && past.to(&sim, 60_000));
    assert_eq!(sim.world().hash(), hash);
}
