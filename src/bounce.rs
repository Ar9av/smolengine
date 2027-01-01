//! Light that bounces, for the real style. Points all over a level look around once: how much of the sky each of them sees,
//! and how much of the sunlight comes back to it from what never moves, in which color. The light itself is not in there,
//! so rules can change the sky and the sun at no cost.

use crate::picture::Shapes;
use crate::world::{Body, Game, Place, linear};
use rapier3d::glamx::Vec3;
use rapier3d::math::Rotation;
use rapier3d::parry::bounding_volume::Aabb;
use rapier3d::parry::partitioning::{Bvh, BvhBuildStrategy};
use rapier3d::parry::query::Ray;

/// Points in a level, and the ways that each of them looks. The time to start a game grows with both.
const POINTS: usize = 6000;
const WAYS: usize = 64;
/// ponytail: what comes after so many triangles gives no light back and hides none. That only a huge level has.
const TRIANGLES: usize = 200_000;
/// A large floor does not stretch the points over places where nobody plays: no thing counts for more than this to each side.
const WIDE: f32 = 8.0;
/// How far from the start points are in a world with hills.
const AROUND: f32 = 60.0;
/// The ways in which light is kept apart.
const SIDES: [Vec3; 6] = [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z];

/// For each of the six sides: sunlight that came back in three colors, and how much of the sky is open.
type Seen = [[f32; 4]; 6];

pub struct Bounce {
    pub level: usize,
    /// The first point, and how far it is from one to the next.
    pub low: Vec3,
    pub step: f32,
    pub points: [usize; 3],
    /// Six boxes of points on top of each other, one for each side. Roots, because dark values need more steps than bright ones.
    pub texels: Vec<u8>,
}

struct Triangle {
    corner: Vec3,
    sides: [Vec3; 2],
    normal: Vec3,
    color: Vec3,
}

impl Triangle {
    /// How far away a ray hits it.
    fn hit(&self, from: Vec3, way: Vec3) -> Option<f32> {
        let p = way.cross(self.sides[1]);
        let det = self.sides[0].dot(p);
        let to = from - self.corner;
        let u = to.dot(p) / det;
        let q = to.cross(self.sides[0]);
        let (v, far) = (way.dot(q) / det, self.sides[1].dot(q) / det);
        // Also false for a triangle without an area, where all of them are no numbers.
        (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && far > 0.0).then_some(far)
    }
}

/// What never moves, as triangles in the world.
fn still(game: &Game, shapes: &Shapes, level: usize) -> Vec<Triangle> {
    let mut all = Vec::new();
    // What grows on hills is too much, and hardly changes the light.
    for p in game.levels[level].1.iter().filter(|p| !p.scattered) {
        let kind = &game.kinds[p.kind];
        let paint = p.paint.unwrap_or(kind.paint);
        let [.., size, opacity, _] = paint.looks;
        let indices = &shapes.indices[shapes.meshes[p.kind].start as usize..shapes.meshes[p.kind].end as usize];
        let half = shapes.half[p.kind] * size;
        // Water is a wide trigger. Small ones are often taken away.
        let stays = match kind.body {
            Body::Fixed | Body::None => true,
            Body::Trigger => half.x.min(half.z) > 2.0,
            _ => false,
        };
        // A figure never stands still.
        if !stays || kind.figure.is_some() || opacity < 1.0 || all.len() + indices.len() / 3 > TRIANGLES {
            continue;
        }
        let (own, turn) = (Vec3::from(linear(paint.color)), Rotation::from_rotation_y(p.turn.to_radians()));
        if let Some(land) = &kind.land {
            let near = turn.inverse() * (first(game, level) - Vec3::from(p.at));
            all.extend(land.triangles(near.x, near.z, AROUND * 1.5).into_iter().map(|three| {
                let [a, b, c] = three.map(|c| turn * Vec3::from(c) + Vec3::from(p.at));
                let (sides, color) = ([b - a, c - a], own.min(Vec3::splat(0.95)));
                Triangle { corner: a, sides, normal: sides[0].cross(sides[1]).normalize_or_zero(), color }
            }));
            continue;
        }
        all.extend(indices.as_chunks::<3>().0.iter().map(|three| {
            // As in `Shapes::corners`.
            let corners = [0, 1, 2].map(|i| &shapes.corners[three[i] as usize * 16..][..16]);
            let three = |c: &[f32], i: usize| Vec3::new(c[i], c[i + 1], c[i + 2]);
            let [a, b, c] = corners.map(|c| turn * (three(c, 0) * size) + Vec3::from(p.at));
            let follows = corners[0][9] % 2.0 > 0.5;
            let picture = (corners[0][12] as usize).checked_sub(100).and_then(|i| shapes.means.get(i));
            let color = three(corners[0], 6) * if follows { own } else { Vec3::ONE } * *picture.unwrap_or(&Vec3::ONE);
            let normal = turn * corners.iter().map(|c| three(c, 3)).sum::<Vec3>().normalize_or_zero();
            Triangle { corner: a, sides: [b - a, c - a], normal, color: color.min(Vec3::splat(0.95)) }
        }));
    }
    all
}

/// What matters for playing.
fn counts(game: &Game, p: &Place) -> bool {
    game.kinds[p.kind].body != Body::None && game.kinds[p.kind].land.is_none() && !p.scattered
}

/// Where the player starts.
fn first(game: &Game, level: usize) -> Vec3 {
    let mut all = game.levels[level].1.iter().filter(|p| counts(game, p));
    let character = all.clone().find(|p| game.kinds[p.kind].body == Body::Character);
    character.or(all.next()).map_or(Vec3::ZERO, |p| p.at.into())
}

/// Where the points are: around everything that matters for playing, and not around what is only to be seen far away.
fn places(game: &Game, shapes: &Shapes, level: usize) -> (Vec3, f32, [usize; 3]) {
    let (mut low, mut high) = (Vec3::MAX, Vec3::MIN);
    // In a wide world only what is around the start: the rest is open ground.
    let all = || game.levels[level].1.iter().filter(|p| counts(game, p));
    let first = first(game, level);
    let hills = game.levels[level].1.iter().any(|p| game.kinds[p.kind].land.is_some());
    for p in all().filter(|p| !hills || (Vec3::from(p.at) - first).length() < AROUND) {
        let (at, half) = (Vec3::from(p.at), shapes.half[p.kind]);
        // Turned in any way, it fits into this.
        let across = half.x.hypot(half.z);
        let half = Vec3::new(across, half.y, across).min(Vec3::splat(WIDE));
        (low, high) = (low.min(at - half), high.max(at + half));
    }
    if low.x > high.x {
        return (Vec3::ZERO, 1.0, [1; 3]);
    }
    // Above the highest thing there is light to see too.
    (low, high) = (low - 0.5, high + 1.5);
    let wide = high - low;
    let mut step = (wide.x * wide.y * wide.z / POINTS as f32).cbrt().max(0.5);
    loop {
        let points = (wide / step).ceil().to_array().map(|n| n as usize + 1);
        if points.iter().product::<usize>() <= POINTS {
            return (low, step, points);
        }
        step *= 1.05;
    }
}

/// Ways that go evenly to all sides.
fn ways() -> [Vec3; WAYS] {
    std::array::from_fn(|i| {
        let up = 1.0 - (i as f32 + 0.5) * 2.0 / WAYS as f32;
        let (sin, cos) = (i as f32 * 2.399_963).sin_cos();
        let across = (1.0 - up * up).sqrt();
        Vec3::new(cos * across, up, sin * across)
    })
}

impl Bounce {
    pub fn new(game: &Game, shapes: &Shapes, level: usize) -> Self {
        let (low, step, points) = places(game, shapes, level);
        let all = still(game, shapes, level);
        let boxes = all.iter().map(|t| {
            let corners = [t.corner, t.corner + t.sides[0], t.corner + t.sides[1]];
            Aabb::new(corners.iter().copied().reduce(Vec3::min).unwrap(), corners.iter().copied().reduce(Vec3::max).unwrap())
        });
        let tree = Bvh::from_iter(BvhBuildStrategy::Binned, boxes.enumerate());
        let cast = |from: Vec3, way: Vec3| {
            tree.cast_ray(&Ray::new(from, way), f32::MAX, |i, most| all[i as usize].hit(from, way).filter(|t| *t < most))
        };
        let (ways, sun) = (ways(), Vec3::from(game.look.sun).normalize());
        let at = |i: usize| {
            let [x, y, _] = points;
            low + Vec3::new((i % x) as f32, (i / x % y) as f32, (i / x / y) as f32) * step
        };
        // What each way meets, how far away, and whether the sun shines there.
        let count = points.iter().product::<usize>();
        let mut met: Vec<Option<(u32, f32, f32)>> = Vec::with_capacity(count * WAYS);
        let mut buried = vec![false; count];
        for (i, buried) in buried.iter_mut().enumerate() {
            let mut inside = 0;
            for way in ways {
                met.push(cast(at(i), way).map(|(hit, far)| {
                    let n = all[hit as usize].normal;
                    inside += usize::from(n.dot(way) > 0.0);
                    let facing = n.dot(sun).max(0.0);
                    let lit = facing > 0.0 && cast(at(i) + way * far + n * 0.01, sun).is_none();
                    (hit, far, if lit { facing } else { 0.0 })
                }));
            }
            // Who sees things from inside is in one of them. Who has the ground above and nothing below is under the world.
            let [up, down] = [Vec3::Y, Vec3::NEG_Y].map(|way| cast(at(i), way));
            *buried = inside > WAYS / 4 || (down.is_none() && up.is_some_and(|u| u.1 < 2.0 * step));
        }
        let mut seen: Vec<Seen> = vec![[[0.0; 4]; 6]; count];
        // The second time, what came back the first time comes back once more. Buried points give nothing: both sides of a
        // wall would mix in them.
        for _ in 0..3 {
            let before = seen.clone();
            let near = |p: Vec3| {
                let [x, y, z] = ((p - low) / step).round().to_array().map(|n| n.max(0.0) as usize);
                let [a, b, c] = points;
                x.min(a - 1) + a * (y.min(b - 1) + b * z.min(c - 1))
            };
            for (i, seen) in seen.iter_mut().enumerate().filter(|(i, _)| !buried[*i]) {
                let mut sum = [[0.0; 5]; 6];
                for (way, met) in ways.iter().zip(&met[i * WAYS..]) {
                    let light = match met {
                        None => [0.0, 0.0, 0.0, 1.0],
                        Some((hit, far, sun)) => {
                            let t = &all[*hit as usize];
                            let again = side(&before[near(at(i) + *way * *far + t.normal * step)], t.normal);
                            let [r, g, b] = (t.color * (Vec3::new(again[0], again[1], again[2]) + *sun)).to_array();
                            // The light of the sky already counts what open ground gives back.
                            let gives = t.color.element_sum() / 3.0;
                            [r, g, b, (gives + (1.0 - gives) * t.normal.y.max(0.0)) * again[3]]
                        }
                    };
                    for (sum, side) in sum.iter_mut().zip(SIDES) {
                        let weight = side.dot(*way).max(0.0);
                        (0..4).for_each(|n| sum[n] += light[n] * weight);
                        sum[4] += weight;
                    }
                }
                *seen = sum.map(|s| [0, 1, 2, 3].map(|n| s[n] / s[4]));
            }
        }
        fill(&mut seen, buried, points);
        let byte = |n: f32| (n.clamp(0.0, 1.0).sqrt() * 255.0).round() as u8;
        let texels = (0..6).flat_map(|s| seen.iter().flat_map(move |p| p[s].map(byte))).collect();
        Self { level, low, step, points, texels }
    }
}

/// What comes to a surface that faces this way.
fn side(seen: &Seen, n: Vec3) -> [f32; 4] {
    let n = n.to_array();
    let part = |axis: usize| &seen[axis * 2 + usize::from(n[axis] < 0.0)];
    [0, 1, 2, 3].map(|c| (0..3).map(|a| n[a] * n[a] * part(a)[c]).sum())
}

/// Points inside of things see nothing, so they take what those next to them see. Else walls would be dark near them.
fn fill(seen: &mut [Seen], mut buried: Vec<bool>, [x, y, z]: [usize; 3]) {
    for _ in 0..4 {
        let before = buried.clone();
        for i in (0..seen.len()).filter(|i| before[*i]) {
            let (a, b, c) = (i % x, i / x % y, i / x / y);
            let next = [(a > 0, -1), (a + 1 < x, 1), (b > 0, -(x as isize)), (b + 1 < y, x as isize)];
            let next = next.into_iter().chain([(c > 0, -((x * y) as isize)), (c + 1 < z, (x * y) as isize)]);
            let from: Vec<Seen> =
                next.filter(|n| n.0).map(|n| i.wrapping_add_signed(n.1)).filter(|n| !before[*n]).map(|n| seen[n]).collect();
            if !from.is_empty() {
                seen[i] = std::array::from_fn(|s| {
                    std::array::from_fn(|n| from.iter().map(|f| f[s][n]).sum::<f32>() / from.len() as f32)
                });
                buried[i] = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: &str = r##""floor": {"shape": "box 20 1 20", "color": "#808080", "body": "fixed"}, "red": {"shape": "box 1 8 20", "color": "#ff0000", "body": "fixed"},
        "slab": {"shape": "box 9 1 9", "color": "#ffffff", "body": "fixed"}, "side": {"shape": "box 1 9 9", "color": "#ffffff", "body": "fixed"}"##;

    fn bounce(sun: &str, kinds: &str, level: &str) -> Bounce {
        let json = format!(
            r#"{{"smolengine": 1, "name": "T", "look": {{"style": "real", "sun": {sun}}}, "kinds": {{{kinds}}}, "levels": {{"l": [{level}]}}}}"#
        );
        let game = Game::parse(&json, "").map_err(|e| e.join("\n")).unwrap();
        Bounce::new(&game, &Shapes::new(&game), 0)
    }

    /// What the nearest point to a place has for one of the `SIDES`, from 0 to 255.
    fn at(b: &Bounce, place: [f32; 3], side: usize) -> [u8; 4] {
        let [x, y, z] = ((Vec3::from(place) - b.low) / b.step).round().to_array().map(|n| n as usize);
        let i = x + b.points[0] * (y + b.points[1] * (z + b.points[2] * side));
        b.texels[i * 4..][..4].try_into().unwrap()
    }

    #[test]
    fn light_comes_back_in_the_color_of_what_it_met() {
        let (floor, red) = (r#"{"kind": "floor", "at": [0, -0.5, 0]}"#, r#"{"kind": "red", "at": [-5, 4, 0]}"#);
        let open = bounce("[0, 1, 0]", KINDS, floor);
        let up = at(&open, [0.0, 1.0, 0.0], 2);
        assert!(up[3] > 250 && up[0] < 5, "{up:?}");
        let down = at(&open, [0.0, 1.0, 0.0], 3);
        assert!(down[0] > 60 && down[0].abs_diff(down[2]) < 3, "{down:?}");
        // The sun shines on the wall from the right, and the wall is on the left.
        let wall = bounce("[1, 0.5, 0]", KINDS, &format!("{floor}, {red}"));
        let left = at(&wall, [-3.5, 3.0, 0.0], 1);
        assert!(left[0] > left[1] + 60, "{left:?}");
        let right = at(&wall, [-3.5, 3.0, 0.0], 0);
        assert!(right[0] < left[0], "{right:?}");
    }

    #[test]
    fn a_closed_room_is_dark() {
        let room = [[0, -4, 0], [0, 4, 0]].map(|at| format!(r#"{{"kind": "slab", "at": {at:?}}}"#));
        let walls = [([-4, 0, 0], 0), ([4, 0, 0], 0), ([0, 0, -4], 90), ([0, 0, 4], 90)]
            .map(|(at, turn)| format!(r#"{{"kind": "side", "at": {at:?}, "turn": {turn}}}"#));
        let b = bounce("[1, 2, 0.5]", KINDS, &[&room[..], &walls].concat().join(","));
        for side in 0..6 {
            // They are roots: 32 is less than 2 in 100.
            let seen = at(&b, [0.0; 3], side);
            assert!(seen.iter().all(|n| *n < 32), "{seen:?}");
        }
    }

    #[test]
    fn no_level_takes_long_or_breaks_it() {
        let many: Vec<_> =
            (0..4000).map(|i| format!(r#"{{"kind": "ball", "at": [{}, {}, {}]}}"#, i % 60, i / 1000, i / 60)).collect();
        let kinds = r#""ball": {"shape": "sphere .5", "body": "fixed"}, "far": {"shape": "box 1 1 1", "body": "fixed"}, "none": {"body": "none"}"#;
        let far = r#"{"kind": "far", "at": [10000, 0, -10000]}, {"kind": "far", "at": [-10000, 10000, 0]}"#;
        for level in [many.join(",").as_str(), far, r#"{"kind": "none", "at": [0, 0, 0]}"#, ""] {
            let start = std::time::Instant::now();
            let b = bounce("[1, 2, 0.5]", kinds, level);
            println!("{:?} in {:?}", b.points, start.elapsed());
            let count = b.points.iter().product::<usize>();
            assert!(count <= POINTS && b.texels.len() == count * 24 && b.step.is_finite() && b.low.is_finite());
            assert!(start.elapsed().as_secs() < 10);
        }
    }
}
