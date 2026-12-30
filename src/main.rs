//! The command line. Only this file reads the disk.

use smolengine::run::{Play, Report, check, play};
use smolengine::world::{Game, unknown};
use std::{fs, io::Write, path::Path, process::ExitCode, rc::Rc};

/// Prints a line. Unlike `println!`, it does not panic when the reader has stopped reading, as in `smolengine guide | head`.
macro_rules! say {
    ($($text:tt)*) => { drop(writeln!(std::io::stdout(), $($text)*)) };
}

const HELP: &str = "smolengine: a tiny 3D game engine for agents

  smolengine guide                        how to write a game, on one page
  smolengine check <folder>               find mistakes without playing
  smolengine play <folder>                run every play in <folder>/plays
  smolengine play <folder> <name>         run one of them, and describe how it ends
  smolengine play <folder> \"hold right 0-3s; tap jump 45\"
      --until \"score == 3\"   stop when this is true, and fail if it never is (\"over\": won or lost)
      --expect \"won\"         must be true at the end; can be given more than once
      --level cave  --seed 7  --ticks 600

It exits with 1 when something is wrong.";

struct Files {
    game: String,
    rules: String,
    plays: Vec<(String, String)>,
}

fn read(folder: &str) -> Result<Files, Vec<String>> {
    let folder = Path::new(folder);
    let text = |path: &Path| fs::read_to_string(path).map_err(|e| vec![format!("cannot read {}: {e}", path.display())]);
    let mut plays = Vec::new();
    for entry in fs::read_dir(folder.join("plays")).into_iter().flatten().flatten() {
        let path = entry.path();
        if let Some(name) = path.file_stem().filter(|_| path.extension().is_some_and(|e| e == "json")) {
            plays.push((name.to_string_lossy().into_owned(), text(&path)?));
        }
    }
    plays.sort();
    Ok(Files { game: text(&folder.join("game.json"))?, rules: text(&folder.join("game.rhai"))?, plays })
}

/// The report in full, for one play.
fn show(r: &Report) {
    say!("{}", r.result);
    r.failures.iter().for_each(|f| say!("FAILED {f}"));
    r.notes.iter().for_each(|n| say!("note: {n}"));
    r.story.iter().for_each(|s| say!("{s}"));
    say!("most script steps in one tick: {}, world hash {:016x}\n\n{}", r.script, r.hash, r.end.trim_end());
}

fn run_plays(args: &[String]) -> Result<bool, Vec<String>> {
    let (mut words, mut flags) = (Vec::new(), Vec::new());
    let mut args = args.iter();
    while let Some(a) = args.next() {
        match a.strip_prefix("--") {
            None => words.push(a.as_str()),
            Some(name) => {
                const FLAGS: [&str; 5] = ["until", "expect", "level", "seed", "ticks"];
                if !FLAGS.contains(&name) {
                    return Err(vec![unknown("option", name, FLAGS)]);
                }
                flags.push((name, args.next().ok_or_else(|| vec![format!("--{name} needs a value")])?.clone()));
            }
        }
    }
    let [folder, what @ ..] = &words[..] else { return Err(vec!["which folder? smolengine play <folder>".into()]) };
    let files = read(folder)?;
    let game = Rc::new(Game::parse(&files.game, &files.rules)?);
    let named = |name: &str| files.plays.iter().find(|p| p.0 == name);
    let parse = |(name, text): &(String, String)| Play::parse(&format!("plays/{name}.json"), text);
    let mut one = match what {
        [] if flags.is_empty() => {
            let mut passed = !files.plays.is_empty();
            for file in &files.plays {
                let r = parse(file).and_then(|p| play(&game, &p));
                let (result, wrong) = r.map_or_else(|e| ("could not start".to_string(), e), |r| (r.result, r.failures));
                say!("{} {}: {result}", if wrong.is_empty() { "ok    " } else { "FAILED" }, file.0);
                wrong.iter().for_each(|w| say!("       {w}"));
                passed &= wrong.is_empty();
            }
            if files.plays.is_empty() {
                say!("there are no plays in {folder}/plays");
            }
            return Ok(passed);
        }
        [] => Play { seed: 1, ..Play::default() },
        [name] if named(name).is_some() => parse(named(name).unwrap_or(&files.plays[0]))?,
        [script] if script.is_empty() || script.contains(' ') => Play { input: script.to_string(), seed: 1, ..Play::default() },
        [name] => return Err(vec![unknown("play", name, files.plays.iter().map(|p| p.0.as_str()))]),
        _ => return Err(vec!["put the whole input in quotes: \"hold right 0-3s; tap jump 45\"".into()]),
    };
    for (name, value) in flags {
        let number = || value.parse::<u64>().map_err(|_| vec![format!("--{name} needs a whole number, not \"{value}\"")]);
        match name {
            "until" => one.until = Some(value),
            "expect" => one.expect.push(value),
            "level" => one.level = Some(value),
            "seed" => one.seed = number()?,
            _ => one.ticks = Some(number()?.try_into().unwrap_or(u32::MAX)),
        }
    }
    let mut r = play(&game, &one)?;
    if what.is_empty() {
        r.notes.push("no keys were given, so nothing was pressed; without options, this runs the saved plays".into());
    }
    show(&r);
    Ok(r.failures.is_empty())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.first().map(String::as_str) {
        Some("guide") => {
            say!("{}", include_str!("../GUIDE.md").trim_end());
            Ok(true)
        }
        Some("check") if args.len() == 2 => read(&args[1]).and_then(|f| check(&f.game, &f.rules, &f.plays)).map(|text| {
            say!("{text}");
            true
        }),
        Some("play") => run_plays(&args[1..]),
        None | Some("help" | "--help" | "-h") => {
            say!("{HELP}");
            Ok(true)
        }
        Some("check") => Err(vec!["write: smolengine check <folder>".into()]),
        Some(other) => Err(vec![unknown("command", other, ["guide", "check", "play"])]),
    };
    match done {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(mistakes) => {
            mistakes.iter().for_each(|m| eprintln!("{m}"));
            ExitCode::FAILURE
        }
    }
}
