//! Text, labels and boxes as plain rectangles, so the renderer needs no font file and no letter textures.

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
    [8,4,2,0,0,0,0], [0,0,14,1,15,17,15], [16,16,22,25,17,17,30], [0,0,14,16,16,17,14], [1,1,13,19,17,17,15], [0,0,14,17,31,16,14], [6,9,8,28,8,8,8], [0,15,17,17,15,1,14],
    [16,16,22,25,17,17,17], [4,0,12,4,4,4,14], [2,0,6,2,2,18,12], [16,16,18,20,24,20,18], [12,4,4,4,4,4,14], [0,0,26,21,21,17,17], [0,0,22,25,17,17,17], [0,0,14,17,17,17,14],
    [0,0,30,17,30,16,16], [0,0,13,19,15,1,1], [0,0,22,25,16,16,16], [0,0,14,16,14,1,30], [8,8,28,8,8,9,6], [0,0,17,17,17,19,13], [0,0,17,17,17,10,4], [0,0,17,17,21,21,10],
    [0,0,17,10,4,10,17], [0,0,17,17,15,1,14], [0,0,31,2,4,8,31], [2,4,4,8,4,4,2], [4,4,4,4,4,4,4], [8,4,4,2,4,4,8], [0,0,8,21,2,0,0],
];

/// Room for one character, with the space around it.
pub const WIDE: f32 = 6.0;
pub const HIGH: f32 = 10.0;

pub fn can_show(c: char) -> bool {
    (' '..='~').contains(&c)
}

/// `x y width height` in pixels from the top left, then a color with its opacity.
pub type Rect = [f32; 8];

/// Rectangles for one picture. All sizes are in pixels.
#[derive(Default)]
pub struct Flat {
    pub rects: Vec<Rect>,
    /// The size of one dot of a letter.
    pub dot: f32,
}

impl Flat {
    pub fn new(height: u32) -> Self {
        Self { rects: Vec::new(), dot: (height as f32 / 240.0).round().max(2.0) }
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, [r, g, b, a]: [f32; 4]) {
        self.rects.push([x, y, w, h, r, g, b, a]);
    }

    pub fn text(&mut self, x: f32, y: f32, text: &str, color: [f32; 4]) {
        let dot = self.dot;
        for (i, c) in text.chars().enumerate() {
            // A character without a picture is an empty box, so that it is not simply missing.
            let rows = if can_show(c) { LETTERS[c as usize - 32] } else { [31, 17, 17, 17, 17, 17, 31] };
            for (row, bits) in rows.into_iter().enumerate() {
                let mut from = 0;
                while from < 5 {
                    let on = |n: u32| n < 5 && bits & (16 >> n) != 0;
                    let long = (from..5).take_while(|n| on(*n)).count() as u32;
                    if long > 0 {
                        let at = (x + (i as f32 * WIDE + from as f32) * dot, y + row as f32 * dot);
                        self.rect(at.0, at.1, long as f32 * dot, dot, color);
                    }
                    from += long + 1;
                }
            }
        }
    }

    /// Text with a dark copy behind it, readable on any picture.
    pub fn bold(&mut self, x: f32, y: f32, text: &str, color: [f32; 4]) {
        self.text(x + self.dot, y + self.dot, text, [0.0, 0.0, 0.0, 0.7]);
        self.text(x, y, text, color);
    }

    /// Text on a dark plate.
    pub fn plate(&mut self, x: f32, y: f32, text: &str, color: [f32; 4]) {
        let d = self.dot;
        self.rect(x - 2.0 * d, y - 2.0 * d, self.width(text) + 3.0 * d, 11.0 * d, [0.0, 0.0, 0.0, 0.65]);
        self.text(x, y, text, color);
    }

    pub fn width(&self, text: &str) -> f32 {
        text.chars().count() as f32 * WIDE * self.dot
    }

    pub fn frame(&mut self, [x, y, w, h]: [f32; 4], color: [f32; 4]) {
        let d = (self.dot / 2.0).ceil();
        for [x, y, w, h] in [[x, y, w, d], [x, y + h - d, w, d], [x, y, d, h], [x + w - d, y, d, h]] {
            self.rect(x, y, w, h, color);
        }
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
        let mut flat = Flat::new(240);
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
