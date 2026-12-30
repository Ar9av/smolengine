# Writing rules

Rules live in `game.rhai`. A function named `<kind>_<event>` runs by itself:

- `coin_start(g, me)` once, just before its first tick
- `coin_tick(g, me)` 60 times a second, for each coin
- `coin_touch(g, me, other)` on every tick that something touches a coin; the other thing's touch rule runs too

Each tick runs the tick rules, then moves everything, then runs the touch rules.

`g` is the game, `me` is the thing the rule is for, `other` is what it touches. Set a field and it is saved:
`g.score += 1;` `other.hp -= 1;` `me.y = 2.0;`. Fields must be declared in `game.json`; an unknown name is an error.

Every thing has: `kind` (its name in `game.json`), `x y z`, `vx vy vz` (speed, units per second), `turn` (degrees), `grounded`.

Functions: `held("right")` 1 or 0, `pressed("jump")`, `sound("ping")`, `burst(me)`, `remove(me)`, `create("bat", x, y, z)`,
`count("bat")`, `win()`, `lose("why")`, `tick()` ticks since the start (the first is 0), `random()` from 0 to 1.
`create` and `remove` work at once. A removed thing runs no more rules. After `win` or `lose`, the tick finishes and the game stops.

The language is Rhai, close to JavaScript and Rust:

```
fn lift_tick(g, me) {
  let top = 4.0;                          // a variable lasts only for this call
  if me.y < top { me.vy = 1.5; } else { me.vy = 0.0; }
  if tick() % 30 == 0 && count("spark") < 5 { create("spark", me.x, me.y, me.z); }
}
```

To remember something between calls, declare a field for it. Whole numbers and fractions mix freely, but `7 / 2` is `3`: write `7.0 / 2`.
