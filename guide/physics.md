# Physics

Cars, joints, water, blasts, cloth and jelly. All of it replays exactly, on every computer.

```json
"car": { "shape": "box 1.8 .6 4", "color": "#d8402a", "body": "dynamic", "wheels": { "kind": "tire", "at": [0.9, -0.3, 1.3] } },
"tire": { "shape": "cylinder .4 .3", "color": "#222222", "body": "none" },
"lake": { "shape": "plane 60 60", "color": "#2f6f8f", "pattern": "water", "body": "trigger", "liquid": 2 },
"post": { "shape": "box .2 3 .2", "body": "fixed" },
"door": { "shape": "box 2 3 .2", "body": "dynamic" },
"wall": { "shape": "box 4 2 1", "body": "fixed" },
"brick": { "shape": "box 1 .5 1", "body": "dynamic" },
"bomb": { "shape": "sphere .3", "body": "dynamic", "fields": { "time": 2.0 } }
```

```
fn car_tick(g, me) {
  drive(me, held("jump"), held("left") - held("right"));
}

fn door_start(g, me) {
  join(me, nearest(me, "post"), "hinge y -90 90", me.x - 1, me.y, me.z);
}

fn bomb_tick(g, me) {
  me.time -= 1.0 / 60;
  if me.time < 0 {
    for hit in blast(me, 8, 20) {
      if hit.kind == "player" { lose("blown up"); }
      if hit.kind == "wall" { shatter(hit, "brick"); }
    }
    burst(me);
    shake(0.4);
    remove(me);
  }
}
```

- `wheels`: the front wheel on one side, seen from the middle; the three others are across from it. With `"axles": [-1, -2]` the other axles are 1 and 2 behind the middle, for a truck with 6 wheels; up to 3 of them, so 8 wheels. With `"at": [0, -0.3, 0.7]` in the middle there is one wheel on each axle: a motorbike, which keeps its balance and leans into bends. Only the front axle steers. Optional: `speed` (the most, 25) and `grip` (1; 0.4 slides). A car looks toward +z, like everything else. `"follow": "car"` in `look` lets the camera go with it.
  - `"gears": [8, 14, 20, 27]` instead of `speed`: the highest speed in each gear. It shifts by itself, and pulls hardest in the first gear and a little above the middle of each. `"pull": 10` is how much faster it gets in a second at the most.
  - `"stiff": 0.6` makes soft springs that dive and lean, 3 those of a race car; `"damping": 0.4` lets it bounce longer. 1 is usual, and `[0.8, 1.5]` is for the front and for the rest.
  - `"drives"` and `"steers"` are `"front"`, `"back"` or `"all"`. Usually all drive and the front ones steer. `"on": { "ice": 0.1, "mud": 0.5 }` is how much grip is left on these kinds of ground.
- `drive(me, gas, steer)` on every tick, both from -1 to 1. Against the way it rolls, gas brakes. `me.turn = 0` puts a fallen car upright. A fourth number, `drive(me, gas, steer, held("brake"))`, is the hand brake: it holds the wheels behind, so that the back slides out of a bend.
- `engine(me)` tells `speed` (below 0 backward), `gear` (-1 backward), `turns` of the engine from 0 to 1, and `slides`, how fast the back slides to the side: `let e = engine(me); sound(me, "engine", 0.6 + e.turns); if e.slides > 3 { burst(me); }`. `gear(me, 2)` holds a car in the second gear until `gear(me, 0)`.
- `join(me, other, how)` ties two things, one of them `dynamic`, until one is removed or `cut(me)`. Call it once, in a start rule. Three more numbers say where the joint is; otherwise it is in the middle of `me`.
  - `"weld"` holds fast, `"ball"` turns every way, `"ball 40"` leans at most 40 degrees.
  - `"hinge y"` turns around one axis, `"hinge y -90 90"` only so many degrees. `"slide x 0 4"` moves along one.
  - `"rope 3"` lets it go no further than 3. `"spring 2"` pulls toward a distance of 2. They are not drawn: make a chain of small things with `"ball"`.
  - `"hinge y -90 90 soft 2"` has soft ends: past them a spring pushes back, which swings 2 times a second. With 1 it gives way further, with 8 hardly at all; from 0.1 to 30. It works for every joint with numbers but `spring`: `"slide y -2 0 soft 1.5"` is a shock absorber, `"rope 3 soft 1"` a bungee cord. `break` comes after it: `"rope 3 soft 1 break 50"`.
  - `"weld break 50"`: any joint can end with `break` and a force, above which it breaks. A hanging thing pulls with `mass * gravity`, so a crate of 1 unit with 20; a long arm twists harder, and a blow counts mass * speed * 60. Then the rule `fn plank_break(g, me, other)` runs for both things.
- `motor(me, 90)` turns a hinge by 90 degrees a second, or moves a slide by so many units. `motor(me, 90, "to")` goes to that angle or place, counted from where they were joined, and stays there: `fn door_touch(g, me, other) { motor(me, 90, "to"); }`. A fourth number is how strong it is, and then it holds the place under a load up to that: `motor(me, 0, "to", 60)` holds up a crate with the weight 20 at the end of an arm of 2, which pulls with 40. Too weak, it gives way.
- `limit(me, -10, 90)` changes how far a hinge or a slide goes, and `limit(me, 3)` how long a rope or spring is, or how far a ball leans, at any time: `if held("lift") == 1 { g.rope -= 0.03; } limit(me, g.rope);` is a winch. `limit(me, -180, 180)` takes the ends off a hinge, and `limit(me, 0, 0)` locks it. Change it by a little in each tick: what is suddenly far outside gets there with a jerk. [tests/yard](../tests/yard) has a gate, a crane and a bell.
- `joint(me)` tells how the joint of `me` is now, or `()` without one: `thing`, what it is joined to; `at`, the degrees of a hinge or a ball, or how far a slide, rope or spring has gone; and for a joint with `break` its `strain`, which breaks it at 1: `if joint(me).strain > 0.8 { sound(me, "creak"); }`.
- `mass`: a cube of 1 unit has 1. `spin(me, x, y, z)` in degrees a second.
- `liquid` on a `trigger` is water, 1 to 3 times as heavy as things usually are: at 2 they float half under. A `plane` is deep all the way down. `depth(me)` is how far the middle of something is under water, or 0, so a character can swim: `if depth(me) > 0 { me.vy = 1; }`.
- `"solid": true` beside `parts` lets others touch the parts, and not one shape around them, which may then be left out. One can walk through this gate, and under a table:
  `"gate": { "body": "fixed", "solid": true, "parts": [{ "shape": "box 1 3 1", "at": [-1.5, 1.5, 0], "copies": 2, "step": [3, 0, 0] }, { "shape": "box 4 .5 1", "at": [0, 3.25, 0] }] }`.
  For `fixed`, `moving`, `dynamic` and `trigger`, up to 100 parts with their copies. A `ring` is only drawn. Rules learn which thing was touched, not which part, and grass grows through it.
- `"passes": ["glass", "ghost"]` in a solid kind: it and those kinds go through each other, and neither is in the way of the other's `ray`, `probe`, `sees`, `route` and wheels. A kind that names itself does not bump into its own. Their `touch`, `hit` and `leave` rules still run, as with a trigger. All lists of a game can name 31 kinds.
- `push(me, 0, 30, 0)` is a force for this tick, so call it on each: a crate of 1 unit begins to rise above 20, its weight. For `dynamic` things.
- `"gravity": 0.3` in a kind makes it fall slower, or with -0.1 rise, as a part of the game's gravity. For `dynamic` things and characters, which still jump as high as they say.
- `"flow": [3, 0, 0]` in a `trigger` carries all that is loose, and characters, at that speed: `"river": { "shape": "plane 60 10", "body": "trigger", "liquid": 2, "pattern": "water", "flow": [3, 0, 0] }`. Without `liquid` it is wind: a flat box on a floor is a conveyor belt, and a high one with `[0, 8, 0]` lifts who steps in. It turns with the thing. Up to 30 each way.
- `blast(me, 8, 20)` throws what is loose within 8 units, with a speed of up to 20, and gives a list of all that was hit.
- `"breaks": 8` in a solid kind: a blow with a speed of 8 or more breaks it into pieces of itself, which look and weigh like the parts they are. What is light has to come faster. A `blast` that is strong enough breaks it too. All settings: `"wall": { "shape": "box 6 3 .4", "pattern": "bricks", "body": "fixed", "breaks": { "blow": 4, "pieces": 60, "holds": "bottom", "seconds": 8 } }`.
  - `pieces` is how many at the most, up to 100. With the pattern `bricks` it breaks along the bricks, or blocks of them, and everything else into splinters, smaller ones where it was hit.
  - `holds` is for what is `fixed`: only what was hit comes off, and what nothing holds any more falls. `"bottom"` stands on the ground like a wall, and `"edges"` sits in a frame like a window. Without it all pieces are loose.
  - Loose pieces go after `seconds`, 8 if it is not said, and 0 keeps them. In a level there are at most 300; then the oldest go first.
  - `fn wall_break(g, me, other)` runs once, just before. In rules the kind of its pieces is `"wall piece"`: `count("wall piece")`. They have no rules of their own.
  - `shatter(me)` breaks it too, and `shatter(me, x, y, z, 6)` sends the pieces away from a place at that speed. Without `blow` only rules and blasts break it. Both give the list of pieces.
  - It is not for hills, planes, cloth and models that move, and hollow models look filled where they broke.
- `shatter(me, "brick")` puts as many things of another kind in its place as fit, up to 200, and gives the list.

## Cloth and jelly

```json
"wind": [6, 0, 2],
"kinds": {
  "flag": { "shape": "cloth 2.4 1.5", "color": "#c03028", "body": "soft", "pins": "left" },
  "trampoline": { "shape": "sheet 3 3", "color": "#40a060", "body": "soft", "pins": "edges", "stiff": 0.2 },
  "jelly": { "shape": "box 1.4 1.4 1.4", "color": "#40c080", "body": "soft", "stiff": 0.1 }
}
```

- `"body": "soft"` bends. A `cloth` stands up, width and height; a `sheet` lies, width and depth; a `box` and a `sphere` are jelly. Both sides of cloth are drawn.
- `pins` stay where they are: `top`, `bottom`, `left`, `right`, and for cloth also `corners` and `edges`. Without them it falls.
- `stiff` from 0, like rubber, to 1. Default 0.5. `mass` and `friction` work as for others.
- `join(flag, ship, "weld")` lets the pins go with a thing that has a solid body, and `cut(flag)` lets go of it. Without pins, add the place where it hangs: `x, y, z`.
- Characters walk through cloth and push it aside. They stand on jelly, and on a sheet with pins. Loose things push and rest on all of it.
- `me.x`, `me.y`, `me.z` are its middle, and `me.vy = 8` throws all of it. It has no `turn` of its own. Touch rules, `ray`, `blast` and water work.
- `wind` at the top of game.json blows on cloth, in units a second and in gusts.
- It takes time: about 25 of them in a level, and a few moving at once.
