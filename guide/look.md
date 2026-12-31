# How a game looks

All of this is optional. To see it, film a play and open the picture:

`smolengine play <folder> win --film out.png` saves six moments side by side, each with its tick.
`--at 30,45,60` picks the ticks (not seconds; up to 12; a single one is drawn larger). `--labels` puts a box and a name around everything, also around things that have no shape (the nearest 300).

## The scene: `look` in game.json

```json
"look": { "camera": [0, 4, 14], "follow": "player", "sun": [-1, 2, 1], "sky": "#1b2233", "fog": 40 }
```

- `camera` is where the camera is, seen from what it follows. It always looks straight at that thing. `[0, 4, 14]` is in front and a little above; `[0, 20, 1]` looks down; `[14, 4, 0]` looks from the right.
- `follow` names the kind to follow; the first thing of that kind counts. Without it, the camera follows the first `character`. If there is nothing to follow, it shows the whole level from the same side and stays still.
- To steer the camera from the rules, follow a kind without a shape and move it:

```
fn eye_tick(g, me) {
  let p = nearest(me, "player");
  if p != () { me.x += (p.x - me.x) * 0.1; me.y = 2.0; }
}
```

- `sun` is where the light comes from. `sky` is also the color of the light in shadows, so a dark sky makes a dark game.
- `fog`: things that far away are mostly hidden. 0, the default, is none.

## Each kind

| Setting | Values | What it does |
|---|---|---|
| `color` | `"#ff8a3d"` | gray without it |
| `rough` | 0 to 1, default 0.7 | 0.1 is polished, 1 is chalk |
| `metal` | 0 to 1, default 0 | mirrors the sky in its own color |
| `pattern` | `"bricks"`, `"checks"`, `"stripes"` | drawn on the shape, in the same size on small and large things |
| `glow` | 0 to 100, default 0 | shines by itself with a halo; 2 is a lamp. It does not light other things |
| `light` | 0 to 100, default 0 | lights things up to this far away, in its color. The 16 nearest to what the camera follows count; they throw no shadows |

## Models

`"model": "assets/ship.glb"` in a kind draws that file instead of the shape. The shape is still needed: the model is made as large as fits into it, standing on its bottom, and others touch the shape, not the model. `check` says when the two differ much, and which box would fit.

`color` multiplies the colors of the model. Only what is in the one file counts: triangles with plain colors. Pictures on the model and its animations are left out, and a compressed file is a mistake. Models count for the triangle budget. No game needs them.

## Text on the screen: `hud`

`{ "text": "{score} / {need}", "at": "top left" }` with the names of `game` fields in `{ }`. Places: `top left`, `top`, `top right`, `left`, `center`, `right`, `bottom left`, `bottom`, `bottom right`. Texts in the same place go below each other. Long texts are not wrapped: one of the six moments is about 38 letters wide. Plain English letters, digits and signs only.

- A bar: `{ "text": "health", "bar": "health", "of": 5, "at": "top right" }` is full when the `game` field `health` is 5, and red when little is left.
- A button: `{ "text": "Jump", "button": "jump", "at": "bottom right" }`. A click on it holds the control `jump`, so rules, plays and `find` treat it like the key.

## Limits

`"budget": { "draws": 100, "triangles": 200000, "script": 50000 }` in game.json limits one tick: kinds drawn, triangles, and script steps. Over it, `play` stops and fails.
