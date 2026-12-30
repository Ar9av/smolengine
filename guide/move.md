# How things move

Say how high, not how fast. The engine works out the speed, and `play` measures what really happened.

## Jumping

`jump(me, "jump", 1.6)` in a character's tick rule is a whole jump: when the control goes down, the character rises 1.6 units above where it stands. It gives `true` on the tick it jumps, so `if jump(me, "jump", 1.6) { sound("hop"); }`.

- Call it on every tick, not inside `if pressed(...)` or `if me.grounded`. It forgives: a press up to 6 ticks (0.1 s) before landing or after walking off an edge still counts.
- A tap and a long press jump equally high. For a lower jump on a short press, add `if held("jump") == 0 && me.vy > 3 { me.vy = 3.0; }`. Then a `tap` in a play is a low jump, and `hold jump 50-70` a high one.
- `gravity` in game.json decides how long it takes. To reach the top of a jump of height h in t seconds, set it to 2 * h / (t * t): 1.6 units in 0.4 s is 20. Landing at the same height takes twice as long.
- How far a jump goes is speed * time in the air: at speed 5, 0.8 s crosses 4 units. Between boxes the gap can be a little less than that. Leave some room: 80% feels fair.

`leap(3)` is the speed that rises 3 units, for everything without a key:

```
fn spring_touch(g, me, other) { if other.kind == "player" { other.vy = leap(3); } }
```

## What the report says

`smolengine play` follows the first character and lists its jumps and falls:

```
player jumped at tick 50 from (2.17, 0.81, 0): rose 1.6, crossed 3.25, landed on floor at tick 88, 1 higher
player left the ground at tick 63 from (3.25, 0.72, 0) without a jump, never landed, then the play ended; it hit floor at (8, 0.5, 0) with the feet 2.38 below its top
```

The second one tells what to change: it needs a jump at about tick 60. Positions are the middle of the character.

## Looking around

`ray(me, x, y, z)` looks from the middle of a thing along that way, as far as the numbers reach, and gives the first solid thing it meets, or `()`. Triggers are not solid.

```
fn guard_tick(g, me) {
  if me.vx == 0 { me.vx = me.speed; }
  let side = if me.vx > 0 { 1 } else { -1 };
  // Turns around at a wall, and where the floor ends.
  if ray(me, side, 0, 0) != () || ray(me, side, -1.5, 0) == () { me.vx = -side * me.speed; }
}
```

To ask whether a guard sees the player: `let seen = ray(me, p.x - me.x, p.y - me.y, p.z - me.z); if seen != () && seen.kind == "player" { ... }`.

## Lifts

A `moving` body goes where its speed says and carries characters: `me.vy = cos(tick() / 40.0);`. A jump from a lift rises as high as from the floor, measured from where it began.
