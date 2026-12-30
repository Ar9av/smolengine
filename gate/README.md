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
