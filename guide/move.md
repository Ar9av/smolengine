# How things move

Say how high, not how fast. The engine works out the speed, and `play` measures what really happened.

## Jumping

`jump(me, "jump", 1.6)` in a character's tick rule is a whole jump: when the control goes down, the character rises 1.6 units above where it stands. It gives `true` on the tick it jumps, so `if jump(me, "jump", 1.6) { sound("hop"); }`.

- Call it on every tick, not inside `if pressed(...)` or `if me.grounded`. It forgives: a press up to 6 ticks (0.1 s) before landing or after walking off an edge still counts.
- A tap and a long press jump equally high. For a lower jump on a short press, declare a field `hopping: false` and write the rule below. Then a `tap` in a play is a low jump, and `hold jump 50-70` a high one.
- `gravity` in game.json decides how long it takes. To reach the top of a jump of height h in t seconds, set it to 2 * h / (t * t): 1.6 units in 0.4 s is 20. Landing at the same height takes twice as long.
- How far a jump goes is speed * time in the air: at speed 5, 0.8 s crosses 4 units. Between boxes the gap can be a little less than that. Leave some room: 80% feels fair.

```
fn player_tick(g, me) {
  if jump(me, "jump", 1.6) { me.hopping = true; }
  if me.vy <= 0 { me.hopping = false; }
  // Only its own jump is cut short, not a spring.
  if me.hopping && held("jump") == 0 && me.vy > 3 { me.vy = 3.0; }
}
```

`leap(3)` is the speed that rises 3 units, for a character that a spring or a rule throws, and nearly 3 for a `dynamic` body. Other bodies have no gravity, so they would go on forever.

```
fn spring_touch(g, me, other) { if other.kind == "player" { other.vy = leap(3); } }
```

## What the report says

`smolengine play` follows the first character and lists its jumps and falls:

```
player jumped at tick 50 from (2.17, 0.81, 0): rose 1.6, crossed 3.25, landed on floor at tick 88, 1 higher
player left the ground at tick 63 from (3.25, 0.72, 0) without a jump, never landed, then the play ended; it hit floor at (8, 0.5, 0) with the feet 2.38 below its top
```

`went up` instead of `jumped` means that a rule set `vy`. The last part names ground it had not been on yet. The second line tells what to change: it needs a jump at about tick 60. Positions are the middle of the character.

## Looking around

`ray(me, x, y, z)` looks from the middle of a thing along that way, as far as the numbers reach, and gives the first solid thing it meets, or `()`. Triggers are not solid. Each ray costs as many script steps as there are things.

```
fn guard_tick(g, me) {
  if me.vx == 0 { me.vx = me.speed; }
  let side = if me.vx > 0 { 1 } else { -1 };
  // Turns around at a wall, and where the floor ends.
  if ray(me, side, 0, 0) != () || ray(me, side, -1.5, 0) == () { me.vx = -side * me.speed; }
}
```

`probe(me, x, y, z)` is a ray that tells more: `()`, or a map with the `thing` it met, the place `x`, `y`, `z`, which way the surface faces there as `normal`, and the `distance`. `around(me, 5, "bat")` is a list of the bats whose middle is less than 5 away, nearest first; without a kind, of all things.

```
let floor = probe(me, 0, -50, 0);
if floor != () && floor.normal.y > 0.9 { create("shadow", floor.x, floor.y, floor.z); }
for bat in around(me, 5, "bat") { bat.hp -= 1; }
```

`sweep(me, x, y, z)` tells the same of the whole shape of `me`: what it would bump into on this way, and after what `distance`. A ray goes through a gap that is too narrow for the thing. `let wall = sweep(me, 0, 0, 3); me.z += if wall == () { 3 } else { wall.distance - 0.01 };` is a dash that stops at walls. What it stands on or slides along is not in the way. `sweep(me, 0, 0, 5, "sphere 1.5")` sends another shape from the middle of `me` instead, like a wide beam or a fat bullet. On `hills` wider than 300 it knows the ground some 12 units around what moves.

`overlaps(me, "box 2 1 2", x, y, z)` is the list of what is solid in this shape at a place, the closest to `me` first: who a hammer hits, or whether there is room to build: `if overlaps(me, "box 2 2 2", x, 1.1, z).is_empty() { create("hut", x, 1, z); }`. What it only touches does not count. The box is turned like `me`. With a kind at the end it finds only these, also when they are triggers: `overlaps(me, "sphere 3", me.x, me.y, me.z, "coin")`. Both take a `box`, `sphere`, `capsule`, `cylinder` or `cone`, up to 100.

`sees(me, p)` is true when nothing solid is between them, `sees(me, p, 90)` only within 90 degrees around where `me` looks.

## Pointing with the mouse

```
"controls": { "fire": ["Mouse", "Space"], "left": "A", "right": "D", "up": "W", "down": "S" }
```

```
fn player_tick(g, me) {
  aim(me);
  if pressed("fire") { shoot(create("bullet", me.x, me.y, me.z), 30); sound("bang"); }
}

fn bullet_touch(g, me, other) {
  if other.kind == "ghost" { remove(other); }
  if other.kind != "player" { remove(me); }
}
```

- `aim(me)` on every tick turns a thing to where the player points.
- `shoot(thing, 30)` sends a new thing there, straight and at that speed. Give a bullet the body `trigger`: then it neither falls nor pushes.
- `aimed()` is the thing that is pointed at, or `()`. `spot()` is the place: `let p = spot(); create("tower", p.x, 0, p.z);`
- The keys of the mouse are `Mouse` and `MouseRight`. On a phone a finger does both: it points and presses.
- A gamepad works in every game, in the browser and in the window: the left stick and the cross are the four ways, A is what `Space` does, the right trigger what `Mouse` does, and X, Y, B and the other buttons at the top are the next controls in the order of their names, up to 11 in all. A game can say it itself: `"roll": ["R", "PadB"]`, with `PadA`, `PadB`, `PadX`, `PadY`, `PadL1`, `PadR1`, `PadL2`, `PadR2`, `PadL3`, `PadR3` and `PadSelect`. The right stick turns who looks with `"view": "eyes"` or `"behind"`, Start pauses, and A starts again after the end. Its stick and triggers say how far they are down, see `amount` in the guide on feel. It cannot point at places for a camera that stands still, and only the first player has one. In the window it comes from the system: GameController on the Mac, `/dev/input` on Linux (your user must be allowed to read it, and it must be one that Linux calls a gamepad, not an old joystick), and XInput on Windows, so gamepads made for an Xbox. This was tested with notes of gamepads, as no real one was there: tell us what yours does.
- With `"view": "eyes"` or `"behind"` in `look`, the mouse turns the player and a cross marks the middle. So `aim(me)` and `ahead(me, 5)` are all that a first-person game needs; do not turn it with keys too.
- In plays, `aim ghost` points at the nearest ghost and stays on it, `aim 3,0,-5` at a place: `aim ghost; tap fire; wait 30`. `find` points at things by itself.

## Saving

```
"game": { "coins": 0, "best": 0, "reached": "" }, "saved": ["coins", "best", "reached"]
```

The fields named in `saved` keep their values when the game is closed, lost or started again. All other fields begin anew. Rules do nothing for it: they just use the fields. To start over, a rule sets them back.

To go on in the last level, keep its name where it is entered: `g.reached = "hall"; level("hall");`. Then something that is only in the first level goes there: `fn begin_start(g, me) { if g.reached != "" { level(g.reached); } }`.

For more than one game at a time there are slots. `save("one")` puts the fields that `saved` names into a slot, `load("one")` puts them back, and `slot("one")` is a map of what is in it, or `()`:

```
"game": { "coins": 0, "reached": "town", "x": 0.0, "z": 0.0, "one": "empty" }, "saved": ["coins", "reached", "x", "z"]
```

```
fn player_tick(g, me) {
  if pressed("save") { g.x = me.x; g.z = me.z; save("one"); }
  if pressed("load") && load("one") { level(g.reached); }
  let one = slot("one");
  if one != () { g.one = `${one.reached}, ${one.coins} coins`; }
}
fn player_start(g, me) { if g.x != 0.0 { me.x = g.x; me.z = g.z; } }
fn door_touch(g, me, other) { g.x = 0.0; g.reached = "cave"; level("cave"); }
```

- A slot holds those fields and nothing else: where things are and what was broken goes into fields too, as above. `load` is false when there is no such slot, and fields that the slot does not have stay as they are.
- Up to 8 slots, and `forget("one")` empties one. They are kept together with the saved fields, in 16 KB for all; `save` is false when that is too little or when all 8 are taken. Fields that grow after that can fill it as well: then nothing new is kept, and the game says so in red, so leave room.
- Numbers, texts, true or false, lists and maps can be saved, up to 16 KB. Things cannot.
- Plays, `find` and links begin with nothing saved, so they give the same result for everybody. To test a later day, a play can have `"saved": { "coins": 40 }`.
- It stays on the player's own computer: in the browser for each page, or in the folder for programs' data, under the `name` of the game. `smolengine run <folder> --fresh` forgets it.
- With two players, both have what the host saved, and only the host keeps what they reach.

## Going somewhere

- `glide(me, x, y, z, 1.5)` takes a `moving`, `trigger` or `none` thing there in 1.5 seconds, starting and stopping softly. It is `true` when the move begins, and `false`, changing nothing, while one is under way. Setting `x`, `y` or `z` ends the move. A lift that goes up and down:

```
fn lift_tick(g, me) {
  if me.up { if glide(me, me.x, 0, me.z, 2) { me.up = false; } }
  else if glide(me, me.x, 4, me.z, 2) { me.up = true; }
}
```

- `seek(me, other, 3)` walks toward a thing at that speed on every tick, turns to it, and leaves `vy` alone. It does not go around walls.
- `route(me, other, 3)` does: it finds a way around walls, up ramps and steps, through doors and under bridges, and never walks off a ledge. For a `character` or a `moving` thing, on every tick. `false` means there is no way, and it goes as near as it can. `route(me, x, y, z, 3)` goes to a place in the same way.
- `toward(me.x, 5, 0.1)` gives a number that is 0.1 nearer to 5, and never past it: `g.heat = toward(g.heat, 0, 0.01);`

## Ladders, gaps, doors and crowds on a way

A `route` walks. What else it can do to get on is said by things in the level:

```
"ladder": { ..., "links": [{ "by": "ladder", "from": [0, -1.6, 0.5], "to": [0, 1.4, -0.9], "both": true }] },
"gap": { "links": [{ "by": "jump", "from": [0, 0, 0], "to": [0, 0, -4], "both": true }] },
"door": { ..., "body": "moving", "door": true, "timelines": { "open": { "x": [0.5, "+2.2"] } } }
```

- `from` and `to` are places on the ground (the feet), seen from the thing and turned with it. A kind can have links and no shape. `by` is `jump`, `ladder` or `climb` (up an edge, as with `climb`). `"both": true` leads back too, but not for `climb`. Up to 16 in a kind and 200 in a level (one for both ways counts twice), for a `character` only.
- While he is on a link the rules do not move him, and `route` is `true`. Movements called `jump`, `ladder` and `climb` in `moves` are shown then.
- Ways lead through a `"door"`. Who stands before it waits, and `fn door_knock(g, me, other)` runs, again each half second: open it there. `"door": "!locked"` is a wall while its field `locked` is true.
- `"avoids": true` lets a `character` or `moving` kind go around all others that walk, whatever moves it (`route`, `seek` or `me.vx`). In a crowd such walkers press through each other slowly instead of getting stuck. Without it two that meet head on stop each other.

`tests/patrol` in the repository of the engine has all of this, and the next part too.

## Maps and tables

A field can hold a map, `"fields": { "bag": { "gold": 3 } }`, and `"tables"` in game.json holds what never changes:

```json
"tables": { "swords": { "wood": { "damage": 2, "cost": 0 }, "iron": { "damage": 5, "cost": 30 } }, "waves": [{ "bats": 3 }, { "bats": 5, "boss": true }] }
```

```
fn shop_touch(g, me, other) {
  let s = tables().swords[me.sells];
  if other.kind != "player" || me.sells in other.bag || other.bag.gold < s.cost { return; }
  other.bag.gold -= s.cost;
  other.bag[me.sells] = #{ sharp: 1.0 };
}
fn bat_hit(g, me, other, speed) { if other.kind == "sword" { me.hp -= tables().swords[other.name].damage; } }
```

- `bag.gold` is an error when there is no gold: ask `"gold" in me.bag`, or `me.bag.get("gold")`, which is `()` then. `me.bag.remove("gold")`, `me.bag.len()`, and `for name in me.bag.keys() { ... }`, in the order of the names.
- A field holds up to 200 values in all, maps and lists up to 3 deep, and no list directly in a list. Each look into a map costs as many script steps as it has values. `saved` keeps maps too.
- `{bag}` on the screen shows `gold 3, iron sharp 1`.
- `tables()` can only be read: by name, and with `keys()`, `values()`, `len()`, `get(name)` and `in`. It holds up to 10,000 values, 8 deep, lists in lists too; `keys()` only works while the names have up to 10,000 letters together. `check` finds names that are not there, as far as they are written out. To change a row, copy it into a field: `me.sword = tables().swords.iron;`.

## Remembering and waiting

A field can also hold `null`, for a thing, or a list: `"fields": { "prey": null, "bag": [] }`. A thing that is removed later becomes `()` by itself. A list holds up to 200 values: `me.bag.push("key")`, `me.bag.contains("key")`, `me.bag.len()`.

- `after(me, 2, "wake")` runs `fn guard_wake(g, me)` once, two seconds later, unless the guard is gone by then.
- `every(0.5)` is true on one tick each half second, the same for all.
- What changes over time, like a door that opens or a cutscene, is a timeline: see "Timelines" in `guide feel`.

A guard that sees the player, follows through the maze, and gives up three seconds after it lost sight:

```
fn guard_tick(g, me) {
  let p = nearest(me, "player");
  if p == () { return; }
  if sees(me, p, 120) { me.prey = p; me.lost = 0; }
  if me.prey == () { return; }
  route(me, me.prey, 3);
  if every(1) { me.lost += 1; }
  if me.lost > 3 { me.prey = (); after(me, 1, "turn"); }
}

fn guard_turn(g, me) { me.turn += 180; }
```

## Cooldowns and effects

```
fn player_tick(g, me) {
  if pressed("dash") && ready(me, "dash", 2) { effect(me, "fast", 0.3); }
  let speed = if left(me, "fast") > 0 { 15 } else if left(me, "slow") > 0 { 2 } else { 5 };
  me.vx = (held("right") - held("left")) * speed;
  if every(1) { me.hp -= stacks(me, "poison"); }
  g.dash = cooldown(me, "dash");
}
fn snake_hit(g, me, other, speed) { if other.kind == "player" { effect(other, "poison", 4, 3); effect(other, "slow", 1); } }
```

- `ready(me, "dash", 2)` is true once, and then again when 2 seconds have gone by. Ask it last, after `pressed(...) &&`, as it begins the wait. `cooldown(me, "dash")` is how many seconds are left of that, or 0.
- `effect(me, "slow", 3)` begins an effect, or makes the same one last 3 seconds from now, unless more than that is left of it, so it may be said on every tick. `left(me, "slow")` is how many seconds are left, or 0. `effect(me, "slow", 0)` ends it.
- With a fourth number effects add up: `effect(other, "poison", 4, 3)` is one more poison of 4 seconds, up to 3 at once (100 at most). Each ends by itself; `stacks(me, "poison")` counts them, and `left` tells of the last one.
- An effect does nothing by itself: rules ask for it, as above. To show it, copy it into a game field: `{ "bar": "dash", "of": 2 }`. What must happen when it ends goes into a rule for `after`.
- They end with the thing and with the level. Waits and effects have names of their own, so a dash can be both.

## When things meet

`<kind>_touch` runs on every tick of a touch. Two more rules run once:

```
fn player_hit(g, me, other, speed) { if speed > 12 { me.hp -= 1; } }
fn door_hit(g, me, other, speed) { me.inside += 1; }
fn door_leave(g, me, other) { me.inside -= 1; }
```

- `hit` runs when a touch begins, for solid things and triggers. `speed` is how fast the two came together where they met, in units a second: 14 for a fall of 5 units, about 0 to 2 for a step onto the next piece of floor. The speed of something that only turns does not count. Both things can have the rule; it runs before `touch`.
- `blow(me, other, speed)` in such a rule is how hard it was: the speed times the mass, as physics counts it for two things that meet. `fn bell_hit(g, me, other, speed) { if blow(me, other, speed) > 14 { sound(me, "ring"); } }` rings for a crate with the mass 5 at a speed of 3, and not for a pebble with 0.1 at 50. On what is `fixed` the whole mass of the other counts, and a character has 80.
- `leave` runs when the touch ends, also because `other` was removed, which can still be asked where it was. It does not run for a thing that is gone itself, nor when a new level begins.
- Things that stand on each other when the level begins hit in the first tick, with a speed near 0.

## Telling others, noises and states

- `tell(other, "hurt", 5)` runs `fn bat_hurt(g, me, value)` for a bat, at the end of the tick. Kinds without such a rule ignore it, so it can go to all that `blast`, `around` or a touch finds. Without a value the rule is `fn bat_hurt(g, me)`. What a rule tells while it is told something arrives in the next tick.
- `noise(me, 10)` runs `fn guard_hear(g, me, other)` for all within 10 units whose kind has that rule. `other` made the noise.
- A kind with a text field `state` can have a rule for each state. The one that it names runs on every tick, after `guard_tick`. Each state needs a rule, also an empty one; `""` is no state.

```
"guard": { ..., "fields": { "state": "walk", "hp": 20, "x0": 0.0, "z0": 0.0 } }
```

```
fn guard_walk(g, me) { route(me, 8, 0, 3, 2); }
fn guard_hear(g, me, other) { me.x0 = other.x; me.z0 = other.z; me.state = "hunt"; }
fn guard_hunt(g, me) { if !route(me, me.x0, 0, me.z0, 4) || abs(me.x - me.x0) + abs(me.z - me.z0) < 1 { me.state = "walk"; } }
fn guard_hurt(g, me, value) { me.hp -= value; if me.hp <= 0 { remove(me); } }
fn bullet_touch(g, me, other) { tell(other, "hurt", 5); noise(me, 10); remove(me); }
```

## Senses, and what somebody does about it

`"senses"` lets a kind look and listen for others, and `"thinks"` says what it does, without rules that ask for all that:

```
"guard": { ..., "senses": { "of": "hero", "sight": 12, "shares": 15 },
  "thinks": [
    { "do": "hunt", "when": "knows", "thinks": [
      { "do": "strike", "when": "knows_far < 1.5", "for": 0.6 },
      { "do": "chase" } ] },
    { "steps": ["walk", { "do": "rest", "for": 2 }] } ] }
```

```
fn guard_chase(g, me) { route(me, me.knows_x, me.knows_y, me.knows_z, 4); }
fn guard_strike(g, me) { me.vx = 0; me.vz = 0; if me.state_for == 0 { let it = me.knows; it.hp -= 5; } }
fn guard_walk(g, me) { if !route(me, 8, 0, 3, 2) || abs(me.x - 8) < 0.5 { done(me); } }
fn guard_rest(g, me) { me.vx = 0; me.vz = 0; }
```

- `of` is a kind or a list. It is seen up to `sight` (15) units away, within `angle` (120) degrees of where the thing looks, if nothing solid is between them. It is heard when it makes a `noise`, and felt when it touches. `notice(me, other, "pain")` tells anything else: write it where a rule takes health away.
- These fields come with it: `knows` (who, or nothing), `knows_by` (`sight`, `noise`, `touch`, `told`, or what `notice` said), `knows_x`, `knows_y`, `knows_z` (where he was last), `knows_far` (from there) and `knows_ago` (seconds). After `forgets` (5) seconds without news it knows nothing again.
- `shares` tells all within so many units who have senses for the same kind, also through walls. `fn guard_notice(g, me, other)` runs when it begins to know somebody.
- On every tick the first entry of `thinks` whose `when` is true is done, and in that again the first. `when` is as for stances below and can ask for all fields. An entry without it goes last. If nothing inside is true, the entry itself is done.
- `do` names a rule, which runs on every tick. That of an entry with others inside runs before theirs, and is not needed. The field `state` says what it does now, `state_for` for how many seconds: 0 on the first tick.
- `for` is how many seconds it goes on, whatever else is true. `done(me)` ends it earlier.
- `steps` are done one after another, and again. The next one begins after `for` seconds, or when the rule of this one says `done(me)`. Something more important stops them at once, and then they begin with the first.
- `smolengine play <game> --why guard.state` says which conditions were true when it changed. Up to 64 entries in a kind, and 6 lists inside each other.

## Lifts

A `moving` body goes where its speed says and carries characters: `me.vy = cos(tick() / 40.0);`. A jump from a lift rises as high as from the floor, measured from where it began, unless the lift is faster than the jump. What moves stops as long as it would press a character into something else, like a ceiling, and goes on when he is gone.

## Stances: crouched, rolling, armed

`"stances"` in a kind is a list of what it does with its whole body. The first is how it begins. The field `stance` comes with it and says which one it is in:

```json
"fields": { "low": false },
"stances": [
  { "name": "upright" },
  { "name": "crouched", "when": "low", "high": 1.15, "takes": 0.25, "moves": { "idle": "Crouch_Idle", "walk": "Crouch_Walk" } },
  { "name": "rolling", "act": "roll", "high": 0.85, "takes": 0.1 }
]
```

- With `when` a stance lasts while that is true: of several the first one. When none is, it is the first stance. `me.low = held("crouch") == 1;` is all that the rule has to do.
- Without `when` a rule begins it, `me.stance = "rolling";`, or another one leads to it. It lasts until a rule or its own `to` ends it, or until the movement in `act` is over. `"to": { "sits": "seconds > 2" }` names what follows, and when; `{ "when": "ended", "takes": 0.4 }` also says how long the change takes.
- A condition asks for the fields of the thing, and for `fast` (its speed over the ground), `seconds` (in this stance), `ended` (the movement in `act`), `grounded`, `y` and `vy`: `"low && fast < 1"`, `"!low"`, `"weapon == 'sword'"`. In a list one of them must be true.
- `high` makes the body of a `character` lower, if its shape is a capsule, a box or a cylinder. The feet stay, and so does `me.y`. Nobody stands up where there is no room: he stays low until there is, so ask `me.stance`, not the key. The eyes of `"view": "eyes"` go down too.
- `moves` are the movements of its model then. Who names none for walking keeps those of the kind. `takes` are the seconds until all of it is seen, 0.17 if you leave it out.
- `check` names stances to which nothing leads. Up to 32 in a kind.

## Climbing

`if pressed("jump") && climb(me, 2.1) { return; }` pulls a character up onto what is right before him, if its top is at most 2.1 above his feet and there is room on it. It gives `true` on the tick it begins, and then he goes up by himself, also on something that moves. His hands hold the edge, and a movement called `climb` in `moves` is shown and says how long it takes. `false`: it is too high, too low to need it, or not in front of him, so a jump can follow.

## Two players

A second player is only more controls: `"left": "A", "left2": "Left"`. Rules ask `held("left2")`, plays write `hold right 0-90; hold right2 30-60`. Name both in the goals of `find`, because it follows only one of them by itself: `find games/two-friends "open && ember.x > -3" "moss.x > 7" "won"`.

`smolengine run <folder> --host` waits for a second computer in the same network and prints an address, `http://<address>:7777`. Whoever opens that in a browser is in the game, on a phone too, with nothing installed; `smolengine join <address>` does the same without a browser. The keys of who joins become `left2` and so on by themselves, whichever keys they use there; without such controls, both move the same thing. `smolengine join <address> "hold right 5s"` plays along without a window; there every key counts a few ticks later than written. When one leaves, the other is told. Nothing in the rules is different. Each can also see its own player: `"follow": ["ember", "moss"]` in `look`. Where the second one points is `aim(me, 2)`, `aimed(2)`, `spot(2)` and `shoot(thing, 30, 2)`; plays write `aim2 ghost`.
