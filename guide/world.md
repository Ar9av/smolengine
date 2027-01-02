# Large worlds

```json
{
  "smolengine": 1,
  "name": "Ranger",
  "controls": { "forward": ["W", "Up"], "back": ["S", "Down"], "left": ["A", "Left"], "right": ["D", "Right"], "jump": "Space" },
  "look": { "view": "behind", "camera": [0, 4, 11], "sky": "#8fc0e8", "fog": 420, "sun": [-2, 1.6, 1], "style": "real" },
  "budget": { "triangles": 1000000 },
  "kinds": {
    "land": { "shape": "hills 900 60 900 7 0 0 18", "color": "#5d8a3a", "body": "fixed" },
    "ranger": { "shape": "capsule .4 1.7", "color": "#d8553a", "body": "character" },
    "pine": { "shape": "pine 9", "color": "#3d6139", "body": "fixed" },
    "fern": { "shape": "fern .7", "color": "#55803a", "body": "none" },
    "stone": { "shape": "rock 2.4 1.6 2", "color": "#8a8580", "body": "fixed" }
  },
  "levels": {
    "wild": [
      { "kind": "land", "at": [0, 0, 0] },
      { "kind": "ranger", "at": [0, 0], "turn": 20 },
      { "kind": "stone", "at": [6, 9] },
      { "kind": "pine", "scatter": 3000, "apart": 4, "size": [0.7, 1.4] },
      { "kind": "fern", "scatter": 2000, "apart": 2, "size": [0.6, 1.3] },
      { "kind": "stone", "scatter": 300, "apart": 6, "in": [-200, -200, 200, 200] }
    ]
  }
}
```

```
fn ranger_tick(g, me) {
  me.turn += (held("left") - held("right")) * 2.5;
  ahead(me, (held("forward") - held("back")) * 8);
  jump(me, "jump", 1.6);
}
```

- `hills <width> <height> <depth> <seed>` is ground, up to 40960 wide. Another seed gives other hills. Level places for houses can follow, each as x, z and radius: `0 0 18`. It reaches half its height up and down from its `at`. Grass, bare earth and rock come by themselves. `layers` in the kind add a beach, cliffs, snow or a field (`guide look`).
- `"heights": "assets/island.png"` on the hills takes their form from a picture: black is the lowest ground, white the highest, and its upper side is at the back. So `"shape": "hills 1800 260 1800 0"` with it at `[0, 99, 0]` has ground from -31 to 229. Save it grey with 16 bits for each pixel, or high hills get steps. Write one with a few lines of Python when you know what the land should look like: a bay, a crater, a pass between two valleys. Level places, roads, rivers and ridges come on top. The sea is a `plane`, up to 40960 wide with the body `trigger` or `none`.
- `"at": [x, z]` with two numbers stands on the hills. What is `fixed` reaches a little into the ground.
- `scatter` puts many things on the hills, turned at random: never closer than `apart`, never where it is too steep to walk, and never on level places. Optional: `in` `[x, z, x, z]` from corner to corner, `size` (a number, or from and to), `high` (from and to: the height of the ground, for trees only in valleys), `where` (`"assets/woods.png"`, a grey picture of the whole hills: most grow where it is white, none where it is black; or strokes, see below), `seed`. All levels together hold 100,000 things; those with the body `fixed` or `none` and no tick rule cost almost no time.
- Hills wider than 4096 are worked out only where somebody is. They must be `fixed`, at `[0, height, 0]`, not turned, and the only hills of the game. There each `scatter` can be up to 20,000,000, for the bodies `fixed` and `none`, without start and tick rules (touch rules work). Those within about 1,000 units of a player are there, 100,000 at most for each, and they are drawn up to about 900 units away; `count` and `nearest` see only them. What a rule removed or changed stays so, also when the player comes back. Numbers are about right, not exact. Put `fog` at 900 or less. In the style `real` the ground further away takes the color of what was scattered there, so a forest shows no edge.
- `"view": "behind"` turns the camera with the player; `camera` is then how far to the side, up and behind. `"eyes"` sees what the player sees. Without `view` it always looks from the same side.
- `ahead(me, 8)` walks where `turn` points. `height(x, z)` is how high the ground is there, or `()` beside it.
- A lake is a wide `plane` with the pattern `water` and the body `trigger`, at the height you want.
- In the style `real`, `fog` is thicker in valleys, so hills stand out of it, and shadows of clouds move slowly over the land. Nothing needs to be set for it.
- Only what is in view is drawn, far things with fewer corners. So a large world costs no more than what you see of it.

## Shaping the land with strokes

```json
"land": { "shape": "hills 1200 14 1200 5", "color": "#6a7d4a", "body": "fixed", "shaped": "levels/ground.json" }
```

`levels/ground.json` is a list of strokes of a brush, and each works on what those before it left:

```json
[
{ "through": [[60, -90], [110, -130], [180, -140]], "wide": 90, "by": 40 },
{ "through": [[60, -90], [110, -130], [180, -140]], "wide": 50, "smooth": 1 },
{ "through": [[120, 0], [175, 0]], "wide": 90, "to": 0 }
]
```

- `through`: 1 to 200 places, x and z seen from the middle of the hills, with straight lines between them. `wide` is from side to side, 4 to 1000, 20 if you leave it out. The edges are soft.
- One of `by` (so much higher, below 0 lower), `to` (level, at this height seen from the middle of the hills: for a village, a field, a terrace) and `smooth` (0 to 1, takes away bumps).
- Strokes come after `heights` and level places, and before roads, rivers and ridges. Things at `[x, z]` stand on the new ground. It works on hills of every size. The list can also stand in the kind itself: `"shaped": [ ... ]`.
- `"where": "levels/woods.json"` at a `scatter`, or at one of the `layers` of hills, is a list of strokes too: `{ "through": [[20, -60], [90, -60]], "wide": 50 }` lets it grow there, `"much": 0.5` beside it half as dense, and `"much": 0` not at all. It grows nowhere else, or everywhere else if the first stroke takes away. Then `scatter` is how many there would be if all was painted, and a new stroke moves none of the others. On hills wider than 4096 the edges are as coarse as a 2048th of them.
- One stroke for each line: then two agents who add some can be merged. 5000 strokes in a list. `tests/valley` has both files.
- People paint them in the window: F2, then B. Keys 1 to 6 raise, lower, flatten, smooth, plant and clear, `[` and `]` change how wide the brush is, `-` and `=` how much it raises, Tab chooses what is planted, which needs a `scatter` in the level, and Z goes back. Each stroke is one more line in the files that `shaped` and `where` name; if they name none, the editor makes one.

## Roads, rivers and ridges

```json
"land": { "shape": "hills 1200 60 1200 7", "color": "#5d8a3a", "body": "fixed", "grass": 0.5,
  "roads": [{ "through": [[-500, 60], [-60, 40], [200, 60], [420, -40]], "wide": 6 }],
  "rivers": [{ "through": [[-300, -300], [0, 0], [120, 420]], "wide": 10, "deep": 2.5 }],
  "ridges": [{ "through": [[150, -250], [460, -260]], "high": 45, "wide": 160 }] },
"brook": { "shape": "river", "color": "#2f6f8f", "pattern": "water", "rough": 0.1, "body": "trigger", "liquid": 2 }
```

- `through`: 2 to 50 places, each x and z seen from the middle of the hills. The line goes smoothly through all of them. A kind of hills can have 30 lines, on hills of every size.
- A road is level from side to side, goes evenly up and down, and cuts into the hills or lies on a dam. `"worn": "#8a7350"` on the hills is the color of their roads. Cars and `height` need nothing more. Nothing is scattered on roads and in rivers, and no grass grows there.
- A river runs down from its higher end, in a bed of its own that never rises. Draw it along a valley: where the land goes up again, it cuts a gorge. The shape `river` is the water of all rivers: put that kind once where the hills are, `{ "kind": "brook", "at": [0, 0, 0] }`. `depth(me)` and things that swim know it. A river without it is dry. Only one kind of hills in a game can have water in its rivers.
- `route` takes the shortest way, not the road, and wades through a river. Who must stay dry goes to the crossing first: `route(me, 0, height(0, 0), 0, 3)`.
- A road crosses a river on a dam. For a bridge, end one road at the bank, begin another on the other side, and lay a box between them.
- A ridge is so much higher than the land was, and ends softly. Below 0, `high` makes a valley. Steeper than `high` a third of `wide`, nobody can walk up.
- Rivers start from the land with its ridges, and roads from both. A road that begins on another one joins it evenly.

## Levels in several files

```json
"wild": [
  { "kind": "land", "at": [0, 0, 0] },
  { "file": "levels/village.json", "at": [120, -40] },
  { "file": "levels/village.json", "at": [-300, 80], "turn": 90 }
]
```

- `levels/village.json` holds a list as in a level, `[{ "kind": "house", "at": [0, 1.5, 0] }, ...]`, seen from the middle of the village. All of it stands where `at` says, `turn` degrees around up. So one village can stand in many places, and several agents can each write their own file.
- With `"at": [x, z]` heights in the file count from the ground there, so put a level place of the hills there. Without `at` nothing moves. What has only `[x, z]` in the file stands on the hills.
- `scatter` works in a file too. Its `in` goes along, and its sides stay along x and z.
- `"near": 200` lets such a place come only when a player is closer than that to its `at`, and go when nobody is within a fifth more: `{ "file": "levels/village.json", "at": [120, -40], "near": 200 }`. A large world of many places then costs as much as those around the player. `near` is from 10 to 2000, at least as far as the farthest thing in the file, and best a little more than the fog hides. All of a place comes in one tick: 4,500 things take about 25 ms, so give what is larger several files. It works the same in a play, a rewind and a browser, as only positions count.
  - A place remembers: what was taken stays away, what was moved or got other fields is as it was. `start` rules run once, the first time. While it is away its things do not exist: no rules, `count` and `nearest` do not find them, and `tell` does not reach them. Keep in `g` what the rest of the game has to know.
  - What is limp, joined to something, or still near a player stays until that is over; what is joined for good never goes. For what goes time stands still: `after`, `ready`, `effect` and `glide` go on when it is back. While there is no player, like between a fall and the next try, nothing comes or goes. What was carried away goes with the player, but is put down with its place: leave it far from there and it is only back when the place is. What rules made there does not belong to the place and stays.
  - The hills, and the kind that the camera follows, belong into the level itself. `scatter` on hills wider than 4096 comes and goes by itself and does not ask for `near`. Bounced light in the style `real` knows only what is in the level itself; lamps of a place still shine.
  - The words at the end of a play say which places are there. `tests/valley` has two villages of one file.
- A file can name others, up to 4 deep. `check` says the file and the place in it. The editor (F2) shows these things, but changes only those of game.json.
- People change a level with F2 in the window; B there is the brush for hills, see above. Enter there types a value for what is chosen: `color #ff8800`, `size 1.5`, `health 5` for a field, and `kind glow 0.5` for all of its kind. `kind emits.many 50` and `kind parts.0.color #333333` reach what is inside. Control and a click choose several at once. Each goes into game.json as a few changed letters, and Z goes back.
