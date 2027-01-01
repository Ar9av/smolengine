//! Smolengine: a tiny, agent-native 3D game engine.

/// The physics engine calls these for jelly, and each system has its own, with other last digits. The build for browsers has
/// these already. With them, the linker needs no others.
#[cfg(not(target_family = "wasm"))]
mod math {
    #[unsafe(no_mangle)]
    extern "C" fn powf(x: f32, y: f32) -> f32 {
        libm::powf(x, y)
    }
    #[unsafe(no_mangle)]
    extern "C" fn expf(x: f32) -> f32 {
        libm::expf(x)
    }
    #[unsafe(no_mangle)]
    extern "C" fn acosf(x: f32) -> f32 {
        libm::acosf(x)
    }
}

pub mod aim;
pub mod audio;
pub mod bounce;
pub mod describe;
pub mod edit;
/// Runs a play twice, which a small server can do too.
pub mod feel;
pub mod figure;
/// Waits for the graphics card, which a browser does not allow.
#[cfg(not(any(target_env = "musl", target_family = "wasm")))]
pub mod film;
/// Needs a clock, which a web build does not have.
#[cfg(not(target_family = "wasm"))]
pub mod find;
pub mod forces;
pub mod land;
pub mod link;
pub mod live;
pub mod mesh;
pub mod model;
#[cfg(not(target_family = "wasm"))]
pub mod net;
pub mod pack;
pub mod picture;
pub mod play;
pub mod puffs;
/// Drawing needs a graphics card, which small servers and their static Linux build do not have.
/// The browser has its own few lines for this, in web/player.js.
#[cfg(not(any(target_env = "musl", target_family = "wasm")))]
pub mod render;
pub mod route;
pub mod rules;
pub mod run;
pub mod saved;
pub mod sim;
pub mod soft;
#[cfg(not(any(target_env = "musl", target_family = "wasm")))]
pub mod speaker;
pub mod text;
pub mod texture;
#[cfg(not(target_family = "wasm"))]
pub mod vary;
pub mod why;
#[cfg(not(any(target_env = "musl", target_family = "wasm")))]
pub mod window;
pub mod world;
