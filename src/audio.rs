//! Sounds written as text, so a game needs no audio files: `sine 880>1760 .15 + noise .05`.
//! Layers are joined with ` + ` and play together. Each one fades out over its length.

use crate::sim::Rng;
use crate::world::unknown;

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

/// Renders a sound to samples in `-1.0..=1.0`.
pub fn sound(text: &str, rate: u32) -> Result<Vec<f32>, String> {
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
        for (i, o) in out.iter_mut().take(len as usize).enumerate() {
            let t = i as f32 / len;
            phase = (phase + (l.from + (l.to - l.from) * t) / rate as f32).fract();
            let v = if l.noise { rng.unit() * 2.0 - 1.0 } else { (l.wave)(phase) };
            // Two milliseconds of fade in, because a hard start clicks.
            let attack = (i as f32 / (0.002 * rate as f32)).min(1.0);
            *o += v * attack * (1.0 - t).powi(2) / layers.len() as f32;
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

/// Voices at once. When there are more, the oldest stops.
const MOST_VOICES: usize = 24;

/// All sounds of a game, and those that play now.
#[derive(Default)]
pub struct Mixer {
    pub sounds: Vec<Vec<f32>>,
    /// Which sound, and how far it is.
    playing: Vec<(usize, usize)>,
}

impl Mixer {
    /// Reads all sounds of a game. They were checked when the game was.
    pub fn load(&mut self, game: &crate::world::Game, rate: u32) {
        let read = |s: &(String, String)| match game.waves.get(&s.1) {
            Some(bytes) => wav(bytes, rate),
            None => sound(&s.1, rate),
        };
        self.sounds = game.sounds.iter().map(|s| read(s).unwrap_or_default()).collect();
        self.playing.clear();
    }

    /// Starts a sound. The same one twice at once would only be louder.
    pub fn play(&mut self, sound: usize) {
        if !self.playing.contains(&(sound, 0)) {
            self.playing.push((sound, 0));
        }
        if self.playing.len() > MOST_VOICES {
            self.playing.remove(0);
        }
    }

    /// The next samples of everything together, always from -1 to 1.
    pub fn fill(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        for (which, at) in &mut self.playing {
            let rest = self.sounds.get(*which).and_then(|s| s.get(*at..)).unwrap_or(&[]);
            out.iter_mut().zip(rest).for_each(|(o, s)| *o += s * 0.5);
            *at += out.len();
        }
        self.playing.retain(|(which, at)| self.sounds.get(*which).is_some_and(|s| *at < s.len()));
        // Loud moments are pressed together instead of cut off.
        out.iter_mut().for_each(|o| *o = o.tanh());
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
        let s = sound("sine 440 .5", RATE).unwrap();
        assert_eq!(s.len(), 24000);
        assert!(upward_crossings(&s).abs_diff(220) <= 1, "{}", upward_crossings(&s));
        let sweep = sound("sine 200>800 1", RATE).unwrap();
        assert!(upward_crossings(&sweep).abs_diff(500) <= 2, "{}", upward_crossings(&sweep));
    }

    #[test]
    fn never_clips_and_ends_quiet() {
        for text in ["square 440 .3", "saw 100 .3", "saw 100 .3 + noise .3 + sine 900 .1", "noise 1"] {
            let s = sound(text, RATE).unwrap();
            assert!(s.iter().all(|v| v.abs() <= 1.0) && s.iter().any(|v| v.abs() > 0.1), "{text}");
            assert!(s[0].abs() < 0.01 && s[s.len() - 1].abs() < 0.01, "{text}");
            assert_eq!(s, sound(text, RATE).unwrap(), "{text} must repeat exactly");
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

    #[test]
    fn mixes_voices_without_clipping_and_forgets_finished_ones() {
        let mut m = Mixer { sounds: vec![vec![1.0; 100], vec![0.5; 10]], ..Mixer::default() };
        let mut out = [9.0; 50];
        m.fill(&mut out);
        assert_eq!(out, [0.0; 50]);
        m.play(1);
        m.play(1);
        m.fill(&mut out);
        assert!((out[0] - 0.25f32.tanh()).abs() < 1e-6 && out[10] == 0.0 && m.playing.is_empty(), "once, though asked twice");
        for _ in 0..100 {
            m.play(0);
            m.fill(&mut out[..1]);
        }
        assert_eq!(m.playing.len(), MOST_VOICES);
        assert!(out.iter().all(|v| v.abs() <= 1.0));
    }

    #[test]
    fn mistakes_say_what_to_write() {
        assert!(sound("sin 440 1", RATE).unwrap_err().contains("did you mean \"sine\"?"));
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
            assert!(sound(bad, RATE).is_err(), "{bad}");
        }
    }
}
