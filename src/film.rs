//! A play as one picture: a few moments side by side, each with its tick.

use crate::model;
use crate::render::{Extra, Renderer};
use crate::run::{Play, Report, play_seen};
use crate::world::Game;
use serde_json::{Value as Json, json};
use std::rc::Rc;

/// Moments shown when nobody asks for certain ones.
const USUAL: u32 = 6;

#[derive(Clone, Debug, Default)]
pub struct Film {
    /// Certain ticks. Empty means evenly spread, with the first and the last.
    pub at: Vec<u32>,
    /// Boxes and names around everything.
    pub labels: bool,
    /// Without the ticks.
    pub plain: bool,
    /// How wide and high each moment is, if not as usual.
    pub size: Option<[usize; 2]>,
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
    let mut renderer = pollster::block_on(Renderer::offscreen(game))?;
    let [wide, high] = film.size.unwrap_or(if ticks.len() == 1 { [960, 540] } else { [480, 270] });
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
        let caption = if film.plain { String::new() } else { format!("tick {}{end}", w.tick) };
        let size = (wide as u32, high as u32);
        let hands = crate::hud::first(game, w, size);
        renderer.draw(game, w, size, &Extra { labels: film.labels, caption, hands, ..Extra::default() });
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

/// Moments of each movement.
const MOMENTS: u32 = 5;
/// More would make a picture that nobody can read.
const MOST_MOVES: usize = 60;

/// Every movement of a `.glb` file as one picture: a field for each, with its name and five figures, from its beginning to its end.
/// It is the film of a small game in which these five do the same, one a little later than the other.
/// With `clips`, it is the movements of that file on the model.
pub fn movements(model: &[u8], clips: Option<&[u8]>) -> Result<(Vec<u8>, String), Vec<String>> {
    let fail = |e: String| vec![e];
    let names = model::read(clips.unwrap_or(model)).map_err(fail)?.bones.map_or_else(Vec::new, |b| b.names());
    let shown = &names[..names.len().min(MOST_MOVES)];
    let moves: serde_json::Map<String, Json> =
        shown.iter().enumerate().map(|(i, n)| (format!("m{i}"), json!({ "move": n, "whole": true }))).collect();
    let mut kind = json!({ "shape": "box 1.4 2 1.4", "body": "none", "model": "a.glb", "fields": { "late": 0 } });
    if clips.is_some() {
        kind["clips"] = "b.glb".into();
    }
    if !moves.is_empty() {
        kind["moves"] = moves.into();
    }
    // Without movements, one sees it from all sides.
    let turn = |i: u32| if names.is_empty() { i * 360 / MOMENTS } else { 40 };
    let figures =
        (0..MOMENTS).map(|i| json!({ "kind": "one", "at": [f64::from(i) * 1.7 - 3.4, 1, 0], "turn": turn(i), "late": i }));
    let things: Vec<Json> =
        figures.chain([json!({ "kind": "eye", "at": [0, 0.9, 0] }), json!({ "kind": "floor", "at": [0, -0.5, 0] })]).collect();
    let game = json!({
        "smolengine": 1, "name": "movements", "game": { "name": "" }, "hud": [{ "text": "{name}", "at": "bottom" }],
        "look": { "follow": "eye", "camera": [0, 0.7, 6.3], "sky": "#aebfd0" }, "levels": { "all": things },
        "kinds": { "one": kind, "eye": { "body": "none" }, "floor": { "shape": "box 60 1 60", "body": "fixed", "color": "#8a8f98" } },
    });
    let open = |rules: &str| {
        Game::open(&game.to_string(), rules, &|path| Ok(if path == "b.glb" { clips.unwrap_or(model) } else { model }.to_vec()))
            .map(Rc::new)
    };
    let all = open("")?;
    let long = |i: usize| {
        let figure = all.kinds.iter().find_map(|k| k.figure.as_ref())?;
        figure.moves.iter().find(|m| m.name == format!("m{i}")).map(|m| m.clip.ticks())
    };
    let (mut rules, mut at, mut now, mut said) = (String::new(), Vec::new(), 0, String::new());
    for (i, name) in shown.iter().enumerate() {
        let ticks = long(i).unwrap_or(1);
        // Long enough for the one before to be over.
        now += ticks + 30;
        at.push(now);
        // A name can be anything, also something that ends the text in the rule.
        let name: String = name.chars().filter(|c| c.is_alphanumeric() || " _-|.:".contains(*c)).take(60).collect();
        let text = format!("{name}, {:.1} s", f64::from(ticks) / 60.0);
        rules += &format!(
            "if tick() == {now} - ({ticks} * (2 * me.late + 1) + {MOMENTS}) / {} {{ act(me, \"m{i}\"); g.name = \"{text}\"; }}\n",
            MOMENTS * 2
        );
        said += &format!("{text}\n");
    }
    if names.len() > shown.len() {
        said += &format!("and {} more, which are not in the picture\n", names.len() - shown.len());
    }
    let game = open(&format!("fn one_tick(g, me) {{\n{rules}}}"))?;
    let last = at.last().copied().unwrap_or(1);
    let r = Report { ticks: last, ..Report::default() };
    let play = Play { ticks: Some(last), ..Play::default() };
    let (png, _) = film(&game, &play, &r, &Film { at: if at.is_empty() { vec![1] } else { at }, plain: true, ..Film::default() })
        .map_err(fail)?;
    Ok((png, if said.is_empty() { "no movements: it is shown from five sides\n".into() } else { said }))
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
