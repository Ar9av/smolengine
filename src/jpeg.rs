//! Photographs from `.jpg` files: the usual kind, and the one that gets sharper while it loads. Any byte may be wrong here, so what
//! does not fit ends the reading, and nothing is made larger than the limit allows.

use std::f32::consts::{FRAC_1_SQRT_2, PI};

const BROKEN: &str = "it is cut off or broken";
/// More passes over the picture than this are no picture, but an attack.
const MOST_SCANS: usize = 64;

/// The order in which the 64 numbers of a block are written: from the coarsest to the finest.
const ORDER: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42,
    49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// Codes of up to 16 bits: how many there are of each length, and what they mean.
#[derive(Clone, Default)]
struct Codes {
    counts: [u8; 16],
    means: Vec<u8>,
}

/// Brightness, or one of two colors. Its blocks go on past the edge of the picture, up to where all colors end together.
struct Part {
    id: u8,
    across: usize,
    down: usize,
    table: usize,
    wide: usize,
    blocks: Vec<[i16; 64]>,
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    byte: u8,
    left: u8,
}

impl Bits<'_> {
    fn bit(&mut self) -> Option<i32> {
        if self.left == 0 {
            self.byte = *self.data.get(self.at)?;
            // Only a 0 may follow this byte; anything else begins the next piece of the file.
            if self.byte == 0xff && *self.data.get(self.at + 1)? != 0 {
                return None;
            }
            self.at += if self.byte == 0xff { 2 } else { 1 };
            self.left = 8;
        }
        self.left -= 1;
        Some(i32::from(self.byte >> self.left & 1))
    }

    fn number(&mut self, bits: u8) -> Option<i32> {
        (0..bits).try_fold(0, |n, _| Some(n << 1 | self.bit()?))
    }

    /// The same, but those that begin with a 0 are below zero.
    fn signed(&mut self, bits: u8) -> Option<i32> {
        if bits == 0 || bits > 16 {
            return (bits == 0).then_some(0);
        }
        let n = self.number(bits)?;
        Some(if n < 1 << (bits - 1) { n - (1 << bits) + 1 } else { n })
    }

    /// ponytail: bit by bit, which takes 0.1 seconds for 2 million pixels. A table for the first 8 bits if that is too slow.
    fn code(&mut self, codes: &Codes) -> Option<u8> {
        let (mut code, mut first, mut index) = (0, 0, 0);
        for count in codes.counts.map(i32::from) {
            code |= self.bit()?;
            if code - first < count {
                return codes.means.get((index + code - first) as usize).copied();
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

/// What one pass over the picture brings: which of the 64 numbers, and from which bit down to which.
struct Pass {
    from: usize,
    to: usize,
    high: u8,
    low: u8,
    /// How many blocks get nothing more.
    rest: i32,
}

impl Pass {
    fn block(&mut self, bits: &mut Bits, block: &mut [i16; 64], last: &mut i32, codes: [&Codes; 2]) -> Option<()> {
        let (one, mut k) = (1_i32 << self.low, self.from);
        if k == 0 {
            k = 1;
            if self.high == 0 {
                let size = bits.code(codes[0])?;
                *last = last.wrapping_add(bits.signed(size)?);
                block[0] = last.wrapping_mul(one) as i16;
            } else if bits.bit()? == 1 {
                block[0] |= one as i16;
            }
        }
        if self.high == 0 {
            if self.rest > 0 {
                self.rest -= 1;
                return Some(());
            }
            while k <= self.to {
                let code = bits.code(codes[1])?;
                let (zeros, size) = (code >> 4, code & 15);
                if size > 0 {
                    k += usize::from(zeros);
                    *block.get_mut(*ORDER.get(k)?)? = (bits.signed(size)? * one) as i16;
                    k += 1;
                } else if zeros == 15 {
                    k += 16;
                } else {
                    self.rest = (1 << zeros) + bits.number(zeros)? - 1;
                    break;
                }
            }
            return Some(());
        }
        // One more bit for numbers that are there, and new ones between them.
        let finer = |bits: &mut Bits, n: &mut i16| {
            if bits.bit()? == 1 && i32::from(*n) & one == 0 {
                *n = (i32::from(*n) + if *n > 0 { one } else { -one }) as i16;
            }
            Some(())
        };
        while self.rest == 0 && k <= self.to {
            let code = bits.code(codes[1])?;
            let (mut zeros, mut new) = (code >> 4, 0);
            if code & 15 > 0 {
                new = if bits.bit()? == 1 { one } else { -one };
            } else if zeros < 15 {
                self.rest = (1 << zeros) + bits.number(zeros)?;
                break;
            }
            while k <= self.to {
                let n = &mut block[ORDER[k]];
                k += 1;
                if *n != 0 {
                    finer(bits, n)?;
                } else if zeros == 0 {
                    *n = new as i16;
                    break;
                } else {
                    zeros -= 1;
                }
            }
        }
        if self.rest > 0 {
            for k in k..=self.to {
                let n = &mut block[ORDER[k]];
                if *n != 0 {
                    finer(bits, n)?;
                }
            }
            self.rest -= 1;
        }
        Some(())
    }
}

/// How wide and high it is, and its pixels, row by row from above.
pub fn read(file: &[u8], most: usize) -> Result<(usize, usize, Vec<[u8; 4]>), String> {
    let mut tables = [[1_i32; 64]; 4];
    let mut codes: [[Codes; 4]; 2] = Default::default();
    let (mut wide, mut high, mut every, mut plain, mut scans) = (0, 0, 0, false, 0);
    let mut parts: Vec<Part> = Vec::new();
    let mut at = 2;
    let word = |b: &[u8], i: usize| Some(usize::from(*b.get(i)?) << 8 | usize::from(*b.get(i + 1)?));
    loop {
        // What stands between two pieces does not count.
        while !matches!(file.get(at..at + 2).ok_or(BROKEN)?, [0xff, 0x01..=0xcf | 0xd9..=0xfe]) {
            at += 1;
        }
        let kind = file[at + 1];
        if kind == 0xd9 {
            break;
        }
        let long = word(file, at + 2).ok_or(BROKEN)?;
        let piece = file.get(at + 4..at + 2 + long).ok_or(BROKEN)?;
        at += 2 + long;
        match kind {
            0xdb => {
                let mut rest = piece;
                while let Some((head, after)) = rest.split_first() {
                    let size = if head >> 4 > 0 { 2 } else { 1 };
                    let (numbers, after) = after.split_at_checked(64 * size).ok_or(BROKEN)?;
                    let table = tables.get_mut(usize::from(head & 15)).ok_or(BROKEN)?;
                    for (k, n) in numbers.chunks(size).enumerate() {
                        table[ORDER[k]] = n.iter().fold(0, |sum, b| sum << 8 | i32::from(*b));
                    }
                    rest = after;
                }
            }
            0xc4 => {
                let mut rest = piece;
                while let Some((head, after)) = rest.split_first() {
                    let (counts, after) = after.split_first_chunk::<16>().ok_or(BROKEN)?;
                    let many = counts.iter().map(|n| usize::from(*n)).sum();
                    let (means, after) = after.split_at_checked(many).ok_or(BROKEN)?;
                    let place = codes.get_mut(usize::from(head >> 4)).and_then(|c| c.get_mut(usize::from(head & 15)));
                    *place.ok_or(BROKEN)? = Codes { counts: *counts, means: means.to_vec() };
                    rest = after;
                }
            }
            0xdd => every = word(piece, 0).ok_or(BROKEN)?,
            // Some programs say here that the colors are red, green and blue already.
            0xee if piece.starts_with(b"Adobe") => plain = piece.get(11) == Some(&0),
            0xc0..=0xc2 => {
                let &[8, _, _, _, _, count, ref all @ ..] = piece else { return Err(BROKEN.into()) };
                (high, wide) = (word(piece, 1).ok_or(BROKEN)?, word(piece, 3).ok_or(BROKEN)?);
                if !matches!(count, 1 | 3) || all.len() != usize::from(count) * 3 {
                    return Err("its colors are those of a printer: save it with red, green and blue".into());
                }
                if wide.min(high) == 0 || wide.max(high) > most {
                    return Err(format!("it has {wide} x {high} pixels, and {most} x {most} is the limit"));
                }
                let sizes = all.chunks(3).map(|c| [usize::from(c[1] >> 4), usize::from(c[1] & 15)]);
                let tops = sizes.fold([1, 1], |a, b| [a[0].max(b[0]), a[1].max(b[1])]);
                parts.clear();
                for c in all.chunks(3) {
                    let (across, down, table) = (usize::from(c[1] >> 4), usize::from(c[1] & 15), usize::from(c[2]));
                    if !(1..=4).contains(&across) || !(1..=4).contains(&down) || table > 3 {
                        return Err(BROKEN.into());
                    }
                    let [wide, high] =
                        [(wide, tops[0], across), (high, tops[1], down)].map(|(n, top, own)| n.div_ceil(top * 8) * own);
                    parts.push(Part { id: c[0], across, down, table, wide, blocks: vec![[0; 64]; wide * high] });
                }
            }
            0xda => {
                scans += 1;
                let Some((count, after)) = piece.split_first().filter(|_| scans <= MOST_SCANS) else { return Err(BROKEN.into()) };
                let (which, pass) = after.split_at_checked(usize::from(*count) * 2).ok_or(BROKEN)?;
                let &[from, to, bits] = pass else { return Err(BROKEN.into()) };
                let pass = Pass { from: from.into(), to: to.into(), high: bits >> 4, low: bits & 15, rest: 0 };
                let which: Option<Vec<_>> = which
                    .chunks(2)
                    .map(|c| {
                        let code = |kind: usize, n: u8| codes[kind].get(usize::from(n));
                        Some((parts.iter().position(|p| p.id == c[0])?, [code(0, c[1] >> 4)?, code(1, c[1] & 15)?]))
                    })
                    .collect();
                let which = which.filter(|w| !w.is_empty() && pass.from <= pass.to && pass.to < 64 && pass.low < 14);
                at = scan(file, at, &mut parts, &which.ok_or(BROKEN)?, pass, every, (wide, high)).ok_or(BROKEN)?;
            }
            0xc3 | 0xc5..=0xcf => return Err("this kind of JPEG is rare: save it as PNG".into()),
            _ => {}
        }
    }
    if parts.is_empty() || scans == 0 {
        return Err(BROKEN.into());
    }
    let [across, down] = [parts.iter().map(|p| p.across).max(), parts.iter().map(|p| p.down).max()].map(|n| n.unwrap_or(1));
    let planes: Vec<Vec<u8>> = parts.iter().map(|p| light(p, &tables[p.table])).collect();
    let pixel = |i: usize| {
        let (x, y) = (i % wide, i / wide);
        // ponytail: each pixel takes the nearest color, and not the mean of those around it. They are made smaller anyway.
        let v = |k: usize| {
            let p = &parts[k];
            f32::from(planes[k][y * p.down / down * p.wide * 8 + x * p.across / across])
        };
        if parts.len() == 1 {
            return [v(0) as u8, v(0) as u8, v(0) as u8, 255];
        }
        let (a, b, c) = (v(0), v(1) - 128.0, v(2) - 128.0);
        if plain {
            return [a as u8, v(1) as u8, v(2) as u8, 255];
        }
        let [r, g, b] = [a + 1.402 * c, a - 0.344_136 * b - 0.714_136 * c, a + 1.772 * b].map(|n| (n + 0.5) as u8);
        [r, g, b, 255]
    };
    Ok((wide, high, (0..wide * high).map(pixel).collect()))
}

/// Reads one pass, and says where it ends.
fn scan(
    file: &[u8],
    at: usize,
    parts: &mut [Part],
    which: &[(usize, [&Codes; 2])],
    mut pass: Pass,
    every: usize,
    (wide, high): (usize, usize),
) -> Option<usize> {
    let mut bits = Bits { data: file, at, byte: 0, left: 0 };
    let mut last = [0; 3];
    let [across, down] = [parts.iter().map(|p| p.across).max()?, parts.iter().map(|p| p.down).max()?];
    // A pass over one color alone ends at the edge of the picture.
    let alone = (which.len() == 1).then(|| which[0].0);
    let [columns, rows] = match alone {
        Some(i) => [(wide * parts[i].across).div_ceil(across * 8), (high * parts[i].down).div_ceil(down * 8)],
        None => [wide.div_ceil(across * 8), high.div_ceil(down * 8)],
    };
    for n in 0..columns * rows {
        if every > 0 && n > 0 && n % every == 0 {
            // Here one could go on after an error, so everything starts anew.
            while !matches!(file.get(bits.at..bits.at + 2)?, [0xff, 0xd0..=0xd7]) {
                bits.at += 1;
            }
            (bits.at, bits.left, pass.rest, last) = (bits.at + 2, 0, 0, [0; 3]);
        }
        let (x, y) = (n % columns, n / columns);
        for (i, codes) in which {
            let p = &mut parts[*i];
            let [a, d] = if alone.is_some() { [1, 1] } else { [p.across, p.down] };
            for k in 0..a * d {
                let place = (y * d + k / a) * p.wide + x * a + k % a;
                pass.block(&mut bits, p.blocks.get_mut(place)?, last.get_mut(*i)?, *codes)?;
            }
        }
    }
    Some(bits.at)
}

/// The waves of all blocks added up, as brightness from 0 to 255, row by row.
fn light(p: &Part, table: &[i32; 64]) -> Vec<u8> {
    let wave: [[f32; 8]; 8] = std::array::from_fn(|x| {
        std::array::from_fn(|u| {
            let high = if u == 0 { FRAC_1_SQRT_2 } else { 1.0 };
            high * 0.5 * libm::cosf((2 * x + 1) as f32 * u as f32 * PI / 16.0)
        })
    });
    let side = p.wide * 8;
    let mut all = vec![0; p.blocks.len() * 64];
    for (n, block) in p.blocks.iter().enumerate() {
        let mut half = [0.0_f32; 64];
        for u in 0..8 {
            for v in (0..8).filter(|v| block[v * 8 + u] != 0) {
                let n = (i32::from(block[v * 8 + u]) * table[v * 8 + u]) as f32;
                (0..8).for_each(|y| half[y * 8 + u] += n * wave[y][v]);
            }
        }
        let start = n / p.wide * 8 * side + n % p.wide * 8;
        for y in 0..8 {
            for x in 0..8 {
                let sum: f32 = (0..8).map(|u| half[y * 8 + u] * wave[x][u]).sum();
                all[start + y * side + x] = (sum + 128.5) as u8;
            }
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    const USUAL: &[u8] = include_bytes!("../tests/pictures/usual.jpg");
    const FINER: &[u8] = include_bytes!("../tests/pictures/finer.jpg");
    const PIECES: &[u8] = include_bytes!("../tests/pictures/pieces.jpg");
    const GREY: &[u8] = include_bytes!("../tests/pictures/grey.jpg");

    /// Red grows to the right and green down, with a blue disc in the middle.
    #[test]
    fn all_kinds_show_what_they_were_made_from() {
        for (name, file) in [("usual", USUAL), ("finer", FINER), ("pieces", PIECES), ("grey", GREY)] {
            let (wide, high, pixels) = read(file, 64).unwrap();
            assert_eq!((wide, high, pixels.len()), (45, 30, 45 * 30));
            let mut off = 0;
            for (i, p) in pixels.iter().enumerate() {
                let (x, y) = ((i % 45) as i32, (i / 45) as i32);
                let inside = (x - 22).pow(2) + (y - 15).pow(2) < 81;
                let mut want = [x * 255 / 44, y * 255 / 29, if inside { 200 } else { 40 }];
                if name == "grey" {
                    want = [(want[0] * 299 + want[1] * 587 + want[2] * 114) / 1000; 3];
                }
                off += (0..3).map(|k| (i32::from(p[k]) - want[k]).abs()).sum::<i32>();
            }
            let mean = off as f32 / pixels.len() as f32 / 3.0;
            assert!(mean < 5.0, "{name}: {mean} off");
        }
    }

    #[test]
    fn broken_ones_are_refused_and_never_stop_the_program() {
        for file in [USUAL, FINER, PIECES, GREY] {
            assert!((0..file.len() - 2).all(|n| read(&file[..n], 64).is_err()));
            assert!(read(file, 32).unwrap_err().contains("is the limit"));
            // Each byte wrong in three ways: some of these are still pictures.
            for i in 0..file.len() {
                for other in [0, 0xff, file[i] ^ 0x11] {
                    let mut wrong = file.to_vec();
                    wrong[i] = other;
                    let _ = read(&wrong, 64);
                }
            }
        }
    }
}
