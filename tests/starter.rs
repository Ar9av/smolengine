//! The sample game must be valid for every part of the engine that exists.
use smolgine::{audio::sound, mesh::shape, play::Inputs};

/// Every string that follows `"key":` in the file, or every string value inside `"key": { ... }`.
fn strings<'a>(json: &'a str, key: &str) -> Vec<&'a str> {
    let marker = format!("\"{key}\": ");
    let found = json.split(&marker).skip(1).flat_map(|rest| match rest.strip_prefix('{') {
        Some(body) => body.split('}').next().unwrap().split('"').skip(3).step_by(4).collect(),
        None => rest.split('"').skip(1).take(1).collect::<Vec<_>>(),
    });
    found.collect()
}

#[test]
fn shapes_sounds_and_inputs_are_valid() {
    let game = include_str!("../games/starter/game.json");
    let (shapes, sounds) = (strings(game, "shape"), strings(game, "sounds"));
    assert_eq!((shapes.len(), sounds.len()), (4, 3), "{shapes:?} {sounds:?}");
    shapes.iter().for_each(|s| drop(shape(s).unwrap()));
    sounds.iter().for_each(|s| drop(sound(s, 48000).unwrap()));
    for input in strings(include_str!("../games/starter/plays/lose.json"), "input") {
        Inputs::parse(input, &["left", "right", "jump"]).unwrap();
    }
}
