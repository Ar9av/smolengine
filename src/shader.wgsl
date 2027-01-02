// Every shader of the engine. The set is fixed and built before the first frame, so none can compile during play.

// The color holds how bright it is. line: 1 more than that of its shadows, or 0, and after the point how much these have faded.
// 16 more when src/bounce.rs knows how its light bounces.
// way: where a beam shines to, and beam: the cosine of half its angle, or 0 for a light to all sides.
struct Light { at: vec3f, reach: f32, color: vec3f, line: f32, way: vec3f, beam: f32 }

struct Globals {
  view: mat4x4f,
  back: mat4x4f,      // from the screen to the world
  sun_view: mat4x4f,
  eye: vec4f,         // w: fog distance, 0 for none
  sun: vec4f,         // toward the sun; w: size of a shadow texel in the world
  sky: vec4f,         // w: number of lights
  sunlight: vec4f,    // w: seconds, for what moves by itself
  look: vec4f,         // 1 for the real style, how far a corner darkens, 1 with a second shadow map, 1 under water
  tiles: array<vec4f, 4>, // how wide each texture is in the world, 0 where the model says what goes where
  low: vec4f,         // the first point that saw light bounce; w: how many there are on one unit, 0 for none
  points: vec4f,      // how many there are each way; w: how many of `mirrors` there are
  sun_far: mat4x4f,   // the second shadow map, for what is further away
  valley: vec4f,      // how high the lowest ground is, and how fast the fog gets thinner above it, 0 for no more fog there; then how many cells of `cells` are on one unit, and 1 if anything here can mirror
  woods: array<Wood, 4>,
  film: vec4f,        // exposure, contrast, saturation, and 1 by how far away it is sharp, 0 for everywhere
  tint: vec4f,
  shift: vec4f,       // x and z: where the place is that everything here is counted from; y and w: how wide and deep wide hills are
  mirrors: array<vec4f, 8>, // from where mirrors see `rooms`; w of the first: whether anything that shines is in `bounces`
  layers: array<Layer, 16>,
  lights: array<Light, 200>,
}

// Plants that are not drawn far away: their color, and how much of them one sees from the side on one unit of ground; from where
// to where they grow, x and z; the lowest and the highest ground they grow on, and how much one sees from above.
// Last, which picture says where they grow, 0 for none.
struct Wood { color: vec4f, area: vec4f, high: vec4f }

// What covers a part of a surface, see `covers` in src/world.rs: its color and pattern; how rough, metal and glowing, and which
// picture says where it is; from how steep to how steep, and from how high to how high; how softly it ends up there, how large its
// spots are, and how much of everything they cover; and how it moves, and how wide and deep the hills are.
struct Layer { color: vec4f, look: vec4f, range: vec4f, soft: vec4f, moves: vec4f }

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var shadow_map: texture_depth_2d;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;
@group(0) @binding(3) var corners: texture_2d<f32>; // how open each place is, and how far away
@group(0) @binding(4) var deep: texture_2d<f32>;
@group(0) @binding(5) var paints: texture_2d_array<f32>;  // color, and how rough
@group(0) @binding(6) var reliefs: texture_2d_array<f32>; // the way it faces, and how metal
@group(0) @binding(7) var tile_sampler: sampler;
@group(0) @binding(8) var bounces: texture_3d<f32>; // from src/bounce.rs
@group(0) @binding(17) var rooms: texture_2d_array<f32>; // from there too: all that one sees from a place, and how far away it is
@group(0) @binding(9) var seen: texture_2d<f32>;    // what mirrors show, as large as `deep`
@group(0) @binding(11) var heights: texture_2d_array<f32>; // from src/land.rs: one layer for each kind of hills
@group(0) @binding(12) var slopes: texture_2d_array<f32>;  // which way a cell faces, how open to the sky it is, hollow or ridge
@group(0) @binding(10) var bones: texture_2d<f32>;  // from src/figure.rs: three rows of numbers for each bone, one line for each figure
@group(0) @binding(15) var forms: texture_2d<f32>;  // how far each face of a figure moves a corner, see `Shapes::faces`
@group(0) @binding(14) var masks: texture_2d_array<f32>; // pictures that say where something is on hills, four in each layer
@group(0) @binding(16) var painted: texture_2d_array<f32>; // from src/tree.rs: how bright, which way it faces, and what is there
@group(0) @binding(13) var cells: texture_2d<u32>;  // from `cells` in src/picture.rs: which lights reach each part of the world

const PI = 3.14159265;
const LEAVES = 13.0; // their number in PATTERNS of src/world.rs
const TURF = 7.0; // and that of grass, as in src/picture.rs
const BARK = 29.0; // and of plants in src/tree.rs, with cards of leaves after it

// ---- Things

struct Thing {
  @location(0) at: vec3f,
  @location(1) normal: vec3f,
  @location(2) place: vec4f,   // w: how far around its rings go, or for a figure the line of its bones, from 2, or see `ground`
  @location(3) turn: vec4f,
  @location(4) color: vec4f,   // w: glow
  @location(5) surface: vec4f, // opacity, flash, size across, size upward
  @location(6) tint: vec4f,    // w: 1 when it multiplies the color of the thing, 2 more on a ring, 4 more on a box, and 8 times where its faces begin, from 1
  @location(7) skin: vec4f,    // glow (below 0 for that of the thing), pattern, rough, metal
  @location(8) uv: vec2f,
  @location(9) joints: vec4u,  // the bones of a figure's corner, and how much each holds it
  @location(10) holds: vec4f,
}

struct Lit {
  @invariant @builtin(position) screen: vec4f,
  @location(0) world: vec3f,
  @location(1) normal: vec3f,
  @location(2) local: vec3f,
  @location(3) local_normal: vec3f,
  @location(4) color: vec4f,
  @location(5) @interpolate(flat) surface: vec4f,
  @location(6) uv: vec2f,
  @location(7) @interpolate(flat) ground: vec3f, // for hills: 1 more than their layer, and how they are turned. Else 0, and for a box half the size of this side
}

fn rotate(q: vec4f, v: vec3f) -> vec3f {
  return v + 2.0 * cross(q.xyz, cross(q.xyz, v) + q.w * v);
}

// How far the faces of a figure move this corner, each as much as it is seen now, or with 1 how they change its normal.
fn felt(t: Thing, which: i32) -> vec3f {
  var sum = vec3f(0.0);
  if (t.tint.w < 7.5 || t.place.w < 1.5) { return sum; }
  let line = i32(t.place.w) - 2;
  let first = (i32(t.tint.w / 8.0) - 1) * 2;
  for (var i = first; i < first + 512; i += 2) {
    let face = textureLoad(forms, vec2i(i & 2047, i >> 11u), 0);
    let k = i32(abs(face.w)) - 1;
    let much = textureLoad(bones, vec2i(k >> 2u, line), 0)[k & 3];
    if (much != 0.0) {
      if (which == 0) { sum += much * face.xyz; } else { sum += much * textureLoad(forms, vec2i((i + 1) & 2047, (i + 1) >> 11u), 0).xyz; }
    }
    if (face.w < 0.0) { break; }
  }
  return sum;
}

// A ring that has not come all the way ends early: what is beyond moves back to its end.
fn placed(t: Thing) -> vec3f {
  if (t.tint.w > 7.5) { return t.at + felt(t, 0); }
  if (t.tint.w < 1.5 || t.tint.w > 3.5 || t.place.w >= 1.0) { return t.at; }
  let around = atan2(t.at.x, -t.at.z);
  let turn = min(select(around, around + 2.0 * PI, around < 0.0), t.place.w * 2.0 * PI);
  return vec3f(sin(turn), 0.0, -cos(turn)) * length(t.at.xz) + vec3f(0.0, t.at.y, 0.0);
}

// Where the bones of a figure hold this corner. All other things are as they are.
fn held(t: Thing) -> mat3x4f {
  if (t.place.w < 1.5) { return mat3x4f(1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0); }
  let line = i32(t.place.w) - 2;
  var m = mat3x4f();
  for (var i = 0; i < 4; i++) {
    if (t.holds[i] > 0.0) {
      let b = i32(t.joints[i]) * 3;
      m += t.holds[i] * mat3x4f(textureLoad(bones, vec2i(b, line), 0), textureLoad(bones, vec2i(b + 1, line), 0), textureLoad(bones, vec2i(b + 2, line), 0));
    }
  }
  return m;
}

// Two whole numbers below 2048 that came as one.
fn two(n: f32) -> vec2i { return vec2i(i32(n) & 2047, i32(n) >> 11u); }

// Hills this wide are not stored. Each layer then holds what is around the eye, twice as coarse as the one before, and a corner is
// where its number modulo the size says. See `Clip` in src/land.rs.
const WIDE = 256;
const MAP = 256.0;
fn high(kind: i32, corner: vec2i, twice: u32) -> f32 {
  if (kind < WIDE) { return textureLoad(heights, corner, kind & 7, 0).x; }
  return textureLoad(heights, (corner >> vec2u(twice)) & vec2i(255), i32(twice), 0).x;
}

// A corner of a square of hills. `place.w` is below 0 and holds the layer and how often the cells are twice as wide, `surface`
// where the square begins, how many cells there are, and the size of one. Further away every other corner moves to the one before
// it, so that at the end of its range a square looks like one with cells twice as wide. As in `drawn` in src/land.rs.
fn ground(t: Thing) -> vec3f {
  let kind = i32(-t.place.w) - 1;
  let many = two(t.surface.y) * 32;
  let start = two(t.surface.x) * 16;
  let twice = u32(kind >> 3u) & 31u;
  let corner = vec2i(t.at.xz);
  let a = min(start + vec2i(corner.x << twice, corner.y << twice), many);
  let b = min(start + vec2i((corner.x & ~1) << twice, (corner.y & ~1) << twice), many);
  let here = (vec2f(a) - vec2f(many) * 0.5) * t.surface.zw;
  let there = (vec2f(b) - vec2f(many) * 0.5) * t.surface.zw;
  let eye = rotate(vec4f(-t.turn.xyz, t.turn.w), g.eye.xyz - t.place.xyz);
  let range = 4.4 * f32(16 << twice) * max(t.surface.z, t.surface.w);
  let part = clamp((length(here - eye.xz) / range - 0.84) / 0.15, 0.0, 1.0);
  return mix(vec3f(here.x, high(kind, a, twice), here.y), vec3f(there.x, high(kind, b, twice), there.y), part);
}

// Wind moves leaves, those further up more. Every tree has its own time.
fn windy(t: Thing) -> vec3f {
  let time = g.sunlight.w;
  let own = t.place.x * 0.13 + t.place.z * 0.17;
  if (t.skin.y > BARK - 0.5 && t.skin.y < 99.0) {
    // Whole plants bend, the more the higher, and the tips of their leaves tremble.
    let high = t.skin.w * t.surface.w;
    let gust = 0.55 + 0.45 * sin(time * 0.5 + own * 0.35);
    let bend = high * high / (high + 6.0) * 0.022 * gust;
    let tip = select(0.0, 0.012 * min(high, 1.5) * gust * (0.3 + t.uv.x), t.skin.y > BARK + 0.5);
    return vec3f(sin(time * 1.5 + own) * bend + sin(time * 4.3 + t.at.x * 5.0 + t.at.y * 3.0 + own) * tip, sin(time * 3.7 + t.at.z * 6.0 + own) * tip,
      cos(time * 1.2 + own * 1.3) * bend * 0.7 + cos(time * 4.9 + t.at.z * 5.0 + own) * tip);
  }
  if (abs(t.skin.y - LEAVES) > 0.5) { return vec3f(0.0); }
  let far = (0.02 + 0.03 * max(t.at.y + 1.0, 0.0)) * (0.6 + 0.4 * sin(time * 0.6 + own * 0.3)) * t.surface.w;
  let small = sin(time * 5.0 + t.at.x * 7.0 + t.at.z * 5.0 + own) * 0.012;
  return vec3f(sin(time * 1.6 + own) * far + small, 0.0, cos(time * 1.3 + own * 1.3) * far + small);
}

// Where a corner is in the world, for those who look through `view`.
fn stands(t: Thing) -> vec3f {
  if (t.place.w < -0.5) { return rotate(t.turn, ground(t)) + t.place.xyz; }
  return rotate(t.turn, (vec4f(placed(t), 1.0) * held(t)) * t.surface.zwz) + t.place.xyz + windy(t);
}

// A corner of a tuft of grass in the style `real`, see `Meadow` in src/puffs.rs: the last number of its color says from how far
// away it is seen. It gets smaller before, and first go the blades that thin tufts do not have. Blades get wider far away, as there
// are fewer, and as those thinner than a pixel would flicker. Above 0: from where its blades come out of the ground.
fn blown(t: Thing, bare: f32) -> vec3f {
  let far = length(t.place.xyz - g.eye.xyz);
  let goes = select(1.0, 1.0 - smoothstep(7.0, 13.5, far), t.skin.y > 20.5);
  let size = smoothstep(0.0, 0.3, 1.0 - far / t.color.w) * goes * (1.0 - 0.7 * bare);
  let at = rotate(t.turn, (t.at + vec3f(t.uv.x, 0.0, t.uv.y) * far / 40.0) * t.surface.zwz * size);
  // Wind goes over it in waves, and sometimes stronger.
  let time = g.sunlight.w;
  let p = t.place.xz;
  let wind = sin(time * 1.7 + p.x * 0.35 + p.y * 0.2) * 0.1 * (1.0 + sin(time * 0.5 + p.x * 0.05 - p.y * 0.04)) + sin(time * 3.1 + p.x * 1.3 + p.y) * 0.04;
  return t.place.xyz + at + vec3f(wind, 0.0, wind * 0.4) * at.y;
}

// What the map of slopes says about a place on hills: the way it faces, in the world, how open to the sky it is, and whether it
// is a hollow (below 0) or a ridge. `worn`: how much of it is road, or below 0 the bed of a river.
struct Land { n: vec3f, free: f32, ridge: f32, worn: f32 }
fn faces(in: Lit) -> Land {
  // Not beyond the last cells, or the other side shows.
  let half = 0.5 / vec2f(textureDimensions(slopes));
  var s = textureSample(slopes, tile_sampler, clamp(in.uv, half, 1.0 - half), i32(clamp(in.ground.x - 1.0, 0.0, 7.0)));
  if (in.ground.x > f32(WIDE)) {
    // The finest map that reaches so far, and some of the next one, so that no line shows where they meet.
    let near = length(in.world.xz - g.eye.xz) / (0.8 * MAP * 0.5 * (in.ground.x - f32(WIDE)));
    let map = clamp(log2(max(near, 0.5)) + 1.0, 0.0, f32(textureNumLayers(slopes) - 1));
    let a = i32(map);
    let b = min(a + 1, i32(textureNumLayers(slopes)) - 1);
    s = mix(textureSampleLevel(slopes, tile_sampler, in.uv / f32(1u << u32(a)), a, 0.0),
      textureSampleLevel(slopes, tile_sampler, in.uv / f32(1u << u32(b)), b, 0.0), fract(map));
  }
  let side = s.xy * 2.0 - 1.0;
  let n = vec3f(side.x, sqrt(max(1.0 - dot(side, side), 0.01)), side.y);
  // Only hills with lines have the color of roads, see `thing_vs`.
  let small = clamp(s.w - 0.5, -0.06, 0.06);
  let lines = in.normal.x >= 0.0;
  return Land(rotate(vec4f(0.0, in.ground.y, 0.0, in.ground.z), n), s.z, select(s.w - 0.5, small * 4.0, lines),
    select(0.0, (s.w - 0.5 - small) / 0.44, lines));
}

@vertex fn thing_vs(t: Thing) -> Lit {
  if (t.place.w < -0.5) {
    let at = ground(t);
    let world = rotate(t.turn, at) + t.place.xyz;
    let map = (at.xz / t.surface.zw + vec2f(two(t.surface.y) * 16)) / (vec2f(textureDimensions(heights)) - 1.0);
    let kind = i32(-t.place.w) - 1;
    let glow = select(t.skin.x, t.color.w, t.skin.x < 0.0);
    // Small patterns need a place that is not far from where the graphics card counts.
    // ponytail: they change when that place moves, every 4096 units. `again` for these too, if anybody sees it.
    let near = select(at, world, kind >= WIDE);
    // Which way it faces comes from a map, so there is room for the color of roads, and for whether rivers have water.
    return Lit(g.view * vec4f(world, 1.0), world, select(vec3f(-1.0), t.tint.rgb, t.tint.w < 0.5), near, vec3f(t.uv.x * 0.5, 1.0, 0.0), vec4f(t.color.rgb, glow),
      vec4f(t.skin.w, t.skin.z, t.skin.y, 1.0), map,
      vec3f(select(f32((kind & 7) + 1), f32(WIDE) + max(t.surface.z, t.surface.w), kind >= WIDE), t.turn.yw));
  }
  if (abs(t.skin.y - 20.5) < 1.0 && g.look.x > 0.5) {
    // On hills it has the colors of the ground, so that nobody sees where it ends.
    var c = vec4f(t.color.rgb, 0.0);
    if (g.look.z > 0.5) {
      let m = meadow(t.place.xz);
      c = vec4f(lush(c.rgb, m, 0.0), worn_out(m, 0.0, 0.0));
    }
    let world = blown(t, c.w);
    let up = vec3f(t.surface.x, sqrt(max(1.0 - dot(t.surface.xy, t.surface.xy), 0.0)), t.surface.y);
    return Lit(g.view * vec4f(world, 1.0), world, up, t.at, t.normal, vec4f(c.rgb * t.tint.r * t.tint.r * 1.25, 0.0), vec4f(0.0, t.skin.z, t.skin.y, 1.0), t.uv, vec3f(0.0));
  }
  let at = placed(t);
  let bones = held(t);
  let world = rotate(t.turn, (vec4f(at, 1.0) * bones) * t.surface.zwz) + t.place.xyz + windy(t);
  let follows = fract(t.tint.w * 0.5) * 2.0;
  var color = t.tint.rgb * mix(vec3f(1.0), t.color.rgb, follows);
  let plant = t.skin.y > BARK - 0.5 && t.skin.y < 99.0;
  // No two plants have the same green.
  if (plant) { color *= mix(vec3f(0.8, 0.9, 0.82), vec3f(1.22, 1.1, 0.92), chance(floor((t.place.xz + g.shift.xz) * 4.0))); }
  let glow = select(t.skin.x, t.color.w, t.skin.x < 0.0);
  return Lit(g.view * vec4f(world, 1.0), world, rotate(t.turn, normalize((vec4f(t.normal + felt(t, 1), 0.0) * bones) / t.surface.zwz)), at, t.normal,
    vec4f(mix(color, vec3f(1.0), t.surface.y), glow + t.surface.y),
    vec4f(select(t.skin.w, 0.0, plant), t.skin.z, t.skin.y, t.surface.x), t.uv, vec3f(0.0, abs(t.uv.x), select(0.0, abs(t.uv.y), t.tint.w > 3.5 && t.tint.w < 7.5)));
}

@vertex fn shadow_vs(t: Thing) -> @builtin(position) vec4f {
  return g.sun_view * vec4f(stands(t), 1.0);
}

@vertex fn shadow_far_vs(t: Thing) -> @builtin(position) vec4f {
  return g.sun_far * vec4f(stands(t), 1.0);
}

// The same for cards of leaves, which have holes.
struct Cut { @builtin(position) at: vec4f, @location(0) uv: vec2f, @location(1) @interpolate(flat) which: f32 }
@vertex fn cut_vs(t: Thing) -> Cut { return Cut(g.sun_view * vec4f(stands(t), 1.0), t.uv, t.skin.y); }
@vertex fn cut_far_vs(t: Thing) -> Cut { return Cut(g.sun_far * vec4f(stands(t), 1.0), t.uv, t.skin.y); }
@vertex fn cut_lamp_vs(t: Thing) -> Cut { return Cut(by_lamp(t), t.uv, t.skin.y); }
@fragment fn cut_fs(in: Cut) {
  if (textureSample(painted, tile_sampler, in.uv, i32(in.which - BARK - 0.5)).a < 0.5) { discard; }
}

// Which of its six sides a lamp sees something through: +x, -x, +y, -y, +z or -z.
fn side(way: vec3f) -> i32 {
  let far = abs(way);
  if (far.x >= far.y && far.x >= far.z) { return select(0, 1, way.x < 0.0); }
  if (far.y >= far.z) { return select(2, 3, way.y < 0.0); }
  return select(4, 5, way.z < 0.0);
}

// A place as seen through one side: to the right, up, how deep, and how far away. A little more than the side is seen, for soft
// edges. Each side is a square of LAMP texels.
const LAMP = 512.0;
fn aside(way: vec3f, side: i32, reach: f32) -> vec4f {
  let axis = side / 2;
  let far = way[axis] * select(1.0, -1.0, (side & 1) == 1);
  return vec4f(vec2f(way[(axis + 1) % 3], way[(axis + 2) % 3]) * (1.0 - 6.0 / LAMP), (far - 0.05) * max(reach, 0.1) / (max(reach, 0.1) - 0.05), far);
}

// The color of the thing holds which lamp and which side this is for.
@vertex fn shadow_lamp_vs(t: Thing) -> @builtin(position) vec4f { return by_lamp(t); }
fn by_lamp(t: Thing) -> vec4f {
  let world = rotate(t.turn, (vec4f(placed(t), 1.0) * held(t)) * t.surface.zwz) + t.place.xyz + windy(t);
  let lamp = i32(t.color.x);
  return aside(world - g.lights[lamp].at, i32(t.color.y), g.lights[lamp].reach);
}

// How much of the sky clouds hide. They lie in one layer, so they get smaller toward the horizon.
fn cloudy(dir: vec3f) -> f32 {
  let at = dir.xz / (max(dir.y, 0.0) + 0.12) * 1.3 + g.sunlight.w * 0.004;
  var sum = 0.0;
  var part = 0.5;
  var p = at;
  for (var i = 0; i < 5; i++) {
    sum += part * cloud(p);
    p = vec2f(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + 3.1;
    part *= 0.5;
  }
  return smoothstep(0.5, 0.78, sum) * smoothstep(0.0, 0.25, dir.y);
}

// Deep above, pale and warm toward the horizon and the sun, and the light of the ground below.
fn real_sky(dir: vec3f, clouds: bool) -> vec3f {
  let up = clamp(dir.y, -1.0, 1.0);
  let sun = max(dot(dir, g.sun.xyz), 0.0);
  let bright = dot(g.sky.rgb, vec3f(0.3, 0.5, 0.2));
  let haze = mix(g.sky.rgb, vec3f(bright) + g.sunlight.rgb * 0.25, 0.65) * 1.25;
  var c = mix(g.sky.rgb * vec3f(0.45, 0.7, 1.0), haze, exp(-max(up, 0.0) * 5.0));
  c += g.sunlight.rgb * (0.22 * pow(sun, 8.0) + 0.6 * pow(sun, 180.0));
  if (clouds) {
    // Only the sky itself shows the sun as a disc: surfaces have their own highlight of it, and only where it reaches them.
    c += g.sunlight.rgb * 30.0 * smoothstep(0.99985, 0.99995, sun);
    c = mix(c, haze * 0.75 + g.sunlight.rgb * (0.45 + 0.5 * pow(sun, 4.0)), cloudy(dir) * 0.85);
  }
  return mix(c, haze * vec3f(0.4, 0.37, 0.32), smoothstep(0.0, -0.15, up));
}

fn sky(dir: vec3f) -> vec3f {
  if (g.look.w > 0.5) { return g.sky.rgb * (1.0 + 0.6 * dir.y); }
  if (g.look.x > 0.5) { return real_sky(dir, false); }
  let up = clamp(dir.y, -1.0, 1.0);
  let base = g.sky.rgb * mix(1.15, 0.6, smoothstep(-0.1, 0.9, up));
  return base + g.sunlight.rgb * 0.25 * pow(max(dot(dir, g.sun.xyz), 0.0), 64.0);
}

// Even noise: neighbors differ much, and a few of them together have every value.
fn scatter(pixel: vec2f) -> f32 { return fract(52.9829189 * fract(dot(floor(pixel), vec2f(0.06711056, 0.00583715)))); }

// The shadow maps lie side by side: one or two squares for the sun, then six small ones in a line for each lamp.
fn half_map() -> vec2f {
  let size = vec2f(textureDimensions(shadow_map));
  return vec2f(size.y / size.x, 1.0);
}

// Further away than the first map reaches. 1 where there is no second one.
fn sunlit_far(world: vec3f, normal: vec3f) -> f32 {
  if (g.look.z < 0.5) { return 1.0; }
  let texel = 2.0 / (length(vec3f(g.sun_far[0].x, g.sun_far[1].x, g.sun_far[2].x)) * f32(textureDimensions(shadow_map).y));
  let p = g.sun_far * vec4f(world + normal * texel * 2.5, 1.0);
  let end = smoothstep(0.9, 0.98, max(abs(p.x), abs(p.y)));
  if (end == 1.0) { return 1.0; }
  let bias = 1.5 * texel * length(vec3f(g.sun_far[0].z, g.sun_far[1].z, g.sun_far[2].z));
  // A texel is many pixels wide here, so this is the mean of a round hill five texels wide: nine places between texels give all
  // 25 of them (after Castano, 2013).
  let size = vec2f(textureDimensions(shadow_map));
  let at = vec2f(p.x * 0.5 + 1.5, 0.5 - p.y * 0.5) * half_map() * size + 0.5;
  if (length(world - g.eye.xyz) > 350.0) { return mix(textureSampleCompareLevel(shadow_map, shadow_sampler, (at - 0.5) / size, p.z - bias), 1.0, end); }
  let s = fract(at);
  let wide = mat3x2f(4.0 - 3.0 * s, vec2f(7.0), 1.0 + 3.0 * s);
  let out = mat3x2f((3.0 - 2.0 * s) / wide[0] - 2.0, (3.0 + s) / 7.0, s / wide[2] + 2.0);
  var sum = 0.0;
  for (var i = 0; i < 9; i++) {
    let a = i % 3;
    let b = i / 3;
    sum += wide[a].x * wide[b].y * textureSampleCompareLevel(shadow_map, shadow_sampler, (floor(at) - 0.5 + vec2f(out[a].x, out[b].y)) / size, p.z - bias);
  }
  return mix(sum / 144.0, 1.0, end);
}

fn sunlit(world: vec3f, normal: vec3f, pixel: vec2f, many: i32) -> f32 {
  // Moving along the surface's normal keeps a surface from shading itself.
  let p = g.sun_view * vec4f(world + normal * g.sun.w * 3.0, 1.0);
  let edge = smoothstep(0.9, 1.0, max(abs(p.x), abs(p.y)));
  if (edge == 1.0) { return sunlit_far(world, normal); }
  let uv = vec2f(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5) * half_map();
  // Half a texel, in the depth units of the shadow map, so that it stays small however deep the map reaches.
  let bias = 0.5 * g.sun.w * length(vec3f(g.sun_view[0].z, g.sun_view[1].z, g.sun_view[2].z));
  let texel = 1.0 / vec2f(textureDimensions(shadow_map));
  // Places in a round spot, turned differently for each pixel, so the edge is soft and has no steps.
  var sum = 0.0;
  let first = scatter(pixel) * 2.0 * PI;
  var way = vec2f(cos(first), sin(first));
  for (var i = 0; i < many; i++) {
    let spot = way * sqrt((f32(i) + 0.5) / f32(many)) * 2.2;
    sum += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + spot * texel, p.z - bias);
    // Turned by the golden angle, so they never line up.
    way = vec2f(way.x * -0.737369 - way.y * 0.675490, way.x * 0.675490 - way.y * 0.737369);
  }
  if (edge == 0.0) { return sum / f32(many); }
  return mix(sum / f32(many), sunlit_far(world, normal), edge);
}

// How much of the light of a lamp comes here. `many` places are asked, turned by `first`.
fn lamplit(i: i32, world: vec3f, normal: vec3f, first: f32, many: i32) -> f32 {
  let line = floor(g.lights[i].line) % 16.0;
  if (line < 0.5) { return 1.0; }
  let far = length(world - g.lights[i].at);
  // Away from the surface by about a texel, which is wider further away.
  let way = world + normal * (0.01 + far * 6.0 / LAMP) - g.lights[i].at;
  let to = side(way);
  let p = aside(way, to, g.lights[i].reach);
  let size = vec2f(textureDimensions(shadow_map));
  let corner = vec2f((1.0 + g.look.z) * size.y + f32(to) * LAMP, (line - 1.0) * LAMP);
  let at = (vec2f(p.x, -p.y) / p.w * 0.5 + 0.5) * LAMP;
  // Half a texel deep, as the depth counts it there.
  let near = p.z / p.w - 0.05 * (0.002 + 0.002 * p.w) / (p.w * p.w);
  var sum = 0.0;
  var turn = vec2f(cos(first), sin(first));
  for (var k = 0; k < many; k++) {
    // Never into the picture of another side.
    let spot = clamp(at + turn * sqrt((f32(k) + 0.5) / f32(many)) * 2.0, vec2f(1.0), vec2f(LAMP - 1.0));
    sum += textureSampleCompareLevel(shadow_map, shadow_sampler, (corner + spot) / size, near);
    turn = vec2f(turn.x * -0.737369 - turn.y * 0.675490, turn.x * 0.675490 - turn.y * 0.737369);
  }
  return mix(sum / f32(many), 1.0, fract(g.lights[i].line));
}

// Light from one direction on a surface, by the usual GGX model.
fn shine(n: vec3f, v: vec3f, l: vec3f, color: vec3f, metal: f32, rough: f32) -> vec3f {
  let h = normalize(v + l);
  let nl = max(dot(n, l), 0.0);
  let nv = max(dot(n, v), 0.001);
  let nh = max(dot(n, h), 0.0);
  let a = max(rough * rough, 0.002);
  let d = nh * nh * (a * a - 1.0) + 1.0;
  let spread = a * a / (PI * d * d);
  let k = (rough + 1.0) * (rough + 1.0) / 8.0;
  let hidden = 1.0 / (4.0 * (nl * (1.0 - k) + k) * (nv * (1.0 - k) + k));
  let base = mix(vec3f(0.04), color, metal);
  let f = base + (1.0 - base) * pow(1.0 - max(dot(h, v), 0.0), 5.0);
  return ((1.0 - f) * (1.0 - metal) * color / PI + f * spread * hidden) * nl;
}

fn chance(p: vec2f) -> f32 { return fract(sin(dot(p, vec2f(12.99, 78.23))) * 43758.5); }

// What `cloud` gives in x, and how fast it grows each way.
fn sloped(p: vec2f) -> vec3f {
  let f = fract(p);
  let u = f * f * (3.0 - 2.0 * f);
  let i = floor(p);
  let a = chance(i);
  let b = chance(i + vec2f(1.0, 0.0)) - a;
  let c = chance(i + vec2f(0.0, 1.0)) - a;
  let d = chance(i + vec2f(1.0, 1.0)) - a - b - c;
  return vec3f(a + b * u.x + c * u.y + d * u.x * u.y, 6.0 * f * (1.0 - f) * (vec2f(b, c) + d * u.yx));
}

// Smooth random values, one for each unit.
fn cloud(p: vec2f) -> f32 {
  let f = fract(p);
  let u = f * f * (3.0 - 2.0 * f);
  let i = floor(p);
  return mix(mix(chance(i), chance(i + vec2f(1.0, 0.0)), u.x), mix(chance(i + vec2f(0.0, 1.0)), chance(i + vec2f(1.0, 1.0)), u.x), u.y);
}

// Smooth random values that come again every 4096 units, `many` times on that way: the middle of pictures moves in such steps.
fn again(p: vec2f, many: f32) -> f32 {
  let q = p * many / 4096.0;
  let f = fract(q);
  let u = f * f * (3.0 - 2.0 * f);
  let i = floor(q) - floor(floor(q) / many) * many;
  let k = (i + 1.0) * step(i + 1.5, vec2f(many));
  return mix(mix(chance(i), chance(vec2f(k.x, i.y)), u.x), mix(chance(vec2f(i.x, k.y)), chance(k), u.x), u.y);
}

// The same in space.
fn cloud3(p: vec3f) -> f32 {
  let k = floor(p.z);
  let f = p.z - k;
  return mix(cloud(p.xy + k * 37.7), cloud(p.xy + (k + 1.0) * 37.7), f * f * (3.0 - 2.0 * f));
}

// How the ground of hills changes from place to place: in large and in small patches.
fn meadow(p: vec2f) -> vec2f {
  return vec2f(again(p, 86.0) * 0.6 + again(p, 369.0) * 0.4, again(p, 1434.0) * 0.6 + again(p, 4506.0) * 0.4);
}

// The color of grass there, and how much of it is worn down to the earth.
fn lush(color: vec3f, m: vec2f, ridge: f32) -> vec3f {
  let dry = smoothstep(0.35, 0.85, m.x * 0.8 + m.y * 0.3 + ridge * 2.0);
  return color * mix(vec3f(0.5, 0.68, 0.5), vec3f(1.3, 1.02, 0.66), dry) * (0.55 + 0.6 * m.y);
}
fn worn_out(m: vec2f, steep: f32, ridge: f32) -> f32 {
  return max(smoothstep(0.1, 0.22, steep + (m.y - 0.5) * 0.16 + ridge * 0.4), smoothstep(0.66, 0.78, m.y * 0.75 + m.x * 0.3) * 0.8);
}

// Painted grass: how bright, which way it bends, and how dry. Twice, in two sizes and turned, so that nobody sees it come again.
fn turfed(p: vec2f, px: vec2f, py: vec2f) -> vec4f {
  let q = mat2x2f(0.8, 0.6, -0.6, 0.8);
  let fine = textureSampleGrad(painted, tile_sampler, p / 1.9, 5, px / 1.9, py / 1.9);
  let wide = textureSampleGrad(painted, tile_sampler, q * p / 7.3, 5, q * px / 7.3, q * py / 7.3);
  return vec4f(fine.x * (0.4 + 1.2 * wide.x), fine.yz, mix(fine.w, wide.w, 0.4));
}

// The ground of hills in the real style: lush in hollows and dry on ridges, bare earth where it gets steep or worn, and layers of
// rock. `stone`: how much of it is rock, `look`: the pattern there.
fn grown(in: Lit, color: vec3f, look: f32, steep: f32, ridge: f32, stone: f32, turf: vec4f, soil: vec4f) -> vec3f {
  let m = meadow(in.world.xz);
  let wide = m.x;
  let near = m.y;
  let grass = lush(color, m, ridge) * mix(vec3f(1.0), vec3f(1.75, 1.3, 0.8), turf.w) * turf.x * 2.0;
  let earth = mix(vec3f(0.13, 0.088, 0.052) * (0.55 + 0.9 * near), vec3f(0.2, 0.18, 0.155), soil.w) * soil.x * 2.0;
  // Grass thins out between its blades, not along a line.
  let worn = worn_out(m, steep, ridge);
  let bare = mix(worn, smoothstep(0.25, 0.75, worn + (0.5 - turf.x) * 1.2), 0.8);
  let layers = cloud(vec2f(in.world.y * 0.9 + near * 1.6, wide * 5.0)) * 0.6 + cloud(vec2f(in.world.y * 3.1 + near * 2.0, 3.0)) * 0.4;
  let rock = mix(vec3f(0.15, 0.138, 0.125), vec3f(0.36, 0.335, 0.3), layers);
  return mix(mix(grass, earth, bare), rock * look, stone);
}

// How much of something is at a place on hills, which are from -0.5 to 0.5.
fn mask(which: f32, at: vec2f) -> f32 {
  if (which < 0.5) { return 1.0; }
  let i = i32(which) - 1;
  return textureSampleLevel(masks, tile_sampler, clamp(at + 0.5, vec2f(0.001), vec2f(0.999)), i >> 2u, 0.0)[i & 3];
}

fn between(v: f32, low: f32, high: f32, soft: f32) -> f32 {
  return smoothstep(low - soft, low + soft, v) * (1.0 - smoothstep(high - soft, high + soft, v));
}

struct Cover { color: vec3f, rough: f32, glow: vec3f, metal: f32, n: vec3f }

// The layers of a surface, each over those before. `sides`: how much it faces each way, for the pictures, which lie on it from
// three sides, so that none is drawn out on a cliff. `lx` to `ry`: how its place changes from one pixel to the next, and for slopes.
fn covered(in: Lit, old: Cover, plain: vec3f, sides: vec3f, lx: vec3f, ly: vec3f, rx: vec3f, ry: vec3f) -> Cover {
  var c = old;
  let code = i32(in.surface.x * 0.5);
  let is_land = in.ground.x > 0.5;
  let steep = degrees(acos(clamp(plain.y, -1.0, 1.0)));
  // On wide hills `local` is counted from a place that moves, and nothing may move with it.
  let base = select(vec3f(0.0), vec3f(g.shift.x, 0.0, g.shift.z), in.ground.x > f32(WIDE));
  let at = in.local + base;
  var ragged = 0.0;
  if (is_land) { ragged = again(in.world.xz, 1434.0) * 0.5 + again(in.world.xz, 4506.0) * 0.5 - 0.5; } else { ragged = cloud3(in.local * 2.3) * 0.5 + cloud3(in.local * 7.9) * 0.5 - 0.5; }
  var w = pow(abs(sides), vec3f(4.0));
  w /= w.x + w.y + w.z;
  w = max(w - 0.08, vec3f(0.0));
  w /= w.x + w.y + w.z;
  let pixel = max(max(length(lx), length(ly)), 0.0001);
  for (var k = code >> 3u; k < (code >> 3u) + (code & 7); k++) {
    let l = g.layers[k];
    var part = between(steep + ragged * 20.0, l.range.x, l.range.y, 4.0) * between(in.world.y + ragged * 3.0 * l.soft.x, l.range.z, l.range.w, l.soft.x);
    if (l.look.w > 0.5) { part *= smoothstep(0.25, 0.75, mask(l.look.w, at.xz / l.moves.zw) + ragged * 0.5); }
    if (l.soft.z < 1.0) {
      var spots = 0.0;
      if (is_land) { spots = cloud(at.xz / l.soft.y) * 0.75 + (ragged + 0.5) * 0.25; } else { spots = cloud3(in.local / l.soft.y) * 0.75 + (ragged + 0.5) * 0.25; }
      let edge = mix(0.78, 0.22, l.soft.z);
      part *= smoothstep(edge - 0.06, edge + 0.06, spots);
    }
    if (part < 0.004) { continue; }
    let bare = l.color.w > 99.0;
    let layer = i32(max(l.color.w - 99.5, 0.0));
    let wide = max(g.tiles[layer >> 2u][layer & 3], 0.001);
    var color = vec3f(0.0);
    var look = vec3f(0.0); // rough, metal
    var bend = vec3f(0.0);
    for (var a = 0; a < 3; a++) {
      if (w[a] <= 0.0) { continue; }
      // To the right and up on this side.
      let u = select(0, 2, a == 0);
      let v = select(1, 2, a == 1);
      let flip = select(-1.0, 1.0, a == 1);
      let shift = l.moves.xy * g.sunlight.w;
      if (!bare) {
        color += w[a] * vec3f(pattern(l.color.w, vec2f(at[u], at[v]) - shift, vec2f(pixel)).x);
        look += w[a] * vec3f(1.0);
        bend += w[a] * plain;
        continue;
      }
      let px = vec2f(lx[u], lx[v] * flip) / wide;
      let py = vec2f(ly[u], ly[v] * flip) / wide;
      let uv = (vec2f(in.local[u], in.local[v]) - shift) / wide + fract(vec2f(base[u], base[v]) / wide);
      let place = uv * vec2f(1.0, flip) + 0.5;
      let paint = textureSampleGrad(paints, tile_sampler, place, layer, px, py);
      let relief = textureSampleGrad(reliefs, tile_sampler, place, layer, px, py);
      let right = rx * px.x + ry * py.x;
      let down = rx * px.y + ry * py.y;
      let long = sqrt(max(max(dot(right, right), dot(down, down)), 1e-20));
      let b = relief.rg * 2.0 - 1.0;
      color += w[a] * paint.rgb;
      look += w[a] * vec3f(paint.a, relief.b, 0.0);
      bend += w[a] * ((right * b.x - down * b.y) / long + plain * sqrt(max(1.0 - dot(b, b), 0.01)));
    }
    if (g.look.x > 0.5 && !bare) { color *= 0.9 + 0.5 * ragged; }
    c.color = mix(c.color, color * l.color.rgb, part);
    c.rough = mix(c.rough, clamp(l.look.x * look.x, 0.03, 1.0), part);
    c.metal = mix(c.metal, l.look.y * look.y, part);
    c.glow = mix(c.glow, color * l.color.rgb * l.look.z, part);
    c.n = normalize(mix(c.n, bend, part));
  }
  return c;
}

// The ground where plants grow that are too far away to be drawn: the color of these, and how much of it they hide, which is more
// the flatter one looks. It comes as they go, see `SHRINKS` in src/sow.rs.
fn wooded(at: vec3f, n: vec3f, v: vec3f, far: f32) -> vec4f {
  let flat = max(dot(n, v), 0.02);
  var color = vec3f(0.0);
  var hides = 0.0;
  for (var i = 0; i < 4; i++) {
    let w = g.woods[i];
    let inside = all(at.xz > w.area.xy) && all(at.xz < w.area.zw) && at.y > w.high.x && at.y < w.high.y;
    if (w.color.w > 0.0 && inside) {
      let here = mask(w.high.w, (at.xz + g.shift.xz) / g.shift.yw);
      let one = (w.color.w * sqrt(1.0 - flat * flat) / flat + w.high.z) * here;
      color += w.color.rgb * one;
      hides += one;
    }
  }
  let many = (1.0 - exp(-hides)) * smoothstep(760.0, 920.0, far) * smoothstep(0.66, 0.74, n.y);
  return vec4f(color / max(hides, 0.0001), many);
}

// How much of the sun comes through the clouds over hills, which move slowly.
fn cloudless(at: vec3f) -> f32 {
  if (g.look.x < 0.5 || g.look.z < 0.5) { return 1.0; }
  let p = at.xz + g.sunlight.w * vec2f(4.0, 2.5);
  return 1.0 - 0.6 * smoothstep(0.5, 0.66, again(p, 12.0) * 0.6 + again(p, 33.0) * 0.4);
}

// Rows of blocks: which block, how far it is to its edge, and where its middle is from here.
struct Block { id: vec2f, edge: vec2f, at: vec2f }
fn block(uv: vec2f, size: vec2f, shift: f32) -> Block {
  let row = floor(uv.y / size.y);
  let at = vec2f(uv.x / size.x + shift * row, uv.y / size.y);
  let here = fract(at) - 0.5;
  return Block(floor(at), (0.5 - abs(here)) * size, here * size);
}

// How much rougher than the rest of it a pattern is here.
var<private> dull: f32;
// The part of its height that is steep, at joints, cracks and waves, in z; and how much higher that is at the next pixel to the right and
// below. The graphics card itself only knows this for two by two pixels, and joints would get dotted edges from that.
var<private> steep: vec3f;

// How much higher `smoothstep(low, high, v)` is at the next pixels, if v grows by `by`.
fn rising(low: f32, high: f32, v: f32, by: vec2f) -> vec2f {
  return smoothstep(vec2f(low), vec2f(high), v + by) - smoothstep(low, high, v);
}

// The same for the joint around a block, which is the nearer one of two.
fn joined(b: Block, uv: vec2f, low: f32, high: vec2f) -> vec2f {
  let by = -sign(b.at);
  let x = rising(low, high.x, b.edge.x, by.x * vec2f(dpdx(uv.x), dpdy(uv.x)));
  let y = rising(low, high.y, b.edge.y, by.y * vec2f(dpdx(uv.y), dpdy(uv.y)));
  return select(y, x, smoothstep(low, high.x, b.edge.x) < smoothstep(low, high.y, b.edge.y));
}

// In the style `real`, blocks were laid by hand: each leans its own way and is as smooth as it is, its edges are worn pale, and dirt
// lies in the joints. How much brighter and higher that makes it. `joint` is 0 in a joint and 1 on a block, `by` is how much it grows
// to the next pixels, and `high` how much higher than the joint a block is.
fn laid(b: Block, uv: vec2f, joint: f32, by: vec2f, high: f32, blur: vec2f, lean: vec2f, worn: f32) -> vec2f {
  if (g.look.x < 0.5) { return vec2f(1.0, 0.0); }
  // It goes earlier than the joints, or it would flicker.
  let fine = 1.0 - smoothstep(0.01, 0.07, max(blur.x, blur.y));
  let way = vec2f(chance(b.id + 3.0), chance(b.id + 11.0)) - 0.5;
  let near = 1.0 - smoothstep(0.0, worn * (0.4 + 1.2 * cloud(uv * 9.0)), min(b.edge.x, b.edge.y));
  dull = (0.4 * (1.0 - joint) + 0.24 * way.x) * fine;
  let tilt = dot(way, b.at * lean) * fine + high;
  let turn = way * lean * fine;
  steep = vec3f(by * tilt + joint * vec2f(dot(turn, dpdx(uv)), dot(turn, dpdy(uv))), joint * tilt);
  return vec2f(1.0 + (0.3 * near * joint - 0.2 * (1.0 - joint)) * fine, joint * (dot(way, b.at * lean) - near * near * worn * 0.16) * fine);
}

// How far it is to the nearest crack, and how much further from the next pixels. Cracks run between cells of all sizes and are bent,
// so none is straight.
fn crack(uv: vec2f) -> vec3f {
  let p = uv + 0.16 * vec2f(cloud(uv * 5.0), cloud(uv * 5.0 + 31.0)) + 0.05 * vec2f(cloud(uv * 17.0), cloud(uv * 17.0 + 9.0));
  let i = floor(p);
  var near = vec2f(9.0);
  var first = 9.0;
  for (var k = 0; k < 9; k++) {
    let c = i + vec2f(f32(k % 3 - 1), f32(k / 3 - 1));
    let to = c + 0.1 + 0.8 * vec2f(chance(c), chance(c + 57.0)) - p;
    if (dot(to, to) < first) { first = dot(to, to); near = to; }
  }
  var edge = 9.0;
  var across = vec2f(0.0);
  for (var k = 0; k < 25; k++) {
    let c = i + vec2f(f32(k % 5 - 2), f32(k / 5 - 2));
    let to = c + 0.1 + 0.8 * vec2f(chance(c), chance(c + 57.0)) - p;
    let way = to - near;
    let long = dot(0.5 * (near + to), normalize(way));
    if (dot(way, way) > 0.0001 && long < edge) {
      edge = long;
      across = -normalize(way);
    }
  }
  return vec3f(edge, dot(across, dpdx(p)), dot(across, dpdy(p)));
}

// What a pattern does here: how bright, and how high above the surface. Sizes are in world units, so big and small things match.
fn pattern(kind: f32, uv: vec2f, blur: vec2f) -> vec2f {
  if (kind < 0.5) { return vec2f(1.0, 0.0); }
  if (kind > BARK + 0.5) { return vec2f(1.0, 0.0); }
  if (kind > BARK - 0.5) {
    // Bark: long ridges that split and meet again.
    let soft = 1.0 - smoothstep(0.02, 0.12, max(blur.x, blur.y));
    let p = vec2f(uv.x * 11.0 + 1.6 * cloud(uv * vec2f(6.0, 2.2)), uv.y * 2.1);
    let ridge = abs(cloud(p) * 2.0 - 1.0) * 0.65 + cloud(p * vec2f(2.3, 3.1) + 7.0) * 0.35;
    return vec2f(mix(0.85, 0.45 + 0.95 * smoothstep(0.05, 0.55, ridge), soft), smoothstep(0.0, 0.5, ridge) * 0.022 * soft);
  }
  // Far away the details are thinner than a pixel, so they fade to their average.
  let far = smoothstep(0.05, 0.25, max(blur.x, blur.y));
  if (kind < 1.5) {
    let b = block(uv, vec2f(0.5, 0.25), 0.5);
    let joint = min(smoothstep(0.01, 0.015 + blur.x, b.edge.x), smoothstep(0.01, 0.015 + blur.y, b.edge.y));
    let by = laid(b, uv, joint, joined(b, uv, 0.01, 0.015 + blur), 0.012 * (1.0 - far), blur, vec2f(0.14), 0.03);
    return vec2f(mix(mix(0.55, 0.85 + 0.3 * chance(b.id), joint), 0.92, far) * by.x, joint * 0.012 * (1.0 - far) + by.y);
  }
  if (kind < 2.5) {
    let wave = sin(uv * PI) / max(blur * PI, vec2f(0.001));
    return vec2f(0.8 + 0.2 * clamp(wave.x, -1.0, 1.0) * clamp(wave.y, -1.0, 1.0), 0.0);
  }
  if (kind < 3.5) { return vec2f(0.8 + 0.2 * clamp(sin((uv.x + uv.y) * 2.0 * PI) / (2.0 * PI * (blur.x + blur.y)), -1.0, 1.0), 0.0); }
  if (kind < 4.5) {
    // Cobbles: round stones, none like the next.
    let place = uv + 0.05 * vec2f(cloud(uv * 2.3), cloud(uv * 2.3 + 7.0));
    let b = block(place, vec2f(0.68, 0.5), 0.5);
    let by = chance(b.id);
    let round = 0.17;
    let corner = max(vec2f(round) - (b.edge - 0.015 - 0.02 * by), vec2f(0.0));
    let inside = round - length(corner);
    let stone = smoothstep(0.0, 0.02 + max(blur.x, blur.y), inside);
    let worn = 0.88 + 0.24 * cloud(uv * 11.0);
    let out = -corner * sign(b.at) / max(length(corner), 1e-6);
    let inward = vec2f(dot(out, dpdx(place)), dot(out, dpdy(place)));
    let own = laid(b, uv, stone, rising(0.0, 0.02 + max(blur.x, blur.y), inside, inward), 0.014 * (1.0 - dot(b.at, b.at) * 8.0) * (1.0 - far), blur, vec2f(0.2), 0.0001);
    steep += vec3f(rising(0.0, 0.1, inside, inward), smoothstep(0.0, 0.1, inside)) * 0.022 * (1.0 - far);
    let dome = smoothstep(0.0, 0.1, inside) * 0.022 + 0.014 * g.look.x * (1.0 - dot(b.at, b.at) * 8.0) * stone;
    return vec2f(mix(mix(0.4, (0.72 + 0.5 * by) * worn, stone), 0.85, far) * own.x, dome * (1.0 - far) + own.y);
  }
  if (kind < 5.5) {
    let b = block(uv, vec2f(2.4, 0.3), 0.37);
    let joint = min(smoothstep(0.004, 0.012 + blur.x, b.edge.x), smoothstep(0.004, 0.012 + blur.y, b.edge.y));
    let grain = cloud(vec2f(uv.x * 2.0 + 9.0 * b.id.y, uv.y * 34.0)) * 0.22 * (1.0 - far);
    let by = laid(b, uv, joint, joined(b, uv, 0.004, 0.012 + blur), 0.012 * (1.0 - far), blur, vec2f(0.008, 0.1), 0.02);
    return vec2f(mix(mix(0.4, 0.78 + 0.3 * chance(b.id) + grain, joint), 0.95, far) * by.x, joint * (0.012 + 0.004 * grain * g.look.x) * (1.0 - far) + by.y);
  }
  if (kind < 6.5) {
    // Floor tiles, square and flat, none quite like the next.
    let b = block(uv, vec2f(0.5), 0.0);
    let joint = min(smoothstep(0.006, 0.01 + blur.x, b.edge.x), smoothstep(0.006, 0.01 + blur.y, b.edge.y));
    let by = laid(b, uv, joint, joined(b, uv, 0.006, 0.01 + blur), 0.006 * (1.0 - far), blur, vec2f(0.04), 0.012);
    return vec2f(mix(mix(0.55, 0.94 + 0.12 * chance(b.id), joint), 0.97, far) * by.x, joint * 0.006 * (1.0 - far) + by.y);
  }
  if (kind > 10.5) {
    // Roof tiles: every row lies on the one below.
    let b = block(uv, vec2f(0.32, 0.3), 0.5);
    let down = fract(uv.y / 0.3);
    let side = smoothstep(0.0, 0.03 + blur.x, b.edge.x);
    let shade = (0.7 + 0.35 * chance(b.id)) * mix(0.55, 1.0, smoothstep(0.0, 0.3, down)) * mix(0.7, 1.0, side);
    let edge = rising(0.0, 0.03 + blur.x, b.edge.x, -sign(b.at.x) * vec2f(dpdx(uv.x), dpdy(uv.x)));
    let by = laid(b, uv, side, edge, 0.01 * (1.0 - far), blur, vec2f(0.14), 0.02);
    // Each row ends at once.
    let next = fract((uv.y + vec2f(dpdx(uv.y), dpdy(uv.y))) / 0.3);
    steep += vec3f(next - down, down) * 0.05 * (1.0 - far);
    return vec2f(mix(shade, 0.8, far) * by.x, (down * 0.05 + side * 0.01) * (1.0 - far) + by.y);
  }
  if (kind < 7.5) {
    let blades = cloud(uv * vec2f(22.0, 13.0)) * (1.0 - far) + 0.5 * far;
    let tufts = cloud(uv * 3.0);
    return vec2f(0.55 + 0.35 * blades + 0.3 * cloud(uv * 0.7) + 0.15 * tufts, (blades * 0.004 + tufts * 0.03) * (1.0 - far));
  }
  if (kind > 8.5) {
    // Snow, ice, sand, stone: patches, soft bumps and fine grains.
    let patches = cloud(uv * 1.3) * 0.6 + cloud(uv * 3.1 + 5.0) * 0.4;
    let bumps = cloud(uv * 7.0) * 0.6 + cloud(uv * 15.0 + 3.0) * 0.4;
    let grains = chance(floor(uv * 60.0)) * (1.0 - far);
    var bright = 0.8 + 0.22 * patches + 0.08 * bumps + 0.06 * grains;
    var high = (0.05 * patches + 0.022 * bumps) * (1.0 - far);
    if (kind > 9.5) {
      // Broken: wide cracks with thin ones between them, and a pale edge where it splinters.
      let wide = crack(uv * 1.15 + 3.0) / 1.15;
      let thin = crack(uv * 2.9 + 11.0) / 2.9;
      let thick = 0.012 + 0.03 * cloud(uv * 2.0 + 20.0);
      let soft = max(blur.x, blur.y);
      let first = smoothstep(thick - soft, thick + 0.012 + soft, wide.x);
      let second = mix(0.6, 1.0, smoothstep(0.004 - soft, 0.012 + soft, thin.x));
      let open = min(first, second);
      bright = mix(0.16, bright * mix(1.12, 0.9, smoothstep(thick, thick + 0.12, wide.x)), open);
      let by = select(0.4 * rising(0.004 - soft, 0.012 + soft, thin.x, thin.yz), rising(thick - soft, thick + 0.012 + soft, wide.x, wide.yz), first < second);
      steep = vec3f(by, open) * 0.03 * (1.0 - far);
      high += open * 0.03 * (1.0 - far);
      dull = 0.4 * (1.0 - open) * (1.0 - far);
    }
    return vec2f(bright, high);
  }
  // Water: waves that go different ways.
  let t = g.sunlight.w;
  if (g.look.x > 0.5) {
    // Ridges on ridges, each smaller, turned and faster than the last. The small ones go first with the distance.
    var sum = 0.0;
    var part = 0.5;
    var p = uv * 0.5;
    var right = dpdx(p);
    var down = dpdy(p);
    var by = vec2f(0.0);
    let turn = mat2x2f(1.5, 1.3, -1.3, 1.5);
    for (var i = 0; i < 5; i++) {
      let here = sloped(p + vec2f(t * 0.35, t * 0.2));
      let ridge = 1.0 - abs(here.x * 2.0 - 1.0);
      let next = 1.0 - abs((here.x + vec2f(dot(here.yz, right), dot(here.yz, down))) * 2.0 - 1.0);
      let much = part * (1.0 - smoothstep(0.1, 0.6, max(blur.x, blur.y) * exp2(f32(i))));
      sum += much * ridge * ridge;
      by += much * (next * next - ridge * ridge);
      p = turn * p + 5.3;
      right = turn * right;
      down = turn * down;
      part *= 0.45;
    }
    // Seen flat from far away, steep waves would break into dashes.
    let high = 0.16 * (1.0 - 0.85 * smoothstep(0.01, 0.12, max(blur.x, blur.y)));
    steep = vec3f(by, sum) * high;
    return vec2f(0.75 + 0.35 * sum, sum * high);
  }
  let high = cloud(uv * 1.7 + vec2f(t * 0.5, t * 0.2)) + 0.5 * cloud(uv * 3.9 - vec2f(t * 0.6, t * 0.9));
  return vec2f(0.75 + 0.35 * high, high * 0.12 * (1.0 - far));
}

// The curve of film (after Narkowicz 2015): dark stays deep, and bright never burns out.
fn film(c: vec3f) -> vec3f { return c * (2.51 * c + 0.03) / (c * (2.43 * c + 0.59) + 0.14); }

// How open a place is to the sky, and how much sunlit air is before it: from the four values around it, those that are as far away count.
fn open(pixel: vec2f, far: f32) -> vec2f {
  let most = vec2i(textureDimensions(corners)) - 1;
  let at = pixel * 0.5 - 0.5;
  let part = fract(at);
  var sum = vec3f(0.0001, 0.0, 0.0001);
  for (var i = 0; i < 4; i++) {
    let step = vec2i(i & 1, i >> 1u);
    let c = textureLoad(corners, clamp(vec2i(floor(at)) + step, vec2i(0), most), 0);
    let side = mix(1.0 - part, part, vec2f(step));
    let weight = side.x * side.y * max(0.001, 1.0 - abs(c.y - far) / far * 40.0);
    sum += vec3f(c.xz, 1.0) * weight;
  }
  return sum.xy / sum.z;
}

// Sunlight that the air sends to the eye, more when one looks toward the sun. `part`: what `shafts` found.
fn beams(way: vec3f, part: f32) -> vec3f {
  return g.sunlight.rgb * part * (0.12 + 0.9 * pow(max(dot(way, g.sun.xyz), 0.0), 5.0));
}

// One of the boxes of points that lie on top of each other in `bounces`, at a place between the points.
fn boxed(p: vec3f, box: i32) -> vec4f {
  let place = vec3f(p.x, p.y + f32(box) * g.points.y, p.z) + 0.5;
  return textureSampleLevel(bounces, tile_sampler, place / (g.points.xyz * vec3f(1.0, 14.0, 1.0)), 0.0);
}

// What comes to a place from the side that n shows: sunlight that bounced, for a sun of 1, and how much of the sky is open; and the
// light of lamps.
struct Bounced { sun: vec4f, lamps: vec3f }
fn bounced(at: vec3f, n: vec3f) -> Bounced {
  let p = (at - g.low.xyz) * g.low.w;
  let inside = clamp(p, vec3f(0.0), g.points.xyz - 1.0);
  let out = abs(p - inside);
  let far = min(max(out.x, max(out.y, out.z)) / 12.0, 1.0);
  if (far == 1.0) { return Bounced(vec4f(0.0, 0.0, 0.0, 1.0), vec3f(0.0)); }
  var sun = vec4f(0.0);
  var lamps = vec3f(0.0);
  for (var i = 0; i < 3; i++) {
    // Flat ground and walls only get light from one side.
    if (n[i] * n[i] < 0.002) { continue; }
    let box = i * 2 + select(0, 1, n[i] < 0.0);
    sun += n[i] * n[i] * boxed(inside, box);
    if (g.mirrors[0].w > 0.5) { lamps += n[i] * n[i] * boxed(inside, box + 6).rgb; }
  }
  return Bounced(mix(sun, vec4f(0.0, 0.0, 0.0, 1.0), far), lamps * (1.0 - far));
}

// How bright the sky and what bounces are on a surface. w: how much of the sky is open.
fn soft(at: vec3f, n: vec3f) -> vec4f {
  let day = max(g.sunlight.r, max(g.sunlight.g, g.sunlight.b));
  let around = mix(g.sky.rgb * 0.25 + 0.04 * day, g.sky.rgb * 0.45 + 0.14 * day, n.y * 0.5 + 0.5);
  if (g.low.w == 0.0) { return vec4f(around, 1.0); }
  let here = bounced(at, n);
  return vec4f(around * max(here.sun.a, 0.12) + here.sun.rgb * g.sunlight.rgb * 5.5 / PI + here.lamps, here.sun.a);
}

// The lights that reach a place: where their list begins in `cells`, and how many there are. The world is cut into cells that come
// again after 32, and after 8 upward: no light is too far away for its list, as it is dark there.
fn close_by(at: vec3f) -> vec2i {
  if (g.sky.w == 0.0) { return vec2i(0); }
  let cell = vec3i(floor(at * g.valley.z)) & vec3i(31, 7, 31);
  let head = vec4i(textureLoad(cells, vec2i(cell.x + cell.y * 32, cell.z), 0));
  return vec2i(head.x + head.y * 256, head.z);
}
fn listed(list: vec2i, n: i32) -> i32 {
  let at = list.x + (n >> 2u);
  return i32(textureLoad(cells, vec2i(at & 255, at >> 8u), 0)[n & 3]);
}

// How bright a lamp is at a place. `to`: the way from there to the lamp.
fn lamp(i: i32, to: vec3f, far: f32) -> vec3f {
  var fade = clamp(1.0 - far / g.lights[i].reach, 0.0, 1.0);
  let beam = g.lights[i].beam;
  if (beam > 0.0) { fade *= smoothstep(beam, mix(beam, 1.0, 0.5), dot(to, g.lights[i].way) / -max(far, 0.001)); }
  // Bright in a wide pool, then softer, and exactly 0 at the end of its reach.
  let near = far / (g.lights[i].reach * 0.35);
  return g.lights[i].color * fade * fade * 20.0 / (1.0 + near * near);
}

// How much fog there is on a way that begins at the eye. It lies in valleys, and the hills look out of it.
fn foggy(way: vec3f) -> f32 {
  var away = length(way) / max(g.eye.w, 0.001);
  if (g.valley.y > 0.0) {
    let low = max((g.eye.y - g.valley.x) * g.valley.y, 0.0);
    let to = max((g.eye.y + way.y - g.valley.x) * g.valley.y, 0.0);
    // The mean on the way of what gets thinner with the height.
    let thick = select((exp(-low) - exp(-to)) / (to - low), exp(-low), abs(to - low) < 0.01);
    away *= 1.0 + 4.0 * thick;
  }
  return select(0.0, 1.0 - exp(-away * away), g.eye.w > 0.0);
}

// The picture that mirrors show: simpler, and half as large.
@fragment fn seen_fs(in: Lit, @builtin(front_facing) front: bool) -> @location(0) vec4f {
  let card = in.surface.z > BARK + 0.5 && in.surface.z < 99.0;
  if (card && textureSampleGrad(painted, tile_sampler, in.uv, i32(in.surface.z - BARK - 0.5), dpdx(in.uv), dpdy(in.uv)).a < 0.5) { discard; }
  if (g.valley.w < 0.5) { return vec4f(0.0); }
  let land = faces(in);
  let n = select(normalize(in.normal) * select(-1.0, 1.0, front), land.n, in.ground.x > 0.5);
  let across = abs(in.local_normal);
  let uv = select(select(in.local.xy, in.local.zy, across.x > across.z), in.local.xz, across.y > max(across.x, across.z));
  let bare = in.surface.z > 99.0;
  let layer = i32(max(in.surface.z - 99.5, 0.0));
  let wide = g.tiles[layer >> 2u][layer & 3];
  let place = select(select(vec2f(uv.x, -uv.y), uv, across.y > max(across.x, across.z)) / max(wide, 0.001) + 0.5, in.uv, wide == 0.0);
  let paint = textureSample(paints, tile_sampler, place, layer).rgb;
  // Waves, grass, grains and cracks cost much and hardly show in a mirror.
  let simple = select(0.0, in.surface.z, in.surface.z < 6.5);
  var color = in.color.rgb * select(vec3f(pattern(simple, uv, max(fwidth(uv), vec2f(0.0001))).x), paint, bare);
  let to_eye = g.eye.xyz - in.world;
  let lx = dpdx(in.local);
  let ly = dpdy(in.local);
  var glow = in.color.rgb * in.color.w;
  if (in.surface.x > 1.5) {
    let c = covered(in, Cover(color, 1.0, color * in.color.w, 0.0, n), n, select(in.local_normal, n, in.ground.x > 0.5), lx, ly, vec3f(0.0), vec3f(0.0));
    color = c.color;
    glow = c.glow;
  }
  if (in.ground.x > 0.5 && g.woods[0].color.w > 0.0) {
    let wood = wooded(in.world, n, normalize(to_eye), length(to_eye));
    color = mix(color, wood.rgb * 0.7, wood.a);
  }
  let p = g.sun_view * vec4f(in.world + n * g.sun.w * 3.0, 1.0);
  let sun = textureSampleCompareLevel(shadow_map, shadow_sampler, vec2f(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5) * half_map(), p.z);
  var light = max(dot(n, g.sun.xyz), 0.0) * sun * g.sunlight.rgb * 5.5 / PI;
  let close = close_by(in.world);
  for (var k = 0; k < close.y; k++) {
    let i = listed(close, k);
    let to = g.lights[i].at - in.world;
    let far = length(to);
    let here = lamp(i, to, far);
    if (here.r + here.g + here.b > 0.0) {
      let back = select(0.04, 0.0, g.lights[i].line > 15.5);
      light += here * (max(dot(n, to / max(far, 0.001)), 0.0) * lamplit(i, in.world, n, 0.0, 1) / PI + back);
    }
  }
  light += soft(in.world + n * 0.75 / max(g.low.w, 0.001), n).rgb;
  let away = in.world - g.eye.xyz;
  return vec4f(mix(color * light + glow, sky(normalize(away)), foggy(away)), 1.0);
}

// What a mirror shows: follows the way through the picture of this moment. w: how sure it is, 0 when the way leaves the picture.
// `own`: nearer things do not count, as a round mirror would meet itself.
fn shown(start: vec3f, way: vec3f, rough: f32, most: f32, own: f32) -> vec4f {
  // How far something is from the eye, from its depth.
  let z = vec3f(g.view[0].z, g.view[1].z, g.view[2].z);
  let w = vec3f(g.view[0].w, g.view[1].w, g.view[2].w);
  let a = dot(z, w) / dot(w, w);
  let b = g.view[3].z - a * g.view[3].w;
  let begin = g.view * vec4f(start, 1.0);
  // Ways that come back to the eye end before it.
  let back = dot(w, way);
  let long = min(begin.w * 3.0 + 5.0, select(1e6, begin.w * 0.9 / max(-back, 0.0001), back < 0.0));
  let to = g.view * vec4f(start + way * long, 1.0);
  let first = vec3f(begin.xy / begin.w, 1.0 / begin.w);
  let last = vec3f(to.xy / to.w, 1.0 / to.w);
  let size = vec2f(textureDimensions(deep));
  // Most of the way is often outside of the picture.
  let run = last.xy - first.xy;
  let edge = (select(vec2f(-1.0), vec2f(1.0), run > vec2f(0.0)) - first.xy) / select(run, vec2f(1e-9), run == vec2f(0.0));
  let end = clamp(min(edge.x, edge.y), 0.0, 1.0);
  var before = 0.0;
  // None is moved by chance, which would show as dots.
  let many = i32(clamp(length(run * 0.5 * size) * end / 2.5, 8.0, most));
  for (var i = 1; i <= many; i++) {
    let part = f32(i) / f32(many);
    // Small steps first: what stands on a mirror must touch its picture.
    let t = part * (0.5 + 0.5 * part) * end;
    let p = mix(first, last, t);
    let there = b / (textureLoad(deep, vec2i((p.xy * vec2f(0.5, -0.5) + 0.5) * size), 0).x - a);
    let far = 1.0 / p.z;
    if (far > there * 1.002) {
      // Somewhere since the last step it went behind something.
      var low = before;
      var high = t;
      for (var k = 0; k < 5; k++) {
        let middle = mix(first, last, (low + high) * 0.5);
        let depth = b / (textureLoad(deep, vec2i((middle.xy * vec2f(0.5, -0.5) + 0.5) * size), 0).x - a);
        if (1.0 / middle.z > depth) { high = (low + high) * 0.5; } else { low = (low + high) * 0.5; }
      }
      let hit = mix(first, last, high);
      let uv = hit.xy * vec2f(0.5, -0.5) + 0.5;
      let depth = b / (textureLoad(deep, vec2i(uv * size), 0).x - a);
      // It can also have passed behind something that is nearer to the eye.
      if (1.0 / hit.z - depth < 0.03 * depth + 0.1) {
        let side = min(uv, 1.0 - uv);
        let place = g.back * vec4f(hit.xy, textureLoad(deep, vec2i(uv * size), 0).x, 1.0);
        if (length(place.xyz / place.w - start) < own) { return vec4f(0.0); }
        let sure = smoothstep(0.0, 0.08, min(side.x, side.y)) * smoothstep(0.5, 0.0, -back / length(w));
        // The rougher the mirror and the longer the way, the less sharp.
        let blur = rough * rough * high * length(run * size) * 0.08 / size;
        var color = vec3f(0.0);
        for (var k = 0; k < 8; k++) {
          let angle = f32(k) * 2.399963;
          color += textureSampleLevel(seen, tile_sampler, uv + vec2f(cos(angle), sin(angle)) * sqrt(f32(k) / 8.0) * blur, 0.0).rgb;
        }
        return vec4f(color / 8.0, sure);
      }
    }
    before = t;
  }
  return vec4f(0.0);
}

// Where in such a picture a way goes, at least so many of its pixels from the ends, where the other end would show.
fn turned(way: vec3f, edge: f32) -> vec2f {
  let down = acos(clamp(way.y / max(length(way), 1e-6), -1.0, 1.0)) / PI;
  return vec2f(atan2(way.z, way.x) / (2.0 * PI), clamp(down, edge / 128.0, 1.0 - edge / 128.0));
}

// What one sees on the way from a place, in a picture of `rooms`. That was seen from another place, so the way goes to where it
// meets what the picture shows. How far away that is says the picture too, so a few steps find it.
fn pictured(which: i32, at: vec3f, way: vec3f, rough: f32) -> vec3f {
  let apart = at - g.mirrors[which].xyz;
  let b = dot(apart, way);
  let c = dot(apart, apart);
  var to = way;
  for (var i = 0; i < 4; i++) {
    let far = textureSampleLevel(rooms, tile_sampler, turned(to, 1.0), which, 1.0).a;
    // The sky is the same from everywhere.
    if (far > 500.0) { break; }
    let old = to;
    to = apart + way * (sqrt(max(b * b - c + far * far, 0.0)) - b);
    if (i > 0 && dot(to - old, to - old) < 1e-4 * far * far) { break; }
  }
  let blur = log2(1.0 + rough * rough * 90.0);
  return textureSampleLevel(rooms, tile_sampler, turned(to, exp2(ceil(blur)) * 0.5), which, blur).rgb;
}

// What the two best of these pictures show. w: 0 where no place with a picture can be seen.
// `free`: a place near it that is not inside of something.
fn mirrored_in(at: vec3f, free: vec3f, way: vec3f, rough: f32) -> vec4f {
  let p = clamp((free - g.low.xyz) * g.low.w, vec3f(0.0), g.points.xyz - 1.0);
  let all = mat2x4f(boxed(p, 12), boxed(p, 13));
  var best = vec3f(0.0);
  var which = vec2i(0);
  for (var i = 0; i < i32(g.points.w); i++) {
    let w = all[i >> 2u][i & 3];
    if (w > best.x) {
      best = vec3f(w, best.xy);
      which = vec2i(i, which.x);
    } else if (w > best.y) {
      best = vec3f(best.x, w, best.y);
      which.y = i;
    } else { best.z = max(best.z, w); }
  }
  if (best.x == 0.0) { return vec4f(0.0); }
  // Less by the third, so that none comes or goes at once.
  let part = max((best.y - best.z) / max(best.x + best.y - 2.0 * best.z, 1e-9) - 0.1, 0.0) * 1.25;
  var color = pictured(which.x, at, way, rough);
  if (part > 0.0) { color = mix(color, pictured(which.y, at, way, rough), part); }
  return vec4f(color, 1.0);
}

// Cards of leaves. w: how much of this pixel they hide.
@fragment fn leaf_fs(in: Lit) -> @location(0) vec4f {
  let px = dpdx(in.uv);
  let py = dpdy(in.uv);
  let s = textureSampleGrad(painted, tile_sampler, in.uv, i32(in.surface.z - BARK - 0.5), px, py);
  let hides = clamp((s.a - 0.5) / max(fwidth(s.a), 0.02) + 0.5, 0.0, 1.0);
  if (hides < 0.02) { discard; }
  let to_eye = g.eye.xyz - in.world;
  let v = normalize(to_eye);
  let color = in.color.rgb * s.x * 1.9;
  let dx = dpdx(in.world);
  let dy = dpdy(in.world);
  let turned = px.x * py.y - px.y * py.x;
  let right = (dx * py.y - dy * px.y) * sign(turned);
  let down = (dy * px.x - dx * py.x) * sign(turned);
  let bend = s.yz * 2.0 - 1.0;
  let n = normalize(normalize(in.normal) + 0.75 * (bend.x * right / max(length(right), 1e-20) + bend.y * down / max(length(down), 1e-20)));
  let sun = g.sun.xyz;
  let shadow = sunlit(in.world, sun, in.screen.xy, 4) * cloudless(in.world);
  // Leaves are thin: light from behind them comes through, and more yellow than it was.
  let facing = dot(n, sun);
  let through = vec3f(1.15, 1.25, 0.45) * (0.28 * max(-facing, 0.0) + 0.5 * pow(max(dot(-v, sun), 0.0), 4.0));
  let glint = 0.012 * s.x * pow(max(dot(n, normalize(v + sun)), 0.0), 20.0);
  var light = g.sunlight.rgb * mix(3.0, 5.5, g.look.x) * shadow * (color / PI * (max(facing * 0.85 + 0.15, 0.0) + through) + glint);
  let close = close_by(in.world);
  for (var k = 0; k < close.y; k++) {
    let i = listed(close, k);
    let to = g.lights[i].at - in.world;
    let far = length(to);
    let here = lamp(i, to, far);
    if (here.r + here.g + here.b > 0.0) {
      let l = to / max(far, 0.001);
      light += here * color / PI * (0.25 + 0.75 * max(dot(n, l), 0.0)) * lamplit(i, in.world, l, scatter(in.screen.xy) * 2.0 * PI, 6);
    }
  }
  var free = 1.0;
  var air_lit = 0.0;
  if (g.look.x > 0.5) {
    let here = open(in.screen.xy, length(to_eye));
    free = 0.35 + 0.65 * here.x;
    air_lit = here.y;
  }
  light += free * color * soft(in.world + (n * 0.4 + v * 0.5) / max(g.low.w, 0.001), n).rgb;
  var air = sky(-v);
  if (g.valley.y > 0.0 && v.y > 0.0) { air = sky(normalize(vec3f(-v.x, 0.0, -v.z))); }
  if (g.look.x > 0.5) {
    light = film(light + beams(-v, air_lit));
    air = film(air + beams(-v, air_lit));
  }
  return vec4f(mix(light + in.color.rgb * in.color.w, air, foggy(-to_eye)), hides);
}

@fragment fn thing_fs(in: Lit, @builtin(front_facing) front: bool) -> @location(0) vec4f {
  let land = faces(in);
  let is_land = in.ground.x > 0.5;
  let across = abs(in.local_normal);
  var uv = in.local.xy;
  if (across.y > across.x && across.y > across.z) { uv = in.local.xz; } else if (across.x > across.z) { uv = in.local.zy; }
  let bare = in.surface.z > 99.0;
  let bark = abs(in.surface.z - BARK) < 0.5;
  if (bark) { uv = in.uv; }
  // Hills: grass where one can walk, and rock where it is steep.
  let blades = in.surface.z > 15.0 && !bare && !bark;
  let leaves = abs(in.surface.z - LEAVES) < 0.5;
  let hills = in.surface.z > 11.5 && !bare && !blades && !leaves && !bark;
  var plain = select(normalize(in.normal) * select(-1.0, 1.0, front || blades), land.n, is_land);
  let stone = select(0.0, smoothstep(0.2, 0.34, 1.0 - plain.y + 0.14 * (again(in.world.xz, 1638.0) - 0.5)), hills);
  let steps = fwidth(in.local);
  let most = max(steps.x, max(steps.y, steps.z));
  let whole = fwidth(uv);
  // Where a round thing takes its pattern from another side, the next pixel has another part of it, and says nothing about a slope.
  let seam = max(whole.x, whole.y) > most;
  let blur = max(min(whole, vec2f(most)), vec2f(0.0001));
  var look = pattern(select(select(in.surface.z, 7.0, hills), 0.0, bare || blades || leaves), uv, blur);
  if (stone > 0.0) { look = mix(look, pattern(9.0, in.world.xz + in.world.y * vec2f(0.5, 0.8), blur), stone); }
  if (is_land && land.worn != 0.0) { look = mix(look, pattern(9.0, in.world.xz, blur), min(abs(land.worn) * 1.5, 1.0)); }
  if (g.look.x < 0.5 || hills || is_land) { steep = vec3f(0.0); }
  let to_eye = g.eye.xyz - in.world;
  let v = normalize(to_eye);
  if (leaves) {
    // Far away single leaves would only flicker, and much further away whole branches.
    let pixel = length(to_eye) / (length(vec3f(g.view[0].y, g.view[1].y, g.view[2].y)) * f32(textureDimensions(corners).y));
    let fine = 1.0 - smoothstep(0.03, 0.12, pixel);
    let thick = 1.0 - smoothstep(0.1, 0.4, pixel);
    var many = 0.5;
    if (thick > 0.0) { many += (cloud3(in.local * 2.7 + 2.0) - 0.5) * 0.55 * thick; }
    if (fine > 0.0) { many += (cloud3(in.local * 9.7) - 0.5) * 0.45 * fine; }
    // At its edges one sees through.
    if (many < max(0.92 - 0.9 * abs(dot(plain, v)), 0.36) * thick) { discard; }
    // Between the sprigs one looks into the dark crown.
    let deep_in = select(1.0, mix(0.45, 1.0, smoothstep(45.0, 90.0, length(to_eye))), g.look.x > 0.5);
    look = vec2f((0.2 + 1.4 * many) * deep_in, many * 0.3 * thick);
  }
  // Nothing real has one even color, or is equally smooth everywhere, or perfectly flat.
  var worn = 0.5;
  let coarse = max(blur.x, blur.y);
  if (g.look.x > 0.5 && !bare && !is_land && !blades && coarse < 0.4) {
    let large = cloud(uv * 3.7);
    let small = cloud(uv * 17.0);
    worn = mix(cloud(uv * 0.9 + 4.0) * 0.5 + large * 0.3 + small * 0.2, 0.5, smoothstep(0.1, 0.4, coarse));
    let fine = 1.0 - smoothstep(0.008, 0.04, coarse);
    look.y += (large * 0.008 + small * 0.0022) * fine * smoothstep(0.25, 0.6, in.surface.y);
  }
  // The slope of the surface, from how its height changes from one pixel to the next.
  let dx = dpdx(in.world);
  let dy = dpdy(in.world);
  let lx = dpdx(in.local);
  let ly = dpdy(in.local);
  let rx = cross(dy, plain);
  let ry = cross(plain, dx);
  let size = dot(dx, rx);
  let du = dpdx(in.uv);
  let dv = dpdy(in.uv);
  if (g.look.x > 0.5 && in.ground.z > 0.0 && !is_land && !leaves) {
    // Near its edges a side of a box turns a little toward the next one, unless that is smaller than a pixel.
    let edge = min(min(in.ground.y, in.ground.z) * 0.24, 0.035);
    let out = clamp((abs(in.uv) - in.ground.yz + edge) / edge, vec2f(0.0), vec2f(1.0)) * sign(in.uv) * min(edge / max(length(du) + length(dv), 1e-6), 1.0);
    let right = (rx * du.x + ry * dv.x) * sign(size);
    let up = (rx * du.y + ry * dv.y) * sign(size);
    plain = normalize(plain + 0.8 * (out.x * right / max(length(right), 1e-20) + out.y * up / max(length(up), 1e-20)));
  }
  let slope = (rx * (dpdx(look.y - steep.z) + steep.x) + ry * (dpdy(look.y - steep.z) + steep.y)) * select(sign(size), 0.0, seam);
  var n = normalize(max(abs(size), 1e-9) * plain - slope);

  var metal = in.surface.x - 2.0 * floor(in.surface.x * 0.5);
  var rough = in.surface.y;
  var color = in.color.rgb * look.x;
  // Leaves only come here when the whole plant can be seen through.
  if (in.surface.z > BARK + 0.5 && !bare) {
    let s = textureSampleGrad(painted, tile_sampler, in.uv, i32(in.surface.z - BARK - 0.5), dpdx(in.uv), dpdy(in.uv));
    if (s.a < 0.5) { discard; }
    color *= s.x * 1.9;
  }
  if (leaves) { rough = 1.0; }
  if (hills && g.look.x > 0.5) {
    let p = in.local.xz;
    let px = dpdx(p);
    let py = dpdy(p);
    let turf = turfed(p, px, py);
    let soil = textureSampleGrad(painted, tile_sampler, p / 1.3, 6, px / 1.3, py / 1.3);
    color = grown(in, in.color.rgb, look.x, 1.0 - plain.y, land.ridge, stone, turf, soil);
    let bend = mix(turf.yz, soil.yz, worn_out(meadow(in.world.xz), 1.0 - plain.y, land.ridge)) * 2.0 - 1.0;
    n = normalize(n + 0.9 * (1.0 - stone) * vec3f(bend.x, 0.0, bend.y));
  } else if (g.look.x > 0.5 && abs(in.surface.z - TURF) < 0.5 && across.y > max(across.x, across.z)) {
    // A lawn.
    let turf = turfed(uv, dpdx(uv), dpdy(uv));
    let m = meadow(in.world.xz);
    color = in.color.rgb * mix(vec3f(1.0), vec3f(1.5, 1.2, 0.8), turf.w) * turf.x * 2.0 * mix(vec3f(0.85, 0.95, 0.9), vec3f(1.15, 1.04, 0.85), m.x);
    n = normalize(n + 0.9 * plain.y * vec3f(turf.y * 2.0 - 1.0, 0.0, turf.z * 2.0 - 1.0));
  } else if (hills || (blades && g.look.x < 0.5)) {
    // Seen from afar, no meadow is one even green.
    let wide = again(in.world.xz, 86.0) * 0.6 + again(in.world.xz, 369.0) * 0.4;
    color = mix(color * mix(vec3f(0.72, 0.8, 0.8), vec3f(1.3, 1.14, 0.9), wide), vec3f(0.27, 0.25, 0.23) * look.x * (0.7 + 0.6 * wide), stone);
  }
  if (is_land && land.worn != 0.0) {
    // Near, its edges are uneven, and far away a pixel holds some of both.
    let fine = again(in.world.xz, 4506.0) * 0.6 + again(in.world.xz, 1434.0) * 0.4;
    let far = length(to_eye);
    let part = mix(smoothstep(0.3, 0.7, abs(land.worn) + (fine - 0.5) * 0.5), abs(land.worn), smoothstep(60.0, 200.0, far));
    let wet = smoothstep(150.0, 350.0, far) * in.local_normal.x * 2.0;
    let bed = mix(vec3f(0.12, 0.1, 0.075) * (0.5 + fine), vec3f(0.02, 0.05, 0.06), wet);
    color = mix(color, select(bed, in.normal * (0.8 + 0.5 * fine), land.worn > 0.0) * mix(1.0, look.x, 1.0 - wet), part);
    if (land.worn < 0.0) { rough = mix(rough, 0.2, part * wet); }
  }
  // A texture lies on the sides like a pattern, upright, or where the model says.
  let layer = i32(max(in.surface.z - 99.5, 0.0));
  let wide = g.tiles[layer >> 2u][layer & 3];
  let place = select(select(vec2f(uv.x, -uv.y), uv, across.y > max(across.x, across.z)) / max(wide, 0.001) + 0.5, in.uv, wide == 0.0);
  let px = dpdx(place);
  let py = dpdy(place);
  if (bare) {
    let paint = textureSampleGrad(paints, tile_sampler, place, layer, px, py);
    let relief = textureSampleGrad(reliefs, tile_sampler, place, layer, px, py);
    color *= paint.rgb;
    rough *= paint.a;
    metal *= relief.b;
    // Which way the picture goes to the right and down, seen in the world.
    let right = (rx * px.x + ry * py.x) * sign(size);
    let down = (rx * px.y + ry * py.y) * sign(size);
    let long = sqrt(max(max(dot(right, right), dot(down, down)), 1e-20));
    let bend = relief.rg * 2.0 - 1.0;
    n = normalize((right * bend.x - down * bend.y) / long + plain * sqrt(max(1.0 - dot(bend, bend), 0.01)));
  } else if (g.look.x > 0.5 && !is_land) {
    color *= 0.82 + 0.36 * worn;
    rough = clamp(rough * (0.8 + 0.4 * worn) + dull, 0.03, 1.0);
  }

  var glow = in.color.rgb * in.color.w;
  if (in.surface.x > 1.5) {
    let c = covered(in, Cover(color, rough, glow, metal, n), plain, select(in.local_normal, plain, is_land), lx, ly, rx * sign(size), ry * sign(size));
    color = c.color;
    rough = c.rough;
    glow = c.glow;
    metal = c.metal;
    n = c.n;
  }

  var dark = 1.0;
  if (is_land && g.look.x > 0.5 && g.woods[0].color.w > 0.0 && length(to_eye) > 760.0) {
    let wood = wooded(in.world, plain, v, length(to_eye));
    let crowns = mix(0.5, again(in.world.xz, 1000.0), 1.0 - smoothstep(1.0, 4.0, max(blur.x, blur.y))) * 0.6 + again(in.world.xz, 150.0) * 0.4;
    color = mix(color, wood.rgb * (0.5 + crowns), wood.a);
    rough = mix(rough, 1.0, wood.a);
    // One sees their sides, and the shadows between them.
    n = normalize(mix(n, normalize(v + vec3f(0.0, 0.6, 0.0)), wood.a * 0.7));
    dark = mix(1.0, 0.45, wood.a);
  }

  var light = shine(n, v, g.sun.xyz, color, metal, rough) * g.sunlight.rgb * mix(3.0, 5.5, g.look.x) * sunlit(in.world, plain, in.screen.xy, select(8, 12, g.look.x > 0.5)) * cloudless(in.world) * dark
    // Where the light only grazes a surface, the shadow map leaves specks.
    * mix(1.0, smoothstep(0.0, 0.15, dot(plain, g.sun.xyz)), g.look.x);
  // Leaves let some of the light through that comes from behind them.
  if (leaves || (blades && g.look.x > 0.5)) { light += color * vec3f(1.1, 1.2, 0.5) * g.sunlight.rgb * 0.8 * pow(max(dot(-v, g.sun.xyz), 0.0), 3.0); }
  var lamps = vec3f(0.0);
  let close = close_by(in.world);
  for (var k = 0; k < close.y; k++) {
    let i = listed(close, k);
    let to = g.lights[i].at - in.world;
    let far = length(to);
    let here = lamp(i, to, far);
    if (here.r + here.g + here.b > 0.0) {
      light += shine(n, v, to / max(far, 0.001), color, metal, rough) * here * lamplit(i, in.world, plain, scatter(in.screen.xy) * 2.0 * PI, 6);
      if (g.lights[i].line < 15.5) { lamps += here; }
    }
  }
  // The sky lights everything a little, more from above, and mirrors in smooth surfaces.
  let day = max(g.sunlight.r, max(g.sunlight.g, g.sunlight.b));
  // A little away from the surface and toward the eye, where nothing can be in between, or points behind walls would count.
  let at = in.world + (plain * 0.4 + v * 0.5) / max(g.low.w, 0.001);
  let here = soft(at, n);
  // The light of lamps that move comes back too, where walls are near and not open sky.
  let around = here.rgb + lamps * 0.08 * (1.0 - here.a);
  let base = mix(vec3f(0.04), color, metal);
  let mirror = base + (max(vec3f(1.0 - rough), base) - base) * pow(1.0 - max(dot(n, v), 0.0), 5.0);
  // Only the real style has the picture of the corners, and what one can see through is not in it.
  var air_lit = 0.0;
  var free = select(1.0, land.free, is_land);
  if (g.look.x > 0.5 && in.surface.w >= 1.0) {
    let here = open(in.screen.xy, length(to_eye));
    free *= here.x;
    air_lit = here.y;
  }
  var back = reflect(-v, n);
  var mirrored = sky(back) + 0.1 * day;
  if (g.low.w > 0.0) {
    // What goes into the surface comes out again.
    let out = back - 2.0 * min(dot(back, plain), 0.0) * plain;
    var close = vec4f(0.0);
    var wide = vec4f(0.0);
    // Where a mirror hardly shows, the long way through the picture is not worth it.
    let worth = smoothstep(0.04, 0.08, max(mirror.r, max(mirror.g, mirror.b)) * (1.0 - rough)) * smoothstep(0.45, 0.3, rough);
    if (worth > 0.0) {
      // Few steps cut pieces off what stands on a flat floor. Waves hide that, and a harbor would take a third longer with more.
      let most = select(16.0, 48.0, dot(n, plain) > 0.99999);
      // How far it is to the middle of its roundness.
      let bent = length(dpdx(in.normal)) + length(dpdy(in.normal));
      let round = (length(dx) + length(dy)) / max(bent, 1e-6);
      close = shown(in.world + plain * 0.004 * length(to_eye), out, rough, most, select(0.0, round, round < 20.0 && !is_land));
      if (close.a < 0.99 && g.points.w > 0.5) { wide = mirrored_in(in.world, at, out, rough); }
      close.a *= worth;
      wide.a *= worth;
    }
    // Something rough shows no picture, only how bright it is around it. Behind a clear picture nothing else shows.
    let dim = smoothstep(0.7, 0.85, rough);
    if (dim == 1.0) {
      mirrored = around;
    } else if ((1.0 - close.a) * (1.0 - wide.a) > 0.01) {
      let there = bounced(at, out);
      mirrored = mirrored * max(there.sun.a, 0.05) + there.sun.rgb * g.sunlight.rgb * 5.5 / PI + there.lamps + lamps * 0.08 * (1.0 - there.sun.a);
      mirrored = mix(mirrored, around, dim);
    }
    mirrored = mix(mix(mirrored, wide.rgb, wide.a), close.rgb, close.a);
  }
  // In a corner light goes to and fro between its sides, and the brighter they are the less dark it is (after Jimenez 2016).
  let lost = ((free * (2.0404 * color - 0.3324) + 0.6417 - 4.7951 * color) * free + 2.7552 * color + 0.6903) * free;
  let corner = select(vec3f(free), max(vec3f(free), lost), g.low.w > 0.0);
  light += corner * color * (1.0 - metal) * around + free * mirror * mix(mirrored, around, rough);
  var air = sky(-v);
  // Over hills, fog has the color of the sky above it, or its edge would show against that.
  if (g.valley.y > 0.0 && v.y > 0.0) { air = sky(normalize(vec3f(-v.x, 0.0, -v.z))); }
  if (g.look.x > 0.5) {
    light = film(light + beams(-v, air_lit));
    air = film(air + beams(-v, air_lit));
  }
  // What glows stays brighter than white, for its halo.
  light += glow;

  let fog = foggy(-to_eye);
  // The last number says how much of this belongs in the bloom: only what glows. For what one can see through, it is the opacity.
  let last = select(min(max(in.color.w, max(glow.r, max(glow.g, glow.b))), 1.0) * (1.0 - fog), in.surface.w, in.surface.w < 1.0);
  return vec4f(mix(light, air, fog), last);
}

// ---- Smoke and the like

struct Puff {
  @builtin(position) screen: vec4f,
  @location(0) uv: vec2f,
  @location(1) @interpolate(flat) color: vec4f, // w: opacity
  @location(2) @interpolate(flat) air: vec4f,   // what is in between; w: how much
  @location(3) @interpolate(flat) more: vec4f,  // how lumpy it is, below 0 for a drop, 2 for a leaf; which one; how `deep` counts
  @location(4) place: vec4f,                    // on the screen; z: how large it is
}

// A flat spot that faces the eye. Its light is worked out once for all of it.
@vertex fn puff_vs(t: Thing) -> Puff {
  let way = g.eye.xyz - t.place.xyz;
  let far = length(way);
  let to = way / max(far, 0.001);
  let drop = t.turn.y < 0.0;
  let right = normalize(cross(vec3f(0.0, 1.0, 0.0), to) + vec3f(0.00001, 0.0, 0.0));
  let up = select(cross(to, right), vec3f(0.0, 1.0, 0.0), drop);
  let uv = sign(t.at.xz);
  let spin = vec2f(cos(t.turn.x), sin(t.turn.x));
  // A streak is long first and turned then, and looks like a ball.
  let streak = t.turn.y > 2.5;
  let long = select(uv, uv * t.surface.zw, streak);
  let turned = vec2f(long.x * spin.x - long.y * spin.y, long.x * spin.y + long.y * spin.x) * select(t.surface.zw, vec2f(1.0), streak);
  let world = t.place.xyz + right * turned.x + up * turned.y;
  var light = g.sky.rgb * 0.5 + g.sunlight.rgb * mix(0.55, 0.9, g.look.x);
  let close = close_by(t.place.xyz);
  for (var k = 0; k < close.y; k++) {
    let i = listed(close, k);
    let to = g.lights[i].at - t.place.xyz;
    light += lamp(i, to, length(to)) * 0.3;
  }
  var color = t.color.rgb * light;
  var air = sky(-to);
  if (g.look.x > 0.5) {
    color = film(color);
    air = film(air);
  }
  // Not in front of the eye itself, where it would cover everything.
  let near = select(smoothstep(0.4, 2.5, far), smoothstep(0.5, 1.5, far), drop);
  // From a depth on the screen to a distance, see `shown`.
  let w = vec3f(g.view[0].w, g.view[1].w, g.view[2].w);
  let a = dot(vec3f(g.view[0].z, g.view[1].z, g.view[2].z), w) / dot(w, w);
  let place = g.view * vec4f(world, 1.0);
  return Puff(place, uv, vec4f(color + t.color.rgb * t.color.w, t.surface.x * near), vec4f(air, foggy(-way)),
    vec4f(select(t.turn.y, 0.0, streak), t.turn.x * 7.0, a, g.view[3].z - a * g.view[3].w), vec4f(place.xy, t.surface.z, place.w));
}

@fragment fn puff_fs(in: Puff) -> @location(0) vec4f {
  let edge = max(1.0 - dot(in.uv, in.uv), 0.0);
  let ball = edge * edge;
  let lumpy = ball * smoothstep(0.15, 0.75, cloud(in.uv * 1.7 + in.more.y) * 0.65 + cloud(in.uv * 4.1 + in.more.y) * 0.35 + 0.2 * edge);
  let line = (1.0 - abs(in.uv.x)) * (1.0 - in.uv.y * in.uv.y);
  var shape = select(mix(min(ball * 2.5, 1.0), lumpy, clamp(in.more.x, 0.0, 1.0)), line, in.more.x < 0.0);
  if (in.more.x > 1.5) { shape = clamp((0.5 - 0.5 * in.uv.x * in.uv.x - abs(in.uv.y)) * 8.0, 0.0, 1.0); }
  // No line where it meets the ground or a wall.
  if (g.look.x > 0.5 && in.more.x >= 0.0) {
    let size = vec2f(textureDimensions(deep));
    let at = (in.place.xy / in.place.w * vec2f(0.5, -0.5) + 0.5) * size;
    let there = in.more.w / (textureLoad(deep, vec2i(clamp(at, vec2f(0.0), size - 1.0)), 0).x - in.more.z);
    shape *= smoothstep(0.0, 1.0, (there - in.place.w) / in.place.z);
  }
  return vec4f(mix(in.color.rgb, in.air.rgb, in.air.w), in.color.w * shape);
}

// ---- Full screen passes

struct Screen { @builtin(position) at: vec4f, @location(0) uv: vec2f }

@vertex fn screen_vs(@builtin(vertex_index) i: u32) -> Screen {
  let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
  return Screen(vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 1.0, 1.0), uv);
}

// Small stars, always at the same places: at most one in each cell of a cube around the eye. `pixel`: how wide one is.
fn stars(dir: vec3f, pixel: f32) -> f32 {
  let side = side(dir);
  let axis = side / 2;
  let p = vec2f(dir[(axis + 1) % 3], dir[(axis + 2) % 3]) / abs(dir[axis]) * 44.0;
  let cell = floor(p) + f32(side) * 131.0;
  let bright = chance(cell);
  if (bright < 0.8) { return 0.0; }
  let at = 0.25 + 0.5 * vec2f(chance(cell + 31.0), chance(cell + 57.0));
  // Not smaller than a pixel, or they would come and go as one turns.
  let wide = min(44.0 * pixel * (1.1 + 0.9 * smoothstep(0.95, 1.0, bright)), 0.25);
  return smoothstep(wide, 0.0, length(fract(p) - at)) * (0.12 + 1.4 * pow((bright - 0.8) * 5.0, 4.0));
}

@fragment fn sky_fs(in: Screen) -> @location(0) vec4f {
  let far = g.back * vec4f(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0, 1.0, 1.0);
  let dir = normalize(far.xyz / far.w - g.eye.xyz);
  if (g.look.x < 0.5) { return vec4f(sky(dir), 0.0); }
  if (g.look.w > 0.5) { return vec4f(film(sky(dir)), 0.0); }
  // The sky is further away than anything, so this only mixes with what is sky too.
  let night = smoothstep(0.06, 0.02, dot(g.sky.rgb, vec3f(0.3, 0.5, 0.2)));
  var light = 0.0;
  if (night > 0.0 && dir.y > 0.0) {
    let pixel = 1.0 / (length(vec3f(g.view[0].y, g.view[1].y, g.view[2].y)) * f32(textureDimensions(corners).y));
    light = stars(dir, pixel) * night * smoothstep(0.02, 0.35, dir.y) * (1.0 - cloudy(dir));
  }
  return vec4f(film(real_sky(dir, true) + light + beams(dir, open(in.at.xy, length(far.xyz / far.w - g.eye.xyz)).y)), 0.0);
}

// Where in the world a pixel of the depth picture is.
fn spot(pixel: vec2i) -> vec3f {
  let size = vec2i(textureDimensions(deep));
  let at = clamp(pixel, vec2i(0), size - 1);
  let uv = (vec2f(at) + 0.5) / vec2f(size);
  let p = g.back * vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, textureLoad(deep, at, 0).x, 1.0);
  return p.xyz / p.w;
}

// At the edge of the picture there is only one of them.
fn shorter(a: vec3f, b: vec3f, no_a: bool, no_b: bool) -> vec3f {
  return select(b, a, no_b || (!no_a && dot(a, a) < dot(b, b)));
}

// How much sunlit air is between the eye and a place, where there is fog: trees and walls leave dark stripes in it.
fn shafts(to: vec3f, pixel: vec2f) -> f32 {
  if (g.eye.w <= 0.0 || g.look.w > 0.5) { return 0.0; }
  let far = min(length(to), 220.0);
  let way = normalize(to);
  var sum = 0.0;
  for (var i = 0; i < 14; i++) {
    let part = (f32(i) + scatter(pixel)) / 14.0;
    // More of them near the eye, where stripes are thin.
    let at = g.eye.xyz + way * far * part * part;
    let p = g.sun_view * vec4f(at, 1.0);
    var lit = 0.0;
    if (max(abs(p.x), abs(p.y)) < 0.98) {
      lit = textureSampleCompareLevel(shadow_map, shadow_sampler, vec2f(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5) * half_map(), p.z);
    } else { lit = sunlit_far(at, vec3f(0.0)); }
    sum += lit * part * 2.0 / 14.0;
  }
  return sum * (1.0 - exp(-far / g.eye.w));
}

// How much of the sky a place sees, from what stands out around it: the closer, the darker (after Alchemy, McGuire 2011).
@fragment fn corner_fs(in: Screen) -> @location(0) vec4f {
  let at = vec2i(in.at.xy);
  let here = spot(at);
  let to_eye = g.eye.xyz - here;
  let far = length(to_eye);
  let air = shafts(-to_eye, in.at.xy);
  if (textureLoad(deep, at, 0).x >= 1.0) { return vec4f(1.0, far, air, 1.0); }
  // The nearer neighbor lies on the same surface.
  let last = vec2i(textureDimensions(deep)) - 1;
  let dx = shorter(here - spot(at - vec2i(1, 0)), spot(at + vec2i(1, 0)) - here, at.x == 0, at.x == last.x);
  let dy = shorter(here - spot(at - vec2i(0, 1)), spot(at + vec2i(0, 1)) - here, at.y == 0, at.y == last.y);
  let flat = cross(dx, dy);
  let across = select(flat, to_eye, dot(flat, flat) == 0.0);
  let n = normalize(across) * sign(dot(across, to_eye));
  let reach = g.look.y;
  let wide = reach / far * 0.5 * f32(textureDimensions(deep).y) * length(vec3f(g.view[0].y, g.view[1].y, g.view[2].y));
  let first = scatter(in.at.xy) * 2.0 * PI;
  var sum = 0.0;
  for (var i = 0; i < 12; i++) {
    let around = first + f32(i) * 2.39996;
    let to = spot(at + vec2i(vec2f(cos(around), sin(around)) * (f32(i) + 0.7) / 12.0 * wide)) - here;
    let long = dot(to, to);
    sum += max(dot(to, n) - 0.0015 * far, 0.0) / (long + 0.01 * reach * reach) * max(1.0 - long / (reach * reach), 0.0);
  }
  // Some light comes into every corner.
  return vec4f(exp(-sum * reach / 12.0 * 2.6), far, air, 1.0);
}

// The noise has a size of four pixels, so the mean of 16 has none. Other surfaces do not count.
@fragment fn smooth_fs(in: Screen) -> @location(0) vec4f {
  let most = vec2i(textureDimensions(corners)) - 1;
  let far = textureLoad(corners, vec2i(in.at.xy), 0).y;
  var sum = vec3f(0.0);
  for (var i = 0; i < 16; i++) {
    let c = textureLoad(corners, clamp(vec2i(in.at.xy) + vec2i(i & 3, i >> 2u) - 1, vec2i(0), most), 0);
    sum += vec3f(c.xz, 1.0) * max(0.0001, 1.0 - abs(c.y - far) / far * 40.0);
  }
  return vec4f(sum.x / sum.z, far, sum.y / sum.z, 1.0);
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var smooth_sampler: sampler;
@group(0) @binding(2) var bloom: texture_2d<f32>;
@group(0) @binding(3) var<uniform> late: Globals;        // `g`, whose place is taken here
@group(0) @binding(7) var icons: texture_2d_array<f32>; // the pictures of the HUD, their colors as strong as they are solid
@group(0) @binding(4) var wide_bloom: texture_2d<f32>; // the same again, four times as wide
@group(0) @binding(6) var depths: texture_2d<f32>;     // `deep`

const WEIGHTS = array(0.1996, 0.1761, 0.1210, 0.0648, 0.0270, 0.0088);

// What glows, blurred sideways. What it reads is larger, so it takes four samples for each step.
@fragment fn bright_fs(in: Screen) -> @location(0) vec4f {
  let texel = 1.0 / vec2f(textureDimensions(source));
  let step = vec2f(dpdx(in.uv.x), dpdy(in.uv.y));
  var sum = vec3f(0.0);
  for (var i = -5; i <= 5; i++) {
    var here = vec3f(0.0);
    for (var k = 0; k < 4; k++) {
      let part = vec2f(f32(k & 1), f32(k >> 1u)) * 0.5 - 0.25;
      let c = textureSampleLevel(source, smooth_sampler, in.uv + step * (vec2f(f32(i) * 1.5, 0.0) + part), 0.0);
      here += min(c.rgb, vec3f(8.0)) * c.a;
    }
    sum += here * 0.25 * WEIGHTS[abs(i)];
  }
  return vec4f(sum, 1.0);
}

@fragment fn blur_fs(in: Screen) -> @location(0) vec4f {
  var sum = vec3f(0.0);
  for (var i = -5; i <= 5; i++) {
    sum += textureSampleLevel(source, smooth_sampler, in.uv + vec2f(0.0, dpdy(in.uv.y) * f32(i) * 1.5), 0.0).rgb * WEIGHTS[abs(i)];
  }
  return vec4f(sum, 1.0);
}

// After Khronos PBR Neutral: colors below white stay as written, brighter ones fade toward white. White in orange
// is pink, so in the real style each of the three colors ends for itself instead, as on film: the hotter a fire, the more
// yellow, and only what is very bright gets pale.
fn tone(color: vec3f) -> vec3f {
  let peak = max(color.r, max(color.g, color.b));
  if (peak < 0.76) { return color; }
  let new_peak = 1.0 - 0.0576 / (peak + 0.24 - 0.76);
  let white = 1.0 - 1.0 / (0.15 * (peak - new_peak) + 1.0);
  let each = select(1.0 - 0.0576 / (max(color, vec3f(0.76)) - 0.52), color, color < vec3f(0.76));
  let pale = mix(each, vec3f(new_peak), 1.0 - 1.0 / (0.03 * (peak - new_peak) + 1.0));
  return mix(color * new_peak / peak, select(vec3f(new_peak), pale, late.look.x > 0.5), white);
}

// A place of the finished picture. w: how bright it looks.
fn shade(uv: vec2f, halo: vec3f) -> vec4f {
  let c = clamp(tone((textureSampleLevel(source, smooth_sampler, uv, 0.0).rgb + halo) * late.film.x), vec3f(0.0), vec3f(1.0));
  return vec4f(c, sqrt(dot(c, vec3f(0.3, 0.6, 0.1))));
}

// About the same brightness, for less work: most pixels are not at an edge.
fn bright(uv: vec2f, halo: vec3f) -> f32 {
  return sqrt(min(dot(textureSampleLevel(source, smooth_sampler, uv, 0.0).rgb + halo, vec3f(0.3, 0.6, 0.1)) * late.film.x, 1.0));
}

fn finished(uv: vec2f, halo: vec3f) -> vec3f {
  let pixel = 1.0 / vec2f(textureDimensions(source));
  let here = shade(uv, halo);
  var c = here.rgb;
  // Where leaves have holes the samples of a pixel are all the same, so steps remain: blur along them (after FXAA, Lottes 2009).
  let a = bright(uv + pixel * vec2f(-0.5, -0.5), halo);
  let b = bright(uv + pixel * vec2f(0.5, -0.5), halo);
  let d = bright(uv + pixel * vec2f(-0.5, 0.5), halo);
  let e = bright(uv + pixel * vec2f(0.5, 0.5), halo);
  let low = min(min(a, b), min(d, e));
  let high = max(max(a, b), max(d, e));
  if (high - low > max(0.04, high * 0.12)) {
    let way = vec2f((d + e) - (a + b), (a + d) - (b + e));
    let along = clamp(way / (min(abs(way.x), abs(way.y)) + 0.03 * (a + b + d + e) + 0.01), vec2f(-6.0), vec2f(6.0)) * pixel;
    let near = (shade(uv - along / 6.0, halo) + shade(uv + along / 6.0, halo)) * 0.5;
    let wide = near * 0.5 + (shade(uv - along * 0.5, halo) + shade(uv + along * 0.5, halo)) * 0.25;
    c = select(wide.rgb, near.rgb, wide.w < low || wide.w > high);
  }
  return c;
}

// As a screen wants it.
fn coded(c: vec3f) -> vec3f { return select(1.055 * pow(c, vec3f(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3f(0.0031308)); }

// The colors as the game wants them.
fn graded(c: vec3f) -> vec3f {
  let gray = vec3f(dot(c, vec3f(0.3, 0.6, 0.1)));
  let d = coded(clamp(mix(gray, c, late.film.z) * late.tint.rgb, vec3f(0.0), vec3f(1.0)));
  return clamp(mix(vec3f(0.45), d, late.film.y), vec3f(0.0), vec3f(1.0));
}

// How large a point becomes that the camera does not see sharply, as a part of the height of the picture, and how near it is.
fn unsharp(uv: vec2f) -> vec2f {
  let z = vec3f(late.view[0].z, late.view[1].z, late.view[2].z);
  let w = vec3f(late.view[0].w, late.view[1].w, late.view[2].w);
  let a = dot(z, w) / dot(w, w);
  let size = vec2f(textureDimensions(depths));
  let deep = textureLoad(depths, vec2i(clamp(uv * size, vec2f(0.0), size - 1.0)), 0).x;
  // 1 by how far away it is. Nothing is near when the focus is very far.
  let near = max((deep - a) / (late.view[3].z - a * late.view[3].w), 0.0);
  return vec2f(min(abs(near - late.film.w) * min(0.06, 3.0 * late.film.w), 0.018), near);
}

@fragment fn final_fs(in: Screen) -> @location(0) vec4f {
  return vec4f(graded(finished(in.uv, textureSampleLevel(bloom, smooth_sampler, in.uv, 0.0).rgb * 0.6)), 1.0);
}

// The same in the real style, as a film would show it.
@fragment fn film_fs(in: Screen) -> @location(0) vec4f {
  let halo = textureSampleLevel(bloom, smooth_sampler, in.uv, 0.0).rgb * 0.6 + textureSampleLevel(wide_bloom, smooth_sampler, in.uv, 0.0).rgb * 0.9;
  var c = finished(in.uv, halo);
  if (late.film.w > 0.0) {
    let size = vec2f(textureDimensions(source));
    let here = unsharp(in.uv);
    var sum = vec4f(textureSampleLevel(source, smooth_sampler, in.uv, 0.0).rgb, 1.0);
    var wide = here.x;
    for (var i = 1; i < 56; i++) {
      let angle = f32(i) * 2.399963;
      let far = sqrt(f32(i) / 56.0) * 0.018;
      let to = in.uv + vec2f(cos(angle) * size.y / size.x, sin(angle)) * far;
      // What is not sharp reaches over its edges, but not over what is nearer.
      let seen = unsharp(to);
      let there = select(seen.x, min(seen.x, here.x), seen.y < here.y);
      let part = smoothstep(far - 0.002, far + 0.001, there);
      sum += vec4f(min(textureSampleLevel(source, smooth_sampler, to, 0.0).rgb, vec3f(8.0)), 1.0) * part;
      wide = max(wide, there * part);
    }
    c = mix(c, clamp(tone((sum.rgb / sum.a + halo) * late.film.x), vec3f(0.0), vec3f(1.0)), smoothstep(0.5, 1.5, wide * size.y));
  }
  // Cool shadows and warm light, and darker toward the corners.
  let side = in.uv - 0.5;
  let light = dot(c, vec3f(0.3, 0.6, 0.1));
  c = max(mix(vec3f(light), c, 1.1), vec3f(0.0)) * mix(vec3f(0.9, 0.98, 1.12), vec3f(1.03, 1.0, 0.97), smoothstep(0.0, 0.35, light));
  c = graded(c * (1.0 - 1.1 * dot(side, side) * dot(side, side)));
  // A little more contrast, and less than one step of noise, so that the sky has no bands.
  c = mix(c, c * c * (3.0 - 2.0 * c), 0.16);
  return vec4f(c + (scatter(in.at.xy) - 0.5) / 255.0, 1.0);
}

@fragment fn copy_fs(in: Screen) -> @location(0) vec4f {
  return vec4f(textureSampleLevel(source, smooth_sampler, in.uv, 0.0).rgb, 1.0);
}

// ---- Flat boxes with round corners, letters and pictures, see `Rect` in src/text.rs

struct Flat {
  @builtin(position) at: vec4f,
  @location(0) color: vec4f,
  @location(1) place: vec2f,                      // in pixels, from the middle
  @location(2) @interpolate(flat) shape: vec4f,   // half the size, the radius, and how thick the edge is, or what else it is
  @location(3) uv: vec2f,
  @location(4) @interpolate(flat) soft: vec2f,    // below 0 for a box, and then how soft its edge is
}

@vertex fn rect_vs(@builtin(vertex_index) i: u32, @location(0) middle: vec4f, @location(1) shape: vec4f, @location(2) part: vec4f,
  @location(3) color: vec4f, @location(4) clip: vec4f) -> Flat {
  let corner = (vec2f(f32(i & 1u), f32(i >> 1u)) * 2.0 - 1.0) * (shape.xy + 1.0);
  // Both in pixels from here on. What is outside of `clip` is cut off.
  let place = clamp(middle.xy + corner, clip.xy, clip.zw) - middle.xy;
  let at = (middle.xy + place) * middle.zw + vec2f(-1.0, 1.0);
  return Flat(vec4f(at, 0.0, 1.0), color, place, shape, mix(part.xy, part.zw, place / shape.xy * 0.5 + 0.5), part.xy);
}

@fragment fn rect_fs(in: Flat) -> @location(0) vec4f {
  let radius = in.shape.z;
  let q = abs(in.place) - in.shape.xy + radius;
  var out = length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - radius;
  // All are read here, because a graphics card wants to know at once how large a picture is on the screen.
  let near = textureSampleLevel(source, smooth_sampler, in.uv, 0.0).r;
  let drawn = textureSample(icons, smooth_sampler, in.uv, u32(max(-in.shape.w - 1.0, 0.0)));
  if (in.soft.x < 0.0) {
    if (in.shape.w > 0.0) { out = max(out, -out - in.shape.w); }
    let much = clamp(-out / max(in.soft.y, 1.0), 0.0, 1.0);
    return vec4f(in.color.rgb, in.color.a * select(clamp(0.5 - out, 0.0, 1.0), much * much * (3.0 - 2.0 * much), in.soft.y > 1.0));
  }
  if (in.shape.w > 0.0) { return vec4f(in.color.rgb, in.color.a * clamp(0.5 + radius - (1.0 - near) * in.shape.w, 0.0, 1.0)); }
  return vec4f(drawn.rgb / max(drawn.a, 0.001) * in.color.rgb, drawn.a * in.color.a * clamp(0.5 - out, 0.0, 1.0));
}
