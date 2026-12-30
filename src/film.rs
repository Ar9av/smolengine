//! A play as one picture: a few moments side by side, each with its tick.

use crate::render::{Extra, Renderer};
use crate::run::{Play, Report, play_seen};
use crate::world::Game;
use std::rc::Rc;

/// Moments shown when nobody asks for certain ones.
const USUAL: u32 = 6;
pub const MOST: usize = 12;

#[derive(Clone, Debug, Default)]
pub struct Film {
    /// Certain ticks. Empty means evenly spread, with the first and the last.
    pub at: Vec<u32>,
    /// Boxes and names around everything.
    pub labels: bool,
}

/// Films a play whose report is `r`. Gives a PNG file and the ticks in it.
/// ponytail: plays everything again to draw it, which is exact and needs no memory. Keep copies if long plays get slow.
pub fn film(game: &Rc<Game>, play: &Play, r: &Report, film: &Film) -> Result<(Vec<u8>, Vec<u32>), String> {
    let mut ticks: Vec<u32> = if film.at.is_empty() {
        (0..USUAL).map(|i| (u64::from(r.ticks) * u64::from(i) / u64::from(USUAL - 1)) as u32).collect()
    } else {
        film.at.iter().map(|t| (*t).min(r.ticks)).collect()
    };
    ticks.sort_unstable();
    ticks.dedup();
    ticks.truncate(MOST);
    let mut renderer = pollster::block_on(Renderer::offscreen(game))?;
    let (wide, high) = if ticks.len() == 1 { (960, 540) } else { (480, 270) };
    let columns = ticks.len().min(if ticks.len() == 4 { 2 } else { 3 });
    let rows = ticks.len().div_ceil(columns);
    let line = columns * wide * 3;
    let mut picture = vec![24u8; line * rows * high];
    let (mut done, mut wrong) = (0, None);
    play_seen(game, play, &mut |w| {
        if ticks.get(done) != Some(&w.tick) || wrong.is_some() {
            return;
        }
        let end =
            if w.tick == r.ticks { format!(" - {}", r.result.split(" at ").next().unwrap_or_default()) } else { String::new() };
        let caption = format!("tick {}{end}", w.tick);
        renderer.draw(game, w, (wide as u32, high as u32), &Extra { labels: film.labels, caption, ..Extra::default() });
        match renderer.pixels() {
            Err(e) => wrong = Some(e),
            Ok(pixels) => {
                let corner = done / columns * high * line + done % columns * wide * 3;
                for (y, row) in pixels.chunks(wide * 4).enumerate() {
                    let to = &mut picture[corner + y * line..][..wide * 3];
                    to.chunks_mut(3).zip(row.chunks(4)).for_each(|(to, from)| to.copy_from_slice(&from[..3]));
                }
                done += 1;
            }
        }
    })
    .map_err(|e| e.join("\n"))?;
    if let Some(e) = wrong {
        return Err(e);
    }
    Ok((png((columns * wide) as u32, (rows * high) as u32, &picture)?, ticks))
}

/// A PNG file from red, green and blue bytes.
fn png(wide: u32, high: u32, pixels: &[u8]) -> Result<Vec<u8>, String> {
    let mut file = Vec::new();
    let mut e = png::Encoder::new(&mut file, wide, high);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    let written = e.write_header().and_then(|mut w| w.write_image_data(pixels));
    written.map_err(|e| format!("the picture cannot be saved: {e}"))?;
    Ok(file)
}
