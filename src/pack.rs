//! The files of a game as one row of bytes, for a link or a web page: for each file the length of its name,
//! the name, the length of the file, and the file. Lengths have four bytes, the lowest first.

use std::collections::BTreeMap;

pub type Files = BTreeMap<String, Vec<u8>>;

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

#[cfg(test)]
mod tests {
    use super::*;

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
