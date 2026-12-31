//! Text, labels and boxes, all as boxes with round corners, so the renderer needs no font file and no letter textures.

use std::sync::LazyLock;

/// Five wide and seven high, one number per row, for the characters from space to `~`.
#[rustfmt::skip]
const LETTERS: [[u8; 7]; 95] = [
    [0,0,0,0,0,0,0], [4,4,4,4,4,0,4], [10,10,10,0,0,0,0], [10,10,31,10,31,10,10], [4,15,20,14,5,30,4], [24,25,2,4,8,19,3], [12,18,20,8,21,18,13], [4,4,8,0,0,0,0],
    [2,4,8,8,8,4,2], [8,4,2,2,2,4,8], [0,4,21,14,21,4,0], [0,4,4,31,4,4,0], [0,0,0,0,12,4,8], [0,0,0,31,0,0,0], [0,0,0,0,0,12,12], [0,1,2,4,8,16,0],
    [14,17,19,21,25,17,14], [4,12,4,4,4,4,14], [14,17,1,2,4,8,31], [31,2,4,2,1,17,14], [2,6,10,18,31,2,2], [31,16,30,1,1,17,14], [6,8,16,30,17,17,14], [31,1,2,4,8,8,8],
    [14,17,17,14,17,17,14], [14,17,17,15,1,2,12], [0,12,12,0,12,12,0], [0,12,12,0,12,4,8], [2,4,8,16,8,4,2], [0,0,31,0,31,0,0], [8,4,2,1,2,4,8], [14,17,1,2,4,0,4],
    [14,17,1,13,21,21,14], [14,17,17,31,17,17,17], [30,17,17,30,17,17,30], [14,17,16,16,16,17,14], [28,18,17,17,17,18,28], [31,16,16,30,16,16,31], [31,16,16,30,16,16,16], [14,17,16,23,17,17,15],
    [17,17,17,31,17,17,17], [14,4,4,4,4,4,14], [7,2,2,2,2,18,12], [17,18,20,24,20,18,17], [16,16,16,16,16,16,31], [17,27,21,21,17,17,17], [17,17,25,21,19,17,17], [14,17,17,17,17,17,14],
    [30,17,17,30,16,16,16], [14,17,17,17,21,18,13], [30,17,17,30,20,18,17], [15,16,16,14,1,1,30], [31,4,4,4,4,4,4], [17,17,17,17,17,17,14], [17,17,17,17,17,10,4], [17,17,17,21,21,21,10],
    [17,17,10,4,10,17,17], [17,17,17,10,4,4,4], [31,1,2,4,8,16,31], [14,8,8,8,8,8,14], [0,16,8,4,2,1,0], [14,2,2,2,2,2,14], [4,10,17,0,0,0,0], [0,0,0,0,0,0,31],
    [8,4,2,0,0,0,0], [0,0,14,1,15,17,15], [16,16,22,25,17,17,30], [0,0,14,16,16,17,14], [1,1,13,19,17,17,15], [0,0,14,17,31,16,14], [6,9,8,28,8,8,8], [15,17,17,17,15,1,14],
    [16,16,22,25,17,17,17], [4,0,12,4,4,4,14], [2,0,6,2,2,18,12], [16,16,18,20,24,20,18], [12,4,4,4,4,4,14], [0,0,26,21,21,17,17], [0,0,22,25,17,17,17], [0,0,14,17,17,17,14],
    [30,17,17,17,30,16,16], [15,17,17,17,15,1,1], [0,0,22,25,16,16,16], [0,0,14,16,14,1,30], [8,8,28,8,8,9,6], [0,0,17,17,17,19,13], [0,0,17,17,17,10,4], [0,0,17,17,21,21,10],
    [0,0,17,10,4,10,17], [17,17,17,17,15,1,14], [0,0,31,2,4,8,31], [2,4,4,8,4,4,2], [4,4,4,4,4,4,4], [8,4,4,2,4,4,8], [0,0,8,21,2,0,0],
];

/// From one line of text to the next.
pub const HIGH: f32 = 11.0;
/// Between two letters.
const GAP: f32 = 2.1;
/// How thick the lines of a letter are.
const LINE: f32 = 1.1;

pub fn can_show(c: char) -> bool {
    (' '..='~').contains(&c)
}

/// A letter as lines, in dots from its top left.
struct Glyph {
    wide: f32,
    lines: Vec<[[f32; 2]; 2]>,
}

static GLYPHS: LazyLock<Vec<Glyph>> = LazyLock::new(|| {
    // The last one is an empty box for characters without a picture, so that they are not simply missing.
    let all = LETTERS.iter().copied().chain([[31, 17, 17, 17, 17, 17, 31]]);
    all.enumerate()
        .map(|(i, rows)| {
            let c = (i as u8 + 32) as char;
            let dots: Vec<[i32; 2]> =
                (0..7).flat_map(|y| (0..5).map(move |x| [x, y])).filter(|[x, y]| rows[*y as usize] & (16 >> x) != 0).collect();
            let (from, to) = (dots.iter().map(|d| d[0]).min().unwrap_or(0), dots.iter().map(|d| d[0]).max().unwrap_or(2));
            // Digits are all as wide, so that a clock does not tremble.
            let (from, to) = if c.is_ascii_digit() { (0, 4) } else { (from, to) };
            let below = if "gpqy".contains(c) { 2.0 } else { 0.0 };
            let place = |[x, y]: [f32; 2]| [x - from as f32, y + below];
            Glyph { wide: (to - from) as f32, lines: strokes(&dots).into_iter().map(|l| l.map(place)).collect() }
        })
        .collect()
});

/// Joins the dots that touch, and rounds the corners where a line goes from straight to slanted.
fn strokes(dots: &[[i32; 2]]) -> Vec<[[f32; 2]; 2]> {
    let on = |x, y| dots.contains(&[x, y]);
    let next = |[x, y]: [i32; 2]| {
        let straight = [[1, 0], [0, 1], [-1, 0], [0, -1]].into_iter().filter(move |[a, b]| on(x + a, y + b));
        let slanted = [[1, 1], [-1, 1], [-1, -1], [1, -1]];
        let slanted = slanted.into_iter().filter(move |[a, b]| on(x + a, y + b) && !on(x + a, y) && !on(x, y + b));
        straight.chain(slanted).collect::<Vec<_>>()
    };
    let mut out = Vec::new();
    for dot in dots {
        let (at, ways) = (dot.map(|n| n as f32), next(*dot));
        let toward = |w: [i32; 2], far: f32| [at[0] + w[0] as f32 * far, at[1] + w[1] as f32 * far];
        match ways[..] {
            // Every line is drawn from the middle between two dots, half by each of them.
            [a, b]
                if a[0] * b[0] + a[1] * b[1] <= 0
                    && (a[0] * a[1] != 0 || b[0] * b[1] != 0)
                    && [a[0] + b[0], a[1] + b[1]] != [0, 0] =>
            {
                let (from, to) = (toward(a, 0.5), toward(b, 0.5));
                let curve =
                    |t: f32| [0, 1].map(|n| (1.0 - t) * (1.0 - t) * from[n] + 2.0 * t * (1.0 - t) * at[n] + t * t * to[n]);
                out.extend([0.0, 1.0, 2.0].map(|i| [curve(i / 3.0), curve((i + 1.0) / 3.0)]));
            }
            [a, b] if [a[0] + b[0], a[1] + b[1]] == [0, 0] => out.push([toward(a, 0.5), toward(b, 0.5)]),
            [] => out.push([at, at]),
            _ => out.extend(ways.iter().map(|w| [at, toward(*w, 0.5)])),
        }
    }
    out
}

/// A box with round corners, in pixels: its middle, half its size, the radius of the corners, how far it is turned, and its
/// color with the opacity. With a radius below 0 only its edge is drawn, and the turn says how thick that is.
pub type Rect = [f32; 10];

/// Boxes for one picture. All sizes are in pixels.
#[derive(Default)]
pub struct Flat {
    pub rects: Vec<Rect>,
    /// The size of one dot of a letter.
    pub dot: f32,
}

impl Flat {
    /// Texts are as large as the smaller side of the picture allows, so a line that fits elsewhere also fits on an upright phone.
    pub fn new(size: (u32, u32)) -> Self {
        Self { rects: Vec::new(), dot: (size.0.min(size.1) as f32 / 270.0).max(1.4) }
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) {
        self.round([x, y, w, h], 0.0, color);
    }

    pub fn round(&mut self, [x, y, w, h]: [f32; 4], radius: f32, [r, g, b, a]: [f32; 4]) {
        self.rects.push([x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0, radius.min(w / 2.0).min(h / 2.0), 0.0, r, g, b, a]);
    }

    /// Only the edge of a box.
    pub fn frame(&mut self, [x, y, w, h]: [f32; 4], radius: f32, [r, g, b, a]: [f32; 4]) {
        let thick = (self.dot / 2.0).ceil();
        self.rects.push([x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0, -radius.max(0.01), thick, r, g, b, a]);
    }

    pub fn text(&mut self, x: f32, y: f32, text: &str, [r, g, b, a]: [f32; 4]) {
        let (d, thick) = (self.dot, LINE * self.dot / 2.0);
        // The middle of the first dot, not its corner.
        let (mut x, y) = (x + d / 2.0, y + d / 2.0);
        for c in text.chars() {
            let glyph = &GLYPHS[if can_show(c) { c as usize - 32 } else { LETTERS.len() }];
            for [from, to] in &glyph.lines {
                let (wide, high) = ((to[0] - from[0]) * d, (to[1] - from[1]) * d);
                let middle = [x + (from[0] + to[0]) / 2.0 * d, y + (from[1] + to[1]) / 2.0 * d];
                let long = wide.hypot(high) / 2.0 + thick;
                self.rects.push([middle[0], middle[1], long, thick, thick, high.atan2(wide), r, g, b, a]);
            }
            x += (glyph.wide + GAP) * d;
        }
    }

    /// Text on a dark plate.
    pub fn plate(&mut self, x: f32, y: f32, text: &str, color: [f32; 4]) {
        let d = self.dot;
        self.round([x - 2.0 * d, y - 2.0 * d, self.width(text) + 4.0 * d, HIGH * d], 2.0 * d, [0.0, 0.0, 0.0, 0.65]);
        self.text(x, y, text, color);
    }

    pub fn width(&self, text: &str) -> f32 {
        let wide = |c: char| GLYPHS[if can_show(c) { c as usize - 32 } else { LETTERS.len() }].wide + GAP;
        // The last letter has no gap after it, but its dots are one wide.
        (text.chars().map(wide).sum::<f32>() - GAP + 1.0).max(0.0) * self.dot
    }
}

/// Breaks text into lines of at most `most` characters, between words where it can.
pub fn wrap(text: &str, most: usize) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut now = String::new();
        for word in line.split(' ') {
            if !now.is_empty() && now.chars().count() + 1 + word.chars().count() > most {
                out.push(std::mem::take(&mut now));
            } else if !now.is_empty() {
                now.push(' ');
            }
            for c in word.chars() {
                if now.chars().count() >= most.max(1) {
                    out.push(std::mem::take(&mut now));
                }
                now.push(c);
            }
        }
        out.push(now);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_differ_and_stay_in_their_box() {
        let all: std::collections::BTreeSet<_> = LETTERS.iter().collect();
        assert_eq!(all.len(), 95, "two characters look the same");
        assert!(LETTERS.iter().flatten().all(|row| *row < 32));
        let mut flat = Flat::new((320, 240));
        flat.text(0.0, 0.0, "é", [1.0; 4]);
        assert!(!flat.rects.is_empty(), "an unknown character is still visible");
    }

    #[test]
    fn wrapping_loses_nothing() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("abcdefgh ij", 3), ["abc", "def", "gh", "ij"]);
        assert_eq!(wrap("a\nb", 9), ["a", "b"]);
    }
}
