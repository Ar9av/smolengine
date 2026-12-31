// Every shader of the engine. The set is fixed and built before the first frame, so none can compile during play.

struct Light { at: vec3f, reach: f32, color: vec3f, pad: f32 } // the color holds how bright it is

struct Globals {
  view: mat4x4f,
  back: mat4x4f,      // from the screen to the world
  sun_view: mat4x4f,
  eye: vec4f,         // w: fog distance, 0 for none
  sun: vec4f,         // toward the sun; w: size of a shadow texel in the world
  sky: vec4f,         // w: number of lights
  sunlight: vec4f,    // w: seconds, for what moves by itself
  lights: array<Light, 16>,
}

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var shadow_map: texture_depth_2d;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;

const PI = 3.14159265;

// ---- Things

struct Thing {
  @location(0) at: vec3f,
  @location(1) normal: vec3f,
  @location(2) place: vec4f,   // w: how far around its rings go
  @location(3) turn: vec4f,
  @location(4) color: vec4f,   // w: glow
  @location(5) surface: vec4f, // opacity, flash, size across, size upward
  @location(6) tint: vec4f,    // w: 1 when it multiplies the color of the thing, and 2 more on a ring
  @location(7) skin: vec4f,    // glow (below 0 for that of the thing), pattern, rough, metal
}

struct Lit {
  @invariant @builtin(position) screen: vec4f,
  @location(0) world: vec3f,
  @location(1) normal: vec3f,
  @location(2) local: vec3f,
  @location(3) local_normal: vec3f,
  @location(4) color: vec4f,
  @location(5) @interpolate(flat) surface: vec4f,
}

fn rotate(q: vec4f, v: vec3f) -> vec3f {
  return v + 2.0 * cross(q.xyz, cross(q.xyz, v) + q.w * v);
}

// A ring that has not come all the way ends early: what is beyond moves back to its end.
fn placed(t: Thing) -> vec3f {
  if (t.tint.w < 1.5 || t.place.w >= 1.0) { return t.at; }
  let around = atan2(t.at.x, -t.at.z);
  let turn = min(select(around, around + 2.0 * PI, around < 0.0), t.place.w * 2.0 * PI);
  return vec3f(sin(turn), 0.0, -cos(turn)) * length(t.at.xz) + vec3f(0.0, t.at.y, 0.0);
}

@vertex fn thing_vs(t: Thing) -> Lit {
  let at = placed(t);
  let world = rotate(t.turn, at * t.surface.zwz) + t.place.xyz;
  let follows = fract(t.tint.w * 0.5) * 2.0;
  let color = t.tint.rgb * mix(vec3f(1.0), t.color.rgb, follows);
  let glow = select(t.skin.x, t.color.w, t.skin.x < 0.0);
  return Lit(g.view * vec4f(world, 1.0), world, rotate(t.turn, normalize(t.normal / t.surface.zwz)), at, t.normal,
    vec4f(mix(color, vec3f(1.0), t.surface.y), glow + t.surface.y),
    vec4f(t.skin.w, t.skin.z, t.skin.y, t.surface.x));
}

@vertex fn shadow_vs(t: Thing) -> @builtin(position) vec4f {
  return g.sun_view * vec4f(rotate(t.turn, placed(t) * t.surface.zwz) + t.place.xyz, 1.0);
}

fn sky(dir: vec3f) -> vec3f {
  let up = clamp(dir.y, -1.0, 1.0);
  let base = g.sky.rgb * mix(1.15, 0.6, smoothstep(-0.1, 0.9, up));
  return base + g.sunlight.rgb * 0.25 * pow(max(dot(dir, g.sun.xyz), 0.0), 64.0);
}

fn sunlit(world: vec3f, normal: vec3f) -> f32 {
  // Moving along the surface's normal keeps a surface from shading itself.
  let p = g.sun_view * vec4f(world + normal * g.sun.w * 2.0, 1.0);
  let uv = vec2f(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
  // Half a texel, in the depth units of the shadow map, so that it stays small however deep the map reaches.
  let bias = 0.5 * g.sun.w * length(vec3f(g.sun_view[0].z, g.sun_view[1].z, g.sun_view[2].z));
  let texel = 1.0 / vec2f(textureDimensions(shadow_map));
  var sum = 0.0;
  for (var x = -1; x <= 1; x++) {
    for (var y = -1; y <= 1; y++) {
      sum += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + vec2f(vec2i(x, y)) * texel, p.z - bias);
    }
  }
  let edge = max(abs(p.x), abs(p.y));
  return mix(sum / 9.0, 1.0, smoothstep(0.9, 1.0, edge));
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

// Smooth random values, one for each unit.
fn cloud(p: vec2f) -> f32 {
  let f = fract(p);
  let u = f * f * (3.0 - 2.0 * f);
  let i = floor(p);
  return mix(mix(chance(i), chance(i + vec2f(1.0, 0.0)), u.x), mix(chance(i + vec2f(0.0, 1.0)), chance(i + vec2f(1.0, 1.0)), u.x), u.y);
}

// Rows of blocks: which block, how far it is to its edge, and which row is shifted by how much.
struct Block { id: vec2f, edge: vec2f }
fn block(uv: vec2f, size: vec2f, shift: f32) -> Block {
  let row = floor(uv.y / size.y);
  let at = vec2f(uv.x / size.x + shift * row, uv.y / size.y);
  return Block(floor(at), (0.5 - abs(fract(at) - 0.5)) * size);
}

// How far it is to the nearest crack. Cracks run between cells of all sizes and are bent, so none is straight.
fn crack(uv: vec2f) -> f32 {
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
  for (var k = 0; k < 25; k++) {
    let c = i + vec2f(f32(k % 5 - 2), f32(k / 5 - 2));
    let to = c + 0.1 + 0.8 * vec2f(chance(c), chance(c + 57.0)) - p;
    let way = to - near;
    if (dot(way, way) > 0.0001) { edge = min(edge, dot(0.5 * (near + to), normalize(way))); }
  }
  return edge;
}

// What a pattern does here: how bright, and how high above the surface. Sizes are in world units, so big and small things match.
fn pattern(kind: f32, uv: vec2f, blur: vec2f) -> vec2f {
  if (kind < 0.5) { return vec2f(1.0, 0.0); }
  // Far away the details are thinner than a pixel, so they fade to their average.
  let far = smoothstep(0.05, 0.25, max(blur.x, blur.y));
  if (kind < 1.5) {
    let b = block(uv, vec2f(0.5, 0.25), 0.5);
    let joint = min(smoothstep(0.01, 0.015 + blur.x, b.edge.x), smoothstep(0.01, 0.015 + blur.y, b.edge.y));
    return vec2f(mix(mix(0.55, 0.85 + 0.3 * chance(b.id), joint), 0.92, far), joint * 0.012 * (1.0 - far));
  }
  if (kind < 2.5) {
    let wave = sin(uv * PI) / max(blur * PI, vec2f(0.001));
    return vec2f(0.8 + 0.2 * clamp(wave.x, -1.0, 1.0) * clamp(wave.y, -1.0, 1.0), 0.0);
  }
  if (kind < 3.5) { return vec2f(0.8 + 0.2 * clamp(sin((uv.x + uv.y) * 2.0 * PI) / (2.0 * PI * (blur.x + blur.y)), -1.0, 1.0), 0.0); }
  if (kind < 4.5) {
    // Cobbles: round stones, none like the next.
    let b = block(uv + 0.05 * vec2f(cloud(uv * 2.3), cloud(uv * 2.3 + 7.0)), vec2f(0.68, 0.5), 0.5);
    let by = chance(b.id);
    let round = 0.17;
    let corner = max(vec2f(round) - (b.edge - 0.015 - 0.02 * by), vec2f(0.0));
    let inside = round - length(corner);
    let stone = smoothstep(0.0, 0.02 + max(blur.x, blur.y), inside);
    let worn = 0.88 + 0.24 * cloud(uv * 11.0);
    return vec2f(mix(mix(0.4, (0.72 + 0.5 * by) * worn, stone), 0.85, far), smoothstep(0.0, 0.1, inside) * 0.022 * (1.0 - far));
  }
  if (kind < 5.5) {
    let b = block(uv, vec2f(2.4, 0.3), 0.37);
    let joint = min(smoothstep(0.004, 0.012 + blur.x, b.edge.x), smoothstep(0.004, 0.012 + blur.y, b.edge.y));
    let grain = cloud(vec2f(uv.x * 2.0 + 9.0 * b.id.y, uv.y * 34.0)) * 0.22 * (1.0 - far);
    return vec2f(mix(mix(0.4, 0.78 + 0.3 * chance(b.id) + grain, joint), 0.95, far), joint * 0.012 * (1.0 - far));
  }
  if (kind < 6.5) {
    // Roof tiles: every row lies on the one below.
    let b = block(uv, vec2f(0.32, 0.3), 0.5);
    let down = fract(uv.y / 0.3);
    let side = smoothstep(0.0, 0.03 + blur.x, b.edge.x);
    let shade = (0.7 + 0.35 * chance(b.id)) * mix(0.55, 1.0, smoothstep(0.0, 0.3, down)) * mix(0.7, 1.0, side);
    return vec2f(mix(shade, 0.8, far), (down * 0.05 + side * 0.01) * (1.0 - far));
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
      let open = min(smoothstep(thick - soft, thick + 0.012 + soft, wide), mix(0.6, 1.0, smoothstep(0.004 - soft, 0.012 + soft, thin)));
      bright = mix(0.16, bright * mix(1.12, 0.9, smoothstep(thick, thick + 0.12, wide)), open);
      high += open * 0.03 * (1.0 - far);
    }
    return vec2f(bright, high);
  }
  // Water: waves that go different ways.
  let t = g.sunlight.w;
  let high = cloud(uv * 1.7 + vec2f(t * 0.5, t * 0.2)) + 0.5 * cloud(uv * 3.9 - vec2f(t * 0.6, t * 0.9));
  return vec2f(0.75 + 0.35 * high, high * 0.12 * (1.0 - far));
}

@fragment fn thing_fs(in: Lit, @builtin(front_facing) front: bool) -> @location(0) vec4f {
  let across = abs(in.local_normal);
  var uv = in.local.xy;
  if (across.y > across.x && across.y > across.z) { uv = in.local.xz; } else if (across.x > across.z) { uv = in.local.zy; }
  let look = pattern(in.surface.z, uv, max(fwidth(uv), vec2f(0.0001)));
  // The slope of the surface, from how its height changes from one pixel to the next.
  let plain = normalize(in.normal) * select(-1.0, 1.0, front);
  let dx = dpdx(in.world);
  let dy = dpdy(in.world);
  let rx = cross(dy, plain);
  let ry = cross(plain, dx);
  let size = dot(dx, rx);
  let slope = (rx * dpdx(look.y) + ry * dpdy(look.y)) * sign(size);
  let n = normalize(max(abs(size), 1e-9) * plain - slope);

  let to_eye = g.eye.xyz - in.world;
  let v = normalize(to_eye);
  let metal = in.surface.x;
  let rough = in.surface.y;
  let color = in.color.rgb * look.x;

  var light = shine(n, v, g.sun.xyz, color, metal, rough) * g.sunlight.rgb * 3.0 * sunlit(in.world, plain);
  for (var i = 0; i < i32(g.sky.w); i++) {
    let to = g.lights[i].at - in.world;
    let far = length(to);
    let reach = g.lights[i].reach;
    let fade = clamp(1.0 - far / reach, 0.0, 1.0);
    // Bright in a wide pool, then softer, and exactly 0 at the end of its reach.
    let near = far / (reach * 0.35);
    light += shine(n, v, to / max(far, 0.001), color, metal, rough) * g.lights[i].color * fade * fade * 20.0 / (1.0 + near * near);
  }
  // The sky lights everything a little, more from above, and mirrors in smooth surfaces.
  let day = max(g.sunlight.r, max(g.sunlight.g, g.sunlight.b));
  let around = mix(g.sky.rgb * 0.25 + 0.04 * day, g.sky.rgb * 0.45 + 0.14 * day, n.y * 0.5 + 0.5);
  let base = mix(vec3f(0.04), color, metal);
  let mirror = base + (max(vec3f(1.0 - rough), base) - base) * pow(1.0 - max(dot(n, v), 0.0), 5.0);
  light += color * (1.0 - metal) * around + mirror * mix(sky(reflect(-v, n)) + 0.1 * day, around, rough);
  light += in.color.rgb * in.color.w;

  let away = length(to_eye) / max(g.eye.w, 0.001);
  let fog = select(0.0, 1.0 - exp(-away * away), g.eye.w > 0.0);
  // The last number says how much of this belongs in the bloom: only what glows. For what one can see through, it is the opacity.
  let last = select(min(in.color.w, 1.0) * (1.0 - fog), in.surface.w, in.surface.w < 1.0);
  return vec4f(mix(light, sky(-v), fog), last);
}

// ---- Full screen passes

struct Screen { @builtin(position) at: vec4f, @location(0) uv: vec2f }

@vertex fn screen_vs(@builtin(vertex_index) i: u32) -> Screen {
  let uv = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
  return Screen(vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 1.0, 1.0), uv);
}

@fragment fn sky_fs(in: Screen) -> @location(0) vec4f {
  let far = g.back * vec4f(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0, 1.0, 1.0);
  return vec4f(sky(normalize(far.xyz / far.w - g.eye.xyz)), 0.0);
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var smooth_sampler: sampler;
@group(0) @binding(2) var bloom: texture_2d<f32>;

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

// After Khronos PBR Neutral: colors below white stay as written, brighter ones fade toward white.
fn tone(color: vec3f) -> vec3f {
  let peak = max(color.r, max(color.g, color.b));
  if (peak < 0.76) { return color; }
  let new_peak = 1.0 - 0.0576 / (peak + 0.24 - 0.76);
  let white = 1.0 - 1.0 / (0.15 * (peak - new_peak) + 1.0);
  return mix(color * new_peak / peak, vec3f(new_peak), white);
}

@fragment fn final_fs(in: Screen) -> @location(0) vec4f {
  let light = textureSampleLevel(source, smooth_sampler, in.uv, 0.0).rgb + textureSampleLevel(bloom, smooth_sampler, in.uv, 0.0).rgb * 0.6;
  let c = clamp(tone(light), vec3f(0.0), vec3f(1.0));
  return vec4f(select(1.055 * pow(c, vec3f(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3f(0.0031308)), 1.0);
}

@fragment fn copy_fs(in: Screen) -> @location(0) vec4f {
  return vec4f(textureSampleLevel(source, smooth_sampler, in.uv, 0.0).rgb, 1.0);
}

// ---- Flat boxes with round corners: letters, labels and bars

struct Flat {
  @builtin(position) at: vec4f,
  @location(0) color: vec4f,
  @location(1) place: vec2f,                      // in pixels, from the middle
  @location(2) @interpolate(flat) shape: vec4f,   // half the size, the radius, and how far it is turned
}

@vertex fn rect_vs(@builtin(vertex_index) i: u32, @location(0) middle: vec4f, @location(1) shape: vec4f, @location(2) color: vec4f) -> Flat {
  let corner = (vec2f(f32(i & 1u), f32(i >> 1u)) * 2.0 - 1.0) * (shape.xy + 1.0);
  // An edge is never turned: there the last number says how thick it is.
  let turn = select(shape.w, 0.0, shape.z < 0.0);
  let turned = vec2f(corner.x * cos(turn) - corner.y * sin(turn), corner.x * sin(turn) + corner.y * cos(turn));
  return Flat(vec4f(middle.xy + turned * middle.zw, 0.0, 1.0), color, corner, shape);
}

@fragment fn rect_fs(in: Flat) -> @location(0) vec4f {
  let radius = abs(in.shape.z);
  let q = abs(in.place) - in.shape.xy + radius;
  var out = length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - radius;
  if (in.shape.z < 0.0) { out = max(out, -out - in.shape.w); }
  return vec4f(in.color.rgb, in.color.a * clamp(0.5 - out, 0.0, 1.0));
}
