# Large worlds

```json
{
  "smolengine": 1,
  "name": "Ranger",
  "controls": { "forward": ["W", "Up"], "back": ["S", "Down"], "left": ["A", "Left"], "right": ["D", "Right"], "jump": "Space" },
  "look": { "view": "behind", "camera": [0, 4, 11], "sky": "#8fc0e8", "fog": 420, "sun": [-2, 1.6, 1], "style": "real" },
  "kinds": {
    "land": { "shape": "hills 900 60 900 7 0 0 18", "color": "#5d8a3a", "body": "fixed" },
    "ranger": { "shape": "capsule .4 1.7", "color": "#d8553a", "body": "character" },
    "pine": { "shape": "cylinder .35 9", "color": "#3c6b35", "body": "fixed",
      "parts": [{ "shape": "cylinder .3 3", "at": [0, -3, 0], "color": "#6a4a30" }, { "shape": "cone 2.4 4", "pattern": "leaves", "at": [0, -0.5, 0] },
        { "shape": "cone 1.9 3.4", "pattern": "leaves", "at": [0, 1.4, 0] }, { "shape": "cone 1.3 2.8", "pattern": "leaves", "at": [0, 3.1, 0] }] },
    "stone": { "shape": "rock 2.4 1.6 2", "color": "#8a8580", "body": "fixed" }
  },
  "levels": {
    "wild": [
      { "kind": "land", "at": [0, 0, 0] },
      { "kind": "ranger", "at": [0, 0], "turn": 20 },
      { "kind": "stone", "at": [6, 9] },
      { "kind": "pine", "scatter": 3000, "apart": 4, "size": [0.7, 1.4] },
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

- `hills <width> <height> <depth> <seed>` is ground, up to 40960 wide. Another seed gives other hills. Level places for houses can follow, each as x, z and radius: `0 0 18`. It reaches half its height up and down from its `at`. Grass, bare earth and rock come by themselves.
- `"at": [x, z]` with two numbers stands on the hills. What is `fixed` reaches a little into the ground.
- `scatter` puts many things on the hills, turned at random: never closer than `apart`, never where it is too steep to walk, and never on level places. Optional: `in` `[x, z, x, z]` from corner to corner, `size` (a number, or from and to), `high` (from and to: the height of the ground, for trees only in valleys), `seed`. All levels together hold 100,000 things; those with the body `fixed` or `none` and no tick rule cost almost no time.
- Hills wider than 4096 are worked out only where somebody is. They must be `fixed`, at `[0, height, 0]`, not turned, and the only hills of the game. There each `scatter` can be up to 20,000,000, for the bodies `fixed` and `none`, without start and tick rules (touch rules work). Those within about 1,000 units of a player are there, 100,000 at most for each, and they are drawn up to about 900 units away; `count` and `nearest` see only them. What a rule removed or changed stays so, also when the player comes back. Numbers are about right, not exact. Put `fog` at 900 or less. In the style `real` the ground further away takes the color of what was scattered there, so a forest shows no edge.
- `"view": "behind"` turns the camera with the player; `camera` is then how far to the side, up and behind. `"eyes"` sees what the player sees. Without `view` it always looks from the same side.
- `ahead(me, 8)` walks where `turn` points. `height(x, z)` is how high the ground is there, or `()` beside it.
- Water is a wide `plane` with the pattern `water` and the body `trigger`, at the height you want.
- In the style `real`, `fog` is thicker in valleys, so hills stand out of it, and shadows of clouds move slowly over the land. Nothing needs to be set for it.
- Only what is in view is drawn, far things with fewer corners. So a large world costs no more than what you see of it.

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
- A file can name others, up to 4 deep. `check` says the file and the place in it. The editor (F2) shows these things, but changes only those of game.json.
