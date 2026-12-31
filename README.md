# Smolengine

**Ask an agent for a 3D game. Get a link. Whoever opens it plays, together with you.**

![Six small games: a candle in a cellar, a biplane, a car on a desert road, falling towers, a marble in a garden, and two friends on their way home](docs/games.png)

Smolengine (*smol + engine*) is a tiny 3D game engine in Rust, made for AI agents to build games with. A whole game is a few thousand letters, so it fits into its own link. No account, no upload, nothing to install for who plays.

> **Status: early.** You can write, check, film, play, share and export games. In a browser every game runs with WebGL 2, on phones too. The window is tested on a Mac only, and sound outside of a browser comes out only there. No public player page exists yet: until then, `share` needs a page that you put on the web yourself, which takes the three lines below.

## The idea

**A game is a value, and time is something you can hold.** The next world is a function of the current world and the input. Saving, undo, replay, tests and "what if" runs all come from that one rule.

- **A game is a folder of text.** Shapes, sounds, levels and rules. No editor, no binary assets, and nothing to compile.
- **Say the result, not the numbers.** `jump(me, "jump", 1.6)` rises exactly 1.6 units and forgives a press that is 0.1 s early or late. Then `play` measures what really happened: `player jumped at tick 50 from (2.17, 0.81, 0): rose 1.6, crossed 3.25, landed on floor at tick 88, 1 higher`.
- **Mistakes are loud.** A misspelled field, action or rule is an error that says what you probably meant.
- **Few calls, small guide.** An agent gets three tools: `guide`, `check` and `play`. It edits files the way it already does.
- **The engine finds the way.** `find` searches for the keys that win, or that lose, and keeps them as a play. A play is a test: when a later change breaks the game, it fails. The winning plays of all games below but the starter were found like this.
- **Questions have tools.** `--why score` names the rule that changed a number, `--vary player.jump=1.2,1.6` compares values, and `--feel` tells which keys answer late and what happens without a sound.
- **Small is tested.** Package count and guide length have limits that fail `cargo test`. Program size, memory and speed have limits that fail [tests/limits.sh](tests/limits.sh).
- **Small servers are first class.** `check` and `play` need no graphics card, no window and no system libraries. The Linux file for them has no graphics at all. On Linux it is one 5 MB file to copy, and a play ends in exactly the same world there as on a Mac or on the web.

## Try it

```
cargo run --release -- check games/starter
cargo run --release -- play games/starter "hold right 0-5s; tap jump 50" --until over --film out.png
cargo run --release -- run games/last-light
```

`--film` saves six moments of the play as one picture. `run` opens a window: A and D walk, Space jumps, P pauses, M turns the sound off, F1 shows names, F5 starts again. Save a file of the game and the window takes it over; a mistake is shown over the game until you repair it.

Give the program to an agent as MCP tools:

```
cargo install --path .
claude mcp add smolengine -- smolengine mcp
```

Or make a program of it. On a Mac this makes an app, elsewhere a folder with a program in it. It only runs on the kind of system that made it, and other Macs warn about an app that is not signed with an Apple certificate:

```
smolengine export games/last-light ~/Desktop
```

For a small server, build one file on your own computer and copy it over. Nothing needs to be installed or compiled there:

```
rustup target add x86_64-unknown-linux-musl
CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld cargo build --release --target x86_64-unknown-linux-musl
```

[GUIDE.md](GUIDE.md) is all an agent needs to write a game. `smolengine guide` prints it, and `smolengine guide move`, `look` and `feel` print the details.

## Give a game to people

**As a link.** The first two lines build the player once. The third makes a folder of 1.1 MB for any web host, and that page plays every game:

```
rustup target add wasm32-unknown-unknown
sh web/build.sh
smolengine export games/last-light page --web
smolengine share games/last-light --at https://example.com/page/
```

The game itself comes after the `#` of the link, so it never reaches a server. Small games need 1,000 to 3,000 characters. Discord takes 2,000 in a message, and Telegram 4,096; `share` says when a link is longer. Keys, touch, sound, pause and mute come with the page, and a play ends in the same world as on a Mac.

A link can come from a stranger: a game cannot reach the page, your files or the network, and has limits for memory. One that computes without end can still make its tab hang until you close it.

**Together.** For somebody on another computer in the same network. The first line waits. The other one opens the address that it prints in a browser, also on a phone, and needs nothing else; or it goes there with the second line:

```
smolengine run games/two-friends --host
smolengine join 192.168.1.20
```

Only keys travel, because worlds with the same keys end the same everywhere. Any game works: without controls for a second player, both move the same thing. Who loses the page or closes the lid can come back, and the level starts again. An agent or a server joins without a window: `smolengine join 192.168.1.20 "hold right 5s"`. Port 7777 has no password and no encryption, so use it in a network that you trust. For an SSH tunnel, also close the port in the firewall: the host listens to every network.

## The games

Each is two text files. They are different on purpose, to find out what the engine cannot do.

| Game | What it tries |
|---|---|
| [last-light](games/last-light) | Two levels to jump through before the candle burns down: a lift, moths, a bell to bounce on |
| [biplane](games/biplane) | One button, always moving |
| [lanes](games/lanes) | Single presses, traffic and speed |
| [topple](games/topple) | Aiming at towers that really fall. Slow to search: `find` needs `--seconds 300` here |
| [marble](games/marble) | Rolling, where stopping takes time |
| [blocks](games/blocks) | A grid without any physics |
| [pier](games/pier) | Close to real: sky, water, worn wood and stone, without a single picture file |
| [two-friends](games/two-friends) | Two players who need each other, on one keyboard or on two computers |
| [starter](games/starter) | The smallest one, to copy |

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
| [find.rs](src/find.rs) | Searches for the keys that make something true |
| [why.rs](src/why.rs), [vary.rs](src/vary.rs), [feel.rs](src/feel.rs) | Which rule changed a value, which number is best, and what feels late or silent |
| [mcp.rs](src/mcp.rs) | The three tools for agents |
| [net.rs](src/net.rs), [link.rs](src/link.rs) | A second computer in the same game: only keys travel |
| [pack.rs](src/pack.rs) | A game as a link |
| [web/](web) | The player for browsers |
| [texture.rs](src/texture.rs) | Pictures on surfaces, from PNG files |
| [picture.rs](src/picture.rs) | What to draw, for the window and the browser alike |
| [model.rs](src/model.rs) | Reads `.glb` models |
| [describe.rs](src/describe.rs) | The world in words |
| [render.rs](src/render.rs), [shader.wgsl](src/shader.wgsl), [text.rs](src/text.rs) | Draws a world: shadows, glow, fog, lights, patterns, text and labels. Every shader is built before the first frame |
| [film.rs](src/film.rs) | A play as one picture |
| [live.rs](src/live.rs), [window.rs](src/window.rs), [speaker.rs](src/speaker.rs) | The window, sound on a Mac, and taking over changed files while a game runs |

`cargo test` runs the tests. One of them compares how two plays end with recorded numbers, so it fails on any system that ends them differently. [tests/limits.sh](tests/limits.sh) checks the limits on release builds; it needs a Mac, Node and two extra Rust targets.

| Limit | Now | Limit |
|---|---|---|
| Mac program, stripped | 4.9 MB | 5 MB |
| Linux program, one file | 4.6 MB | 6 MB |
| Web build, gzipped | 1.15 MB | 1.5 MB |
| Packages in the Mac build | 137 | 170 |
| Memory without a window, 500 busy things | 13 MB | 64 MB |
| Time per tick, 500 busy things, Apple M4 Pro | 1.0 ms | 4 ms |
| Guide | 1,000 words | 1,000 words |

[The gate](gate/README.md) records why the rules are written in Rhai and where the limits come from.

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your choice.
