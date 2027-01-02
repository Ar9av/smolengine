# How a game looks

To see it, film a play and open the picture:

`smolengine play <folder> win --film out.png` saves six moments side by side, each with its tick.
`--at 30,45,60` picks the ticks (not seconds; up to 12; a single one is drawn larger). `--labels` puts a box and a name around everything, also around things that have no shape (the nearest 300).

## A scene that looks good

```json
{
  "smolengine": 1, "name": "Night Camp",
  "controls": { "left": ["A", "Left"], "right": ["D", "Right"], "up": ["W", "Up"], "down": ["S", "Down"] },
  "game": { "wood": 3, "warm": 1.0 },
  "look": { "camera": [0, 9, 9], "follow": "player", "sky": "#0c1228", "sunlight": "#3a4a78", "sun": [-1, 1.5, 0.6] },
  "kinds": {
    "ground": { "shape": "box 70 1 70", "color": "#3f5a3a", "pattern": "grass", "rough": 1, "body": "fixed" },
    "path": { "shape": "box 3 1 30", "color": "#8a7a66", "pattern": "cobbles", "body": "fixed" },
    "tree": { "shape": "cylinder .35 4", "body": "fixed", "color": "#2f5b3c", "parts": [
      { "shape": "cylinder .22 1.4", "at": [0, -1.3, 0], "color": "#5a4030" },
      { "shape": "cone 1.4 1.8", "at": [0, 0, 0] }, { "shape": "cone 1.1 1.6", "at": [0, 0.9, 0] }, { "shape": "cone .8 1.4", "at": [0, 1.8, 0] }] },
    "stone": { "shape": "rock 1.2 .8 1", "body": "fixed", "color": "#8a8494", "pattern": "grain" },
    "tent": { "shape": "box 3 2 3.4", "body": "fixed", "color": "#c8683c", "parts": [
      { "shape": "roof 3.4 2 3", "turn": 90 }, { "shape": "roof .2 1.5 1.4", "at": [0, -0.2, 1.65], "turn": 90, "color": "#ffd9a0", "glow": 0.8 }] },
    "fire": { "shape": "cylinder .5 .5", "body": "fixed", "color": "#ff9a3c", "glow": 3, "light": 9, "bright": 1.6, "parts": [
      { "shape": "cylinder .08 1", "at": [0, -0.15, 0], "turn": [90, 40, 0], "color": "#4a3428", "glow": 0 },
      { "shape": "cylinder .08 1", "at": [0, -0.15, 0], "turn": [90, -40, 0], "color": "#4a3428", "glow": 0 },
      { "shape": "cone .28 .8", "at": [0, 0.3, 0] }] },
    "zone": { "shape": "ring 1.6 .12", "body": "trigger", "color": "#ffd77a", "glow": 1 },
    "player": { "shape": "capsule .4 1.6", "body": "character", "color": "#4f9fe0", "parts": [
      { "shape": "cylinder .36 .8", "at": [0, -0.2, 0] }, { "shape": "sphere .3", "at": [0, 0.4, 0], "color": "#f2c9a4" },
      { "shape": "dome .33", "at": [0, 0.62, 0], "color": "#d8453a" }, { "shape": "sphere .05", "at": [-0.1, 0.42, 0.28], "color": "#101018", "copies": 2, "step": [0.2, 0, 0] }] }
  },
  "levels": { "camp": [
    { "kind": "ground", "at": [0, -0.5, 0] }, { "kind": "path", "at": [0, -0.48, 0] },
    { "kind": "tree", "at": [-5, 2, -4] }, { "kind": "tree", "at": [5.5, 2, -5], "size": 1.3 }, { "kind": "tree", "at": [7, 2, 1], "color": "#3d6b3a" },
    { "kind": "stone", "at": [-2, 0.3, -3] }, { "kind": "stone", "at": [4.5, 0.3, 1.6], "turn": 110, "size": 1.4 },
    { "kind": "tent", "at": [-4, 1, 0], "turn": 60 }, { "kind": "fire", "at": [2.5, 0.25, -1] },
    { "kind": "zone", "at": [2.5, 0.05, -1] }, { "kind": "player", "at": [0, 0.8, 1.5] }
  ] },
  "hud": [
    { "text": "wood {wood}", "at": "top left", "color": "#ffd890" },
    { "text": "warm", "bar": "warm", "of": 1, "at": "top right" }
  ],
  "end": { "won": "Good morning", "lost": "Too cold" }
}
```

For a scene that looks close to real, `"style": "real"` in `look` gives a sky with clouds, light and colors as on film, darker corners, worn surfaces, moving waves, light that bounces, and mirrors. `games/pier` is one to copy. It wants:

- A camera low enough to see the horizon, like `[2, 2, 5]`, things far away such as hills, and `fog` around 300 for the air between.
- Sun from the side and low, `[-3, 2, -1]`, a little warm, `#ffe2bd`, and a clear blue `sky`, `#6fa3d8`.
- Colors of real materials, duller than in a toy: wood `#a07a55`, stone `#8d8a84`, grass `#4f6340`. `rough` 0.8 to 1 for wood, stone and earth; 0.1 to 0.3 only for what is wet, glazed or polished.
- By night it is darker than the toy style: `sunlight` around `#5a6fb0`. A `sky` as dark as `#0c1228` has stars.
- Sunlight comes back from everything that never moves (`fixed`, `none`, and wide triggers such as water) in its color: a red wall makes its shadow side and the floor beside it red. So paint walls and floors in the colors that the room should have.
- A closed room is dark, as it should be: give it a lamp (`light`), or leave a side open. Walls thinner than 0.5 can let a little light through.
- Light bounces off all that never moves (`fixed`, and hills), in the color that one sees there, with `layers`, `material` and `texture`. So a red wall tints the white one opposite, and one lamp lights a whole room, also above its shade. The sun does this, and every `light` and `glow` whose body is `fixed`, `none`, `trigger` or `moving`. Rules may dim it, flicker it, change its color, switch it off or remove it: what bounces follows at once. Only while it is away from where it stood at the start of the level does it light just what it shines on, like a lamp that somebody carries.
- `rough` below 0.3 mirrors: water, tiles, metal, a polished floor. What is on the screen is mirrored as it is. The rest comes from up to 8 pictures of the level from its start, without what moves, made near what mirrors: a few large mirrors look better than many small ones. Nothing to do for it.
- With `fog` and a low sun, light falls in stripes between trees and walls, best seen toward the sun.
- It ends like a film: a wide halo around what glows, darker corners, cool shadows and warm light. So choose colors without that, and judge them in a film.
- Textures (below) on what is close to the camera. They do more than anything else.

What makes the difference:

- A floor with a pattern that goes past the edges of the picture, and things around the place where one plays.
- Everything that matters is made of 3 to 8 `parts` in 2 or 3 colors. What one plays is bright and at least a tenth of the picture high, but a game in one room shows the whole room: follow a kind with `"body": "none"` in its middle.
- Danger and progress shown at the thing itself, with a ring or a color, not only as text. Danger is red or orange; blue and white read as safe.
- Nothing plain and large: floors, walls, ice, sand and stone get a pattern. Rocks, icebergs and rubble are 2 or 3 `rock` parts of different sizes, not cones and boxes. Tiles with corners are one `prism`, not crossed boxes.
- Things of one kind next to each other look stamped. Give each another `turn` (for a `prism 6`, steps of 60) and a slightly different `color`.
- Nothing tall between the camera and the place where the player starts, and nothing important behind the texts at the top.
- At night: a dark blue `sky`, `sunlight` around `#3a4a78` so that nothing gets lost, and warm lights that overlap. Orange light, `#ffb060`, on stone that is a little red or violet, `#8a7884`, looks warm; yellow light on brown or gray stone looks like mud. By day leave `sunlight` alone.
- From a high camera one sees the tops. A lamp's cap must be narrower than its bulb, and a hat narrower than the shoulders; put faces high and toward the camera. A body is wider at the bottom, a head clearly smaller, each in its own color.
- `glow` over 0.4 takes away the shading, so only small parts such as eyes, bulbs and windows get more.
- One hint at the `bottom`, in one line, not a stack of them. Empty its text once the player has done it.
- Look at one moment large with `--at` before it is finished: can you tell at once what each thing is?

## The scene: `look` in game.json

- `camera` is where the camera is, seen from what it follows. It always looks straight at that thing. `[0, 4, 14]` is in front and a little above; `[0, 20, 1]` looks down; `[14, 4, 0]` looks from the right.
- `follow` names the kind to follow; the first thing of that kind counts. Without it, the camera follows the first `character`. If there is nothing to follow, it shows the whole level from the same side and stays still. To steer the camera, follow a kind with `"body": "none"` and move it:

```
fn eye_tick(g, me) {
  let p = nearest(me, "player");
  if p != () { me.x += (p.x - me.x) * 0.1; me.y = 2.0; }
}
```

- `style` is `toy`, the default, or `real`.
- `sun` is where the sunlight comes from, `sunlight` its color and strength: `#000000` is none. `sky` is also the color of the light in shadows.
- `fog`: things that far away are mostly hidden. 0, the default, is none.
- The film in the camera: `exposure` is how bright, 0 to 16, `contrast` and `saturation` 0 to 2, all 1 by default. `tint` is the color of a glass before it, `#ffffff` by default. `"saturation": 0` is black and white; `"exposure": 1.3, "contrast": 1.2, "tint": "#ffe8c8"` is a hot afternoon.
- `focus` is how far from the camera things are sharp; what is nearer or further away is blurred, more so the nearer the focus is: 3 for a talk, 10 for a yard. 0, the default, is sharp everywhere. Only with `"style": "real"`.
- `weather` is `rain` or `snow`. It stops at roofs and at the ground. It looks right with a gray `sky`, `#7f8a94`, and weak `sunlight`, `#7a7f86`.

Rules change it: `look("sky", "#ffb070", 3)` takes 3 seconds, `look("fog", 30)` happens at once, `look("sunlight", "#ffd9b0", 3)` lets the sun rise, `look("saturation", 0.2, 1)` shows that someone is nearly dead, and `look("focus", 3, 0.5)` turns to who talks. `exposure`, `contrast` and `tint` change the same way. A level starts with the looks of game.json again.

## Each kind

| Setting | Values | What it does |
|---|---|---|
| `color` | `"#ff8a3d"` | gray without it |
| `glow` | 0 to 100, default 0 | shines by itself with a halo; 1 is a lit window, 3 a lamp. In the style `real` it also lights what is near, where it is large or bright. Elsewhere, and for a clear pool of light, add `light` |
| `light` | 0 to 100, default 0 | lights things up to this far away, in its color. 200 in view can shine at once. From the 160th on, counted from what the camera follows, they get fainter, so none comes or goes at once. Each costs time only where it reaches, so give many lamps a short reach, 4 to 12. With `"shadows": true` beside it, everything that is not see-through throws shadows in its light: for the 4 nearest such lamps, as it costs time. Hills throw none |
| `beam` | 1 to 170 degrees | beside `light`: it shines only where the thing looks, which is toward +z and turns with it, in a cone this wide with a soft edge: car 45, stage 30, torch 35. The light comes from the first of the `parts` that glows, and `turn` in that part points it elsewhere: `[90, 0, 0]` is down. Each of its `copies`, up to 8, is a lamp of its own. In the style `real` with `fog` one sees the cone in the air |
| `bright` | 0 to 20, default 1 | how strong that light is |
| `size` | 0 to 100, default 1 | drawn that much larger; what others touch stays |
| `opacity` | 0 to 1, default 1 | 0.5 is like colored glass, 0 cannot be seen |
| `arc` | 0 to 1, default 1 | how far its rings go around: 0.25 is a quarter |
| `pattern` | `bricks`, `cobbles`, `planks`, `tiles`, `shingles`, `grass`, `water`, `grain`, `cracks`, `leaves`, `checks`, `stripes` | drawn on the shape, in the same size on small and large things. Water moves. `tiles` lie on floors, `shingles` on roofs. `grain` is for snow, ice, sand and stone; `cracks` for what is about to break. `leaves` make rocks, cones and spheres into clipped hedges and bushes, ragged and moved by the wind; for trees take the plants below. In the style `real`, `bricks`, `cobbles`, `planks`, `tiles` and `shingles` have relief: each block leans a little, with worn edges and dull joints. Light from the side shows it best: a low `sun`, or a lamp near the wall |
| `texture` | `"assets/wood.png"` | a picture instead of a pattern, see below |
| `rough` | 0 to 1, default 0.7 | 0.1 is polished, 1 is chalk |
| `metal` | 0 to 1, default 0 | mirrors the sky in its own color, and in the style `real` what is around it |
| `layers` | a list | moss, snow, rust or sand over all of that, see below |
| `material` | a name | a look of your own that many kinds share, see below |

A level can give one thing its own first seven. Rules read and set them too: `me.color = "#ff5a5a"; me.glow = 3; me.opacity -= 0.02; me.arc = me.fill;`

`parts` draws many shapes as one thing that moves and turns together. Each has a `shape`, and may have `at` (from the centre of the thing), `turn` (degrees, or `[x, y, z]`), `color`, `glow`, `pattern`, `texture`, `rough`, `metal`, `layers`, `material`, and `copies` with a `step` between them: windows, stairs, a fence. `at` is the middle of every shape, also of a dome, which is as high as its radius: on a `cylinder .5 .6` at 0, a `dome .5` sits at 0.3 + 0.25 = 0.55. A part without a color or glow has that of the thing, so rules can change just those. The light of the thing sits in its first part that glows. `ring <radius> <width>` lies flat; `"turn": [90, 0, 0]` stands it up. `rock` fills the box of its three sizes, and other sizes give another stone. A corner of a `prism` points at the viewer; `prism 6` with radius 1 is 1.73 wide from side to side.

A car with two headlights, and red lights that only glow (only the first part that glows shines):

```json
"car": {
  "shape": "box 1.8 .6 4", "body": "dynamic", "color": "#ffe9c0", "light": 34, "beam": 44, "bright": 2, "shadows": true,
  "parts": [
    { "shape": "sphere .13", "at": [-0.6, 0, 2], "glow": 4, "copies": 2, "step": [1.2, 0, 0] },
    { "shape": "box 1.8 .5 4", "color": "#d8402a" },
    { "shape": "box .3 .12 .05", "at": [-0.6, 0.05, -2], "color": "#ff2020", "glow": 1, "copies": 2, "step": [1.2, 0, 0] }
  ]
}
```

`turned` is a shape for what a potter or a wood turner makes: vases, columns, bells, barrels, bottles, chess pieces, lamp posts. After the word come 2 to 16 places along its side, each a radius and a height, from the bottom up: `"shape": "turned .3 0 .5 .4 .2 1.2"` is a vase, 0.3 wide at its foot, 0.5 at its belly and 0.2 at the top, 1.2 high. Only the differences of the heights count: `at` is its middle, as with every shape. Where the side bends by less than some 60 degrees it is round, otherwise it has an edge. Both ends are closed by a flat side, unless the radius there is 0. Up the outside and down the inside makes a bowl: `turned 0 0 .4 0 .8 .4 .74 .4 .36 .07 0 .05`. Others touch what a cloth around it would touch, so nothing lies in the bowl.

Plants are shapes with one number, their height: `pine 9`, `oak 7`, `birch 7`, `palm 7`, `bare 6` (a dead tree), `bush 1.2`, `fern .7`, `flower .5`. They have a trunk with branches and painted leaves, in the wind, with simpler forms far away. `color` is that of the leaves or petals: `#3d6139` for a pine, `#5d7f33` for an oak, `#8aa444` for a birch; trunk and stalks have their own. Others touch only the trunk, so one walks under the crown. Give what grows low the body `none`. Near ones have up to 1600 triangles; a wood of thousands wants `"budget": {"triangles": 2000000}`. Scatter two or three kinds in several sizes, with ferns and flowers between them (`guide world`). As a part, a plant is a look for any body.

A `rock` looks worn and uneven, and each size is another one. Others touch its simple form, which is as large. Each has 432 triangles, so mind the limit with hundreds of them.

Rules cannot change a pattern. When ice breaks, put another kind in its place: `create("cracked", me.x, me.y, me.z); remove(me);`

## Layers and materials

`layers` lie on a kind or a part, each over those before it. This is how one rock gets moss, a roof snow, and a mountain its beach, cliffs and peak:

```json
"materials": {
  "mossy": { "color": "#8a867e", "pattern": "grain", "rough": 0.9, "layers": [{ "color": "#4d6b2c", "pattern": "grass", "rough": 1, "steep": [0, 48] }] },
  "rusty": { "color": "#9aa2a8", "metal": 1, "rough": 0.25, "layers": [{ "color": "#7a3b18", "pattern": "grain", "rough": 1, "spots": [0.7, 0.45] }] },
  "lava": { "color": "#2a2320", "pattern": "grain", "rough": 1, "layers": [{ "color": "#ff5a10", "pattern": "cracks", "glow": 2, "spots": [0.9, 0.5] }] }
},
"kinds": {
  "land": { "shape": "hills 1800 260 1800 4", "body": "fixed", "color": "#4f6340", "grass": 0.5, "layers": [
    { "color": "#d9c48f", "pattern": "grain", "rough": 1, "high": [-50, 6] },
    { "color": "#77706a", "pattern": "cracks", "rough": 0.95, "steep": [38, 90], "high": [60, 400], "soft": 12 },
    { "color": "#eef3f8", "pattern": "grain", "high": [125, 400], "steep": [0, 44], "soft": 9 }] },
  "rock": { "shape": "rock 3 2 2.5", "body": "fixed", "material": "mossy" },
  "red": { "shape": "rock 2 2 2", "body": "fixed", "material": "mossy", "color": "#a06050" }
}
```

- What a layer is: `color`, `pattern` (not `leaves`) or `texture`, `rough`, `metal`, `glow`. Without more it covers everything.
- Where it is: `steep` `[from, to]` in degrees (0 faces up, 90 is a wall, 180 a ceiling), `high` `[from, to]` in the height of the world, `spots` `[size, part]` (how large they are, and how much of everything they cover, 0 to 1), and on hills `where`, a grey picture of all of them or strokes of a brush, as for `scatter`. Where there are several, all must be true. `soft` is over how many units `high` fades, 1 if you leave it out. Edges are ragged by themselves.
- `moves` `[x, z]` is how far it drifts in a second: sand over a street, lava.
- Up to 4 on one surface and 16 in a game; the same list on many kinds counts once. They cost time only where they are seen.
- `grass` does not grow where a layer covers the ground. Nothing else changes: rules do not know layers.
- `materials` stand beside `kinds`. One holds `color`, `glow`, `pattern`, `texture`, `rough`, `metal` and `layers`. What the kind or the part says itself counts more.

## Smoke, fire, grass

- `"emits": "smoke"` in a kind: also `fire`, `sparks`, `dust`, `spray` (a fountain), `mist` (lies still, some 3 units around), `embers` (glow and drift up) and `leaves` (fall some 5 units down, so put them in the crown of a tree). Then a size and a color if you like: `"smoke 2 #333333"`. A list gives several: `"emits": ["fire", "smoke .8", "sparks"]`. Give a fire `light` and orange `color` too. It follows the thing and leaves a trail behind it when it moves. A rule turns it down with `me.size`, and off with `me.size = 0`.
- Your own: `{ "like": "smoke", "many": 60, "life": 2, "size": [0.2, 1.5], "color": ["#ffd070", "#501808"] }` begins as the form that it is like, and changes what you name. `many` are there at once (up to 400, and 3000 in a picture), each for `life` seconds. `size` and `color` have one value, or one for the beginning and one for the end. `up` and `side` are speeds, `falls` is gravity, `slows` how much air holds it back (0 to 5 or so), `wide` how far from the middle it begins, `sways` how far it drifts, `spins` how often it circles each second, `glow` and `opacity` as in a kind. `look` is `ball`, `smoke`, `leaf` or `streak`, which is long where it flies: for sparks, rain and water.
- `"ahead": true` sends it where the thing looks instead of up: a jet, a hose, a muzzle. `"lands": true` keeps it on the ground below, up to 30 units down. `"once": true` lets all of it out when the thing comes, and never again:

```json
"bang": { "body": "none", "emits": [
  { "like": "fire", "many": 60, "life": 0.9, "up": 5, "side": 6, "slows": 3, "size": [0.5, 1.4], "once": true },
  { "like": "sparks", "many": 150, "up": 9, "side": 8, "falls": 12, "look": "streak", "once": true, "lands": true }] }
```

  `let b = create("bang", me.x, me.y, me.z); after(b, 2, "gone");` with `fn bang_gone(g, me) { remove(me); }` clears it away.
- To let smoke come out of a chimney or dust from a wheel, put a kind there that has only `"body": "none"` and `emits`.
- `"grass": 0.5` on a `fixed` kind whose shape is `hills`, a `box` or a `plane`: grass half a unit high near the camera, in the color of the ground, moved by wind. In the style `real` it reaches 70 units far, gets thinner on the way, and takes up to about 130000 triangles of the budget. Other boxes, such as roads and floors, stay free of it, and so do steep hills. Nothing touches it.
- Who swims under a `liquid` sees only its color after some 20 units.

All of it is only drawn: rules cannot ask about it, and it never changes how a game ends.

## Textures

`"texture": "assets/wood.png"` covers a kind or a part with a picture, one meter wide, over and over. All that can be said about a surface:

`"texture": { "color": "assets/wood.png", "normal": "assets/wood_normal.png", "rough": "assets/wood_rough.png", "size": 2 }`

- `normal` gives it relief (the kind for OpenGL, where green is up), `rough` says where it is dull (bright) and where it shines (dark). `size` is how many meters wide the picture is.
- Letters in a picture can be mirrored on some sides of a box.
- `export --web` and `share` make pictures smaller by themselves, up to 512 x 512, also those inside a `.glb`.
- `.png` or `.jpg`, up to 2048 pixels, up to 16 textures in a game. They are drawn with 1024 pixels, or 512 when there are more than 8. The heights of hills need `.png`.
- `color` multiplies the picture, and `rough` and `metal` its numbers.
- Poly Haven and ambientCG have photographed surfaces that anybody may use. Ask before you download.
- A picture is too large for a link: `share` says so, and `export <game> <folder> --web` makes a page instead.

## Models

`"model": "assets/ship.glb"` in a kind draws that file instead of the shape. The shape is still needed: the model is made as large as fits into it, standing on its bottom, and others touch the shape, not the model. `check` says when the two differ much, and which box would fit.

`color` multiplies the colors of the model. Only what is in the one file counts: triangles, colors, and PNG or JPEG pictures for color, relief, roughness and metal. Models packed with meshopt are read, those with Draco are a mistake. No game needs them.

A model can be fine: up to 1,500,000 corners and a file of 100 MB, and 3,000,000 corners in all of a game. A browser takes up to 500,000 and 1,000,000, and `check` says when a game has more. When it is read, the engine makes simpler versions of each, which keep its edges, materials and bones, and draws the one that is at most one pixel off: so a hundred statues of 40,000 triangles are no problem (`tests/fine`). That takes about 0.3 s for a model of 400,000 triangles, and 3 s for the largest. Crowns made of thousands of loose leaves stay whole until they are tiny, so plants of the engine are cheaper.

## Figures that move

A `.glb` with movements (bones, or parts that move) stands, walks, runs and jumps by itself. `games/stroll` is one to copy, and its `assets/figure.glb` may go into any game:

```json
"player": { "shape": "capsule .3 1.8", "model": "assets/figure.glb", "moves": { "wave": "Wave", "fall": "Fall" }, "body": "character" }
```

- The engine picks `idle`, `walk` and `run` by the speed of the thing, and `air` for a `character` without ground, and blends between them. The feet keep step with the ground at any speed, and find stairs, slopes and hills near the camera if their bones have `foot` in their names. It finds the movements by their names in the file; `check` says which ones it took and lists the others.
- `smolengine look assets/figure.glb out.png` shows every movement in a file, each with its name and how long it takes: look before you choose. `smolengine look assets/figure.glb assets/library.glb out.png` shows those of a library on your figure.
- `moves` names more of them, or better ones: `"moves": { "run": "Sprint_Loop", "hit": "Sword_Attack" }`.
- `"clips": "assets/library.glb"` beside `model` takes the movements of another file instead of its own: one library for all figures. Bones are matched by their names, as Unreal, Mixamo and Blender write them (`upperarm_l`, `mixamorig:LeftArm` and `Arm.L` are one). Turns come from that file and lengths from the model, so others can be taller or have longer arms; `check` names the bones without a partner, which stay as they are. Both must look toward +z. Hands do not reach for the exact same place, and fingers only move if both have them.
- `act(me, "wave")` plays one once. `act(me, "fall", true)` stays as it ends, until the next `act`. Like `flash`, it is only to be seen. While the thing walks, only the body above its legs plays it, and the legs walk on. What needs the legs, like falling or a roll, is played with them anyway; `"kick": { "move": "Kick", "whole": true }` in `moves` says so for others, and `false` the opposite.
- `"moves": { "slash": { "move": "Sword_Attack", "at": 0.45 } }` runs `fn player_slash(g, me)` when the movement that `act(me, "slash")` began is 0.45 seconds old. There the sword hits, so there belongs what it does: a sound, or `near(me, "goblin", 1.5)`. This is the same in every play. If another `act` comes before that, it never runs; the same `act` again changes nothing until the movement is over. `"at": { "step": [0.2, 0.7], "hit": 0.45 }` runs `player_step` twice and `player_hit` once, up to 32 in all.
- `"roll": { "move": "Roll", "root": true }` moves the thing as the movement goes in its file: a roll, a lunge, a step back. `"root": 2.6` makes that 2.6 units. It goes toward `turn`, walls stop it, and the speed that rules set waits until it is over.
- `"steps": [{ "move": "Walk", "ahead": 1.4 }, { "move": "Side_L", "left": 1.2 }, { "move": "Jog_Diagonal", "ahead": 2, "right": 2 }]` in `moves` is instead of `walk`, `run`, `back`, `left` and `right`: up to 24 movements, each with the speed (`ahead`, `back`, `left`, `right`) for which it is the right one. Between them it blends. Without any `back` it walks backward in those that it has.
- Movements can go over the others, up to 8 of a kind, each in a place of its own, so that several are seen at once: `"hail": { "move": "Wave", "only": "right arm" }` is seen there only. `only` takes `left arm`, `right arm`, `arms`, `legs`, `head`, `chest`, `upper body`, a bone, or a list of them, each with all that hangs on it. `"adds": true` adds what the movement changes, from its first frame on, to whatever is there. `"loop": true` lets it go on.
- Breathing, leaning and recoil need no file: `turns` says how far parts of the body turn, in degrees, `[down, left, right]`, below 0 the other way, either as keys `[seconds, degrees]` or as it stays:

```
"moves": {
  "recoil": { "turns": { "right arm": [[0.04, [-25, 0, 0]], [0.25, [0, 0, 0]]], "chest": [[0.05, [-8, 0, 0]], [0.3, [0, 0, 0]]] } },
  "breathe": { "turns": { "chest": [[1.2, [-3, 0, 0]], [2.8, [0, 0, 0]]] }, "loop": true },
  "lean": { "turns": { "waist": [0, 0, 14] } } }
```

- `act(me, "recoil")` plays it once. What loops or stays goes on until `act(me, "breathe", 0)`. Any other number is how much of it is seen: `act(me, "lean", 0.5)`, and `-0.5` leans to the left. It may be said on every tick. `tests/fighters` in the repository of the engine has all of these.
- A kind can have other movements when it crouches or is armed: see Stances in `guide/move.md`.
- `reach(me, "hand", door)` takes a hand (`"hand"` is the right one, and `"left hand"`) to another thing and keeps it there, `reach(me, "hand", door, 0.7, 0, 0.1)` to a place as seen from it, like a handle, and `reach(me, "hand", x, y, z)` to a place in the world. `reach(me, "hand", ())` lets go. Nobody reaches what is far away or behind him. Only to be seen.
- `"carries": { "sword": "hand", "hat": { "on": "head", "at": [0, 0.15, 0], "turn": 0 } }` beside `moves` draws other kinds on it, in the size and color they have: up to 8, on `hand` (the right one), `left hand`, `head`, `back`, or a bone as the file calls it. In a hand the middle of the thing is in the fist, its top (+y) is at the thumb and its front (+z) at the fingers: build a sword upright and move it up with `at` until its handle is at the fist. `"second": [0, -0.3, 0]` puts the other hand on it too, at that place as seen from the thing. An arm is only as long as it is: `play` says when the hand does not get there, and how far away it stays. `carry(me, "sword", false)` puts it away, `carry(me, "sword")` takes it out again; `walker_start` is a good place for the first. Nothing touches it.
- `gaze(me, other)` turns the head, and the chest a little, toward a thing, as far as a neck can: call it once, and `gaze(me, ())` to look ahead again. Only to be seen too. The model needs a bone with `head` in its name.
- `face(me, "smile")` shows a face of the model, which Blender calls shape keys and others morph targets; `check` lists their names. `face(me, "smile", 0.5)` shows half of it, and `face(me, "open", 1, 0.4)` takes 0.4 seconds to get there (0.15 if you leave it out). Several are seen at once, each until you take it back with `face(me, "smile", 0)`. Only to be seen too. Movements can have faces of their own, and what a rule says counts more. Eyes close now and then by themselves if a name has `blink` in it. `figure.glb` has `blink`, `smile`, `open`, `sad` and `angry`. Who talks: `if me.talks > 0 { me.talks -= 1; if every(0.12) { face(me, "open", random(), 0.1); } }`, and `face(me, "open", 0)` at the end.
- `limp(me)` lets a figure fall down without strength, as it was moving: over edges, down stairs, thrown by `blast`. `limp(me, false)` gets it up where its hips lie, unless there is too little room above it. Both answer whether it is limp now. Until then `me.x` and `me.z` follow its hips, `me.y` is as high as if it stood on its lowest part, and speeds that rules set do nothing. It needs the body `"character"` or `"moving"`, a shape, and a model with bones. At most 20 are limp at once: for the next one it answers `false`, so let that one play a movement, like `act(me, "fall", true)`. What falls is as high as the shape and as wide as a slim person, so thick arms can reach into the floor. Others walk through it. In water it floats, and drifts along with the `flow` of a river.
- `limp(me, "left arm")` takes the strength out of one arm only, or the `"head"`: it hangs and swings while the rest goes on, until `limp(me, "left arm", false)`. How it swings is only to be seen.
- `limp(me, 0.5, "shield")` falls with half of the strength left, from 0 to 1, and with that it brings its arms, legs and head toward that movement, one of a file or one with `turns`. Without a name it tries to stay straight. Say it again to change the strength while it lies there.
- Who gets up takes 0.8 seconds for it and bends the knees on the way. He can walk at once.
- Some files have a movement twice: for walking choose the one that stays in its place. The one that goes away (often called `RM` or root motion) is for `root`.
- A figure looks toward `turn`. Who aims, or steps back from somebody, can walk in another direction than that: the legs turn or go backward, and the body looks ahead. If the file has `back`, `left` and `right` (found by names like `Walk_Left`, or named in `moves`), it takes those. Who only walks should turn: `if me.vx != 0 || me.vz != 0 { me.turn = atan(me.vx, me.vz).to_degrees(); }` It turns smoothly by itself.
- It is made as high as its shape, however far its arms reach: `capsule .3 1.8` is a grown person.
- `color` also changes skin and hair, so give neighbors light colors, like `#bcd8ff`.
- `export --web` and `share` leave out the movements that the game does not use, and pack the rest.
- Up to 256 bones, and 256 faces. Faces come only from the model itself, not from the file in `clips`.

## Text on the screen: `hud`

`{ "text": "{score} / {need}", "at": "top left", "color": "#ffd890" }` with the names of `game` fields in `{ }`. Each stands in its own dark box; an empty text has none. Places: `top left`, `top`, `top right`, `left`, `center`, `right`, `bottom left`, `bottom`, `bottom right`. Texts in the same place go below each other, and long ones are wrapped. Letters are those of English and of the languages around it (é ü ñ ß ø). `"when": "open"` shows a line only while the `game` field `open` is not false, 0 or empty.

- A bar: `{ "text": "health", "bar": "health", "of": 5, "at": "top right" }` is full when the `game` field `health` is 5, and red when little is left.
- A button: `{ "text": "Jump", "button": "jump", "at": "bottom right" }`. A click on it holds the control `jump`, so rules, plays and `find` treat it like the key. Phones get a stick and buttons by themselves.
- A picture: `{ "text": "{hearts}", "picture": "assets/heart.png", "size": 14, "at": "top left" }` stands before the text, or alone. `size` is its height, 10 if you leave it out, where a letter is 7. Corners can be see-through. Small ones, like 16 x 16, stay sharp, and larger ones are drawn with up to 256 x 256 pixels. Up to 100 different ones.
- A list: `{ "text": "- {each}", "each": "bag", "at": "right" }` has one line for each value of the `game` field `bag`, up to 20.
- A menu: lines with `"menu": "shop"` instead of `at` stand in a panel in the middle, but only while it is open. `menu("shop", true)` opens it and stops the game, `menu("shop")` lets the game go on behind it, `menu("")` closes it, and `menu()` is the name of the open one or `""`.

```json
"hud": [{ "text": "You have {gold} gold", "menu": "shop" },
  { "text": "A heart for 10", "button": "buy", "menu": "shop" }, { "text": "Leave", "button": "leave", "menu": "shop" }]
```

```rust
if pressed("buy") && menu() == "shop" && g.gold >= 10 { g.gold -= 10; g.hearts += 1; }
if pressed("leave") { menu(""); }
```

  While it stops the game, arrows or W and S choose, Enter or Space presses, and so do the mouse, a finger and a gamepad. In a play, `tap buy` does. Each press of one of its buttons lets one tick pass, in which your rules see it; then the game waits again until a rule closes the menu. `tick()` counts on meanwhile, but `after`, `glide` and movements wait. A new level closes it. Every button needs its control in `controls`.
- Settings: `{ "text": "Music", "slider": "music", "from": 0, "to": 1, "step": 0.1 }`, `{ "text": "Subtitles", "switch": "subtitles" }` and `{ "text": "Level", "choice": "level", "among": ["easy", "hard"] }` let the player change a `game` field: with the mouse, a finger, keys or a gamepad. Rules only read it. In a play `set music 0.5` does it. In a menu no tick passes by that.
- The end: `win("You kept {wood} logs")` and `lose("why")` show a panel at the top with a title, that text, and how to play again, and in a game for two also when the other one has left. It covers the upper third of the middle, so bring the winner below that first. `"end": { "won": "Good morning", "lost": "Too cold" }` in game.json changes the titles. Do not build your own end screen.

### Boxes

`row`, `column` and `grid` (with `"columns": 4`) hold lines, and other boxes, up to 8 deep. A box stands at a place like a line, or is a menu:

```json
"pictures": { "rope": "assets/rope.png", "key": "assets/key.png" },
"hud": [{ "menu": "bag", "wide": "80%", "high": "80%", "column": [
  { "text": "Bag", "letters": 13 },
  { "high": "rest", "gap": 10, "row": [
    { "wide": "50%", "high": "rest", "column": [
      { "each": "bag", "pick": "chosen", "row": [{ "picture": "{each.icon}", "size": 18 }, { "text": "{each.name}", "wide": "rest" }, { "text": "x{each.count}" }] }] },
    { "each": "bag", "only": "chosen", "wide": "rest", "pad": 10, "fill": "#ffffff10", "column": [{ "text": "{each.name}", "letters": 10 }, { "text": "{each.text}" }] }] },
  { "row": [{ "text": "Use", "button": "apply", "wide": "rest" }, { "text": "Close", "button": "close", "wide": "rest" }] }] }]
```

- `wide` and `high` are dots (a letter is 7 high, and the shorter side of the screen at least 270), a part of the box around it like `"40%"`, or `"rest"`. Without them a thing is as large as what is in it. `"move": [10, "-5%"]` shifts it right and down. Look at it on a phone too: `play … --film a.png --size 400x800`.
- `fill`, `border` (`"#rrggbb"`, or with two more digits for how much covers what is behind), `round`, `pad` (space inside), `gap` (between the lines), `opacity`, `letters` (their height) and `"align": "center"` work on lines and on boxes.
- `"each": "bag"` makes one of it for each value of a list, and `{each.name}` is a part of a value that is a map. With `"pick": "chosen"` the player chooses one, and the `game` field `chosen` says which, counted from 0: `g.bag[g.chosen]`. `"only": "chosen"` shows just that one.
- A list that is too long for its box scrolls, by wheel, finger, keys and gamepad.
- `"pops": true` lets a line grow for a moment when its text or bar changes, and `"fades": 2` hides it 2 seconds after that.
- `"theme": { "font": "smooth", "color": "#ffffff", "light": "#e8843c", "fill": "#101820d0", "border": "#ffffff30", "round": 6 }` in game.json is the look of all of them. `light` is for what is chosen. The font is `smooth` with `"style": "real"`, and `dots` without.
- Above a thing: `"label": { "text": "{name}", "bar": "life", "of": 50, "far": 20 }` in a kind, with the fields of that thing, or a box. It is seen up to `far` away from what the camera follows, 40 at once, and not while a menu stops the game.

## Limits

`"budget": { "draws": 100, "triangles": 200000, "script": 50000 }` in game.json limits one tick: kinds drawn, triangles, and script steps. Over those for kinds and script, `play` stops and fails. Over that for triangles everything gets simpler earlier, until it fits, and the report says how many there would have been. If it does not fit even so, `check` says it is a mistake.
