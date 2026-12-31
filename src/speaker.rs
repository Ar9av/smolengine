//! Sends mixed sound to the loudspeakers. A game without them goes on in silence.

use crate::audio::Mixer;
use std::sync::{Arc, Mutex};

pub const RATE: u32 = 48_000;

/// Straight to the sound system of the Mac: a package for this would be larger than the rest of the sound code.
/// ponytail: the Mac only. Linux and Windows need their own few calls here.
#[cfg(target_os = "macos")]
pub fn open(mixer: Arc<Mutex<Mixer>>) -> Result<(), String> {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    /// About 0.01 seconds. Three of them wait in line.
    const SAMPLES: usize = 512;

    #[repr(C)]
    struct Format {
        rate: f64,
        id: u32,
        flags: u32,
        bytes_per_packet: u32,
        frames_per_packet: u32,
        bytes_per_frame: u32,
        channels: u32,
        bits: u32,
        reserved: u32,
    }
    #[repr(C)]
    struct Buffer {
        room: u32,
        data: *mut c_void,
        used: u32,
        // More follows, which this never touches.
    }
    type Refill = extern "C" fn(*mut c_void, *mut c_void, *mut Buffer);
    #[link(name = "AudioToolbox", kind = "framework")]
    unsafe extern "C" {
        fn AudioQueueNewOutput(
            format: *const Format,
            refill: Refill,
            user: *mut c_void,
            run_loop: *const c_void,
            mode: *const c_void,
            flags: u32,
            queue: *mut *mut c_void,
        ) -> i32;
        fn AudioQueueAllocateBuffer(queue: *mut c_void, bytes: u32, buffer: *mut *mut Buffer) -> i32;
        fn AudioQueueEnqueueBuffer(queue: *mut c_void, buffer: *mut Buffer, packets: u32, about: *const c_void) -> i32;
        fn AudioQueueStart(queue: *mut c_void, when: *const c_void) -> i32;
    }

    extern "C" fn refill(user: *mut c_void, queue: *mut c_void, buffer: *mut Buffer) {
        // SAFETY: `user` is the mixer that `open` leaked, so it is never freed. The system hands over a buffer that `open`
        // allocated with room for SAMPLES numbers, and does not touch it until it is enqueued again.
        unsafe {
            let mixer = &*user.cast::<Mutex<Mixer>>();
            let out = std::slice::from_raw_parts_mut((*buffer).data.cast::<f32>(), SAMPLES);
            match mixer.lock() {
                Ok(mut m) => m.fill(out),
                Err(_) => out.fill(0.0),
            }
            (*buffer).used = (SAMPLES * 4) as u32;
            AudioQueueEnqueueBuffer(queue, buffer, 0, null());
        }
    }

    // One channel of 32-bit fractions: 'lpcm', packed floats.
    let format = Format {
        rate: f64::from(RATE),
        id: 0x6c70_636d,
        flags: 1 | 8,
        bytes_per_packet: 4,
        frames_per_packet: 1,
        bytes_per_frame: 4,
        channels: 1,
        bits: 32,
        reserved: 0,
    };
    let user = Arc::into_raw(mixer).cast_mut().cast::<c_void>();
    let mut queue = null_mut();
    // SAFETY: the structs above have the layout of CoreAudio's headers, and every pointer is valid for the call.
    // The queue and the mixer live until the program ends.
    unsafe {
        let mut wrong = AudioQueueNewOutput(&format, refill, user, null(), null(), 0, &mut queue);
        for _ in 0..3 {
            let mut buffer = null_mut();
            if wrong == 0 {
                wrong = AudioQueueAllocateBuffer(queue, (SAMPLES * 4) as u32, &mut buffer);
            }
            if wrong == 0 {
                refill(user, queue, buffer);
            }
        }
        if wrong == 0 {
            wrong = AudioQueueStart(queue, null());
        }
        if wrong == 0 { Ok(()) } else { Err(format!("no sound: the Mac's sound system says {wrong}")) }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn open(_: Arc<Mutex<Mixer>>) -> Result<(), String> {
    Err("no sound: it is only played on a Mac so far".into())
}
