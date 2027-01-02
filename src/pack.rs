//! The files of a game as one row of bytes, for a link or a web page: for each file the length of its name,
//! the name, the length of the file, and the file. Lengths have four bytes, the lowest first.

use std::collections::BTreeMap;

pub type Files = BTreeMap<String, Vec<u8>>;

/// A file with this name says that the page comes from a computer that waits for a second player.
pub const TOGETHER: &str = "together";

pub fn pack(files: &Files) -> Vec<u8> {
    let part = |b: &[u8]| [&(b.len() as u32).to_le_bytes(), b].concat();
    files.iter().flat_map(|(name, file)| [part(name.as_bytes()), part(file)].concat()).collect()
}

/// It may come from a stranger, so nothing in it is believed: a length can only cut out bytes that are there.
pub fn unpack(mut bytes: &[u8]) -> Result<Files, String> {
    let mut part = || {
        let (long, rest) = bytes.split_first_chunk::<4>()?;
        let (part, rest) = rest.split_at_checked(u32::from_le_bytes(*long) as usize)?;
        bytes = rest;
        Some((part, rest.is_empty()))
    };
    let mut files = Files::new();
    while let (Some((name, _)), Some((file, last))) = (part(), part()) {
        let Ok(name) = std::str::from_utf8(name) else { break };
        files.insert(name.to_string(), file.to_vec());
        if last {
            return Ok(files);
        }
    }
    Err("this is not a whole game; a part of the link may be missing".into())
}

/// A text that build.rs has packed, as `text` takes it.
#[macro_export]
macro_rules! packed {
    ($name:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $name))
    };
}

/// What `packed!` holds, as it was written.
#[cfg(not(target_family = "wasm"))]
pub fn text(packed: &[u8]) -> String {
    String::from_utf8(miniz_oxide::inflate::decompress_to_vec(packed).unwrap()).unwrap()
}

/// The first letter of what a link carries. A page that finds another one knows that it is too old or too new.
#[cfg(not(target_family = "wasm"))]
const FORM: char = '1';
/// The last letter. Some apps leave out a `-` or `_` at the end of a link, and without it a cut link is noticed.
#[cfg(not(target_family = "wasm"))]
const END: char = 'e';

/// Bytes that a link can unpack to. The same as in web/player.js.
#[cfg(not(target_family = "wasm"))]
pub const LARGEST: usize = 4 << 20;

/// The files as a piece of text that can follow the # of a link.
#[cfg(not(target_family = "wasm"))]
pub fn link(files: &Files) -> String {
    let small = miniz_oxide::deflate::compress_to_vec(&pack(files), 10);
    format!("{FORM}{}{END}", base64(&small, b"-_", ""))
}

/// `last` are the two characters after the digits, and `fill` stands for what is missing in the last group.
pub fn base64(bytes: &[u8], last: &[u8; 2], fill: &str) -> String {
    let letter = |n: u32| match n as u8 {
        n @ 0..26 => (b'A' + n) as char,
        n @ 26..52 => (b'a' + n - 26) as char,
        n @ 52..62 => (b'0' + n - 52) as char,
        n => last[usize::from(n) - 62] as char,
    };
    let group = |three: &[u8]| {
        let n = three.iter().fold(0, |n, b| n << 8 | u32::from(*b)) << (8 * (3 - three.len()));
        let text: String = (0..=three.len()).map(|i| letter(n >> (18 - 6 * i) & 63)).collect();
        text + fill.repeat(3 - three.len()).as_str()
    };
    bytes.chunks(3).map(group).collect()
}

/// Leaves out what only people need: comments, and spaces at the start and end of lines. Lines stay lines, except in JSON.
pub fn shorter(text: &str, json: bool) -> String {
    // Raw texts end in another way, and in a text that goes on in the next line, the column of its quote counts.
    if !json && ["#\"", "\\\n", "\\\r\n"].iter().any(|odd| text.contains(odd)) {
        return text.to_string();
    }
    let (mut out, mut rest) = (String::new(), text);
    while let Some(c) = rest.chars().next() {
        let long = match c {
            // These can hold rules again. With such texts inside of such a text, everything stays as it is.
            '`' => {
                let long = rest[1..].find('`').map_or(rest.len(), |i| i + 2);
                if rest[..long].rsplit_once("${").is_some_and(|(_, rule)| !rule.contains('}')) {
                    return text.to_string();
                }
                out += &rest[..long];
                long
            }
            '"' | '\'' => {
                let mut escaped = false;
                let end = rest.char_indices().skip(1).find(|(_, d)| {
                    let ends = *d == c && !escaped;
                    escaped = *d == '\\' && !escaped;
                    ends
                });
                let long = end.map_or(rest.len(), |(i, _)| i + 1);
                out += &rest[..long];
                long
            }
            '/' if rest.starts_with("//") => rest.find('\n').unwrap_or(rest.len()),
            '/' if rest.starts_with("/*") => {
                // It keeps two words apart.
                if !out.is_empty() && !out.ends_with(char::is_whitespace) {
                    out.push(' ');
                }
                // They can lie in each other.
                let (mut deep, mut at) = (0, 0);
                loop {
                    let here = &rest.as_bytes()[at..];
                    let (more, by) = if here.starts_with(b"/*") {
                        (1, 2)
                    } else if here.starts_with(b"*/") {
                        (-1, 2)
                    } else {
                        (0, 1)
                    };
                    (deep, at) = (deep + more, at + by);
                    if deep == 0 || at >= rest.len() {
                        break at.min(rest.len());
                    }
                }
            }
            c if c.is_whitespace() => {
                let long = rest.len() - rest.trim_start().len();
                if !json {
                    let line = rest[..long].contains('\n');
                    // A comment before this may have left a space.
                    out.truncate(if line { out.trim_end().len() } else { out.len() });
                    if !out.is_empty() && !out.ends_with(char::is_whitespace) {
                        out.push(if line { '\n' } else { ' ' });
                    }
                }
                long
            }
            c => {
                out.push(c);
                c.len_utf8()
            }
        };
        rest = &rest[long..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shorter_text_means_the_same() {
        assert_eq!(shorter("{ \"a b\" : [ 1, \"c \\\" // d\" ] }\n", true), r#"{"a b":[1,"c \" // d"]}"#);
        let rules = "// one\nfn a(g) {\n    let x = \"/* no */ \"; // two\n\n    /* a /* b */ c */ x += '\"' + 4 / 2;\n}\n";
        assert_eq!(shorter(rules, false), "fn a(g) {\nlet x = \"/* no */ \";\nx += '\"' + 4 / 2;\n}\n");
        assert_eq!(shorter("return/*c*/5;", false), "return 5;");
        for odd in ["let a = \"one \\\n        two\";  //", "let a = #\"say \"hi  there\" now\"#;  //"] {
            assert_eq!(shorter(odd, false), odd);
        }
        assert_eq!(shorter("a  `x  // ${ 1  + 2 } y`  b", false), "a `x  // ${ 1  + 2 } y` b");
        assert_eq!(shorter("a  `x ${ `y` }`", false), "a  `x ${ `y` }`");
        // Nothing here may run past the end.
        for odd in ["\"", "`", "`${", "'\\", "/*", "/* é", "/", "//", "é /* */", "\"é"] {
            shorter(odd, false);
        }
        assert_eq!([&b"Man"[..], b"Ma", b"M"].map(|b| base64(b, b"+/", "=")), ["TWFu", "TWE=", "TQ=="]);
        assert_eq!(base64(&[255, 239], b"-_", ""), "_-8");
    }

    #[test]
    fn a_packed_game_comes_back_and_a_cut_one_is_an_error() {
        let files = Files::from([("game.json".into(), b"{}".to_vec()), ("a/b.glb".into(), vec![]), ("z".into(), vec![0, 255])]);
        let all = pack(&files);
        assert_eq!(unpack(&all).unwrap(), files);
        for n in 0..all.len() {
            assert_ne!(unpack(&all[..n]).ok(), Some(files.clone()), "{n}");
        }
        assert!(unpack(&[255; 9]).is_err() && unpack(&[]).is_err());
    }
}
