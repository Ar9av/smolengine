# How a game feels

You cannot feel it, so measure it: `smolengine play <folder> win --feel` adds lines like

```
feel: jump is seen or heard 1 tick after it is pressed
feel: lives changed in silence, 2 of 2 times (tick 257, 534): no sound or effect
feel: score changed: burst of coin, sound "ping"
```

The first compares the play with the same one without that press. Everything a player must notice needs a sound or an effect. Three at once is a lot: keep the strongest for what matters most.

| Write | See |
|---|---|
| `burst(me)` | sparks in the color of the thing, also when it is removed right after |
| `flash(me)` | white for a moment: hit, hurt |
| `squash(me, 0.6)` | that high for a moment, then swings back: landing. `1.3` stretches: jumping |
| `act(me, "wave")` | a movement of its model, see "Figures that move" in the guide on looks |
| `shake(0.3)` | the camera shakes that far, in units: for the worst or the best moment |

Effects are only for the eye. Rules cannot read them and they change nothing else. With `"stood": true` in the player's fields:

```
fn player_tick(g, me) {
  if jump(me, "jump", 1.6) { sound("hop"); squash(me, 1.3); }
  if me.grounded && !me.stood { sound("land"); squash(me, 0.7); }
  me.stood = me.grounded;
}
```

Sounds are text, or a file in the game's folder: `"sounds": { "hop": "sine 300>600 .1", "hit": "noise .1 + square 200>80 .15", "bell": "assets/bell.wav" }`. Short ones, 0.05 to 0.3 seconds, feel best. Pitch that rises sounds good, pitch that falls sounds bad.

## Sounds with a place, loops and music

`sound(me, "ping")` comes from where the thing is: quieter with distance, left or right as in the picture. `sound("ping")` is the same everywhere. Instead of a text, a sound can be

```json
"sounds": {
  "engine": { "sound": "saw 70 .5 + square 35 .5", "loop": true, "far": 40, "volume": 0.6 },
  "music": { "sound": "assets/theme.wav", "loop": true, "volume": 0.4 }
}
```

- `volume` is 0 to 4, default 1. `far` is how far away nobody hears it any more, default 30; half that far it has a quarter of its strength. Distance counts from what the camera follows.
- `loop` goes on until `hush`. With `sound(me, "engine")` it follows its thing and ends with it. Without a thing it is music: it begins and ends softly, and goes on through all levels and after the end.
- Calling it again on every tick never doubles a loop. It sets how high and how loud it is now: `sound(me, "engine", 1.5, 0.5)` is 1.5 times as high and half as loud. Other sounds take these two numbers too: `sound(me, "step", 0.9 + random() * 0.2)`.
- `hush(me, "engine")` ends it, `hush(me)` all loops of a thing, `hush("music")` all with that name.
- Layers of a loop as long as the longest do not fade, so `sine 110 2 + sine 165 2 + noise .1` is a hum with a tick every two seconds. For a melody take a `.wav` of up to 60 seconds.
- The 12 loudest loops are heard, so a hall may have a hundred torches that crackle.

```
fn player_start(g, me) { sound("music"); }
fn lift_tick(g, me) {
  if me.vy == 0 { hush(me, "engine"); } else { sound(me, "engine", 0.8 + abs(me.vy) * 0.1); }
}
```

You cannot hear it, but `play` says how it was for the player: `loop "engine" of lift at tick 30, 20% to 80% loud, left to middle, 0.8 to 1.1 times as high`.

## Walls, rooms and groups of sounds

`"acoustics": true` in `game.json` makes sounds with a place belong to it, in the browser as in the window:

- A wall between the player and the sound makes it dull, and about half as loud; each further wall again, up to three. Walls are all kinds with the body `fixed` or `moving`, so a door that opens lets the sound out. Near an edge or a doorway a part of it comes around. What is behind the camera is a little duller too.
- A room rings by its size and by what it is made of: bricks, cobbles, tiles, cracks, water and metal for long, plain colors and wood for less, grass and leaves for a moment. Where half of all ways are open, as outdoors, nothing rings. A roof counts.
- Sounds without a place, such as music, stay as they are.

`groups` are sounds that get louder or quieter together, up to 8 of them:

```json
"groups": {
  "music": { "volume": 0.5, "under": "voices", "to": 0.2 },
  "voices": 1,
  "effects": 0.8
},
"sounds": { "song": { "sound": "assets/theme.wav", "loop": true, "group": "music" }, "hello": { "sound": "assets/hello.wav", "group": "voices" } }
```

`under` makes music give way: while a sound of `voices` is heard, music has `to` of its strength, 0.3 if you do not say it. `volume("music", 0.2)` sets a group from a rule, until the next call. Players find the groups in the pause under "Sounds", and their choice stays for the next time. Loops follow all this; a short sound keeps what it began with.

`play` says how it was: `loop "radio" of radio at tick 0, 11% to 64% loud, right, at times dull behind a wall, at times in a room that rings 2.1 s`. [tests/rooms](../tests/rooms) has a stone hall to walk into. `acoustics` listens from one place, where the player is: a sound that rings in a far hall does not ring when one hears it from a meadow.

## Sticks, triggers and a gamepad that shakes

`amount("right")` is how far a control is down, from 0 to 1 in steps of 1/15: a key gives 1, a stick or trigger says how far. `held` and `pressed` go on as before. So one walks slowly and steers gently:

```
me.vx = (amount("right") - amount("left")) * 5.0;
```

In a play it is `hold right:0.3 2s`. `rumble(0.5, 0.2)` shakes the gamepad, or the phone in a browser, half as strongly as it can, for 0.2 seconds; `rumble(0.5, 0.2, 2)` is for player 2. Players can give every control another key or button in the pause (Escape, "Change keys"); it stays for the next time. So do not write names of keys into texts.

## Timelines: doors, lamps and cutscenes

What changes over time is one line in `game.json`. This door rises by 3 units in a second, and `timeline(me, "open")` in a rule starts it:

```
"door": { ..., "body": "moving", "timelines": { "open": { "y": [1, "+3", "spring"] } } }
```

A track has a name and keys `[seconds, value]` or `[seconds, value, curve]`: one, or a list like `[[0, 6], [0.3, 4], [0.5, 7]]`. Without a key at 0 it begins with what is there. `"+3"` is 3 more than that. Curves: `smooth` is the usual one, `straight`, `in` (begins slowly), `out`, `spring`, `steps` (jumps at the key), or points of your own `[[0.5, 1.2], [1, 1]]`: after half the time it is 1.2 of the way.

- Tracks of a thing: `at` (`[x, y, z]`), `x`, `y`, `z`, `turn`, `color`, `glow`, `light`, `bright`, `size`, `opacity`, `arc` and its own fields. `"sound": [1, "bell"]`, `"act": [1, "wave"]` (with `true` behind it, it stays) and `"call": [1, "ready"]`, which runs `fn door_ready(g, me)`.
- `"loop": true` begins again at the end, `"loop": "back"` goes there and back.
- `timeline(me, "open", -1)` runs it backward, also from the middle or long after it ended. 0 pauses, 0.5 is half as fast.
- `playing(me, "open")` is true until it ends, also in the questions of a play. To wait for the end, write a `call` there.
- Physics moves `dynamic` and soft things, so these have no place tracks. A `character` has only `x` and `z`, and walks there.

A cutscene is a timeline of the whole game, next to `kinds`. Its tracks are named `game.<field>`, `look.fog` (and the other numbers and colors of `look`), `shot`, `sound`, or `<kind>.<track>`, for all things of the kind:

```
"timelines": { "intro": { "skip": "skip", "holds": true,
  "shot": [[0, [6, 2, 7, 1.5, 1, 0]], [3, [1, 2, 5, 1.6, 1.5, 1]], [6, null]],
  "game.says": [[0, "Nobody has come here for years."], [3, "Wait!"], [6, ""]],
  "guard.act": [3, "wave"],
  "hero.z": [[0, 8], [3, 4.5, "straight"]],
  "gate.call": [6, "ready"] } }
```

- `timeline("intro")` starts it. `shot` is where the camera is and what it looks at, `[x, y, z, tx, ty, tz]`, and `null` gives it back to the player.
- `"holds": true`: until it ends, rules see no keys.
- `"skip": "skip"` is a control that skips it, and `skip("intro")` does the same in a rule. Everything is then as if it had played to its end: all values are at their last key and every `call` has run once, in order. An `after` that one of these calls began also runs at once if its time lies before the end, and else waits for the rest of its time. Sounds and movements that would be over are left out.

`tests/scene` in the repository of the engine is a small game with all of this.

`shot(x, y, z, tx, ty, tz, 2)` in a rule glides the camera in 2 seconds to the first place, where it looks at the second. The next `shot` goes on from there, 0 seconds cuts at once, and `shot()` gives the camera back to the player. Shots are only seen: rules cannot read them. `shot(x, y, z, tx, ty, tz, 2, 2)` and `shot(2)` are for player 2 of two computers.

## Finding numbers and reasons

`smolengine play <folder> win --vary "player.jump=1.2,1.6" --vary "gravity=15,20"` plays every combination at once and compares how each ends. It takes fields and settings of a kind (`player.speed`, `coin.glow`), `game` fields, `look.fog`, `gravity` and `seed`, and changes no file. Try several seeds when the rules use `random()`.

`--why score` says which rule changed something, when, and with what: `tick 15: coin_touch with player at (-0.67, 0.81, 0): from 0 to 1`. It takes any question: `--why player.vy`, `--why "count(\"bat\")"`. `movement` means speed, gravity and walls.

`--stop "player.hp < 1"` stops before the line that first makes this true. It shows that line, the rule, the values of everything that has a name there, who called it, and the last changes of `player.hp`:

```
smolengine play tests/stops "wait 2s" --stop "player.hp < 1" --go "back line, back tick 2"
stop: tick 66 (1.1 s): before line 8 in stone_touch
stop: >    8      who.hp -= much;
stop: this line makes `player.hp < 1` true
stop: who is player at (0, 0.51, 0), on the ground, armor 1, hp 4
stop: much is 5
stop: hurt was called in line 27 by stone_touch
```

It can also stop at a line (`--stop 27`), at a line where a test in the names of that rule is true (`--stop "27 if much > 3"`), at a rule or function (`--stop stone_touch`), at the beginning of a tick (`--stop "tick 90"`), and at the line that fails (`--stop mistake`). `--go` then goes on or back from there and shows each place: `line`, `rule`, `tick`, each with `back` before it or a number after it, and `next`, which is where it stops again.

In the window, F4 stops the time and F7 goes back tick by tick, also to before a mistake. F8 shows the next line that runs with its values, F9 the one before. F4 plays the same keys again as long as you press none; F6 plays on from there with yours. `smolengine run <folder> --stop "player.hp < 1"` stands still there by itself and writes the same lines into the terminal. Two computers in one game cannot go back.

`--cost` says which rules are expensive: how often each ran, its script steps in all and in its worst tick, and how much of `budget.script` that is. Most often a loop over `all("bat")` in a rule that every bat has costs the most: do it in one rule of one thing, or only when `every(0.2)`. While a person plays, F3 shows the time that rules, physics and the picture take.
