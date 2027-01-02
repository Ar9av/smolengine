//! Movements that go over the others, arms that hang, and bodies that fall with some strength left. With the figure of games/stroll.
use smolengine::play::Keys;
use smolengine::sim::Sim;
use smolengine::world::Game;
use std::rc::Rc;

/// The bones of that figure, in the order of the picture.
const HIPS: usize = 1;
const FOOT_L: usize = 7;
const CHEST: usize = 8;
const ARM_R: usize = 9;
const HAND_R: usize = 11;
const ARM_L: usize = 12;
const HAND_L: usize = 14;
const HEAD: usize = 15;

const MOVES: &str = r#""wave": "Wave", "hail": { "move": "Wave", "only": "right arm", "at": 0.2 }, "breathe": { "move": "Idle", "adds": true, "loop": true },
    "lean": { "turns": { "waist": [0, 0, 20] } }, "fold": { "turns": { "waist": [60, 0, 0], "left arm": [-90, 0, 0], "right arm": [-90, 0, 0] } },
    "recoil": { "turns": { "chest": [[0.05, [-15, 0, 0]], [0.3, [0, 0, 0]]] }, "at": { "shot": 0.05 } }"#;

fn open(moves: &str, rules: &str) -> Result<Sim, String> {
    let json = format!(
        r##"{{ "smolengine": 1, "name": "T", "gravity": 20, "controls": {{ "ahead": "W" }}, "game": {{ "log": "", "n": 0 }},
        "kinds": {{ "walker": {{ "shape": "capsule .3 1.8", "model": "a.glb", "moves": {{ {moves} }}, "body": "character" }}, "floor": {{ "shape": "box 40 1 40", "body": "fixed" }} }},
        "levels": {{ "a": [{{ "kind": "floor", "at": [0, -0.5, 0] }}, {{ "kind": "walker", "at": [0, 0.91, 0] }}] }} }}"##
    );
    let game = Game::open(&json, rules, &|_| Ok(std::fs::read("games/stroll/assets/figure.glb").unwrap()));
    Sim::new(&Rc::new(game.map_err(|e| e.join("\n"))?), 1, 0).map_err(|e| e.join("\n"))
}

/// Where the bones of the walker are, seen from it, and the hash of the world.
fn seen(sim: &Sim) -> (Vec<[f32; 3]>, u64) {
    let (w, mut rows) = (sim.world(), Vec::new());
    let t = &w.things[1];
    sim.shared.game.kinds[t.kind].figure.as_ref().unwrap().pose_limp(&t.motion, 0, None, w.lies(1), &mut rows);
    (rows.chunks(12).map(|b| [b[3], b[7], b[11]]).collect(), w.hash())
}

/// The same after some ticks, when it walks at a speed and a rule runs at tick 20.
fn after(speed: f32, rule: &str, ticks: u32) -> (Vec<[f32; 3]>, u64) {
    let (rule, more) = rule.split_once("fn ").map_or((rule, String::new()), |(a, b)| (a, format!("fn {b}")));
    let rules = format!(
        "fn walker_tick(g, me) {{ me.vz = {speed:?}; if tick() == 20 {{ g.n += 0; {rule} }} }} {more} fn walker_shot(g, me) {{ g.n += 1; }} fn walker_hail(g, me) {{ g.n += 10; }}"
    );
    let sim = open(MOVES, &rules).unwrap();
    (0..ticks).for_each(|_| sim.step(Keys::default()).unwrap());
    seen(&sim)
}

fn apart(a: &(Vec<[f32; 3]>, u64), b: &(Vec<[f32; 3]>, u64), bone: usize) -> f32 {
    a.0[bone].iter().zip(b.0[bone]).map(|(a, b)| (a - b).powi(2)).sum::<f32>().sqrt()
}

#[test]
fn layers_go_over_each_other() {
    let walks = after(1.2, "", 60);
    // One arm waves, and nothing else knows of it.
    let right = after(1.2, r#"act(me, "hail");"#, 60);
    assert!(apart(&right, &walks, HAND_R) > 0.5);
    assert!([HIPS, FOOT_L, HEAD, HAND_L].iter().all(|b| apart(&right, &walks, *b) < 1e-4));
    // All that hangs on the waist leans with it, as much as the rule says, and to the other side below 0.
    let lean = |much: &str| after(1.2, &format!("act(me, \"lean\", {much});"), 60).0[HEAD][0] - walks.0[HEAD][0];
    let all = [lean("1"), lean("0.5"), lean("-0.5")];
    assert!(all[0] < -0.15 && (all[1] * 2.0 - all[0]).abs() < 0.03 && (all[1] + all[2]).abs() < 0.03, "{all:?}");
    // Three at once: each does its own part.
    let three = after(1.2, r#"act(me, "lean"); act(me, "hail"); act(me, "breathe");"#, 60);
    assert!(three.0[HEAD][0] < walks.0[HEAD][0] - 0.15 && three.0[HAND_R][1] > walks.0[HAND_R][1] + 0.5);
    assert!(apart(&three, &walks, FOOT_L) < 0.02, "{}", apart(&three, &walks, FOOT_L));
    // What lasts ends with nothing of it, and then all is as before.
    let ended = after(
        1.2,
        r#"act(me, "lean"); act(me, "breathe"); after(me, 1, "ends"); fn walker_ends(g, me) { act(me, "lean", 0); act(me, "breathe", 0); }"#,
        140,
    );
    assert!((0..16).all(|b| apart(&ended, &after(1.2, "", 140), b) < 1e-4));
    // Recoil is short, over a whole movement too, and its moment counts.
    let waves = after(0.0, r#"act(me, "wave");"#, 24);
    let shot = after(0.0, r#"act(me, "wave"); act(me, "recoil");"#, 24);
    assert!(shot.0[HEAD][2] < waves.0[HEAD][2] - 0.05, "{:?} {:?}", shot.0[HEAD], waves.0[HEAD]);
    let over = [r#"act(me, "wave");"#, r#"act(me, "wave"); act(me, "recoil");"#].map(|r| after(0.0, r, 60));
    assert!(apart(&over[0], &over[1], HEAD) < 1e-4 && over[0].1 != over[1].1);
}

#[test]
fn layers_run_their_moments_and_are_in_the_hash() {
    let rules = r#"fn walker_tick(g, me) { if tick() == 5 { act(me, "recoil"); act(me, "hail"); } } fn walker_shot(g, me) { g.log += `shot ${tick()} `; } fn walker_hail(g, me) { g.log += `hail ${tick()} `; }"#;
    let sim = open(MOVES, rules).unwrap();
    (0..8).for_each(|_| sim.step(Keys::default()).unwrap());
    let (half, hash) = (sim.snapshot(), sim.world().hash());
    (0..40).for_each(|_| sim.step(Keys::default()).unwrap());
    let end = (sim.world().game[0].to_string(), sim.world().hash());
    assert_eq!(end.0, "shot 8 hail 17 ");
    sim.restore(&half);
    assert_eq!(sim.world().hash(), hash);
    (0..40).for_each(|_| sim.step(Keys::default()).unwrap());
    assert_eq!((sim.world().game[0].to_string(), sim.world().hash()), end);
}

#[test]
fn an_arm_hangs_while_the_rest_goes_on() {
    let wave = r#"act(me, "wave");"#;
    let (waves, hangs) = (after(1.2, wave, 70), after(1.2, &format!(r#"{wave} limp(me, "right arm"); limp(me, "head");"#), 70));
    assert!(waves.0[HAND_R][1] > waves.0[ARM_R][1]);
    let [x, y, z] = [0, 1, 2].map(|n| hangs.0[HAND_R][n] - hangs.0[ARM_R][n]);
    assert!(y < -0.4 && x.hypot(z) < 0.3, "it hangs down: {x} {y} {z}");
    assert!([HIPS, FOOT_L, CHEST, ARM_L, HAND_L].iter().all(|b| apart(&waves, &hangs, *b) < 1e-4));
    assert!(waves.1 != hangs.1, "that it hangs is a part of the world");
    // With its strength all comes back, and nothing is left behind.
    let back = r#"limp(me, "right arm"); after(me, 0.5, "heal"); fn walker_heal(g, me) { limp(me, "right arm", false); }"#;
    let (back, never) = (after(1.2, back, 120), after(1.2, "", 120));
    assert!(back.0 == never.0);
}

#[test]
fn who_falls_with_strength_comes_closer_to_a_movement() {
    // How far the hands are from the hips, along the body: folded, they are far in front.
    let falls = |rule: &str| {
        let all = after(0.0, rule, 200);
        let chest = [0, 1, 2].map(|n| all.0[HEAD][n] - all.0[HIPS][n]);
        let arm = [0, 1, 2].map(|n| all.0[HAND_L][n] - all.0[ARM_L][n]);
        let [long, far] = [chest, arm].map(|v| v.iter().map(|n| n * n).sum::<f32>().sqrt());
        (chest.iter().zip(arm).map(|(a, b)| a * b).sum::<f32>() / long / far, all.1)
    };
    let (weak, strong, half) = (falls("limp(me);"), falls(r#"limp(me, 1, "fold");"#), falls(r#"limp(me, 0.3, "fold");"#));
    // Arms that hang down point away from the head, and arms that are held ahead are square to that.
    assert!(strong.0.abs() < 0.2 && weak.0 < -0.8, "{weak:?} {half:?} {strong:?}");
    assert!(weak.1 != strong.1 && half.1 != strong.1);
    assert_eq!(falls(r#"limp(me, 1, "fold");"#), strong, "the same again");
}

#[test]
fn who_gets_up_does_it_without_a_jump() {
    let sim = open(
        r#""wave": "Wave""#,
        "fn walker_tick(g, me) { if tick() == 10 { limp(me); } if tick() == 200 { limp(me, false); } }",
    )
    .unwrap();
    (0..200).for_each(|_| sim.step(Keys::default()).unwrap());
    // Where the bones are in the world.
    let now = || {
        let at = sim.world().things[1].at;
        seen(&sim).0.iter().map(|b| [0, 1, 2].map(|n| b[n] + at[n])).collect::<Vec<_>>()
    };
    let (mut last, mut knee) = (now(), 9.0_f32);
    for tick in 0..60 {
        sim.step(Keys::default()).unwrap();
        let new = now();
        let far =
            new.iter().zip(&last).map(|(a, b)| (0..3).map(|n| (a[n] - b[n]).powi(2)).sum::<f32>().sqrt()).fold(0.0, f32::max);
        assert!(far < 0.12, "something moves {far} in tick {tick}");
        if tick > 30 {
            knee = knee.min(new[HIPS][1]);
        }
        last = new;
    }
    assert!(knee < 0.85 && last[HEAD][1] > 1.4, "its hips were at {knee}, and its head is at {}", last[HEAD][1]);
}

#[test]
fn mistakes_in_layers_are_found() {
    let more: String = (0..9).map(|i| format!(r#", "m{i}": {{ "turns": {{ "head": [1, 0, 0] }} }}"#)).collect();
    for (moves, rule, says) in [
        (r#""a": { "move": "Wave", "only": "left leg" }"#, "", "unknown part of the body \"left leg\""),
        (r#""a": { "move": "Wave", "loop": true }"#, "", "is for a movement with \"adds\""),
        (r#""a": { "move": "Wave", "adds": 1 }"#, "", "must be true or false"),
        (r#""a": { "move": "Roll", "only": "arms", "root": true }"#, "", "do not fit to it"),
        (r#""walk": { "move": "Walk", "only": "legs" }"#, "", "needs a name of its own"),
        (r#""walk": { "turns": { "head": [9, 0, 0] } }"#, "", "a name of its own"),
        (r#""a": { "turns": {} }"#, "", "needs a part of the body"),
        (r#""a": { "turns": { "haed": [9, 0, 0] } }"#, "", "did you mean \"head\""),
        (r#""a": { "turns": { "head": [9, 0] } }"#, "", "degrees [down, left, right]"),
        (r#""a": { "turns": { "head": [[1, [9, 0, 0]], [0.5, [0, 0, 0]]] } }"#, "", "in the order of time"),
        (r#""a": { "turns": { "head": [[1e9, [9, 0, 0]]] } }"#, "", "in the order of time"),
        (&format!(r#""wave": "Wave"{more}"#), "", "up to 8 movements"),
        (r#""wave": "Wave""#, r#"act(me, "wave", 0.5)"#, "how much of it is seen is for movements that go over"),
        (r#""a": { "turns": { "head": [9, 0, 0] } }"#, r#"act(me, "a", 9)"#, "act"),
        ("", r#"limp(me, "tail")"#, "unknown limb of walker \"tail\""),
        ("", r#"limp(me, 7)"#, "limp"),
        ("", r#"limp(me, 0.5, "fold")"#, "unknown movement \"fold\""),
    ] {
        let said = open(moves, &format!("fn walker_tick(g, me) {{ {rule}; }}"))
            .and_then(|s| s.step(Keys::default()))
            .err()
            .unwrap_or_default();
        assert!(said.contains(says), "{moves} {rule}: {said}");
    }
}

#[test]
fn a_second_hand_that_does_not_get_there_is_reported() {
    let note = |second: &str, moves: &str, rules: &str| {
        let json = format!(
            r##"{{ "smolengine": 1, "name": "T", "gravity": 20,
            "kinds": {{ "pipe": {{ "shape": "box .05 1.4 .05", "body": "none" }}, "floor": {{ "shape": "box 40 1 40", "body": "fixed" }},
                "walker": {{ "shape": "capsule .3 1.8", "model": "a.glb", "body": "character", "moves": {{ {moves} }},
                    "carries": {{ "pipe": {{ "on": "hand", "second": {second} }} }} }} }},
            "levels": {{ "a": [{{ "kind": "floor", "at": [0, -0.5, 0] }}, {{ "kind": "walker", "at": [0, 0.91, 0] }}] }} }}"##
        );
        let game = Rc::new(Game::open(&json, rules, &|_| Ok(std::fs::read("games/stroll/assets/figure.glb").unwrap())).unwrap());
        let play = smolengine::run::Play { ticks: Some(120), ..Default::default() };
        let r = smolengine::run::play(&game, &play).unwrap();
        (r.notes.join("\n"), r.end)
    };
    // The right arm holds the pipe before the chest, where the left hand gets to it above the fist.
    let (moves, rules) = (
        r#""hold": { "turns": { "left arm": [-60, 0, 0], "right arm": [-60, 50, 0] } }"#,
        "fn walker_start(g, me) { act(me, \"hold\"); }",
    );
    let (near, far) = (note("[0, 0.3, 0]", moves, rules), note("[0, 1.6, 0]", moves, rules));
    assert!(!near.0.contains("other hand") && !near.1.contains("other hand"), "{near:?}");
    assert!(far.0.contains("the other hand of walker does not get to \"second\" of pipe, up to "), "{far:?}");
    assert!(far.1.contains("its other hand does not reach pipe"), "{far:?}");
    // What is put away is not held.
    let away = note("[0, 1.6, 0]", moves, "fn walker_start(g, me) { carry(me, \"pipe\", false); }");
    assert!(!away.0.contains("other hand"), "{away:?}");
}
