//! Packed models: what others packed reads as it was, and what an export packs looks and moves as before.

use serde_json::{Value as Json, json};
use smolengine::figure::{Bones, Path};
use smolengine::model;
use smolengine::squeeze::{NAME, expand, lighter};
use std::rc::Rc;

fn parts(glb: &[u8]) -> (Json, Vec<u8>) {
    let end = 20 + u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    (serde_json::from_slice(&glb[20..end]).unwrap(), glb[end + 8..].to_vec())
}

fn glb(j: &Json, data: &[u8]) -> Vec<u8> {
    let mut text = j.to_string();
    text.push_str(&" ".repeat(text.len().next_multiple_of(4) - text.len()));
    let long = |n: usize| (n as u32).to_le_bytes();
    let all = 28 + text.len() + data.len();
    [b"glTF", &long(2)[..], &long(all), &long(text.len()), b"JSON", text.as_bytes(), &long(data.len()), b"BIN\0", data].concat()
}

/// `lists.glb` holds lists that the program of those who made the format packed (meshoptimizer 1.1.1), each after what it unpacks to.
#[test]
fn reads_what_others_packed() {
    let (mut j, mut data) = parts(include_bytes!("packed/lists.glb"));
    let modes: Vec<Json> = j["bufferViews"].as_array().unwrap().iter().map(|v| v["extensions"][NAME].clone()).collect();
    expand(&mut j, &mut data).unwrap();
    let list = |i: usize| {
        let v = &j["bufferViews"][i];
        let from = v["byteOffset"].as_u64().unwrap() as usize;
        &data[from..from + v["byteLength"].as_u64().unwrap() as usize]
    };
    assert_eq!(modes.len(), 24);
    for i in (0..modes.len()).step_by(2) {
        let (want, got, how) = (list(i), list(i + 1), &modes[i + 1]);
        assert!(!want.is_empty() && want.len() == got.len(), "{how}");
        // The last bit of a direction may differ.
        let wide = how["byteStride"] == 8;
        let off = |(a, b): (&[u8], &[u8])| match how["filter"].as_str() {
            Some("OCTAHEDRAL" | "QUATERNION") if wide => {
                (i16::from_le_bytes([a[0], a[1]]) as i32 - i16::from_le_bytes([b[0], b[1]]) as i32).abs() > 1
            }
            Some("OCTAHEDRAL") => a.iter().zip(b).any(|(a, b)| (*a as i8 as i32 - *b as i8 as i32).abs() > 1),
            _ => a != b,
        };
        assert!(!want.chunks(2).zip(got.chunks(2)).any(off), "{how}");
    }
}

/// Broken lists, and short ones that say that they are very long.
#[test]
fn refuses_broken_lists() {
    let good = include_bytes!("packed/lists.glb");
    let (j, data) = parts(good);
    for (i, view) in j["bufferViews"].as_array().unwrap().iter().enumerate().skip(1).step_by(2) {
        let how = &view["extensions"][NAME];
        let (from, long) = (how["byteOffset"].as_u64().unwrap() as usize, how["byteLength"].as_u64().unwrap() as usize);
        let mut one = j.clone();
        one["bufferViews"] = json!([view]);
        for n in (0..long).step_by(1 + long / 300) {
            let mut odd = data.clone();
            odd[from + n] ^= 0x5b;
            let _ = expand(&mut one.clone(), &mut odd);
            one["bufferViews"][0]["extensions"][NAME]["byteLength"] = n.into();
            assert!(expand(&mut one.clone(), &mut data.clone()).is_err(), "list {i} cut at {n}");
        }
    }
    // Ten thousand times the same small list would take two gigabytes.
    let mut many = j.clone();
    let zeros =
        json!({ "buffer": 0, "byteOffset": 0, "byteLength": 1000, "byteStride": 256, "count": 800, "mode": "ATTRIBUTES" });
    many["bufferViews"] = vec![json!({ "extensions": { NAME: zeros } }); 10_000].into();
    // All of it is zeros: two bits for each sixteen.
    let heads = 256 * (800usize.div_ceil(32));
    let bytes = [&[0xa0][..], &vec![0; heads + 256]].concat();
    for view in many["bufferViews"].as_array_mut().unwrap() {
        view["extensions"][NAME]["byteLength"] = bytes.len().into();
    }
    let mut one = many.clone();
    one["bufferViews"].as_array_mut().unwrap().truncate(1);
    expand(&mut one, &mut bytes.clone()).unwrap();
    assert!(expand(&mut many, &mut bytes.clone()).unwrap_err().contains("too detailed"));
    // Another way to pack is named.
    let other = json!({ "asset": {}, "buffers": [{}], "extensionsRequired": ["KHR_draco_mesh_compression"] });
    let said = model::read(&glb(&other, &[])).err().unwrap();
    assert!(said.contains("KHR_draco_mesh_compression") && said.contains(NAME), "{said}");
}

/// The corners of every triangle, in an order that does not depend on how they are written.
fn triangles(m: &model::Model) -> Vec<[[f32; 8]; 3]> {
    let corner = |i: &u32| {
        let v = &m.mesh.vertices[*i as usize];
        [v.at[0], v.at[1], v.at[2], v.normal[0], v.normal[1], v.normal[2], v.uv[0], v.uv[1]]
    };
    m.mesh.indices.chunks(3).map(|t| [corner(&t[0]), corner(&t[1]), corner(&t[2])]).collect()
}

/// How far corners that hang on the joints are off at most while something moves: two for each, in object space, because small
/// turns of a hip add up to large ways of a hand. Measured like Nicholas Frechette does for his animation library.
fn furthest(a: &Rc<Bones>, b: &Rc<Bones>, name: &str, arm: f32) -> f32 {
    let places = |bones: &Rc<Bones>| {
        let which = bones.names().iter().position(|n| n == name).unwrap();
        let clip = bones.clip(which, Path::Stays, &mut 10_000_000, None).unwrap();
        let tips = |m: rapier3d::glamx::Mat4| [[arm, 0.0, 0.0], [0.0, arm, 0.0]].map(|p| m.transform_point3(p.into()));
        clip.places(&bones.rig).into_iter().flat_map(tips).collect::<Vec<_>>()
    };
    let (a, b) = (places(a), places(b));
    assert_eq!(a.len(), b.len());
    a.iter().zip(&b).map(|(a, b)| a.distance(*b)).fold(0.0, f32::max)
}

#[test]
fn a_packed_figure_looks_and_moves_as_before() {
    let whole = std::fs::read("games/stroll/assets/figure.glb").unwrap();
    let small = lighter(&whole, &["Walk", "Roll", "Wave"].into()).unwrap();
    let size = |b: &[u8]| miniz_oxide::deflate::compress_to_vec(b, 9).len();
    assert!(size(&small) * 2 < size(&whole), "{} of {}", size(&small), size(&whole));
    let (a, b) = (model::read(&whole).unwrap(), model::read(&small).unwrap());
    // Each triangle is still there, with its corners, directions and side.
    let (from, to) = (triangles(&a), triangles(&b));
    assert_eq!(from.len(), to.len());
    let near = |a: &[f32; 8], b: &[f32; 8]| {
        a.iter().zip(b).enumerate().all(|(i, (a, b))| (a - b).abs() < if i < 3 { 2e-4 } else { 6e-3 })
    };
    let same = |t: &[[f32; 8]; 3], u: &[[f32; 8]; 3]| (0..3).any(|n| (0..3).all(|i| near(&t[i], &u[(i + n) % 3])));
    let mut left = to.clone();
    for t in &from {
        let at = left.iter().position(|u| same(t, u)).unwrap_or_else(|| panic!("{t:?} is gone"));
        left.swap_remove(at);
    }
    let (a, b) = (a.bones.unwrap(), b.bones.unwrap());
    assert_eq!(a.names(), b.names());
    for name in ["Walk", "Roll", "Wave"] {
        // It is about 1.8 high.
        let off = furthest(&a, &b, name, 0.1);
        assert!(off < 0.003, "{name}: {off}");
    }
    // Once more changes nothing that counts, and does not break it.
    let again = lighter(&small, &["Walk", "Roll", "Wave"].into()).unwrap_or(small);
    assert_eq!(model::read(&again).unwrap().mesh.indices.len(), from.len() * 3);
    // Broken files may be refused, but nothing may break.
    for n in (0..whole.len()).step_by(whole.len() / 200) {
        let (mut odd, mut packed) = (whole.clone(), again.clone());
        odd[n] ^= 0x15;
        let _ = lighter(&odd, &["Walk"].into());
        let at = n % packed.len();
        packed[at] ^= 0x15;
        let _ = model::read(&packed);
    }
}

/// A model that does not move gets smaller too, with the pictures in it.
#[test]
fn packs_models_that_do_not_move() {
    let (mut points, mut order) = (Vec::new(), Vec::<u8>::new());
    for i in 0..40 * 40u32 {
        let (x, z) = ((i % 40) as f32, (i / 40) as f32);
        points.extend([x, (x * 0.3).sin() * (z * 0.2).cos() * 3.0, z].iter().flat_map(|v| v.to_le_bytes()));
        if x < 39.0 && z < 39.0 {
            order.extend([i, i + 40, i + 1, i + 1, i + 40, i + 41].iter().flat_map(|v| v.to_le_bytes()));
        }
    }
    let count = order.len() / 4;
    let j = json!({
        "asset": { "version": "2.0" }, "scene": 0, "scenes": [{ "nodes": [0] }], "nodes": [{ "mesh": 0 }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0, "TANGENT": 0 }, "indices": 1 }] }],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 1600, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5125, "count": count, "type": "SCALAR" }
        ],
        "bufferViews": [{ "buffer": 0, "byteLength": points.len() }, { "buffer": 0, "byteOffset": points.len(), "byteLength": order.len() }],
        "buffers": [{ "byteLength": points.len() + order.len() }]
    });
    let whole = glb(&j, &[points, order].concat());
    let small = lighter(&whole, &[].into()).unwrap();
    assert!(small.len() * 4 < whole.len(), "{} of {}", small.len(), whole.len());
    let (a, b) = (model::read(&whole).unwrap(), model::read(&small).unwrap());
    assert!(a.mesh.indices.len() == count && b.mesh.indices.len() == count);
    let sum = |m: &model::Model| triangles(m).iter().flatten().map(|c| f64::from(c[0] * c[2] + c[1])).sum::<f64>();
    assert!((sum(&a) / sum(&b) - 1.0).abs() < 1e-5);
}
