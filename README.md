# Smolgine

*smol + engine.* A tiny 3D game engine in Rust, made for AI agents to build games with.

> **Status: just started. You cannot make a game with it yet.** The package-free parts exist and are tested. The simulation, renderer and agent tools do not.

## The idea

**A game is a value, and time is something you can hold.** The next world is a function of the current world and the input. Saving, undo, replay, tests and "what if" runs all come from that one rule.

- **A game is a folder of text.** Shapes, sounds, levels and rules. No editor, no binary assets, and nothing to compile.
- **Mistakes are loud.** A misspelled field, action or rule is an error that says what you probably meant.
- **Few calls, small guide.** An agent gets three tools: `guide`, `check` and `play`. It edits files the way it already does.
- **Small is tested.** Program size, package count and guide length get limits that fail the build.

[games/starter](games/starter) shows the format being built. It is a draft and does not run yet.

## What exists

| Part | What it does |
|---|---|
| [mesh.rs](src/mesh.rs) | Shapes from text, such as `capsule .4 1.6` |
| [audio.rs](src/audio.rs) | Sounds from text, such as `sine 880>1760 .15` |
| [play.rs](src/play.rs) | Input scripts, such as `hold right 0-180; tap jump 45` |
| [sim.rs](src/sim.rs) | Seeded randomness and hashing for exact replays |
| [world.rs](src/world.rs) | "Did you mean" errors |

[The gate](gate/README.md) is done: rules are written in Rhai, and the size limits are set. Next is the world without pictures. `cargo test` runs the tests.

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your choice.
