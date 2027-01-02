//! Reads `.glb` files into plain triangles. What it cannot show, it refuses by name instead of drawing something else.

use crate::figure::{Bones, Faces, MOST_BONES, MOST_MOVES, Node, Rig};
use crate::mesh::{FACE, Mesh, Vertex};
use crate::texture::{self, Texture};
use crate::world::TEXTURES;
use rapier3d::glamx::{Mat3, Mat4, Quat, Vec3};
use serde_json::Value as Json;
use std::collections::BTreeSet;
use std::rc::Rc;

const MOST_CORNERS: usize = 200_000;
const MOST_PARTS: usize = 10_000;
pub const MOST_FACES: usize = 256;
/// Corners in all faces of a game together, each with how far it moves. Each takes 32 bytes.
pub const MOST_MOVED: usize = 500_000;

pub struct File {
    pub json: Json,
    data: Vec<u8>,
}

/// What is in a file.
#[derive(Clone)]
pub struct Model {
    pub mesh: Mesh,
    pub textures: Vec<Texture>,
    /// What bends it. Its corners are then where the bones want them, and not yet where they are seen.
    pub bones: Option<Rc<Bones>>,
}

/// What holds the corners of a part.
enum Hold {
    /// Nothing ever moves.
    Nothing,
    Bone(u8),
    /// The first bone of its skin, and how many there are.
    Skin(usize, usize),
}

pub(crate) fn whole(v: &Json) -> usize {
    v.as_u64().unwrap_or(0) as usize
}

fn floats<const N: usize>(v: &Json, default: [f32; N]) -> [f32; N] {
    let mut out = default;
    out.iter_mut().zip(v.as_array().into_iter().flatten()).for_each(|(o, v)| *o = v.as_f64().unwrap_or(0.0) as f32);
    out
}

impl File {
    /// The numbers of an accessor, `N` for each corner. Fractions stored as whole numbers become 0 to 1 again.
    pub fn numbers<const N: usize>(&self, which: &Json) -> Result<Vec<[f32; N]>, String> {
        let a = &self.json["accessors"][whole(which)];
        let view = &self.json["bufferViews"][whole(&a["bufferView"])];
        if a["sparse"].is_null() && a["bufferView"].is_null() || whole(&view["buffer"]) != 0 {
            return Err("its numbers are stored in a way that is not supported, or in another file".into());
        }
        let parts = match a["type"].as_str() {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            Some("MAT4") => 16,
            _ => 0,
        };
        let (size, scale) = match a["componentType"].as_u64() {
            Some(5120) => (1, 127.0),
            Some(5121) => (1, 255.0),
            Some(5122) => (2, 32767.0),
            Some(5123) => (2, 65535.0),
            Some(5125) => (4, 1.0),
            Some(5126) => (4, 1.0),
            _ => return Err("it has a type of number that is not supported".into()),
        };
        let signed = matches!(a["componentType"].as_u64(), Some(5120 | 5122));
        let (float, scale) = (a["componentType"] == 5126, if a["normalized"] == true { scale } else { 1.0 });
        if parts < N {
            return Err("a list of numbers in it has the wrong form".into());
        }
        let count = whole(&a["count"]);
        if count > MOST_CORNERS * 6 {
            return Err(format!("it is too detailed: the limit is {MOST_CORNERS} corners"));
        }
        let one = |at: usize, (size, float, signed): (usize, bool, bool)| -> Option<f32> {
            let b = self.data.get(at..at.checked_add(size)?)?;
            Some(match (size, float) {
                (1, _) if signed => f32::from(b[0] as i8),
                (2, _) if signed => f32::from(i16::from_le_bytes([b[0], b[1]])),
                (1, _) => f32::from(b[0]),
                (2, _) => f32::from(u16::from_le_bytes([b[0], b[1]])),
                (_, true) => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                _ => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32,
            })
        };
        let items = |at: &Json, view: &Json, count: usize| {
            let step = Some(whole(&view["byteStride"])).filter(|s| *s > 0).unwrap_or(parts * size);
            let from = whole(&view["byteOffset"]).saturating_add(whole(&at["byteOffset"]));
            let mut out = Vec::with_capacity(count);
            for i in 0..count {
                let mut item = [0.0; N];
                for (n, v) in item.iter_mut().enumerate() {
                    let read = one(from.saturating_add(i * step + n * size), (size, float, signed)).filter(|v| v.is_finite());
                    *v = read.ok_or("it is cut off or broken")? / scale;
                }
                out.push(item);
            }
            Ok::<_, String>(out)
        };
        let mut out = if a["bufferView"].is_null() { vec![[0.0; N]; count] } else { items(a, view, count)? };
        // Only some of them, each with its place. What lies below is often nothing at all.
        let some = &a["sparse"];
        if !some.is_null() {
            let (places, values, many) = (&some["indices"], &some["values"], whole(&some["count"]).min(count));
            let of = |v: &Json| &self.json["bufferViews"][whole(&v["bufferView"])];
            let size = match places["componentType"].as_u64() {
                Some(5121) => 1,
                Some(5123) => 2,
                _ => 4,
            };
            let from = whole(&of(places)["byteOffset"]).saturating_add(whole(&places["byteOffset"]));
            for (i, item) in items(values, of(values), many)?.into_iter().enumerate() {
                let at = one(from.saturating_add(i * size), (size, false, false)).ok_or("it is cut off or broken")?;
                *out.get_mut(at as usize).ok_or("it is cut off or broken")? = item;
            }
        }
        Ok(out)
    }

    /// A picture in the file, by what a material says about it.
    fn picture(&self, which: &Json) -> Result<Option<Vec<u8>>, String> {
        if which.is_null() {
            return Ok(None);
        }
        let image = &self.json["images"][whole(&self.json["textures"][whole(&which["index"])]["source"])];
        if image["bufferView"].is_null() {
            return Err("its pictures are in other files: export it as one .glb".into());
        }
        let view = &self.json["bufferViews"][whole(&image["bufferView"])];
        let from = whole(&view["byteOffset"]);
        let bytes = self.data.get(from..from.saturating_add(whole(&view["byteLength"]))).ok_or("it is cut off or broken")?;
        Ok(Some(bytes.to_vec()))
    }

    /// The four bones of each corner, and how much each holds it: 255 in all.
    fn holds(&self, p: &Json, hold: &Hold, count: usize) -> Result<Vec<[u8; 8]>, String> {
        let (from, most) = match *hold {
            Hold::Nothing => return Ok(Vec::new()),
            Hold::Bone(b) => return Ok(vec![[b, 0, 0, 0, 255, 0, 0, 0]; count]),
            Hold::Skin(from, most) => (from, most),
        };
        let list = |name: &str| self.numbers::<4>(&p["attributes"][name]);
        let (joints, shares) = (list("JOINTS_0")?, list("WEIGHTS_0")?);
        if joints.len() != count || shares.len() != count || joints.iter().flatten().any(|j| !(0.0..most as f32).contains(j)) {
            return Err("its bones are broken".into());
        }
        let one = |(joints, shares): (&[f32; 4], &[f32; 4])| {
            let all = shares.iter().map(|s| s.max(0.0)).sum::<f32>();
            let mut out = [0; 8];
            for n in 0..4 {
                out[n] = (from + joints[n] as usize) as u8;
                out[n + 4] = if all > 0.0 { (shares[n].max(0.0) / all * 255.0) as u8 } else { 0 };
            }
            // What was rounded away goes to the one that holds most.
            let most = (4..8).max_by_key(|n| out[*n]).unwrap_or(4);
            out[most] += 255 - out[4..].iter().sum::<u8>();
            out
        };
        Ok(joints.iter().zip(&shares).map(one).collect())
    }

    /// The faces that a part of the file can make, by their names, or by numbers if they have none.
    pub fn faces(&self, mesh: usize) -> Vec<String> {
        let mesh = &self.json["meshes"][mesh];
        let all = mesh["primitives"].as_array().into_iter().flatten().filter_map(|p| p["targets"].as_array());
        let name = |i: usize| mesh["extras"]["targetNames"][i].as_str().filter(|n| !n.is_empty());
        let many = all.map(Vec::len).max().unwrap_or(0).min(MOST_FACES + 1);
        (0..many).map(|i| name(i).map_or_else(|| format!("{i}"), |n| n.chars().take(60).collect())).collect()
    }

    /// Puts down how far each face moves each corner of a part, and gives for each corner where that begins, from 1. 0: it stays.
    fn moved(&self, p: &Json, mesh: usize, count: usize, turn: Mat3, lean: Mat3, out: &mut Parts) -> Result<Vec<u32>, String> {
        let targets = p["targets"].as_array().filter(|t| !t.is_empty() && out.faces.lost.is_none());
        let Some(targets) = targets else { return Ok(Vec::new()) };
        if targets.len() > MOST_FACES || !out.takes(targets.len() * (count + 200)) {
            return Err(format!("they are too detailed, or more than {MOST_FACES}"));
        }
        let mut each = vec![Vec::new(); count];
        for (target, name) in targets.iter().zip(self.faces(mesh)) {
            let which = out.faces.names.iter().position(|n| *n == name).unwrap_or_else(|| {
                out.faces.names.push(name);
                out.faces.rest.push(0.0);
                out.faces.names.len() - 1
            });
            if which >= MOST_FACES {
                return Err(format!("the limit is {MOST_FACES} faces"));
            }
            let list = |name: &str| {
                match &target[name] {
                    Json::Null => Ok(vec![[0.0; 3]; count]),
                    // Another length is wrong, and could be a long one that many parts name.
                    v if whole(&self.json["accessors"][whole(v)]["count"]) != count => Err("they are broken".to_string()),
                    v => self.numbers::<3>(v),
                }
            };
            let (far, lean_by) = (list("POSITION")?, list("NORMAL")?);
            let most = far.iter().map(|f| Vec3::from(*f).length()).fold(0.0, f32::max);
            for ((each, far), by) in each.iter_mut().zip(&far).zip(&lean_by) {
                if Vec3::from(*far).length() > most * 1e-4 {
                    let ([x, y, z], [a, b, c]) = ((turn * Vec3::from(*far)).into(), (lean * Vec3::from(*by)).into());
                    each.push([x, y, z, which as f32 + 1.0, a, b, c, 0.0]);
                }
            }
        }
        if out.faces.list.len() + each.iter().map(Vec::len).sum::<usize>() > MOST_MOVED {
            return Err(format!("they move too many corners: the limit is {MOST_MOVED} in all of them together"));
        }
        let mut starts = Vec::with_capacity(count);
        for mut all in each {
            let Some(last) = all.last_mut() else {
                starts.push(0);
                continue;
            };
            last[3] = -last[3];
            starts.push(out.faces.list.len() as u32 + 1);
            out.faces.list.extend(all);
        }
        Ok(starts)
    }

    /// `mirrored`: it is seen as in a mirror in the end.
    fn primitive(
        &self,
        (p, mesh): (&Json, usize),
        place: Mat4,
        mirrored: bool,
        hold: &Hold,
        out: &mut Parts,
    ) -> Result<(), String> {
        if p["mode"].as_u64().unwrap_or(4) != 4 {
            return Err("it has lines, points or strips, and only triangles can be drawn".into());
        }
        if p["attributes"]["POSITION"].is_null() {
            return Err("a part of it has no corners".into());
        }
        let at = self.numbers::<3>(&p["attributes"]["POSITION"])?;
        out.read += at.len();
        if out.read > MOST_CORNERS * 50 {
            return Err("its parts together have too many corners".into());
        }
        let order: Vec<u32> = if p["indices"].is_null() {
            (0..at.len() as u32).collect()
        } else {
            self.numbers::<1>(&p["indices"])?.iter().map(|i| i[0] as u32).collect()
        };
        if order.iter().any(|i| *i as usize >= at.len()) || !order.len().is_multiple_of(3) {
            return Err("its triangles are broken".into());
        }
        // One that does not fit is not read at all: it could be long, and used by many parts.
        let fits = |v: &Json| !v.is_null() && whole(&self.json["accessors"][whole(v)]["count"]) == at.len();
        let list = |name: &str| Some(&p["attributes"][name]).filter(|v| fits(v));
        let normals = list("NORMAL").map(|v| self.numbers::<3>(v)).transpose()?;
        let tints = list("COLOR_0").map(|v| self.numbers::<3>(v)).transpose()?;
        let which = p["material"].as_u64().map_or(usize::MAX, |m| m as usize);
        let material = &self.json["materials"][which];
        let surface = &material["pbrMetallicRoughness"];
        let paint = floats(&surface["baseColorFactor"], [1.0; 4]);
        let infos = [&surface["baseColorTexture"], &material["normalTexture"], &surface["metallicRoughnessTexture"]];
        // All pictures of a material lie in the same way, as in the first of them.
        let first = infos.into_iter().find(|i| !i.is_null());
        let uvs = match first.map(|i| &p["attributes"][format!("TEXCOORD_{}", whole(&i["texCoord"]))]) {
            Some(v) if fits(v) => Some(self.numbers::<2>(v)?),
            _ => None,
        };
        let moved = &first.unwrap_or(&Json::Null)["extensions"]["KHR_texture_transform"];
        let (by, scale) = (floats(&moved["offset"], [0.0; 2]), floats(&moved["scale"], [1.0; 2]));
        let skin = if uvs.is_none() {
            None
        } else {
            let pictures = &mut out.pictures;
            let at = match pictures.iter().position(|p| p.0 == which) {
                Some(at) => at,
                None if pictures.len() >= texture::MOST => return Err(format!("it has more than {} textures", texture::MOST)),
                None => {
                    let [color, normal, rough] = infos.map(|i| self.picture(i));
                    pictures.push((which, Texture { files: [color?, normal?, rough?], size: 0.0 }));
                    pictures.len() - 1
                }
            };
            let much = |name: &str| surface[name].as_f64().map_or(1.0, |v| v.clamp(0.0, 1.0) as f32);
            Some([-1.0, TEXTURES + at as f32, much("roughnessFactor"), much("metallicFactor")])
        };
        let turn = Mat3::from_mat4(place);
        let holds = self.holds(p, hold, at.len())?;
        // A mirrored part would show its inside. If only its bone mirrors it, its flat sides look the other way until then.
        let outward = if mirrored == (turn.determinant() < 0.0) { 1.0 } else { -1.0 };
        let lean = if turn.determinant().abs() > 1e-12 { turn.inverse().transpose() } else { turn };
        // Without its faces a model can still be seen.
        let moved = self.moved(p, mesh, at.len(), turn, lean, out).unwrap_or_else(|e| {
            out.faces.lost = Some(e);
            Vec::new()
        });
        let corner = |i: u32| {
            let i = i as usize;
            let tint = tints.as_ref().map_or([1.0; 3], |t| t[i]);
            let normal = normals.as_ref().map_or(Vec3::Y, |n| (lean * Vec3::from(n[i])).normalize_or_zero());
            let at = place.transform_point3(Vec3::from(at[i])).to_array();
            let mut v = Vertex::new(at, normal.to_array(), [0, 1, 2].map(|c| tint[c] * paint[c]));
            v.color[3] += moved.get(i).map_or(0.0, |from| FACE * *from as f32);
            let uv = uvs.as_ref().map_or([0.0; 2], |u| [0, 1].map(|c| u[i][c] * scale[c] + by[c]));
            Vertex { skin: skin.unwrap_or(v.skin), uv, ..v }
        };
        let mesh = &mut out.mesh;
        if mesh.indices.len() + order.len() > MOST_CORNERS * 6 {
            return Err(format!("it is too detailed: the limit is {} triangles", MOST_CORNERS * 2));
        }
        let base = mesh.vertices.len() as u32;
        let added = if normals.is_some() { at.len() } else { order.len() };
        if mesh.vertices.len() + added > MOST_CORNERS {
            return Err(format!("it is too detailed: the limit is {MOST_CORNERS} corners"));
        }
        if normals.is_some() {
            mesh.vertices.extend((0..at.len() as u32).map(corner));
            out.holds.extend(&holds);
        }
        for t in order.chunks(3) {
            let t = if mirrored { [t[0], t[2], t[1]] } else { [t[0], t[1], t[2]] };
            if normals.is_some() {
                mesh.indices.extend(t.map(|i| base + i));
                continue;
            }
            // Without normals a model has flat sides.
            let mut three = t.map(corner);
            let [a, b, c] = three.map(|v| Vec3::from(v.at));
            let face = ((b - a).cross(c - a).normalize_or_zero() * outward).to_array();
            three.iter_mut().for_each(|v| v.normal = face);
            let next = mesh.vertices.len() as u32;
            mesh.vertices.extend(three);
            mesh.indices.extend([next, next + 1, next + 2]);
            out.holds.extend(t.iter().filter_map(|i| holds.get(*i as usize)));
        }
        Ok(())
    }
}

/// The textures so far, each with the number of its material.
type Pictures = Vec<(usize, Texture)>;

/// The same model without the movements that have other names, and without what only they need. None if that changes nothing.
pub fn lighter(bytes: &[u8], used: &BTreeSet<&str>) -> Option<Vec<u8>> {
    let word = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize);
    let text_end = 20 + word(12).filter(|_| bytes.starts_with(b"glTF"))?;
    let mut j: Json = serde_json::from_slice(bytes.get(20..text_end)?).ok()?;
    let data = bytes.get(text_end + 8..)?;
    // Names and numbers stay, so that the same movements are found.
    for a in j["animations"].as_array_mut()?.iter_mut().filter(|a| !used.contains(a["name"].as_str().unwrap_or_default())) {
        (a["channels"], a["samplers"]) = (Json::Array(Vec::new()), Json::Array(Vec::new()));
    }
    // Every number with one of these names, wherever it is.
    fn find(j: &Json, names: &[&str], out: &mut BTreeSet<usize>) {
        match j {
            Json::Array(all) => all.iter().for_each(|v| find(v, names, out)),
            Json::Object(all) => all.iter().for_each(|(name, v)| match v.as_u64() {
                Some(n) if names.is_empty() || names.contains(&name.as_str()) => _ = out.insert(n as usize),
                _ => find(v, if ["attributes", "targets"].contains(&name.as_str()) { &[] } else { names }, out),
            }),
            _ => {}
        }
    }
    let (mut lists, mut views) = (BTreeSet::new(), BTreeSet::new());
    for part in ["meshes", "skins", "animations", "extensions"] {
        find(&j[part], &["indices", "inverseBindMatrices", "input", "output"], &mut lists);
    }
    for (name, v) in j.as_object()?.iter().filter(|(name, _)| *name != "bufferViews") {
        match v.as_array().filter(|_| name == "accessors") {
            Some(all) => lists.iter().filter_map(|i| all.get(*i)).for_each(|a| find(a, &["bufferView"], &mut views)),
            None => find(v, &["bufferView"], &mut views),
        }
    }
    let nothing = || Json::Object(Default::default());
    j["accessors"].as_array_mut()?.iter_mut().enumerate().filter(|(i, _)| !lists.contains(i)).for_each(|(_, a)| *a = nothing());
    j["bufferViews"].as_array_mut()?.iter_mut().enumerate().filter(|(i, _)| !views.contains(i)).for_each(|(_, v)| *v = nothing());
    let mut kept = Vec::new();
    for v in j["bufferViews"].as_array_mut()?.iter_mut().filter(|v| v["buffer"] == 0) {
        let from = whole(&v["byteOffset"]);
        let part = data.get(from..from.checked_add(whole(&v["byteLength"]))?)?;
        (v["byteOffset"], v["byteLength"]) = (kept.len().into(), part.len().into());
        kept.extend(part);
        kept.resize(kept.len().next_multiple_of(4), 0);
        // Parts that overlap would make it larger.
        if kept.len() > data.len() {
            return None;
        }
    }
    *j["buffers"].get_mut(0)?.get_mut("byteLength")? = kept.len().into();
    let mut text = j.to_string();
    text.extend(std::iter::repeat_n(' ', text.len().next_multiple_of(4) - text.len()));
    let long = |n: usize| (n as u32).to_le_bytes();
    let all = 28 + text.len() + kept.len();
    let head = [b"glTF", &long(2)[..], &long(all), &long(text.len()), b"JSON", text.as_bytes(), &long(kept.len()), b"BIN\0"];
    (all < bytes.len()).then(|| [&head.concat()[..], &kept].concat())
}

/// What was read so far.
#[derive(Default)]
struct Parts {
    mesh: Mesh,
    pictures: Pictures,
    holds: Vec<[u8; 8]>,
    faces: Faces,
    /// Corners, also those that were left out.
    read: usize,
    /// How much work faces were.
    work: usize,
}

impl Parts {
    /// Whether there may be so much more work for faces.
    fn takes(&mut self, more: usize) -> bool {
        self.work = self.work.saturating_add(more);
        self.work <= MOST_CORNERS * 100
    }
}

/// A part of the file that is still to be read.
struct Left {
    node: usize,
    place: Mat4,
    /// The part that it hangs on, and the closest one above it that moves. Seen from that one, where it is.
    parent: usize,
    bone: usize,
    from_bone: Mat4,
}

/// All triangles of a `.glb` file, as large as they are in it, its textures, and its bones if something in it moves or bends.
pub fn read(bytes: &[u8]) -> Result<Model, String> {
    let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    if !bytes.starts_with(b"glTF") || word(4) != Some(2) {
        return Err("this is not a .glb file (glTF 2, all in one file)".into());
    }
    let broken = || "it is cut off or broken".to_string();
    let text_end = word(12).and_then(|n| n.checked_add(20)).ok_or_else(broken)?;
    let json: Json = serde_json::from_slice(bytes.get(20..text_end).ok_or_else(broken)?).map_err(|_| broken())?;
    let file = File { json, data: bytes.get(text_end + 8..).unwrap_or(&[]).to_vec() };
    let j = &file.json;
    let needs = j["extensionsRequired"].as_array().into_iter().flatten().filter_map(Json::as_str);
    if let Some(name) = needs.into_iter().find(|n| !n.starts_with("KHR_materials_") && *n != "KHR_texture_transform") {
        return Err(format!("it needs {name}, which is not supported: export it without compression"));
    }
    if !j["buffers"][0]["uri"].is_null() {
        return Err("its data is in another file: export it as one .glb".into());
    }
    let list = |v: &'_ Json| v.as_array().map_or(0, Vec::len);
    if list(&j["animations"]) > MOST_MOVES {
        return Err(format!("it has more than {MOST_MOVES} movements"));
    }
    let bends = list(&j["animations"]) + list(&j["skins"]) > 0;
    let channels = j["animations"].as_array().into_iter().flatten().filter_map(|a| a["channels"].as_array()).flatten();
    let moving: BTreeSet<usize> = channels.filter_map(|c| c["target"]["node"].as_u64()).map(|n| n as usize).collect();
    let mut out = Parts::default();
    // The first part holds all others, and the first bone is that one.
    let mut all = vec![Node { id: usize::MAX, parent: 0, own: Mat4::IDENTITY }];
    let (mut bones, mut skins) = (vec![(usize::MAX, Mat4::IDENTITY)], Vec::<(usize, usize, usize)>::new());
    let more = || format!("it has more than {} bones and parts that move", MOST_BONES - 1);
    let nodes = |v: &Json| v.as_array().into_iter().flatten().map(whole).collect::<Vec<_>>();
    let start = |node| Left { node, place: Mat4::IDENTITY, parent: 0, bone: 0, from_bone: Mat4::IDENTITY };
    let mut left: Vec<Left> = nodes(&j["scenes"][whole(&j["scene"])]["nodes"]).into_iter().map(start).collect();
    let mut seen = 0;
    while let Some(part) = left.pop() {
        let node = &j["nodes"][part.node];
        let parts = j["meshes"][node["mesh"].as_u64().map_or(usize::MAX, |m| m as usize)]["primitives"].as_array();
        // Counted before they are kept, because a part can name itself many times.
        seen += 1 + node["children"].as_array().map_or(0, Vec::len) + parts.map_or(0, Vec::len);
        if seen > MOST_PARTS {
            return Err(format!("it has more than {MOST_PARTS} parts"));
        }
        let own = if node["matrix"].is_null() {
            Mat4::from_scale_rotation_translation(
                floats(&node["scale"], [1.0; 3]).into(),
                Quat::from_array(floats(&node["rotation"], [0.0, 0.0, 0.0, 1.0])),
                floats(&node["translation"], [0.0; 3]).into(),
            )
        } else {
            Mat4::from_cols_array(&floats(&node["matrix"], [0.0; 16]))
        };
        let place = part.place * own;
        let (mut parent, mut bone, mut from_bone) = (0, part.bone, part.from_bone * own);
        if bends {
            parent = all.len();
            all.push(Node { id: part.node, parent: part.parent, own });
            if moving.contains(&part.node) {
                (bone, from_bone) = (bones.len(), Mat4::IDENTITY);
                bones.push((part.node, Mat4::IDENTITY));
            }
        }
        left.extend(nodes(&node["children"]).into_iter().map(|node| Left { node, place, parent, bone, from_bone }));
        let mut hold = if bends { Hold::Bone(bone as u8) } else { Hold::Nothing };
        if let (Some(s), Some(_)) = (node["skin"].as_u64(), parts) {
            let s = s as usize;
            if !skins.iter().any(|(known, ..)| *known == s) {
                let joints = nodes(&j["skins"][s]["joints"]);
                let into = &j["skins"][s]["inverseBindMatrices"];
                // Also without joints it would be read, and a file can have many skins.
                let matrices = if into.is_null() { 0 } else { whole(&j["accessors"][whole(into)]["count"]) };
                if joints.len().max(matrices) >= MOST_BONES {
                    return Err(more());
                }
                let into = if into.is_null() { Vec::new() } else { file.numbers::<16>(into)? };
                skins.push((s, bones.len(), joints.len()));
                let matrix = |i: usize| into.get(i).map_or(Mat4::IDENTITY, Mat4::from_cols_array);
                bones.extend(joints.into_iter().enumerate().map(|(i, n)| (n, matrix(i))));
            }
            hold = skins.iter().find(|k| k.0 == s).map_or(hold, |k| Hold::Skin(k.1, k.2));
        }
        if bones.len() > MOST_BONES {
            return Err(more());
        }
        let (seen_from, mirrored) = match hold {
            Hold::Nothing => (place, Mat3::from_mat4(place).determinant() < 0.0),
            Hold::Bone(_) => (from_bone, Mat3::from_mat4(place).determinant() < 0.0),
            // Its bones alone say where it is.
            Hold::Skin(..) => (Mat4::IDENTITY, false),
        };
        for p in parts.into_iter().flatten() {
            file.primitive((p, whole(&node["mesh"])), seen_from, mirrored, &hold, &mut out)?;
        }
        // How it looks when nothing moves it.
        let own = Some(&node["weights"]).filter(|w| !w.is_null()).unwrap_or(&j["meshes"][whole(&node["mesh"])]["weights"]);
        let own = own
            .as_array()
            .filter(|w| parts.is_some() && !out.faces.names.is_empty() && out.takes(w.len().saturating_add(1) * 200));
        if let Some(own) = own {
            for (name, much) in file.faces(whole(&node["mesh"])).iter().zip(own) {
                if let Some(i) = out.faces.names.iter().position(|n| n == name) {
                    out.faces.rest[i] = much.as_f64().unwrap_or(0.0) as f32;
                }
            }
        }
    }
    if out.faces.lost.is_some() {
        out.mesh.vertices.iter_mut().for_each(|v| v.color[3] %= FACE);
        out.faces = Faces { lost: out.faces.lost, ..Faces::default() };
    }
    let textures = out.pictures.into_iter().map(|p| p.1).collect();
    let place = |id: usize| all.iter().position(|n| n.id == id).unwrap_or(0);
    let at: Vec<usize> = bones.iter().map(|b| place(b.0)).collect();
    let bones = bends.then(|| {
        let name = |id: usize| file.json["nodes"][id]["name"].as_str().unwrap_or_default().to_string();
        let (rig, which) = Rig::new(&all, &at, name);
        let known = at.iter().map(|n| (all[*n].id, which[*n])).collect();
        let bones = at.iter().zip(&bones).map(|(n, b)| (which[*n], b.1)).collect();
        Rc::new(Bones { file, rig: rig.into(), known, bones, holds: out.holds.into(), faces: out.faces })
    });
    Ok(Model { mesh: out.mesh, textures, bones })
}

/// The lowest and highest corner.
fn bounds(m: &Mesh) -> (Vec3, Vec3) {
    let all = || m.vertices.iter().map(|v| Vec3::from(v.at));
    (all().fold(Vec3::MAX, Vec3::min), all().fold(Vec3::MIN, Vec3::max))
}

/// Makes a model as large as fits into the shape, standing on its bottom. The shape stays what others touch.
/// Also says which shape would fit better, when a side of this one is far from what is seen.
pub fn fit(mut m: Mesh, shape: &Mesh) -> Result<(Mesh, Option<String>), String> {
    let ((low, high), (from, to)) = (bounds(&m), bounds(shape));
    let (size, room) = (high - low, (to - from).max(Vec3::splat(0.001)));
    let scale = (room / size.max(Vec3::splat(1e-9))).min_element();
    if !(size.is_finite() && scale > 0.0 && scale.is_finite() && size.max_element() > 1e-6) {
        return Err("it has no size".into());
    }
    let (middle, floor) = ((low + high) / 2.0, (from + to) / 2.0);
    let (was, now) = (Vec3::new(middle.x, low.y, middle.z), Vec3::new(floor.x, from.y, floor.z));
    m.vertices.iter_mut().for_each(|v| v.at = ((Vec3::from(v.at) - was) * scale + now).to_array());
    let filled = size * scale;
    let loose = (filled / room).min_element() < 0.7;
    let better = (filled.max(Vec3::splat(0.01)) * 100.0).round() / 100.0;
    let better = format!("\"box {} {} {}\" fits it", better.x, better.y, better.z);
    Ok((m, loose.then(|| format!("note: the model is much smaller than its shape, which is what others touch; {better}"))))
}
