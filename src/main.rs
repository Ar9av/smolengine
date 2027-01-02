//! The command line. Only this file reads the disk.

use smolengine::describe::describe;
use smolengine::feel::feel;
use smolengine::find::{Search, find};
use smolengine::net;
use smolengine::run::{Play, Report, check_game, play};
use smolengine::vary;
use smolengine::why::{cost, why};
use smolengine::world::{Game, plain, unknown};
#[cfg(not(target_env = "musl"))]
use smolengine::{
    live::Live,
    window::{self, Load},
};
use smolengine::{pack, packed};
#[cfg(not(target_env = "musl"))]
use std::collections::BTreeSet;
use std::io::{Read, Write};
#[cfg(not(target_env = "musl"))]
use std::path::PathBuf;
use std::{cell::RefCell, fs, path::Path, process::ExitCode, rc::Rc};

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
        self.text += &plain(&format!("{line}\n"));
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
  smolengine guide world                  hills, forests, and a camera that follows
  smolengine guide physics                cars, joints, water, blasts, cloth, jelly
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
      --size 400x800         film them as large as this, here on an upright phone
      --labels               film with a box and a name around everything
      --feel                 how late each key is seen, and what happens without sound or effect
      --why score            which rule changed this, and when; also --why player.vy
      --stop \"player.hp < 1\"
                             show the line that first makes this true, its values, who called it, and the last
                             changes; also a line (42, or \"42 if speed > 3\"), a rule (bat_touch), \"tick 90\", mistake
      --go \"back line 3, tick\"
                             then go on or back from there, and show that: line, rule, tick, next
      --cost                 how many script steps each rule takes, and how many things there are
      --vary player.jump=1.2,1.6
                             play with each value and compare; more than one tries all combinations

  smolengine look <file.glb> out.png      every movement in a model as one picture, each with its name
  smolengine look <file.glb> <clips.glb> out.png   the movements of another file on it

  smolengine find <folder> \"score == 1\" \"won\"
                                          find keys that make these true in turn, in up to 90 s
      --while \"lives == 3\"  must stay true all the time
      --save win             keep the keys as plays/win.json
      --seconds 300          search for longer than 90 s
      --from \"hold up 2s\"   press this first; also --level and --seed

  smolengine run <folder>                 play it in a window; --level cave starts there, --fresh forgets what was saved,
                                          --stop \"player.hp < 1\" stands still there, as with play
      It reloads when you save. F1 shows names, F2 changes the level with the mouse, F3 shows where the time
      goes, F4 goes on tick by tick and shows values, F7 goes back, F8 shows the next line of a rule and F9 the one
      before; F6 plays on, F5 starts again, P pauses, M turns the sound off.

  smolengine run <folder> --host          wait for a second player: a browser, a phone, or the next line
  smolengine join <address>               be the second player there; the game comes from the other computer
  smolengine join <address> \"hold right 2s\"
                                          the same without a window

  smolengine export <folder> <where>      a program to give to people, for the system this runs on
  smolengine export <folder> <where> --web
                                          a folder for any web host, which plays the game in a browser
  smolengine share <folder>               a link that holds the whole game and opens at smolengine.com
      --at https://example.com/play/      or at such a folder of your own, of any game

  smolengine mcp                          the same for agents, as MCP tools: guide, check and play

It exits with 1 when something is wrong.";

/// The largest model or sound.
const MOST_BYTES: u64 = 100 << 20;

struct Files {
    game: String,
    rules: String,
    plays: Vec<(String, String)>,
}

fn read(folder: &str) -> Result<Files, Vec<String>> {
    let folder = Path::new(folder);
    let text = |path: &Path| {
        let text = path
            .strip_prefix(folder)
            .map_err(|e| e.to_string())
            .and_then(|p| asset(folder, p))
            .and_then(|b| String::from_utf8(b).map_err(|_| "it is not text".into()));
        text.map_err(|e| vec![format!("cannot read {}: {e}", path.display())])
    };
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

/// Reads a file, but not without end: a link in a game from somebody else can lead to a device or a pipe.
fn bytes(path: &Path) -> Result<Vec<u8>, String> {
    if !fs::metadata(path).map_err(|e| e.to_string())?.is_file() {
        return Err("it is not a file".into());
    }
    let mut out = Vec::new();
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    file.take(MOST_BYTES + 1).read_to_end(&mut out).map_err(|e| e.to_string())?;
    if out.len() as u64 > MOST_BYTES { Err(format!("the limit is {} MB", MOST_BYTES >> 20)) } else { Ok(out) }
}

/// Reads a file of the game in this folder, and nothing outside it.
fn asset(folder: impl AsRef<Path>, path: impl AsRef<Path>) -> Result<Vec<u8>, String> {
    let real = |p: &Path| fs::canonicalize(p).map_err(|e| e.to_string());
    let (folder, path) = (real(folder.as_ref())?, real(&folder.as_ref().join(path))?);
    if path.starts_with(folder) { bytes(&path) } else { Err("it is a link to a file outside the game's folder".into()) }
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
use smolengine::film::{Film, film as filmed, movements};

#[cfg(not(target_env = "musl"))]
/// Where a game keeps what the player has reached.
fn shelf(game: &str) -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let all = if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Application Support")
    } else if cfg!(windows) {
        var("APPDATA")?
    } else {
        var("XDG_DATA_HOME").or_else(|| Some(var("HOME")?.join(".local/share")))?
    };
    let json: serde_json::Value = serde_json::from_str(game).ok()?;
    let name = json["name"].as_str()?;
    // Names can be anything, and two that look alike here are still two games.
    let plain: String = name.chars().take(40).map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    Some(all.join("smolengine").join(format!("{plain}-{:08x}.json", smolengine::sim::hash(name.as_bytes()) as u32)))
}

/// Where a file of the game is, or will be, if that is inside its folder. A folder for it is made, like `levels`.
#[cfg(not(target_env = "musl"))]
fn within(folder: &str, name: &str) -> Result<PathBuf, String> {
    let real = |p: &Path| fs::canonicalize(p).map_err(|e| e.to_string());
    let (folder, path) = (real(Path::new(folder))?, Path::new(folder).join(name));
    let outside = || "it is a link to a place outside the game's folder".to_string();
    let parent = path.parent().ok_or_else(outside)?;
    if !parent.exists() {
        let above = real(parent.parent().ok_or_else(outside)?)?;
        above.starts_with(&folder).then_some(()).ok_or_else(outside)?;
        fs::create_dir(parent).map_err(|e| e.to_string())?;
    }
    let parent = real(parent)?;
    if parent.starts_with(&folder) { Ok(parent.join(path.file_name().ok_or_else(outside)?)) } else { Err(outside()) }
}

/// Writes beside the file first, so that it is never half a file.
#[cfg(not(target_env = "musl"))]
fn put_away(file: &Path, saved: &str) -> std::io::Result<()> {
    fs::create_dir_all(file.parent().unwrap_or(file))?;
    let mode = fs::metadata(file).map(|m| m.permissions()).ok();
    if mode.as_ref().is_some_and(|m| m.readonly()) {
        return Err(std::io::Error::other("it may only be read"));
    }
    let new = file.with_extension(format!("{}.new", std::process::id()));
    // Never into a file, or through a link, that is there already: the folder may come from somebody else.
    let mut beside = fs::File::create_new(&new)?;
    let done = beside.write_all(saved.as_bytes()).and_then(|()| mode.map_or(Ok(()), |m| beside.set_permissions(m)));
    done.and_then(|()| fs::rename(&new, file)).inspect_err(|_| drop(fs::remove_file(&new)))
}

#[cfg(not(target_env = "musl"))]
fn run_window(folder: &str, level: Option<&str>, host: bool, fresh: bool, stop: Option<&str>) -> Result<bool, Vec<String>> {
    // The models and sounds that were asked for, to notice when one of them changes.
    let used = Rc::new(RefCell::new(BTreeSet::new()));
    let load = {
        let (folder, used) = (folder.to_string(), used.clone());
        move || {
            let changed = |path: &String| fs::metadata(Path::new(&folder).join(path)).and_then(|m| m.modified()).ok();
            let f = read(&folder)?;
            Ok((f.game, f.rules, format!("{:?}", used.borrow().iter().map(changed).collect::<Vec<_>>())))
        }
    };
    let files = {
        let folder = folder.to_string();
        Rc::new(move |path: &str| {
            used.borrow_mut().insert(path.to_string());
            asset(&folder, path)
        })
    };
    let first = read(folder)?;
    // Both computers would have to change the game in the same tick, so it stays as it is.
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |t| t.as_secs() % 100_000);
    println!("seed {seed}, and one more after each F5");
    let shelf = shelf(&first.game);
    if let Some(file) = shelf.as_ref().filter(|f| fresh && f.exists()) {
        fs::remove_file(file).map_err(|e| vec![format!("cannot forget {}: {e}", file.display())])?;
    }
    let saved = shelf.as_ref().and_then(|f| fs::read_to_string(f).ok()).unwrap_or_default();
    let mut live = if host {
        {
            let pages = player().unwrap_or_else(|e| {
                println!("no browser can join: {}", e.join("\n"));
                Vec::new()
            });
            // Whoever reads this may stop, and the game goes on.
            let say = |s: String| drop(writeln!(std::io::stdout(), "{s}"));
            net::host(&first.game, &first.rules, level, seed, &saved, files, pages, say)?
        }
    } else {
        Live::open(&first.game, &first.rules, level, files)?
    };
    if !host {
        live.new_game(seed);
        live.load(&saved);
        // Whoever only plays a finished game has no use for this, and it costs memory.
        if packed().is_none() {
            live.remember(stop.map(str::to_string)).map_err(|e| vec![format!("--stop: {e}")])?;
        }
    } else if stop.is_some() {
        return Err(vec!["--stop works without --host: the other computer would play on".into()]);
    }
    // Apart from what was reached, because that goes to the other computer too.
    let keys = |file: &Path| file.with_extension("keys");
    live.load_keys(&shelf.as_ref().and_then(|f| fs::read_to_string(keys(f)).ok()).unwrap_or_default());
    let load: Load = Box::new(load);
    let keep = shelf.map(|file| -> window::Keep {
        Box::new(move |saved, own_keys| {
            let file = if own_keys { keys(&file) } else { file.clone() };
            if let Err(e) = put_away(&file, saved) {
                eprintln!("cannot keep {} in {}: {e}", if own_keys { "the keys" } else { "what was reached" }, file.display());
            }
        })
    });
    // Through a link to where the file really is, so that the link stays.
    let file = Path::new(folder).join("game.json").canonicalize();
    let inside = folder.to_string();
    let write = file.ok().map(|file| -> window::Write {
        Box::new(move |name, text| {
            let to = if name == "game.json" { Ok(file.clone()) } else { within(&inside, name) };
            to.and_then(|to| put_away(&to, text).map_err(|e| e.to_string()))
        })
    });
    window::run(live, (!host).then_some(load), keep, write.filter(|_| !host && !Path::new(folder).ends_with(PACKED)))
        .map(|()| true)
}

#[cfg(target_env = "musl")]
fn run_window(folder: &str, _: Option<&str>, _: bool, _: bool, _: Option<&str>) -> Result<bool, Vec<String>> {
    Err(vec![format!("this build has no graphics; smolengine play {folder} tells in words what happens")])
}

#[cfg(not(target_env = "musl"))]
fn join_window(address: &str) -> Result<bool, Vec<String>> {
    window::run(net::join(address)?, None, None, None).map(|()| true)
}

#[cfg(target_env = "musl")]
fn join_window(address: &str) -> Result<bool, Vec<String>> {
    Err(vec![format!("this build has no graphics; write the keys too: smolengine join {address} \"hold right 2s\"")])
}

/// The folder of the game in an export. No program can have this name, because a point is left out of those.
#[cfg(not(target_env = "musl"))]
const PACKED: &str = "game.data";

/// The game of an exported program lies beside it, and in an app of a Mac in its own folder.
#[cfg(not(target_env = "musl"))]
fn packed() -> Option<String> {
    let me = std::env::current_exe().ok()?;
    let folder = me.parent()?;
    let games = [folder.join(PACKED), folder.join("../Resources").join(PACKED)];
    games.iter().find(|g| g.join("game.json").is_file()).map(|g| g.to_string_lossy().into_owned())
}

/// The game, and the files that it uses, after every play went as it should.
fn finished(folder: &str, out: &mut Out) -> Result<(Rc<Game>, pack::Files), Vec<String>> {
    let files = read(folder)?;
    let used = RefCell::new(pack::Files::new());
    let load = |path: &str| {
        let file = asset(folder, path)?;
        used.borrow_mut().insert(path.to_string(), file.clone());
        Ok(file)
    };
    let game = Rc::new(Game::open(&files.game, &files.rules, &load)?);
    say!(out, "{}", check_game(&game, &files.plays)?);
    let mut used = used.into_inner();
    used.extend([("game.json".into(), files.game.into_bytes()), ("game.rhai".into(), files.rules.into_bytes())]);
    Ok((game, used))
}

/// The files of the player for the browser: beside this program, or where web/build.sh puts them.
fn player() -> Result<Vec<(&'static str, Vec<u8>)>, Vec<String>> {
    const NAMES: [&str; 4] = ["index.html", "player.js", "shaders.bin", "engine.bin"];
    #[allow(long_running_const_eval)]
    const STAMP: u32 = smolengine::link::stamp(&[
        include_bytes!("../web/index.html"),
        include_bytes!("../web/player.js"),
        include_bytes!("../web/shaders.json"),
    ]);
    let beside = std::env::current_exe().ok().and_then(|me| Some(me.parent()?.join("player")));
    let built = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/web/player");
    let read = |folder: &Path| NAMES.iter().map(|n| Ok((*n, bytes(&folder.join(n))?))).collect::<Result<Vec<_>, String>>();
    let build = concat!("sh ", env!("CARGO_MANIFEST_DIR"), "/web/build.sh");
    let found = beside.iter().chain([&built]).find_map(|folder| read(folder).ok());
    let found = found.ok_or_else(|| vec![format!("the player for the browser is not built yet; run once: {build}")])?;
    // How well they are packed differs between computers, so the shaders count as they were: between 10 bytes and 8 of gzip.
    let packed = &found[2].1;
    let shaders = packed.get(10..packed.len().saturating_sub(8)).unwrap_or_default();
    let shaders = miniz_oxide::inflate::decompress_to_vec_with_limit(shaders, 16 << 20).unwrap_or_default();
    // An old one would play alone and say nothing.
    if smolengine::link::stamp(&[&found[0].1, &found[1].1, &shaders]) != STAMP {
        return Err(vec![format!(
            "the player for the browser is not of this version; run: {build}, and build smolengine again too"
        )]);
    }
    Ok(found)
}

/// Longer ones are cut by too many of the programs that a link goes through.
const LONGEST_LINK: usize = 32_000;

/// Pictures and models as people get them who wait for them.
fn lighten(game: &Game, files: &mut pack::Files) {
    let moves =
        game.kinds.iter().filter_map(|k| k.figure.as_ref()).flat_map(|f| &f.moves).map(|m| m.clip.name.as_str()).collect();
    // A picture of the HUD keeps its shape, and one of heights its heights.
    let flat = |path: &str| game.exact.iter().any(|p| p == path) || game.icons.iter().any(|i| i.path == path);
    for (_, file) in files.iter_mut().filter(|f| !flat(f.0)) {
        let size = |b: &[u8]| miniz_oxide::deflate::compress_to_vec(b, 6).len();
        let small = smolengine::texture::smaller(file).or_else(|| smolengine::squeeze::lighter(file, &moves));
        if let Some(small) = small.filter(|small| size(small) < size(file)) {
            *file = small;
        }
    }
}

/// What the player gets is played here once more, exactly as it travels.
fn replay(folder: &str, files: &pack::Files) -> Result<(), Vec<String>> {
    let text = |name: &str| String::from_utf8_lossy(&files[name]).into_owned();
    let load = |path: &str| files.get(path).cloned().ok_or_else(|| "it is missing".to_string());
    let game = Rc::new(Game::open(&text("game.json"), &text("game.rhai"), &load)?);
    check_game(&game, &read(folder)?.plays).map(|_| ())
}

/// A page with the player, for links to games that say nothing else.
const PLAYER: &str = "https://smolengine.com/play/";

/// Says a link that holds the whole game.
fn share(folder: &str, at: &str, out: &mut Out) -> Result<(), Vec<String>> {
    if !at.starts_with("http://") && !at.starts_with("https://") {
        return Err(vec![format!(
            "--at needs the address of a page with the player, like https://example.com/play/, not \"{at}\""
        )]);
    }
    let (game, mut files) = finished(folder, out)?;
    game.in_browser().map_err(|e| vec![e])?;
    for (name, file) in files.iter_mut().filter(|f| f.0.ends_with(".json") || f.0 == "game.rhai") {
        *file = pack::shorter(&String::from_utf8_lossy(file), name != "game.rhai").into_bytes();
    }
    lighten(&game, &mut files);
    replay(folder, &files)?;
    let whole = pack::pack(&files).len();
    if whole > pack::LARGEST {
        let why = format!("as a link this game would unpack to {whole} bytes, and {} are the limit", pack::LARGEST);
        return Err(vec![format!("{why}: use `smolengine export {folder} <where> --web`")]);
    }
    let link = format!("{}#{}", at.trim_end_matches('#'), pack::link(&files));
    if link.len() > LONGEST_LINK {
        let why = format!("as a link this game has {} characters, and {LONGEST_LINK} are the limit", link.len());
        return Err(vec![format!("{why}: use `smolengine export {folder} <where> --web`, or fewer models and sounds")]);
    }
    say!(
        out,
        "{link}\n{} characters{}",
        link.len(),
        match link.len() {
            0..=2000 => "",
            2001..=4096 => ": more than Discord takes in one message without Nitro (2000)",
            _ => ": more than one message holds on Discord (2000, or 4000 with Nitro) and Telegram (4096)",
        }
    );
    Ok(())
}

/// Writes a folder with a web page that plays the game.
fn export_web(folder: &str, to: &str, out: &mut Out) -> Result<(), Vec<String>> {
    let (game, mut files) = finished(folder, out)?;
    game.in_browser().map_err(|e| vec![e])?;
    let mut all = player()?;
    let size = |files: &pack::Files| miniz_oxide::deflate::compress_to_vec(&pack::pack(files), 6).len() >> 10;
    let before = size(&files);
    lighten(&game, &mut files);
    replay(folder, &files)?;
    let after = size(&files);
    if after < before {
        say!(
            out,
            "made smaller for the web, with pictures up to 512 x 512, packed models and only the movements it uses: the game has {after} KB instead of {before}"
        );
    }
    all.push(("game.bin", miniz_oxide::deflate::compress_to_vec_zlib(&pack::pack(&files), 9)));
    let to = Path::new(to);
    // It is not for us to replace what is there.
    if let Some((name, _)) = all.iter().find(|(name, _)| to.join(name).exists()) {
        return Err(vec![format!("{} is already there: remove it, or choose another folder", to.join(name).display())]);
    }
    let write = || fs::create_dir_all(to).and_then(|()| all.iter().try_for_each(|(name, file)| fs::write(to.join(name), file)));
    write().map_err(|e| vec![format!("cannot write {}: {e}", to.display())])?;
    let size: usize = all.iter().map(|(_, file)| file.len()).sum();
    say!(
        out,
        "exported to {}: {} KB. Any web host can serve this folder; a click on index.html is not enough",
        to.display(),
        size >> 10
    );
    Ok(())
}

/// Puts this program and the files that the game uses into one folder, which starts with a click.
#[cfg(not(target_env = "musl"))]
fn export(folder: &str, to: &str, out: &mut Out) -> Result<(), Vec<String>> {
    let (game, files) = finished(folder, out)?;
    let name: String = game.name.chars().filter(|c| c.is_alphanumeric() || " -_".contains(*c)).collect();
    let name = if name.trim().is_empty() { "Game" } else { name.trim() };
    let mac = cfg!(target_os = "macos");
    let place = Path::new(to).join(if mac { format!("{name}.app") } else { name.to_string() });
    let (program, inside) = if mac {
        (place.join("Contents/MacOS").join(name), place.join("Contents/Resources").join(PACKED))
    } else {
        (place.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)), place.join(PACKED))
    };
    // Something of an older export could stay behind, and it is not for us to remove what is there.
    if place.exists() {
        return Err(vec![format!("{} is already there: remove it, or choose another folder", place.display())]);
    }
    let write = || -> std::io::Result<()> {
        for (path, file) in &files {
            let copy = inside.join(path);
            fs::create_dir_all(copy.parent().unwrap_or(&inside))?;
            fs::write(copy, file)?;
        }
        fs::create_dir_all(program.parent().unwrap_or(&place))?;
        fs::copy(std::env::current_exe()?, &program)?;
        if mac {
            // Rust's own strip step fails on some Mac toolchains. Without this the program works, but is twice as large.
            let _ = std::process::Command::new("/usr/bin/strip").arg(&program).output();
            let id: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
            // Names in other letters would all look the same.
            let id = format!("{id}{:x}", smolengine::sim::hash(name.as_bytes()) as u32);
            let list = include_str!("Info.plist").replace("@id@", &id).replace("@name@", name);
            fs::write(place.join("Contents/Info.plist"), list)?;
        }
        Ok(())
    };
    write().map_err(|e| vec![format!("cannot write {}: {e}", place.display())])?;
    say!(out, "exported to {}", place.display());
    if mac {
        // The program was signed alone, and now belongs to an app. Without this, other Macs would call it damaged.
        let signed = std::process::Command::new("/usr/bin/codesign").args(["--force", "--sign", "-"]).arg(&place).output();
        if !signed.is_ok_and(|s| s.status.success()) {
            say!(out, "note: codesign failed, so other Macs may call this app damaged");
        }
        say!(out, "to give it to others, sign it with your Apple certificate, or their Mac will warn about it");
    }
    Ok(())
}

#[cfg(target_env = "musl")]
fn export(_: &str, _: &str, _: &mut Out) -> Result<(), Vec<String>> {
    Err(vec!["this build has no graphics, so it cannot make a program for people".into()])
}

/// Stands in for the real one where there is no graphics.
#[cfg(target_env = "musl")]
#[derive(Default)]
struct Film {
    at: Vec<u32>,
    labels: bool,
    size: Option<[usize; 2]>,
}

#[cfg(target_env = "musl")]
fn filmed(_: &Rc<Game>, _: &Play, _: &Report, _: &Film) -> Result<(Vec<u8>, Vec<u32>), String> {
    Err("this build has no graphics".into())
}

#[cfg(target_env = "musl")]
fn movements(_: &[u8], _: Option<&[u8]>) -> Result<(Vec<u8>, String), Vec<String>> {
    Err(vec!["this build has no graphics".into()])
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
            Some(name @ ("labels" | "feel" | "cost" | "host" | "fresh")) => flags.push((name, String::new())),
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
    let (words, flags) = options(args, &["while", "from", "save", "level", "seed", "seconds"])?;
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
            "seconds" => search.seconds = Some(whole(name, &value)?),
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
        fs::create_dir_all(&plays).map_err(|e| vec![format!("cannot make {}: {e}", plays.display())])?;
        let real = |p: &Path| fs::canonicalize(p).ok();
        if path.is_symlink() || !real(&plays).zip(real(Path::new(folder))).is_some_and(|(p, f)| p.starts_with(f)) {
            return Err(vec![format!("{} is a link, so nothing is written there", path.display())]);
        }
        fs::write(&path, found.play.json()).map_err(|e| vec![format!("cannot write {}: {e}", path.display())])?;
        say!(out, "{} {}", if old { "replaced" } else { "saved as" }, path.display());
    }
    Ok(true)
}

fn run_plays(args: &[String], out: &mut Out) -> Result<bool, Vec<String>> {
    let (words, flags) = options(
        args,
        &[
            "until", "while", "expect", "level", "seed", "ticks", "film", "at", "size", "labels", "feel", "cost", "why", "stop",
            "go", "vary",
        ],
    )?;
    let (mut film, mut to, mut felt, mut costs) = (Film::default(), None, false, false);
    let (mut asked, mut changes, mut stop, mut go) = (Vec::new(), Vec::new(), None, None);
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
            "cost" => costs = true,
            "why" => asked.push(value),
            "stop" => stop = Some(value),
            "go" => go = Some(value),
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
            "size" => {
                let sides = value.split_once('x').and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]));
                let fits = sides.filter(|s| s.iter().all(|n| (100..=1920).contains(n)));
                film.size = Some(fits.ok_or_else(|| vec!["--size needs two sides from 100 to 1920, like 400x800".into()])?);
            }
            _ => one.ticks = Some(whole(name, &value)?.try_into().unwrap_or(u32::MAX)),
        }
    }
    if !changes.is_empty() {
        if felt || costs || to.is_some() || !asked.is_empty() || stop.is_some() {
            return Err(vec![
                "--vary only compares: ask for a film, --why, --stop, --cost or --feel with the values you choose".into(),
            ]);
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
        match feel(&game, &one, r.ticks) {
            Ok(said) => r.story.extend(said),
            Err(e) => r.notes.push(format!("--feel stopped at the same mistake: {}", e.join(", "))),
        }
    }
    for text in &asked {
        r.story.extend(why(&game, &one, r.ticks, text)?);
    }
    match &stop {
        Some(text) => r.story.extend(smolengine::stop::stop(&game, &one, r.ticks, text, &go.unwrap_or_default())?),
        None if go.is_some() => return Err(vec!["--go needs --stop, which says where it begins".into()]),
        None => {}
    }
    if costs {
        r.story.extend(cost(&game, &one, r.ticks)?);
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
        None if film.labels || film.size.is_some() || !film.at.is_empty() => {
            return Err(vec!["--at, --size and --labels need --film out.png".into()]);
        }
        None => {}
    }
    show(&r, out);
    Ok(r.failures.is_empty())
}

/// Runs what was typed. The answer is whether all is well.
fn command(args: &[String], out: &mut Out) -> Result<bool, Vec<String>> {
    match args.first().map(String::as_str) {
        Some("guide") => {
            let page: &[u8] = match args.get(1).map(String::as_str) {
                None => packed!("GUIDE.md"),
                Some("look") => packed!("look.md"),
                Some("move") => packed!("move.md"),
                Some("feel") => packed!("feel.md"),
                Some("world") => packed!("world.md"),
                Some("physics") => packed!("physics.md"),
                Some(topic) => return Err(vec![unknown("topic", topic, ["feel", "look", "move", "physics", "world"])]),
            };
            out.say(pack::text(page).trim_end());
            Ok(true)
        }
        Some("check") if args.len() == 2 => {
            let files = read(&args[1])?;
            out.say(check_game(&open(&args[1], &files)?, &files.plays)?);
            Ok(true)
        }
        Some("play") => run_plays(&args[1..], out),
        Some("look") => {
            let (model, to, clips) = match &args[1..] {
                [model, to] => (model, to, None),
                [model, clips, to] => (model, to, Some(clips)),
                _ => return Err(vec!["write: smolengine look <file.glb> [<file with clips.glb>] out.png".into()]),
            };
            let read = |path: &String| bytes(Path::new(path)).map_err(|e| vec![format!("{path}: {e}")]);
            let clips = clips.map(read).transpose()?;
            let (png, said) = movements(&read(model)?, clips.as_deref())
                .map_err(|all| all.into_iter().map(|e| format!("{model}: {e}")).collect::<Vec<_>>())?;
            fs::write(to, png).map_err(|e| vec![format!("cannot write {to}: {e}")])?;
            say!(out, "{said}{to} shows them, each from its beginning to its end");
            Ok(true)
        }
        Some("find") => run_find(&args[1..], out),
        Some("run") => {
            let (words, flags) = options(&args[1..], &["host", "fresh", "level", "stop"])?;
            let value = |name: &str| flags.iter().rev().find(|f| f.0 == name).map(|f| f.1.as_str());
            let [folder] = words[..] else { return Err(vec!["which folder? smolengine run <folder>".into()]) };
            run_window(folder, value("level"), value("host").is_some(), value("fresh").is_some(), value("stop"))
        }
        Some("join") => match &args[1..] {
            [address] => join_window(address),
            [address, keys] => {
                let mut live = net::join(address)?;
                net::play_along(&mut live, keys)?;
                let w = live.sim.world();
                say!(out, "{}\nworld hash {:016x}", describe(&live.game, &w).trim_end(), w.hash());
                Ok(true)
            }
            _ => Err(vec!["write: smolengine join <address>, or smolengine join <address> \"hold right 2s\"".into()]),
        },
        Some("share") => match &args[1..] {
            [folder] => share(folder, PLAYER, out).map(|()| true),
            [folder, flag, at] if flag == "--at" => share(folder, at, out).map(|()| true),
            _ => Err(vec![
                "write: smolengine share <folder>, or with --at <address of a page from `smolengine export <folder> <where> --web`>"
                    .into(),
            ]),
        },
        Some("export") => match &args[1..] {
            [folder, to, web] if web == "--web" => export_web(folder, to, out).map(|()| true),
            [folder, to] if to != "--web" => export(folder, to, out).map(|()| true),
            _ => Err(vec!["write: smolengine export <folder> <where>, and --web at the end for a web page".into()]),
        },
        Some("mcp") => {
            mcp::serve(command);
            Ok(true)
        }
        None | Some("help" | "--help" | "-h") => {
            out.say(HELP);
            Ok(true)
        }
        Some("check") => Err(vec!["write: smolengine check <folder>".into()]),
        Some(other) => Err(vec![unknown(
            "command",
            other,
            ["guide", "check", "play", "look", "find", "run", "join", "export", "share", "mcp"],
        )]),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut out = Out::default();
    #[cfg(not(target_env = "musl"))]
    let done = match packed().filter(|_| args.is_empty()) {
        Some(game) => run_window(&game, None, false, false, None),
        None => command(&args, &mut out),
    };
    #[cfg(target_env = "musl")]
    let done = command(&args, &mut out);
    // Unlike `print!`, this does not panic when the reader has stopped reading, as in `smolengine guide | head`.
    let _ = std::io::stdout().write_all(out.text.as_bytes());
    match done {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(mistakes) => {
            mistakes.iter().for_each(|m| eprintln!("{}", plain(m)));
            ExitCode::FAILURE
        }
    }
}

#[cfg(all(test, not(target_env = "musl")))]
mod tests {
    use super::*;

    /// What the brush paints goes into the game's folder, and through no link out of it.
    #[cfg(unix)]
    #[test]
    fn strokes_are_only_written_inside_the_folder() {
        let all = std::env::temp_dir().join(format!("smolengine-within-{}", std::process::id()));
        let (game, other) = (all.join("game"), all.join("other"));
        fs::create_dir_all(&game).unwrap();
        fs::create_dir_all(&other).unwrap();
        std::os::unix::fs::symlink(&other, game.join("out")).unwrap();
        let to = |name: &str| within(game.to_str().unwrap(), name);
        put_away(&to("levels/a.json").unwrap(), "[]").unwrap();
        assert_eq!(fs::read_to_string(game.join("levels/a.json")).unwrap(), "[]");
        assert!(to("out/a.json").unwrap_err().contains("outside") && to("out/new/a.json").unwrap_err().contains("outside"));
        assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
        fs::remove_dir_all(&all).unwrap();
    }

    #[test]
    fn what_was_reached_has_one_file_for_each_game() {
        let file = |name: &str| shelf(&format!("{{ \"name\": \"{name}\" }}")).unwrap();
        let [a, b, up] = ["Ember Steps", "Ember-Steps", "../../x"].map(file);
        assert!(a != b && a.parent() == b.parent() && up.parent() == a.parent(), "{a:?} {b:?} {up:?}");
        assert!(a.parent().unwrap().ends_with("smolengine") && shelf("{").is_none());
        let folder = std::env::temp_dir().join(format!("smolengine-saved-{}", std::process::id()));
        let file = folder.join("new").join("a.json");
        for text in ["{\"coins\":1}", "{}"] {
            put_away(&file, text).unwrap();
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
        // A file of the player beside it stays, and so does what may only be read.
        let beside = file.with_extension("new");
        fs::write(&beside, "mine").unwrap();
        put_away(&file, "{}").unwrap();
        let mut mode = fs::metadata(&file).unwrap().permissions();
        mode.set_readonly(true);
        fs::set_permissions(&file, mode).unwrap();
        assert!(put_away(&file, "no").is_err());
        assert_eq!([&beside, &file].map(|f| fs::read_to_string(f).unwrap()), ["mine", "{}"]);
        // With somebody else's link in the way nothing is written at all.
        #[cfg(unix)]
        {
            let other = file.with_file_name("b.json");
            std::os::unix::fs::symlink(&beside, other.with_extension(format!("{}.new", std::process::id()))).unwrap();
            assert!(put_away(&other, "no").is_err() && fs::read_to_string(&beside).unwrap() == "mine");
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
