//! Compressed lists in `.glb` files, as Khronos describes them in `EXT_meshopt_compression`: triangles as the edges that they share
//! with those just before them, and corners as how far each byte is from the one before. An export writes its models like this.

use crate::model::whole;
use serde_json::{Value as Json, json};

pub const NAME: &str = "EXT_meshopt_compression";
/// What all lists of a file together may unpack to: a few bytes can say that they are very many.
const MOST: usize = if cfg!(target_arch = "wasm32") { 64 << 20 } else { 128 << 20 };

struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let (now, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(now)
    }

    fn one(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    /// Seven bits in each byte, the lowest first, and the eighth says that more follow.
    fn number(&mut self) -> Option<u32> {
        let mut out = 0;
        for i in 0..5 {
            let b = self.one()?;
            out |= u32::from(b & 127) << (7 * i);
            if b < 128 {
                return Some(out);
            }
        }
        None
    }
}

/// How far, when the lowest bit says to which side.
fn far(n: u32) -> u32 {
    (n >> 1) ^ (n & 1).wrapping_neg()
}

/// How many corners are packed together: all their first bytes, then all their second ones.
fn block(step: usize) -> usize {
    ((8192 / step) & !15).min(256)
}

fn corners(bytes: &[u8], count: usize, step: usize) -> Option<Vec<u8>> {
    let rest = bytes.strip_prefix(&[0xa0])?;
    let (data, tail) = rest.split_at(rest.len().checked_sub(step.max(32))?);
    let (mut data, mut last) = (Bytes(data), tail[tail.len() - step..].to_vec());
    let mut out = vec![0; count * step];
    for block in out.chunks_mut(block(step) * step) {
        let many = block.len() / step;
        for (b, last) in last.iter_mut().enumerate() {
            let heads = data.take(many.div_ceil(64))?.to_vec();
            for from in (0..many).step_by(16) {
                let mut by = [0; 16];
                match usize::from(heads[from / 64] >> (from / 16 % 4 * 2) & 3) {
                    0 => {}
                    3 => by.copy_from_slice(data.take(16)?),
                    how => {
                        // Two or four bits for each. The largest number says that a whole byte follows after all of them.
                        let bits = how * 2;
                        let (codes, most) = (data.take(bits * 2)?.to_vec(), (1 << bits) - 1);
                        for (i, by) in by.iter_mut().enumerate() {
                            let code = codes[i * bits / 8] >> (8 - bits - i * bits % 8) & most;
                            *by = if code == most { data.one()? } else { code };
                        }
                    }
                }
                for (i, by) in (from..many).zip(by) {
                    *last = last.wrapping_add(far(by.into()) as u8);
                    block[i * step + b] = *last;
                }
            }
        }
    }
    data.0.is_empty().then_some(out)
}

/// What the last triangles had. Reading and writing keep the same.
struct Recent {
    edges: [[u32; 2]; 16],
    corners: [u32; 16],
    /// How many were put in so far.
    edge: usize,
    corner: usize,
    /// The first corner that was not used yet, and the last one that was written out.
    next: u32,
    last: u32,
}

impl Recent {
    /// What was never put in is no corner of any model.
    const NEW: Self = Self { edges: [[u32::MAX; 2]; 16], corners: [u32::MAX; 16], edge: 0, corner: 0, next: 0, last: 0 };

    /// 0: the one put in last.
    fn edge(&self, i: usize) -> [u32; 2] {
        self.edges[self.edge.wrapping_sub(1 + i) % 16]
    }

    fn corner(&self, i: usize) -> u32 {
        self.corners[self.corner.wrapping_sub(1 + i) % 16]
    }

    fn keep(&mut self, c: u32) {
        self.corners[self.corner % 16] = c;
        self.corner += 1;
    }

    fn join(&mut self, edges: &[[u32; 2]]) {
        for e in edges {
            self.edges[self.edge % 16] = *e;
            self.edge += 1;
        }
    }

    fn fresh(&mut self) -> u32 {
        self.next = self.next.wrapping_add(1);
        self.next.wrapping_sub(1)
    }

    fn by(&mut self, n: u32) -> u32 {
        self.last = self.last.wrapping_add(n);
        self.last
    }
}

fn triangles(bytes: &[u8], count: usize) -> Option<Vec<u32>> {
    let rest = bytes.strip_prefix(&[0xe1])?;
    let (codes, rest) = rest.split_at_checked(count / 3)?;
    let (data, usual) = rest.split_at(rest.len().checked_sub(16)?);
    let (mut data, mut r) = (Bytes(data), Recent::NEW);
    let mut out = Vec::with_capacity(count);
    for code in codes {
        let (x, y) = (usize::from(code >> 4), usize::from(code & 15));
        if x < 15 {
            let [a, b] = r.edge(x);
            let c = match y {
                0 => r.fresh(),
                13 => r.by(u32::MAX),
                14 => r.by(1),
                15 => r.by(far(data.number()?)),
                _ => r.corner(y),
            };
            if y == 0 || y > 12 {
                r.keep(c);
            }
            r.join(&[[c, b], [a, c]]);
            out.extend([a, b, c]);
            continue;
        }
        let both = if y < 14 { usual[y] } else { data.one()? };
        if y > 13 && both == 0 {
            r.next = 0;
        }
        let mut one = |how: u8| {
            Some(match how {
                0 => r.fresh(),
                15 => r.by(far(data.number()?)),
                _ => r.corner(usize::from(how) - 1),
            })
        };
        let hows = [if y == 15 { 15 } else { 0 }, both >> 4, both & 15];
        let [a, b, c] = [one(hows[0])?, one(hows[1])?, one(hows[2])?];
        for (c, how) in [a, b, c].into_iter().zip(hows) {
            if how % 15 == 0 {
                r.keep(c);
            }
        }
        r.join(&[[b, a], [c, b], [a, c]]);
        out.extend([a, b, c]);
    }
    data.0.is_empty().then_some(out)
}

/// Any list of corners: each as how far it is from one of the two before it.
fn order(bytes: &[u8], count: usize) -> Option<Vec<u32>> {
    let rest = bytes.strip_prefix(&[0xd1])?;
    let (mut data, mut last) = (Bytes(rest.split_at(rest.len().checked_sub(4)?).0), [0u32; 2]);
    let one = |_| {
        let n = data.number()?;
        let last = &mut last[(n & 1) as usize];
        *last = last.wrapping_add(far(n >> 1));
        Some(*last)
    };
    let out = (0..count).map(one).collect::<Option<Vec<_>>>()?;
    data.0.is_empty().then_some(out)
}

/// What the numbers stood for: directions, turns, or numbers with a point.
fn unfiltered(how: &str, bytes: &mut [u8], step: usize) -> Option<()> {
    let wide = |b: &[u8]| [0, 2, 4, 6].map(|i| i16::from_le_bytes([b[i], b[i + 1]]));
    let narrow = |v: f32| ((v * 32767.0).round() as i16).to_le_bytes();
    let direction = |x: f32, y: f32| {
        let z = 1.0 - x.abs() - y.abs();
        let under = z.min(0.0);
        let (x, y) = (x - under.copysign(x), y - under.copysign(y));
        let long = (x * x + y * y + z * z).sqrt();
        [x / long, y / long, z / long]
    };
    match (how, step) {
        ("NONE", _) => {}
        ("OCTAHEDRAL", 4) => {
            for b in bytes.chunks_exact_mut(4) {
                let one = f32::from(b[2] as i8).max(1.0);
                let [x, y, z] = direction(f32::from(b[0] as i8) / one, f32::from(b[1] as i8) / one);
                b[..3].copy_from_slice(&[x, y, z].map(|v| (v * 127.0).round() as i8 as u8));
            }
        }
        ("OCTAHEDRAL", 8) => {
            for b in bytes.chunks_exact_mut(8) {
                let [x, y, one, _] = wide(b).map(f32::from);
                b[..6].copy_from_slice(direction(x / one.max(1.0), y / one.max(1.0)).map(narrow).as_flattened());
            }
        }
        ("QUATERNION", 8) => {
            for b in bytes.chunks_exact_mut(8) {
                let [x, y, z, last] = wide(b);
                let three = [x, y, z].map(|v| f32::from(v) / f32::from(last | 3).max(1.0) * std::f32::consts::FRAC_1_SQRT_2);
                let largest = (1.0 - three.iter().map(|v| v * v).sum::<f32>()).max(0.0).sqrt();
                let mut out = [largest; 4];
                (0..3).for_each(|i| out[(last as usize + 1 + i) % 4] = three[i]);
                b.copy_from_slice(out.map(narrow).as_flattened());
            }
        }
        ("EXPONENTIAL", _) => {
            for b in bytes.chunks_exact_mut(4) {
                let n = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                let power = f32::from_bits((((n >> 24).clamp(-100, 100) + 127) as u32) << 23);
                b.copy_from_slice(&(((n << 8) >> 8) as f32 * power).to_le_bytes());
            }
        }
        _ => return None,
    }
    Some(())
}

/// Unpacks every list of a file that is packed, and has the file say where it is now.
pub fn expand(j: &mut Json, data: &mut Vec<u8>) -> Result<(), String> {
    let mut left = MOST;
    for view in j["bufferViews"].as_array_mut().into_iter().flatten() {
        let e = &view["extensions"][NAME];
        if e.is_null() {
            continue;
        }
        let (count, step, from) = (whole(&e["count"]), whole(&e["byteStride"]), whole(&e["byteOffset"]));
        let size = count.checked_mul(step).filter(|n| *n <= left).ok_or("it is too detailed when it is unpacked")?;
        left -= size;
        let all = |list: Option<Vec<u32>>| {
            let bytes = |n: u32| n.to_le_bytes().into_iter().take(step);
            Some(list?.into_iter().flat_map(bytes).collect::<Vec<u8>>()).filter(|_| [2, 4].contains(&step))
        };
        let unpacked = || {
            let bytes = data.get(from..from.checked_add(whole(&e["byteLength"]))?).filter(|_| whole(&e["buffer"]) == 0)?;
            match e["mode"].as_str()? {
                "TRIANGLES" if count.is_multiple_of(3) => all(triangles(bytes, count)),
                "INDICES" => all(order(bytes, count)),
                "ATTRIBUTES" if (4..=256).contains(&step) && step.is_multiple_of(4) => {
                    let mut out = corners(bytes, count, step)?;
                    unfiltered(e["filter"].as_str().unwrap_or("NONE"), &mut out, step)?;
                    Some(out)
                }
                _ => None,
            }
        };
        let out = unpacked().ok_or("its compressed parts are broken")?;
        *view = json!({ "buffer": 0, "byteOffset": data.len(), "byteLength": out.len(), "byteStride": step });
        data.extend(out);
    }
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
pub use write::lighter;

/// Only who exports a game needs it.
#[cfg(not(target_family = "wasm"))]
mod write {
    use super::*;
    use crate::model::{File, parts};
    use crate::texture;
    use rapier3d::glamx::{Quat, Vec3, Vec4};
    use std::collections::{BTreeMap, BTreeSet};

    fn pack_corners(bytes: &[u8], step: usize) -> Vec<u8> {
        let first = &bytes[..step];
        let (mut out, mut last) = (vec![0xa0], first.to_vec());
        for block in bytes.chunks(block(step) * step) {
            let many = block.len() / step;
            for (b, last) in last.iter_mut().enumerate() {
                let mut by = vec![0u8; many.next_multiple_of(16)];
                for (i, by) in by.iter_mut().enumerate().take(many) {
                    let now = block[i * step + b];
                    let d = now.wrapping_sub(*last);
                    (*by, *last) = ((d << 1) ^ (d >> 7).wrapping_neg(), now);
                }
                let (mut heads, mut body) = (vec![0u8; many.div_ceil(64)], Vec::new());
                for (g, by) in by.chunks(16).enumerate() {
                    let size = |how: usize| match how {
                        0 => by.iter().any(|d| *d > 0) as usize * 99,
                        3 => 16,
                        _ => how * 4 + by.iter().filter(|d| **d >= (1 << (how * 2)) - 1).count(),
                    };
                    let how = (0..4).min_by_key(|how| size(*how)).unwrap_or(3);
                    heads[g / 4] |= (how as u8) << (g % 4 * 2);
                    if how == 3 {
                        body.extend(by);
                    } else if how > 0 {
                        let (bits, most) = (how * 2, (1u8 << (how * 2)) - 1);
                        body.extend(by.chunks(8 / bits).map(|few| few.iter().fold(0, |all, d| all << bits | d.min(&most))));
                        body.extend(by.iter().filter(|d| **d >= most));
                    }
                }
                out.extend(heads.into_iter().chain(body));
            }
        }
        out.resize(out.len() + step.max(32) - step, 0);
        out.extend(first);
        out
    }

    fn write_number(out: &mut Vec<u8>, mut n: u32) {
        while n > 127 {
            out.push(n as u8 | 128);
            n >>= 7;
        }
        out.push(n as u8);
    }

    fn pack_triangles(list: &[u32]) -> Vec<u8> {
        let (mut codes, mut data, mut r) = (vec![0xe1], Vec::new(), Recent::NEW);
        for t in list.as_chunks::<3>().0 {
            // The edge may be any of its three.
            let turned = [[t[0], t[1], t[2]], [t[1], t[2], t[0]], [t[2], t[0], t[1]]];
            let edge = |t: &[u32; 3]| (0..15).find(|i| r.edge(*i) == t[..2]).map(|i| (i, *t));
            let far_code = |r: &mut Recent, c: u32, data: &mut Vec<u8>| {
                let d = c.wrapping_sub(r.last);
                r.last = c;
                write_number(data, (d << 1) ^ ((d as i32) >> 31) as u32);
            };
            if let Some((x, [a, b, c])) = turned.iter().filter_map(edge).min_by_key(|e| e.0) {
                let y = if c == r.next {
                    r.fresh();
                    0
                } else if let Some(y) = (1..13).find(|i| r.corner(*i) == c) {
                    y
                } else if c == r.last.wrapping_add(1) || c == r.last.wrapping_sub(1) {
                    let y = if c > r.last { 14 } else { 13 };
                    r.last = c;
                    y
                } else {
                    far_code(&mut r, c, &mut data);
                    15
                };
                codes.push((x << 4 | y) as u8);
                if y == 0 || y > 12 {
                    r.keep(c);
                }
                r.join(&[[c, b], [a, c]]);
                continue;
            }
            let [a, b, c] = *turned.iter().find(|t| t[0] == r.next).unwrap_or(&turned[0]);
            let mut next = r.next;
            let hows = [a, b, c].map(|c| {
                if c == next {
                    next = next.wrapping_add(1);
                    return 0;
                }
                (0..14).find(|i| r.corner(*i) == c).map_or(15, |i| i as u8 + 1)
            });
            // The first one is either new or written out.
            let hows = [if hows[0] == 0 { 0 } else { 15 }, hows[1], hows[2]];
            let both = hows[1] << 4 | hows[2];
            // Three new ones are what the first of the usual pairs says, because the other way would count from 0 again.
            if hows == [0; 3] {
                codes.push(0xf0);
            } else {
                codes.push(if hows[0] == 0 { 0xfe } else { 0xff });
                data.push(both);
                // That also counts from 0 again, and nothing here may.
                debug_assert!(both > 0 || hows[0] == 15);
            }
            if hows[0] == 15 && both == 0 {
                // Written out instead of new.
                let at = data.len() - 1;
                data[at] = 0xff;
                [a, b, c].into_iter().for_each(|c| far_code(&mut r, c, &mut data));
                [a, b, c].into_iter().for_each(|c| r.keep(c));
            } else {
                for (c, how) in [a, b, c].into_iter().zip(hows) {
                    match how {
                        0 => _ = r.fresh(),
                        15 => far_code(&mut r, c, &mut data),
                        _ => {}
                    }
                }
                [a, b, c].into_iter().zip(hows).filter(|(_, how)| how % 15 == 0).for_each(|(c, _)| r.keep(c));
            }
            r.join(&[[b, a], [c, b], [a, c]]);
        }
        codes.extend(data);
        codes.extend([0; 16]);
        codes
    }

    /// The same triangles, each across the newest edge that still has one. Next to rules that look further this packs best, and
    /// graphics cards work out fewer corners twice than in most files as they come.
    fn walk(list: &[u32]) -> Vec<u32> {
        let all = list.as_chunks::<3>().0;
        let mut beside: BTreeMap<[u32; 2], Vec<usize>> = BTreeMap::new();
        for (i, t) in all.iter().enumerate() {
            (0..3).for_each(|n| beside.entry([t[n], t[(n + 1) % 3]]).or_default().push(i));
        }
        let (mut done, mut r, mut out) = (vec![false; all.len()], Recent::NEW, Vec::with_capacity(list.len()));
        let mut from = 0;
        while let Some(start) = (from..all.len()).find(|i| !done[*i]) {
            from = start;
            let next = (0..15).find_map(|x| {
                let [a, b] = r.edge(x);
                let i = *beside.get(&[a, b])?.iter().find(|i| !done[**i])?;
                let n = (0..3).find(|n| [all[i][*n], all[i][(n + 1) % 3]] == [a, b])?;
                Some((i, [a, b, all[i][(n + 2) % 3]]))
            });
            let (i, [a, b, c]) = next.unwrap_or((start, all[start]));
            if next.is_none() {
                r.join(&[[b, a]]);
            }
            r.join(&[[c, b], [a, c]]);
            done[i] = true;
            out.extend([a, b, c]);
        }
        out
    }

    /// A file that is being written.
    #[derive(Default)]
    struct New {
        data: Vec<u8>,
        views: Vec<Json>,
        /// What the packed lists unpack to.
        whole: usize,
        /// Where lists are that stay as they are.
        same: BTreeMap<usize, usize>,
        /// Lists of times that are already there.
        times: BTreeMap<Vec<u32>, usize>,
    }

    impl New {
        fn put(&mut self, bytes: &[u8], view: Json) -> usize {
            self.data.resize(self.data.len().next_multiple_of(4), 0);
            let mut view = view;
            (view["buffer"], view["byteOffset"], view["byteLength"]) = (0.into(), self.data.len().into(), bytes.len().into());
            self.data.extend(bytes);
            self.views.push(view);
            self.views.len() - 1
        }

        /// A packed list, and what says what its numbers are.
        fn pack(&mut self, plain: &[u8], step: usize, filter: &str, mut is: Json) -> Json {
            let triangles = filter == "TRIANGLES";
            let bytes = if triangles {
                pack_triangles(&plain.as_chunks().0.iter().map(|b| u32::from_le_bytes(*b)).collect::<Vec<_>>())
            } else {
                pack_corners(plain, step)
            };
            let at = self.put(&bytes, json!({}));
            let (from, count) = (self.views[at]["byteOffset"].clone(), plain.len() / step);
            let mut how = json!({
                "buffer": 0, "byteOffset": from, "byteLength": bytes.len(), "byteStride": step, "count": count,
                "mode": if triangles { "TRIANGLES" } else { "ATTRIBUTES" }
            });
            if !triangles && filter != "NONE" {
                how["filter"] = filter.into();
            }
            self.views[at] = json!({
                "buffer": 1, "byteOffset": self.whole, "byteLength": plain.len(), "extensions": { NAME: how }
            });
            if !triangles {
                self.views[at]["byteStride"] = step.into();
            }
            self.whole += plain.len();
            (is["bufferView"], is["count"]) = (at.into(), count.into());
            is
        }

        /// Numbers as multiples of a power of two.
        fn grid(&mut self, all: &[f32], n: usize, e: i32) -> Option<Json> {
            const TYPES: [&str; 4] = ["SCALAR", "VEC2", "VEC3", "VEC4"];
            let e = e.clamp(-100, 100);
            let by = 2f64.powi(-e);
            let one = |v: &f32| {
                let m = (f64::from(*v) * by).round();
                (m.abs() < f64::from(1 << 23)).then(|| (m as i32 & 0xff_ffff | e << 24).to_le_bytes())
            };
            let bytes = all.iter().map(one).collect::<Option<Vec<_>>>()?;
            Some(self.pack(bytes.as_flattened(), n * 4, "EXPONENTIAL", json!({ "componentType": 5126, "type": TYPES[n - 1] })))
        }

        /// The same list as it was, with the parts that it has.
        fn same(&mut self, file: &File, is: &Json) -> Option<Json> {
            fn all(new: &mut New, file: &File, v: &mut Json) -> Option<()> {
                for (name, v) in v.as_object_mut()? {
                    if name == "bufferView" {
                        let old = whole(v);
                        if let Some(at) = new.same.get(&old) {
                            *v = (*at).into();
                            continue;
                        }
                        let view = &file.json["bufferViews"][old];
                        if !view.is_object() || whole(&view["buffer"]) != 0 {
                            return None;
                        }
                        let from = whole(&view["byteOffset"]);
                        let bytes = file.data.get(from..from.checked_add(whole(&view["byteLength"]))?)?;
                        let at = new.put(bytes, view.clone());
                        new.same.insert(old, at);
                        *v = at.into();
                    } else if v.is_object() {
                        all(new, file, v)?;
                    }
                }
                Some(())
            }
            let mut is = is.clone();
            all(self, file, &mut is)?;
            Some(is)
        }

        /// The whole file.
        fn finish(mut self, mut j: Json, lists: Vec<Json>) -> Option<Vec<u8>> {
            self.data.resize(self.data.len().next_multiple_of(4), 0);
            let j_ = j.as_object_mut()?;
            j_.extend([
                ("accessors".into(), lists.into()),
                ("bufferViews".into(), self.views.into()),
                // The second one says only how much all of it is when it is unpacked.
                (
                    "buffers".into(),
                    json!([
                        { "byteLength": self.data.len() },
                        { "byteLength": self.whole, "extensions": { NAME: { "fallback": true } } }
                    ]),
                ),
            ]);
            for name in ["extensionsUsed", "extensionsRequired"] {
                let old = j_.get(name).and_then(Json::as_array).cloned().unwrap_or_default();
                let all: BTreeSet<&str> = old.iter().filter_map(Json::as_str).chain([NAME, "KHR_mesh_quantization"]).collect();
                let all = json!(all);
                j_.insert(name.into(), all);
            }
            let mut text = j.to_string();
            text.extend(std::iter::repeat_n(' ', text.len().next_multiple_of(4) - text.len()));
            let long = |n: usize| (n as u32).to_le_bytes();
            let all = 28 + text.len() + self.data.len();
            let head = [
                b"glTF",
                &long(2)[..],
                &long(all),
                &long(text.len()),
                b"JSON",
                text.as_bytes(),
                &long(self.data.len()),
                b"BIN\0",
            ];
            Some([&head.concat()[..], &self.data].concat())
        }
    }

    /// The power of two that is this small a part of a size.
    fn part(size: f32, bits: i32) -> i32 {
        (size.max(1e-20).log2().floor() as i32) + 1 - bits
    }

    fn numbers(file: &File, which: usize) -> Option<(Vec<f32>, usize)> {
        fn flat<const N: usize>(file: &File, which: usize) -> Option<(Vec<f32>, usize)> {
            Some((file.numbers::<N>(&which.into()).ok()?.into_flattened(), N)).filter(|all| !all.0.is_empty())
        }
        match file.json["accessors"][which]["type"].as_str()? {
            "SCALAR" => flat::<1>(file, which),
            "VEC2" => flat::<2>(file, which),
            "VEC3" => flat::<3>(file, which),
            "VEC4" => flat::<4>(file, which),
            _ => None,
        }
    }

    /// The keys that are needed, so that straight lines between them are as good as all of them.
    fn needed(times: &[f32], off: impl Fn(usize, usize, f32, usize) -> bool) -> Vec<usize> {
        let (mut kept, last) = (vec![0], times.len() - 1);
        while let Some(&a) = kept.last().filter(|a| **a < last) {
            let good = |b: &usize| (a + 1..*b).all(|i| !off(a, *b, (times[i] - times[a]) / (times[*b] - times[a]).max(1e-9), i));
            // All of it first: most parts of most movements stand still.
            let b = if good(&last) { last } else { (a + 1..last).take(64).take_while(|b| good(b)).last().unwrap_or(a + 1) };
            kept.push(b);
        }
        kept
    }

    /// One moving part: fewer keys, and fewer bits for each. None: it stays as it is.
    fn track(new: &mut New, file: &File, s: &Json, path: &str, large: f32, lists: &mut Vec<Json>) -> Option<(usize, usize)> {
        if s["interpolation"].as_str().is_some_and(|how| how != "LINEAR") || path == "weights" {
            return None;
        }
        let ((times, 1), (values, n)) = (numbers(file, whole(&s["input"]))?, numbers(file, whole(&s["output"]))?) else {
            return None;
        };
        if values.len() != times.len() * n || n != if path == "rotation" { 4 } else { 3 } {
            return None;
        }
        let (mut rows, small): (Vec<Vec4>, f32) = if path == "rotation" {
            (values.as_chunks::<4>().0.iter().map(|q| Quat::from_array(*q).normalize().into()).collect(), 0.0005)
        } else {
            let size = if path == "scale" { 1.0 } else { large };
            (values.as_chunks::<3>().0.iter().map(|v| Vec3::from(*v).extend(0.0)).collect(), size / 4096.0)
        };
        if rows.iter().any(|v| !v.is_finite()) {
            return None;
        }
        if n == 4 {
            // The same turn can be written in two ways.
            for i in 1..rows.len() {
                let same = rows[i].dot(rows[i - 1]) >= 0.0;
                rows[i] *= if same { 1.0 } else { -1.0 };
            }
        }
        let kept = needed(&times, |a, b, t, i| {
            let between = rows[a].lerp(rows[b], t);
            let between = if n == 4 { between.normalize_or_zero() } else { between };
            between.distance(rows[i]) > small
        });
        // Few keys need times of their own, and many that are close to each other pack as well.
        let kept = if kept.len() * 2 > times.len() { (0..times.len()).collect() } else { kept };
        let mut keep = |is: Json| {
            lists.push(is);
            lists.len() - 1
        };
        let output = if n == 4 {
            let most = 2047.0;
            let pack = |i: &usize| {
                let q = rows[*i].to_array();
                let m = (0..4).max_by(|a, b| q[*a].abs().total_cmp(&q[*b].abs())).unwrap_or(0);
                let by = std::f32::consts::SQRT_2 * most * if q[m] < 0.0 { -1.0 } else { 1.0 };
                let three = [1, 2, 3].map(|i| (q[(m + i) % 4] * by).round() as i16);
                [three[0], three[1], three[2], most as i16 & !3 | m as i16].map(i16::to_le_bytes)
            };
            let bytes: Vec<_> = kept.iter().map(pack).collect();
            let is = json!({ "componentType": 5122, "normalized": true, "type": "VEC4" });
            keep(new.pack(bytes.as_flattened().as_flattened(), 8, "QUATERNION", is))
        } else {
            let flat: Vec<f32> = kept.iter().flat_map(|i| rows[*i].truncate().to_array()).collect();
            keep(new.grid(&flat, 3, part(if path == "scale" { 1.0 } else { large }, 14))?)
        };
        let clock: Vec<f32> = kept.iter().map(|i| times[*i]).collect();
        let input = match new.times.get(&clock.iter().map(|t| t.to_bits()).collect::<Vec<_>>()) {
            Some(at) => *at,
            None => {
                let bytes: Vec<u8> = clock.iter().flat_map(|t| t.to_le_bytes()).collect();
                let at = new.put(&bytes, json!({}));
                let input = keep(json!({ "bufferView": at, "componentType": 5126, "count": clock.len(), "type": "SCALAR" }));
                new.times.insert(clock.iter().map(|t| t.to_bits()).collect(), input);
                input
            }
        };
        Some((input, output))
    }

    /// The same model for people who wait for it: without the movements that have other names and without what is never drawn,
    /// with smaller pictures, and with its triangles and movements packed. None: it is no such
    /// file, or too odd. A very small one can get larger.
    pub fn lighter(bytes: &[u8], used: &BTreeSet<&str>) -> Option<Vec<u8>> {
        let (mut j, mut data) = parts(bytes)?;
        expand(&mut j, &mut data).ok()?;
        let nothing = || Json::Object(Default::default());
        // Names and numbers stay, so that the same movements are found, and so does which parts can move: movements from another
        // file look for those by name.
        let all = || j["animations"].as_array().into_iter().flatten();
        let is_used = |a: &Json| used.contains(a["name"].as_str().unwrap_or_default());
        let parts = |a: &Json| {
            a["channels"].as_array().into_iter().flatten().filter_map(|c| c["target"]["node"].as_u64()).collect::<Vec<_>>()
        };
        let mut moving: BTreeSet<u64> = all().filter(|a| is_used(a)).flat_map(parts).collect();
        for a in j["animations"].as_array_mut().into_iter().flatten().filter(|a| !is_used(a)) {
            let others: Vec<_> = parts(a).into_iter().filter(|n| moving.insert(*n)).collect();
            let others: Vec<Json> = others.iter().map(|n| json!({ "target": { "node": n } })).collect();
            a.as_object_mut()?.extend([("channels".into(), others.into()), ("samplers".into(), json!([]))]);
        }
        // What is drawn, as `primitive` in model.rs reads it.
        let materials = j["materials"].take();
        let infos = |m: &Json| {
            let surface = &m["pbrMetallicRoughness"];
            [&surface["baseColorTexture"], &m["normalTexture"], &surface["metallicRoughnessTexture"]].map(Json::clone)
        };
        let mut drawn = BTreeSet::new();
        for p in j["meshes"].as_array_mut().into_iter().flatten().filter_map(|m| m["primitives"].as_array_mut()).flatten() {
            let pictures = infos(&materials[p["material"].as_u64().map_or(usize::MAX, |m| m as usize)]);
            drawn.extend(pictures.iter().filter_map(|i| i["index"].as_u64()));
            let first = pictures.iter().find(|i| !i.is_null());
            let uv = first.map(|i| format!("TEXCOORD_{}", whole(&i["texCoord"])));
            let keep = ["POSITION", "NORMAL", "COLOR_0", "JOINTS_0", "WEIGHTS_0"];
            p["attributes"].as_object_mut()?.retain(|name, _| keep.contains(&name.as_str()) || Some(name) == uv.as_ref());
            for t in p["targets"].as_array_mut().into_iter().flatten() {
                t.as_object_mut()?.retain(|name, _| ["POSITION", "NORMAL"].contains(&name.as_str()));
            }
        }
        j["materials"] = materials;
        let drawn: BTreeSet<usize> = drawn.iter().map(|t| whole(&j["textures"][*t as usize]["source"])).collect();
        let file = File { json: j, data };
        let j = &file.json;
        let lists = j["accessors"].as_array().map_or(0, Vec::len);
        let (mut new, mut out) = (New::default(), vec![nothing(); lists]);

        // Parts that share their corners stay together: what names them, and what each list in it is.
        type Lists<'a> = BTreeMap<usize, (&'a str, bool)>;
        let mut groups: BTreeMap<Vec<usize>, (Lists, Vec<Option<usize>>)> = BTreeMap::new();
        let mut steps: BTreeMap<usize, i32> = BTreeMap::new();
        for m in j["meshes"].as_array().into_iter().flatten() {
            let (mut places, mut size) = (Vec::new(), 0f32);
            for p in m["primitives"].as_array().into_iter().flatten() {
                let mut all = Lists::new();
                let main = p["attributes"].as_object().into_iter().map(|a| (a, false));
                let moved = p["targets"].as_array().into_iter().flatten().filter_map(Json::as_object).map(|a| (a, true));
                for (list, moved) in main.chain(moved) {
                    for (name, v) in list {
                        let at = v.as_u64().map(|v| v as usize).filter(|v| *v < lists)?;
                        // One list as two things: leave such a file alone.
                        if all.insert(at, (name, moved)).is_some_and(|old| old != (name, moved)) {
                            return None;
                        }
                        if name == "POSITION" {
                            places.push(at);
                        }
                    }
                }
                let (at, _) = numbers(&file, whole(&p["attributes"]["POSITION"])).filter(|all| all.1 == 3)?;
                for n in 0..3 {
                    let all = || at.iter().skip(n).step_by(3);
                    size = size.max(all().copied().fold(f32::MIN, f32::max) - all().copied().fold(f32::MAX, f32::min));
                }
                let order = p["indices"].as_u64().map(|i| i as usize).filter(|_| p["mode"].as_u64().unwrap_or(4) == 4);
                let group = groups.entry(all.keys().copied().collect()).or_insert((all, Vec::new()));
                if !group.1.contains(&order) {
                    group.1.push(order);
                }
            }
            // The same for all parts of it, so that no gap opens between them.
            for at in places {
                let e = part(size, 15);
                steps.entry(at).and_modify(|old| *old = e.min(*old)).or_insert(e);
            }
        }
        let mut uses: BTreeMap<usize, usize> = BTreeMap::new();
        for (all, orders) in groups.values() {
            all.keys().copied().chain(orders.iter().flatten().copied()).for_each(|i| *uses.entry(i).or_default() += 1);
        }
        for (all, orders) in groups.values() {
            let alone = |i: &usize| uses[i] == 1 && j["accessors"][*i]["sparse"].is_null();
            let count = whole(&j["accessors"][*all.keys().next()?]["count"]);
            let same = all.keys().all(|i| alone(i) && whole(&j["accessors"][*i]["count"]) == count);
            let orders: Option<Vec<usize>> = orders.iter().copied().collect();
            let mut places: Option<Vec<usize>> = None;
            for i in orders.iter().flatten() {
                if out[*i] != nothing() {
                    continue;
                }
                let (list, _) = numbers(&file, *i)?;
                let mut list: Vec<u32> = list.iter().map(|v| *v as u32).collect();
                if list.iter().any(|v| *v as usize >= count) || !list.len().is_multiple_of(3) {
                    return None;
                }
                if same && orders.iter().flatten().all(alone) {
                    // Corners in the order in which they are first needed. New numbers start at `count`, those not needed stay out.
                    let to = places.get_or_insert_default();
                    let mut known: BTreeMap<usize, u32> = to.iter().enumerate().map(|(new, old)| (*old, new as u32)).collect();
                    list = walk(&list);
                    for v in &mut list {
                        let old = *v as usize;
                        *v = *known.entry(old).or_insert_with(|| {
                            to.push(old);
                            to.len() as u32 - 1
                        });
                    }
                }
                let plain: Vec<u8> = list.iter().flat_map(|v| v.to_le_bytes()).collect();
                out[*i] = new.pack(&plain, 4, "TRIANGLES", json!({ "componentType": 5125, "type": "SCALAR" }));
            }
            for (i, (name, moved)) in all {
                let is = &j["accessors"][*i];
                if out[*i] != nothing() {
                    continue;
                }
                let Some((values, n)) = numbers(&file, *i).filter(|_| is["sparse"].is_null()) else {
                    out[*i] = new.same(&file, is)?;
                    continue;
                };
                let values: Vec<f32> = match &places {
                    Some(places) => places.iter().flat_map(|p| &values[p * n..][..n]).copied().collect(),
                    None => values,
                };
                let bytes = |most: f32| values.iter().map(|v| (v * most).round() as u8).collect::<Vec<u8>>();
                let whole_bytes = values.iter().all(|v| (0.0..=255.0).contains(v));
                let packed = match *name {
                    "POSITION" => new.grid(&values, n, steps[i]),
                    "NORMAL" if *moved => new.grid(&values, n, -8),
                    "NORMAL" if n == 3 => {
                        let one = |v: &[f32; 3]| {
                            let v = Vec3::from(*v) / v.iter().map(|v| v.abs()).sum::<f32>().max(1e-20);
                            let (mut x, mut y) = (v.x, v.y);
                            if v.z < 0.0 {
                                (x, y) = ((1.0 - y.abs()).copysign(x), (1.0 - x.abs()).copysign(y));
                            }
                            [(x * 511.0).round() as i16, (y * 511.0).round() as i16, 511, 0].map(i16::to_le_bytes)
                        };
                        let bytes: Vec<_> = values.as_chunks().0.iter().map(one).collect();
                        let is = json!({ "componentType": 5122, "normalized": true, "type": "VEC3" });
                        Some(new.pack(bytes.as_flattened().as_flattened(), 8, "OCTAHEDRAL", is))
                    }
                    "JOINTS_0" if n == 4 && whole_bytes => {
                        Some(new.pack(&bytes(1.0), 4, "NONE", json!({ "componentType": 5121, "type": "VEC4" })))
                    }
                    "WEIGHTS_0" if n == 4 && values.iter().all(|v| (0.0..=1.0).contains(v)) => {
                        let is = json!({ "componentType": 5121, "normalized": true, "type": "VEC4" });
                        Some(new.pack(&bytes(255.0), 4, "NONE", is))
                    }
                    "COLOR_0" => new.grid(&values, n, -12),
                    name if name.starts_with("TEXCOORD") => new.grid(&values, n, -12),
                    _ => None,
                };
                // Without its own order it can stay as it is.
                out[*i] = match packed {
                    Some(is) => is,
                    None if places.is_none() => new.same(&file, is)?,
                    None => return None,
                };
            }
        }

        let mut j = j.clone();
        let mut animations = j["animations"].take();
        let keys = |a: &Json| {
            let channels = a["channels"].as_array().cloned().unwrap_or_default();
            channels.into_iter().map(|c| (whole(&c["sampler"]), c["target"]["path"].as_str().unwrap_or_default().to_string()))
        };
        let moves: Vec<&Json> = animations.as_array().into_iter().flatten().collect();
        let ways =
            moves.iter().flat_map(|a| keys(a).filter(|k| k.1 == "translation").map(|k| whole(&a["samplers"][k.0]["output"])));
        let large = ways.collect::<BTreeSet<_>>().into_iter().filter_map(|i| numbers(&file, i)).flat_map(|all| all.0);
        let large = large.fold(0.0, |most: f32, v| most.max(v.abs()));
        for a in animations.as_array_mut().into_iter().flatten() {
            let paths: BTreeMap<usize, String> = keys(a).collect();
            for (i, s) in a["samplers"].as_array_mut().into_iter().flatten().enumerate() {
                let Some(path) = paths.get(&i).filter(|_| s.is_object()) else { continue };
                if let Some((input, output)) = track(&mut new, &file, s, path, large, &mut out) {
                    (s["input"], s["output"]) = (input.into(), output.into());
                    continue;
                }
                for name in ["input", "output"] {
                    let at = whole(&s[name]);
                    if out.get(at)? == &nothing() {
                        out[at] = new.same(&file, &file.json["accessors"][at])?;
                    }
                }
            }
        }
        if !animations.is_null() {
            j["animations"] = animations;
        }
        for s in j["skins"].as_array().into_iter().flatten() {
            let Some(at) = s["inverseBindMatrices"].as_u64().map(|at| at as usize) else { continue };
            if out.get(at)? == &nothing() {
                out[at] = new.same(&file, &file.json["accessors"][at])?;
            }
        }
        for (i, image) in j["images"].as_array_mut().into_iter().flatten().enumerate() {
            if !drawn.contains(&i) {
                *image = nothing();
            } else if !image["bufferView"].is_null() {
                let view = &file.json["bufferViews"][whole(&image["bufferView"])];
                let from = whole(&view["byteOffset"]);
                *image = match texture::smaller(file.data.get(from..from.checked_add(whole(&view["byteLength"]))?)?) {
                    Some(small) => {
                        let kind = if small[0] == 0xff { "image/jpeg" } else { "image/png" };
                        json!({ "bufferView": new.put(&small, json!({})), "mimeType": kind })
                    }
                    None => new.same(&file, image)?,
                };
            }
        }
        new.finish(j, out)
    }
}
