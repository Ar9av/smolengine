//! Links everything a browser game needs, so that its size is honest. The browser version itself comes later.

use smolengine::{render::Renderer, run::Play, world::Game};
use std::{pin::pin, rc::Rc, task::Context, task::Waker};

#[unsafe(no_mangle)]
pub extern "C" fn draw() -> bool {
    let game = Game::parse(include_str!("../games/starter/game.json"), include_str!("../games/starter/game.rhai")).unwrap();
    let game = Rc::new(game);
    let work = pin!(async {
        let mut renderer = Renderer::offscreen(&game).await.unwrap();
        let see = &mut |w: &_| renderer.draw(&game, w, (640, 360), &Default::default());
        smolengine::run::play_seen(&game, &Play::default(), see).is_ok()
    });
    work.poll(&mut Context::from_waker(Waker::noop())).is_ready()
}
