//! Figures that move, with the one of games/stroll: what each part of it does is seen in where its bones are.

use smolengine::figure::{Figure, Motion};
use smolengine::world::Game;

/// The bones of that figure, in the order of the picture.
const HIPS: usize = 1;
const FOOT_R: usize = 4;
const FOOT_L: usize = 7;
const CHEST: usize = 8;
const FORE_R: usize = 10;

fn open(moves: &str, more: &str, rules: &str) -> Result<Game, Vec<String>> {
    let json = format!(
        r##"{{ "smolengine": 1, "name": "T", "gravity": 20, "controls": {{ "ahead": "W" }},
        "kinds": {{ "walker": {{ "shape": "capsule .3 1.8", "model": "a.glb", "moves": {{ {moves} }}, "body": "character" }},
            "floor": {{ "shape": "box 40 1 40", "body": "fixed" }} {more} }},
        "levels": {{ "a": [{{ "kind": "floor", "at": [0, -0.5, 0] }}, {{ "kind": "walker", "at": [0, 0.91, 0] }}] }} }}"##
    );
    Game::open(&json, rules, &|_| Ok(std::fs::read("games/stroll/assets/figure.glb").unwrap()))
}

/// Where each bone begins, seen from the middle of the thing.
fn bones(figure: &Figure, m: &Motion) -> Vec<[f32; 3]> {
    let mut rows = Vec::new();
    figure.pose(m, 0, &mut rows);
    rows.chunks(12).map(|b| [b[3], b[7], b[11]]).collect()
}

/// How far two places are from each other.
fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f32>().sqrt()
}

#[test]
fn who_waves_while_walking_walks_on() {
    let game = open(r#""wave": "Wave", "fall": "Fall", "all": { "move": "Wave", "whole": true }"#, "", "").unwrap();
    let figure = game.kinds.iter().find_map(|k| k.figure.as_ref()).unwrap();
    let which = |name: &str| figure.moves.iter().position(|m| m.0 == name).unwrap();
    // After 40 ticks of a movement, while it walks and while it stands: where the bones are, and where they would be without.
    let after = |name: &str, speed: f32| {
        let (mut plain, mut both) = (Motion::new(0, 0.0, Some(figure)), Motion::new(0, 0.0, Some(figure)));
        let mut last = bones(figure, &both);
        for tick in 0..100 {
            if tick == 60 {
                both.act(figure, which(name), false);
            }
            [&mut plain, &mut both].map(|m| m.step(figure, 0.0, speed, None));
            let now = bones(figure, &both);
            let far = now.iter().zip(&last).map(|(a, b)| apart(*a, *b)).fold(0.0, f32::max);
            assert!(far < 0.2, "{name}: something moves {far} in tick {tick}");
            last = now;
        }
        (last, bones(figure, &plain))
    };
    let same = |(a, b): &(Vec<[f32; 3]>, Vec<[f32; 3]>), bone: usize| apart(a[bone], b[bone]) < 1e-4;
    let walks = after("wave", 1.2);
    assert!([HIPS, FOOT_L, FOOT_R, CHEST].iter().all(|b| same(&walks, *b)), "the legs go on, and the chest stays on them");
    assert!(walks.0[FORE_R][1] > walks.1[FORE_R][1] + 0.2, "the arm is up");
    let stands = after("wave", 0.0);
    assert!(apart(stands.0[FORE_R], walks.0[FORE_R]) < 0.1, "it waves in the same way");
    // Nobody falls down and walks on, and a game can say the same about other movements.
    for name in ["fall", "all"] {
        assert!(!same(&after(name, 1.2), FOOT_L), "{name}");
    }
    let wrong = open(r#""wave": { "move": "Wove", "whole": 1, "legs": 2 }"#, "", "").unwrap_err().join("\n");
    assert!(wrong.contains("did you mean \"Wave\"") && wrong.contains("must be true or false") && wrong.contains("\"legs\""));
}
