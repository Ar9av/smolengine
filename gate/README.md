# Gate: is Rhai the right language for game rules?

Decided before anything depends on it. The pass marks below were written before any run and do not move.

| Check | Pass |
|---|---|
| Speed: 500 things, each running a tick rule that reads and writes four fields | under 4 ms per tick, release build, median of 1000 ticks |
| Fluency: a fresh agent gets only [GUIDE.md](GUIDE.md) and writes the five rules below | at least 4 of 5 right within two tries |

If either fails, the language becomes Lua and this folder says so.

"Within two tries" means the agent may see the error text of its first attempt once.
A rule is right when its check passes in the real script engine. Nobody judges it by reading.

The agent also gets [START.json](START.json), the declared fields, and may add fields to it. Nothing falls in these tests.
One fresh agent on the default model decides the gate. A smaller model gets the same task for information only.

## The five rules

1. **Coin.** When the player touches a coin, the score goes up by 1, the sound `ping` plays and the coin is gone.
   *Check: score 0 to 1, one `ping`, no coin left. A bat touching a coin changes nothing.*
2. **Patrol.** A guard walks along x at its `speed` (units per second), turning at -3 and 3.
   *Check: over 600 ticks x stays within 0.1 of that range and reaches both ends.*
3. **Spikes.** Touching spikes costs the player 1 `hp`, at most once every 60 ticks. At 0 hp the game is lost with the reason `spikes`.
   *Check: standing on them for 150 ticks costs exactly 3 hp. Starting at 3 hp loses on that third hit.*
4. **Gate.** Once `score` reaches the gate's own `need`, it rises 2 units per second until it is 3 above where it began, then stops.
   *Check: still at tick 0 with too little score; exactly 3 higher (within 0.05) after 200 ticks with enough.*
5. **Nest.** Every 90 ticks a nest spawns a `bat` where it stands, with never more than 3 alive.
   *Check: 3 bats at tick 400. Remove one and there are 3 again within 90 ticks.*

## Results, 2026-12-30: Rhai passes, so the rules language is Rhai

Measured on an Apple M4 Pro with Rhai 1.28.0, using a throwaway program that is not in this repo.

| Measure | Result |
|---|---|
| 500 scripted things, size-optimised build | 1.4 ms per tick (median), 2.4 ms worst |
| 500 scripted things, speed-optimised build | 0.6 ms per tick (median), 1.3 ms worst |
| Mac program with graphics, physics, window and scripts, stripped | 3.6 MB |
| Web build of the same, gzipped, before `wasm-bindgen` | 1.18 MB |
| Packages in the Mac build | 141 |
| Packages in the lock file, all platforms | 256 |
| **Deciding agent, five rules** | **5 of 5, first try** |
| Smaller model, five rules (information only) | 5 of 5, first try |

What the program also showed:

- **Rewind works only from a full copy of the physics state.** 200 falling bodies replayed from a full copy ended exactly the same. Copying only the bodies and colliders did not.
- **Rhai reserves `spawn` and `is`.** The engine uses `create` and `kind`.
- **Rust's own strip step fails** on Rust 1.98.0 and 1.100.1 on this Mac, because `rust-objcopy` cannot find `libLLVM.dylib`. The build only warns and leaves the program at twice its size. The size test must strip with `/usr/bin/strip`.
- The web build compiles but has not been run in a browser.

Two agents and five small rules show that the guide teaches the basics. They do not show how agents cope with a whole game; the step 3 cost test does that.
Both agents listed what the guide left unclear, and the guide now answers it. They were tested on the version before those answers.

## Limits set from this

| Limit | Now | Limit |
|---|---|---|
| Mac program, stripped | 3.6 MB | 5 MB |
| Web build, gzipped | 1.18 MB | 1.5 MB |
| Packages in the Mac build | 141 | 170 |
| Guide | under 300 words | 1,000 words |

The room above today's numbers is for sound, model loading and text. [tests/limits.sh](../tests/limits.sh) and [tests/limits.rs](../tests/limits.rs) enforce the limits. The current numbers are in the [README](../README.md).

Raised since then: the Mac program to 6 MB, and the web build to 2 MB on 2027-01-01, to make room for more features at the price of a slower first load.
