//! Pointing at things with a mouse, a finger or a script.

use smolengine::find::{Search, find};
use smolengine::link::{Link, Wire};
use smolengine::live::{Live, Touch};
use smolengine::picture::camera;
use smolengine::play::Inputs;
use smolengine::run::{Play, play};
use smolengine::sim::Sim;
use smolengine::world::Game;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::rc::Rc;

const TICK: f64 = 1.0 / 60.0;

/// Ghosts walk over a floor. Whoever clicks shoots where the pointer is.
const ABOVE: &str = r##"{ "smolengine": 1, "name": "Above", "gravity": 0,
  "controls": { "fire": "Mouse", "left": "A" },
  "look": { "camera": [0, 12, 6] }, "game": { "hits": 0, "seen": "", "x": 0.0, "z": 0.0 },
  "kinds": {
    "me": { "shape": "capsule .4 1.6", "body": "character" },
    "ghost": { "shape": "sphere .5", "body": "trigger" },
    "shot": { "shape": "sphere .1", "body": "trigger" },
    "floor": { "shape": "box 40 1 40", "body": "fixed" }
  },
  "levels": { "one": [{ "kind": "floor", "at": [0, -0.5, 0] }, { "kind": "me", "at": [0, 0.81, 0] },
    { "kind": "ghost", "at": [4, 0.8, 0] }, { "kind": "ghost", "at": [-6, 0.8, 3] }] } }"##;
const SHOOTS: &str = r#"
fn me_tick(g, me) {
  aim(me);
  let t = aimed();
  g.seen = if t == () { "" } else { t.kind };
  let p = spot();
  g.x = p.x; g.z = p.z;
  if pressed("fire") { shoot(create("shot", me.x, me.y, me.z), 20); }
}
fn shot_touch(g, me, other) { if other.kind == "ghost" { g.hits += 1; remove(other); remove(me); } }
"#;

fn above() -> Rc<Game> {
    Rc::new(Game::parse(ABOVE, SHOOTS).unwrap())
}

fn run(game: &Rc<Game>, input: &str, expect: &[&str]) -> u64 {
    let p = Play { input: input.into(), expect: expect.iter().map(|e| e.to_string()).collect(), ..Play::default() };
    let r = play(game, &p).unwrap();
    assert!(r.failures.is_empty(), "{input}: {:?}", r.failures);
    r.hash
}

#[test]
fn a_script_points_at_a_kind_or_a_place() {
    let g = above();
    run(&g, "aim ghost; wait 2", &["seen == \"ghost\"", "me.turn > 89 && me.turn < 91"]);
    run(&g, "aim ghost; tap fire; wait 40", &["hits == 1"]);
    // The first one is gone by then, so it turns to the other.
    run(&g, "aim ghost; tap fire; wait 40; tap fire; wait 40", &["hits == 2"]);
    run(&g, "aim 0,0,-7; tap fire; wait 40", &["hits == 0", "seen == \"floor\"", "z == -7", "abs(me.turn) == 180"]);
    let p = Play { input: "aim 0,0,-7 30".into(), until: vec!["z == -7".into()], ..Play::default() };
    assert_eq!(play(&g, &p).unwrap().ticks, 31, "not before its tick");
    for (bad, why) in [
        ("aim gost", "did you mean \"ghost\"?"),
        ("aim 1,2", "three numbers"),
        ("aim", "aim <kind>"),
        ("aim ghost soon", "not a time"),
        ("aim 1,NaN,2", "three numbers"),
        ("aim2 1,2,9e9", "three numbers"),
    ] {
        let e = Inputs::of(&g, bad).unwrap_err().join("\n");
        assert!(e.contains(why), "{bad}: {e}");
    }
    let quiet = Game::parse(ABOVE, "fn aim(a) { a } fn me_tick(g, me) { aim(1); }").unwrap();
    assert!(!quiet.aims && Inputs::of(&quiet, "aim ghost").unwrap_err()[0].contains("does nothing"));
}

#[test]
fn the_mouse_points_at_what_is_under_it() {
    let mut l = Live::new(ABOVE, SHOOTS, None).unwrap();
    let field = |l: &Live, n: usize| l.sim.world().game[n].to_string();
    l.advance(TICK);
    assert_eq!((field(&l, 1), l.sim.world().aim), (String::new(), [None; 2]), "nobody has pointed yet");
    // The player is in the middle of the picture, and the ghost to the right of it.
    let size = (960, 540);
    l.point((480.0, 270.0), size);
    l.advance(TICK);
    assert_eq!(field(&l, 1), "me");
    let right = (481..960).find(|x| {
        l.point((*x as f32, 270.0), size);
        l.advance(TICK);
        field(&l, 1) == "ghost"
    });
    let x: f32 = field(&l, 2).parse().unwrap();
    assert!(right.is_some() && (3.4..4.6).contains(&x), "{right:?} {x}");
    l.key("Mouse", true);
    (0..40).for_each(|_| drop(l.advance(TICK)));
    assert_eq!(field(&l, 0), "1");
    // Beside the floor it is as high as the player.
    l.point((480.0, 1.0), size);
    l.advance(TICK);
    assert!(l.sim.world().aim[0].is_some());
}

/// The same from the eyes of the player, with a wall and a ghost high up behind a gap.
const EYES: &str = r##"{ "smolengine": 1, "name": "Eyes", "controls": { "fire": "Mouse", "walk": "W" }, "look": { "view": "eyes" },
  "game": { "hits": 0, "seen": "" },
  "kinds": {
    "me": { "shape": "capsule .4 1.6", "body": "character" },
    "ghost": { "shape": "sphere .5", "body": "trigger" },
    "shot": { "shape": "sphere .1", "body": "trigger" },
    "floor": { "shape": "box 60 1 60", "body": "fixed" }
  },
  "first": "one", "levels": { "one": [{ "kind": "floor", "at": [0, -0.5, 0] }, { "kind": "me", "at": [0, 0.81, 0], "turn": 90 },
    { "kind": "ghost", "at": [0, 6, 10] }], "two": [{ "kind": "me", "at": [0, 0.81, 0], "turn": -45 }] } }"##;
const SEES: &str = r#"
fn me_tick(g, me) {
  aim(me);
  ahead(me, held("walk") * 4);
  let t = aimed();
  g.seen = if t == () { "" } else { t.kind };
  if pressed("fire") { shoot(create("shot", me.x, me.y + 0.5, me.z), 40); }
}
fn shot_touch(g, me, other) { if other.kind == "ghost" { g.hits += 1; remove(other); level("two"); } }
"#;

#[test]
fn the_mouse_turns_who_looks_through_the_eyes_of_the_player() {
    for view in ["eyes", "behind"] {
        let mut l = Live::new(&EYES.replace("eyes", view), SEES, None).unwrap();
        let turn = |l: &Live| l.sim.world().followed(&l.game, 0).unwrap().turn;
        l.advance(TICK);
        assert!(l.steers() && (turn(&l) - 90.0).abs() < 0.01, "it begins where the player looks");
        // To the left, so that it looks along z, and up to the ghost.
        l.steer(-45.0, 10.0);
        l.advance(TICK);
        assert!((turn(&l) - 135.0).abs() < 0.1, "{}", turn(&l));
        l.steer(135.0, -20.0);
        let found = (0..80).find(|_| {
            l.steer(0.0, 0.5);
            l.advance(TICK);
            l.sim.world().game[1].to_string() == "ghost"
        });
        assert!(found.is_some() && turn(&l).abs() < 0.1, "{view}: {found:?} {}", turn(&l));
        let hash = |l: &Live| l.sim.world().hash();
        l.key("Mouse", true);
        (0..40).for_each(|_| drop(l.advance(TICK)));
        assert_eq!(l.sim.world().level, 1, "{view}: the shot flies where the middle of the picture is");
        // A new level begins with its own way to look.
        assert!((turn(&l) + 45.0).abs() < 0.1 && hash(&l) != 0, "{view}: {}", turn(&l));
        l.pause();
        assert!(!l.steers());
    }
}

#[test]
fn the_search_points_by_itself() {
    let search = |g: &Rc<Game>, goals: &[&str]| {
        find(g, &Search { goals: goals.iter().map(|g| g.to_string()).collect(), ..Search::default() }).unwrap().play.input
    };
    let keys = search(&above(), &["hits == 2"]);
    assert!(keys.contains("aim ghost") && keys.contains("fire"), "{keys}");
    let eyes = Rc::new(Game::parse(EYES, SEES).unwrap());
    let keys = search(&eyes, &["level == \"two\""]);
    assert!(keys.contains("aim ghost"), "{keys}");
}

#[test]
fn what_players_point_at_is_part_of_the_world() {
    let g = above();
    assert_ne!(run(&g, "wait 5", &[]), run(&g, "aim 0,0,-7; wait 5", &[]));
    let (a, b) = (Sim::new(&g, 1, 0).unwrap(), Sim::new(&g, 1, 0).unwrap());
    let input = Inputs::of(&g, "aim ghost; tap fire; wait 9; aim 1,0,1; tap fire; wait 30").unwrap();
    (0..20).for_each(|t| a.step(input.keys(t)).unwrap());
    b.restore(&a.snapshot());
    (20..40).for_each(|t| [&a, &b].iter().for_each(|s| s.step(input.keys(t)).unwrap()));
    assert_eq!(a.world().hash(), b.world().hash());
}

/// Bytes on their way to another game in this program.
#[derive(Clone, Default)]
struct Pipe(Rc<RefCell<VecDeque<u8>>>, Rc<RefCell<VecDeque<u8>>>);

impl Read for Pipe {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        let mut from = self.0.borrow_mut();
        if from.is_empty() { Err(ErrorKind::WouldBlock.into()) } else { from.read(to) }
    }
}

impl Write for Pipe {
    fn write(&mut self, from: &[u8]) -> std::io::Result<usize> {
        self.1.borrow_mut().write(from)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Wire for Pipe {}

/// Somebody who looks at values with the pointer does not change how the game goes on.
#[test]
fn tick_by_tick_a_game_ends_as_it_does_at_once() {
    let end = |one_by_one: bool| {
        let mut l = Live::new(EYES, SEES, None).unwrap();
        l.advance(TICK);
        l.steer(-45.0, 10.0);
        l.key("W", true);
        for i in 0..60 {
            if one_by_one {
                l.steps = Some(1);
                l.point((i as f32 * 5.0, 90.0), (320, 180));
                l.steer(40.0, 5.0);
            }
            l.advance(TICK);
        }
        let w = l.sim.world();
        (w.tick, w.hash())
    };
    assert_eq!(end(true), end(false));
}

#[test]
fn two_computers_point_each_with_its_own_mouse() {
    let json = EYES
        .replace(r#""view": "eyes""#, r#""view": "eyes", "follow": ["me", "you"]"#)
        .replace(r#""walk": "W""#, r#""walk": "W", "fire2": "MouseRight""#)
        .replace(r#""ghost": {"#, r#""you": { "shape": "capsule .4 1.6", "body": "character" }, "ghost": {"#)
        .replace(r#""at": [0, 6, 10] }"#, r#""at": [0, 6, 10] }, { "kind": "you", "at": [5, 0.81, 0] }"#);
    let rules = "fn me_tick(g, me) { aim(me); } fn you_tick(g, me) { aim(me, 2); if aimed(2) != () { g.seen = aimed(2).kind; }
        if pressed(\"fire2\") { shoot(create(\"shot\", me.x, me.y, me.z), 9, 2); } }";
    let pipe = Pipe::default();
    let other = Pipe(pipe.1.clone(), pipe.0.clone());
    let mut all = [(pipe, false), (other, true)].map(|(pipe, second)| {
        let mut l = Live::new(&json, rules, None).unwrap();
        l.welcome(Link::new(Box::new(pipe), second, 3), 0, 5, "");
        l
    });
    let pass = |all: &mut [Live; 2], ticks: u32| (0..ticks).for_each(|_| all.iter_mut().for_each(|l| drop(l.advance(TICK))));
    pass(&mut all, 2);
    // The first player looks along -z, and the second one along z and a little up.
    all[0].steer(-90.0, 0.0);
    all[1].steer(30.0, 20.0);
    all[1].key("Mouse", true);
    pass(&mut all, 30);
    assert!(all.iter().all(|l| l.mistake.is_empty() && l.link.is_some()), "{}", all[0].mistake);
    for l in &all {
        let w = l.sim.world();
        let turn = |kind: &str| w.things.iter().find(|t| l.game.kinds[t.kind].name == kind).unwrap().turn;
        assert!((turn("me").abs() - 180.0).abs() < 0.1 && (turn("you") + 30.0).abs() < 0.1, "{} {}", turn("me"), turn("you"));
        assert!(w.things.iter().any(|t| l.game.kinds[t.kind].name == "shot" && t.vel[1] > 2.0), "the second player shoots up");
    }
    // Each sees what its own player sees.
    let eyes = [0, 1].map(|n| camera(&all[n].game, &all[n].sim.world(), all[n].player(), None).0.x.round());
    assert_eq!(eyes, [0.0, 5.0]);
    while all[0].sim.world().tick != all[1].sim.world().tick {
        all[1].advance(TICK);
    }
    assert_eq!(all[0].sim.world().hash(), all[1].sim.world().hash());
}

/// How far a stick is down, and what was slid on the screen, count in the same tick on both sides.
#[test]
fn two_computers_share_sticks_and_settings() {
    let json = r#"{ "smolengine": 1, "name": "T", "controls": { "walk": "D", "walk2": "Right" }, "game": { "loud": 0.5, "far": 0.0, "far2": 0.0 },
        "kinds": { "one": { "body": "none" } }, "levels": { "a": [{ "kind": "one", "at": [0, 0, 0] }] },
        "hud": [{ "text": "Loud", "slider": "loud", "at": "center", "wide": 200 }] }"#;
    let rules = "fn one_tick(g, me) { g.far += amount(\"walk\"); g.far2 += amount(\"walk2\"); }";
    let pipe = Pipe::default();
    let other = Pipe(pipe.1.clone(), pipe.0.clone());
    let mut all = [(pipe, false), (other, true)].map(|(pipe, second)| {
        let mut l = Live::new(json, rules, None).unwrap();
        l.welcome(Link::new(Box::new(pipe), second, 3), 0, 5, "");
        l
    });
    all[0].lean("D", 0.2);
    all[1].lean("D", 0.6);
    all[1].finger(1, Touch::Down, (880.0, 360.0), (1280, 720));
    (0..30).for_each(|_| all.iter_mut().for_each(|l| drop(l.advance(TICK))));
    while all[0].sim.world().tick != all[1].sim.world().tick {
        all[1].advance(TICK);
    }
    let w = all[0].sim.world();
    let [far, far2, loud] = [0, 1, 2].map(|n| w.game[n].to_string().parse::<f32>().unwrap());
    assert!(loud > 0.5 && far > 1.0 && (far2 / far - 3.0).abs() < 0.01, "{loud} {far} {far2}");
    assert_eq!(w.hash(), all[1].sim.world().hash());
}
