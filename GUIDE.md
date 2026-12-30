# Smolengine guide

A game is a folder of text:

- `game.json`: what exists, and where
- `game.rhai`: the rules
- `plays/<name>.json`: recorded plays

Edit, then `smolengine check <folder>` (finds mistakes), then `smolengine play <folder> "hold right 3s; tap jump 45"` (says what happened; add `--film out.png` to see it). `smolengine play <folder>` runs all recorded plays. To win, let it search for the keys:

`smolengine find <folder> "score == 1" "won" --while "lives == 3" --save win`

It makes these true in turn, and keeps the keys as `plays/win.json`. It also finds how to lose, or to meet an enemy and escape: `"bat.angry" "!bat.angry"`.

This page is enough for most games. More: `smolengine guide look` (light, materials, film), `smolengine guide move` (jumps, enemies, lifts).

## game.json

```json
{
  "smolengine": 1,
  "name": "Ember Steps",
  "controls": { "left": "A", "right": "D", "jump": "Space" },
  "game": { "score": 0, "need": 1 },
  "look": { "camera": [0, 4, 14] },
  "sounds": { "ping": "sine 880>1760 .15" },
  "kinds": {
    "player": { "shape": "capsule .4 1.6", "color": "#ff8a3d", "body": "character", "fields": { "speed": 5, "jump": 1.6 } },
    "coin": { "shape": "cylinder .3 .08", "color": "#ffd34d", "glow": 2, "body": "trigger" },
    "floor": { "shape": "box 6 1 4", "color": "#4a5068", "pattern": "bricks", "body": "fixed" }
  },
  "levels": {
    "cave": [
      { "kind": "floor", "at": [0, -0.5, 0] },
      { "kind": "player", "at": [-2, 0.8, 0], "speed": 6 },
      { "kind": "coin", "at": [0, 1, 0] }
    ]
  },
  "hud": [{ "text": "{score} / {need}", "at": "top left" }]
}
```

- `at` is the centre of the shape: x right, y up, z toward the viewer. This floor's top is at 0, so the player stands at 0.8.
- Shapes: `box <width> <height> <depth>`, `sphere <radius>`, `capsule <radius> <height>`, `cylinder <radius> <height>`, `cone <radius> <height>`, `wedge <width> <height> <depth>` (a ramp, high at the back, -z), `plane <width> <depth>`. Sizes go up to 500.
- Bodies: `character` walks, falls, climbs steps up to 0.3 and slopes up to 45 degrees. `dynamic` tumbles and can be pushed. `moving` goes where its speed says, and carries characters. `fixed` stays. `trigger` is touched but blocks nothing. `none` (no shape needed) only runs rules.
- `bounce` 0 to 1 and `friction` are for `dynamic` bodies.
- `gravity` is 20 unless set.
- `fields` belong to each thing; a level can give one thing its own value, like `speed` above. Fields under `game` are shared.
- `camera` is where it is, seen from the player; it follows.
- `"first": "cave"` is the level to start in.
- Sounds: `<sine|square|saw|noise> <hertz> <seconds>`; `880>1760` slides; join layers with ` + `. `noise` has no hertz.
- `budget` limits one tick: `{ "draws": 100, "triangles": 200000, "script": 50000 }`.

## Rules

A function named `<kind>_<event>` runs by itself:

- `coin_start(g, me)` once, before its first tick
- `coin_tick(g, me)` 60 times a second
- `coin_touch(g, me, other)` on every tick something touches a coin; the other thing's touch rule runs too

Each tick runs the tick rules, then moves everything, then runs the touch rules.

`g` is the game, `me` is the thing the rule is for, `other` is what it touches. Set a field and it is saved: `other.hp -= 1;`.

Every thing has: `kind` (its name), `x y z`, `vx vy vz` (speed, units per second), `turn` (degrees), `grounded` (true or false).

| Write | Get |
|---|---|
| `held("right")` | 1 or 0, so test it with `== 1` |
| `pressed("jump")` | true only on the tick it goes down |
| `jump(me, "jump", 1.6)` | on every tick: jumps 1.6 units high when pressed |
| `leap(3)` | the speed to rise 3 units: `other.vy = leap(3)` |
| `ray(me, 0, -2, 0)` | the first solid thing that way, or `()` |
| `create("bat", x, y, z)`, `remove(me)` | at once; `create` gives the new thing |
| `count("bat")`, `all("bat")` | a number, a list for `for b in all("bat") { ... }` |
| `nearest(me, "bat")` | the closest one, or `()` if there is none |
| `distance(me, other)` | between their centres |
| `sound("ping")`, `burst(me)` | a sound, a puff of sparks |
| `win()`, `lose("why")` | the tick finishes and the game stops |
| `level("cave")` | goes there after this tick; `g` keeps its values |
| `tick()`, `random()` | ticks since the start (the first is 0); a number from 0 to 1 |
| `print("x is " + me.x)` | shows up in the report |

The language is Rhai, close to JavaScript and Rust:

```
fn player_tick(g, me) {
  me.vx = (held("right") - held("left")) * me.speed;
  jump(me, "jump", me.jump);
  if me.y < -6 { lose("fell"); }
}

fn coin_touch(g, me, other) {
  if other.kind == "player" { g.score += 1; sound("ping"); remove(me); }
  if g.score >= g.need { win(); }
}
```

`let` makes a variable that lasts only for this call: to remember something, declare a field. Your own functions see only what you pass them. Whole numbers and fractions mix, but `7 / 2` is `3`: write `7.0 / 2`. Powers: `pow(x, 2)`; `sin` and `cos` take radians.

## Plays

```json
{ "input": "hold right 2s; wait 30; hold left,jump 1s", "until": "over", "expect": ["won", "score == 1"] }
```

- Times are ticks (60 a second), or seconds: `2s`. Each step starts when those before it are over, unless it says when: `hold right 0-90`, `tap jump 45`. The report tells where keys took the player.
- `until` stops the play when true, and fails if it never is. `"over"` means won or lost. A play needs `until` or `expect`.
- `expect` must be true at the end. Questions can use game fields, `level`, `won`, `lost` (the reason, or `""`), the first thing of a kind (`player.y > 2`; if there may be none, `count("bat") > 0 && bat.y > 2`), and `count("coin")`.
- Also: `seed`, `level`, `ticks` (the most to run).
