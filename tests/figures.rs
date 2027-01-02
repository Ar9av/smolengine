//! Figures that move, with the one of games/stroll: what each part of it does is seen in where its bones are.

use rapier3d::glamx::{Quat, Vec3};
use serde_json::{Value as Json, json};
use smolengine::figure::{Figure, Motion};
use smolengine::picture::{Extra, Picture, Shapes};
use smolengine::play::Keys;
use smolengine::sim::{Sim, What};
use smolengine::world::Game;
use std::rc::Rc;

/// The bones of that figure, in the order of the picture.
const HIPS: usize = 1;
const FOOT_R: usize = 4;
const FOOT_L: usize = 7;
const CHEST: usize = 8;
const FORE_R: usize = 10;
const HAND_R: usize = 11;
const HEAD: usize = 15;

fn open(moves: &str, more: &str, rules: &str) -> Result<Game, Vec<String>> {
    let json = format!(
        r##"{{ "smolengine": 1, "name": "T", "gravity": 20, "controls": {{ "ahead": "W" }},
        "kinds": {{ "roof": {{ "shape": "box 9 1 9", "body": "fixed" }}, "eye": {{ "body": "none" }}, "walker": {{ "shape": "capsule .3 1.8", "model": "a.glb", "moves": {{ {moves} }}, "body": "character" {more} }},
            "thing": {{ "shape": "box .1 .8 .1", "body": "none" }},
            "step": {{ "shape": "box 3 1 .5", "body": "fixed" }}, "ramp": {{ "shape": "wedge 3 1 4", "body": "fixed" }}, "floor": {{ "shape": "box 40 1 40", "body": "fixed" }} }},
        "levels": {{ "a": [{{ "kind": "floor", "at": [0, -0.5, 0] }}, {{ "kind": "walker", "at": [0, 0.91, 0] }}] }} }}"##
    );
    Game::open(&json, rules, &|_| Ok(std::fs::read("games/stroll/assets/figure.glb").unwrap()))
}

/// That game, where the walker has more settings, after some ticks.
fn played(more: &str, rules: &str, ticks: u32) -> Result<Sim, String> {
    let game = open(r#""wave": "Wave""#, more, rules).map_err(|e| e.join("\n"))?;
    let sim = Sim::new(&Rc::new(game), 1, 0).map_err(|e| e.join("\n"))?;
    (0..ticks).try_for_each(|_| sim.step(Keys::default()))?;
    Ok(sim)
}

/// Where the bones of the walker are now, and the hash of its world.
fn seen(sim: &Sim) -> (Vec<[f32; 3]>, u64) {
    let (w, g) = (sim.world(), &sim.shared.game);
    let t = w.things.iter().find(|t| g.kinds[t.kind].figure.is_some()).unwrap();
    (bones(g.kinds[t.kind].figure.as_ref().unwrap(), &t.motion), w.hash())
}

/// Where each bone begins, seen from the middle of the thing.
fn bones(figure: &Figure, m: &Motion) -> Vec<[f32; 3]> {
    let mut rows = Vec::new();
    figure.pose(m, 0, None, &mut rows);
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
    let which = |name: &str| figure.moves.iter().position(|m| m.name == name).unwrap();
    // After 40 ticks of a movement, while it walks and while it stands: where the bones are, and where they would be without.
    let after = |name: &str, speed: f32| {
        let (mut plain, mut both) = (Motion::new(0, 0.0, Some(figure)), Motion::new(0, 0.0, Some(figure)));
        let mut last = bones(figure, &both);
        for tick in 0..100 {
            if tick == 60 {
                both.act(figure, which(name), false);
            }
            plain.step(figure, 0.0, [0.0, speed], None);
            both.step(figure, 0.0, [0.0, speed], None);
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

#[test]
fn what_is_in_a_hand_goes_with_it() {
    let more = r#", "carries": { "thing": { "on": "hand", "at": [0, 0.3, 0] } }"#;
    let rules = |rule: &str| format!("fn walker_tick(g, me) {{ me.vz = 1.2; if tick() == 20 {{ act(me, \"wave\"); {rule} }} }}");
    let after = |rule: &str, ticks: u32| seen(&played(more, &rules(rule), ticks).unwrap());
    let (low, high) = (after("", 20).0, after("", 60).0);
    let item = low.len() - 1;
    assert!(high[HAND_R][1] > low[HAND_R][1] + 0.5);
    let far = |all: &[[f32; 3]]| apart(all[HAND_R], all[item]);
    assert!((far(&low) - far(&high)).abs() < 1e-4 && (0.2..0.4).contains(&far(&low)), "{} {}", far(&low), far(&high));
    // Toward the thumb, which is in front when the arm hangs down.
    assert!(low[item][2] > low[HAND_R][2] + 0.2, "{low:?}");
    // It can be put away, which is only to be seen.
    let gone = after("carry(me, \"thing\", false);", 60);
    assert_eq!((gone.0[item], gone.0[HAND_R]), ([0.0; 3], high[HAND_R]));
    assert_eq!(gone.1, after("", 60).1);
    for (more, rule, says) in [
        (more, "carry(me, \"floor\");", "has no floor to carry"),
        (r#", "carries": { "thing": "knee" }"#, "", "unknown place \"knee\""),
        (r#", "carries": { "thong": "hand" }"#, "", "did you mean \"thing\""),
        (r#", "carries": { "walker": "hand" }"#, "", "other figures cannot be carried"),
        (r#", "carries": { "thing": { "on": "back", "at": [1, 2], "turn": "up" } }"#, "", "carries.thing.turn"),
        (r#", "carries": 7"#, "", "must be { ... }"),
    ] {
        let said = played(more, &rules(rule), 30).err().unwrap_or_default();
        assert!(said.contains(says), "{said}");
    }
}

#[test]
fn a_head_turns_toward_what_it_looks_at() {
    let rules = |rule: &str| {
        format!(
            "fn walker_start(g, me) {{ let o = create(\"thing\", 0, 1.5, 3); {rule} }} fn thing_tick(g, me) {{ if me.y == 1 && tick() == 30 {{ remove(me); }} }}"
        )
    };
    // Where the front of its head is, and how far it turned at most in one tick.
    let after = |rule: &str, ticks: u32| {
        let sim = played("", &rules(rule), 0).unwrap();
        let (mut front, mut most) = ([0.0, 0.0, 1.0], 0.0_f32);
        for _ in 0..ticks {
            sim.step(Keys::default()).unwrap();
            let (w, g) = (sim.world(), &sim.shared.game);
            let t = w.things.iter().find(|t| g.kinds[t.kind].figure.is_some()).unwrap();
            let mut rows = Vec::new();
            g.kinds[t.kind].figure.as_ref().unwrap().pose(&t.motion, 0, None, &mut rows);
            let now = [rows[HEAD * 12 + 2], rows[HEAD * 12 + 6], rows[HEAD * 12 + 10]];
            (most, front) = (most.max(apart(now, front)), now);
        }
        (front, most, sim.world().hash())
    };
    let ahead = after("", 60);
    let side = after("o.x = 3; o.z = 1; gaze(me, o);", 60);
    assert!(side.0[0] > 0.85 && ahead.0[0] < 0.2 && side.1 < 0.15, "{side:?} {ahead:?}");
    assert!(after("o.x = -3; gaze(me, o);", 60).0[0] < -0.6);
    assert!(after("o.y = 5; gaze(me, o);", 60).0[1] > 0.5 && after("o.y = 0; gaze(me, o);", 60).0[1] < -0.3);
    // Not at what is behind it, or gone.
    for rule in ["o.z = -3; gaze(me, o);", "o.x = 3; o.y = 1; gaze(me, o);", "o.x = 3; gaze(me, o); gaze(me, ());"] {
        assert!(apart(after(rule, 90).0, after("", 90).0) < 0.01, "{rule}");
    }
    assert_eq!(after("o.x = 3; gaze(me, o);", 60).2, after("o.x = 3;", 60).2, "it is only to be seen");
    for (rule, says) in [("gaze(me, 5);", "needs a thing to look at"), ("gaze(o, me);", "has no \"model\"")] {
        let said = played("", &rules(rule), 1).err().unwrap();
        assert!(said.contains(says), "{said}");
    }
}

#[test]
fn feet_find_steps_and_slopes() {
    let rules = r#"fn walker_start(g, me) { me.turn = 180.0; for i in 1..6 { create("step", 0, 0.2 * i - 0.5, -0.5 * i - 1); } create("ramp", 0, 0.5, -6); }
        fn walker_tick(g, me) { me.vz = if tick() < 200 { -1.5 } else { 0 }; }"#;
    let sim = played("", rules, 0).unwrap();
    let game = &sim.shared.game;
    let (mut shapes, kind) = (Shapes::new(game), game.kind("walker").unwrap());
    let mut last: Option<Vec<[f32; 3]>> = None;
    for tick in 0..260 {
        sim.step(Keys::default()).unwrap();
        let w = sim.world();
        let p = Picture::new(game, &mut shapes, &w, (100, 100), &Extra::default());
        let from = p.draws.iter().find(|d| shapes.kinds[d.0] == kind).unwrap().1.start as usize * 16;
        let at = &p.things[from..from + 3];
        // It looks the other way, toward -z.
        let now: Vec<_> = p.bones.chunks(12).map(|b| [at[0] - b[3], at[1] + b[7], at[2] - b[11]]).collect();
        // Steps of 0.2 from -1.25 on, and from -4 on a slope. The bone of a foot is 0.08 above its sole.
        let under = |z: f32| if z > -3.75 { ((-z - 0.75) / 0.5).floor().max(0.0) * 0.2 } else { ((-z - 4.0) / 4.0).max(0.0) };
        for foot in [FOOT_L, FOOT_R] {
            let high = now[foot][1] - 0.08 - under(now[foot][2]);
            assert!(high > -0.03, "tick {tick}: a foot is {high} above the ground");
            assert!(tick < 220 || high < 0.01, "tick {tick}: it stands {high} above the slope");
        }
        // The thing itself is on the next step at once, and is not stretched for that.
        let far = last.map_or(0.0, |l| (now[HIPS][1] - l[HIPS][1]).abs());
        assert!(tick > 160 || far < 0.1, "tick {tick}: the hips move {far}");
        last = Some(now);
    }
}

#[test]
fn steps_fit_to_the_speed_and_the_direction() {
    let open = |moves: &str| open(&format!(r#""wave": "Wave"{moves}"#), "", "").unwrap();
    // How its bones stand in each tick when it goes like this.
    let walk = |game: &Game, went: &dyn Fn(f32) -> [f32; 2]| {
        let figure = game.kinds[game.kind("walker").unwrap()].figure.as_ref().unwrap();
        let mut m = Motion::new(0, 0.0, Some(figure));
        let one = |tick: u32| {
            m.step(figure, 0.0, went(tick as f32 / 60.0), None);
            bones(figure, &m)
        };
        (0..360).map(one).collect::<Vec<_>>()
    };
    let game = open("");
    // Between walking and running there is no speed at which everything changes: a foot rises higher little by little.
    let high = |n: u32| walk(&game, &|_| [0.0, n as f32 * 0.05])[120..].iter().map(|b| b[FOOT_L][1]).fold(f32::MIN, f32::max);
    let all: Vec<f32> = (20..100).map(high).collect();
    let far = all.windows(2).map(|two| (two[1] - two[0]).abs()).fold(0.0, f32::max);
    assert!(far < 0.06, "{far}");
    // Nothing jumps, also when it turns back at once.
    for went in [
        |t: f32| [0.0, t],
        |t: f32| [(t * 2.0).sin() * 3.0, (t * 3.0).cos() * 3.0],
        |t: f32| [0.0, if t < 2.0 { 2.0 } else { -2.0 }],
    ] {
        let all = walk(&game, &went);
        for (tick, two) in all.windows(2).enumerate() {
            let far =
                [HIPS, CHEST, HEAD, HAND_R, FOOT_L, FOOT_R].map(|b| apart(two[0][b], two[1][b])).into_iter().fold(0.0, f32::max);
            assert!(far < 0.25, "tick {tick}: {far}");
        }
    }
    // The foot on the ground goes back as fast as the thing goes on, in any direction.
    let slides = |game: &Game, went: [f32; 2]| {
        let all = walk(game, &|_| went);
        let low = all[120..].windows(2).filter_map(|two| {
            let foot = if two[0][FOOT_L][1] < two[0][FOOT_R][1] { FOOT_L } else { FOOT_R };
            let way = [0, 2].map(|i| (two[1][foot][i] - two[0][foot][i]) * 60.0);
            ((two[1][foot][1] - two[0][foot][1]).abs() < 0.002).then_some((way[0] + went[0]).hypot(way[1] + went[1]))
        });
        let mut low: Vec<f32> = low.collect();
        low.sort_by(f32::total_cmp);
        low[low.len() / 2]
    };
    for went in [[0.0, 0.6], [0.0, 1.2], [0.0, 4.0], [1.0, 1.0], [1.2, 0.0], [-1.2, 0.0], [0.5, -1.0], [0.0, -1.2]] {
        let (slides, speed) = (slides(&game, went), went[0].hypot(went[1]));
        assert!(slides < speed * 0.35, "{went:?}: {slides}");
    }
    // Here somebody stands still while he goes to his left, so that one is used.
    let own = open(r#", "back": "Walk", "left": "Idle", "right": "Walk""#);
    assert!(slides(&own, [1.2, 0.0]) > 1.1 && slides(&own, [0.0, 1.2]) < 0.4);
}

#[test]
fn a_movement_runs_a_rule_at_its_moment() {
    let run = |moves: &str, rules: &str, ticks: u32| {
        let game = open(moves, r#", "fields": { "hits": 0, "last": 0 }"#, rules).map_err(|e| e.join("\n"))?;
        let sim = Sim::new(&Rc::new(game), 1, 0).map_err(|e| e.join("\n"))?;
        (0..ticks).try_for_each(|_| sim.step(Keys::default()))?;
        let (w, g) = (sim.world(), &sim.shared.game);
        let t = w.things.iter().find(|t| g.kinds[t.kind].figure.is_some()).unwrap();
        Ok::<_, String>((format!("{:?}", t.fields), w.hash()))
    };
    // It takes 1.8 seconds, which are 108 ticks.
    let moves = r#""slash": { "move": "Wave", "at": 0.5 }, "wave": "Wave""#;
    let rules = |tick: &str| {
        format!("fn walker_slash(g, me) {{ me.hits += 1; me.last = tick(); }} fn walker_tick(g, me) {{ let t = tick(); {tick} }}")
    };
    let hits = |tick: &str, ticks: u32| run(moves, &rules(tick), ticks).unwrap().0;
    let now = |many: u32, last: u32| hits(&format!("me.hits = {many}; me.last = {last};"), 1);
    let once = r#"if t == 10 { act(me, "slash"); }"#;
    assert_eq!([hits(once, 40), hits(once, 41), hits(once, 300)], [now(0, 0), now(1, 40), now(1, 40)]);
    // It begins again when it is over, and not before.
    assert_eq!(hits(r#"act(me, "slash");"#, 300), now(3, 246));
    // One that stays as it ends is not over.
    assert_eq!(hits(r#"act(me, "slash", true);"#, 300), now(1, 30));
    // Another one comes between, and then the first begins anew.
    assert_eq!(hits(r#"if t == 10 { act(me, "slash"); } if t == 30 { act(me, "wave"); }"#, 300), now(0, 0));
    assert_eq!(hits(r#"if t == 10 { act(me, "slash"); } if t == 30 { act(me, "wave"); act(me, "slash"); }"#, 300), now(1, 60));
    // A world knows that it is under way, and only then.
    let hash = |tick: &str, ticks: u32| run(moves, &rules(tick), ticks).unwrap().1;
    assert_ne!(hash(once, 30), hash("", 30));
    assert_eq!(hash(r#"if t == 10 { act(me, "wave"); }"#, 30), hash("", 30));
    assert_eq!(hash(&format!("{once} if t == 50 {{ me.hits = 0; me.last = 0; }}"), 200), hash("", 200));

    for (moves, rules, says) in [
        (moves, "", "write fn walker_slash(g, me)"),
        (moves, "fn walker_slash(g) { }", "write fn walker_slash(g, me)"),
        (r#""slash": { "move": "Wave", "at": 2 }"#, "", "must be a number from 0 to 1.8"),
        (r#""slash": { "move": "Wave", "at": "x" }"#, "", "must be a number from 0 to 1.8"),
        (r#""walk": { "move": "Walk", "at": 0.1 }"#, "", "cannot have \"at\""),
        (r#""touch": { "move": "Wave", "at": 0.1 }"#, "", "cannot have \"at\""),
        (r#""slash": "Wave""#, "fn walker_slash(g, me) { }", "nothing ever calls walker_slash"),
    ] {
        let said = run(moves, rules, 0).unwrap_err();
        assert!(said.contains(says), "{said}");
    }
}

/// A bone of a made up skeleton: its name, the one that it hangs on, how it is turned and where it is.
type Bone = (&'static str, usize, Quat, Vec3);

/// A `.glb` file of both of its parts.
fn glb(j: &Json, data: &[u8]) -> Vec<u8> {
    let mut text = j.to_string();
    text.extend(std::iter::repeat_n(' ', text.len().next_multiple_of(4) - text.len()));
    let word = |n: usize| (n as u32).to_le_bytes();
    let all = 28 + text.len() + data.len();
    [b"glTF", &word(2)[..], &word(all), &word(text.len()), b"JSON", text.as_bytes(), &word(data.len()), b"BIN\0", data].concat()
}

/// A `.glb` with these bones, a small triangle on each if it can be seen, and a movement to how they stand in `to`, if there is one.
fn skeleton(from: &[Bone], seen: bool, to: Option<&[Bone]>) -> Vec<u8> {
    let bytes = |all: &[f32]| all.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
    let own = |all: &[Bone], i: usize| {
        let ((_, _, turn, at), (_, _, up, middle)) = (all[i], all[all[i].1]);
        if i == 0 { (turn, at) } else { (up.inverse() * turn, up.inverse() * (at - middle)) }
    };
    let many = from.len();
    let (mut data, mut views, mut lists) = (Vec::new(), Vec::new(), Vec::new());
    let mut add = |part: Vec<u8>, kind: usize, count: usize, shape: &str| {
        lists.push(json!({ "bufferView": views.len(), "componentType": kind, "count": count, "type": shape }));
        views.push(json!({ "buffer": 0, "byteOffset": data.len(), "byteLength": part.len() }));
        data.extend(part);
        lists.len() - 1
    };
    let node = |i: usize| {
        let ((turn, at), under) = (own(from, i), (1..many).filter(|n| from[*n].1 == i).collect::<Vec<_>>());
        json!({ "name": from[i].0, "rotation": turn.to_array(), "translation": at.to_array(), "children": under })
    };
    let mut nodes: Vec<_> = (0..many).map(node).collect();
    let mut j = json!({ "scenes": [{ "nodes": [0] }] });
    if seen {
        let corners = [[0.0, 0.0, 0.0], [0.01, 0.0, 0.0], [0.0, 0.01, 0.0]].concat().repeat(many);
        let place = add(bytes(&corners), 5126, many * 3, "VEC3");
        let joints = add((0..many * 3).flat_map(|i| [(i / 3) as u8, 0, 0, 0]).collect(), 5121, many * 3, "VEC4");
        let holds = add(bytes(&[1.0, 0.0, 0.0, 0.0].repeat(many * 3)), 5126, many * 3, "VEC4");
        let look = json!({ "POSITION": place, "JOINTS_0": joints, "WEIGHTS_0": holds });
        j["meshes"] = json!([{ "primitives": [{ "attributes": look }] }]);
        j["skins"] = json!([{ "joints": (0..many).collect::<Vec<_>>() }]);
        nodes.push(json!({ "mesh": 0, "skin": 0 }));
        j["scenes"][0]["nodes"] = json!([0, many]);
    }
    if let Some(to) = to {
        let clock = add(bytes(&[0.0, 1.0]), 5126, 2, "SCALAR");
        let (mut ways, mut tracks) = (Vec::new(), Vec::new());
        for i in 0..many {
            let ((a, b), (c, d)) = (own(from, i), own(to, i));
            let turns = add(bytes(&[a.to_array(), c.to_array()].concat()), 5126, 2, "VEC4");
            let moves = add(bytes(&[b.to_array(), d.to_array()].concat()), 5126, 2, "VEC3");
            for (out, path) in [(turns, "rotation"), (moves, "translation")] {
                ways.push(json!({ "sampler": tracks.len(), "target": { "node": i, "path": path } }));
                tracks.push(json!({ "input": clock, "output": out }));
            }
        }
        j["animations"] = json!([{ "name": "Raise", "channels": ways, "samplers": tracks }]);
    }
    (j["nodes"], j["bufferViews"], j["accessors"]) = (nodes.into(), views.into(), lists.into());
    j["buffers"] = json!([{ "byteLength": data.len() }]);
    glb(&j, &data)
}

/// A `.glb` with a head of two parts on one bone: a board that looks to the front, 1 wide and 2 high, and small teeth. Both can
/// `open`, which brings them 1 to the right, and only the board can `blink`, which brings its upper corners 1 up, and is written as
/// the few corners that move. In `Nod` nothing happens, and in `Talk` it opens, until after a second it is open.
fn head(curves: bool) -> Vec<u8> {
    let bytes = |all: &[f32]| all.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
    let (mut data, mut views, mut lists) = (Vec::new(), Vec::new(), Vec::new());
    let mut add = |part: Vec<u8>, count: usize, shape: &str| {
        lists.push(json!({ "bufferView": views.len(), "componentType": 5126, "count": count, "type": shape }));
        views.push(json!({ "buffer": 0, "byteOffset": data.len(), "byteLength": part.len() }));
        data.extend(part);
        lists.len() - 1
    };
    let board = |x: f32, y: f32, high: f32, z: f32| {
        let [a, b, c, d] = [[-x, y, z], [x, y, z], [x, y + high, z], [-x, y + high, z]];
        [a, b, c, a, c, d].concat()
    };
    let (skin, teeth) = (add(bytes(&board(0.5, 0.0, 2.0, 0.0)), 6, "VEC3"), add(bytes(&board(0.1, 0.5, 0.2, 0.1)), 6, "VEC3"));
    let front = add(bytes(&[0.0, 0.0, 1.0].repeat(6)), 6, "VEC3");
    let right = add(bytes(&[1.0, 0.0, 0.0].repeat(6)), 6, "VEC3");
    let clock = add(bytes(&[0.0, 1.0]), 2, "SCALAR");
    let still = add(bytes(&[0.0; 6]), 2, "VEC3");
    // For each of the two moments the board has two numbers and the teeth one; with curves three times as many.
    let (two, one) = if curves {
        let odd = 7.0;
        (vec![odd, odd, 0.0, 0.0, odd, odd, odd, odd, 1.0, 0.0, odd, odd], vec![odd, 0.0, odd, odd, 1.0, odd])
    } else {
        (vec![0.0, 0.0, 1.0, 0.0], vec![0.0, 1.0])
    };
    let (two, one) = (add(bytes(&two), two.len(), "SCALAR"), add(bytes(&one), one.len(), "SCALAR"));
    // The third, fifth and sixth corner of the board are its upper ones.
    let (which, far) = (views.len(), views.len() + 1);
    for part in [vec![2_u8, 4, 5, 0], bytes(&[0.0, 1.0, 0.0].repeat(3))] {
        views.push(json!({ "buffer": 0, "byteOffset": data.len(), "byteLength": part.len() }));
        data.extend(part);
    }
    let blink = lists.len();
    lists.push(json!({ "componentType": 5126, "count": 6, "type": "VEC3", "sparse": { "count": 3,
        "indices": { "bufferView": which, "componentType": 5121 }, "values": { "bufferView": far } } }));
    let way = |sampler: usize, node: usize, path: &str| json!({ "sampler": sampler, "target": { "node": node, "path": path } });
    let track =
        |out: usize| json!({ "input": clock, "output": out, "interpolation": if curves { "CUBICSPLINE" } else { "LINEAR" } });
    let j = json!({
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": "neck", "children": [1, 2] }, { "name": "skin", "mesh": 0 }, { "name": "teeth", "mesh": 1 }],
        "meshes": [
            { "primitives": [{ "attributes": { "POSITION": skin, "NORMAL": front }, "targets": [{ "POSITION": right }, { "POSITION": blink }] }],
              "extras": { "targetNames": ["open", "blink"] } },
            { "primitives": [{ "attributes": { "POSITION": teeth }, "targets": [{ "POSITION": right }] }], "extras": { "targetNames": ["open"] } },
        ],
        "animations": [
            { "name": "Nod", "channels": [way(0, 0, "translation")], "samplers": [{ "input": clock, "output": still }] },
            { "name": "Talk", "channels": [way(0, 1, "weights"), way(1, 2, "weights")], "samplers": [track(two), track(one)] },
        ],
        "bufferViews": views, "accessors": lists, "buffers": [{ "byteLength": data.len() }],
    });
    glb(&j, &data)
}

/// A rule and a movement show the faces of a model, in the size of each kind, and the world knows nothing of it.
#[test]
fn faces_move_as_rules_and_movements_say() {
    let open = |file: Vec<u8>, rules: &str| {
        let kind = |high: u32| {
            format!(
                r#"{{ "shape": "box 1 {high} 1", "model": "a.glb", "body": "none", "moves": {{ "idle": "Nod", "talk": "Talk" }} }}"#
            )
        };
        let json = format!(
            r#"{{ "smolengine": 1, "name": "T", "kinds": {{ "small": {}, "tall": {} }},
            "levels": {{ "a": [{{ "kind": "small", "at": [0, 1, 0] }}, {{ "kind": "tall", "at": [20, 2, 0] }}] }} }}"#,
            kind(2),
            kind(4)
        );
        Game::open(&json, rules, &|_| Ok(file.clone())).map(Rc::new).map_err(|e| e.join("\n"))
    };
    // After some ticks: how much is seen of `open` and `blink` of both, and the hash of the world.
    let after = |file: Vec<u8>, rules: &str, ticks: u32| {
        let sim = Sim::new(&open(file, rules).unwrap(), 1, 0).unwrap_or_else(|e| panic!("{e:?}"));
        for _ in 0..ticks {
            sim.step(Keys::default()).unwrap();
        }
        let (w, g) = (sim.world(), &sim.shared.game);
        let mut all = Vec::new();
        w.things.iter().for_each(|t| g.kinds[t.kind].figure.as_ref().unwrap().feels(&t.motion, 0, &mut all));
        (all, w.hash())
    };
    let near = |a: f32, b: f32| (a - b).abs() < 0.03;
    let rule = |what: &str| format!("fn small_tick(g, me) {{ if tick() == 5 {{ {what} }} }}");

    let game = open(head(false), "").unwrap();
    let figures: Vec<&Figure> = game.kinds.iter().filter_map(|k| k.figure.as_ref()).collect();
    assert_eq!(figures[0].faces.names, ["open", "blink"]);
    // Six corners of each part open, and three blink. The tall one moves twice as far.
    let far = |f: &Figure| f.faces.list.iter().map(|m| m[0].abs() + m[1].abs()).fold(0.0, f32::max);
    assert!(figures[0].faces.list.len() == 15 && near(far(figures[0]), 1.0) && near(far(figures[1]), 2.0));

    let plain = after(head(false), "", 40);
    let half = after(head(false), &rule("face(me, \"open\", 0.5);"), 40);
    assert!(near(half.0[0], 0.5) && half.0[2] == 0.0 && plain.0[0] == 0.0, "{half:?}");
    assert_eq!(plain.1, half.1);
    let slow = after(head(false), &rule("face(me, \"open\", 1, 1);"), 35).0[0];
    assert!((0.4..0.6).contains(&slow), "{slow}");

    // The movement opens it, whichever way its numbers are written, and a rule counts more.
    for curves in [false, true] {
        let talks = after(head(curves), &rule("act(me, \"talk\");"), 35).0;
        assert!((0.35..0.65).contains(&talks[0]) && talks[2] == 0.0, "{curves}: {talks:?}");
    }
    assert!(near(after(head(false), &rule("act(me, \"talk\"); face(me, \"open\", 0.1, 0);"), 50).0[0], 0.1));

    // The eyes close now and then by themselves, and not when a rule holds them open.
    let most = |rules: &str| (0..30).map(|i| after(head(false), rules, 10 + i * 9).0[1]).fold(0.0, f32::max);
    assert!(most("") > 0.3 && near(most(&rule("face(me, \"blink\", 0.01);")), 0.01));

    let says = |what: &str| Sim::new(&open(head(false), &rule(what)).unwrap(), 1, 0).err().unwrap_or_default().join("\n");
    assert!(says("face(me, \"opens\");").contains("open"), "{}", says("face(me, \"opens\");"));

    // What the browser gets has the same faces.
    let light = smolengine::squeeze::lighter(&head(false), &["Nod"].into()).unwrap();
    let [light, whole] = [light, head(false)].map(|f| smolengine::model::read(&f).unwrap().bones.unwrap());
    let same = |(a, b): (&[f32; 8], &[f32; 8])| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01);
    assert!(light.faces.list.len() == whole.faces.list.len() && light.faces.names == whole.faces.names);
    assert!(light.faces.list.iter().zip(&whole.faces.list).all(same));

    // A file with broken faces can still be seen, without them.
    let mut odd = head(false);
    let which = odd.windows(4).position(|w| w == [2, 4, 5, 0]).unwrap();
    odd[which] = 200;
    let odd = smolengine::model::read(&odd).unwrap();
    let faces = &odd.bones.unwrap().faces;
    assert!(faces.names.is_empty() && faces.list.is_empty() && faces.lost.is_some());
    // A small file that means a great deal of work is given up soon.
    let file = head(false);
    let long = u32::from_le_bytes(file[12..16].try_into().unwrap()) as usize;
    let mut j: Json = serde_json::from_slice(&file[20..20 + long]).unwrap();
    for (i, mesh) in j["meshes"].as_array_mut().unwrap().iter_mut().enumerate() {
        let mut part = mesh["primitives"][0].clone();
        part["targets"] = vec![part["targets"][0].clone(); 256 + i].into();
        mesh["weights"] = vec![1; 256].into();
        mesh["primitives"] = vec![part; 4000].into();
    }
    let begun = std::time::Instant::now();
    let all = smolengine::model::read(&glb(&j, &file[28 + long..])).unwrap();
    assert!(all.bones.unwrap().faces.lost.is_some() && begun.elapsed().as_secs() < 10, "{:?}", begun.elapsed());
    assert!(odd.mesh.vertices.iter().all(|v| v.color[3] < smolengine::mesh::FACE));
}

/// The form that one sees moves with a face, and so does its shadow, near by and as the simpler form of far away.
#[cfg(not(target_env = "musl"))]
#[test]
fn a_face_and_its_shadow_are_drawn_where_it_moves() {
    use smolengine::render::Renderer;
    const SIZE: (u32, u32) = (320, 180);
    let see = |style: &str, rules: &str| {
        let json = format!(
            r##"{{ "smolengine": 1, "name": "T", "look": {{ "style": "{style}", "camera": [0, 0, 10], "follow": "aim", "sun": [0, 1, 1.5] }}, "kinds": {{
            "aim": {{ "body": "none" }}, "wall": {{ "shape": "box 30 30 1", "body": "none", "color": "#ffffff" }},
            "small": {{ "shape": "box 1 2 1", "model": "a.glb", "color": "#ff0000", "body": "none", "moves": {{ "idle": "Nod" }} }} }},
            "levels": {{ "a": [{{ "kind": "aim", "at": [0, 0, 0] }}, {{ "kind": "wall", "at": [0, 0, -1.5] }}, {{ "kind": "small", "at": [0, 0, 0] }}] }} }}"##
        );
        let game = Rc::new(Game::open(&json, rules, &|_| Ok(head(false))).unwrap());
        let mut r = match pollster::block_on(Renderer::offscreen(&game)) {
            Ok(r) => r,
            Err(e) if cfg!(target_os = "macos") => panic!("{e}"),
            Err(_) => return None,
        };
        let sim = Sim::new(&game, 1, 0).unwrap();
        (0..30).for_each(|_| sim.step(Keys::default()).unwrap());
        r.draw(&game, &sim.world(), SIZE, &Extra::default());
        r.draw(&game, &sim.world(), SIZE, &Extra::default());
        let all = r.pixels().unwrap();
        // The middle from left to right of what is red, and of what is dark on the wall.
        let middle = |fits: &dyn Fn([u8; 3]) -> bool| {
            let found: Vec<u32> =
                (0..SIZE.0 * SIZE.1).filter(|i| fits([0, 1, 2].map(|c| all[(i * 4 + c) as usize]))).map(|i| i % SIZE.0).collect();
            assert!(found.len() > 200, "{style}: {}", found.len());
            found.iter().sum::<u32>() as f32 / found.len() as f32
        };
        let light = all.as_chunks::<4>().0.iter().map(|p| p[1]).max().unwrap();
        Some((middle(&|[r, g, _]| r / 2 > g.max(20)), middle(&|[r, g, _]| r / 2 < g && g < light / 4 * 3)))
    };
    // One unit is 21.7 pixels wide in the middle, and less at the wall.
    for style in ["toy", "real"] {
        let Some(shut) = see(style, "") else { return };
        let open = see(style, "fn small_start(g, me) { face(me, \"open\", 1, 0); }").unwrap();
        assert!((19.0..24.0).contains(&(open.0 - shut.0)), "{style}: {shut:?} {open:?}");
        assert!((15.0..24.0).contains(&(open.1 - shut.1)), "{style}, its shadow: {shut:?} {open:?}");
    }
}

/// The movements of another file: that one is twice as large, lets its arms hang, names and turns its bones in another way, and has
/// nothing to draw. Here the arms are held out.
#[test]
fn movements_come_from_a_file_with_other_bones() {
    // What hangs on what, and where it is. The arm follows.
    const BODY: [(&str, &str, usize, f32, f32); 10] = [
        ("Hips", "mixamorig:hips", 0, 0.0, 1.0),
        ("LeftUpLeg", "mixamorig:LEFT_UP_LEG", 0, 0.1, 0.9),
        ("LeftLeg", "calf_l", 1, 0.1, 0.5),
        ("LeftFoot", "mixamorig:left_foot", 2, 0.1, 0.1),
        ("RightUpLeg", "Thigh.R", 0, -0.1, 0.9),
        ("RightLeg", "Bip001 R Calf", 4, -0.1, 0.5),
        ("RightFoot", "mixamorig:right_foot", 5, -0.1, 0.1),
        ("Spine", "trunk", 0, 0.0, 1.2),
        ("Head", "mixamorig:head", 7, 0.0, 1.6),
        ("LeftArm", "upperarm_l", 7, 0.2, 1.4),
    ];
    let odd = |i: usize| Quat::from_rotation_x(i as f32) * Quat::from_rotation_z(0.7 * i as f32 + 1.0);
    let mut here: Vec<Bone> = BODY.iter().map(|b| (b.0, b.2, Quat::IDENTITY, Vec3::new(b.3, b.4, 0.0))).collect();
    let mut there: Vec<Bone> = BODY.iter().enumerate().map(|(i, b)| (b.1, b.2, odd(i), Vec3::new(b.3, b.4, 0.0) * 2.0)).collect();
    here.push(("LeftForeArm", 9, Quat::IDENTITY, Vec3::new(0.5, 1.4, 0.0)));
    here.push(("LeftHand", 10, Quat::IDENTITY, Vec3::new(0.8, 1.4, 0.0)));
    there.push(("lowerarm_l", 9, odd(10), Vec3::new(0.4, 2.2, 0.0)));
    there.push(("mixamorig:left_hand", 10, odd(11), Vec3::new(0.4, 1.6, 0.0)));
    // The hips go down, the upper arm points up, the lower one to the front, and the hand turns with that.
    let (up, front) = (Quat::from_rotation_z(std::f32::consts::PI), Quat::from_rotation_arc(Vec3::NEG_Y, Vec3::Z));
    let mut raised = there.clone();
    raised.iter_mut().for_each(|b| b.3.y -= 0.6);
    for (i, turn) in [(9, up), (10, front), (11, front)] {
        raised[i].2 = turn * raised[i].2;
    }
    raised[10].3 = raised[9].3 + Vec3::Y * 0.6;
    raised[11].3 = raised[10].3 + Vec3::Z * 0.6;
    let good = skeleton(&there, false, Some(&raised));
    let (library, model) = (std::cell::RefCell::new(good.clone()), skeleton(&here, true, None));
    // A second model for the same file, with one bone more.
    let tail = skeleton(&[&here[..], &[("Tail", 0, Quat::IDENTITY, Vec3::new(0.0, 1.0, -0.3))]].concat(), true, None);
    let stone = skeleton(&[("Stone", 0, Quat::IDENTITY, Vec3::ZERO), ("Top", 0, Quat::IDENTITY, Vec3::Y)], true, None);
    let open = |kind: &str| {
        let json = format!(
            r#"{{ "smolengine": 1, "name": "T", "kinds": {{ "a": {{ "shape": "box 1 1.51 1", "body": "none", {kind} }},
            "b": {{ "shape": "box 1 1.51 1", "body": "none", "model": "tail.glb", "clips": "library.glb", "moves": {{ "idle": "Raise" }} }} }},
            "levels": {{ "a": [{{ "kind": "a", "at": [0, 0, 0] }}] }} }}"#
        );
        Game::open(&json, "", &|path| {
            let all = [("library.glb", &*library.borrow()), ("tail.glb", &tail), ("stone.glb", &stone), ("a.glb", &model)];
            all.iter().find(|f| f.0 == path).map(|f| f.1.clone()).ok_or("no such file".into())
        })
    };
    let game = open(r#""model": "a.glb", "clips": "library.glb", "moves": { "idle": "Raise" }"#).unwrap();
    for (which, kind) in game.kinds.iter().enumerate() {
        let figure = kind.figure.as_ref().unwrap();
        let (mut m, mut rows) = (Motion::new(0, 0.0, Some(figure)), Vec::new());
        let first = bones(figure, &m);
        // To just before its end, as it begins again then.
        (0..59).for_each(|_| m.step(figure, 0.0, [0.0; 2], None));
        figure.pose(&m, 0, None, &mut rows);
        let all: Vec<Vec3> = bones(figure, &m).into_iter().map(Vec3::from).collect();
        // Turns as there, lengths as here. One bone comes before those of the file.
        for (a, b, to) in [(10, 11, Vec3::Y * 0.3), (11, 12, Vec3::Z * 0.3), (2, 3, Vec3::NEG_Y * 0.4), (1, 8, Vec3::Y * 0.2)] {
            assert!((all[b] - all[a]).distance(to) < 0.03, "{which}: from {a} to {b} it goes {}", all[b] - all[a]);
        }
        let down = all[1].y - first[1][1];
        assert!((down + 0.3).abs() < 0.02, "half as far as there: {down}");
        // Held out, it pointed along x. It points where the lower arm does, as there.
        let hand = Vec3::new(rows[12 * 12], rows[12 * 12 + 4], rows[12 * 12 + 8]);
        assert!(hand.normalize().distance(Vec3::Z) < 0.1, "{hand}");
    }
    let note = |i: usize| game.kinds[i].note.clone().unwrap();
    assert!(!note(0).contains("partner") && note(1).contains("without a partner in library.glb"), "{} {}", note(0), note(1));
    assert!(note(1).ends_with("as they are: Tail"), "{}", note(1));
    for (kind, says) in [
        (r#""model": "stone.glb", "clips": "library.glb""#, "no bone there has the name of one here: there are mixamorig:hips"),
        (r#""model": "a.glb", "clips": "a.glb""#, "it has no movements"),
        (r#""model": "library.glb""#, "nothing to draw"),
        (r#""model": "a.glb", "clips": 5"#, "must be text"),
        (r#""clips": "library.glb""#, "needs a \"model\" with bones"),
        (r#""model": "a.glb", "clips": "library.glb", "moves": { "hit": "Rise" }"#, "did you mean \"Raise\""),
    ] {
        let said = open(kind).unwrap_err().join("\n");
        assert!(said.contains(says), "{said}");
    }
    // A broken file may look odd or be refused, but nothing may break.
    for n in (0..good.len()).step_by(3) {
        library.borrow_mut()[n] ^= 0x55;
        if let Ok(game) = open(r#""model": "a.glb", "clips": "library.glb""#) {
            bones(game.kinds[1].figure.as_ref().unwrap(), &Motion::new(0, 0.0, game.kinds[1].figure.as_ref()));
        }
        library.borrow_mut()[n] = good[n];
    }
}

#[test]
fn who_goes_limp_falls_lies_still_and_gets_up() {
    // It runs into a wall, falls down there, and something is thrown at it.
    let rules = r#"fn walker_start(g, me) { create("floor", 0, 0.5, 21.6); }
        fn walker_tick(g, me) {
            me.vz = 3.0;
            if tick() == 30 { limp(me); }
            if tick() == 200 { let o = create("thing", me.x + 1, 0.5, me.z); blast(o, 3, 4); remove(o); }
            if tick() > 600 { me.vz = 0.0; limp(me, false); }
        }"#;
    let sim = played("", rules, 0).unwrap();
    let game = &sim.shared.game;
    let kind = game.kind("walker").unwrap();
    // Where its bones are, seen as they are drawn, and where it is.
    let now = || {
        let (w, i) = (sim.world(), sim.world().alive(kind).next().unwrap());
        let (mut rows, t) = (Vec::new(), &w.things[i]);
        game.kinds[kind].figure.as_ref().unwrap().pose_limp(&t.motion, 0, None, w.lies(i), &mut rows);
        (rows.chunks(12).map(|b| b[7] + t.at[1]).collect::<Vec<f32>>(), t.at, w.hash())
    };
    let to = |tick: u32| {
        while sim.world().tick < tick {
            sim.step(Keys::default()).unwrap();
        }
    };
    to(30);
    let stands = now();
    assert!(stands.0[HEAD] > 1.4, "{stands:?}");
    to(60);
    let half = sim.snapshot();
    to(199);
    let lies = now();
    assert!(lies.0.iter().skip(1).all(|y| (-0.05..0.75).contains(y)) && lies.0[HEAD] < 0.5, "{lies:?}");
    to(230);
    assert!(now().1 != lies.1, "a blast throws it");
    to(500);
    let (still, hash) = (now(), format!("{:?}", now().0));
    to(600);
    assert_eq!((still.1, hash), (now().1, format!("{:?}", now().0)), "it lies still");
    to(660);
    let (up, w) = (now(), sim.world());
    assert!(up.0[HEAD] > 1.4 && (up.1[1] - 0.91).abs() < 0.02, "{up:?}");
    assert!(w.stuck_together(game, &sim.shared.shapes).is_empty() && w.limps() == 0);
    drop(w);
    sim.restore(&half);
    to(660);
    assert_eq!(now(), up, "the same again");
    for (rule, says) in [("limp(o);", "needs a \"shape\", and a \"model\""), ("limp(me, 3);", "limp")] {
        let said =
            played("", &format!("fn walker_start(g, me) {{ let o = create(\"thing\", 0, 5, 0); {rule} }}"), 1).err().unwrap();
        assert!(said.contains(says), "{said}");
    }
}

/// What a kind goes through does not stop it when it is limp either.
#[test]
fn who_is_limp_still_goes_through_what_it_passes() {
    let falls = |more: &str, wall: &str| {
        let rules = format!(
            "fn walker_tick(g, me) {{ if tick() == 20 {{ limp(me); }} me.vz = 3.0; }} fn walker_start(g, me) {{ {wall} }}"
        );
        let sim = played(more, &rules, 120).unwrap();
        let w = sim.world();
        assert_eq!(w.limps(), 1);
        w.things[w.alive(sim.shared.game.kind("walker").unwrap()).next().unwrap()].at
    };
    let wall = r#"create("step", 0, 0.5, 1.8);"#;
    let passes = r#", "passes": ["step"]"#;
    assert!(apart(falls(passes, wall), falls(passes, "")) < 0.01);
    assert!(apart(falls("", wall), falls("", "")) > 0.1, "others bump into it");
}

/// Rays meet who lies there and not who stood there, and nobody gets up where there is no room.
#[test]
fn who_is_limp_is_met_where_the_body_lies() {
    let rules = r#"fn walker_tick(g, me) {
        if tick() == 1 { limp(me); }
        if tick() == 200 {
            let n = 0;
            for z in -12..13 {
                let high = create("eye", me.x - 3, 1.4, me.z + z * 0.1);
                if probe(high, 6, 0, 0) != () { n += 100; }
                remove(high);
                // Between its legs is nothing.
                let met = 0;
                for x in -4..5 {
                    let over = create("eye", me.x + x * 0.1, 2.5, me.z + z * 0.1);
                    if probe(over, 0, -2.45, 0) != () { met = 1; }
                    remove(over);
                }
                n += met;
            }
            print(n);
            create("roof", me.x, 1.6, me.z);
        }
        if tick() == 210 { print(limp(me, false)); remove(nearest(me, "roof")); }
        if tick() == 212 { print(limp(me, false)); }
    }"#;
    let sim = played("", rules, 220).unwrap();
    let events = sim.shared.events.borrow();
    let said: Vec<&str> =
        events.iter().filter_map(|e| if let What::Print(t) = &e.what { Some(t.as_str()) } else { None }).collect();
    assert!((12..=25).contains(&said[0].parse::<i32>().unwrap()), "{said:?}");
    assert_eq!(said[1..], ["true", "false"]);
}

/// Under water it comes up, lies there, and goes along with a river. In a copy of the world it does the same.
#[test]
fn who_is_limp_floats_and_drifts() {
    let lake = |flow: &str| {
        let more = format!(r#" }}, "lake": {{ "shape": "plane 90 90", "body": "trigger", "liquid": 2 {flow}"#);
        let rules = r#"fn walker_start(g, me) { create("lake", 0, 4, 0); }
            fn walker_tick(g, me) { if tick() == 20 { limp(me); } }"#;
        let sim = played(&more, rules, 300).unwrap();
        let then = sim.snapshot();
        let after = || {
            (0..300).for_each(|_| sim.step(Keys::default()).unwrap());
            let w = sim.world();
            (w.things[w.alive(sim.shared.game.kind("walker").unwrap()).next().unwrap()].at, w.hash())
        };
        let first = after();
        sim.restore(&then);
        assert_eq!(after(), first);
        first.0
    };
    // The place of somebody limp is 0.91 over the lowest part of the body.
    let (still, drifts) = (lake(""), lake(r#", "flow": [1, 0, 0]"#));
    assert!((3.3..4.0).contains(&(still[1] - 0.91)), "it lies in the water, not on the ground: {still:?}");
    assert!((drifts[0] - still[0] - 9.6).abs() < 1.0, "{drifts:?}");
}
