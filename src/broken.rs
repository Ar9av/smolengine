//! Things that break into their own pieces. A piece is what lies inside some planes, so the same planes cut what others touch and
//! what is drawn, and no two pieces can overlap.

use crate::mesh::{self, Mesh, Vertex};
use crate::sim::{self, DT, Rng, Shapes, Thing, World};
use crate::world::{Body, Game, Kind};
use rapier3d::math::{Pose, Vector};
use rapier3d::prelude::*;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Pieces of one thing, and of all things in a world. When there are more, the oldest that lie around go.
pub const MOST_CUT: usize = 100;
pub const MOST_PIECES: usize = 300;
/// What is drawn of a thing that breaks. Cutting more than this would be felt.
pub const MOST_TRIANGLES: usize = 20_000;
/// Pieces are this much smaller than their room, so that none is stuck in another one.
const SMALLER: f32 = 0.985;
/// A brick of the pattern "bricks", see `block` in shader.wgsl.
const BRICK: [f32; 2] = [0.5, 0.25];
/// For so many ticks a piece shrinks before it is gone.
pub const FADES: u32 = 30;

/// How a kind breaks.
#[derive(Clone, Debug)]
pub struct Breaks {
    /// The speed of a blow that is enough, from something much heavier. Without an end: only rules and blasts break it.
    pub blow: f32,
    pub pieces: usize,
    /// How long pieces stay. 0: for ever.
    pub ticks: u32,
    /// What is not hit stays where it is, as long as something holds it: the ground, or with `true` all its edges.
    pub holds: Option<bool>,
    /// The kind of its pieces.
    pub piece: usize,
}

/// A piece, as all copies of a world share it.
#[derive(Debug)]
pub struct Piece {
    /// The kind that it is a part of.
    pub of: usize,
    /// It is where `n * p <= d` for each of them, seen from the middle of the whole thing.
    planes: Vec<[f32; 4]>,
    /// Its own middle, seen from there.
    pub middle: Vector,
    /// One number for its form.
    pub key: u64,
    pub(crate) shape: SharedShape,
    /// How much of the whole it is.
    share: f32,
    /// Which one it is, which ones it touches, and whether it stands on what holds the whole.
    n: usize,
    near: Vec<usize>,
    rests: bool,
}

/// What a thing knows that is a piece.
#[derive(Clone, Debug)]
pub struct Part {
    pub piece: Arc<Piece>,
    /// The id of the thing that it was a part of.
    of: u32,
    /// It still stands where it was.
    pub(crate) held: bool,
}

type Triangles = Vec<[Vertex; 3]>;

fn triangles(m: &Mesh) -> Triangles {
    m.indices.as_chunks::<3>().0.iter().map(|t| t.map(|i| m.vertices[i as usize].plain())).collect()
}

/// Cuts off all that is beyond a plane, and closes what is open then.
fn clip(all: &mut Triangles, [x, y, z, far]: [f32; 4]) {
    let n = Vector::new(x, y, z);
    let beyond = |v: &Vertex| {
        let out = n.dot(v.at.into()) - far;
        if out.abs() < 1e-5 { 0.0 } else { out }
    };
    if all.iter().flatten().all(|v| beyond(v) <= 0.0) {
        return;
    }
    let (mut kept, mut edges) = (Vec::with_capacity(all.len()), Vec::<[Vertex; 2]>::new());
    let mut lying: Vec<[[f32; 3]; 2]> = Vec::new();
    for t in all.iter() {
        let out = [0, 1, 2].map(|i| beyond(&t[i]));
        if out.iter().all(|o| *o >= 0.0) {
            continue;
        }
        let (mut corners, mut open) = (Vec::with_capacity(4), Vec::with_capacity(2));
        for i in 0..3 {
            let (a, b, da, db) = (&t[i], &t[(i + 1) % 3], out[i], out[(i + 1) % 3]);
            if da <= 0.0 {
                corners.push(*a);
            }
            if da == 0.0 {
                open.push(*a);
            }
            if da * db < 0.0 {
                // Always from the inside, so that two triangles at an edge get the same corner.
                let new = if da < 0.0 { a.between(b, da / (da - db)) } else { b.between(a, db / (db - da)) };
                corners.push(new);
                open.push(new);
            }
        }
        kept.extend((2..corners.len()).map(|i| [corners[0], corners[i - 1], corners[i]]));
        if let [a, b] = open[..] {
            // Of the two, the one where the edge leaves the triangle comes second in the lid.
            let leaves = corners.iter().position(|c| c.at == a.at).map(|i| corners[(i + 1) % corners.len()].at == b.at);
            edges.push(if leaves == Some(true) { [b, a] } else { [a, b] });
            if out.iter().filter(|o| **o == 0.0).count() == 2 {
                lying.push(edges[edges.len() - 1].map(|v| v.at));
            }
        }
    }
    // Two triangles that both end at the plane from the same side leave nothing open.
    edges.retain(|e| !lying.contains(&[e[1].at, e[0].at]));
    // Each ring of edges gets a lid of its own, around its middle. ponytail: hollow things look filled there.
    let mut groups: Vec<usize> = (0..edges.len()).collect();
    fn first(groups: &mut [usize], mut i: usize) -> usize {
        while groups[i] != i {
            groups[i] = groups[groups[i]];
            i = groups[i];
        }
        i
    }
    // By the place of each end.
    let mut known = BTreeMap::<u64, usize>::new();
    for (i, v) in edges.iter().enumerate().flat_map(|(i, e)| e.iter().map(move |v| (i, v))) {
        let other = *known.entry(sim::hash(&v.at.map(f32::to_le_bytes).concat())).or_insert(i);
        let (a, b) = (first(&mut groups, i), first(&mut groups, other));
        groups[a.max(b)] = a.min(b);
    }
    (0..groups.len()).for_each(|i| groups[i] = first(&mut groups, i));
    for ring in (0..groups.len()).filter(|i| groups[*i] == *i) {
        let lid: Vec<usize> = (ring..groups.len()).filter(|i| groups[*i] == ring).collect();
        let length = |e: &[Vertex; 2]| Vector::from(e[0].at).distance(e[1].at.into());
        let whole: f32 = lid.iter().map(|i| length(&edges[*i])).sum();
        if whole < 1e-5 {
            continue;
        }
        let mut middle = Vertex { at: [0.0; 3], color: [0.0; 4], uv: [0.0; 2], ..edges[lid[0]][0] };
        for e in lid.iter().map(|i| &edges[*i]) {
            let (half, part) = (e[0].between(&e[1], 0.5), length(e) / whole);
            (0..3).for_each(|n| middle.at[n] += half.at[n] * part);
            (0..4).for_each(|n| middle.color[n] += half.color[n] * part);
            (0..2).for_each(|n| middle.uv[n] += half.uv[n] * part);
        }
        middle.color[3] = edges[lid[0]][0].color[3];
        let facing = |v: Vertex| Vertex { normal: n.into(), ..v };
        kept.extend(lid.iter().map(|i| [middle, edges[*i][0], edges[*i][1]].map(facing)));
    }
    *all = kept;
}

/// The second numbers, in the order of the first.
fn sorted(all: impl Iterator<Item = (u32, u32)>) -> impl Iterator<Item = usize> {
    let mut all: Vec<u64> = all.map(|(a, b)| u64::from(a) << 32 | u64::from(b)).collect();
    all.sort_unstable();
    all.into_iter().map(|n| n as u32 as usize)
}

/// The planes around each piece. `at` is where the blow came, and there they are smaller.
fn cells(k: &Kind, solid: &SharedShape, many: usize, at: Vector, rng: &mut Rng) -> Vec<Vec<[f32; 4]>> {
    let area = solid.compute_local_aabb();
    let (low, size) = (area.mins, area.extents().max(Vector::splat(1e-3)));
    if k.is_bricks() {
        // Along the longer side and up. What has too many bricks breaks into blocks of them.
        let (wide, deep) = if size.x >= size.z { (0, 2) } else { (2, 0) };
        let layers = (size[deep] / 0.7).ceil().max(1.0);
        for blocks in 1..=100 {
            let [w, h] = BRICK.map(|b| b * blocks as f32);
            // A hair beside the middle, where corners of the thing could be.
            let rows = ((low.y / h + 2e-3).floor() as i32)..=(((low.y + size.y) / h - 2e-3).floor() as i32);
            let mut all = Vec::new();
            for row in rows {
                // Each row of bricks is half a brick further.
                let half = if blocks % 2 == 0 { (row & 1) as f32 * w * 0.5 } else { 0.0 };
                let shift = (row * blocks) as f32 * BRICK[0] * 0.5 + half;
                let [from, to] = [low[wide], low[wide] + size[wide]].map(|x| (x + shift) / w);
                for n in (from + 2e-3).floor() as i32..=(to - 2e-3).floor() as i32 {
                    for layer in 0..layers as i32 {
                        let mut planes = Vec::new();
                        let mut between = |axis: usize, a: f32, b: f32| {
                            let mut way = [0.0; 4];
                            (way[axis], way[3]) = (1.0, b);
                            planes.push(way);
                            (way[axis], way[3]) = (-1.0, -a);
                            planes.push(way);
                        };
                        between(wide, n as f32 * w - shift, (n + 1) as f32 * w - shift);
                        between(1, row as f32 * h, (row + 1) as f32 * h);
                        let thick = size[deep] / layers;
                        between(deep, low[deep] + layer as f32 * thick, low[deep] + (layer + 1) as f32 * thick);
                        all.push(planes);
                    }
                }
            }
            if all.len() <= many {
                return all;
            }
        }
    }
    // Through what is thinner than a piece, all cuts go straight, or glass would break into layers.
    let mut order = [0, 1, 2];
    crate::sort::sort_by(&mut order, |a, b| size[*a].total_cmp(&size[*b]));
    let [thin, next, long] = order;
    let mut flat = [false; 3];
    flat[thin] = size[thin] < (size[next] * size[long] / many as f32).sqrt();
    flat[next] = flat[thin] && size[next] < size[long] / many as f32 * 1.5;
    let at = at.clamp(low, low + size);
    let mut sites: Vec<Vector> = Vec::new();
    for _ in 0..many {
        let mut best = (-1.0, None);
        for _ in 0..40 {
            let p = Vector::from([0, 1, 2].map(|a| low[a] + size[a] * if flat[a] { 0.5 } else { rng.unit() }));
            if !solid.contains_local_point(p) {
                continue;
            }
            let apart = sites.iter().map(|s| s.distance(p)).fold(size.length(), f32::min);
            let good = apart / (size.length() * 0.12 + p.distance(at));
            if good > best.0 {
                best = (good, Some(p));
            }
        }
        sites.extend(best.1);
    }
    let around = |s: &Vector| {
        // The closest cut off the most, which leaves less for the others to do.
        let far = sites.iter().enumerate().map(|(i, o)| (o.distance_squared(*s), i)).filter(|o| o.0 > 1e-10);
        let plane = |i: usize| {
            let n = (sites[i] - *s).normalize_or_zero();
            [n.x, n.y, n.z, n.dot((sites[i] + *s) / 2.0)]
        };
        sorted(far.map(|(far, i)| (far.to_bits(), i as u32))).map(plane).collect()
    };
    sites.iter().map(around).collect()
}

/// Cuts a kind into pieces.
fn cut(game: &Game, of: usize, many: usize, at: Vector, seed: u64) -> Vec<Piece> {
    let k = &game.kinds[of];
    let (Some(solid), Some(breaks)) = (sim::solid(k), &k.breaks) else { return Vec::new() };
    // What others touch, as triangles.
    let whole = |(pose, text): (Pose, &str)| {
        let corners = mesh::rough(text, 12, false).ok()?.vertices;
        let mut m = Mesh::default();
        m.add(&mesh::hull_of(corners.iter().map(|v| v.at))?, &pose, None);
        Some(triangles(&m))
    };
    let alone = k.shape.iter().filter(|_| k.solid.is_empty()).map(|s| (Pose::IDENTITY, s.as_str()));
    let parts: Vec<Triangles> = k.solid.iter().map(|(p, s)| (*p, s.as_str())).chain(alone).filter_map(whole).collect();
    let area = solid.compute_local_aabb();
    let mut out = Vec::new();
    for planes in cells(k, &solid, many, at, &mut Rng(seed)) {
        let mut corners: Vec<Vector> = Vec::new();
        for mut part in parts.iter().cloned() {
            planes.iter().for_each(|p| clip(&mut part, *p));
            corners.extend(part.iter().flatten().map(|v| Vector::from(v.at)));
        }
        if corners.is_empty() {
            continue;
        }
        let (low, high) = corners.iter().fold((corners[0], corners[0]), |(l, h), c| (l.min(*c), h.max(*c)));
        let middle = (low + high) / 2.0;
        // Splinters that nobody would see only trouble the physics engine.
        if (high - low).min_element() < 2e-3 || (high - low).length() < 0.02 {
            continue;
        }
        let own: Vec<Vector> = corners.iter().map(|c| (*c - middle) * SMALLER).collect();
        let Some(shape) = SharedShape::convex_hull(&own) else { continue };
        let share = shape.mass_properties(1.0).mass();
        if !share.is_finite() || share < 1e-7 {
            continue;
        }
        let bytes: Vec<u8> =
            planes.iter().flatten().flat_map(|n| n.to_bits().to_le_bytes()).chain((of as u32).to_le_bytes()).collect();
        let edges = |axis: usize| low[axis] < area.mins[axis] + 1e-3 || high[axis] > area.maxs[axis] - 1e-3;
        let size = area.extents();
        let thin = (0..3).min_by(|a, b| size[*a].total_cmp(&size[*b])).unwrap_or(0);
        let rests = low.y < area.mins.y + 1e-3 || breaks.holds == Some(true) && (0..3).any(|a| a != thin && edges(a));
        let (n, key) = (out.len(), sim::hash(&bytes));
        out.push((Piece { of, planes, middle, key, shape, share, n, near: Vec::new(), rests }, corners));
    }
    let whole: f32 = out.iter().map(|p| p.0.share).sum();
    if breaks.holds.is_some() {
        let near: Vec<Vec<usize>> =
            (0..out.len()).map(|i| (0..out.len()).filter(|j| lean(&out[i], &out[*j])).collect()).collect();
        out.iter_mut().zip(near).for_each(|(p, near)| p.0.near = near);
    }
    out.into_iter().map(|(p, _)| Piece { share: p.share / whole, ..p }).collect()
}

/// Whether two pieces share a part of a side.
fn lean((a, of_a): &(Piece, Vec<Vector>), (b, of_b): &(Piece, Vec<Vector>)) -> bool {
    a.n != b.n
        && a.planes.iter().any(|[x, y, z, d]| {
            let on = |all: &[Vector]| {
                let mut on = all.iter().filter(|c| (c.dot(Vector::new(*x, *y, *z)) - d).abs() < 1e-3);
                let first = *on.next()?;
                Some(on.fold((first, first), |(l, h), c| (l.min(*c), h.max(*c))))
            };
            on(of_a).zip(on(of_b)).is_some_and(|(a, b)| {
                let both = a.1.min(b.1) - a.0.max(b.0);
                both.min_element() > -2e-3 && both.to_array().iter().filter(|n| **n > 1e-2).count() > 1
            })
        })
}

impl Piece {
    /// Its triangles, out of those of `whole`, which is all that is drawn of its kind.
    pub fn drawn(&self, whole: &Mesh) -> Vec<[Vertex; 3]> {
        let mut all = triangles(whole);
        self.planes.iter().for_each(|p| clip(&mut all, *p));
        all
    }
}

impl Thing {
    /// What others touch of it, if that is the same all the time.
    pub(crate) fn solid<'a>(&'a self, shapes: &'a Shapes) -> Option<&'a SharedShape> {
        let low = || self.mood.as_ref()?.low.as_ref().map(|l| &l.0);
        self.part.as_ref().map(|p| &p.piece.shape).or_else(low).or(shapes[self.kind].as_ref())
    }

    pub(crate) fn held(&self) -> bool {
        self.part.as_ref().is_some_and(|p| p.held)
    }
}

impl World {
    /// The pieces in the world.
    fn pieces<'a>(&'a self, game: &'a Game) -> impl Iterator<Item = usize> + 'a {
        game.kinds.iter().filter_map(|k| k.breaks.as_ref()).flat_map(|b| self.alive(b.piece))
    }

    /// Breaks a thing into its own pieces, which go on as it went: how fast, and how it turned. `at` is where the blow came.
    /// Those of a thing that holds are all still in their place.
    pub(crate) fn burst_apart(
        &mut self,
        game: &Game,
        shapes: &Shapes,
        i: usize,
        at: Vector,
        [vel, spin]: [Vector; 2],
    ) -> Result<Vec<usize>, String> {
        let t = self.things[i].clone();
        let Some(b) = &game.kinds[t.kind].breaks else {
            return Err(format!("{0} has no \"breaks\" in game.json: shatter(me) needs it", game.kinds[t.kind].name));
        };
        let held = b.holds.is_some() && game.kinds[t.kind].body == Body::Fixed;
        let standing = self.pieces(game).filter(|n| self.things[*n].held()).count();
        let many = b.pieces.min(MOST_PIECES.saturating_sub(standing));
        let (pose, seed) = (t.pose(), u64::from(t.id) << 32 | u64::from(self.tick));
        let all = if many > 1 { cut(game, t.kind, many, pose.inverse_transform_point(at), seed) } else { Vec::new() };
        self.remove(i);
        let lying = self.pieces(game).map(|n| &self.things[n]).filter(|t| !t.held());
        let lying: Vec<usize> = sorted(lying.map(|t| (t.made, t.id))).collect();
        for id in lying.iter().take((standing + lying.len() + all.len()).saturating_sub(MOST_PIECES)) {
            self.find(*id as u32).map(|n| self.remove(n));
        }
        let mut out = Vec::new();
        for piece in all {
            let (away, share) = (pose.rotation * piece.middle, piece.share);
            let part = Part { piece: Arc::new(piece), of: t.id, held };
            let n = self.make(game, shapes, b.piece, (pose.translation + away).into(), t.turn, Vec::new(), Some(part))?;
            let new = &mut self.things[n];
            (new.rot, new.paint) = (Some(pose.rotation.to_array()), t.paint);
            new.vel = (vel + spin.cross(away)).into();
            let pose = new.pose();
            if let Some(body) = new.body.and_then(|b| self.physics.0.bodies.get_mut(b)) {
                body.set_position(pose, true);
                body.set_angvel(spin, true);
                if let (Some(mass), Some(c)) = (game.kinds[t.kind].mass, body.colliders().first().copied()) {
                    self.physics.0.colliders[c].set_mass(mass * share);
                }
                if held {
                    body.set_body_type(RigidBodyType::Fixed, false);
                    new.vel = [0.0; 3];
                }
            }
            out.push(n);
        }
        Ok(out)
    }

    /// Breaks all of a thing, whatever holds it. The pieces fly away from a place.
    pub fn come_apart(&mut self, game: &Game, shapes: &Shapes, i: usize, from: Vector, speed: f32) -> Result<Vec<usize>, String> {
        let t = &self.things[i];
        let spin = t.body.and_then(|b| self.physics.0.bodies.get(b)).map_or(Vector::ZERO, |b| b.angvel());
        let all = if t.part.is_some() { vec![i] } else { self.burst_apart(game, shapes, i, from, [t.vel.into(), spin])? };
        self.let_fall(game, &all);
        self.scatter(&all, from, speed);
        Ok(all)
    }

    /// Lets go of a piece that still stood in its place.
    fn loosen(&mut self, i: usize) {
        let now = self.tick - self.stood;
        let t = &mut self.things[i];
        if let Some(part) = t.part.as_mut().filter(|p| p.held) {
            (part.held, t.made) = (false, now);
            if let Some(body) = t.body.and_then(|b| self.physics.0.bodies.get_mut(b)) {
                body.set_body_type(RigidBodyType::Dynamic, true);
            }
        }
    }

    /// Lets go of some pieces, and of all that only they held. `all` are those and others of the same things.
    fn let_fall(&mut self, game: &Game, loose: &[usize]) {
        loose.iter().for_each(|i| self.loosen(*i));
        let mut wholes: Vec<usize> = loose.iter().filter_map(|i| Some(self.things[*i].part.as_ref()?.of as usize)).collect();
        wholes.sort();
        wholes.dedup();
        for whole in wholes {
            let part = |i: usize| self.things[i].part.as_ref().filter(|p| p.of as usize == whole && p.held);
            // Those that still stand, each at its own number. What can be reached from the ground is taken out, and the rest falls.
            let mut stand = [None; MOST_CUT];
            self.pieces(game).filter_map(|i| Some((part(i)?.piece.n, i))).for_each(|(n, i)| stand[n] = Some(i));
            let mut next: Vec<usize> =
                stand.iter().flatten().copied().filter(|i| part(*i).is_some_and(|p| p.piece.rests)).collect();
            next.iter().filter_map(|i| part(*i)).for_each(|p| stand[p.piece.n] = None);
            while let Some(i) = next.pop() {
                next.extend(part(i).iter().flat_map(|p| &p.piece.near).filter_map(|n| stand[*n].take()));
            }
            stand.into_iter().flatten().for_each(|i| self.loosen(i));
        }
    }

    /// How heavy a thing is for a blow. What does not move is as heavy as can be, but a part of it that can break off is not.
    pub(crate) fn heavy(&self, game: &Game, i: usize) -> f32 {
        let (t, k) = (&self.things[i], &game.kinds[self.things[i].kind]);
        let body = || self.physics.0.bodies.get(t.body?);
        let own = || body().and_then(|b| self.physics.0.colliders.get(*b.colliders().first()?)).map_or(f32::MAX, |c| c.mass());
        match (&k.breaks, k.body) {
            _ if t.held() => own(),
            (Some(b), Body::Fixed | Body::Moving) => own() / b.pieces as f32,
            (_, Body::Dynamic) => body().map_or(f32::MAX, |b| b.mass()),
            (_, Body::Character) => sim::CHARACTER_MASS,
            _ => f32::MAX,
        }
    }

    /// The blow that `other` gave to something that can break, if it was hard enough: how fast that makes it, and how much of
    /// what it was takes to break it.
    pub(crate) fn blow(&self, game: &Game, me: usize, other: usize, closing: f32) -> Option<(f32, f32)> {
        let of = self.things[me].part.as_ref().map_or(self.things[me].kind, |p| p.piece.of);
        let breaks = game.kinds[of].breaks.as_ref().filter(|_| self.things[me].part.is_none() || self.things[me].held())?;
        let (own, its) = (self.heavy(game, me), self.heavy(game, other));
        let speed = if its == f32::MAX { closing } else { closing * its / (own + its) };
        (speed >= breaks.blow).then_some((speed, breaks.blow / speed))
    }

    /// Breaks what was hit. Who did it goes on, slower by what that took: the physics engine let it bounce off a whole thing.
    pub(crate) fn smash(
        &mut self,
        game: &Game,
        shapes: &Shapes,
        [me, other]: [usize; 2],
        (speed, took): (f32, f32),
        before: impl Fn(usize) -> Option<[Vector; 2]>,
    ) -> Result<(), String> {
        let still = [Vector::ZERO; 2];
        let (from, area) = match self.outside(shapes, other) {
            Some((pose, shape)) => (pose.translation, Some(shape.compute_aabb(&pose))),
            None => (self.things[other].at.into(), None),
        };
        // Where the other one is closest to it.
        let met = self.outside(shapes, me).map_or(from, |(pose, shape)| shape.project_point(&pose, from, true).point);
        let own = before(me).unwrap_or(still);
        let pieces = if self.things[me].held() { vec![me] } else { self.burst_apart(game, shapes, me, met, own)? };
        if let Some([vel, spin]) = before(other).filter(|_| game.kinds[self.things[other].kind].body == Body::Dynamic) {
            let t = &mut self.things[other];
            t.vel = Vector::from(t.vel).lerp(vel, 1.0 - took).into();
            if let Some(b) = t.body.and_then(|b| self.physics.0.bodies.get_mut(b)) {
                b.set_angvel(b.angvel().lerp(spin, 1.0 - took), true);
            }
        }
        // Those that are in its way come off, and at least the closest one.
        let reach = area.map(|a| {
            let way = before(other).map_or(Vector::ZERO, |b| b[0]) * DT * 2.0;
            a.merged(&a.translated(way)).loosened(0.05)
        });
        let hit = |w: &Self, i: usize| {
            let (pose, t) = (w.things[i].pose(), &w.things[i]);
            reach.zip(t.solid(shapes)).is_some_and(|(r, s)| r.intersects(&s.compute_aabb(&pose)))
        };
        let far = |w: &Self, i: usize| Vector::from(w.things[i].at).distance(met);
        let mut loose: Vec<usize> = pieces.iter().copied().filter(|i| hit(self, *i)).collect();
        loose.extend(pieces.iter().copied().min_by(|a, b| far(self, *a).total_cmp(&far(self, *b))));
        self.let_fall(game, &loose);
        self.scatter(&pieces, met, speed * 0.15);
        Ok(())
    }

    /// Sends loose pieces away from a place, the closest the fastest.
    pub(crate) fn scatter(&mut self, pieces: &[usize], from: Vector, speed: f32) {
        for i in pieces {
            let t = &mut self.things[*i];
            if t.held() {
                continue;
            }
            let way = Vector::from(t.at) - from;
            t.vel = (Vector::from(t.vel) + way.normalize_or_zero() * speed / (1.0 + way.length())).into();
        }
    }

    /// What a blast does to things that can break: `strength` says how fast it makes something at a place. Gives their loose pieces.
    pub(crate) fn blown_up(
        &mut self,
        game: &Game,
        shapes: &Shapes,
        all: &[usize],
        from: Vector,
        strength: impl Fn(Vector) -> f32,
    ) -> Result<Vec<usize>, String> {
        let mut pieces = Vec::new();
        for i in all.iter().copied() {
            let t = &self.things[i];
            let Some(b) = game.kinds[t.part.as_ref().map_or(t.kind, |p| p.piece.of)].breaks.as_ref().filter(|_| t.alive) else {
                continue;
            };
            // A blast that only rules can follow has to be a strong one.
            let enough = if b.blow.is_finite() { b.blow } else { 10.0 };
            let close = |w: &Self, i: usize| {
                let met = w.outside(shapes, i).map(|(pose, shape)| shape.project_point(&pose, from, true).point);
                strength(met.unwrap_or(w.things[i].at.into())) >= enough
            };
            if t.part.is_some() {
                pieces.extend(Some(i).filter(|_| t.held() && close(self, i)));
            } else if close(self, i) {
                let moves =
                    [Vector::from(t.vel), t.body.and_then(|b| self.physics.0.bodies.get(b)).map_or(Vector::ZERO, |b| b.angvel())];
                let new = self.burst_apart(game, shapes, i, from, moves)?;
                pieces.extend(new.into_iter().filter(|i| !self.things[*i].held() || close(self, *i)));
            }
        }
        self.let_fall(game, &pieces);
        Ok(pieces)
    }

    /// Removes the pieces whose time is over.
    pub(crate) fn tidy(&mut self, game: &Game) {
        let now = self.tick - self.stood;
        for b in game.kinds.iter().filter_map(|k| k.breaks.as_ref()).filter(|b| b.ticks > 0) {
            let over = |t: &Thing| !t.held() && now >= t.made + b.ticks;
            let gone: Vec<usize> = self.alive(b.piece).filter(|i| over(&self.things[*i])).collect();
            gone.into_iter().for_each(|i| {
                self.remove(i);
            });
        }
    }
}
