// Every shader of the engine. The set is fixed and built before the first frame, so none can compile during play.

struct Light { at: vec3f, reach: f32, color: vec3f, pad: f32 }

struct Globals {
  view: mat4x4f,
  back: mat4x4f,      // from the screen to the world
  sun_view: mat4x4f,
  eye: vec4f,         // w: fog distance, 0 for none
  sun: vec4f,         // toward the sun; w: size of a shadow texel in the world
  sky: vec4f,         // w: number of lights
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
  @location(2) place: vec4f,   // w: pattern
  @location(3) turn: vec4f,
  @location(4) color: vec4f,   // w: glow
  @location(5) surface: vec4f, // metal, rough, size across, size upward
  @location(6) tint: vec3f,
}

struct Lit {
  @builtin(position) screen: vec4f,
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

@vertex fn thing_vs(t: Thing) -> Lit {
  let world = rotate(t.turn, t.at * t.surface.zwz) + t.place.xyz;
  return Lit(g.view * vec4f(world, 1.0), world, rotate(t.turn, normalize(t.normal / t.surface.zwz)), t.at, t.normal,
    vec4f(t.color.rgb * t.tint, t.color.w),
    vec4f(t.surface.xy, t.place.w, 0.0));
}

@vertex fn shadow_vs(t: Thing) -> @builtin(position) vec4f {
  return g.sun_view * vec4f(rotate(t.turn, t.at * t.surface.zwz) + t.place.xyz, 1.0);
}

fn sky(dir: vec3f) -> vec3f {
  let up = clamp(dir.y, -1.0, 1.0);
  let base = g.sky.rgb * mix(1.15, 0.6, smoothstep(-0.1, 0.9, up));
  return base + vec3f(1.0, 0.9, 0.7) * 0.25 * pow(max(dot(dir, g.sun.xyz), 0.0), 64.0);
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

// How bright a pattern makes this spot. Sizes are in world units, so big and small things match.
fn pattern(kind: f32, p: vec3f, n: vec3f) -> f32 {
  let a = abs(n);
  var uv = p.xy;
  if (a.y > a.x && a.y > a.z) { uv = p.xz; } else if (a.x > a.z) { uv = p.zy; }
  let blur = max(fwidth(uv), vec2f(0.0001));
  let row = floor(uv.y / 0.25);
  let brick = vec2f(uv.x / 0.5 + 0.5 * (row - 2.0 * floor(row / 2.0)), uv.y / 0.25);
  let edge = (0.5 - abs(fract(brick) - 0.5)) * vec2f(0.5, 0.25);
  let joint = min(smoothstep(0.01, 0.015 + blur.x, edge.x), smoothstep(0.01, 0.015 + blur.y, edge.y));
  // Far away the lines are thinner than a pixel, so they fade to their average.
  let far = smoothstep(0.05, 0.25, max(blur.x, blur.y));
  let tint = 0.9 + 0.2 * fract(sin(dot(floor(brick), vec2f(12.99, 78.23))) * 43758.5);
  let wave = sin(uv * PI) / max(blur * PI, vec2f(0.001));
  let square = clamp(wave.x, -1.0, 1.0) * clamp(wave.y, -1.0, 1.0);
  let stripe = clamp(sin((uv.x + uv.y) * 2.0 * PI) / (2.0 * PI * (blur.x + blur.y)), -1.0, 1.0);
  if (kind > 2.5) { return 0.8 + 0.2 * stripe; }
  if (kind > 1.5) { return 0.8 + 0.2 * square; }
  if (kind > 0.5) { return mix(mix(0.55, tint, joint), 0.92, far); }
  return 1.0;
}

@fragment fn thing_fs(in: Lit, @builtin(front_facing) front: bool) -> @location(0) vec4f {
  let n = normalize(in.normal) * select(-1.0, 1.0, front);
  let to_eye = g.eye.xyz - in.world;
  let v = normalize(to_eye);
  let metal = in.surface.x;
  let rough = in.surface.y;
  let color = in.color.rgb * pattern(in.surface.z, in.local, in.local_normal);

  var light = shine(n, v, g.sun.xyz, color, metal, rough) * vec3f(1.0, 0.95, 0.86) * 3.0 * sunlit(in.world, n);
  for (var i = 0; i < i32(g.sky.w); i++) {
    let to = g.lights[i].at - in.world;
    let far = length(to);
    let fade = clamp(1.0 - far / g.lights[i].reach, 0.0, 1.0);
    // Fades with the distance as light does, and reaches exactly 0 at the end of its reach.
    let strength = fade * fade * 12.0 / (1.0 + far * far);
    light += shine(n, v, to / max(far, 0.001), color, metal, rough) * g.lights[i].color * strength;
  }
  // The sky lights everything a little, more from above, and mirrors in smooth surfaces.
  let around = mix(g.sky.rgb * 0.25 + 0.04, g.sky.rgb * 0.45 + 0.14, n.y * 0.5 + 0.5);
  let base = mix(vec3f(0.04), color, metal);
  let mirror = base + (max(vec3f(1.0 - rough), base) - base) * pow(1.0 - max(dot(n, v), 0.0), 5.0);
  light += color * (1.0 - metal) * around + mirror * mix(sky(reflect(-v, n)) + 0.1, around, rough);
  light += in.color.rgb * in.color.w;

  let far = length(to_eye) / max(g.eye.w, 0.001);
  let fog = select(0.0, 1.0 - exp(-far * far), g.eye.w > 0.0);
  // The last number says how much of this belongs in the bloom: only what glows.
  return vec4f(mix(light, sky(-v), fog), min(in.color.w, 1.0) * (1.0 - fog));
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

// ---- Flat rectangles: text, labels and boxes

struct Flat { @builtin(position) at: vec4f, @location(0) color: vec4f }

@vertex fn rect_vs(@builtin(vertex_index) i: u32, @location(0) rect: vec4f, @location(1) color: vec4f) -> Flat {
  let corner = vec2f(f32(i & 1u), f32(i >> 1u));
  return Flat(vec4f(rect.xy + rect.zw * corner, 0.0, 1.0), color);
}

@fragment fn rect_fs(in: Flat) -> @location(0) vec4f { return in.color; }
