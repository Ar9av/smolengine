//! Runs a game inside WebAssembly and returns the hash of the final world, to compare with the same play elsewhere.
//! The browser version comes later; this keeps the engine working and small there until then.

use smolengine::{run::Play, world::Game};
use std::rc::Rc;

#[unsafe(no_mangle)]
pub extern "C" fn busy() -> u64 {
    let game = Game::parse(include_str!("../tests/busy/game.json"), include_str!("../tests/busy/game.rhai")).unwrap();
    let play = Play::parse("long", include_str!("../tests/busy/plays/long.json")).unwrap();
    smolengine::run::play(&Rc::new(game), &play).unwrap().hash
}

#[unsafe(no_mangle)]
pub extern "C" fn starter() -> u64 {
    let game = Game::parse(include_str!("../games/starter/game.json"), include_str!("../games/starter/game.rhai")).unwrap();
    let play = Play::parse("win", include_str!("../games/starter/plays/win.json")).unwrap();
    smolengine::run::play(&Rc::new(game), &play).unwrap().hash
}
