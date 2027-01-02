//! What one hears behind walls, in rooms, and when somebody speaks.

use smolengine::audio::Voice;
use smolengine::live::Live;
use smolengine::run::{Play, play};
use smolengine::world::Game;
use std::rc::Rc;

const JSON: &str = include_str!("rooms/game.json");
const RULES: &str = include_str!("rooms/game.rhai");

/// The game with the player here, after so many ticks.
fn stands(at: &str, ticks: u32) -> Live {
    let mut l = Live::new(&JSON.replace("[-10, 1, -4]", at), RULES, None).unwrap();
    (0..ticks).for_each(|_| drop(next(&mut l)));
    l
}

fn next(l: &mut Live) -> [Vec<Voice>; 2] {
    let events = l.advance(1.0 / 60.0);
    l.heard(&events)
}

fn find(l: &mut Live, name: &str) -> Voice {
    let which = l.game.sounds.iter().position(|s| s.name == name).unwrap();
    *next(l).iter().flatten().find(|v| v.sound == which).unwrap_or_else(|| panic!("no {name}"))
}

#[test]
fn a_wall_makes_dull_and_a_door_does_not() {
    let radio = |at: &str| find(&mut stands(at, 5), "radio");
    // All three are 9 away from it: in front of the door, behind the wall, and in the hall.
    let (door, wall, hall) = (radio("[-0.9, 1, 0]"), radio("[8, 1, -12]"), radio("[14, 1, 3.6]"));
    assert!(hall.dull < 0.1 && door.dull < 0.5 && wall.dull == 1.0, "{door:?} {wall:?} {hall:?}");
    assert!(wall.sides[1] < hall.sides[0] * 0.6, "{wall:?} {hall:?}");
    // Without a place there is no wall, and without the word in game.json neither.
    let song = find(&mut stands("[8, 1, -12]", 5), "song");
    assert!(song.dull == 0.0 && song.echo == 0.0);
    let mut plain =
        Live::new(&JSON.replace("\"acoustics\": true,", "").replace("[-10, 1, -4]", "[8, 1, -12]"), RULES, None).unwrap();
    let radio = find(&mut plain, "radio");
    assert!(radio.dull == 0.0 && radio.echo == 0.0 && radio.sides[1] > wall.sides[1] * 2.0);
}

#[test]
fn a_room_rings_by_its_size_and_what_it_is_made_of_and_a_meadow_does_not() {
    let room = |json: &str| {
        let mut l = Live::new(&json.replace("[-10, 1, -4]", "[5, 1, 0]"), RULES, None).unwrap();
        (0..5).for_each(|_| drop(next(&mut l)));
        l.room()
    };
    let long = |r: [f32; 3]| r[1] + 2.0 * r[2];
    let stone = room(JSON);
    assert!((0.5..=1.0).contains(&stone.iter().sum::<f32>()) && long(stone) > 1.0, "{stone:?}");
    let wood = room(&JSON.replace("bricks", "planks").replace("cobbles", "planks").replace("tiles", "planks"));
    assert!(long(wood) < long(stone) - 0.3, "{wood:?} {stone:?}");
    let low = room(&JSON.replace("box 17 0.4 13", "box 17 8 13"));
    assert!(long(low) < long(stone), "{low:?} {stone:?}");
    assert_eq!(stands("[-20, 1, 0]", 60).room(), [0.0; 3]);
    // Whoever goes out is out after a moment.
    let mut l = stands("[1, 1, 0]", 5);
    assert!(l.room() != [0.0; 3]);
    l.key("A", true);
    (0..120).for_each(|_| drop(next(&mut l)));
    assert_eq!(l.room(), [0.0; 3]);
}

#[test]
fn music_goes_down_while_somebody_speaks() {
    let mut l = stands("[-10, 1, -4]", 5);
    let loud = |l: &mut Live, name: &str| find(l, name).sides[0];
    assert_eq!(loud(&mut l, "song"), 0.5);
    l.key("T", true);
    assert!((loud(&mut l, "song") - 0.1).abs() < 1e-6);
    // For as long as the sentence lasts, and not for ever.
    (0..25).for_each(|_| assert!(loud(&mut l, "song") < 0.2));
    (0..40).for_each(|_| drop(next(&mut l)));
    assert_eq!(loud(&mut l, "song"), 0.5);
    // A rule can change it, and that is no part of the world.
    let rule = RULES.replace("sound(me, \"hello\")", "volume(\"music\", 0.2)");
    let run = |rules: &str| {
        let game = Rc::new(Game::parse(JSON, rules).unwrap());
        play(&game, &Play { input: "wait 10; tap talk 10".into(), ticks: Some(40), ..Play::default() }).unwrap()
    };
    let (quiet, spoken) = (run(&rule), run(RULES));
    let song = |r: &smolengine::run::Report| r.story.iter().find(|s| s.contains("\"song\"")).unwrap().clone();
    assert!(song(&quiet).contains("20% to 50% loud") && song(&spoken).contains("10% to 50% loud"), "{}", song(&quiet));
    assert_eq!(quiet.hash, run(&RULES.replace("sound(me, \"hello\")", "")).hash);
}

#[test]
fn a_play_says_where_it_is_dull_and_where_it_rings() {
    let game = Rc::new(Game::parse(JSON, RULES).unwrap());
    let walk = Play { input: "hold down 48; hold right 180".into(), ticks: Some(240), ..Play::default() };
    let r = play(&game, &walk).unwrap();
    let radio = r.story.iter().find(|s| s.contains("\"radio\"")).unwrap();
    assert!(radio.contains("at times dull behind a wall, at times in a room that rings 2"), "{radio}");
}

#[test]
fn a_player_chooses_how_loud_groups_are_and_finds_it_again() {
    let mut l = stands("[-10, 1, -4]", 5);
    let press = |l: &mut Live, keys: &str| keys.split(' ').for_each(|k| assert!(l.key(k, true) | l.key(k, false)));
    // Go on, Change keys, Sounds. Then the groups, by name.
    press(&mut l, "P MenuDown MenuDown MenuGo");
    let order: Vec<&str> = l.game.groups.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(order, ["effects", "music", "voices"]);
    press(&mut l, "MenuDown MenuGo MenuGo");
    assert_eq!(l.own_keys(), r#"{"volume music":50}"#);
    press(&mut l, "Escape P");
    assert_eq!(find(&mut l, "song").sides, [0.25; 2]);
    let mut other = stands("[-10, 1, -4]", 0);
    other.load_keys(&l.own_keys());
    assert_eq!(find(&mut other, "song").sides, [0.25; 2]);
    // After none it is as loud as before.
    press(&mut l, "P MenuDown MenuDown MenuGo MenuDown MenuGo MenuGo MenuGo");
    assert_eq!(l.own_keys(), r#"{"volume music":100}"#);
    for bad in [r#"{"volume music": "x"}"#, r#"{"volume music": -3}"#, r#"{"volume ": 1e99}"#] {
        other.load_keys(bad);
        assert_eq!(find(&mut other, "song").sides, [0.5; 2], "{bad}");
    }
}
