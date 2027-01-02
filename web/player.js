// Runs a game in the browser. The engine works out everything as numbers; this passes keys in and draws what comes out.

const $ = (id) => document.getElementById(id);
const canvas = $('game');
const SHADOW = 2048, LAMP = 512, BLOOM = 180, SAMPLES = 4;

// ---- The engine

let engine, shaders;
const u32 = (at, n) => new Uint32Array(engine.memory.buffer, at, n);
const f32 = (at, n) => new Float32Array(engine.memory.buffer, at, n);
const list = (at) => u32(at + 4, u32(at, 1)[0]);
// The room first: it may move the memory.
const give = (bytes) => { const at = engine.room(bytes.length); new Uint8Array(engine.memory.buffer, at, bytes.length).set(bytes); };
const text = () => { const [at, n] = list(engine.text()); return new TextDecoder().decode(new Uint8Array(engine.memory.buffer, at, n)); };

/** A few bytes can unzip to more than a computer holds, so it stops at `most`. */
async function unzip(bytes, how, most) {
  const parts = [];
  let size = 0;
  const reader = new Blob([bytes]).stream().pipeThrough(new DecompressionStream(how)).getReader();
  for (let part; !(part = await reader.read()).done; parts.push(part.value)) if ((size += part.value.length) > most) throw new Error('too large');
  return new Uint8Array(await new Blob(parts).arrayBuffer());
}

async function load(url) {
  const answer = await fetch(url);
  if (!answer.ok) throw new Error(`${url} is not there`);
  return new Uint8Array(await answer.arrayBuffer());
}

/** The game is in the link itself, or lies beside the page. */
async function game() {
  const link = location.hash.slice(1);
  if (!link) {
    const bytes = await load('game.bin').catch(() => { throw new Error('This page needs a link that holds a game.'); });
    // An export is packed. One from the computer next door is not, and begins with the short length of a name.
    return bytes[0] === 0x78 && bytes[1] ? unzip(bytes, 'deflate', 200 << 20) : bytes;
  }
  // The first and the last letter, as in src/pack.rs.
  if (link[0] !== '1') throw new Error('This link is not for this version of the player.');
  try {
    if (!link.endsWith('e')) throw new Error();
    const bytes = Uint8Array.from(atob(link.slice(1, -1).replace(/-/g, '+').replace(/_/g, '/')), (c) => c.charCodeAt(0));
    return await unzip(bytes, 'deflate-raw', 4 << 20);
  } catch (e) {
    if (e.message === 'too large') throw new Error('The game in this link is too large.');
    throw new Error('This link is not whole. A part of it may have been cut off.');
  }
}

// ---- Drawing

const gl = canvas.getContext('webgl2', { alpha: false, antialias: false, depth: false, powerPreference: 'low-power' });

function program(vs, fs) {
  const p = gl.createProgram();
  const nothing = '#version 300 es\nprecision highp float;\nvoid main() {}';
  for (const [kind, code] of [[gl.VERTEX_SHADER, shaders[vs].code], [gl.FRAGMENT_SHADER, fs ? shaders[fs].code : nothing]]) {
    const s = gl.createShader(kind);
    gl.shaderSource(s, typeof code === 'string' ? code : code.map((i) => shaders.parts[i]).join(''));
    gl.compileShader(s);
    gl.attachShader(p, s);
  }
  gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(`the shader ${fs ?? vs} does not work here: ${gl.getProgramInfoLog(p)}`);
  gl.useProgram(p);
  for (const part of [shaders[vs], shaders[fs]]) {
    for (const block of part?.blocks ?? []) gl.uniformBlockBinding(p, gl.getUniformBlockIndex(p, block), 0);
    for (const [name, place] of Object.entries(part?.textures ?? {})) gl.uniform1i(gl.getUniformLocation(p, name), place);
  }
  return p;
}

function texture(format, wide, high, filter) {
  const t = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, t);
  gl.texStorage2D(gl.TEXTURE_2D, 1, format, wide, high);
  for (const [k, v] of [['MIN_FILTER', filter], ['MAG_FILTER', filter], ['WRAP_S', gl.CLAMP_TO_EDGE], ['WRAP_T', gl.CLAMP_TO_EDGE]]) gl.texParameteri(gl.TEXTURE_2D, gl[`TEXTURE_${k}`], v);
  return t;
}

/** So many squares, first at their full size, then half as large, down to one pixel. */
function pile(format, side, count, at) {
  const t = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D_ARRAY, t);
  gl.texStorage3D(gl.TEXTURE_2D_ARRAY, Math.log2(side) + 1, format, side, side, count);
  for (let level = 0, s = side; s; level++, at += s * s * 4 * count, s >>= 1) {
    gl.texSubImage3D(gl.TEXTURE_2D_ARRAY, level, 0, 0, 0, s, s, count, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(engine.memory.buffer, at, s * s * 4 * count));
  }
  gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
  return t;
}

function frame(color, depth) {
  const f = gl.createFramebuffer();
  gl.bindFramebuffer(gl.FRAMEBUFFER, f);
  if (color) gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, color, 0);
  if (depth) gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.TEXTURE_2D, depth, 0);
  return f;
}

let pipes, buffers, shadow, shadows, shadowFrame, half, size;

function prepare() {
  // Light brighter than white needs these; without them it is cut off at white, which is still a picture.
  half = gl.getExtension('EXT_color_buffer_float') || gl.getExtension('EXT_color_buffer_half_float') ? gl.RGBA16F : gl.RGBA8;
  const ready = (all) => Object.fromEntries(Object.entries(all).map(([name, parts]) => [name, program(...parts)]));
  pipes = ready({
    shadow: ['shadow_vs'], further: ['shadow_far_vs'], lamp: ['shadow_lamp_vs'], seen: ['thing_vs', 'seen_fs'], corner: ['screen_vs', 'corner_fs'], smooth: ['screen_vs', 'smooth_fs'], thing: ['thing_vs', 'thing_fs'], puff: ['puff_vs', 'puff_fs'], sky: ['screen_vs', 'sky_fs'], bright: ['screen_vs', 'bright_fs'],
    blur: ['screen_vs', 'blur_fs'], final: ['screen_vs', 'final_fs'], film: ['screen_vs', 'film_fs'], rect: ['rect_vs', 'rect_fs'],
  });
  buffers = Object.fromEntries(['corners', 'holds', 'indices', 'things', 'rects', 'globals'].map((n) => [n, gl.createBuffer()]));
  shade(1, 0);
  size = [0, 0];

  const [corners, cornerCount, indices, indexCount, side, count, color, relief, holds, ...room] = list(engine.shapes());
  // The textures of the game, all of one size: first at full size, then half as large, down to one pixel.
  const stack = (format, from, side, count) => {
    const t = pile(format, side, count, from), sharp = gl.getExtension('EXT_texture_filter_anisotropic');
    if (sharp) gl.texParameteri(gl.TEXTURE_2D_ARRAY, sharp.TEXTURE_MAX_ANISOTROPY_EXT, 8);
    return t;
  };
  layers = [stack(gl.SRGB8_ALPHA8, color, side, count), stack(gl.RGBA8, relief, side, count)];
  buffers.solid = gl.createVertexArray();
  gl.bindVertexArray(buffers.solid);
  gl.bindBuffer(gl.ARRAY_BUFFER, buffers.corners);
  gl.bufferData(gl.ARRAY_BUFFER, f32(corners, cornerCount), gl.STATIC_DRAW);
  [[0, 3, 0], [1, 3, 12], [6, 4, 24], [7, 4, 40], [8, 2, 56]].forEach(([place, n, at]) => { gl.enableVertexAttribArray(place); gl.vertexAttribPointer(place, n, gl.FLOAT, false, 64, at); });
  // The bones of each corner of a figure, and how much each holds it. One picture has all bones: a line for each figure.
  gl.bindBuffer(gl.ARRAY_BUFFER, buffers.holds);
  gl.bufferData(gl.ARRAY_BUFFER, new Uint8Array(engine.memory.buffer, holds, cornerCount / 2), gl.STATIC_DRAW);
  [9, 10].forEach((place) => gl.enableVertexAttribArray(place));
  gl.vertexAttribIPointer(9, 4, gl.UNSIGNED_BYTE, 8, 0);
  gl.vertexAttribPointer(10, 4, gl.UNSIGNED_BYTE, true, 8, 4);
  // Where there are no hills, both pictures have one point.
  const [wide, deep, hills, levels, heights, slopes] = room.slice(2).map((n, i) => i < 4 ? Math.max(1, n) : n);
  ground = [gl.R32F, gl.RGBA8].map((format, i) => {
    const t = gl.createTexture(), w = wide + 1 - i, h = deep + 1 - i;
    gl.bindTexture(gl.TEXTURE_2D_ARRAY, t);
    gl.texStorage3D(gl.TEXTURE_2D_ARRAY, i ? levels : 1, format, w, h, hills);
    for (const [k, v] of [['MIN', i ? gl.LINEAR_MIPMAP_LINEAR : gl.NEAREST], ['MAG', i ? gl.LINEAR : gl.NEAREST]]) gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl[`TEXTURE_${k}_FILTER`], v);
    if (!room[4]) return t;
    if (!i) gl.texSubImage3D(gl.TEXTURE_2D_ARRAY, 0, 0, 0, 0, w, h, hills, gl.RED, gl.FLOAT, f32(heights, w * h * hills));
    else for (let level = 0, at = slopes, x = w, y = h; level < levels; level++, at += x * y * hills * 4, x >>= 1, y >>= 1) {
      gl.texSubImage3D(gl.TEXTURE_2D_ARRAY, level, 0, 0, 0, x, y, hills, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(engine.memory.buffer, at, x * y * hills * 4));
    }
    return t;
  });
  // The pictures that say where something is on hills.
  const [pixels, pictures, texels, moved, movedCount, sprigs, sprigCount, ...begins] = room.slice(8);
  // Only plants need these. Nothing else is ever bound to this place.
  cards = new Map();
  for (let i = 0; i < begins.length; i += 2) cards.set(begins[i], begins[i + 1]);
  if (cards.size) Object.assign(pipes, ready({ leaf: ['thing_vs', 'leaf_fs'], cut: ['cut_vs', 'cut_fs'], cutFurther: ['cut_far_vs', 'cut_fs'], cutLamp: ['cut_lamp_vs', 'cut_fs'] }));
  gl.activeTexture(gl.TEXTURE16);
  stack(gl.RGBA8, sprigs, sprigCount ? 256 : 1, sprigCount || 1);
  gl.activeTexture(gl.TEXTURE0);
  masks = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D_ARRAY, masks);
  gl.texStorage3D(gl.TEXTURE_2D_ARRAY, 1, gl.RGBA8, pixels || 1, pixels || 1, pictures || 1);
  if (pictures) gl.texSubImage3D(gl.TEXTURE_2D_ARRAY, 0, 0, 0, 0, pixels, pixels, pictures, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(engine.memory.buffer, texels, pixels * pixels * 4 * pictures));
  gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
  // How far each face of a figure moves its corners. Nothing else is ever bound here.
  const lines = Math.ceil(movedCount / 8192);
  gl.activeTexture(gl.TEXTURE15);
  texture(gl.RGBA32F, 2048, lines || 1, gl.NEAREST);
  if (lines) {
    const all = new Float32Array(lines * 8192);
    all.set(f32(moved, movedCount));
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, 2048, lines, gl.RGBA, gl.FLOAT, all);
  }
  gl.activeTexture(gl.TEXTURE0);
  // Which lights reach each part of the world.
  cells = texture(gl.RGBA8UI, 256, 128, gl.NEAREST);
  bones = { texture: texture(gl.RGBA32F, 3 * Math.max(1, room[0]), Math.max(1, room[1]), gl.NEAREST), wide: 3 * room[0] };
  gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, buffers.indices);
  gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, u32(indices, indexCount), gl.STATIC_DRAW);
  [2, 3, 4, 5].forEach((place) => { gl.enableVertexAttribArray(place); gl.vertexAttribDivisor(place, 1); });
  buffers.flat = gl.createVertexArray();
  gl.bindVertexArray(buffers.flat);
  gl.bindBuffer(gl.ARRAY_BUFFER, buffers.rects);
  [0, 1, 2, 3, 4].forEach((place) => { gl.enableVertexAttribArray(place); gl.vertexAttribDivisor(place, 1); gl.vertexAttribPointer(place, 4, gl.FLOAT, false, 80, place * 16); });
  // The letters, and the pictures of the HUD. Nothing else is ever bound where those are.
  const [inked, rows, ink, each, icons, drawn] = list(engine.flat());
  letters = texture(gl.R8, inked, rows, gl.LINEAR);
  gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, inked, rows, gl.RED, gl.UNSIGNED_BYTE, new Uint8Array(engine.memory.buffer, ink, inked * rows));
  gl.activeTexture(gl.TEXTURE7);
  pile(gl.RGBA8, each, icons, drawn);
  gl.activeTexture(gl.TEXTURE0);
  buffers.none = gl.createVertexArray();
  bounced = [];
}

/** One shadow map, or two beside each other, and then those of the lamps if there are any. */
function shade(maps, lamps) {
  if (shadow) { gl.deleteTexture(shadow); gl.deleteFramebuffer(shadowFrame); }
  shadow = texture(gl.DEPTH_COMPONENT32F, SHADOW * maps + LAMP * 6 * lamps, SHADOW, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_COMPARE_MODE, gl.COMPARE_REF_TO_TEXTURE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_COMPARE_FUNC, gl.LEQUAL);
  shadowFrame = frame(null, shadow);
  shadows = [maps, lamps];
}

let letters, layers, cards, ground, masks, bones, cells, bounces, around, bounced, many, light, bright, bloom, wider, widest, picture, deep, noisy, corners, warm = false;

function resize(wide, high) {
  if (size[0] === wide && size[1] === high) return;
  size = [canvas.width, canvas.height] = [wide, high];
  for (const f of [light, bright, bloom, wider, widest, picture, deep, noisy, corners]) if (f) { gl.deleteTexture(f.texture); gl.deleteTexture(f.seen ?? null); gl.deleteFramebuffer(f.frame); }
  if (many) { gl.deleteFramebuffer(many.frame); many.parts.forEach((p) => gl.deleteRenderbuffer(p)); }
  const make = (format, w, h) => { const t = texture(format, w, h, gl.LINEAR); return { texture: t, frame: frame(t), w, h }; };
  const small = Math.max(1, Math.floor(BLOOM * wide / high));
  [light, bright, bloom, picture] = [make(half, wide, high), make(half, small, BLOOM), make(half, small, BLOOM), make(gl.RGBA8, wide, high)];
  [wider, widest] = [1, 2].map(() => make(half, Math.max(1, small >> 2), BLOOM >> 2));
  // Corners are soft, so half as many pixels do.
  const less = [wide, high].map((n) => Math.max(1, n >> 1));
  [noisy, corners] = [make(half, ...less), make(half, ...less)];
  const map = texture(gl.DEPTH_COMPONENT32F, ...less, gl.NEAREST);
  const seen = texture(half, ...less, gl.LINEAR);
  deep = { texture: map, seen, frame: frame(seen, map), w: less[0], h: less[1] };
  many = { frame: gl.createFramebuffer(), parts: [] };
  gl.bindFramebuffer(gl.FRAMEBUFFER, many.frame);
  for (const [place, format] of [[gl.COLOR_ATTACHMENT0, half], [gl.DEPTH_ATTACHMENT, gl.DEPTH_COMPONENT24]]) {
    const r = gl.createRenderbuffer();
    gl.bindRenderbuffer(gl.RENDERBUFFER, r);
    const most = gl.getInternalformatParameter(gl.RENDERBUFFER, format, gl.SAMPLES)[0] ?? 0;
    gl.renderbufferStorageMultisample(gl.RENDERBUFFER, Math.min(SAMPLES, most), format, wide, high);
    gl.framebufferRenderbuffer(gl.FRAMEBUFFER, place, gl.RENDERBUFFER, r);
    many.parts.push(r);
  }
}

function fill(kind, name, at, n) {
  gl.bindBuffer(kind, buffers[name]);
  gl.bufferData(kind, f32(at, n), gl.DYNAMIC_DRAW);
}

/** One pass that fills all of `to`. The textures go to the places that they have in the shader. */
function full(pipe, to, ...from) {
  gl.bindFramebuffer(gl.FRAMEBUFFER, to.frame);
  gl.viewport(0, 0, to.w, to.h);
  gl.useProgram(pipe);
  from.forEach((f, i) => put(i * 2, f.texture));
  gl.drawArrays(gl.TRIANGLES, 0, 3);
}

function put(place, t) { gl.activeTexture(gl.TEXTURE0 + place); gl.bindTexture(gl.TEXTURE_2D, t); }

/** The same steps as in src/render.rs. */
function draw() {
  if (gl.isContextLost()) return;
  const box = canvas.getBoundingClientRect(), dots = Math.min(2, devicePixelRatio || 1);
  const [wide, high] = [box.width, box.height].map((n) => Math.max(1, Math.round(n * dots)));
  resize(wide, high);
  const [globals, globalCount, things, thingCount, rects, rectCount, pose, poseCount, near, nearCount, clear, grass, lamps, ...more] = list(engine.draw(wide, high));
  const rest = more.slice(lamps * 5);
  // The light that bounces, and what mirrors see: there is room for each level anew, and styles without them get one dark point.
  const [level, x = 1, y = 1, z = 1, at, version, places, ...seen] = list(engine.bounces());
  const halves = (at, count) => new Uint16Array(engine.memory.buffer, at, count);
  const other = bounced[0] !== level, [width, height, sharp] = places ? [256, 128, 5] : [1, 1, 1];
  if (other) {
    gl.deleteTexture(bounces);
    gl.deleteTexture(around);
    [bounces, around] = [gl.createTexture(), gl.createTexture()];
  }
  gl.activeTexture(gl.TEXTURE8);
  gl.bindTexture(gl.TEXTURE_3D, bounces);
  if (other) {
    gl.texStorage3D(gl.TEXTURE_3D, 1, gl.RGBA16F, x, y * 14, z);
    for (const side of ['MIN', 'MAG']) gl.texParameteri(gl.TEXTURE_3D, gl[`TEXTURE_${side}_FILTER`], gl.LINEAR);
  }
  if (level && (other || bounced[1] !== version)) gl.texSubImage3D(gl.TEXTURE_3D, 0, 0, 0, 0, x, y * 14, z, gl.RGBA, gl.HALF_FLOAT, halves(at, x * y * z * 56));
  gl.activeTexture(gl.TEXTURE17);
  gl.bindTexture(gl.TEXTURE_2D_ARRAY, around);
  if (other) {
    gl.texStorage3D(gl.TEXTURE_2D_ARRAY, sharp, gl.RGBA16F, width, height, places || 1);
    for (const [k, v] of [['MIN_FILTER', gl.LINEAR_MIPMAP_LINEAR], ['MAG_FILTER', gl.LINEAR], ['WRAP_T', gl.CLAMP_TO_EDGE]]) gl.texParameteri(gl.TEXTURE_2D_ARRAY, gl[`TEXTURE_${k}`], v);
  }
  for (let i = 0; i < places; i++) {
    // A browser that lost its graphics card needs all of them again.
    if (!other && !seen[i * 2 + 1]) continue;
    for (let mip = 0, from = seen[i * 2]; mip < sharp; mip++) {
      const [w, h] = [width >> mip, height >> mip];
      gl.texSubImage3D(gl.TEXTURE_2D_ARRAY, mip, 0, 0, i, w, h, 1, gl.RGBA, gl.HALF_FLOAT, halves(from, w * h * 4));
      from += w * h * 8;
    }
  }
  bounced = [level, version];
  fill(gl.UNIFORM_BUFFER, 'globals', globals, globalCount);
  gl.bindBufferBase(gl.UNIFORM_BUFFER, 0, buffers.globals);
  fill(gl.ARRAY_BUFFER, 'rects', rects, rectCount * 20);
  const [cut, cutCount, cutAt] = list(engine.pieces());
  if (cutCount) {
    gl.bindBuffer(gl.ARRAY_BUFFER, buffers.corners);
    gl.bufferSubData(gl.ARRAY_BUFFER, cutAt, f32(cut, cutCount));
  }
  fill(gl.ARRAY_BUFFER, 'things', things, thingCount);
  put(10, bones.texture);
  if (poseCount) gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, bones.wide, poseCount / 4 / bones.wide, gl.RGBA, gl.FLOAT, f32(pose, poseCount));
  put(13, cells);
  if (nearCount) gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, 256, nearCount / 256, gl.RGBA_INTEGER, gl.UNSIGNED_BYTE, new Uint8Array(engine.memory.buffer, near, nearCount * 4));

  const [tall, slope, ...fresh] = list(engine.ground());
  ground.forEach((t, i) => {
    gl.activeTexture(gl.TEXTURE11 + i);
    gl.bindTexture(gl.TEXTURE_2D_ARRAY, t);
    // Those of wide hills move with the eye.
    const side = 257 - i, many = side * side;
    for (const map of fresh) {
      if (i) gl.texSubImage3D(gl.TEXTURE_2D_ARRAY, 0, 0, 0, map, side, side, 1, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(engine.memory.buffer, slope + map * many * 4, many * 4));
      else gl.texSubImage3D(gl.TEXTURE_2D_ARRAY, 0, 0, 0, map, side, side, 1, gl.RED, gl.FLOAT, f32(tall + map * many * 4, many));
    }
  });

  // The last draws can be seen through, and each has its glow after all of them.
  const solid = (rest.length - clear * 5) / 8, through = rest.slice(solid * 8);
  // `leaves`: only the cards of leaves, or all but these. Everything when it is not said.
  const one = (from, to, first, last, leaves) => {
    const begin = cards.get(from) ?? to;
    if (leaves) from = begin;
    if (leaves === false) to = begin;
    if (last === first || to === from) return;
    [2, 3, 4, 5].forEach((place, n) => gl.vertexAttribPointer(place, 4, gl.FLOAT, false, 64, first * 64 + n * 16));
    gl.drawElementsInstanced(gl.TRIANGLES, to - from, gl.UNSIGNED_INT, from * 4, last - first);
  };
  // Each pass draws only its part of everything: 0 and 1 are the shadows, 2 is what is in view.
  const some = (many, part, leaves) => {
    for (let i = 0; i < many * 8; i += 8) one(rest[i], rest[i + 1], rest[i + 2 + part * 2], rest[i + 3 + part * 2], leaves);
  };
  gl.disable(gl.BLEND);
  gl.enable(gl.DEPTH_TEST);
  gl.depthMask(true);
  gl.depthFunc(gl.LESS);
  // The shaders turn the picture upside down, as other graphics systems have it, so the front is the other way round.
  gl.frontFace(gl.CW);
  gl.bindVertexArray(buffers.solid);
  for (const place of [1, 3, 4, 9]) put(place, null);
  // These numbers are `look` in the globals: hills have a second shadow map, and only the real style has mirrors.
  const [real, , hills] = f32(globals, globalCount).slice(64, 67), maps = hills ? 2 : 1;
  // The room for lamps stays once there was one.
  if (shadows[0] !== maps || lamps && !shadows[1]) shade(maps, lamps ? 1 : shadows[1]);
  gl.bindFramebuffer(gl.FRAMEBUFFER, shadowFrame);
  gl.clear(gl.DEPTH_BUFFER_BIT);
  gl.enable(gl.POLYGON_OFFSET_FILL);
  gl.polygonOffset(2, 0);
  [pipes.shadow, pipes.further].slice(0, maps).forEach((pipe, i) => {
    gl.viewport(i * SHADOW, 0, SHADOW, SHADOW);
    gl.useProgram(pipe);
    some(solid - grass, i, false);
    if (!cards.size) return;
    gl.useProgram([pipes.cut, pipes.cutFurther][i]);
    some(solid - grass, i, true);
  });
  for (let i = 0; i < lamps; i++) {
    const [side, ...what] = more.slice(i * 5, i * 5 + 5);
    gl.viewport(maps * SHADOW + side % 6 * LAMP, Math.floor(side / 6) * LAMP, LAMP, LAMP);
    gl.useProgram(pipes.lamp);
    one(...what, false);
    if (!cards.has(what[0])) continue;
    gl.useProgram(pipes.cutLamp);
    one(...what, true);
  }
  gl.disable(gl.POLYGON_OFFSET_FILL);
  put(1, shadow);
  layers.forEach((t, i) => { gl.activeTexture(gl.TEXTURE5 + i); gl.bindTexture(gl.TEXTURE_2D_ARRAY, t); });
  gl.activeTexture(gl.TEXTURE14);
  gl.bindTexture(gl.TEXTURE_2D_ARRAY, masks);
  // Only the real style has mirrors and darkens corners.
  if (real) {
    gl.bindFramebuffer(gl.FRAMEBUFFER, deep.frame);
    gl.viewport(0, 0, deep.w, deep.h);
    gl.clearColor(0, 0, 0, 1);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.useProgram(pipes.seen);
    some(solid - grass, 2);
    gl.disable(gl.DEPTH_TEST);
    gl.bindVertexArray(buffers.none);
    put(4, deep.texture);
    full(pipes.corner, noisy);
    put(3, noisy.texture);
    full(pipes.smooth, corners);
    gl.enable(gl.DEPTH_TEST);
    gl.bindVertexArray(buffers.solid);
  }
  put(3, corners.texture);
  put(4, deep.texture);
  put(9, deep.seen);

  gl.bindFramebuffer(gl.FRAMEBUFFER, many.frame);
  gl.viewport(0, 0, wide, high);
  gl.clearColor(0, 0, 0, 0);
  gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
  gl.useProgram(pipes.thing);
  some(solid, 2, false);
  if (cards.size) {
    // The edges of leaves are soft, and how much of them is there is not how much they glow.
    gl.useProgram(pipes.leaf);
    gl.enable(gl.SAMPLE_ALPHA_TO_COVERAGE);
    gl.colorMask(true, true, true, false);
    some(solid - grass, 2, true);
    gl.colorMask(true, true, true, true);
    gl.disable(gl.SAMPLE_ALPHA_TO_COVERAGE);
  }
  gl.bindVertexArray(buffers.none);
  gl.depthMask(false);
  gl.depthFunc(gl.LEQUAL);
  gl.useProgram(pipes.sky);
  gl.drawArrays(gl.TRIANGLES, 0, 3);
  const last = Array.from({ length: clear }, (_, i) => [through.slice(i * 4, i * 4 + 4), through[clear * 4 + i]]);
  // Browsers finish a shader when it is first used in a new way, which takes up to a third of a second. So that no game stops for
  // it, the first picture has one corner of each kind of these, in a single pixel.
  const first = !warm && solid > 0;
  if (first) last.push(...[0, 256].map((glow) => [[rest[0], rest[0] + 3, 0, 1], glow]));
  if (last.length) {
    warm ||= first;
    gl.scissor(0, 0, 1, 1);
    gl.enable(gl.BLEND);
    gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.CONSTANT_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
    gl.enable(gl.CULL_FACE);
    gl.depthMask(true);
    gl.bindVertexArray(buffers.solid);
    gl.useProgram(pipes.thing);
    // Only the front of a thing is seen through, not its other parts inside it, so the front is found first.
    for (const [i, [what, glow]] of last.entries()) {
      if (i === clear) gl.enable(gl.SCISSOR_TEST);
      if (glow >= 256) {
        gl.useProgram(pipes.puff);
        gl.depthMask(false);
        gl.disable(gl.CULL_FACE);
        gl.blendColor(0, 0, 0, (glow - 256) / 255);
        one(...what);
        continue;
      }
      gl.blendColor(0, 0, 0, glow / 255);
      for (const paint of [false, true]) {
        gl.colorMask(paint, paint, paint, paint);
        one(...what);
      }
    }
    gl.disable(gl.CULL_FACE);
    gl.disable(gl.BLEND);
    gl.disable(gl.SCISSOR_TEST);
  }
  gl.disable(gl.DEPTH_TEST);
  gl.bindFramebuffer(gl.READ_FRAMEBUFFER, many.frame);
  gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, light.frame);
  gl.blitFramebuffer(0, 0, wide, high, 0, 0, wide, high, gl.COLOR_BUFFER_BIT, gl.NEAREST);
  gl.invalidateFramebuffer(gl.READ_FRAMEBUFFER, [gl.COLOR_ATTACHMENT0, gl.DEPTH_ATTACHMENT]);

  full(pipes.bright, bright, light);
  full(pipes.blur, bloom, bright);
  if (real) {
    full(pipes.bright, wider, bloom);
    full(pipes.blur, widest, wider);
    full(pipes.film, picture, light, bloom, widest, { texture: deep.texture });
  } else full(pipes.final, picture, light, bloom);
  if (rectCount) {
    gl.enable(gl.BLEND);
    gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    gl.bindVertexArray(buffers.flat);
    gl.useProgram(pipes.rect);
    put(0, letters);
    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, rectCount);
  }
  gl.bindFramebuffer(gl.READ_FRAMEBUFFER, picture.frame);
  gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, null);
  gl.blitFramebuffer(0, 0, wide, high, 0, high, wide, 0, gl.COLOR_BUFFER_BIT, gl.NEAREST);
}

// ---- Sound

let speaker, loud, clear, dull, sounds = [], voices = [], loops = new Map(), rooms;

/** Browsers allow sound only after a key or a touch. */
function wake() {
  if (!speaker) {
    speaker = new AudioContext();
    loud = speaker.createGain();
    loud.gain.value = 0.5;
    // Loud moments are pressed together instead of cut off.
    loud.connect(speaker.createDynamicsCompressor()).connect(speaker.destination);
    [clear, dull] = [0, 1].map(() => speaker.createChannelMerger(2));
    // What comes through walls, as `Low` in src/rooms.rs.
    const low = speaker.createBiquadFilter();
    [low.frequency.value, low.Q.value] = [600, 0];
    clear.connect(loud);
    dull.connect(low).connect(loud);
  }
  if (speaker.state === 'suspended') speaker.resume();
}

/** The three rooms of src/rooms.rs that all others are mixed from. Most games need none. */
function echo() {
  rooms ??= [0, 1, 2].map((i) => {
    const at = engine.answer(i), n = u32(at, 1)[0], all = f32(at + 4, n), b = speaker.createBuffer(2, n / 2, 48000);
    const c = speaker.createConvolver(), g = speaker.createGain();
    [0, 1].forEach((side) => b.copyToChannel(all.subarray(side * n / 2, (side + 1) * n / 2), side));
    c.normalize = false;
    c.buffer = b;
    g.gain.value = 0;
    g.connect(c).connect(loud);
    return g;
  });
  return rooms;
}

/** What `advance` in web/player.rs says: the sounds that begin, and the loops that are on. Last, the room around the ears. */
function heard(at) {
  const starts = u32(at + 4, 1)[0], n = (u32(at, 1)[0] - 4) / 7, whole = u32(at + 20, n * 7), parts = f32(at + 20, n * 7);
  const all = Array.from({ length: n }, (_, i) => {
    const [which, of] = whole.subarray(i * 7), [left, right, pitch, part, room] = parts.subarray(i * 7 + 2, i * 7 + 7);
    // As `Voice::parts` in src/audio.rs.
    return { which, of, pitch, loud: Math.max(left, right), parts: [left * (1 - part), right * (1 - part), left * part, right * part, room] };
  });
  return [all.slice(0, starts), all.slice(starts), [...f32(at + 8, 3)]];
}

/** Begins a sound: one that ends, or a loop that is still silent. */
function begin({ which, of, parts, pitch, loud }, loop) {
  if (!sounds[which]) {
    const [at, n] = list(engine.sound(which));
    sounds[which] = speaker.createBuffer(1, Math.max(1, n), 48000);
    sounds[which].copyToChannel(f32(at, n), 0);
  }
  const s = speaker.createBufferSource();
  s.buffer = sounds[which];
  s.playbackRate.value = pitch;
  s.loop = loop;
  // Only games with walls have more than the first two.
  s.parts = parts.slice(0, parts[4] ? 5 : 2).map((v, i) => {
    const g = speaker.createGain();
    g.gain.value = loop ? 0 : v;
    s.connect(g);
    if (i < 4) g.connect(i < 2 ? clear : dull, 0, i % 2); else echo().forEach((r) => g.connect(r));
    return g;
  });
  s.loud = loud;
  s.onended = () => { s.parts.forEach((g) => g.disconnect()); voices = voices.filter((v) => v !== s); };
  // Ten fires that burn since the start must not sound like one loud fire. All of this is as in src/audio.rs.
  s.start(0, loop ? of * 0.618 % 1 * s.buffer.duration : 0);
  return s;
}

function play([starts, now, room], quiet) {
  if (speaker?.state !== 'running') return;
  const t = speaker.currentTime;
  loud.gain.setTargetAtTime(quiet ? 0 : 0.5, t, 0.01);
  rooms?.forEach((g, i) => g.gain.setTargetAtTime(room[i], t, 0.2));
  for (const v of quiet ? [] : starts) {
    voices.push(begin(v, false));
    // The quietest gives way.
    const least = voices.length > 24 && voices.reduce((a, b) => b.loud < a.loud ? b : a);
    if (least) { least.stop(); voices = voices.filter((v) => v !== least); }
  }
  const on = new Map(now.map((v) => [`${v.of} ${v.which}`, v]));
  // One that is silent knows nothing of walls yet, and waits.
  for (const [key, v] of on) if (v.loud && !loops.has(key)) loops.set(key, begin(v, true));
  for (const [key, s] of loops) {
    const v = on.get(key), soft = key.startsWith('0 ') ? 0.25 : 0.02;
    s.parts.forEach((g, i) => g.gain.setTargetAtTime(v ? v.parts[i] : 0, t, soft));
    if (v) s.playbackRate.setTargetAtTime(v.pitch, t, 0.02);
    // What is wanted again before it is silent goes on.
    s.ends = v ? undefined : s.ends ?? t + soft * 8;
    if (t > s.ends) { s.stop(); loops.delete(key); }
  }
}

// ---- Keys and fingers

/** The names of `controls` in game.json, as in src/window.rs. */
const named = (code) => code.replace(/^(Key|Digit|Arrow)/, '').replace(/^(Shift|Control|Alt)(Left|Right)$/, '$1');
function key(name, down) {
  wake();
  give(new TextEncoder().encode(name));
  return engine.key(down);
}

/** How far down a stick or a trigger is that stands for a key. */
const leant = {};
function lean(name, part) {
  if (!name || (leant[name] ?? 0) === part) return;
  leant[name] = part;
  give(new TextEncoder().encode(name));
  engine.lean(part);
}

/** The keys of each control, which the player can change in a pause. Those of the keyboard come first. */
let keys = {};
const learn = () => { engine.controls(); keys = Object.fromEntries(JSON.parse(text())); rehold(); };
let rehold = () => {};

const WAYS = { left: ['A', 'Left'], right: ['D', 'Right'], up: ['W', 'Up'], down: ['S', 'Down'] };

/** A stick for the four ways, and a button for every other control that has none on the screen. The same for a gamepad. */
function fingers({ controls, buttons, menus, together, aims, turns }) {
  const pad = $('pad'), ways = {};
  // With another player far away, that one has controls of their own.
  const second = (c) => c.endsWith('2') && controls.some(([o]) => o === c.slice(0, -1));
  const mine = controls.filter(([c, keys]) => keys.length && !(together && second(c)));
  // The stick is for one player.
  const first = mine.filter(([c]) => !second(c));
  for (const [way, [letter, arrow]] of Object.entries(WAYS)) {
    const has = (key) => ([c, keys]) => keys.includes(key) && !Object.values(ways).includes(c);
    const found = first.find(([c]) => c === way) ?? first.find(has(arrow)) ?? first.find(has(letter));
    if (found) ways[way] = found[0];
  }
  // A letter alone may stand for something else, such as attack, when nothing goes the other way.
  for (const [a, b] of [['left', 'right'], ['up', 'down']]) {
    for (const way of [a, b]) if (!ways[a] !== !ways[b] && ways[way] !== way && !mine.find(([c]) => c === ways[way])?.[1].includes(WAYS[way][1])) delete ways[way];
  }
  for (const [control, own] of mine) {
    if (Object.values(ways).includes(control) || buttons.includes(control)) continue;
    // A tap on the picture does it.
    if (aims && !turns && own.includes('Mouse')) continue;
    const b = pad.appendChild(document.createElement('button'));
    b.textContent = control;
    const press = (down) => (e) => { e.preventDefault(); b.classList.toggle('down', down); key(keys[control][0], down); };
    b.addEventListener('pointerdown', press(true));
    for (const end of ['pointerup', 'pointercancel']) b.addEventListener(end, press(false));
  }
  const whose = { ...ways };
  rehold = () => {
    for (const way in ways) ways[way] = keys[whose[way]][0];
    hold(ways, first, menus, keys);
  };
  learn();
  const stick = $('stick');
  if (!Object.keys(ways).length) return;
  stick.hidden = false;
  const now = new Set();
  const move = (e) => {
    e.preventDefault();
    const box = stick.getBoundingClientRect(), up = e.type === 'pointerup' || e.type === 'pointercancel';
    const [x, y] = up ? [0, 0] : [(e.clientX - box.left) / box.width * 2 - 1, (e.clientY - box.top) / box.height * 2 - 1];
    const on = { left: x < -0.3, right: x > 0.3, up: y < -0.3, down: y > 0.3 };
    for (const [way, name] of Object.entries(ways)) if (on[way] !== now.has(way)) { on[way] ? now.add(way) : now.delete(way); key(name, on[way]); }
    const far = { left: -x, right: x, up: -y, down: y };
    for (const [way, name] of Object.entries(ways)) lean(name, Math.max(0, Math.min(1, (far[way] - 0.15) / 0.8)));
    stick.firstElementChild.style.transform = `translate(${Math.max(-1, Math.min(1, x)) * 35}px, ${Math.max(-1, Math.min(1, y)) * 35}px)`;
  };
  stick.addEventListener('pointerdown', (e) => { stick.setPointerCapture(e.pointerId); move(e); });
  for (const kind of ['pointermove', 'pointerup', 'pointercancel']) stick.addEventListener(kind, (e) => { if (kind !== 'pointermove' || stick.hasPointerCapture(e.pointerId)) move(e); });
}

function listen({ aims, turns }) {
  const uses = (k) => Object.values(keys).some((own) => own.includes(k));
  addEventListener('keydown', (e) => {
    // What the browser does with these keys, such as copying, stays, unless the game needs them.
    if (e.metaKey || (e.ctrlKey && !uses('Control'))) return;
    const name = named(e.code);
    if (e.repeat ? uses(name) : key(name, true)) e.preventDefault();
  });
  addEventListener('keyup', (e) => key(named(e.code), false));
  addEventListener('blur', () => engine.leave());
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) engine.leave();
    // A hidden page gets no pictures, so nobody would tell its loops to end.
    speaker?.[document.hidden ? 'suspend' : 'resume']();
  });
  const caught = () => document.pointerLockElement === canvas, fingers = new Map();
  const place = (e) => {
    const box = canvas.getBoundingClientRect(), dots = canvas.width / box.width;
    return [(e.clientX - box.left) * dots, (e.clientY - box.top) * dots, canvas.width, canvas.height];
  };
  const tap = (down) => (e) => {
    wake();
    const at = place(e), finger = e.pointerType === 'touch', mouse = e.button === 2 ? 'MouseRight' : 'Mouse';
    if (e.target === canvas && !caught()) engine.point(...at);
    if (!down) {
      // A finger that turned the player did not press anything.
      if (fingers.delete(e.pointerId) || !finger) key(mouse, false);
      engine.click(e.pointerId, finger, false, ...at);
      return;
    }
    if (!caught() && e.button !== 2 && engine.click(e.pointerId, finger, true, ...at)) return;
    // A tap beside every button goes on after a pause, and plays again after the end.
    const state = engine.state();
    if (state & 1) engine.pause(); else if (state & 4) return engine.again();
    fingers.set(e.pointerId, [e.clientX, e.clientY]);
    // A finger turns the player, and a button on the screen does the rest. What ends a pause does not fire.
    if (!(finger && turns) && !(state & 1)) key(mouse, true);
    // Without it, the mouse would stop at the edge of the screen. Some browsers only give it a moment later, or not at all.
    if (!finger && engine.state() & 16 && !caught()) canvas.requestPointerLock()?.catch?.(() => {});
  };
  addEventListener('pointermove', (e) => { if (!caught()) engine.slide(e.pointerId, ...place(e)); });
  canvas.addEventListener('wheel', (e) => { if (engine.wheel(e.deltaY / (e.deltaMode ? 0.33 : 12), ...place(e))) e.preventDefault(); }, { passive: false });
  if (aims) {
    addEventListener('pointermove', (e) => {
      const was = fingers.get(e.pointerId);
      // A second button while the first one is down comes as a movement.
      if (e.pointerType === 'mouse' && e.button >= 0) { key('Mouse', !!(e.buttons & 1)); key('MouseRight', !!(e.buttons & 2)); }
      if (!turns) return e.target === canvas && engine.point(...place(e));
      if (caught()) return engine.steer(e.movementX * 0.12, -e.movementY * 0.12);
      if (!was) return;
      engine.steer((e.clientX - was[0]) * 0.3, (was[1] - e.clientY) * 0.3);
      fingers.set(e.pointerId, [e.clientX, e.clientY]);
    });
    canvas.addEventListener('contextmenu', (e) => e.preventDefault());
    // Escape gives the pointer back, and the game waits meanwhile.
    document.addEventListener('pointerlockchange', () => { if (!caught() && engine.state() & 16) engine.pause(); });
  }
  canvas.addEventListener('pointerdown', tap(true));
  for (const end of ['pointerup', 'pointercancel']) addEventListener(end, tap(false));
  $('pause').addEventListener('click', (e) => { wake(); engine.pause(); e.target.blur(); });
  $('mute').addEventListener('click', (e) => { wake(); engine.mute(); e.target.blur(); });
}

// ---- A gamepad

// Its buttons by their numbers, those that are easy to reach first. 0 is A, or the cross.
const EASY = [0, 2, 3, 1, 7, 6, 5, 4, 10, 11, 8], STICK = 0.4;
// Keys with which a game says itself what a button does.
const PAD = { PadA: 0, PadB: 1, PadX: 2, PadY: 3, PadL1: 4, PadR1: 5, PadL2: 6, PadR2: 7, PadSelect: 8, PadL3: 10, PadR3: 11 };
let does = {}, moves = {}, held = new Set(), old = new Set(), stale = new Set(), mode, leans = [];

/** Which key each part of a gamepad stands for: the ways, A for what Space does, the right trigger for the mouse, and then the rest. */
function hold(ways, controls, menus, now = Object.fromEntries(controls)) {
  const late = ([c]) => menus.includes(c), free = [...EASY];
  // Up may also be what Space does, such as a jump. Then A does it too.
  const other = controls.filter(([, keys]) => keys.includes('Space') || !Object.values(ways).some((k) => keys.includes(k)));
  let rest = [...other.filter((c) => !late(c)), ...other.filter(late)];
  [does, moves] = [{ ...ways }, ways];
  const put = (found, button) => {
    if (!found || !free.includes(button)) return;
    does[button] = now[found[0]][0];
    free.splice(free.indexOf(button), 1);
    rest = rest.filter((c) => c !== found);
  };
  for (const c of [...rest]) put(c, PAD[now[c[0]].find((k) => k in PAD)]);
  put(rest.find(([, keys]) => keys.includes('Space')), 0);
  put(rest.find(([, keys]) => keys.includes('Mouse')), 7);
  for (const c of [...rest]) put(c, free[0]);
}

/** Before each picture: a gamepad presses the keys of the game, so every game can be played with one. */
function gamepad(seconds) {
  // A page that is not in front gets no keys either.
  const pad = document.hasFocus() && navigator.getGamepads?.().find((p) => p?.connected), state = engine.state(), now = new Set();
  if (pad) {
    const [x = 0, y = 0, right = 0, down = 0] = pad.axes, on = (b) => pad.buttons[b]?.pressed;
    if (x < -STICK || on(14)) now.add('left');
    if (x > STICK || on(15)) now.add('right');
    if (y < -STICK || on(12)) now.add('up');
    if (y > STICK || on(13)) now.add('down');
    for (const b of [...EASY, 9]) if (on(b)) now.add(String(b));
    // The other stick looks around, slowly near its middle.
    const turn = (n) => (Math.abs(n) < 0.15 ? 0 : n * Math.abs(n) * 200 * Math.min(seconds, 0.1));
    if (state & 16 && (turn(right) || turn(down))) engine.steer(turn(right), -turn(down));
  }
  // What is down while a menu opens or closes, or the game ends, means nothing until it goes up.
  if (mode !== (mode = state & 196)) stale = new Set(now);
  for (const n of stale) if (!now.has(n)) stale.delete(n);
  const fresh = (n) => now.has(n) && !old.has(n) && !stale.has(n);
  if (fresh('9')) engine.pause();
  if (mode === 4 && fresh('0')) { engine.again(); stale.add('0'); }
  // The next button is for a control that the player chose in a pause.
  const name = mode & 128 && Object.keys(PAD).find((k) => fresh(String(PAD[k])));
  if (name) { key(name, true); stale = new Set(now); }
  const keys = mode & 64 ? { up: 'MenuUp', down: 'MenuDown', left: 'MenuLeft', right: 'MenuRight', 0: 'MenuGo' } : does, want = new Set();
  for (const n of now) if (!stale.has(n) && keys[n]) want.add(keys[n]);
  for (const k of held) if (!want.has(k)) key(k, false);
  for (const k of want) if (!held.has(k)) key(k, true);
  [old, held] = [now, want];
  // A stick or a trigger says how far, which the other buttons cannot.
  const [x = 0, y = 0] = (!(mode & 64) && pad?.axes) || [], far = { left: -x, right: x, up: -y, down: y };
  const parts = {};
  // Without a gamepad, the stick on the glass is the one that counts.
  for (const way in pad ? moves : {}) parts[moves[way]] = stale.has(way) ? 0 : Math.max(0, far[way] - 0.1) / 0.85;
  for (const b of pad ? ['6', '7'] : []) if (does[b] && !(mode & 64) && !stale.has(b)) parts[does[b]] = Math.max(parts[does[b]] ?? 0, pad?.buttons[b]?.value ?? 0);
  // What another button presses too is all the way down.
  for (const n of now) if (!['left', 'right', 'up', 'down', '6', '7'].includes(n)) delete parts[does[n]];
  for (const b of pad ? ['12', '13', '14', '15'] : []) if (pad.buttons[b]?.pressed) delete parts[moves[{ 12: 'up', 13: 'down', 14: 'left', 15: 'right' }[b]]];
  for (const k of Object.keys(parts)) lean(k, Math.min(1, parts[k]));
  for (const k of leans) if (!(k in parts)) lean(k, 0);
  leans = Object.keys(parts);
}

/** A rule lets the gamepad shake, or the phone. */
function shake(much, long) {
  const pad = navigator.getGamepads?.().find((p) => p?.connected);
  if (pad) pad.vibrationActuator?.playEffect?.('dual-rumble', { duration: long, strongMagnitude: much, weakMagnitude: much })?.catch?.(() => {});
  else navigator.vibrate?.(long);
}

// ---- A second player

let wire;
const send = () => { const [at, n] = list(engine.say()); if (n) wire.send(new Uint8Array(engine.memory.buffer, at, n).slice()); };

/** Goes to the computer that this page came from, as `join` in src/net.rs does. */
const meet = () => new Promise((done, refused) => {
  const s = new WebSocket(`${location.protocol.replace('http', 'ws')}//${location.host}/play`);
  s.binaryType = 'arraybuffer';
  let step = 0;
  const answer = (letter) => s.send(new TextEncoder().encode(letter));
  s.onclose = () => { if (wire === s) { give([]); engine.hear(true); } else refused(new Error('That computer does not answer any more.')); };
  s.onmessage = ({ data }) => {
    const bytes = new Uint8Array(data);
    if (step > 4) {
      give(bytes);
      engine.hear(false);
      // A page that is not in front gets no pictures, but the other player goes on.
      if (document.hidden) pass(performance.now());
    } else if (step === 0) {
      give(bytes);
      const ok = engine.join();
      if (!ok) refused(new Error(text()));
      answer(ok ? '!' : 'v');
    } else if (step < 4) answer('!');
    else if (!bytes[0]) refused(new Error('Somebody else was faster and plays there now.'));
    else {
      engine.meet(bytes[0]);
      wire = s;
      done();
    }
    step++;
  };
});

/** The place may still be taken by this same page before it was loaded again, for as long as PATIENCE in src/link.rs. */
async function come() {
  for (let left = 12; ; left--) {
    try { return await meet(); } catch (e) {
      if (!left) throw e;
      fail(e.message);
      await new Promise((r) => setTimeout(r, 1000));
    }
  }
}

// ---- Going

function fail(why) {
  $('note').textContent = why.slice(0, 2000);
  $('note').hidden = false;
}

let before, seen, shape, chose;
function pass(now) {
  const began = performance.now();
  // Hidden, this runs only when a message comes. Each one lets a tick pass, or both sides could wait for ever.
  const least = document.hidden ? 1000 / 60 : 0;
  if (document.pointerLockElement && !(engine.state() & 16)) document.exitPointerLock();
  const sound = heard(engine.advance(Math.max(least, now - (before ?? now)) / 1000));
  before = now;
  const [much, long] = list(engine.rumble());
  if (long) shake(much / 255, long);
  // ponytail: cannot break off one endless tick; that needs a worker that the page can end.
  if (performance.now() - began > 3000) throw new Error('it asks for more than this computer can do.');
  if (wire?.readyState === 1) send();
  // Whoever goes on alone tells the other one.
  if (wire && !(engine.state() & 8)) { wire.close(); wire = undefined; }
  return sound;
}

function go(now) {
  try {
    gamepad((now - (before ?? now)) / 1000);
    const sound = pass(now), state = engine.state();
    $('mute').classList.toggle('off', state & 2);
    // What the game shows then lies where these are.
    document.body.classList.toggle('chooses', state & 64);
    if (chose && !(state & 1)) learn();
    chose = state & 1;
    play(sound, state & 32);
    const box = `${innerWidth} ${innerHeight} ${devicePixelRatio}`, moment = engine.moment();
    // Fast screens ask for more pictures than there are ticks.
    if (moment !== seen || box !== shape) draw();
    [seen, shape] = [moment, box];
  } catch (e) {
    // Nobody tells them to end any more, and the next key would wake them up.
    loops.forEach((s) => s.stop());
    loops.clear();
    fail(`The game stopped: ${e instanceof WebAssembly.RuntimeError ? 'it needs more memory than there is, or the player has a mistake.' : e.message}`);
    throw e;
  }
  requestAnimationFrame(go);
}

// A new link in the same tab is another game, also after a link that did not work.
addEventListener('hashchange', () => location.reload());
try {
  if (!gl) throw new Error('This browser cannot draw 3D pictures (it has no WebGL 2).');
  const [zipped, drawn, packed] = await Promise.all([load('engine.bin'), load('shaders.bin'), game()]);
  shaders = JSON.parse(new TextDecoder().decode(await unzip(drawn, 'gzip', 16 << 20)));
  engine = (await WebAssembly.instantiate(await unzip(zipped, 'gzip', 64 << 20))).instance.exports;
  give(packed);
  const ok = engine.start(crypto.getRandomValues(new Uint32Array(1))[0] >>> 12);
  if (!ok) throw new Error(text());
  const about = JSON.parse(text());
  document.title = about.name;
  prepare();
  // A browser may forbid this, and then nothing stays.
  const shelf = `smolengine ${location.pathname} ${about.name}`;
  let own;
  const keep = () => {
    try {
      if (engine.saved()) localStorage.setItem(shelf, text());
      engine.own_keys();
      if (own !== (own = text())) localStorage.setItem(`${shelf} keys`, own);
    } catch {}
  };
  try { give(new TextEncoder().encode(localStorage.getItem(`${shelf} keys`) ?? '')); engine.load_keys(); engine.own_keys(); own = text(); } catch {}
  if (about.together) await come();
  else try { const kept = localStorage.getItem(shelf); if (kept) { give(new TextEncoder().encode(kept)); engine.load(); } } catch {}
  setInterval(keep, 500);
  addEventListener('pagehide', keep);
  document.addEventListener('visibilitychange', keep);
  fingers(about);
  listen(about);
  // Says 'tap' instead of a key, already before the first touch.
  if (matchMedia('(pointer: coarse)').matches) engine.click(-1, true, false, 0, 0, 1, 1);
  canvas.addEventListener('webglcontextlost', (e) => { e.preventDefault(); seen = undefined; });
  canvas.addEventListener('webglcontextrestored', () => { [many, light, bright, bloom, picture, deep, noisy, corners, shadow, bounces, around] = []; prepare(); seen = undefined; });
  $('note').hidden = true;
  // For tests.
  globalThis.smol = { engine, give, draw };
  requestAnimationFrame(go);
} catch (e) {
  fail(e instanceof WebAssembly.RuntimeError ? 'This game needs more memory than there is.' : e.message);
}
