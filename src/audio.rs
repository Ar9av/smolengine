//! Sounds written as text, so a game needs no audio files: `sine 880>1760 .15 + noise .05`.
//! Layers are joined with ` + ` and play together. Each one fades out over its length.

use crate::sim::Rng;
use crate::world::unknown;

/// Layer length, in seconds. A typo should not fill the memory or make a sound nobody hears.
const SECONDS: std::ops::RangeInclusive<f32> = 0.01..=10.0;

struct Layer {
    wave: fn(f32) -> f32,
    noise: bool,
    from: f32,
    to: f32,
    seconds: f32,
}

/// Renders a sound to samples in `-1.0..=1.0`.
pub fn sound(text: &str, rate: u32) -> Result<Vec<f32>, String> {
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
