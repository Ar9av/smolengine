//! Smolengine: a tiny, agent-native 3D game engine.

/// The physics engine calls these for jelly and for the limits of hinges, and each system has its own, with other last digits
/// now and then. The build for browsers has these already. With them, the linker needs no others.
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
    #[unsafe(no_mangle)]
    extern "C" fn sinf(x: f32) -> f32 {
        libm::sincosf(x).0
    }
    #[unsafe(no_mangle)]
    extern "C" fn cosf(x: f32) -> f32 {
        libm::sincosf(x).1
    }

    /// Compilers make one call of two, which has another name on each system.
    #[cfg(target_vendor = "apple")]
    #[repr(C)]
    struct Both(f32, f32);
    #[cfg(target_vendor = "apple")]
    #[unsafe(no_mangle)]
    extern "C" fn __sincosf_stret(x: f32) -> Both {
        let (sin, cos) = libm::sincosf(x);
        Both(sin, cos)
    }
    #[cfg(target_os = "linux")]
    #[unsafe(no_mangle)]
    extern "C" fn sincosf(x: f32, sin: &mut f32, cos: &mut f32) {
        (*sin, *cos) = libm::sincosf(x);
    }

    /// Some of these differ at one in 4,000 values where the system has its own.
    #[test]
    fn the_same_digits_on_every_system() {
        for i in 0..200_000_u32 {
            let x = std::hint::black_box(f32::from_bits(0x3800_0000 + i * 677));
            let small = x.fract();
            assert_eq!(x.sin_cos(), libm::sincosf(x), "{x}");
            assert_eq!((x.sin(), small.cos()), (libm::sincosf(x).0, libm::sincosf(small).1), "{x}");
            assert_eq!(
                [small.acos(), (-small).exp(), x.powf(1.0 / 3.0)],
                [libm::acosf(small), libm::expf(-small), libm::powf(x, 1.0 / 3.0)]
            );
        }
    }
}

pub mod aim;
pub mod audio;
pub mod bounce;
pub mod broken;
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
pub mod hud;
mod jpeg;
pub mod land;
pub mod limp;
pub mod link;
pub mod links;
pub mod live;
pub mod mesh;
pub mod mind;
pub mod model;
#[cfg(not(target_family = "wasm"))]
pub mod net;
pub mod pack;
#[cfg(not(any(target_env = "musl", target_family = "wasm")))]
pub mod pad;
pub mod picture;
pub mod play;
pub mod puffs;
/// Drawing needs a graphics card, which small servers and their static Linux build do not have.
/// The browser has its own few lines for this, in web/player.js.
#[cfg(not(any(target_env = "musl", target_family = "wasm")))]
pub mod render;
pub mod rooms;
pub mod route;
pub mod rules;
pub mod run;
pub mod saved;
pub mod sim;
pub mod simple;
pub mod soft;
mod sort;
pub mod sow;
#[cfg(not(any(target_env = "musl", target_family = "wasm")))]
pub mod speaker;
pub mod squeeze;
pub mod stance;
#[cfg(not(target_family = "wasm"))]
pub mod stop;
pub mod text;
pub mod texture;
pub mod things;
pub mod timeline;
pub mod tree;
#[cfg(not(target_family = "wasm"))]
pub mod vary;
pub mod why;
#[cfg(not(any(target_env = "musl", target_family = "wasm")))]
pub mod window;
pub mod world;
