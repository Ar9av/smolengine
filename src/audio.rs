//! Sounds written as text, so a game needs no audio files: `sine 880>1760 .15 + noise .05`.
//! Layers are joined with ` + ` and play together. Each one fades out over its length, unless the sound is a loop.

use crate::picture;
use crate::rooms::{self, Hearing, Rooms};
use crate::sim::{Event, Rng, Shapes, Sim, What, World};
use crate::world::{Game, MOST_GROUPS, Sound, unknown};
use rapier3d::math::Vector as Vec3;
use std::collections::BTreeSet;

/// Layer length, in seconds. A typo should not fill the memory or make a sound nobody hears.
const SECONDS: std::ops::RangeInclusive<f32> = 0.01..=10.0;
const MOST_LAYERS: usize = 16;

struct Layer {
    wave: fn(f32) -> f32,
    noise: bool,
    from: f32,
    to: f32,
    seconds: f32,
}

/// Renders a sound to samples in `-1.0..=1.0`. In a loop, the longest layers do not fade, and their waves go on where it begins again.
pub fn sound(text: &str, rate: u32, loops: bool) -> Result<Vec<f32>, String> {
    if text.split(" + ").count() > MOST_LAYERS {
        return Err(format!("a sound can have up to {MOST_LAYERS} layers"));
    }
    let layers = text.split(" + ").map(layer).collect::<Result<Vec<_>, _>>()?;
    let seconds = layers.iter().map(|l| l.seconds).fold(0.0, f32::max);
    let mut out = vec![0.0; (seconds * rate as f32) as usize];
    let mut rng = Rng(1);
    for l in &layers {
        let mut phase = 0.0f32;
        let len = l.seconds * rate as f32;
        let steady = loops && l.seconds == seconds;
        // Only whole waves fit, so a loop is a little higher or lower than it says.
        let waves = (l.from + l.to) / 2.0 * l.seconds;
        let fit = if steady { waves.round().max(1.0) / waves } else { 1.0 };
        for (i, o) in out.iter_mut().take(len as usize).enumerate() {
            let t = i as f32 / len;
            phase = (phase + (l.from + (l.to - l.from) * t) * fit / rate as f32).fract();
            let v = if l.noise { rng.unit() * 2.0 - 1.0 } else { (l.wave)(phase) };
            // Two milliseconds of fade in, because a hard start clicks.
            let attack = (i as f32 / (0.002 * rate as f32)).min(1.0);
            *o += v * if steady { 1.0 } else { attack * (1.0 - t).powi(2) } / layers.len() as f32;
        }
    }
    Ok(out)
}

/// The samples of a `.wav` file, as one channel at this rate.
pub fn wav(bytes: &[u8], rate: u32) -> Result<Vec<f32>, String> {
    let broken = || "this is not a .wav file, or it is cut off".to_string();
    if !bytes.starts_with(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        return Err(broken());
    }
    let (mut form, mut at) = (None, 12);
    while let Some(head) = bytes.get(at..at + 8) {
        let long = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        let body = &bytes[at + 8..bytes.len().min((at + 8).saturating_add(long))];
        if &head[..4] == b"fmt " && body.len() >= 16 {
            let two = |i: usize| u16::from_le_bytes([body[i], body[i + 1]]);
            // The long form names the real one further on.
            let kind = if two(0) == 0xfffe && body.len() >= 26 { two(24) } else { two(0) };
            form = Some((kind, usize::from(two(2)), u32::from_le_bytes([body[4], body[5], body[6], body[7]]), two(14)));
        }
        if &head[..4] == b"data" {
            let (kind, channels, own, bits) = form.ok_or_else(broken)?;
            let one = |b: &[u8]| match (kind, bits) {
                (1, 8) => Some(f32::from(b[0]) / 128.0 - 1.0),
                (1, 16) => Some(f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0),
                (1, 24) => Some(i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32 / 2_147_483_648.0),
                (3, 32) => Some(f32::from_le_bytes([b[0], b[1], b[2], b[3]]).clamp(-1.0, 1.0)),
                _ => None,
            };
            let size = usize::from(bits / 8);
            if one(&[0; 4]).is_none() || !(1..=8).contains(&channels) || !(1000..=192_000).contains(&own) {
                return Err("it must have plain samples of 8, 16 or 24 bits, or fractions of 32 bits".into());
            }
            let all: Vec<f32> = body
                .chunks_exact(size * channels)
                .map(|c| c.chunks(size).filter_map(one).filter(|v| v.is_finite()).sum::<f32>() / channels as f32)
                .collect();
            let seconds = all.len() as f32 / own as f32;
            if !(0.001..=60.0).contains(&seconds) {
                return Err(format!("it lasts {seconds} seconds, and a sound can last up to 60"));
            }
            return Ok((0..(seconds * rate as f32) as usize)
                .map(|i| {
                    let t = i as f64 * f64::from(own) / f64::from(rate);
                    let get = |n: usize| all.get(n).copied().unwrap_or(0.0);
                    get(t as usize) + (get(t as usize + 1) - get(t as usize)) * t.fract() as f32
                })
                .collect());
        }
        at = (at + 8).saturating_add(long.next_multiple_of(2));
    }
    Err(broken())
}

/// The last moment of a recording goes to where it begins, or each round of a loop would click. One that fits stays as it is.
fn seam(samples: &mut [f32], rate: u32) {
    let (Some(first), Some(last)) = (samples.first().copied(), samples.last().copied()) else { return };
    let n = (rate as usize / 200).min(samples.len() / 2);
    let from = samples.len() - n;
    samples[from..].iter_mut().zip(1..).for_each(|(s, i)| *s = (*s + (first - last) * i as f32 / n as f32).clamp(-1.0, 1.0));
}

/// The samples of all sounds of a game. They were checked when the game was.
pub fn load(game: &Game, rate: u32) -> Vec<Vec<f32>> {
    let read = |s: &Sound| match game.waves.get(&s.text) {
        Some(bytes) => wav(bytes, rate).map(|mut w| {
            if s.loops {
                seam(&mut w, rate);
            }
            w
        }),
        None => sound(&s.text, rate, s.loops),
    };
    game.sounds.iter().map(|s| read(s).unwrap_or_default()).collect()
}

/// Who listens: where the ears are, which way is right, and which way is ahead.
pub struct Ears(pub Vec3, Vec3, Vec3);

impl Ears {
    /// They are at what the camera follows, or at what a shot looks at, because the camera itself is often far away. But left and right
    /// are those of the picture.
    pub fn new(game: &Game, w: &World, player: usize, look: Option<[f32; 2]>) -> Self {
        let (eye, target) = picture::camera(game, w, player, look);
        let at = w.followed(game, player).filter(|_| w.show.shot(player, w.tick).is_none()).map_or(target, |t| t.at.into());
        let ahead = (target - eye).normalize_or(Vec3::NEG_Z);
        Self(at, ahead.cross(picture::upward(ahead)).normalize_or(Vec3::X), ahead)
    }

    /// How much of a sound from a place comes to each ear.
    pub fn hear(&self, s: &Sound, at: [f32; 3]) -> [f32; 2] {
        let way = Vec3::from(at) - self.0;
        let far = way.length();
        let loud = (1.0 - far / s.far).max(0.0).powi(2);
        // Close by it comes from both sides, and never from one side alone.
        let side = way.dot(self.1) / far.max(3.0) * 0.8;
        [1.0 - side, 1.0 + side].map(|part| loud * part.min(1.0))
    }

    /// The same where walls and rooms count: how much comes to each ear, how much of that is dull, and how much a room gets of it.
    pub fn sense(&self, game: &Game, w: &World, shapes: &Shapes, s: &Sound, at: [f32; 3]) -> ([f32; 2], f32, f32) {
        let sides = self.hear(s, at);
        if !game.acoustics || sides == [0.0; 2] {
            return (sides, 0.0, 0.0);
        }
        let way = Vec3::from(at) - self.0;
        let [free, through] = rooms::between(game, w, shapes, self.0, at.into());
        // Ears are open to the front.
        let behind = (-way.normalize_or_zero().dot(self.2)).max(0.0) * (way.length() / 3.0).min(1.0) * 0.4;
        let whole = free + through;
        let dull = 1.0 - free * (1.0 - behind) / whole;
        // A room is as loud everywhere in it, so from far away one hears more of it than of the sound itself.
        (sides.map(|v| v * whole), dull, (1.0 - way.length() / s.far) * whole * 0.35)
    }
}

/// A sound as one hears it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Voice {
    pub sound: usize,
    /// The thing that a loop comes from, or 0.
    pub of: u32,
    /// How loud on the left and on the right.
    pub sides: [f32; 2],
    pub pitch: f32,
    /// Which part of it is dull, from 0 to 1.
    pub dull: f32,
    /// How loud it is in the room around the ears.
    pub echo: f32,
}

impl Voice {
    /// How loud it is in everything that it goes to: left and right, the same dull, and the room.
    fn parts(&self) -> [f32; 5] {
        let [left, right] = self.sides;
        [left * (1.0 - self.dull), right * (1.0 - self.dull), left * self.dull, right * self.dull, self.echo]
    }

    fn loud(&self) -> f32 {
        self.sides[0].max(self.sides[1])
    }
}

/// Voices at once, without loops. When there are more, the quietest stops, and of two the older one.
const MOST_VOICES: usize = 24;
/// Loops at once: the loudest ones.
const MOST_LOOPS: usize = 12;

/// What begins to sound for a player, and the loops that are on. `own` is how loud the player wants each group, and `now` are ticks that
/// also go on after the end.
pub fn heard(
    sim: &Sim,
    events: &[Event],
    (player, look): (usize, Option<[f32; 2]>),
    (own, now): (&[f32; MOST_GROUPS], u32),
    hearing: &mut Hearing,
) -> [Vec<Voice>; 2] {
    let (game, shapes, w) = (&*sim.shared.game, &sim.shared.shapes, &*sim.world());
    let ears = std::cell::OnceCell::new();
    let ears = || ears.get_or_init(|| Ears::new(game, w, player, look));
    if game.acoustics {
        hearing.look(game, w, shapes, ears().0);
    }
    let voice = |sound: usize, of: u32, at: Option<[f32; 3]>, [pitch, loud]: [f32; 2]| {
        let s = &game.sounds[sound];
        let sides = at.map_or([1.0; 2], |at| ears().hear(s, at)).map(|v| v * loud * s.volume);
        Some((Voice { sound, of, sides, pitch, dull: 0.0, echo: 0.0 }, at, loud * s.volume)).filter(|v| v.0.loud() > 0.0)
    };
    let starts = events.iter().filter_map(|e| match &e.what {
        What::Sound(which, from, how) if !game.sounds[*which].loops => voice(*which, 0, from.map(|f| f.1), *how),
        _ => None,
    });
    let loops = w.show.loops.iter().filter_map(|((of, which), how)| {
        let at = match of {
            // Things stand still when it is over, and only music goes on.
            Some(id) => Some(w.things[w.find(*id).filter(|_| w.over.is_none())?].at),
            None => None,
        };
        voice(*which, of.unwrap_or(0), at, *how)
    });
    let [mut starts, mut loops] = [starts.collect::<Vec<_>>(), loops.collect()].map(|all| {
        let mut order: Vec<usize> = (0..all.len()).collect();
        crate::sim::least_first(&mut order, &|i| -all[i].0.loud());
        order.into_iter().map(|i| all[i]).collect::<Vec<_>>()
    });
    // The same one twice at once would only be louder.
    let mut known = BTreeSet::new();
    starts.retain(|v| known.insert(v.0.sound));
    starts.truncate(MOST_VOICES);
    loops.truncate(MOST_LOOPS);
    // Only for what is heard at all, because looking for walls takes time.
    let sense = |(mut v, at, loud): (Voice, Option<[f32; 3]>, f32)| {
        if let Some(at) = at.filter(|_| game.acoustics) {
            let (sides, dull, echo) = ears().sense(game, w, shapes, &game.sounds[v.sound], at);
            (v.sides, v.dull, v.echo) = (sides.map(|v| v * loud), dull, echo * loud);
        }
        v
    };
    let mut all = [starts, loops].map(|all| all.into_iter().map(sense).collect::<Vec<_>>());
    hearing.mix(game, w, now, own, &mut all);
    all
}

/// A voice at work: where it is in its samples, and how loud it is now, which follows how loud it should be.
struct Playing {
    voice: Voice,
    loops: bool,
    at: f64,
    now: [f32; 5],
}

/// All sounds of a game, and those that play now.
#[derive(Default)]
pub struct Mixer {
    sounds: Vec<Vec<f32>>,
    playing: Vec<Playing>,
    /// Nobody should hear anything now. All goes on in silence.
    quiet: bool,
    /// How loud everything is now.
    master: f32,
    /// Samples since the game was last heard of.
    alone: usize,
    /// The room around the ears, as `Hearing::room` says it.
    pub room: [f32; 3],
    /// What makes dull sounds and echoes, since the first one.
    rooms: Option<Rooms>,
    /// What goes to it: left, right, and into the room.
    sent: Vec<[f32; 3]>,
}

/// Without news from the game for this long, it stands still, and its loops must not go on.
const ALONE: f32 = 0.3;
/// Seconds in which a loop comes and goes: one from a place, and music.
const SOFT: [f32; 2] = [0.06, 1.0];

impl Mixer {
    /// Takes other sounds. With the same ones, music goes on.
    pub fn take(&mut self, sounds: Vec<Vec<f32>>) {
        if self.sounds != sounds {
            self.sounds = sounds;
            self.playing.clear();
        }
    }

    /// What `heard` says: these begin, and these loops are on. All other loops end.
    pub fn hear(&mut self, [starts, loops]: &[Vec<Voice>; 2], quiet: bool) {
        (self.quiet, self.alone) = (quiet, 0);
        for v in starts.iter().filter(|_| !quiet) {
            self.playing.push(Playing { voice: *v, loops: false, at: 0.0, now: v.parts() });
            let all = self.playing.iter().enumerate().filter(|(_, p)| !p.loops);
            if all.clone().count() > MOST_VOICES
                && let Some((i, _)) = all.min_by(|a, b| a.1.voice.loud().total_cmp(&b.1.voice.loud()))
            {
                self.playing.remove(i);
            }
        }
        self.playing.iter_mut().filter(|p| p.loops).for_each(|p| (p.voice.sides, p.voice.echo) = ([0.0; 2], 0.0));
        for v in loops {
            let same = |p: &&mut Playing| p.loops && (p.voice.of, p.voice.sound) == (v.of, v.sound);
            match self.playing.iter_mut().find(same) {
                // Also one that was about to end.
                Some(p) => p.voice = *v,
                None => {
                    // Ten fires that burn since the start must not sound like one loud fire.
                    let part = (f64::from(v.of) * 0.618).fract();
                    let at = part * self.sounds.get(v.sound).map_or(0, Vec::len) as f64;
                    self.playing.push(Playing { voice: *v, loops: true, at, now: [0.0; 5] });
                }
            }
        }
    }

    /// The next samples of everything together, left and right in turn, always from -1 to 1.
    pub fn fill(&mut self, out: &mut [f32], rate: u32) {
        out.fill(0.0);
        if self.rooms.is_none() && self.playing.iter().any(|p| p.voice.dull + p.voice.echo > 0.0) {
            self.rooms = Some(Rooms::new(rate));
        }
        self.sent.clear();
        self.sent.resize(out.len() / 2, [0.0; 3]);
        let rate = rate as f32;
        for p in &mut self.playing {
            let Some(s) = self.sounds.get(p.voice.sound).filter(|s| !s.is_empty()) else { continue };
            let most = 1.0 / (SOFT[usize::from(p.voice.of == 0)] * rate);
            let wanted = p.voice.parts();
            for (pair, sent) in out.as_chunks_mut::<2>().0.iter_mut().zip(&mut self.sent) {
                if p.loops {
                    p.at %= s.len() as f64;
                }
                let Some(v) = s.get(p.at as usize) else { break };
                let next = s.get(p.at as usize + 1).copied().unwrap_or(if p.loops { s[0] } else { 0.0 });
                let v = (v + (next - v) * p.at.fract() as f32) * 0.5;
                for (i, o) in pair.iter_mut().chain(sent).enumerate() {
                    p.now[i] += (wanted[i] - p.now[i]).clamp(-most, most);
                    *o += v * p.now[i];
                }
                p.at += f64::from(p.voice.pitch);
            }
        }
        let sounds = &self.sounds;
        self.playing.retain(|p| {
            let left = sounds.get(p.voice.sound).is_some_and(|s| p.at < s.len() as f64);
            if p.loops { p.now != [0.0; 5] || p.voice.sides != [0.0; 2] } else { left }
        });
        if let Some(rooms) = &mut self.rooms {
            rooms.fill(out, &self.sent, self.room, rate);
        }
        let (wanted, most) = (f32::from(!self.quiet && (self.alone as f32) < ALONE * rate), 1.0 / (0.03 * rate));
        self.alone += out.len() / 2;
        for pair in out.as_chunks_mut::<2>().0 {
            self.master += (wanted - self.master).clamp(-most, most);
            // Loud moments are pressed together instead of cut off.
            pair.iter_mut().for_each(|o| *o = (*o * self.master).tanh());
        }
    }
}

fn layer(text: &str) -> Result<Layer, String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let wave: fn(f32) -> f32 = match words.first().copied().unwrap_or("") {
        "sine" => |p| (p * std::f32::consts::TAU).sin(),
        "square" => |p| if p < 0.5 { 1.0 } else { -1.0 },
        "saw" => |p| 2.0 * p - 1.0,
        "noise" => |_| 0.0,
        other => return Err(unknown("wave", other, ["sine", "square", "saw", "noise"])),
    };
    let noise = words[0] == "noise";
    let usage = || {
        let form = if noise { "noise <seconds>" } else { "<wave> <hertz> <seconds>, or <wave> <from>><to> <seconds>" };
        format!(
            "\"{text}\": write {form}, with hertz from 20 to 20000 and seconds from 0.01 to 10; join layers with ` + `, with a space on both sides"
        )
    };
    let (pitch, seconds) = match (noise, &words[1..]) {
        (true, [s]) => ("20", s),
        (false, [p, s]) => (*p, s),
        _ => return Err(usage()),
    };
    let (from, to) = pitch.split_once('>').unwrap_or((pitch, pitch));
    let number = |s: &str| s.parse::<f32>().map_err(|_| usage());
    let l = Layer { wave, noise, from: number(from)?, to: number(to)?, seconds: number(seconds)? };
    let audible = 20.0..=20000.0;
    if audible.contains(&l.from) && audible.contains(&l.to) && SECONDS.contains(&l.seconds) { Ok(l) } else { Err(usage()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48000;

    fn upward_crossings(s: &[f32]) -> usize {
        s.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count()
    }

    #[test]
    fn has_the_pitch_and_length_it_says() {
        let s = sound("sine 440 .5", RATE, false).unwrap();
        assert_eq!(s.len(), 24000);
        assert!(upward_crossings(&s).abs_diff(220) <= 1, "{}", upward_crossings(&s));
        let sweep = sound("sine 200>800 1", RATE, false).unwrap();
        assert!(upward_crossings(&sweep).abs_diff(500) <= 2, "{}", upward_crossings(&sweep));
    }

    #[test]
    fn never_clips_and_ends_quiet() {
        for text in ["square 440 .3", "saw 100 .3", "saw 100 .3 + noise .3 + sine 900 .1", "noise 1"] {
            let s = sound(text, RATE, false).unwrap();
            assert!(s.iter().all(|v| v.abs() <= 1.0) && s.iter().any(|v| v.abs() > 0.1), "{text}");
            assert!(s[0].abs() < 0.01 && s[s.len() - 1].abs() < 0.01, "{text}");
            assert_eq!(s, sound(text, RATE, false).unwrap(), "{text} must repeat exactly");
        }
    }

    fn wave(kind: u16, channels: u16, rate: u32, bits: u16, data: &[u8]) -> Vec<u8> {
        let mut b = [&b"RIFF____WAVEfmt "[..], &16u32.to_le_bytes(), &kind.to_le_bytes(), &channels.to_le_bytes()].concat();
        b.extend(
            [&rate.to_le_bytes()[..], &[0; 6], &bits.to_le_bytes(), b"data", &(data.len() as u32).to_le_bytes(), data].concat(),
        );
        b
    }

    #[test]
    fn reads_wave_files() {
        let low: Vec<u8> = [0i16, 16384, -16384, 0].iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(wav(&wave(1, 1, 1000, 16, &low), 1000).unwrap(), [0.0, 0.5, -0.5, 0.0]);
        // Two channels become one, and twice the rate gives twice the samples.
        assert_eq!(wav(&wave(1, 2, 1000, 16, &low), 2000).unwrap(), [0.25, 0.0, -0.25, -0.125]);
        assert_eq!(wav(&wave(1, 1, 1000, 8, &[128, 192]), 1000).unwrap(), [0.0, 0.5]);
        let good = wave(1, 1, 1000, 16, &low);
        for bad in [&good[..20], &good[..36], b"RIFF", &wave(7, 1, 1000, 8, &[1, 2]), &wave(1, 0, 1000, 16, &low)] {
            assert!(wav(bad, 1000).is_err());
        }
    }

    fn voice(sound: usize, of: u32, sides: [f32; 2]) -> Voice {
        Voice { sound, of, sides, pitch: 1.0, dull: 0.0, echo: 0.0 }
    }

    /// One side of what comes next, with this said to the mixer before every 0.01 seconds.
    fn next(m: &mut Mixer, samples: usize, now: &[Vec<Voice>; 2], quiet: bool) -> [Vec<f32>; 2] {
        let mut out = vec![0.0; samples * 2];
        for part in out.chunks_mut(960) {
            m.hear(now, quiet);
            m.fill(part, RATE);
        }
        [0, 1].map(|side| out.iter().skip(side).step_by(2).copied().collect())
    }

    fn steepest(s: &[f32]) -> f32 {
        s.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn mixes_voices_without_clipping_and_forgets_finished_ones() {
        let mut m = Mixer { sounds: vec![vec![1.0; 100], vec![0.5; 10]], master: 1.0, ..Mixer::default() };
        let none = [vec![], vec![]];
        let [left, right] = next(&mut m, 50, &none, false);
        assert!(left.iter().chain(&right).all(|v| *v == 0.0));
        let [left, right] = next(&mut m, 50, &[vec![voice(1, 0, [1.0, 0.2])], vec![]], false);
        assert!((left[0] - 0.25f32.tanh()).abs() < 1e-6 && (right[0] - 0.05f32.tanh()).abs() < 1e-6, "{left:?} {right:?}");
        assert!(left[10] == 0.0 && m.playing.is_empty());
        // Of too many, the quietest stop, and of two the older one.
        for i in 0..100 {
            m.hear(&[vec![voice(0, 0, [if i == 3 { 1.0 } else { 0.1 + i as f32 * 0.001 }; 2])], vec![]], false);
            m.fill(&mut [0.0; 2], RATE);
        }
        assert_eq!(m.playing.len(), MOST_VOICES);
        assert!(m.playing[0].voice.sides[0] == 1.0 && m.playing[1].voice.sides[0] > 0.17);
        let [left, _] = next(&mut m, 60, &none, false);
        assert!(left.iter().all(|v| v.abs() <= 1.0) && left[0] > 0.5);
        // A higher one is over sooner.
        m.playing.clear();
        next(&mut m, 60, &[vec![Voice { pitch: 2.0, ..voice(0, 0, [1.0; 2]) }], vec![]], false);
        assert!(m.playing.is_empty());
    }

    /// A loop has no seam, comes and goes softly, and is never there twice.
    #[test]
    fn loops_go_on_without_a_click_until_they_are_not_wanted() {
        let low = |i: i32| (((i as f32 * 0.0137).sin() * 30000.0) as i16).to_le_bytes();
        let low: Vec<u8> = (0..4900).flat_map(low).collect();
        let mut recorded = wav(&wave(1, 1, RATE, 16, &low), RATE).unwrap();
        let (inside, jump) = (steepest(&recorded), (recorded[0] - recorded[recorded.len() - 1]).abs());
        assert!(jump > 0.3, "{jump}");
        seam(&mut recorded, RATE);
        let wind = sound("noise 1", RATE, true).unwrap();
        assert!(wind.iter().all(|v| v.is_finite()) && wind[47000..].iter().any(|v| v.abs() > 0.5), "wind does not fade either");
        let hum = sound("sine 441.3 .1 + sine 220>330 .1", RATE, true).unwrap();
        assert!(hum.len() == 4800 && hum[2400..].iter().any(|v| v.abs() > 0.5), "it does not fade");
        for (samples, inside) in [(hum, 0.06), (recorded, inside + jump / 200.0)] {
            let mut m = Mixer { sounds: vec![samples], ..Mixer::default() };
            for (of, soft) in [(0, 48000), (7, 2900)] {
                let on = [vec![], vec![voice(0, of, [1.0, 0.5])]];
                let [left, right] = next(&mut m, 96000, &on, false);
                let peak = |s: &[f32]| s.iter().fold(0.0f32, |a, b| a.max(b.abs()));
                assert!(steepest(&left) < inside, "{} {inside}", steepest(&left));
                assert!(peak(&left[..soft / 10]) < 0.1 && peak(&left[90000..]) > 0.4 && peak(&right[90000..]) < 0.25);
                assert_eq!(m.playing.len(), 1);
                // Wanted again while it fades, it is still the same one.
                next(&mut m, 960, &[vec![], vec![]], false);
                next(&mut m, 48000, &on, false);
                assert_eq!(m.playing.len(), 1);
                // In a pause it is silent, and then goes on.
                let [left, _] = next(&mut m, 9600, &on, true);
                assert!(steepest(&left) < inside && peak(&left[1500..]) == 0.0 && m.playing.len() == 1);
                assert!(peak(&next(&mut m, 9600, &on, false)[0]) > 0.4);
                // So it is when nothing is heard of the game any more, as in a window that nobody sees.
                let mut out = vec![0.0; 96000];
                out.chunks_mut(960).for_each(|part| m.fill(part, RATE));
                assert!(peak(&out[20000..28000]) > 0.4 && peak(&out[34000..]) == 0.0);
                next(&mut m, 9600, &on, false);
                let [left, _] = next(&mut m, soft + 960, &[vec![], vec![]], false);
                assert!(steepest(&left) < inside && left[soft + 480..].iter().all(|v| *v == 0.0) && m.playing.is_empty());
            }
            // The same sounds again change nothing, as after a change of the rules. Others begin anew.
            next(&mut m, 480, &[vec![], vec![voice(0, 0, [1.0; 2])]], false);
            m.take(m.sounds.clone());
            assert_eq!(m.playing.len(), 1);
            m.take(vec![vec![0.5; 9]]);
            assert!(m.playing.is_empty());
        }
    }

    #[test]
    fn mistakes_say_what_to_write() {
        assert!(sound("sin 440 1", RATE, false).unwrap_err().contains("did you mean \"sine\"?"));
        for bad in [
            "",
            "sine 440",
            "noise 5 1",
            "sine 5 1",
            "sine 440 -1",
            "sine 440 99",
            "sine 440 .001",
            "sine 880 .15+noise .05",
            "sine NaN 1",
            "sine 440 1 +",
        ] {
            assert!(sound(bad, RATE, false).is_err(), "{bad}");
        }
    }
}
