# Smolengine

*smol + engine.* A tiny 3D game engine in Rust, made for AI agents to build games with.

> **Status: early. You can write, check, film and play games.** The window and films are tested on a Mac only. Sound output, bars and buttons on the screen, web export and the agent server do not exist yet.

## The idea

**A game is a value, and time is something you can hold.** The next world is a function of the current world and the input. Saving, undo, replay, tests and "what if" runs all come from that one rule.

- **A game is a folder of text.** Shapes, sounds, levels and rules. No editor, no binary assets, and nothing to compile.
- **Say the result, not the numbers.** `jump(me, "jump", 1.6)` rises exactly 1.6 units and forgives a press that is 0.1 s early or late. Then `play` measures what really happened: `player jumped at tick 50 from (2.17, 0.81, 0): rose 1.6, crossed 3.25, landed on floor at tick 88, 1 higher`.
- **Mistakes are loud.** A misspelled field, action or rule is an error that says what you probably meant.
- **Few calls, small guide.** An agent gets three tools: `guide`, `check` and `play`. It edits files the way it already does.
- **Small is tested.** Package count and guide length have limits that fail `cargo test`. Program size, memory and speed have limits that fail [tests/limits.sh](tests/limits.sh).
- **Small servers are first class.** `check` and `play` need no graphics card, no window and no system libraries. The Linux file for them has no graphics at all. On Linux it is one 4 MB file to copy, and a play ends in exactly the same world there as on a Mac or on the web.

## Try it

```
cargo run --release -- check games/starter
cargo run --release -- play games/starter "hold right 0-5s; tap jump 50" --until over --film out.png
cargo run --release -- run games/starter
```

`--film` saves six moments of the play as one picture. `run` opens a window: A and D walk, Space jumps, F1 shows names, F5 starts again. Save a file of the game and the window takes it over; a mistake is shown over the game until you repair it.

For a small server, build one file on your own computer and copy it over. Nothing needs to be installed or compiled there:

```
rustup target add x86_64-unknown-linux-musl
CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld cargo build --release --target x86_64-unknown-linux-musl
```

[GUIDE.md](GUIDE.md) is all an agent needs to write a game. `smolengine guide` prints it, and `smolengine guide move` and `smolengine guide look` print the details.

## What exists

| Part | What it does |
|---|---|
| [mesh.rs](src/mesh.rs) | Shapes from text, such as `capsule .4 1.6` |
| [audio.rs](src/audio.rs) | Sounds from text, such as `sine 880>1760 .15` |
| [play.rs](src/play.rs) | Input scripts, such as `hold right 0-180; tap jump 45` |
| [world.rs](src/world.rs) | Reads `game.json`; every mistake says where and what was meant |
| [rules.rs](src/rules.rs) | Runs `game.rhai`, and reads it first to find mistakes that would rarely run |
| [sim.rs](src/sim.rs) | The world as a value you can copy, movement, physics and touching |
| [run.rs](src/run.rs) | `check` and `play`, with a report in words |
| [describe.rs](src/describe.rs) | The world in words |
| [render.rs](src/render.rs), [shader.wgsl](src/shader.wgsl), [text.rs](src/text.rs) | Draws a world: shadows, glow, fog, lights, patterns, text and labels. Every shader is built before the first frame |
| [film.rs](src/film.rs) | A play as one picture |
| [live.rs](src/live.rs), [window.rs](src/window.rs) | The window, and taking over changed files while a game runs |

`cargo test` runs the tests. One of them compares how two plays end with recorded numbers, so it fails on any system that ends them differently. [tests/limits.sh](tests/limits.sh) checks the limits on release builds; it needs a Mac, Node and two extra Rust targets.

| Limit | Now | Limit |
|---|---|---|
| Mac program, stripped | 4.8 MB | 5 MB |
| Linux program, one file | 4.4 MB | 6 MB |
| Web build, gzipped | 1.34 MB | 1.5 MB |
| Packages in the Mac build | 68 | 170 |
| Memory without a window, 500 busy things | 13 MB | 64 MB |
| Time per tick, 500 busy things, Apple M4 Pro | 0.95 ms | 4 ms |
| Guide | 998 words | 1,000 words |

[The gate](gate/README.md) records why the rules are written in Rhai and where the limits come from.

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your choice.
