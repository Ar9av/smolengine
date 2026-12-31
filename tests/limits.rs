//! The limits that are quick to check. limits.sh checks the ones that need release builds.
use std::process::Command;

#[test]
fn the_guide_stays_short() {
    let words = include_str!("../GUIDE.md").split_whitespace().count();
    assert!(words <= 1000, "{words} words");
}

/// Of the Mac program. Only a Mac has fetched all of them.
#[cfg(target_os = "macos")]
#[test]
fn the_packages_stay_few() {
    let tree = [
        "tree",
        "--color",
        "never",
        "--offline",
        "--target",
        "aarch64-apple-darwin",
        "--edges",
        "normal",
        "--prefix",
        "none",
        "--format",
        "{p}",
    ];
    let out = Command::new(env!("CARGO")).args(tree).current_dir(env!("CARGO_MANIFEST_DIR")).output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    let packages: std::collections::BTreeSet<&str> = text.lines().map(|l| l.trim_end_matches(" (*)")).collect();
    assert!((2..=170).contains(&packages.len()), "{} packages", packages.len());
}

/// Agents and build servers see only the exit code.
#[test]
fn the_command_line_fails_when_something_is_wrong() {
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_smolengine"))
            .args(args)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .unwrap()
            .status
            .success()
    };
    // A Mac packs hidden files with a folder, and they are not plays.
    let copy = concat!(env!("CARGO_TARGET_TMPDIR"), "/packed");
    std::fs::create_dir_all(format!("{copy}/plays")).unwrap();
    for file in ["game.json", "game.rhai", "plays/win.json"] {
        std::fs::copy(format!("games/starter/{file}"), format!("{copy}/{file}")).unwrap();
    }
    std::fs::write(format!("{copy}/plays/._win.json"), [0, 5, 22, 7, 255]).unwrap();
    for good in [
        &["check", "games/starter"][..],
        &["play", copy],
        &["guide", "move"],
        &["play", "games/starter"],
        &["play", "games/starter", "lose"],
        &["guide"],
        &["guide", "look"],
        &["guide", "feel"],
        &["play", "games/starter", "hold right 0-9"],
        &["find", copy, "won", "--save", "found"],
        &["play", copy, "found"],
    ] {
        assert!(run(good), "{good:?}");
    }
    for bad in [
        &["check", "games"][..],
        &["check"],
        &["play", "games/starter", "nope"],
        &["play", "games/starter", "", "--until", "won"],
        &["plya"],
        &["guide", "nope"],
        &["find", "games/starter"],
        &["find", copy, "won", "--save", "../found"],
        &["find", "games/starter", "won", "--until", "over"],
        &["play", "games/starter", "win", "--labels"],
        &["play", "games/starter", "win", "--film", "--labels"],
        &["play", "games/starter", "win", "--film", "no/such/folder/a.png"],
    ] {
        // Without graphics there is no film, and words instead.
        if cfg!(target_env = "musl") && bad.contains(&"no/such/folder/a.png") {
            continue;
        }
        assert!(!run(bad), "{bad:?}");
    }
}
