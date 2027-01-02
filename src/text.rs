//! Text, boxes and pictures over the game, as boxes that the graphics card fills. There is no font file: the letters are lines and
//! curves that are written here. One small texture says for each of its points how far away the middle of the nearest line is, so
//! that a letter is smooth at every size, and as thick or see-through as one wants.

use std::collections::BTreeMap;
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

/// The same characters for games that look real, and those that both fonts share, in tenths of a dot: lines from point to point,
/// with `h` or `v` before a point for a quarter of an oval that leaves along or upright, `c` for a curve with two points that pull
/// it, and `;` before a new line. Small letters begin at 17, and all stand on 60.
const SMOOTH: &str = "\
! 0,0 0,41;0,59 0,60
\" 0,0 0,13;12,0 12,13
# 13,3 7,57;31,3 25,57;1,20 38,20;-1,40 36,40
$ 36,11 c33,4 27,0 19,0 h2,15 c2,25 10,27 20,29 c30,31 38,34 38,45 v19,60 c10,60 3,56 0,48;19,-8 19,68
% 37,0 7,60;0,13 v9,2 h18,13 v9,24 h0,13;26,47 v35,36 h44,47 v35,58 h26,47
& 44,60 11,20 c4,11 8,0 19,0 c30,0 32,12 23,19 11,28 c-5,38 -1,60 17,60 c31,60 38,49 39,34
' 0,0 0,13
( 12,-5 c4,7 0,18 0,31 c0,44 4,56 12,68
) 0,-5 c8,7 12,18 12,31 c12,44 8,56 0,68
* 13,0 13,24;2,6 24,18;24,6 2,18
+ 0,34 32,34;16,18 16,50
, 3,58 3,61 0,70
- 0,35 20,35
. 0,59 0,60
/ 24,-3 0,64
0 0,30 v18,0 h36,30 v18,60 h0,30
1 5,13 21,0 21,60
2 1,15 c2,5 9,0 18,0 h35,16 c35,26 29,32 21,40 1,60 36,60
3 2,10 c4,3 11,0 18,0 h34,14 v18,28 12,28;18,28 h36,44 v18,60 c9,60 2,56 0,48
4 28,60 28,0 0,44 37,44
5 33,0 6,0 3,27 c7,23 12,21 18,21 h36,40 v18,60 c9,60 2,56 0,48
6 32,8 c29,3 25,0 19,0 h0,32 0,41 v18,60 h36,41 v18,22 h0,41
7 0,0 36,0 14,60
8 18,28 h3,14 v18,0 h33,14 v18,28 h0,44 v18,60 h36,44 v18,28
9 4,52 c7,57 11,60 17,60 h36,28 36,19 v18,0 h0,19 v18,38 h36,19
: 0,26 0,27;0,59 0,60
; 3,26 3,27;3,58 3,61 0,70
< 28,16 0,34 28,52
= 0,26 32,26;0,42 32,42
> 0,16 28,34 0,52
? 0,14 c1,5 8,0 16,0 h32,14 c32,26 16,27 16,42;16,59 16,60
@ 34,20 34,35 v42,43 h52,29 c52,9 42,-1 26,-1 h0,31 v26,64 c33,64 39,63 43,60;34,30 v24,19 h13,31 v24,43 h34,30
A 0,60 22,0 44,60;8,40 36,40
B 0,29 22,29 h37,45 v22,60 0,60 0,0 20,0 h34,15 v20,29
C 41,13 c38,5 31,0 23,0 h0,30 v23,60 c31,60 38,55 41,47
D 0,0 17,0 h41,30 v17,60 0,60 0,0
E 34,0 0,0 0,60 34,60;0,29 30,29
F 34,0 0,0 0,60;0,31 29,31
G 41,12 c38,5 31,0 23,0 h0,30 v23,60 h43,42 43,32 25,32
H 0,0 0,60;40,0 40,60;0,29 40,29
I 0,0 0,60
J 26,0 26,43 v13,60 c6,60 2,57 0,50
K 0,0 0,60;37,0 0,37;13,24 39,60
L 0,0 0,60 32,60
M 0,60 0,0 24,37 48,0 48,60
N 0,60 0,0 40,60 40,0
O 0,30 v23,0 h46,30 v23,60 h0,30
P 0,60 0,0 20,0 h37,18 v20,35 0,35
Q 0,30 v23,0 h46,30 v23,60 h0,30;29,44 45,63
R 0,60 0,0 20,0 h36,16 v20,33 0,33;19,33 38,60
S 36,11 c33,4 27,0 19,0 h2,15 c2,25 10,27 20,29 c30,31 38,34 38,45 v19,60 c10,60 3,56 0,48
T 0,0 40,0;20,0 20,60
U 0,0 0,39 v20,60 h40,39 40,0
V 0,0 22,60 44,0
W 0,0 15,60 30,6 45,60 60,0
X 0,0 39,60;39,0 0,60
Y 0,0 21,33 42,0;21,33 21,60
Z 1,0 37,0 0,60 38,60
[ 11,-5 0,-5 0,67 11,67
\\ 0,-3 24,64
] 0,-5 11,-5 11,67 0,67
^ 0,20 13,2 26,20
_ 0,67 34,67
` 0,-3 9,6
a 31,60 31,33 v17,17 c9,17 4,20 2,26;31,36 14,36 h0,48 v13,60 c22,60 31,56 31,44
b 0,0 0,60;0,38 v18,17 h36,38 v18,60 h0,38
c 33,27 c30,20 25,17 18,17 h0,38 v18,60 c25,60 30,57 33,50
d 36,0 36,60;36,38 v18,17 h0,38 v18,60 h36,38
e 0,38 36,38 v18,17 h0,38 v19,60 c26,60 31,57 34,52
f 22,0 18,0 h8,11 8,60;0,19 20,19
g 35,17 35,64 v18,80 c11,80 5,78 2,72;35,38 v18,17 h0,38 v18,59 h35,38
h 0,0 0,60;0,37 v18,17 h33,34 33,60
i 0,17 0,60;0,0 0,1
j 10,17 10,67 v0,80;10,0 10,1
k 0,0 0,60;31,17 0,43;11,34 33,60
l 0,0 0,50 v10,60 12,60
m 0,17 0,60;0,35 v15,17 h28,33 28,60;28,35 v43,17 h56,33 56,60
n 0,17 0,60;0,37 v18,17 h33,34 33,60
o 0,38 v19,17 h38,38 v19,60 h0,38
p 0,17 0,80;0,38 v18,17 h36,38 v18,60 h0,38
q 36,17 36,80;36,38 v18,17 h0,38 v18,60 h36,38
r 0,17 0,60;0,37 v17,17 21,17
s 30,26 c28,20 23,17 16,17 h2,28 c2,35 8,36 16,38 c24,40 31,42 31,49 v16,60 c8,60 2,57 0,51
t 9,4 9,48 v20,60 23,60;0,18 22,18
u 33,17 33,60;0,17 0,43 v15,60 h33,40
v 0,17 18,60 36,17
w 0,17 13,60 26,22 39,60 52,17
x 0,17 33,60;33,17 0,60
y 0,17 18,60;36,17 18,60 c13,73 10,80 1,80
z 1,17 31,17 0,60 32,60
{ 15,-5 c6,-5 7,0 7,10 7,20 c7,28 5,31 0,31 c5,31 7,34 7,42 7,52 c7,62 6,67 15,67
| 0,-5 0,68
} 0,-5 c9,-5 8,0 8,10 8,20 c8,28 10,31 15,31 c10,31 8,34 8,42 8,52 c8,62 9,67 0,67
~ 0,38 c4,28 11,29 16,34 c21,39 28,40 32,30
\u{a1} 0,17 0,18;0,36 0,77
\u{a3} 33,9 c31,3 27,0 21,0 h9,14 9,42 c9,50 5,57 0,60 35,60;1,30 26,30
\u{ab} 12,24 0,38 12,52;27,24 15,38 27,52
\u{b0} 0,8 v8,0 h16,8 v8,16 h0,8
\u{b7} 0,35 0,36
\u{bb} 0,24 12,38 0,52;15,24 27,38 15,52
\u{bf} 32,63 c31,72 24,77 16,77 h0,63 c0,51 16,50 16,35;16,18 16,17
\u{c6} 0,60 26,0 64,0;32,0 32,60 64,60;32,29 59,29;9,40 32,40
\u{d0} 0,0 17,0 h41,30 v17,60 0,60 0,0;-8,29 18,29
\u{d7} 2,21 28,47;28,21 2,47
\u{d8} 0,30 v23,0 h46,30 v23,60 h0,30;5,64 41,-4
\u{de} 0,0 0,60;0,13 20,13 h37,30 v20,46 0,46
\u{df} 0,60 0,17 v17,0 h33,13 c33,21 20,21 20,29 c20,38 37,37 37,48 v25,60 c20,60 17,59 14,57
\u{e6} 28,36 v15,17 c8,17 4,20 2,26;28,37 13,37 h0,48 v13,60 h28,44;28,38 62,38 v45,17 h28,38 v45,60 c52,60 57,57 60,52
\u{f0} 6,11 27,1;8,-1 c26,5 36,20 36,40 v18,60 h0,41 v18,22 c27,22 33,26 35,34
\u{f7} 0,34 32,34;16,19 16,20;16,48 16,49
\u{f8} 0,38 v19,17 h38,38 v19,60 h0,38;3,64 35,13
\u{fe} 0,0 0,80;0,38 v18,17 h36,38 v18,60 h0,38
\u{111} 36,0 36,60;36,38 v18,17 h0,38 v18,60 h36,38;19,8 46,8
\u{131} 0,17 0,60
\u{141} 0,0 0,60 32,60;-9,39 17,22
\u{142} 0,0 0,50 v10,60 12,60;-9,38 10,24
\u{152} 64,0 25,0 h0,30 v25,60 64,60;32,0 32,60;32,29 59,29
\u{153} 0,38 v16,17 h33,38 v16,60 h0,38;33,38 67,38 v50,17 h33,38 v50,60 c57,60 62,57 65,52
\u{2013} 0,35 28,35
\u{2014} 0,35 48,35
\u{2018} 5,-1 0,7 0,11
\u{2019} 5,0 5,4 0,12
\u{201c} 5,-1 0,7 0,11;17,-1 12,7 12,11
\u{201d} 5,0 5,4 0,12;17,0 17,4 12,12
\u{201e} 5,58 5,62 0,70;17,58 17,62 12,70
\u{2022} 2,35 v5,32 h8,35 v5,38 h2,35
\u{2026} 0,59 0,60;16,59 16,60;32,59 32,60
\u{20ac} 41,10 c38,4 33,0 27,0 h8,30 v27,60 c33,60 38,56 41,50;0,24 30,24;0,37 28,37
\u{2190} 44,34 0,34;17,17 0,34 17,51
\u{2191} 17,60 17,6;0,23 17,6 34,23
\u{2192} 0,34 44,34;27,17 44,34 27,51
\u{2193} 17,4 17,58;0,41 17,58 34,41
\u{2713} 0,36 13,52 38,12";

/// Letters with a sign: each time the letter, the one it is made of, and the sign.
const SIGNED: &str = "ÀA`ÁA'ÂA^ÃA~ÄA:ÅAoÇC,ÈE`ÉE'ÊE^ËE:ÌI`ÍI'ÎI^ÏI:ÑN~ÒO`ÓO'ÔO^ÕO~ÖO:ÙU`ÚU'ÛU^ÜU:ÝY'ŸY:\
àa`áa'âa^ãa~äa:åaoçc,èe`ée'êe^ëe:ìı`íı'îı^ïı:ñn~òo`óo'ôo^õo~öo:ùu`úu'ûu^üu:ýy'ÿy:\
ĀA-āa-ĂAuăauĄA;ąa;ĆC'ćc'ČCvčcvĎDvĒE-ēe-ĖE.ėe.ĘE;ęe;ĚEvěevĞGuğguĢG/ĪI-īı-ĮI;įi;İI.ĶK/ķk/ĹL'ĻL/ļl/\
ŃN'ńn'ŅN/ņn/ŇNvňnvŌO-ōo-ŐO\"őo\"ŔR'ŕr'ŘRvřrvŚS'śs'ŞS,şs,ȘS/șs/ŠSvšsvŢT,ţt,ȚT/țt/ŤTvŪU-ūu-ŮUoůuoŰU\"űu\"ŲU;ųu;ŹZ'źz'ŻZ.żz.ŽZvžzv";
/// These signs, from the middle of their letter, over a small one or below it.
const SIGNS: [(char, &str); 14] = [
    ('`', "-7,0 3,8"),
    ('\'', "7,0 -3,8"),
    ('^', "-9,8 0,0 9,8"),
    ('~', "-11,7 c-8,-1 -4,1 0,4 c4,7 8,9 11,1"),
    (':', "-8,4 -8,5;8,4 8,5"),
    ('o', "-6,2 v0,-4 h6,2 v0,8 h-6,2"),
    (',', "0,60 0,66 c9,66 8,79 -6,77"),
    ('v', "-9,0 0,8 9,0"),
    ('u', "-9,0 c-7,9 7,9 9,0"),
    ('-', "-9,4 9,4"),
    ('.', "0,4 0,5"),
    ('"', "-2,0 -9,8;11,0 4,8"),
    (';', "3,60 c-7,67 -3,77 8,74"),
    ('/', "1,69 -3,79"),
];

/// From one line of text to the next.
pub const HIGH: f32 = 11.0;
/// How thick the lines of a letter are, in dots.
const LINE: [f32; 2] = [1.1, 1.0];
/// How far from the lines the texture of the letters says how far away they are, in dots, and how many points it has for one.
const AROUND: f32 = 2.0;
const POINTS: f32 = 5.0;
/// After so many boxes, the rest is left out. No screen shows more, and a graphics card has no room for millions.
const MOST_RECTS: usize = 20_000;
/// How wide that texture is.
const WIDE: usize = 1024;

/// A letter: how far it moves the next one, where its part of the texture begins seen from its top left corner, and how large that
/// is, both in dots, and where it is in the texture.
struct Glyph {
    next: f32,
    at: [f32; 2],
    size: [f32; 2],
    from: [usize; 2],
}

/// All letters of a font.
pub struct Letters {
    glyphs: BTreeMap<char, Glyph>,
    /// How high the texture is, and how far away the next line is in each of its points: 0 is `AROUND` or more, 255 on a line.
    pub high: usize,
    pub texels: Vec<u8>,
    line: f32,
}

/// For toys, and for games that look real.
static FONTS: [LazyLock<Letters>; 2] = [LazyLock::new(|| Letters::new(false)), LazyLock::new(|| Letters::new(true))];

pub fn letters(smooth: bool) -> &'static Letters {
    &FONTS[usize::from(smooth)]
}

/// For characters without a picture, so that they are not simply missing.
const NONE: char = '\u{fffd}';

pub fn can_show(c: char) -> bool {
    c == ' ' || c != NONE && letters(true).glyphs.contains_key(&c)
}

type Lines = Vec<[[f32; 2]; 2]>;

/// The lines of a letter in `SMOOTH`, in dots.
fn drawn(path: &str) -> Lines {
    let point = |p: &str| -> [f32; 2] {
        let (x, y) = p.split_once(',').unwrap_or_default();
        [x, y].map(|n| n.parse::<f32>().unwrap_or(0.0) / 10.0)
    };
    let mut out = Vec::new();
    for line in path.split(';') {
        let mut points = line.split(' ');
        let mut at = point(points.next().unwrap_or_default());
        while let Some(p) = points.next() {
            let (how, rest) = p.split_at(usize::from(p.starts_with(['h', 'v', 'c'])));
            let mut to = point(rest);
            // A little squarer than an oval, as on signs.
            let pull = |a: f32, b: f32| a + (b - a) * 0.6;
            let between = match how {
                "h" => [[pull(at[0], to[0]), at[1]], [to[0], pull(to[1], at[1])]],
                "v" => [[at[0], pull(at[1], to[1])], [pull(to[0], at[0]), to[1]]],
                "c" => {
                    let between = [to, point(points.next().unwrap_or_default())];
                    to = point(points.next().unwrap_or_default());
                    between
                }
                _ => {
                    out.push([at, to]);
                    at = to;
                    continue;
                }
            };
            const STEPS: usize = 7;
            let on = |i: usize| {
                let t = i as f32 / STEPS as f32;
                let all = [at, between[0], between[1], to].into_iter().zip([1.0, 3.0, 3.0, 1.0]);
                let part =
                    |(i, (p, n)): (usize, ([f32; 2], f32))| p.map(|v| v * n * t.powi(i as i32) * (1.0 - t).powi(3 - i as i32));
                all.enumerate().map(part).fold([0.0; 2], |a, b| [a[0] + b[0], a[1] + b[1]])
            };
            out.extend((0..STEPS).map(|i| [on(i), on(i + 1)]));
            at = to;
        }
    }
    out
}

/// From the smallest to the largest x, or y.
fn span(lines: &Lines, which: usize) -> [f32; 2] {
    let all = || lines.iter().flatten().map(|p| p[which]);
    [all().fold(f32::MAX, f32::min), all().fold(f32::MIN, f32::max)]
}

fn moved(lines: &Lines, [x, y]: [f32; 2]) -> Lines {
    lines.iter().map(|l| l.map(|p| [p[0] + x, p[1] + y])).collect()
}

impl Letters {
    fn new(smooth: bool) -> Self {
        let named =
            SMOOTH.lines().filter_map(|l| l.split_once(' ')).filter_map(|(c, path)| Some((c.chars().next()?, drawn(path))));
        let mut all: BTreeMap<char, Lines> = named.collect();
        if !smooth {
            all.extend(LETTERS.iter().enumerate().skip(1).map(|(i, rows)| {
                let c = (i as u8 + 32) as char;
                (c, moved(&dotted(rows), [0.0, if "gpqy".contains(c) { 2.0 } else { 0.0 }]))
            }));
            all.insert('\u{131}', dotted(&[0, 0, 12, 4, 4, 4, 14]));
        }
        all.insert(NONE, dotted(&[31, 17, 17, 17, 17, 17, 31]));
        for signed in SIGNED.chars().collect::<Vec<_>>().as_chunks::<3>().0 {
            let [c, base, sign] = *signed;
            let (Some(lines), Some((_, path))) = (all.get(&base), SIGNS.iter().find(|s| s.0 == sign)) else { continue };
            let [left, right] = span(lines, 0);
            let high = if ",;/".contains(sign) { 0.0 } else { span(lines, 1)[0] - if smooth { 1.7 } else { 1.8 } };
            let sign = moved(&drawn(path), [(left + right) / 2.0, high]);
            all.insert(c, [lines.clone(), sign].concat());
        }
        let mut font = Self { glyphs: BTreeMap::new(), high: 0, texels: Vec::new(), line: LINE[usize::from(smooth)] };
        let (mut x, mut y, mut row) = (0, 0, 0);
        for (c, lines) in all {
            let digit = c.is_ascii_digit();
            // Digits are all as wide, so that a clock does not tremble.
            let [left, right] = if digit { [0.0, if smooth { 3.6 } else { 4.0 }] } else { span(&lines, 0) };
            // What is round or slanted stands a little closer to its neighbor than what is straight.
            let beside = |right_side: bool| {
                if !smooth {
                    return 1.05;
                }
                let free = |y: f32| {
                    let near = lines.iter().filter(|l| (l[0][1].min(l[1][1]) - 0.4..=l[0][1].max(l[1][1]) + 0.4).contains(&y));
                    let free = near.flatten().map(|p| if right_side { right - p[0] } else { p[0] - left }).fold(1.6, f32::min);
                    free.max(0.0)
                };
                let [top, bottom] = span(&lines, 1).map(|y| y.clamp(0.0, 6.0));
                let mean = (0..9).map(|i| free(top + (bottom - top) * i as f32 / 8.0)).sum::<f32>() / 9.0;
                if digit || bottom - top < 1.0 { 1.1 } else { 1.2 - 0.5 * mean }
            };
            let (before, after) = (beside(false), beside(true));
            let lines = moved(&lines, [before - left, 0.0]);
            let [xs, ys] = [0, 1].map(|n| span(&lines, n));
            let at = [xs[0] - AROUND, ys[0] - AROUND];
            let size = [xs[1] + AROUND - at[0], ys[1] + AROUND - at[1]].map(|n| (n * POINTS).ceil() as usize);
            if x + size[0] > WIDE {
                (x, y, row) = (0, y + row, 0);
            }
            row = row.max(size[1]);
            font.texels.resize(font.texels.len().max((y + row) * WIDE), 0);
            for [from, to] in &lines {
                let way = [to[0] - from[0], to[1] - from[1]];
                let long = (way[0] * way[0] + way[1] * way[1]).max(1e-9);
                let near = |n: usize| {
                    let on = |v: f32| ((v - at[n]) * POINTS).max(0.0) as usize;
                    on(from[n].min(to[n]) - AROUND)..(on(from[n].max(to[n]) + AROUND) + 1).min(size[n])
                };
                for py in near(1) {
                    for px in near(0) {
                        let p = [at[0] + (px as f32 + 0.5) / POINTS - from[0], at[1] + (py as f32 + 0.5) / POINTS - from[1]];
                        let t = ((p[0] * way[0] + p[1] * way[1]) / long).clamp(0.0, 1.0);
                        let far = (p[0] - way[0] * t).hypot(p[1] - way[1] * t);
                        let texel = &mut font.texels[(y + py) * WIDE + x + px];
                        *texel = (*texel).max(((1.0 - far / AROUND) * 255.0) as u8);
                    }
                }
            }
            let next = before + (right - left) + after;
            let size_in_dots = size.map(|n| n as f32 / POINTS);
            font.glyphs.insert(c, Glyph { next, at, size: size_in_dots, from: [x, y] });
            x += size[0];
        }
        font.high = (font.texels.len() / WIDE).next_multiple_of(4);
        font.texels.resize(font.high * WIDE, 0);
        font
    }

    fn glyph(&self, c: char) -> Option<&Glyph> {
        self.glyphs.get(&c).or_else(|| self.glyphs.get(&NONE))
    }
}

/// A letter of `LETTERS` as lines.
fn dotted(rows: &[u8; 7]) -> Lines {
    let all = (0..7).flat_map(|y| (0..5).map(move |x| [x, y]));
    strokes(&all.filter(|[x, y]| rows[*y as usize] & (16 >> x) != 0).collect::<Vec<_>>())
}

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

/// What fills a box in pixels: its middle and half its size, the radius of its corners and how thick its edge is, with 0 for all of
/// it, and its color with the opacity. For a letter, the radius is half as thick as its lines, and then comes how many pixels
/// `AROUND` is. For a picture of the game, it is -1 less the number of the picture.
/// `of` is the part of the texture, from corner to corner; for a plain box it is -1 and how many pixels soft its edge is.
/// Nothing of it is seen outside of `clip`: left, top, right, bottom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub at: [f32; 4],
    pub form: [f32; 2],
    pub of: [f32; 4],
    pub color: [f32; 4],
    pub clip: [f32; 4],
}

/// Boxes for one picture. All sizes are in pixels.
pub struct Flat {
    pub rects: Vec<Rect>,
    /// The size of one dot of a letter.
    pub dot: f32,
    /// How much all that comes now is seen, from 0 to 1, and where.
    pub seen: f32,
    pub clip: [f32; 4],
    font: &'static Letters,
}

impl Flat {
    /// Texts are as large as the smaller side of the picture allows, so a line that fits elsewhere also fits on an upright phone.
    pub fn new(size: (u32, u32), smooth: bool) -> Self {
        let dot = (size.0.min(size.1) as f32 / 270.0).max(1.4);
        Self { rects: Vec::new(), dot, seen: 1.0, clip: [0.0, 0.0, size.0 as f32, size.1 as f32], font: letters(smooth) }
    }

    fn push(&mut self, [x, y, w, h]: [f32; 4], form: [f32; 2], of: [f32; 4], [r, g, b, a]: [f32; 4]) {
        let c = self.clip;
        // What is scrolled away costs nothing.
        if a * self.seen > 0.0 && self.rects.len() < MOST_RECTS && x < c[2] && y < c[3] && x + w > c[0] && y + h > c[1] {
            let at = [x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0];
            self.rects.push(Rect { at, form, of, color: [r, g, b, a * self.seen], clip: c });
        }
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) {
        self.round([x, y, w, h], 0.0, color);
    }

    pub fn round(&mut self, at: [f32; 4], radius: f32, color: [f32; 4]) {
        self.push(at, [radius.min(at[2] / 2.0).min(at[3] / 2.0), 0.0], [-1.0, 0.0, 0.0, 0.0], color);
    }

    /// A soft shadow below a box.
    pub fn shade(&mut self, [x, y, w, h]: [f32; 4], radius: f32, dark: f32) {
        let (soft, down) = (7.0 * self.dot, 2.0 * self.dot);
        let at = [x - soft, y - soft + down, w + 2.0 * soft, h + 2.0 * soft];
        self.push(at, [radius + soft, 0.0], [-1.0, 2.0 * soft, 0.0, 0.0], [0.0, 0.0, 0.0, dark]);
    }

    /// Only the edge of a box.
    pub fn frame(&mut self, at: [f32; 4], radius: f32, color: [f32; 4]) {
        let radius = radius.min(at[2] / 2.0).min(at[3] / 2.0);
        self.push(at, [radius, (self.dot / 2.0).ceil()], [-1.0, 0.0, 0.0, 0.0], color);
    }

    /// One of the game's own pictures.
    pub fn picture(&mut self, at: [f32; 4], radius: f32, which: usize, color: [f32; 4]) {
        self.push(at, [radius, -1.0 - which as f32], [0.0, 0.0, 1.0, 1.0], color);
    }

    pub fn text(&mut self, x: f32, y: f32, text: &str, color: [f32; 4]) {
        let (d, font) = (self.dot, self.font);
        // The middle of the first line, not its corner. Lines along begin with a pixel, so that they are sharp.
        let (mut x, y) = (x - 0.55 * d, (y + d * 6.0).round() - 5.5 * d);
        for c in text.chars() {
            let Some(g) = font.glyph(c).filter(|_| c != ' ') else {
                x += if font.line > 1.0 { 4.1 } else { 3.2 } * d;
                continue;
            };
            let [fx, fy] = g.from.map(|n| n as f32);
            let (wide, high) = (WIDE as f32, font.high as f32);
            let of = [fx / wide, fy / high, (fx + g.size[0] * POINTS) / wide, (fy + g.size[1] * POINTS) / high];
            let at = [x + g.at[0] * d, y + g.at[1] * d, g.size[0] * d, g.size[1] * d];
            self.push(at, [font.line * d / 2.0, AROUND * d], of, color);
            x += g.next * d;
        }
    }

    /// Text on a dark plate.
    pub fn plate(&mut self, x: f32, y: f32, text: &str, color: [f32; 4]) {
        let d = self.dot;
        self.round([x - 2.0 * d, y - 2.0 * d, self.width(text) + 4.0 * d, HIGH * d], 2.0 * d, [0.0, 0.0, 0.0, 0.65]);
        self.text(x, y, text, color);
    }

    pub fn width(&self, text: &str) -> f32 {
        let wide = |c: char| match self.font.glyph(c) {
            Some(g) if c != ' ' => g.next,
            _ if self.font.line > 1.0 => 4.1,
            _ => 3.2,
        };
        // What stands before the first and after the last letter does not count, but half of their lines does.
        (text.chars().map(wide).sum::<f32>() - 1.1).max(0.0) * self.dot
    }

    /// Breaks text into lines that are not wider than this, between words where it can.
    pub fn wrap(&self, text: &str, most: f32) -> Vec<String> {
        let most = most + 0.01;
        let mut out = Vec::new();
        for line in text.lines() {
            let mut now = String::new();
            for word in line.split(' ') {
                let more = if now.is_empty() { word.to_string() } else { format!("{now} {word}") };
                if self.width(&more) <= most {
                    now = more;
                    continue;
                }
                if !now.is_empty() {
                    out.push(std::mem::take(&mut now));
                }
                for c in word.chars() {
                    now.push(c);
                    if self.width(&now) > most && now.chars().count() > 1 {
                        now.pop();
                        out.push(std::mem::replace(&mut now, c.to_string()));
                    }
                }
            }
            out.push(now);
        }
        out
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
        for smooth in [false, true] {
            let font = letters(smooth);
            assert!(font.high <= 1024, "{}", font.high);
            let mut known = std::collections::BTreeSet::new();
            for (c, g) in &font.glyphs {
                let part = |y: usize| &font.texels[(g.from[1] + y) * WIDE + g.from[0]..][..(g.size[0] * POINTS).round() as usize];
                let picture: Vec<&[u8]> = (0..(g.size[1] * POINTS).round() as usize).map(part).collect();
                assert!(picture.concat().iter().any(|t| *t > 220), "{c} has no lines");
                assert!(g.at[1] + AROUND > -2.5 && g.at[1] + g.size[1] - AROUND < 8.5, "{c} is too high for its line");
                // Here the sign is a letter, or two letters look the same in most languages.
                assert!(known.insert((g.at.map(f32::to_bits), picture)) || "Ððđ".contains(*c), "{c} looks like another one");
            }
            let mut flat = Flat::new((320, 240), smooth);
            flat.text(0.0, 0.0, "\u{4e00}", [1.0; 4]);
            assert!(!flat.rects.is_empty(), "an unknown character is still visible");
        }
        assert!("abcXYZ019 éüñßøÅçœŁżğ".chars().all(can_show) && !can_show('\u{4e00}'));
    }

    #[test]
    fn wrapping_loses_nothing() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("abcdefgh ij", 3), ["abc", "def", "gh", "ij"]);
        assert_eq!(wrap("a\nb", 9), ["a", "b"]);
        let flat = Flat::new((320, 240), true);
        let text = "One long line of the story, and Donaudampfschifffahrtsgesellschaft";
        for most in [30.0, 80.0, 300.0] {
            let lines = flat.wrap(text, most);
            assert!(lines.iter().all(|l| flat.width(l) <= most + 0.1), "{lines:?}");
            assert_eq!(lines.concat().replace(' ', ""), text.replace(' ', ""));
        }
    }
}
