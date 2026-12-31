//! The command line. Only this file reads the disk.

use smolengine::feel::feel;
use smolengine::find::{Search, find};
use smolengine::run::{Play, Report, check_game, play};
use smolengine::vary;
use smolengine::why::why;
use smolengine::world::{Game, unknown};
use std::{fs, io::Write, path::Path, process::ExitCode, rc::Rc};

mod mcp;

/// What a command says.
#[derive(Default)]
pub struct Out {
    text: String,
    /// For an agent: the film stays here instead of going into a file.
    keep: bool,
    picture: Option<Vec<u8>>,
}

impl Out {
    fn say(&mut self, line: impl std::fmt::Display) {
        self.text += &format!("{line}\n");
    }
}

/// An agent's tools often give up after a minute.
const SHORT_SEARCH: u64 = 50;

macro_rules! say {
    ($out:expr, $($text:tt)*) => { $out.say(format_args!($($text)*)) };
}

const HELP: &str = "smolengine: a tiny 3D game engine for agents

  smolengine guide                        how to write a game, on one page
  smolengine guide move                   jumps, enemies, lifts, and what the report says about them
  smolengine guide look                   camera, light, colors, models, text and film
  smolengine guide feel                   sounds, effects, and how to test them
  smolengine check <folder>               find mistakes without playing
  smolengine play <folder>                run every play in <folder>/plays
  smolengine play <folder> <name>         run one of them, and describe how it ends
  smolengine play <folder> \"hold right 3s; tap jump 45\"
      --until \"score == 3\"   stop when this is true, and fail if it never is (\"over\": won or lost);
                             more than one must become true in turn
      --while \"lives == 3\"  must stay true all the time
      --expect \"won\"         must be true at the end; can be given more than once
      --level cave  --seed 7  --ticks 600
      --film out.png         save six moments as one picture
      --at 30,45,60          film these ticks instead
      --labels               film with a box and a name around everything
      --feel                 how late each key is seen, and what happens without sound or effect
      --why score            which rule changed this, and when; also --why player.vy
      --vary player.jump=1.2,1.6
                             play with each value and compare; more than one tries all combinations

  smolengine find <folder> \"score == 1\" \"won\"
                                          find keys that make these true in turn, in up to 90 s
      --while \"lives == 3\"  must stay true all the time
      --save win             keep the keys as plays/win.json
      --from \"hold up 2s\"   press this first; also --level and --seed

  smolengine run <folder>                 play it in a window; --level cave starts there
      It reloads when you save. F1 shows names, F5 starts again.

  smolengine mcp                          the same for agents, as MCP tools: guide, check and play

It exits with 1 when something is wrong.";

/// The largest model or sound.
const MOST_BYTES: u64 = 20 << 20;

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
        // A Mac adds hidden files, like `._win.json`, to folders that it packs for other systems.
        let hidden = entry.file_name().to_string_lossy().starts_with('.');
        if let Some(name) = path.file_stem().filter(|_| !hidden && path.extension().is_some_and(|e| e == "json")) {
            plays.push((name.to_string_lossy().into_owned(), text(&path)?));
        }
    }
    plays.sort();
    Ok(Files { game: text(&folder.join("game.json"))?, rules: text(&folder.join("game.rhai"))?, plays })
}

/// Reads a file of the game in this folder.
fn asset(folder: &str, path: &str) -> Result<Vec<u8>, String> {
    let path = Path::new(folder).join(path);
    let size = fs::metadata(&path).map_err(|e| e.to_string())?.len();
    if size > MOST_BYTES {
        return Err(format!("it has {} MB, and the limit is {}", size >> 20, MOST_BYTES >> 20));
    }
    fs::read(&path).map_err(|e| e.to_string())
}

fn open(folder: &str, files: &Files) -> Result<Rc<Game>, Vec<String>> {
    Game::open(&files.game, &files.rules, &|path| asset(folder, path)).map(Rc::new)
}

/// The report in full, for one play.
fn show(r: &Report, out: &mut Out) {
    say!(out, "{}", r.result);
    r.failures.iter().for_each(|f| say!(out, "FAILED {f}"));
    r.notes.iter().for_each(|n| say!(out, "note: {n}"));
    r.story.iter().for_each(|s| say!(out, "{s}"));
    say!(out, "most script steps in one tick: {}, world hash {:016x}\n\n{}", r.script, r.hash, r.end.trim_end());
}

#[cfg(not(target_env = "musl"))]
use smolengine::film::{Film, film as filmed};

#[cfg(not(target_env = "musl"))]
fn run_window(folder: &str, level: Option<&str>) -> Result<bool, Vec<String>> {
    let load = {
        let folder = folder.to_string();
        move || read(&folder).map(|f| (f.game, f.rules))
    };
    let files = {
        let folder = folder.to_string();
        Rc::new(move |path: &str| asset(&folder, path))
    };
    smolengine::window::run(load, files, level).map(|()| true)
}

#[cfg(target_env = "musl")]
fn run_window(folder: &str, _: Option<&str>) -> Result<bool, Vec<String>> {
    Err(vec![format!("this build has no graphics; smolengine play {folder} tells in words what happens")])
}

/// Stands in for the real one where there is no graphics.
#[cfg(target_env = "musl")]
#[derive(Default)]
struct Film {
    at: Vec<u32>,
    labels: bool,
}

#[cfg(target_env = "musl")]
fn filmed(_: &Rc<Game>, _: &Play, _: &Report, _: &Film) -> Result<(Vec<u8>, Vec<u32>), String> {
    Err("this build has no graphics".into())
}

/// Words, and options with their values.
type Typed<'a> = (Vec<&'a str>, Vec<(&'a str, String)>);

/// Splits what was typed.
fn options<'a>(args: &'a [String], known: &[&str]) -> Result<Typed<'a>, Vec<String>> {
    let (mut words, mut flags) = (Vec::new(), Vec::new());
    let mut args = args.iter();
    while let Some(a) = args.next() {
        match a.strip_prefix("--") {
            None => words.push(a.as_str()),
            Some(name) if !known.contains(&name) => return Err(vec![unknown("option", name, known.iter().copied())]),
            Some(name @ ("labels" | "feel")) => flags.push((name, String::new())),
            Some(name) => {
                let value = args.next().filter(|v| !v.starts_with("--"));
                flags.push((name, value.ok_or_else(|| vec![format!("--{name} needs a value")])?.clone()));
            }
        }
    }
    Ok((words, flags))
}

fn whole(name: &str, value: &str) -> Result<u64, Vec<String>> {
    value.parse().map_err(|_| vec![format!("--{name} needs a whole number, not \"{value}\"")])
}

fn run_find(args: &[String], out: &mut Out) -> Result<bool, Vec<String>> {
    let (words, flags) = options(args, &["while", "from", "save", "level", "seed"])?;
    let [folder, goals @ ..] = &words[..] else { return Err(vec!["which folder? smolengine find <folder> \"won\"".into()]) };
    let files = read(folder)?;
    let game = open(folder, &files)?;
    let mut search = Search { goals: goals.iter().map(|g| g.to_string()).collect(), seed: 1, ..Search::default() };
    search.seconds = out.keep.then_some(SHORT_SEARCH);
    let mut save = None;
    for (name, value) in flags {
        match name {
            "while" => search.stay = Some(value),
            "from" => search.from = value,
            "level" => search.level = Some(value),
            "seed" => search.seed = whole(name, &value)?,
            _ if value.is_empty() || value.contains(['/', '\\', '.']) => {
                return Err(vec!["--save needs a name, like win; it goes to <folder>/plays/win.json".into()]);
            }
            _ => save = Some(value),
        }
    }
    let found = find(&game, &search)?;
    say!(out, "found: {}", found.result);
    if goals.len() > 1 {
        goals.iter().zip(&found.at).for_each(|(goal, at)| say!(out, "`{goal}` at tick {at}"));
    }
    say!(out, "keys: {}", found.play.input);
    if let Some(name) = save {
        let (plays, old) = (Path::new(folder).join("plays"), files.plays.iter().any(|p| p.0 == name));
        let path = plays.join(format!("{name}.json"));
        fs::create_dir_all(&plays)
            .and_then(|()| fs::write(&path, found.play.json()))
            .map_err(|e| vec![format!("cannot write {}: {e}", path.display())])?;
        say!(out, "{} {}", if old { "replaced" } else { "saved as" }, path.display());
    }
    Ok(true)
}

fn run_plays(args: &[String], out: &mut Out) -> Result<bool, Vec<String>> {
    let (words, flags) =
        options(args, &["until", "while", "expect", "level", "seed", "ticks", "film", "at", "labels", "feel", "why", "vary"])?;
    let (mut film, mut to, mut felt) = (Film::default(), None, false);
    let (mut asked, mut changes) = (Vec::new(), Vec::new());
    let [folder, what @ ..] = &words[..] else { return Err(vec!["which folder? smolengine play <folder>".into()]) };
    let files = read(folder)?;
    let game = open(folder, &files)?;
    let named = |name: &str| files.plays.iter().find(|p| p.0 == name);
    let parse = |(name, text): &(String, String)| Play::parse(&format!("plays/{name}.json"), text);
    let mut one = match what {
        [] if flags.is_empty() => {
            let mut passed = !files.plays.is_empty();
            for file in &files.plays {
                let r = parse(file).and_then(|p| play(&game, &p));
                let (result, wrong) = r.map_or_else(|e| ("could not start".to_string(), e), |r| (r.result, r.failures));
                say!(out, "{} {}: {result}", if wrong.is_empty() { "ok    " } else { "FAILED" }, file.0);
                wrong.iter().for_each(|w| say!(out, "       {w}"));
                passed &= wrong.is_empty();
            }
            if files.plays.is_empty() {
                say!(out, "there are no plays in {folder}/plays");
            }
            return Ok(passed);
        }
        [] => Play { seed: 1, ..Play::default() },
        [name] if named(name).is_some() => parse(named(name).unwrap_or(&files.plays[0]))?,
        [script] if script.is_empty() || script.contains(' ') => Play { input: script.to_string(), seed: 1, ..Play::default() },
        [name] => return Err(vec![unknown("play", name, files.plays.iter().map(|p| p.0.as_str()))]),
        _ => return Err(vec!["put the whole input in quotes: \"hold right 3s; tap jump 45\"".into()]),
    };
    for (name, value) in flags {
        match name {
            "labels" => film.labels = true,
            "feel" => felt = true,
            "why" => asked.push(value),
            "vary" => changes.push(vary::parse(&value).map_err(|e| vec![format!("--vary {e}")])?),
            "until" => one.until.push(value),
            "while" => one.stay = Some(value),
            "expect" => one.expect.push(value),
            "level" => one.level = Some(value),
            "seed" => one.seed = whole(name, &value)?,
            "film" => to = Some(value),
            "at" => {
                let ticks: Result<Vec<u32>, _> = value.split(',').map(|t| t.trim().parse()).collect();
                film.at = ticks
                    .ok()
                    .filter(|t| t.len() <= 12)
                    .ok_or_else(|| vec!["--at needs up to 12 ticks, like 30,45,60".into()])?;
            }
            _ => one.ticks = Some(whole(name, &value)?.try_into().unwrap_or(u32::MAX)),
        }
    }
    if !changes.is_empty() {
        if felt || to.is_some() || !asked.is_empty() {
            return Err(vec!["--vary only compares: ask for a film, --why or --feel with the values you choose".into()]);
        }
        let table = vary::vary(&files.game, &files.rules, &|path| asset(folder, path), &one, &changes)?;
        say!(out, "{table}");
        return Ok(true);
    }
    let mut r = play(&game, &one)?;
    if what.is_empty() {
        r.notes.push("no keys were given, so nothing was pressed; without options, this runs the saved plays".into());
    }
    if felt {
        r.story.extend(feel(&game, &one, r.ticks)?);
    }
    for text in &asked {
        r.story.extend(why(&game, &one, r.ticks, text)?);
    }
    match &to {
        Some(to) => match filmed(&game, &one, &r, &film) {
            Ok((png, ticks)) if out.keep => {
                r.notes.push(format!("filmed ticks {ticks:?}"));
                out.picture = Some(png);
            }
            Ok((png, ticks)) => match fs::write(to, png) {
                Ok(()) => r.notes.push(format!("filmed ticks {ticks:?} in {to}")),
                Err(e) => r.failures.push(format!("cannot write {to}: {e}")),
            },
            Err(e) => r.notes.push(format!("no film: {e}; the world is described below instead")),
        },
        None if film.labels || !film.at.is_empty() => return Err(vec!["--at and --labels need --film out.png".into()]),
        None => {}
    }
    show(&r, out);
    Ok(r.failures.is_empty())
}

/// Runs what was typed. The answer is whether all is well.
fn command(args: &[String], out: &mut Out) -> Result<bool, Vec<String>> {
    match args.first().map(String::as_str) {
        Some("guide") => {
            let page = match args.get(1).map(String::as_str) {
                None => include_str!("../GUIDE.md"),
                Some("look") => include_str!("../guide/look.md"),
                Some("move") => include_str!("../guide/move.md"),
                Some("feel") => include_str!("../guide/feel.md"),
                Some(topic) => return Err(vec![unknown("topic", topic, ["feel", "look", "move"])]),
            };
            out.say(page.trim_end());
            Ok(true)
        }
        Some("check") if args.len() == 2 => {
            let files = read(&args[1])?;
            out.say(check_game(&open(&args[1], &files)?, &files.plays)?);
            Ok(true)
        }
        Some("play") => run_plays(&args[1..], out),
        Some("find") => run_find(&args[1..], out),
        Some("run") => match &args[1..] {
            [folder] => run_window(folder, None),
            [folder, flag, level] if flag == "--level" => run_window(folder, Some(level)),
            _ => Err(vec!["write: smolengine run <folder>, or smolengine run <folder> --level cave".into()]),
        },
        Some("mcp") => {
            mcp::serve(&command);
            Ok(true)
        }
        None | Some("help" | "--help" | "-h") => {
            out.say(HELP);
            Ok(true)
        }
        Some("check") => Err(vec!["write: smolengine check <folder>".into()]),
        Some(other) => Err(vec![unknown("command", other, ["guide", "check", "play", "find", "run", "mcp"])]),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut out = Out::default();
    let done = command(&args, &mut out);
    // Unlike `print!`, this does not panic when the reader has stopped reading, as in `smolengine guide | head`.
    let _ = std::io::stdout().write_all(out.text.as_bytes());
    match done {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(mistakes) => {
            mistakes.iter().for_each(|m| eprintln!("{m}"));
            ExitCode::FAILURE
        }
    }
}
