//! Smolengine: a tiny, agent-native 3D game engine.
pub mod audio;
pub mod describe;
/// Waits for the graphics card, which a browser does not allow.
#[cfg(not(any(target_env = "musl", target_family = "wasm")))]
pub mod film;
/// Needs a clock, which a web build does not have.
#[cfg(not(target_family = "wasm"))]
pub mod find;
pub mod live;
pub mod mesh;
pub mod play;
/// Drawing needs a graphics card, which small servers and their static Linux build do not have.
#[cfg(not(target_env = "musl"))]
pub mod render;
pub mod rules;
pub mod run;
pub mod sim;
pub mod text;
#[cfg(not(any(target_env = "musl", target_family = "wasm")))]
pub mod window;
pub mod world;
