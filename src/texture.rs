//! Pictures on surfaces, from `.png` files and, in jpeg.rs, from `.jpg` ones. Only the small part of the format that programs write by default is read;
//! the rest is refused by name.

use crate::jpeg;
use std::sync::Arc;

/// Pictures larger than this are refused, before there is room for them.
const LARGEST: usize = 2048;
/// Different textures in one game.
pub const MOST: usize = 16;

/// One look of a surface.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Texture {
    /// Files with its color, with the way it faces (green is up, as in glTF), and with how rough (green) and metal (blue) it is.
    pub files: [Option<Vec<u8>>; 3],
    /// How wide it is in the world before it repeats. 0: the model says what goes where.
    pub size: f32,
}

#[derive(Clone, Debug)]
struct Image {
    wide: usize,
    high: usize,
    pixels: Vec<[u8; 4]>,
}

/// A picture of the HUD.
#[derive(Clone, Debug)]
pub struct Icon {
    pub path: String,
    /// How wide it is where it is 1 high.
    pub wide: f32,
    /// As a square, with colors as strong as they are solid, so that what nobody sees has none.
    image: Image,
}

impl Icon {
    pub fn new(path: &str, png: &[u8]) -> Result<Self, String> {
        let mut image = read(png)?;
        image
            .pixels
            .iter_mut()
            .for_each(|p| [0, 1, 2].iter().for_each(|i| p[*i] = (u16::from(p[*i]) * u16::from(p[3]) / 255) as u8));
        let wide = image.wide as f32 / image.high as f32;
        // Small ones get several texels for each pixel, so that these have sharp edges.
        let large = image.wide.max(image.high);
        let side = large.next_power_of_two().clamp(64, 256);
        // Large ones are made larger softly.
        let soft = large >= 48 && image.wide.min(image.high) < side;
        Ok(Self {
            path: path.to_string(),
            wide,
            image: if soft { image.soft(side * 2).square(side) } else { image.square(side) },
        })
    }
}

/// What is wrong with a picture, if anything.
pub fn check(png: &[u8]) -> Result<(), String> {
    read(png).map(|_| ())
}

/// What a byte probably is, from those before it. A row holds only how far each is from that, in one of five ways.
fn guess(how: u8, left: u8, up: u8, corner: u8) -> Option<u8> {
    Some(match how {
        0 => 0,
        1 => left,
        2 => up,
        3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
        4 => {
            // The neighbor closest to left + up - corner.
            let [l, u, c] = [left, up, corner].map(i16::from);
            let (by_left, by_up, by_corner) = ((u - c).abs(), (l - c).abs(), (l + u - 2 * c).abs());
            if by_left <= by_up && by_left <= by_corner {
                left
            } else if by_up <= by_corner {
                up
            } else {
                corner
            }
        }
        _ => return None,
    })
}

/// The picture for people who wait for it: up to 512 pixels on each side, with 8 bits for each color.
/// None if that would not make it smaller, or if it is not a picture.
#[cfg(not(target_family = "wasm"))]
pub fn smaller(png: &[u8]) -> Option<Vec<u8>> {
    let image = read(png).ok()?;
    // Drawing makes a square of it anyway.
    let side = image.wide.max(image.high).min(512);
    let pixels = image.square(side).pixels;
    let grey = pixels.iter().all(|p| p[0] == p[1] && p[1] == p[2]);
    let step = if grey { 1 } else { 3 };
    let (mut above, mut rows) = (vec![0; side * step], Vec::new());
    for line in pixels.chunks(side) {
        let line: Vec<u8> = line.iter().flat_map(|p| &p[..step]).copied().collect();
        let written = |how: u8| {
            let off = |i: usize| {
                let (left, corner) = if i < step { (0, 0) } else { (line[i - step], above[i - step]) };
                line[i].wrapping_sub(guess(how, left, above[i], corner).unwrap_or(0))
            };
            [how].into_iter().chain((0..line.len()).map(off)).collect::<Vec<u8>>()
        };
        // The one with the smallest numbers packs best.
        rows.extend(
            (0..5).map(written).min_by_key(|row| row.iter().map(|b| u32::from((*b).min(b.wrapping_neg()))).sum::<u32>())?,
        );
        above = line;
    }
    // ponytail: no checksums, because only `read` gets to see it, and that does not look at them.
    let part = |name: &[u8], data: &[u8]| [&(data.len() as u32).to_be_bytes(), name, data, &[0; 4]].concat();
    let long = (side as u32).to_be_bytes();
    let head = [&long[..], &long, &[8, if grey { 0 } else { 2 }, 0, 0, 0]].concat();
    let data = miniz_oxide::deflate::compress_to_vec_zlib(&rows, 9);
    let new = [b"\x89PNG\r\n\x1a\n".to_vec(), part(b"IHDR", &head), part(b"IDAT", &data)].concat();
    // A photograph is much smaller without what nobody sees of it. Drawn ones keep their edges.
    let photo = jpeg::write(side, side, &pixels, 90);
    let new = if photo.len() * 2 < new.len() { photo } else { new };
    (new.len() < png.len()).then_some(new)
}

/// What a picture says about places, by how bright each pixel is: how high hills are, or how much grows there.
#[derive(Debug)]
pub struct Grey {
    wide: usize,
    high: usize,
    /// From black to white, row by row from above.
    values: Vec<u16>,
    /// Whether it has 16 bits for each pixel. With 8, hills have steps.
    pub fine: bool,
    /// Whether strokes made it. Then what grows at one place does not depend on what was painted elsewhere.
    pub painted: bool,
}

impl Grey {
    pub fn new(png: &[u8]) -> Result<Self, String> {
        let raw = unpacked(png, LARGEST + 1)?;
        let value = |p: &[u8]| match raw.color {
            3 => raw.palette.get(usize::from(p[0]) * 3).map(|v| u16::from(*v) * 257),
            _ => Some(if raw.bytes == 2 { u16::from_be_bytes([p[0], p[1]]) } else { u16::from(p[0]) * 257 }),
        };
        let values: Option<Vec<u16>> = raw.data.chunks(raw.step).map(value).collect();
        Ok(Self { wide: raw.wide, high: raw.high, values: values.ok_or(BROKEN)?, fine: raw.bytes == 2, painted: false })
    }

    /// What a brush painted, row by row.
    pub fn painted([wide, high]: [usize; 2], values: Vec<u16>) -> Self {
        Self { wide, high, values, fine: true, painted: true }
    }

    /// From 0 to 1, for a place on ground of this size, seen from its middle. The picture covers all of it, with its upper side at
    /// the back. In between it goes smoothly and never further than the pixels around, with sums and products only.
    /// ponytail: where many pixels are in one cell of the ground, most of them do not count.
    pub fn over(&self, size: [f32; 3], x: f32, z: f32) -> f32 {
        let [(c, a), (r, b)] = [(x / size[0], self.wide), (z / size[2], self.high)].map(|(p, n)| {
            let at = (p + 0.5).clamp(0.0, 1.0) * (n - 1) as f32;
            let (i, t) = (at as usize, at - at.floor());
            let (s, t2) = (1.0 - t, t * t);
            let parts = [s * s * s, (3.0 * t - 6.0) * t2 + 4.0, ((3.0 - 3.0 * t) * t + 3.0) * t + 1.0, t2 * t];
            ([0, 1, 2, 3].map(|k| (i + k).clamp(1, n) - 1), parts.map(|p| p / 6.0))
        });
        let row = |k: usize| (0..4).map(|i| f32::from(self.values[r[k] * self.wide + c[i]]) * a[i]).sum::<f32>();
        ((0..4).map(|k| row(k) * b[k]).sum::<f32>() / 65535.0).clamp(0.0, 1.0)
    }
}

const BROKEN: &str = "it is cut off or broken";

/// The pixels of a file as they are in it.
struct Raw<'a> {
    wide: usize,
    high: usize,
    color: u8,
    /// For each color of a pixel, and for the pixel.
    bytes: usize,
    step: usize,
    palette: &'a [u8],
    clear: &'a [u8],
    data: Vec<u8>,
}

fn unpacked(png: &[u8], most: usize) -> Result<Raw<'_>, String> {
    if png.starts_with(&[0xff, 0xd8]) {
        return Err("this is a JPEG picture, which is not exact enough here: save it as PNG".into());
    }
    let mut rest = png.strip_prefix(b"\x89PNG\r\n\x1a\n").ok_or("this is not a PNG or JPEG picture")?;
    let broken = BROKEN;
    let (mut head, mut palette, mut clear, mut data): (&[u8], &[u8], &[u8], Vec<u8>) = (&[], &[], &[], Vec::new());
    while let Some((start, after)) = rest.split_first_chunk::<8>() {
        let long = u32::from_be_bytes([start[0], start[1], start[2], start[3]]) as usize;
        let (part, after) = after.split_at_checked(long).ok_or(broken)?;
        match &start[4..] {
            b"IHDR" => head = part,
            b"PLTE" => palette = part,
            b"tRNS" => clear = part,
            b"IDAT" => data.extend(part),
            b"IEND" => break,
            _ => {}
        }
        rest = after.get(4..).ok_or(broken)?;
    }
    let &[a, b, c, d, e, f, g, h, depth, color, _, _, laced] = head else { return Err(broken.into()) };
    let (wide, high) = (u32::from_be_bytes([a, b, c, d]) as usize, u32::from_be_bytes([e, f, g, h]) as usize);
    if wide.min(high) == 0 || wide.max(high) > most {
        return Err(format!("it has {wide} x {high} pixels, and {most} x {most} is the limit"));
    }
    let parts = match color {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => return Err(broken.into()),
    };
    if laced != 0 || !(depth == 8 || depth == 16 && color != 3) {
        return Err("save it without interlacing, with 8 or 16 bits for each color".into());
    }
    let bytes = usize::from(depth / 8);
    let (step, row) = (parts * bytes, wide * parts * bytes);
    let mut all = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&data, (row + 1) * high).map_err(|_| broken)?;
    if all.len() != (row + 1) * high {
        return Err(broken.into());
    }
    let mut above = vec![0; row];
    let mut data = Vec::with_capacity(row * high);
    for line in all.chunks_mut(row + 1) {
        let (how, line) = line.split_first_mut().ok_or(broken)?;
        for i in 0..row {
            let (left, corner) = if i < step { (0, 0) } else { (line[i - step], above[i - step]) };
            line[i] = line[i].wrapping_add(guess(*how, left, above[i], corner).ok_or(broken)?);
        }
        above.copy_from_slice(line);
        data.extend_from_slice(line);
    }
    Ok(Raw { wide, high, color, bytes, step, palette, clear, data })
}

fn read(png: &[u8]) -> Result<Image, String> {
    if png.starts_with(&[0xff, 0xd8]) {
        return jpeg::read(png, LARGEST).map(|(wide, high, pixels)| Image { wide, high, pixels });
    }
    let Raw { wide, high, color, bytes, step, palette, clear, data } = unpacked(png, LARGEST)?;
    let pixel = |p: &[u8]| {
        // Of two bytes the first one is enough.
        let v = |i: usize| p[i * bytes];
        Some(match color {
            0 => [v(0), v(0), v(0), 255],
            4 => [v(0), v(0), v(0), v(1)],
            3 => {
                let c = palette.get(usize::from(v(0)) * 3..)?.first_chunk::<3>()?;
                [c[0], c[1], c[2], clear.get(usize::from(v(0))).copied().unwrap_or(255)]
            }
            6 => [v(0), v(1), v(2), v(3)],
            _ => [v(0), v(1), v(2), 255],
        })
    };
    let pixels: Option<Vec<[u8; 4]>> = data.chunks(step).map(pixel).collect();
    Ok(Image { wide, high, pixels: pixels.ok_or(BROKEN)? })
}

impl Image {
    /// As a larger square without steps: each pixel is between the four around its place.
    fn soft(&self, side: usize) -> Self {
        let near = |n: usize, long: usize| {
            let at = ((n as f32 + 0.5) * long as f32 / side as f32 - 0.5).clamp(0.0, (long - 1) as f32);
            (at as usize, (at as usize + 1).min(long - 1), at.fract())
        };
        let mix = |a: [f32; 4], b: [f32; 4], t: f32| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
        let pixel = |i: usize| {
            let ((x, right, tx), (y, below, ty)) = (near(i % side, self.wide), near(i / side, self.high));
            let row = |y: usize| {
                mix(self.pixels[y * self.wide + x].map(f32::from), self.pixels[y * self.wide + right].map(f32::from), tx)
            };
            mix(row(y), row(below), ty).map(|v: f32| v.round() as u8)
        };
        Self { wide: side, high: side, pixels: (0..side * side).map(pixel).collect() }
    }

    /// As a square: each pixel is the mean of what it covers.
    /// ponytail: colors are mixed as they are stored, so fine patterns get a little darker far away.
    fn square(&self, side: usize) -> Self {
        let span = |n: usize, long: usize| (n * long / side)..((n + 1) * long / side).max(n * long / side + 1);
        let pixel = |i: usize| {
            let (mut sum, mut count) = ([0u32; 4], 0);
            for y in span(i / side, self.high) {
                for p in &self.pixels[y * self.wide..][span(i % side, self.wide)] {
                    sum.iter_mut().zip(p).for_each(|(s, v)| *s += u32::from(*v));
                    count += 1;
                }
            }
            sum.map(|s| ((s + count / 2) / count) as u8)
        };
        Self { wide: side, high: side, pixels: (0..side * side).map(pixel).collect() }
    }
}

/// All textures of a game as a graphics card wants them: squares of one size, then all of them half as large, down to one pixel.
#[derive(Default)]
pub struct Layers {
    pub side: usize,
    pub count: usize,
    /// Red, green, blue and how rough.
    pub color: Vec<u8>,
    /// Which way it faces, and how metal.
    pub relief: Vec<u8>,
}

impl Layers {
    pub fn new(all: &[Texture]) -> Self {
        let most = if all.len() > MOST / 2 { 512 } else { 1024 };
        let read = |t: &Texture| t.files.each_ref().map(|f| f.as_ref().and_then(|f| read(f).ok()));
        let mut side = 1;
        let mut now: Vec<[Image; 2]> = Vec::new();
        // The sizes come from the heads, so no more than one texture is open at its full size.
        for f in all.iter().flat_map(|t| t.files.iter().flatten()) {
            let number = |at: usize| f.get(at..at + 4).map_or(1, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
            let photo = f.starts_with(&[0xff, 0xd8]);
            let long = if photo { jpeg::long(f).unwrap_or(most) } else { number(16).max(number(20)) };
            side = side.max(long.min(most).next_power_of_two());
        }
        for t in all {
            let [color, normal, rough] = read(t).map(|i| i.map(|i| i.square(side).pixels));
            let many = |v: [u8; 4]| vec![v; side * side];
            let mut color = color.unwrap_or_else(|| many([255; 4]));
            let mut relief = normal.unwrap_or_else(|| many([128, 128, 255, 255]));
            color.iter_mut().for_each(|c| c[3] = 255);
            relief.iter_mut().for_each(|r| (r[2], r[3]) = (255, 255));
            // In a grey picture blue says nothing.
            let grey = rough.iter().flatten().all(|p| p[0] == p[1] && p[1] == p[2]);
            for ((c, r), from) in color.iter_mut().zip(&mut relief).zip(rough.iter().flatten()) {
                c[3] = from[1];
                r[2] = if grey { 255 } else { from[2] };
            }
            now.push([color, relief].map(|pixels| Image { wide: side, high: side, pixels }));
        }
        if now.is_empty() {
            now.push([[255; 4], [128, 128, 255, 255]].map(|p| Image { wide: 1, high: 1, pixels: vec![p] }));
        }
        let mut out = Self { side, count: now.len(), ..Self::default() };
        loop {
            for [color, relief] in &now {
                out.color.extend(color.pixels.as_flattened());
                out.relief.extend(relief.pixels.as_flattened());
            }
            let half = now[0][0].wide / 2;
            if half == 0 {
                return out;
            }
            now.iter_mut().flatten().for_each(|i| *i = i.square(half));
        }
    }

    /// The pictures of the HUD in the same way, without any relief.
    pub fn icons(all: &[Icon]) -> Self {
        let most = if all.len() > 32 { 128 } else { 256 };
        let side = all.iter().map(|i| i.image.wide.min(most)).max().unwrap_or(1);
        let (mut out, mut now) = (Self { side, count: all.len().max(1), ..Self::default() }, side);
        while now > 0 {
            all.iter().for_each(|i| out.color.extend(i.image.square(now).pixels.as_flattened()));
            now /= 2;
        }
        if all.is_empty() { Self { color: vec![0; 4], ..out } } else { out }
    }
}

/// The pictures that say where something is on hills, as a graphics card wants them: squares, with four pictures in each.
#[derive(Default)]
pub struct Masks {
    pub side: usize,
    pub count: usize,
    pub texels: Vec<u8>,
}

impl Masks {
    pub fn new(all: &[Arc<Grey>]) -> Self {
        let Some(side) = all.iter().map(|g| g.wide.max(g.high).next_power_of_two().min(1024)).max() else {
            return Self::default();
        };
        let on = |i: usize| (i as f32 + 0.5) / side as f32 - 0.5;
        let texel = |i: usize| {
            let (four, x, z) = (&all[i / (side * side) * 4..], on(i % side), on(i / side % side));
            [0, 1, 2, 3].map(|k| four.get(k).map_or(0, |g| (g.over([1.0; 3], x, z) * 255.0 + 0.5) as u8))
        };
        let count = all.len().div_ceil(4);
        Self { side, count, texels: (0..side * side * count).flat_map(texel).collect() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(wide: u32, high: u32, depth: u8, color: u8, rows: &[u8]) -> Vec<u8> {
        let part = |name: &[u8], data: &[u8]| [&(data.len() as u32).to_be_bytes(), name, data, &[0; 4]].concat();
        let head = [&wide.to_be_bytes()[..], &high.to_be_bytes(), &[depth, color, 0, 0, 0]].concat();
        let data = miniz_oxide::deflate::compress_to_vec_zlib(rows, 6);
        [b"\x89PNG\r\n\x1a\n".to_vec(), part(b"IHDR", &head), part(b"IDAT", &data), part(b"IEND", &[])].concat()
    }

    #[test]
    fn reads_every_way_of_writing_a_row() {
        // Two pixels in each row, always 10 and 30, written with each of the five ways.
        let rows = [0, 10, 30, 1, 10, 20, 2, 0, 0, 3, 5, 10, 4, 0, 0];
        let i = read(&png(2, 5, 8, 0, &rows)).unwrap();
        assert!(i.pixels.chunks(2).all(|p| p[0][0] == 10 && p[1][0] == 30), "{:?}", i.pixels);
        // All 16 bits count for heights, each pixel has its place, and nothing is higher than the highest.
        let g = Grey::new(&png(3, 2, 16, 0, &[0, 0, 0, 1, 0, 255, 255, 0, 1, 2, 0, 0, 255, 255])).unwrap();
        assert!(g.fine && g.values == [0, 256, 65535, 258, 0, 65535]);
        let at = |x: f32, z: f32| g.over([20.0, 1.0, 10.0], x, z);
        assert!(at(10.0, 5.0) > 0.8 && at(0.0, 5.0) < 0.35 && at(-10.0, -5.0) < 0.01, "{}", at(0.0, 5.0));
        assert!((0..=40).all(|i| (0.0..=1.0).contains(&at(i as f32 - 20.0, 3.0))));
        assert_eq!(read(&png(1, 1, 16, 2, &[0, 1, 9, 2, 9, 3, 9])).unwrap().pixels, [[1, 2, 3, 255]]);
    }

    /// Half of it is red, a quarter cannot be seen, and the last quarter is as good as white.
    #[test]
    fn a_picture_of_the_hud_keeps_its_form_and_what_nobody_sees_has_no_color() {
        let row = |left: [u8; 4], right: [u8; 4]| [&[0][..], &left, &left, &right, &right].concat();
        let (red, white) = ([255, 0, 0, 255], [253, 255, 254, 255]);
        let rows = [row(red, [9, 200, 9, 0]), row(red, white)].concat();
        let icon = Icon::new("a", &png(4, 2, 8, 6, &rows)).unwrap();
        let at = |x: usize, y: usize| icon.image.pixels[y * 64 + x];
        assert_eq!((icon.wide, icon.image.wide), (2.0, 64));
        assert_eq!([at(0, 0), at(31, 63), at(32, 31), at(32, 32)], [red, red, [0; 4], white], "sharp edges");
        // Larger ones come without steps, and however many there are, they are as large as each other.
        let steps = |x: usize| [if x < 50 { 0 } else { 255 }; 3];
        let rows: Vec<u8> = (0..100).flat_map(|_| std::iter::once(0).chain((0..100).flat_map(steps))).collect();
        let soft = Icon::new("b", &png(100, 100, 8, 2, &rows)).unwrap();
        assert!(soft.image.wide == 128 && soft.image.pixels[..128].iter().any(|p| (1..255).contains(&p[0])));
        let all = Layers::icons(&[icon, soft]);
        assert_eq!((all.side, all.count, all.color.len()), (128, 2, 2 * 4 * (128 * 128 * 4 / 3)));
        assert_eq!(Layers::icons(&[]).color.len(), 4);
    }

    #[test]
    fn makes_large_pictures_smaller() {
        // 1024 x 1024 with 16 bits, and different everywhere, so mixed up pixels would show.
        let noise = |x: u32, y: u32, i: u32| (((x * 31 + i) ^ (y * 57)).wrapping_mul(2654435761) >> 24) as u8;
        let row = |y: u32| (0..1024).flat_map(move |x| (0..6).map(move |i| noise(x, y, i)));
        let rows: Vec<u8> = (0..1024).flat_map(|y| [0].into_iter().chain(row(y))).collect();
        let large = png(1024, 1024, 16, 2, &rows);
        let small = smaller(&large).unwrap();
        assert!(small.len() * 4 < large.len());
        assert_eq!(read(&large).unwrap().square(512).pixels, read(&small).unwrap().pixels);
        // It is as small as it gets now, and a grey picture stays grey.
        assert_eq!(smaller(&small), None);
        // Soft colors, as a photograph has them, are written as one.
        let soft = |y: u32| (0..1024).flat_map(move |x: u32| [x / 5, y / 6, (x * y) >> 13].map(|v| v as u8 + noise(x, y, v) / 8));
        let soft: Vec<u8> = (0..1024).flat_map(|y| [0].into_iter().chain(soft(y))).collect();
        assert!(smaller(&png(1024, 1024, 8, 2, &soft)).unwrap().starts_with(&[0xff, 0xd8]));
        let rows: Vec<u8> = (0..1024).flat_map(|y| [0].into_iter().chain((0..1024).map(move |x| noise(x, y, 0)))).collect();
        let grey = read(&smaller(&png(1024, 1024, 8, 0, &rows)).unwrap()).unwrap();
        assert!(grey.pixels.iter().all(|p| p[0] == p[1] && p[1] == p[2]));
        assert_eq!(smaller(b"RIFF"), None);
    }

    #[test]
    fn broken_and_huge_pictures_are_refused() {
        let good = png(2, 1, 8, 0, &[0, 1, 2]);
        assert!((0..good.len() - 12).all(|n| check(&good[..n]).is_err()));
        assert!(check(&png(60_000, 60_000, 8, 6, &[])).unwrap_err().contains("is the limit"));
        assert!(check(&png(2, 2, 8, 0, &[0, 1, 2])).is_err() && check(&png(2, 1, 8, 0, &[0; 4000])).is_err());
        assert!(check(&png(2, 1, 8, 0, &[9, 1, 2])).is_err() && check(&png(1, 1, 8, 3, &[0, 7])).is_err());
        assert!(check(&[0xff, 0xd8, 0xff]).is_err() && Grey::new(&[0xff, 0xd8, 0xff]).unwrap_err().contains("JPEG"));
    }

    #[test]
    fn layers_go_down_to_one_pixel() {
        let one = |p| Texture { files: [Some(p), None, None], size: 1.0 };
        let l = Layers::new(&[one(png(4, 2, 8, 0, &[0, 0, 0, 100, 100, 0, 0, 0, 100, 100])), Texture::default()]);
        assert_eq!((l.side, l.count, l.color.len()), (4, 2, (16 + 4 + 1) * 2 * 4));
        assert_eq!(l.color[l.color.len() - 8..], [50, 50, 50, 255, 255, 255, 255, 255]);
        // A photograph says its size in another place, and is as sharp as a picture of any other kind.
        let photo = jpeg::write(64, 40, &[[10, 200, 30, 255]; 64 * 40], 90);
        assert_eq!((Layers::new(&[one(photo)]).side, jpeg::long(include_bytes!("../tests/pictures/finer.jpg"))), (64, Some(45)));
        // Rough and metal: equal numbers mean nothing special unless the whole picture is grey.
        let metal =
            |rows: &[u8]| Layers::new(&[Texture { files: [None, None, Some(png(2, 2, 8, 2, rows))], size: 1.0 }]).relief[2];
        assert_eq!(metal(&[0, 9, 0, 0, 0, 80, 0, 0, 0, 90, 0, 0, 70, 0]), 0);
        assert_eq!(metal(&[0, 9, 9, 9, 8, 8, 8, 0, 7, 7, 7, 6, 6, 6]), 255);
    }
}
