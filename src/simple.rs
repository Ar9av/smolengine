//! Simpler versions of a model for when it is further away, each made from the one before by pulling a corner onto one beside it.
//! What that costs is the distance to the planes of all triangles that were there, as Garland and Heckbert add them up, and how
//! much normals, colors and places in the picture differ from what they were, as Hoppe does. All versions share the corners of the
//! model, so the bones and the faces of these still fit.

use crate::mesh::{FACE, Mesh, Vertex};
use rapier3d::glamx::Vec3;
use std::{cell::RefCell, collections::VecDeque, rc::Rc};

/// Triangles between corners of the model, and how far they are from it at most places, as a part of half the way through it.
#[derive(Clone, Debug)]
pub struct Level {
    pub indices: Vec<u32>,
    pub error: f32,
}

/// Models with fewer triangles than this have none, and no level has fewer than `LEAST`.
const FEW: usize = 400;
const LEAST: usize = 40;
/// A level is only worth it if it has at most so much of the one before, and none is further off than this.
const LESS: f32 = 0.8;
const WRONG: f32 = 0.3;
/// How far away a place counts as when its normal or its color is another one, as a part of half the way through.
const BENT: f32 = 0.03;
const TINTED: f32 = 0.05;
/// How much an edge where the model ends counts next to its triangles, and one where its picture does.
const ENDS: f32 = 10.0;
const SEAM: f32 = 1.0;
/// So many triangles around a place are looked at. A file can have a fan of a million, and looking at all from each is for ever.
const AROUND: usize = 200;
/// How many models `known` keeps.
const MOST_KNOWN: usize = 64;

/// Normal, picture, color.
const LOOKS: usize = 8;

/// Distances squared to some planes, all added up: a symmetric matrix, a vector, a number, and how much area that was.
#[derive(Clone, Copy, Default)]
struct Planes([f32; 11]);

impl Planes {
    fn add(&mut self, n: Vec3, d: f32, much: f32) {
        let new = [n.x * n.x, n.y * n.y, n.z * n.z, n.x * n.y, n.x * n.z, n.y * n.z, n.x * d, n.y * d, n.z * d, d * d];
        self.0.iter_mut().zip(new).for_each(|(a, b)| *a += b * much);
    }

    fn at(&self, p: Vec3) -> f32 {
        let [a, b, c, d, e, f, x, y, z, w, _] = self.0;
        let twice = d * p.x * p.y + e * p.x * p.z + f * p.y * p.z + x * p.x + y * p.y + z * p.z;
        a * p.x * p.x + b * p.y * p.y + c * p.z * p.z + 2.0 * twice + w
    }

    fn join(&mut self, other: &Self) {
        self.0.iter_mut().zip(other.0).for_each(|(a, b)| *a += b);
    }
}

/// The same for looks, which change evenly over each triangle.
#[derive(Clone, Copy, Default)]
struct Looks {
    all: Planes,
    /// For each look how it changes along x, y and z, and what it is in the middle.
    each: [[f32; 4]; LOOKS],
}

impl Looks {
    fn at(&self, p: Vec3, looks: &[f32; LOOKS]) -> f32 {
        let each = self.each.iter().zip(looks);
        let rest: f32 = each.map(|([x, y, z, d], s)| *s * (self.all.0[10] * s - 2.0 * (x * p.x + y * p.y + z * p.z + d))).sum();
        self.all.at(p) + rest
    }
}

fn apart(a: &[u8; 8], b: &[u8; 8]) -> f32 {
    // How much is held by bones that hold less of the other.
    let share = |of: &[u8; 8], bone: u8| (0..4).filter(|n| of[*n] == bone).map(|n| i32::from(of[n + 4])).sum::<i32>();
    let less = |n: usize| if a[..n].contains(&a[n]) { 0 } else { (share(a, a[n]) - share(b, a[n])).max(0) };
    (0..4).map(less).sum::<i32>() as f32 / 255.0
}

struct Work<'a> {
    mesh: &'a Mesh,
    holds: &'a [[u8; 8]],
    /// Where each place is, from -1 to 1, and the place of each corner.
    at: Vec<Vec3>,
    of: Vec<u32>,
    looks: Vec<[f32; LOOKS]>,
    planes: Vec<Planes>,
    sums: Vec<Looks>,
    /// Places where the model ends.
    open: Vec<bool>,
    /// The furthest way that something has come to each place.
    gone: Vec<f32>,
    /// The area of all triangles, and of those that had no others left beside them when they went, as leaves and screws do.
    area: f32,
    lost: f32,
    left: Vec<[u32; 3]>,
    /// Where the triangles around each place begin in the list behind it.
    from: Vec<u32>,
    around: Vec<u32>,
}

/// Numbers by what they are made of, in the order in which they came.
struct Known(Vec<u32>);

impl Known {
    fn new(many: usize) -> Self {
        Self(vec![u32::MAX; (many * 2).next_power_of_two()])
    }

    /// The first one that is the same, or this one.
    fn first(&mut self, key: &[u32], new: u32, same: impl Fn(u32) -> bool) -> u32 {
        let h = key.iter().fold(0_u32, |h, k| (h ^ k).wrapping_mul(0x9e37_79b1).rotate_left(13));
        let last = self.0.len() - 1;
        let mut i = h as usize & last;
        while self.0[i] != u32::MAX {
            if same(self.0[i]) {
                return self.0[i];
            }
            i = (i + 1) & last;
        }
        self.0[i] = new;
        new
    }
}

fn code(v: &Vertex) -> [u32; 16] {
    let [a, b, c] = [v.at, v.normal, [v.uv[0], v.uv[1], v.color[0]]].map(|n| n.map(|n| (n + 0.0).to_bits()));
    let [d, e] = [[v.color[1], v.color[2], v.color[3], 0.0], v.skin].map(|n| n.map(|n| (n + 0.0).to_bits()));
    let mut all = [0; 16];
    [&a[..], &b, &c, &d, &e[1..]].into_iter().flatten().zip(&mut all).for_each(|(n, to)| *to = *n);
    all
}

impl<'a> Work<'a> {
    fn new(mesh: &'a Mesh, holds: &'a [[u8; 8]]) -> Option<Self> {
        let all = &mesh.vertices;
        let ends = |f: fn(Vec3, Vec3) -> Vec3| all.iter().map(|v| Vec3::from(v.at)).reduce(f).unwrap_or_default();
        let (low, high) = (ends(Vec3::min), ends(Vec3::max));
        let (middle, scale) = ((low + high) / 2.0, 2.0 / (high - low).length());
        if !scale.is_finite() {
            return None;
        }
        // Corners that are the same in all become one, and then those at the same place know each other.
        let (mut known, mut places) = (Known::new(all.len()), Known::new(all.len()));
        let (mut same, mut of, mut at) = (Vec::with_capacity(all.len()), Vec::with_capacity(all.len()), Vec::new());
        let mut firsts = Vec::new();
        for (i, v) in all.iter().enumerate() {
            let (key, hold) = (code(v), |i: usize| holds.get(i));
            same.push(known.first(&key, i as u32, |o| code(&all[o as usize]) == key && hold(o as usize) == hold(i)));
            let place = places.first(&key[..3], at.len() as u32, |o| {
                let first: &Vertex = &all[firsts[o as usize]];
                first.at == v.at
            });
            if place as usize == at.len() {
                firsts.push(i);
                at.push((Vec3::from(v.at) - middle) * scale);
            }
            of.push(place);
        }
        let whole = |t: &[u32; 3]| {
            let [a, b, c] = t.map(|i| of[i as usize]);
            a != b && b != c && c != a
        };
        let left: Vec<[u32; 3]> =
            mesh.indices.as_chunks::<3>().0.iter().map(|t| t.map(|i| same[i as usize])).filter(whole).collect();
        // How large the picture is on the model.
        let (mut area, mut picture) = (0.0, 1e-12);
        for t in &left {
            let ([a, b, c], [u, v, w]) = (t.map(|i| at[of[i as usize] as usize]), t.map(|i| all[i as usize].uv));
            area += (b - a).cross(c - a).length();
            picture += ((v[0] - u[0]) * (w[1] - u[1]) - (v[1] - u[1]) * (w[0] - u[0])).abs();
        }
        let wide = (area / picture).sqrt().min(1e3);
        let looks = |v: &Vertex| {
            let ([x, y, z], [r, g, b, _]) = (v.normal.map(|n| n * BENT), v.color.map(|n| n * TINTED));
            [x, y, z, v.uv[0] * wide, v.uv[1] * wide, r, g, b]
        };
        let many = at.len();
        let mut w = Self {
            mesh,
            holds,
            looks: all.iter().map(looks).collect(),
            planes: vec![Planes::default(); many],
            sums: vec![Looks::default(); all.len()],
            open: vec![false; many],
            gone: vec![0.0; many],
            area: area / 2.0,
            lost: 0.0,
            at,
            of,
            left,
            from: Vec::new(),
            around: Vec::new(),
        };
        w.meet();
        w.measure();
        Some(w)
    }

    fn place(&self, corner: u32) -> usize {
        self.of[corner as usize] as usize
    }

    /// Finds the triangles around each place.
    fn meet(&mut self) {
        self.from.clear();
        self.from.resize(self.at.len() + 1, 0);
        for c in self.left.iter().flatten() {
            self.from[self.of[*c as usize] as usize] += 1;
        }
        let mut sum = 0;
        for n in &mut self.from {
            sum += *n;
            *n = sum;
        }
        self.around.clear();
        self.around.resize(sum as usize, 0);
        for (i, t) in self.left.iter().enumerate().rev() {
            for c in t {
                let n = &mut self.from[self.of[*c as usize] as usize];
                *n -= 1;
                self.around[*n as usize] = i as u32;
            }
        }
    }

    fn near(&self, place: usize) -> impl Iterator<Item = &[u32; 3]> {
        let all = &self.around[self.from[place] as usize..self.from[place + 1] as usize];
        all.iter().take(AROUND).map(|i| &self.left[*i as usize])
    }

    /// Adds up what each triangle and each open edge says.
    fn measure(&mut self) {
        for i in 0..self.left.len() {
            let t = self.left[i];
            let [a, b, c] = t.map(|c| self.at[self.place(c)]);
            let (u, v) = (b - a, c - a);
            let n = u.cross(v);
            let (twice, flat) = (n.length(), n.normalize_or_zero());
            let area = twice / 2.0;
            let mut look = Looks::default();
            // How looks change along the triangle.
            let (x, y) = (v.cross(n) / (twice * twice).max(1e-20), n.cross(u) / (twice * twice).max(1e-20));
            for (k, to) in look.each.iter_mut().enumerate() {
                let [p, q, r] = t.map(|c| self.looks[c as usize][k]);
                let way = x * (q - p) + y * (r - p);
                let way = if way.is_finite() { way } else { Vec3::ZERO };
                let middle = p - way.dot(a);
                look.all.add(way, middle, area);
                *to = [way.x * area, way.y * area, way.z * area, middle * area];
            }
            look.all.0[10] = area;
            for (k, c) in t.into_iter().enumerate() {
                let place = self.place(c);
                self.planes[place].add(flat, -flat.dot(a), area);
                self.planes[place].0[10] += area;
                let sum = &mut self.sums[c as usize];
                sum.all.join(&look.all);
                sum.each.iter_mut().flatten().zip(look.each.iter().flatten()).for_each(|(a, b)| *a += b);
                // The edge to the next corner, and the triangle on its other side.
                let next = t[(k + 1) % 3];
                let (from, to) = (place, self.place(next));
                let other = self.near(to).find_map(|o| {
                    let n = (0..3).find(|n| self.place(o[*n]) == to && self.place(o[(*n + 1) % 3]) == from)?;
                    Some([o[(n + 1) % 3], o[n]])
                });
                let much = match other {
                    None => {
                        (self.open[from], self.open[to]) = (true, true);
                        ENDS
                    }
                    // Only normals may jump for nothing: the planes on both sides keep a sharp edge where it is.
                    Some(o) if [c, next].iter().zip(o).all(|(a, b)| self.like(*a, b)) => continue,
                    Some(_) => SEAM,
                };
                let (p, way) = (self.at[from], self.at[to] - self.at[from]);
                let side = way.cross(flat).normalize_or_zero();
                for place in [from, to] {
                    self.planes[place].add(side, -side.dot(p), way.length_squared() * much);
                }
            }
        }
    }

    /// Whether only their normals differ.
    fn like(&self, a: u32, b: u32) -> bool {
        let close = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3);
        a == b || self.same(a, b) && close(&self.looks[a as usize][3..], &self.looks[b as usize][3..])
    }

    /// Whether they are made of the same material.
    fn same(&self, a: u32, b: u32) -> bool {
        let [a, b] = [a, b].map(|i| &self.mesh.vertices[i as usize]);
        a.skin == b.skin && a.color[3] % FACE == b.color[3] % FACE
    }

    /// Which corner at the place of `to` each corner at the place of `from` becomes, and what that costs. `None`: it would
    /// turn a triangle over, or there is no corner of the same material.
    fn pull(&self, from: usize, to: usize, now: &[u32], pairs: &mut Vec<[u32; 2]>) -> Option<f32> {
        pairs.clear();
        if self.from[from + 1] - self.from[from] >= AROUND as u32 {
            return None;
        }
        let corner = |t: &[u32; 3], place: usize| t.iter().copied().find(|c| self.place(now[*c as usize]) == place);
        // Those that share a triangle go together, so a seam stays one.
        for t in self.near(from) {
            if let Some((a, b)) = corner(t, from).zip(corner(t, to))
                && !pairs.iter().any(|p| p[0] == a)
            {
                pairs.push([a, now[b as usize]]);
            }
        }
        let goal = self.at[to];
        for t in self.near(from) {
            let Some(a) = corner(t, from).filter(|_| corner(t, to).is_none()) else { continue };
            let [x, y, z] = t.map(|c| self.at[self.place(now[c as usize])]);
            let [u, v, w] = t.map(|c| if c == a { goal } else { self.at[self.place(now[c as usize])] });
            let (was, new) = ((y - x).cross(z - x), (v - u).cross(w - u));
            if was.dot(new) < 0.25 * was.length() * new.length() || new == Vec3::ZERO && was != Vec3::ZERO {
                return None;
            }
            if pairs.iter().any(|p| p[0] == a) {
                continue;
            }
            let cost = |b: &u32| self.sums[a as usize].at(goal, &self.looks[*b as usize]);
            let others = self.near(to).filter_map(|t| corner(t, to)).map(|c| now[c as usize]).filter(|b| self.same(a, *b));
            let best = others.min_by(|a, b| cost(a).total_cmp(&cost(b)).then(a.cmp(b)))?;
            pairs.push([a, best]);
        }
        let mut sum = self.planes[from].at(goal).max(0.0);
        let mut held: f32 = 0.0;
        for [a, b] in pairs.iter().copied() {
            sum += self.sums[a as usize].at(goal, &self.looks[b as usize]).max(0.0);
            if let Some((x, y)) = self.holds.get(a as usize).zip(self.holds.get(b as usize)) {
                held = held.max(apart(x, y));
            }
            // Where a face moves it, it must stay where it is for longer.
            let moved = |c: u32| self.mesh.vertices[c as usize].color[3] >= FACE;
            held = held.max(if moved(a) || moved(b) { 0.5 } else { 0.0 });
        }
        // Where bones bend it, corners that follow other bones go other ways.
        let bends = held * 0.5;
        Some(sum / self.planes[from].0[10].max(1e-20) + bends * bends * self.at[from].distance_squared(goal))
    }

    /// How far off it is now: never more than the longest way that something came. Without half of its leaves a tree is bare.
    fn error(&self, worst: f32) -> f32 {
        worst.max(self.lost / self.area)
    }

    /// Pulls corners together until so many triangles are left, or none can be any more. Returns the largest error.
    fn fewer(&mut self, goal: usize, mut worst: f32) -> f32 {
        let (mut now, mut pairs): (Vec<u32>, _) = ((0..self.of.len() as u32).collect(), Vec::new());
        // The second time in a row without much success nothing is too expensive.
        let mut free = false;
        while self.left.len() > goal {
            let mut all: Vec<(f32, u32, u32)> = Vec::with_capacity(self.left.len() * 3);
            for t in &self.left {
                for k in 0..3 {
                    let [a, b] = [t[k], t[(k + 1) % 3]];
                    let [p, q] = [a, b].map(|c| self.place(c));
                    // Inside each edge is here twice.
                    if p > q && !(self.open[p] && self.open[q]) {
                        continue;
                    }
                    let cost = |a: u32, b: u32, p: usize, q: usize| {
                        let sum = self.planes[p].at(self.at[q]) + self.sums[a as usize].at(self.at[q], &self.looks[b as usize]);
                        sum.max(0.0) / self.planes[p].0[10].max(1e-20)
                    };
                    let (there, back) = (cost(a, b, p, q), cost(b, a, q, p));
                    all.push(if there <= back { (there, p as u32, q as u32) } else { (back, q as u32, p as u32) });
                }
            }
            let order = shelved(&all);
            let wanted = self.left.len() - goal;
            let limit = order.get(wanted / 2).filter(|_| !free).map_or(WRONG * WRONG, |i| all[*i as usize].0 * 1.5 + 1e-12);
            let limit = limit.min(WRONG * WRONG);
            let (mut done, mut gone) = (vec![false; self.at.len()], 0);
            for (cost, p, q) in order.iter().map(|i| all[*i as usize]) {
                if gone >= wanted || cost > limit {
                    break;
                }
                let (from, to) = (p as usize, q as usize);
                if done[from] || done[to] {
                    continue;
                }
                let Some(cost) = self.pull(from, to, &now, &mut pairs).filter(|c| *c <= limit) else { continue };
                let way = self.gone[from] + self.at[from].distance(self.at[to]);
                self.gone[to] = self.gone[to].max(way);
                worst = worst.max(cost.sqrt().min(way));
                let (mut flat, mut others, mut all) = (0, 0, 0.0);
                for t in self.near(from) {
                    let t = t.map(|c| self.place(now[c as usize]));
                    let [a, b, c] = t.map(|p| self.at[p]);
                    let whole = t[0] != t[1] && t[1] != t[2] && t[2] != t[0];
                    (flat, others) =
                        (flat + usize::from(whole && t.contains(&to)), others + usize::from(whole && !t.contains(&to)));
                    all += (b - a).cross(c - a).length() / 2.0;
                }
                if others == 0 {
                    self.lost += all;
                }
                gone += flat;
                (done[from], done[to]) = (true, true);
                let planes = self.planes[from];
                self.planes[to].join(&planes);
                for [a, b] in pairs.iter().copied() {
                    now[a as usize] = b;
                    let sum = self.sums[a as usize];
                    let to = &mut self.sums[b as usize];
                    to.all.join(&sum.all);
                    to.each.iter_mut().flatten().zip(sum.each.iter().flatten()).for_each(|(a, b)| *a += b);
                }
            }
            let before = self.left.len();
            let mut left = std::mem::take(&mut self.left);
            left.iter_mut().for_each(|t| *t = t.map(|c| now[c as usize]));
            left.retain(|t| {
                let [a, b, c] = t.map(|c| self.of[c as usize]);
                a != b && b != c && c != a
            });
            self.left = left;
            self.meet();
            let few = (before - self.left.len()) * 50 < before;
            if few && free {
                break;
            }
            free = few;
        }
        worst
    }
}

/// The order of these by their cost, as far as eighths of a power of two.
fn shelved(all: &[(f32, u32, u32)]) -> Vec<u32> {
    let shelf = |cost: f32| (cost.to_bits() >> 20) as usize;
    let mut ends = vec![0_u32; 2049];
    all.iter().for_each(|a| ends[shelf(a.0) + 1] += 1);
    (1..ends.len()).for_each(|i| ends[i] += ends[i - 1]);
    let mut out = vec![0; all.len()];
    for (i, a) in all.iter().enumerate() {
        let to = &mut ends[shelf(a.0)];
        out[*to as usize] = i as u32;
        *to += 1;
    }
    out
}

/// The simpler versions of a model, each with about half the triangles of the one before. `holds`: the bones of each corner, or nothing.
pub fn levels(mesh: &Mesh, holds: &[[u8; 8]]) -> Vec<Level> {
    let (mut out, whole) = (Vec::new(), mesh.indices.len() / 3);
    let Some(mut work) = Some(()).filter(|()| whole >= FEW).and_then(|()| Work::new(mesh, holds)) else { return out };
    let (mut last, mut worst) = (whole, 0.0);
    while last > LEAST {
        worst = work.fewer((last / 2).max(LEAST), worst);
        if work.left.is_empty() || work.left.len() as f32 > last as f32 * LESS {
            break;
        }
        last = work.left.len();
        out.push(Level { indices: work.left.as_flattened().to_vec(), error: work.error(worst) });
    }
    out
}

/// The same, but what was worked out a while ago is still known: a game is read again after each change.
pub fn known(mesh: &Mesh, holds: &[[u8; 8]]) -> Rc<Vec<Level>> {
    thread_local!(static KNOWN: RefCell<VecDeque<(u64, Rc<Vec<Level>>)>> = const { RefCell::new(VecDeque::new()) });
    if mesh.indices.len() < FEW * 3 {
        return Rc::default();
    }
    let corners = mesh.vertices.iter().flat_map(code).chain(mesh.indices.iter().copied());
    let more = holds.iter().flat_map(|h| h.as_chunks::<4>().0).map(|h| u32::from_le_bytes(*h));
    let key = corners.chain(more).fold(0_u64, |h, n| (h.rotate_left(5) ^ u64::from(n)).wrapping_mul(0x517c_c1b7_2722_0a95));
    KNOWN.with_borrow_mut(|all| {
        if let Some(one) = all.iter().find(|a| a.0 == key) {
            return one.1.clone();
        }
        let new = Rc::new(levels(mesh, holds));
        all.truncate(MOST_KNOWN - 1);
        all.push_front((key, new.clone()));
        new
    })
}
