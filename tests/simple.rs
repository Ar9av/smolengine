//! Simpler versions of models, and what a game does that would draw too much.
use smolengine::mesh::{Mesh, Vertex};
use smolengine::run::{Play, check_game, play};
use smolengine::simple::{Level, levels};
use smolengine::world::Game;
use std::rc::Rc;
use std::time::Instant;

/// A ball of squares, with a seam where its picture begins again, and two bones and two materials that meet at its middle.
fn ball(wide: u32, high: u32) -> (Mesh, Vec<[u8; 8]>) {
    let (mut mesh, mut holds) = (Mesh::default(), Vec::new());
    let mut ring = |v: f32, upper: bool, mesh: &mut Mesh| {
        for i in 0..=wide {
            let (u, v) = ((i % wide) as f32 / wide as f32 * std::f32::consts::TAU, v * std::f32::consts::PI);
            // At its ends all are at one place.
            let out = if v.sin() < 1e-6 { 0.0 } else { v.sin() };
            let at = [out * u.cos(), v.cos(), out * u.sin()];
            let skin = [0.0, f32::from(u8::from(upper)), 0.5, 0.0];
            mesh.vertices.push(Vertex { skin, uv: [i as f32 / wide as f32, v], ..Vertex::new(at, at, [1.0; 3]) });
            holds.push([u8::from(upper), 0, 0, 0, 255, 0, 0, 0]);
        }
    };
    // The ring in the middle is there twice.
    for j in (0..=high / 2).chain(high / 2..=high) {
        ring(j as f32 / high as f32, mesh.vertices.len() as u32 <= high / 2 * (wide + 1), &mut mesh);
    }
    for j in (0..=high).filter(|j| *j != high / 2) {
        for a in (0..wide).map(|i| j * (wide + 1) + i) {
            mesh.indices.extend([a, a + 1, a + wide + 1, a + 1, a + wide + 2, a + wide + 1]);
        }
    }
    (mesh, holds)
}

fn sides(mesh: &Mesh, level: &Level) -> Vec<[[f32; 3]; 3]> {
    level.indices.as_chunks::<3>().0.iter().map(|t| t.map(|i| mesh.vertices[i as usize].at)).collect()
}

#[test]
fn simpler_versions_keep_the_shape_the_seams_and_the_bones() {
    let (mesh, holds) = ball(128, 64);
    let all = levels(&mesh, &holds);
    assert!(all.len() > 5, "{}", all.len());
    let mut last = (mesh.indices.len(), 0.0);
    for l in &all {
        assert!(l.indices.len() * 10 <= last.0 * 8 && l.error >= last.1, "{} {} after {last:?}", l.indices.len(), l.error);
        last = (l.indices.len(), l.error);
        for t in l.indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| &mesh.vertices[i as usize]);
            assert!(a.skin == b.skin && b.skin == c.skin, "materials stay apart");
            let wide = [a, b, c].map(|v| v.uv[0]);
            let wide = wide.iter().fold(0.0, |m: f32, u| m.max(*u)) - wide.iter().fold(1.0, |m: f32, u| m.min(*u));
            assert!(l.error > 0.1 || wide < 0.6, "the picture does not run backwards over the seam: {wide}");
        }
        // No hole: each edge has another triangle on its other side, at the same places.
        let mut edges = std::collections::BTreeMap::new();
        for t in sides(&mesh, l) {
            for k in 0..3 {
                let [a, b] = [t[k], t[(k + 1) % 3]].map(|p| p.map(|n| (n + 0.0).to_bits()));
                *edges.entry(if a < b { (a, b) } else { (b, a) }).or_insert(0) += if a < b { 1 } else { -1 };
            }
        }
        // The middle of a triangle is not further inside than it says.
        let middle = |t: &[[f32; 3]; 3]| (0..3).map(|k| ((t[0][k] + t[1][k] + t[2][k]) / 3.0).powi(2)).sum::<f32>().sqrt();
        let deep = 1.0 - sides(&mesh, l).iter().map(middle).fold(1.0, f32::min);
        assert!(l.error > 0.15 || edges.values().all(|n| *n == 0), "{} triangles have a hole", l.indices.len() / 3);
        assert!(deep < l.error * 3f32.sqrt() * 4.0 + 0.002, "{deep} inside, and it says {}", l.error);
    }
}

/// A million triangles around one corner, all corners at one place, and numbers that are none.
#[test]
fn odd_models_do_not_take_for_ever() {
    let start = Instant::now();
    let at = |x: f32, z: f32| Vertex::new([x, 0.0, z], [0.0, 1.0, 0.0], [1.0; 3]);
    let many = 300_000;
    let around = |i: u32| (i as f32 / many as f32 * std::f32::consts::TAU).sin_cos();
    let vertices = std::iter::once(at(0.0, 0.0)).chain((0..many).map(|i| at(around(i).0, around(i).1))).collect();
    let fan = Mesh { vertices, indices: (0..many).flat_map(|i| [0, 1 + i, 1 + (i + 1) % many]).collect() };
    levels(&fan, &[]);
    let point = Mesh { vertices: vec![at(1.0, 1.0); 3000], indices: (0..3000).collect() };
    assert!(levels(&point, &[]).is_empty());
    let odd = [0.0, 1e30, -1e30, f32::MIN_POSITIVE, 1e-20, 3.0];
    let vertices = (0..3000).map(|i| at(odd[i * 7 % 6], odd[i * 11 % 5])).collect();
    levels(&Mesh { vertices, indices: (0..3000).collect() }, &[]);
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}

fn fine(change: &[(&str, &str)]) -> Result<Rc<Game>, Vec<String>> {
    let mut json = std::fs::read_to_string("tests/fine/game.json").unwrap();
    for (from, to) in change {
        assert!(json.contains(from), "{from}");
        json = json.replace(from, to);
    }
    let load = |p: &str| std::fs::read(format!("tests/fine/{p}")).map_err(|e| e.to_string());
    Game::open(&json, &std::fs::read_to_string("tests/fine/game.rhai").unwrap(), &load).map(Rc::new)
}

#[test]
fn a_game_over_its_budget_for_triangles_draws_less_and_says_so() {
    let walk = || Play { ticks: Some(61), ..Play::default() };
    // 90 boulders have 3.6 million triangles, but few of them are near.
    let free = play(&fine(&[("250000", "90000000")]).unwrap(), &walk()).unwrap();
    assert!((250_000..1_500_000).contains(&free.triangles) && free.notes.is_empty(), "{free:?}");
    let game = fine(&[]).unwrap();
    let less = play(&game, &walk()).unwrap();
    assert!(less.triangles <= 250_000 && less.failures.is_empty() && less.hash == free.hash, "{less:?}");
    assert!(
        less.notes.iter().any(|n| n.contains("to stay within 250000") && n.contains(&free.triangles.to_string())),
        "{less:?}"
    );
    assert!(check_game(&game, &[]).unwrap().contains("simpler than they should"));
    // What cannot be made to fit is a mistake for `check`, but a game that is played goes on.
    let game = fine(&[("250000", "900")]).unwrap();
    let most = play(&game, &walk()).unwrap();
    assert!(most.failures.is_empty() && most.notes.iter().any(|n| n.contains("over the limit of 900")), "{most:?}");
    assert!(check_game(&game, &[]).unwrap_err()[0].contains("over the limit of 900 (budget.triangles in game.json)"));
}
