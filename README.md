# Smolengine

**Ask an agent for a 3D game. Get a link. Whoever opens it plays, together with you.**

![Six small games: a candle in a cellar, a biplane, a car on a desert road, falling towers, a marble in a garden, and two friends on their way home](docs/games.png)

Smolengine (*smol + engine*) is a tiny 3D game engine in Rust, made for AI agents to build games with. A whole game is a few thousand letters, so it fits into its own link. No account, no upload, nothing to install for who plays. **Try some at [smolengine.com](https://smolengine.com).**

> **Status: early.** You can write, check, film, play, share and export games. In a browser every game runs with WebGL 2, on phones too, though the large world of valley-run was not tried on one. The window is tested on a Mac only. Sound comes out in browsers and on a Mac; for Windows and Linux it is written, but nobody has heard it there yet.

## The idea

**A game is a value, and time is something you can hold.** The next world is a function of the current world and the input. Saving, undo, replay, tests and "what if" runs all come from that one rule.

- **A game is a folder of text.** Shapes, sounds, levels and rules. No binary assets, and nothing to compile. Whoever wants to push things around with the mouse can, and the file stays as it was written, apart from the numbers that moved.
- **Say the result, not the numbers.** `jump(me, "jump", 1.6)` rises exactly 1.6 units and forgives a press that is 0.1 s early or late. Then `play` measures what really happened: `player jumped at tick 50 from (2.17, 0.81, 0): rose 1.6, crossed 3.25, landed on floor at tick 88, 1 higher`.
- **Mistakes are loud.** A misspelled field, action or rule is an error that says what you probably meant.
- **Few calls, small guide.** An agent gets three tools: `guide`, `check` and `play`. It edits files the way it already does.
- **The engine finds the way.** `find` searches for the keys that win, or that lose, and keeps them as a play. A play is a test: when a later change breaks the game, it fails. The winning plays of all games below but the starter, stroll, valley-run and moth-watch were found like this. The one of valley-run comes from a small script that drove the car; `find` was not tried there. The one of moth-watch says `aim moth` and holds the button. In stroll it did not find the running jump over the brook at the right moment within 90 seconds.
- **Questions have tools.** `--why score` names the rule that changed a number, `--vary player.jump=1.2,1.6` compares values, `--feel` tells which keys answer late and what happens without a sound, and `--cost` which rules are expensive.
- **Small is tested.** Package count and guide length have limits that fail `cargo test`. Program size, memory and speed have limits that fail [tests/limits.sh](tests/limits.sh).
- **Small servers are first class.** `check` and `play` need no graphics card, no window and no system libraries. The Linux file for them has no graphics at all. On Linux it is one file of 5.8 MB to copy, and a play ends in exactly the same world there as on a Mac or on the web.

## Try it

```
cargo run --release -- check games/starter
cargo run --release -- play games/starter "hold right 0-5s; tap jump 50" --until over --film out.png
cargo run --release -- run games/last-light
```

`--film` saves six moments of the play as one picture. `run` opens a window: A and D walk, Space jumps, P pauses, M turns the sound off, F1 shows names, F3 shows where the time goes, F5 starts again. F4 stops the time and then lets one tick pass each time, with the keys that are down and the pointer where it is; it shows the values of the game and of the thing under the pointer, and F6 goes on. F7 goes back tick by tick, F8 shows the next line of a rule with its values, and `--stop "player.hp < 1"`, here or with `play`, [stops at the line that makes this true](guide/feel.md). What a game [keeps](guide/move.md) is there again the next time; `--fresh` forgets it. Save a file of the game and the window takes it over; a mistake is shown over the game until you repair it.

**F2 changes the level with the mouse.** Drag things, turn, copy and delete them, add new ones, choose several, type a new value such as `color #ff8800` or `kind glow 0.5`, go back, and press F2 again to play it. B is a brush that raises, flattens and smooths hills and paints where trees grow. Each change goes into `game.json` at once, so an agent can work on the same file: whoever writes first counts, and the window takes over what the other one wrote. Trees and stones that `scatter` put on hills cannot be moved one by one.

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
cargo build --release --target x86_64-unknown-linux-musl
```

[GUIDE.md](GUIDE.md) is all an agent needs to write a game. `smolengine guide` prints it, and `smolengine guide move`, `look` and `feel` print the details.

## Give a game to people

**As a link.** It opens in the player at [smolengine.com/play](https://smolengine.com/play/):

```
smolengine share games/last-light
```

Or put the player on a page of your own. The first two lines build it once, the third makes a folder of 1.9 MB for any web host, and that page plays every game:

```
rustup target add wasm32-unknown-unknown
sh web/build.sh
smolengine export games/last-light page --web
smolengine share games/last-light --at https://example.com/page/
```

The game itself comes after the `#` of the link, so it never reaches a server. Small games need 1,000 to 4,000 characters, and [stroll](games/stroll) with a figure that walks and has a face 19,000. The large world of [valley-run](games/valley-run) takes 4,200. A game with photographed surfaces is too large for that, but not for the folder: `export --web` makes its pictures smaller by itself, packs its models, and leaves out movements that the game does not use. Discord takes 2,000 in a message, and Telegram 4,096; `share` says when a link is longer. Keys, touch, sound, pause and mute come with the page, and a play ends in the same world as on a Mac.

A link can come from a stranger: a game cannot reach the page, your files or the network, and has limits for memory. One that computes without end can still make its tab hang until you close it.

**Together.** For somebody on another computer in the same network. The first line waits. The other one opens the address that it prints in a browser, also on a phone, and needs nothing else; or it goes there with the second line:

```
smolengine run games/two-friends --host
smolengine join 192.168.1.20
```

Only keys travel, because worlds with the same keys end the same everywhere. Any game works: without controls for a second player, both move the same thing. Who loses the page or closes the lid can come back, and the level starts again. An agent or a server joins without a window: `smolengine join 192.168.1.20 "hold right 5s"`. Port 7777 has no password and no encryption, so use it in a network that you trust. For an SSH tunnel, also close the port in the firewall: the host listens to every network.

## The games

Each is two text files, and stroll has a model as well. They are different on purpose, to find out what the engine cannot do.

| Game | What it tries |
|---|---|
| [last-light](games/last-light) | Two levels to jump through before the candle burns down: a lift, moths, a bell to bounce on |
| [biplane](games/biplane) | One button, always moving |
| [lanes](games/lanes) | Single presses, traffic and speed |
| [topple](games/topple) | Aiming at towers that really fall. Slow to search: `find` needs `--seconds 300` here |
| [marble](games/marble) | Rolling, where stopping takes time |
| [blocks](games/blocks) | A grid without any physics |
| [stroll](games/stroll) | A person who walks, runs, jumps and waves, and neighbors who wave back |
| [valley-run](games/valley-run) | A large world: a car on hills with 900 trees and stones, hounds that find their way to it, fire, dust, grass and a gate that breaks |
| [moth-watch](games/moth-watch) | Throwing sparks with the mouse at moths that eat the laundry: cloth in the wind, lamps with shadows, and nights that are kept |
| [pier](games/pier) | Close to real: sky, water, worn wood and stone, without a single picture file |
| [two-friends](games/two-friends) | Two players who need each other, on one keyboard or on two computers |
| [starter](games/starter) | The smallest one, to copy |

## Next to Unreal Engine

They are not made for the same thing. Unreal can make nearly any game, up to the largest ones, and looks far better. Smolengine makes small games that an agent writes in minutes and a link carries.

Unreal was not installed or run for this table: its numbers come from the linked pages, read on 2026-12-31. The numbers of Smolengine are measured, see below.

| | Smolengine | Unreal Engine 5.9 |
|---|---|---|
| Looks | One sun and up to 200 lamps at once, four of them with shadows, headlights and spotlights that one sees in fog, stone and wood with relief, PNG pictures, moss, snow, sand or rust that lies over other surfaces by how steep or high they are, materials that many kinds share, smoke, fire, rain, snow, grass and particles of your own, and trees with leaves and needles. The light of the sun and of lamps that stay where they are bounces off what never moves, and mirrors show what never moves, also outside the picture | **Far ahead**: bounced light, also from things that move, very fine models, film quality. In a browser without [Nanite, virtual shadow maps and hardware ray tracing](https://dev.epicgames.com/documentation/unreal-engine/unreal-engine-5-9-release-notes) |
| What it can do | 3D games of simple shapes and `.glb` models, with people or animals that walk, run, jump, act while they walk, carry things, look at others, find steps with their feet, fall limp, smile, blink and move their mouths, and take movements from another file with the same bones. Hills up to 40 km wide with roads, rivers and ridges, from one line of text or from a height picture, and millions of trees and stones, of which up to 100,000 around the player are there at once. Levels put together from several files, sounds that come from a place, get dull behind walls and ring in rooms, music that gives way to voices, camera shots, cars and bikes, joints with motors, water to swim in, walls that break, cloth, jelly, aiming with the mouse, a gamepad in the browser and the window, menus and lists, tables of values, cooldowns and effects that wear off, saved progress in several slots, and chasers that find a way around walls. A simple editor for levels, and a game that one can stop and let go on tick by tick | **Far more**: a full editor for everything, characters with skin, hair and far richer faces, whose movements blend far better, worlds larger still and far richer, consoles, a store with ready-made things |
| Games in a browser | The main way to play, with WebGL 2 | [Experimental](https://dev.epicgames.com/documentation/unreal-engine/unreal-engine-5-9-release-notes), for projects with C++, with [WebGPU](https://forums.unrealengine.com/t/web-platform-experimental/2852880) |
| Download before you play | **1.9 MB**, with the game | [26 MB](https://dev.epicgames.com/documentation/unreal-engine/packaging-your-project-for-webassembly) for the engine file of the Third Person template. Its content comes on top; Epic gives no number for that |
| Making the web page | 53 s once, to compile the player. Then **less than 0.1 s** for each game, or 2 s with six photographs to make smaller | [About 15 minutes](https://dev.epicgames.com/documentation/unreal-engine/packaging-your-project-for-webassembly) for the first package of that template, with compiling; the page does not say on which computer |
| Where the page can live | Any web host, and a small game fits into the link | A host with HTTPS that sends [three special headers](https://dev.epicgames.com/documentation/unreal-engine/packaging-your-project-for-webassembly) |
| Program without a browser | **5.8 to 6.0 MB** | For an empty project, reports go from [under 80 MB to over 321 MB](https://www.strayspark.studio/blog/ue5-packaging-shipping-build-size-optimization), by version and settings; [173 MB](https://forums.unrealengine.com/t/unreal-engine-5-6-build-size-is-too-much-for-my-budget/2685311) for one user of 5.6 |
| Computer to make games with | `check` and `play` need no graphics card, and 13 MB of memory for 500 busy things | [32 GB of memory and 8 GB of graphics memory](https://dev.epicgames.com/documentation/en-us/unreal-engine/hardware-and-software-specifications-for-unreal-engine) are recommended |
| Agents | Made for them: three tools, games are text, and a play is a test that ends the same everywhere | [Tools for agents](https://dev.epicgames.com/documentation/unreal-engine/unreal-engine-5-9-release-notes) in the editor, experimental |
| Price | Free, MIT or Apache-2.0 | Usually 5% of what a game earns above $1 million, [as GamingOnLinux reports](https://www.gamingonlinux.com/2026/12/epic-games-get-more-generous-with-the-new-unreal-engine-5-9-eula/page=1/). There are exceptions, and only [Epic's license](https://www.unrealengine.com/eula/unrealengine) counts, which was not read for this table |

**Take Unreal** for a game that has to look real, be large, or run on a console. **Take Smolengine** when an agent should make something playable now, and other people should open it with one click.

## Measured

On an Apple M4 Pro with 24 GB, on 2027-01-01, with [tests/bench.mjs](tests/bench.mjs), where each number is the middle one of several runs. Compiling was timed by hand, once. Phones and weak graphics cards were not measured.

| Without pictures | |
|---|---|
| `check` of a game | 5 to 15 ms. 48 ms with the cloth of moth-watch, 76 ms in the large world of valley-run |
| Playing a game through | 225 to 650 times as fast as a person: the 21 s of last-light take 34 ms. valley-run is 71 times as fast, and moth-watch with its four cloths 27 times |
| Compiling the engine from source, with its packages already downloaded | 74 s |

| Things that all think, move and bump | One tick on the Mac | One tick as WebAssembly |
|---|---|---|
| 100 | 0.15 ms | 0.27 ms |
| 500 | 0.8 ms | 1.3 ms |
| 1,000 | 1.6 ms | 2.6 ms |
| 2,000 | 3.2 ms | 5.3 ms |

A game has 16.7 ms for each tick and its picture.

| In a browser (Chromium without a window) | last-light | [pier](games/pier), style close to real | [valley-run](games/valley-run), a large world in the same style | [moth-watch](games/moth-watch), cloth and lamps with shadows | [wide](tests/wide), a forest of 41 by 41 km | pier with photographed wood and stone |
|---|---|---|---|---|---|---|
| Travels over the network | 1.9 MB | 1.9 MB | 1.9 MB | 1.9 MB | 1.9 MB | 3.2 MB |
| First picture at 10 Mbit/s | 1.8 s | 1.9 s | 2.1 s | 1.9 s | 2.3 s | 3.2 s |
| A tick and its picture at 1920 x 1080 | 2.8 ms | 10.7 ms | 7.5 ms | 7.1 ms | 8.6 ms | 8.4 ms |
| Memory of the engine, without the browser and the graphics card | 3 MB | 11 MB | 51 MB | 12 MB | 103 MB | 42 MB |

The last column is from the day before, when the player was smaller and surfaces had no relief. Of valley-run only places without a fire in view were timed: more than 900 things, hills and grass. The wide forest has about 16 million trees, bushes and stones, and about 34,000 of them are there at a time: those within about a kilometer, drawn up to 900 units away. A thick forest close to the camera costs the most: 11.8 ms and 400 MB in [tests/forest](tests/forest).

A figure with 65 bones and 13,700 triangles costs little: one of them in the style close to real takes 5.3 to 5.8 ms for a tick and its picture at 1920 x 1080, 20 take 6.6 ms, and 100 take 9.7 ms. Its file has 7.9 MB with 45 movements; `export --web` makes 0.13 MB of it for a game that uses 8 of them. The [own figure](games/stroll/figure.py) of this repository has 162 KB, with twelve movements and five faces.

Light that bounces and mirrors together add about 3 ms to each picture of the pier. The light also takes about 0.13 s at the start of each level.

The six pictures of the last column (Poly Haven, not in this repository) have 28 MB as they come, and `export --web` makes 0.6 MB of them.

**What becomes of models on the way to a browser**, for files as people make them. Sizes are what travels; "zipped" is the same file with gzip. Drawn in the browser both ways they look the same side by side, though pictures have at most 512 x 512 pixels after that, half of what the engine could show.

| | Triangles | The file | Zipped | `export --web` |
|---|---|---|---|---|
| A seated man, no pictures | 162,608 | 2.98 MB | 1.92 MB | **0.50 MB** |
| A table with benches, photographed wood | 105,600 | 8.72 MB | 7.04 MB | **1.04 MB** |
| A monster with three pictures of 2048 x 2048 | 23,775 | 2.22 MB | 1.94 MB | **0.56 MB** |
| A telephone with a small picture | 26,648 | 1.23 MB | 0.67 MB | **0.15 MB** |

Triangles are written as the edges that they share with those before them, as in [Edgebreaker](https://faculty.cc.gatech.edu/~jarek/papers/EdgeBreaker.pdf) and in the open format [EXT_meshopt_compression](https://github.com/KhronosGroup/glTF/blob/main/extensions/2.0/Vendor/EXT_meshopt_compression/README.md), so the engine also reads models that other programs packed that way. What an export writes is for its player only: all that the game does not use is cut out. Corners keep 15 bits for the size of a mesh, and movements only the keys that they need. In a figure of 1.8 m with 65 bones nothing on a bone is more than 3.4 mm off in any of its 45 movements, [measured where it is seen](https://nfrechette.github.io/2016/11/01/anim_compression_accuracy/) and not at each joint.

**Against three.js**, which many agents know by heart. In [tests/cost](tests/cost) a first game costs an agent about as much with both (1.05 times the tokens), and so does a change (0.90 times). In a later test two agents on each side built the same new game, the three.js side inside a website with a lot of ready-made game code:

| Means of two games each | Smolengine | three.js |
|---|---|---|
| Looks, by three judges (AI) who did not know which was which, of 10 | 6.0 | **7.3** |
| Text or code that the agent wrote | **23 KB** | 43 KB |
| Time to build | 14.0 min | 12.6 min |
| Download | 1.1 MB | **0.2 MB** |
| Processor while playing, of one core | **about 16%** | 36% |
| Memory of the whole browser | 500 MB | **423 MB** |

Two games before that, with two builds on each side as well: looks 7.2 against 7.0 and 6.3 against 7.8, processor 32% against 48% and 39% against 38%, Smolengine first. So three.js looks better in two of three games, and the processor is no safe win. The style close to real is newer than these tests, and nobody has judged it yet. With so few games, only the large differences mean something.

## What exists

| Part | What it does |
|---|---|
| [mesh.rs](src/mesh.rs) | Shapes from text, such as `capsule .4 1.6` |
| [audio.rs](src/audio.rs) | Sounds from text, such as `sine 880>1760 .15`, where they come from, and loops |
| [pad.rs](src/pad.rs) | A gamepad in the window: which key each of its parts stands for, and how each system tells of it |
| [rooms.rs](src/rooms.rs) | What walls and rooms do to sounds, and groups that give way to others |
| [play.rs](src/play.rs) | Input scripts, such as `hold right 0-180; tap jump 45` |
| [world.rs](src/world.rs) | Reads `game.json`; every mistake says where and what was meant |
| [rules.rs](src/rules.rs) | Runs `game.rhai`, and reads it first to find mistakes that would rarely run |
| [sim.rs](src/sim.rs) | The world as a value you can copy, movement, physics and touching |
| [run.rs](src/run.rs) | `check` and `play`, with a report in words |
| [land.rs](src/land.rs), [sow.rs](src/sow.rs), [route.rs](src/route.rs) | Hills from one line of text, roads and rivers and forests on them, and ways around walls for chasers |
| [find.rs](src/find.rs) | Searches for the keys that make something true |
| [why.rs](src/why.rs), [vary.rs](src/vary.rs), [feel.rs](src/feel.rs) | Which rule changed a value, which number is best, and what feels late or silent |
| [aim.rs](src/aim.rs), [saved.rs](src/saved.rs) | Where a player points, and what a game keeps when it is closed |
| [forces.rs](src/forces.rs), [soft.rs](src/soft.rs) | Cars, joints, water, blasts, things that break, cloth and jelly |
| [edit.rs](src/edit.rs) | Changing a level with the mouse, a few characters of its text at a time |
| [mcp.rs](src/mcp.rs) | The three tools for agents |
| [net.rs](src/net.rs), [link.rs](src/link.rs) | A second computer in the same game: only keys travel |
| [pack.rs](src/pack.rs) | A game as a link |
| [web/](web) | The player for browsers |
| [texture.rs](src/texture.rs) | Pictures on surfaces, from PNG files |
| [bounce.rs](src/bounce.rs) | Light that bounces: what comes back from a level, seen from up to 6,000 points in it, and what mirrors see |
| [puffs.rs](src/puffs.rs) | Smoke, fire, sparks, dust, spray, rain, snow and grass |
| [picture.rs](src/picture.rs) | What to draw, for the window and the browser alike |
| [model.rs](src/model.rs) | Reads `.glb` models |
| [figure.rs](src/figure.rs), [limp.rs](src/limp.rs) | Bones and movements: which one a thing shows, in step with the ground, and how it falls limp |
| [describe.rs](src/describe.rs) | The world in words |
| [render.rs](src/render.rs), [shader.wgsl](src/shader.wgsl), [text.rs](src/text.rs) | Draws a world: shadows, glow, fog, lights, patterns, text and labels. Every shader is built before the first frame |
| [film.rs](src/film.rs) | A play as one picture |
| [live.rs](src/live.rs), [window.rs](src/window.rs), [speaker.rs](src/speaker.rs) | The window, the loudspeakers, and taking over changed files while a game runs |

`cargo test` runs the tests. One of them compares how two plays end with recorded numbers, so it fails on any system that ends them differently. [tests/limits.sh](tests/limits.sh) checks the limits on release builds; it needs a Mac, Node and two extra Rust targets.

| Limit | Now | Limit |
|---|---|---|
| Mac program, stripped | 6.02 MB | 6.5 MB |
| Linux program, one file | 5.75 MB | 6.5 MB |
| Web build, gzipped | 1.90 MB | 2 MB |
| Packages in the Mac build | 137 | 170 |
| Memory without a window, 500 busy things | 13 MB | 64 MB |
| Time per tick, 500 busy things, Apple M4 Pro | 0.8 ms | 4 ms |
| Guide | 1,000 words | 1,000 words |

[The gate](gate/README.md) records why the rules are written in Rhai and where the limits come from.

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your choice.
