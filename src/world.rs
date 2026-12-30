//! Names. A misspelled field, action or hook must never fail silently.

/// Edit distance, counting a swap of two neighbours ("tuoch") as one edit.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut d = vec![vec![0; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    d[0] = (0..=b.len()).collect();
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let sub = d[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = sub.min(d[i - 1][j] + 1).min(d[i][j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[a.len()][b.len()]
}

/// The error text for a name that is not in `known`: says what was meant, or lists what exists.
pub fn unknown<'a>(what: &str, name: &str, known: impl IntoIterator<Item = &'a str>) -> String {
    let mut known: Vec<&str> = known.into_iter().collect();
    known.sort_unstable();
    let close = known.iter().map(|k| (distance(name, k), *k)).min();
    match close {
        Some((d, k)) if d <= 1 + name.chars().count() / 4 => {
            format!("unknown {what} \"{name}\", did you mean \"{k}\"?")
        }
        _ if known.is_empty() => format!("unknown {what} \"{name}\", none are declared"),
        _ => format!("unknown {what} \"{name}\", known: {}", known.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_only_when_close() {
        let hooks = ["coin_touch", "player_tick"];
        assert!(unknown("hook", "coin_tuoch", hooks).ends_with("did you mean \"coin_touch\"?"));
        assert!(unknown("field", "helth", ["speed", "health"]).contains("\"health\""));
        assert_eq!(unknown("field", "colour", ["at", "hp"]), "unknown field \"colour\", known: at, hp");
        assert!(unknown("field", "x", []).contains("none are declared"));
    }
}
