//! Sends mixed sound to the loudspeakers. A game without them goes on in silence.

use crate::audio::Mixer;
use std::sync::{Arc, Mutex};

pub const RATE: u32 = 48_000;
/// About 0.01 seconds. A few of them wait in line.
const SAMPLES: usize = 512;
/// Left and right.
const SIDES: usize = 2;

/// Straight to the sound system of the Mac: a package for this would be larger than the rest of the sound code.
#[cfg(target_os = "macos")]
pub fn open(mixer: Arc<Mutex<Mixer>>) -> Result<(), String> {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    const BYTES: u32 = (SAMPLES * SIDES * 4) as u32;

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
        // allocated with room for SAMPLES numbers of each side, and does not touch it until it is enqueued again.
        unsafe {
            let mixer = &*user.cast::<Mutex<Mixer>>();
            let out = std::slice::from_raw_parts_mut((*buffer).data.cast::<f32>(), SAMPLES * SIDES);
            match mixer.lock() {
                Ok(mut m) => m.fill(out, RATE),
                Err(_) => out.fill(0.0),
            }
            (*buffer).used = BYTES;
            AudioQueueEnqueueBuffer(queue, buffer, 0, null());
        }
    }

    // Two channels of 32-bit fractions: 'lpcm', packed floats.
    let format = Format {
        rate: f64::from(RATE),
        id: 0x6c70_636d,
        flags: 1 | 8,
        bytes_per_packet: 4 * SIDES as u32,
        frames_per_packet: 1,
        bytes_per_frame: 4 * SIDES as u32,
        channels: SIDES as u32,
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
                wrong = AudioQueueAllocateBuffer(queue, BYTES, &mut buffer);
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

/// Other systems take samples from a thread, which waits until there is room for more.
/// ponytail: only compiled by tests, never heard on a real Linux or Windows computer.
#[cfg(not(target_os = "macos"))]
pub fn open(mixer: Arc<Mutex<Mixer>>) -> Result<(), String> {
    let (say, hear) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // What it holds is for one thread alone.
        let mut play = match device() {
            Ok(play) => play,
            Err(e) => return drop(say.send(Err(format!("no sound: {e}")))),
        };
        let _ = say.send(Ok(()));
        let mut out = [0.0; SAMPLES * SIDES];
        loop {
            match mixer.lock() {
                Ok(mut m) => m.fill(&mut out, RATE),
                Err(_) => return,
            }
            if !play(&out) {
                return;
            }
        }
    });
    hear.recv().unwrap_or_else(|_| Err("no sound: the sound system stopped".into()))
}

/// The library of ALSA, which PipeWire and PulseAudio stand in for. It is looked for when the game starts, so that it need not be there.
#[cfg(target_os = "linux")]
fn device() -> Result<impl FnMut(&[f32]) -> bool, String> {
    use std::ffi::{CStr, c_char, c_int, c_long, c_uint, c_ulong, c_void};
    type Open = unsafe extern "C" fn(*mut *mut c_void, *const c_char, c_int, c_int) -> c_int;
    type Set = unsafe extern "C" fn(*mut c_void, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int;
    type Write = unsafe extern "C" fn(*mut c_void, *const c_void, c_ulong) -> c_long;
    type Recover = unsafe extern "C" fn(*mut c_void, c_int, c_int) -> c_int;
    unsafe extern "C" {
        fn dlopen(name: *const c_char, how: c_int) -> *mut c_void;
        fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    /// Fractions of 32 bits, the lowest byte first; left and right in turn; find all names now.
    const FLOAT: c_int = 14;
    const IN_TURN: c_int = 3;
    const NOW: c_int = 2;
    // SAFETY: the names and their types are those of alsa/pcm.h, and no name is used that was not found.
    unsafe {
        let library = dlopen(c"libasound.so.2".as_ptr(), NOW);
        let find = |name: &CStr| {
            let found = if library.is_null() { library } else { dlsym(library, name.as_ptr()) };
            if found.is_null() { Err("libasound.so.2 is not there (the package libasound2 or alsa-lib)") } else { Ok(found) }
        };
        let open = std::mem::transmute::<*mut c_void, Open>(find(c"snd_pcm_open")?);
        let set = std::mem::transmute::<*mut c_void, Set>(find(c"snd_pcm_set_params")?);
        let write = std::mem::transmute::<*mut c_void, Write>(find(c"snd_pcm_writei")?);
        let recover = std::mem::transmute::<*mut c_void, Recover>(find(c"snd_pcm_recover")?);
        let mut pcm = std::ptr::null_mut();
        let mut wrong = open(&mut pcm, c"default".as_ptr(), 0, 0);
        if wrong == 0 {
            // At most 0.05 seconds late.
            wrong = set(pcm, FLOAT, IN_TURN, SIDES as c_uint, RATE, 1, 50_000);
        }
        if wrong != 0 {
            return Err(format!("the sound system of Linux says {wrong}"));
        }
        Ok(move |out: &[f32]| {
            let done = write(pcm, out.as_ptr().cast(), (out.len() / SIDES) as c_ulong);
            // After a pause, such as a computer that slept, it has to be started again.
            done >= 0 || recover(pcm, done as c_int, 1) == 0
        })
    }
}

/// The oldest way of Windows, which works on all of them.
#[cfg(windows)]
fn device() -> Result<impl FnMut(&[f32]) -> bool, String> {
    use std::ffi::c_void;
    use std::ptr::null_mut;

    #[repr(C)]
    struct Format {
        tag: u16,
        channels: u16,
        rate: u32,
        bytes_per_second: u32,
        bytes_per_frame: u16,
        bits: u16,
        more: u16,
    }
    #[repr(C)]
    struct Header {
        data: *mut c_void,
        bytes: u32,
        recorded: u32,
        user: usize,
        flags: u32,
        loops: u32,
        next: *mut Header,
        reserved: usize,
    }
    #[link(name = "winmm")]
    unsafe extern "system" {
        fn waveOutOpen(out: *mut *mut c_void, device: u32, format: *const Format, call: usize, user: usize, how: u32) -> u32;
        fn waveOutPrepareHeader(out: *mut c_void, header: *mut Header, bytes: u32) -> u32;
        fn waveOutWrite(out: *mut c_void, header: *mut Header, bytes: u32) -> u32;
    }
    /// Any loudspeaker; fractions of 32 bits; Windows is done with a buffer.
    const ANY: u32 = u32::MAX;
    const FLOAT: u16 = 3;
    const DONE: u32 = 1;
    /// Windows wakes a thread only every 0.016 seconds.
    const BUFFERS: usize = 5;
    const SIZE: u32 = size_of::<Header>() as u32;

    let frame = 4 * SIDES as u16;
    let format = Format {
        tag: FLOAT,
        channels: SIDES as u16,
        rate: RATE,
        bytes_per_second: RATE * u32::from(frame),
        bytes_per_frame: frame,
        bits: 32,
        more: 0,
    };
    let mut out = null_mut();
    // SAFETY: the structs have the layout of mmeapi.h. The buffers are never freed, and written only while Windows is done with them.
    let wrong = unsafe { waveOutOpen(&mut out, ANY, &format, 0, 0, 0) };
    if wrong != 0 {
        return Err(format!("the sound system of Windows says {wrong}"));
    }
    let all: [*mut Header; BUFFERS] = std::array::from_fn(|_| {
        let data = Box::leak(Box::new([0.0f32; SAMPLES * SIDES])).as_mut_ptr().cast();
        let bytes = (SAMPLES * SIDES * 4) as u32;
        let empty = Header { data, bytes, recorded: 0, user: 0, flags: 0, loops: 0, next: null_mut(), reserved: 0 };
        let header: *mut Header = Box::leak(Box::new(empty));
        // SAFETY: as above.
        unsafe {
            waveOutPrepareHeader(out, header, SIZE);
            (*header).flags |= DONE;
        }
        header
    });
    let mut turn = 0;
    Ok(move |samples: &[f32]| {
        let header = all[turn];
        turn = (turn + 1) % BUFFERS;
        // SAFETY: as above.
        unsafe {
            while (&raw const (*header).flags).read_volatile() & DONE == 0 {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            samples.as_ptr().copy_to_nonoverlapping((*header).data.cast(), samples.len());
            (&raw mut (*header).flags).write_volatile((*header).flags & !DONE);
            waveOutWrite(out, header, SIZE) == 0
        }
    })
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn device() -> Result<fn(&[f32]) -> bool, String> {
    Err("it is played on Mac, Windows and Linux".into())
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    /// Nobody listens where tests run, and there may be no loudspeaker. The calls themselves must still be right.
    #[test]
    fn opens_or_says_why_not() {
        println!("{:?}", super::open(Default::default()));
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}
