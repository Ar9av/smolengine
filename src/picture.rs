//! Works out what to draw: numbers for a graphics card, without one. The window and the browser draw the same numbers.
//! It only reads the world, so looking at a game cannot change how it goes.

use crate::aim::{self, Aim};
use crate::bounce::{Bounce, MIRRORS};
use crate::figure::MOST_KINDS;
use crate::land::{Land, Maps};
use crate::mesh;
use crate::puffs;
use crate::sim::{FLASH, Over, SHAKE, SPARKS, SQUASH, Thing, World, hash};
use crate::soft::PARTS;
use crate::sow::{SHRINKS, Sown};
use crate::text::{Flat, HIGH, wrap};
use crate::texture::{Grey, Layers, MOST, Masks};
use crate::things::Square;
use crate::tree;
use crate::world::{Body, Cover, Game, Hud, Kind, MOST_COVERS, Paint, Value, View, fill, linear};
use rapier3d::glamx::camera::rh::{proj::directx, view::look_at_mat4};
use rapier3d::glamx::{Mat4, Quat, Vec3, Vec4};
use rapier3d::math::Rotation;
use rapier3d::parry::bounding_volume::Aabb;
use rapier3d::parry::query::{Ray, RayCast};
use rapier3d::prelude::{Collider, ColliderHandle, QueryFilter};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

pub const SHADOW_SIZE: u32 = 2048;
/// One of the six sides of a lamp, in texels of the shadow map. The same as in shader.wgsl.
pub const LAMP_SIZE: u32 = 512;
/// Lamps that throw shadows at the same time: as many lines as fit beside the map of the sun.
const MOST_SHADY: usize = (SHADOW_SIZE / LAMP_SIZE) as usize;
/// Lights that shine at once: as many as fit into 16 KB with the rest of the globals, which is all that some browsers take.
const MOST_LIGHTS: usize = 200;
/// How many parts the world is cut into each way to know which lights reach each, before they come again. As in shader.wgsl.
const CELL: [usize; 3] = [32, 8, 32];
/// How large the picture is that holds them: first where the list of each part begins, then the lists.
pub const CELLS: (u32, u32) = (256, 128);
/// How wide the picture is that says how faces move corners. As in shader.wgsl and web/player.js.
pub const FACES_WIDE: u32 = 2048;
/// How close the feet of a figure must be to find steps and slopes.
const WALKS: f32 = 30.0;
/// Names on the screen at once. More could not be read, and would need a very large buffer.
const MOST_LABELS: usize = 300;
/// Half the view, from its middle to its top: 22.5 degrees.
const HALF_VIEW: f32 = std::f32::consts::FRAC_PI_8;
/// How far one sees under water.
const MURKY: f32 = 22.0;
const SPARKS_EACH: u32 = 18;
/// In a world with hills, or with more things than this, only what is in view is drawn, and what is far away with fewer corners.
const MANY: usize = 1000;
/// How large a thing is on the screen, as a part of its height, below which it gets each of its simpler looks. Twice as large for
/// what has leaves, as its edges are not smooth.
const SMALL: [f32; 3] = [0.08, 0.03, 0.012];
/// So many cells along its longest side a model has then, which is about as many as it has pixels, and it gets these looks only
/// if it has more triangles than this.
const GRID: [f32; 3] = [48.0, 20.0, 9.0];
const FINE: usize = 1500;
/// Up to here crowns have leaves. Further away their pattern has to do.
const LEAFY: f32 = 95.0;
/// The number of their pattern, there and in `PATTERNS`.
pub const LEAVES: f32 = 13.0;
/// The number of grass among the patterns.
const TURF: f32 = 7.0;
/// The size below which nothing is drawn.
const TINY: f32 = 0.0008;
/// How much further the second shadow map reaches than the first.
const FURTHER: f32 = 8.0;
/// Figures with a line of their own in the picture of all bones. Others of the same kind then move like the first one.
const MOST_FIGURES: usize = 512;
/// How far apart the places are from which the graphics card counts. What `again` in shader.wgsl draws fits into it.
const MIDDLES: f32 = 4096.0;
/// So many kinds of plants color the ground that is too far away to draw them, in each level.
const WOODS: usize = 4;
/// The last of them, which shine less and less.
const LAST_LIGHTS: usize = 40;
/// Beams that are seen in fog, at once. The last of them less and less.
const MOST_BEAMS: usize = 24;
/// What the number for the shadows of a lamp has on top when its light bounces, see `line` in shader.wgsl.
const BOUNCES: f32 = 16.0;
const WHITE: [f32; 4] = [1.0; 4];
/// Behind texts.
const DARK: [f32; 4] = [0.02, 0.02, 0.06, 0.66];

/// What to draw over the game.
#[derive(Clone, Debug, Default)]
pub struct Extra {
    /// A box and a name around everything, also around things that have no look.
    pub labels: bool,
    /// One line at the bottom left.
    pub caption: String,
    /// A mistake, in red over the game.
    pub alarm: String,
    /// Nothing moves until a key goes down.
    pub paused: bool,
    /// The player has no keys, but a finger.
    pub touch: bool,
    /// Ticks since the game was over. The world stands still then, but its last sparks go on.
    pub after: u32,
    /// One more line under the end of the game.
    pub note: String,
    /// Who looks: 0, or 1 for the second player.
    pub player: usize,
    /// Which way, in degrees, when that is already known before the next tick.
    pub look: Option<[f32; 2]>,
    /// The control whose button in a menu has the light.
    pub chosen: Option<usize>,
    /// Somebody changes the level.
    pub edit: Option<Edit>,
    /// A thing with a frame.
    pub marked: Option<usize>,
}

/// What one sees while changing a level.
#[derive(Clone, Debug)]
pub struct Edit {
    pub eye: Vec3,
    pub target: Vec3,
    /// Which things have a frame.
    pub chosen: Vec<usize>,
    /// At the bottom, from top to bottom.
    pub lines: Vec<String>,
}

/// How far the camera is moved by a shake.
fn shaken(w: &World, now: u32) -> Vec3 {
    let Some((from, far)) = w.show.shake.filter(|s| now < s.0 + SHAKE) else { return Vec3::ZERO };
    let (age, left) = ((now - from) as f32, 1.0 - (now - from) as f32 / SHAKE as f32);
    Vec3::new((age * 1.9).sin(), (age * 2.6).cos(), 0.0) * far * left * left
}

/// How large a thing is drawn, across and upward. It swings back to 1.
fn squashed(t: &Thing, now: u32) -> [f32; 2] {
    let Some((from, height)) = t.squash.filter(|s| now < s.0 + SQUASH) else { return [1.0; 2] };
    let age = (now - from) as f32;
    let up = 1.0 + (height - 1.0) * (-age * 0.13).exp() * (age * 0.42).cos();
    // What it loses in height it gains in width.
    [1.0 / up.sqrt(), up]
}

/// Where the parts of a burst are, how they are turned, and how much they still shine.
fn sparks((from, at, _): (u32, [f32; 3], usize), now: u32) -> impl Iterator<Item = (Vec3, Quat, f32)> {
    // They do not start in one lump.
    let age = now.saturating_sub(from) as f32 / 60.0 + 0.07;
    let left = 1.0 - now.saturating_sub(from) as f32 / SPARKS as f32;
    (0..if left > 0.0 { SPARKS_EACH } else { 0 }).map(move |i| {
        let h = hash(&[from.to_le_bytes(), at[0].to_le_bytes(), i.to_le_bytes()].concat());
        let part = |n: u32| (h >> (n * 16) & 0xffff) as f32 / 65535.0;
        let (turn, up) = (part(0) * std::f32::consts::TAU, part(1) * 1.6 - 0.6);
        let way = Vec3::new(turn.cos(), up, turn.sin()).normalize() * (1.5 + 3.5 * part(2)) + Vec3::Y * 1.5;
        (Vec3::from(at) + way * age - Vec3::Y * 4.0 * age * age, Quat::from_scaled_axis(way * (1.0 + 2.0 * age)), left)
    })
}

/// The eye and the point it looks at. A pure function of the world: a replay is filmed the same way.
pub fn camera(game: &Game, w: &World, player: usize, look: Option<[f32; 2]>) -> (Vec3, Vec3) {
    filmed(game, w, player, look, w.tick)
}

/// The same a while later, because a shot goes on after the end of the game.
fn filmed(game: &Game, w: &World, player: usize, look: Option<[f32; 2]>, now: u32) -> (Vec3, Vec3) {
    let usual = || following(game, w, player, look);
    let Some(shot) = w.show.shot(player, now) else { return usual() };
    let end = |e: Option<[[f32; 3]; 2]>| e.map_or_else(usual, |e| (e[0].into(), e[1].into()));
    let part = shot.part(now);
    if part >= 1.0 {
        return end(shot.to);
    }
    // Around what it looks at, so it never comes too close to that, also on the way to the other side.
    let [(a, from), (b, to)] = [shot.from, shot.to].map(end);
    let [(far_a, way_a), (far_b, way_b)] = [a - from, b - to].map(|v| {
        let far = v.length().max(0.01);
        (far, [v.x.atan2(v.z), (v.y / far).clamp(-1.0, 1.0).asin()])
    });
    let round = std::f32::consts::TAU;
    let turn = way_a[0] + ((way_b[0] - way_a[0] + round * 1.5).rem_euclid(round) - round / 2.0) * part;
    let up = way_a[1] + (way_b[1] - way_a[1]) * part;
    let target = from.lerp(to, part);
    let way = Vec3::new(turn.sin() * up.cos(), up.sin(), turn.cos() * up.cos());
    (target + way * (far_a + (far_b - far_a) * part), target)
}

/// Where the game has the camera, without shots.
fn following(game: &Game, w: &World, player: usize, look: Option<[f32; 2]>) -> (Vec3, Vec3) {
    if let Some(t) = w.followed(game, player) {
        let at = Vec3::from(t.at);
        let turned = w.show.turn[player].unwrap_or(t.turn);
        if game.aims && game.look.view != View::Fixed {
            let look = look.unwrap_or([turned, w.show.tilt[player].unwrap_or(0.0)]);
            let eye = w.eye(game, t, look);
            return (eye, eye + aim::way(look) * Vec3::Z * 10.0);
        }
        let turn = Rotation::from_rotation_y(turned.to_radians());
        // Things look toward +z, so what is behind them is the other way.
        let seen_from = |p: [f32; 3]| turn * (Vec3::from(p) * Vec3::new(-1.0, 1.0, -1.0));
        // Never inside of a hill.
        let free = |eye: Vec3| eye.with_y(eye.y.max(w.height(game, eye.x, eye.z).map_or(f32::MIN, |h| h + 0.5)));
        match game.look.view {
            View::Fixed => {}
            View::Behind => {
                let from = game.look.camera.unwrap_or([0.0, 3.5, 9.0]);
                let far = Vec3::from(from).length();
                let (head, eye) = (at + Vec3::Y * far * 0.12, at + seen_from(from));
                // Closer, when a wall is in the way.
                let eye = head + (eye - head) * (w.free(head.into(), eye.into()) * 0.95);
                return (free(eye), head + turn * Vec3::Z * far * 0.2);
            }
            View::Eyes => {
                let eye = at + seen_from(game.look.camera.unwrap_or([0.0, 0.6, 0.0]));
                return (eye, eye + turn * Vec3::Z * 10.0);
            }
        }
        return (at + Vec3::from(game.look.camera.unwrap_or([0.0, 4.0, 14.0])), at);
    }
    // Nothing to follow: the whole level as it was written, so the view stays still.
    let sizes = sizes(game);
    let places = || {
        game.levels[w.level].1.iter().map(|p| {
            let size = Rotation::from_rotation_y(p.turn.to_radians());
            let [x, y, z] = [Vec3::X, Vec3::Y, Vec3::Z].map(|a| (size * (a * sizes[p.kind])).abs());
            (Vec3::from(p.at) - x - y - z, Vec3::from(p.at) + x + y + z)
        })
    };
    let low = places().map(|p| p.0).reduce(Vec3::min).unwrap_or_default();
    let high = places().map(|p| p.1).reduce(Vec3::max).unwrap_or_default();
    let middle = (low + high) / 2.0;
    let far = ((high - low).length() / 2.0 + 1.0) / HALF_VIEW.sin();
    let way = Vec3::from(game.look.camera.unwrap_or([0.0, 0.5, 1.0]));
    (middle + way.normalize() * far.max(game.look.camera.map_or(0.0, |_| way.length())), middle)
}

/// How much higher than `level` the ground is at a place, and which way it faces there. A foot that is `lift` above the ground is on
/// its way: it begins to rise before the edge of a step, and sinks only after it. This looks at the world and changes nothing.
fn tread(game: &Game, w: &World, t: &Thing, at: Vec3, level: f32, lift: f32) -> (f32, Vec3) {
    const REACH: f32 = 0.5;
    let solid = |_: ColliderHandle, c: &Collider| {
        let other = w.find(c.user_data as u32).filter(|n| w.things[*n].id != t.id && c.user_data & PARTS == 0);
        other.is_some_and(|n| game.kinds[w.things[n].kind].body != Body::Character)
    };
    let all = w.physics.0.query_pipeline_with_filter(QueryFilter::default().exclude_sensors().predicate(&solid));
    let under = |at: Vec3| {
        let down = Ray::new(at.with_y(level + REACH), -Vec3::Y);
        let hit = all.cast_ray_and_get_normal(&down, REACH * 2.0, true)?.1;
        (hit.time_of_impact > 0.0 && hit.normal.y > 0.5).then_some((REACH - hit.time_of_impact, hit.normal))
    };
    let (here, way) = under(at).unwrap_or((0.0, Vec3::Y));
    let (along, wide) = (Vec3::new(t.vel[0], 0.0, t.vel[2]).normalize_or_zero(), (lift * 5.0).min(0.45));
    if along == Vec3::ZERO || wide < 0.02 {
        return (here, way);
    }
    let next = |n: i32| under(at + along * wide * n as f32 / 4.0).map_or(0.0, |u| u.0);
    let [ahead, behind] = [1, -1].map(|side| (1..5).map(|n| next(n * side)).sum::<f32>() / 4.0);
    (here.max(ahead).max(behind), way)
}

/// Half the width, height and depth of each kind. Things without a look get a small box.
pub(crate) fn sizes(game: &Game) -> Vec<Vec3> {
    let size = |m: &mesh::Mesh| m.vertices.iter().fold(Vec3::ZERO, |s, v| s.max(Vec3::from(v.at).abs()));
    let land = |k: &Kind| k.land.as_ref().map(|l| Vec3::from(l.size()) / 2.0);
    // The corners of a figure are only in their place once its bones hold them.
    let shape = |k: &Kind| k.shape.as_ref().filter(|_| k.figure.is_some()).and_then(|s| mesh::shape(s).ok());
    let solid = |k: &Kind| shape(k).map_or_else(|| size(&k.mesh()), |s| size(&s));
    game.kinds.iter().map(|k| land(k).unwrap_or_else(|| solid(k)).max(Vec3::splat(0.1))).collect()
}

/// A direction that is safely "up" for something that looks along `way`.
pub(crate) fn upward(way: Vec3) -> Vec3 {
    if way.normalize().y.abs() > 0.999 { Vec3::NEG_Z } else { Vec3::Y }
}

fn view(eye: Vec3, target: Vec3, size: (u32, u32)) -> Mat4 {
    // Depth is coarse far from the eye, and finer when it need not begin so close.
    let near = ((eye - target).length() * 0.01).max(0.05);
    // An upright screen sees as much from left to right as others see from top to bottom, so nothing is cut off at its sides.
    let wide = size.0 as f32 / size.1 as f32;
    let half = (HALF_VIEW.tan() / wide.min(1.0)).atan();
    let lens = directx::perspective(half * 2.0, wide, near, 50_000.0);
    lens * look_at_mat4(eye, target, upward(target - eye))
}

/// The shapes of a game, as a graphics card wants them.
#[derive(Default)]
pub struct Shapes {
    /// Place, normal, color, skin and picture of each corner: 16 numbers.
    pub corners: Vec<f32>,
    /// The bones of each corner, as in `Figure::holds`.
    pub holds: Vec<[u8; 8]>,
    /// How many bones the picture of them is wide, and how many figures it is high. 0: no kind has any.
    pub bones: [usize; 2],
    /// How far each face of a figure moves each of its corners, see `figure::Faces::list`: after that of the corner comes that of its
    /// normal. Which face it is says where in the line of its bones one finds how much of it is seen, four of them in each color.
    pub faces: Vec<[f32; 8]>,
    /// What the faces of each kind add to the last number of a color, see `mesh::FACE`.
    firsts: Vec<f32>,
    /// Three for each triangle.
    pub indices: Vec<u32>,
    /// The part of `indices` for each kind, and then that of a spark, of a puff, of a tuft of grass and of a thin one.
    pub meshes: Vec<Range<u32>>,
    /// Where the cards of leaves begin in the part of each mesh. They come last, as they have holes and are drawn in a way of their own.
    pub cards: Vec<u32>,
    /// The pictures on these cards, and how many they are: none in a game without plants.
    pub leaves: (Vec<u8>, usize),
    /// Half the width, height and depth of each kind.
    pub half: Vec<Vec3>,
    /// The mesh of each kind, and those for things that are further away. The same number again when there is none.
    looks: Vec<[usize; 4]>,
    /// The mesh of each kind's sprigs of leaves, which things have that are near. The number of the kind when there is none.
    leafy: Vec<usize>,
    /// The heights and slopes of all hills.
    pub ground: Maps,
    pub masks: Masks,
    /// Which kind each mesh belongs to.
    pub kinds: Vec<usize>,
    pub layers: Layers,
    /// The color of each texture, seen from far away.
    pub means: Vec<Vec3>,
    /// The light that bounces in the level that was drawn last.
    pub bounce: Option<Bounce>,
    meadow: puffs::Meadow,
    /// For each level what `woods` in shader.wgsl knows about the plants that are too far away to be drawn.
    woods: Vec<[[f32; 12]; WOODS]>,
    /// Whether anything is so smooth that it can mirror what is beside it.
    mirrors: bool,
    /// Only to count what would be drawn, without the light.
    pub counting: bool,
}

impl Shapes {
    pub fn new(game: &Game) -> Self {
        let layers = Layers::new(&game.textures);
        // The last and smallest pictures have one pixel each.
        let last = &layers.color[layers.color.len() - layers.count * 4..];
        let mean = |c: &[u8]| Vec3::from(linear(u32::from_be_bytes([0, c[0], c[1], c[2]])));
        let mut s = Self { half: sizes(game), means: last.chunks(4).map(mean).collect(), layers, ..Self::default() };
        let figures = || game.kinds.iter().filter_map(|k| k.figure.as_ref());
        let soft = game.kinds.iter().filter_map(|k| Some(k.soft.as_ref()?.points()));
        s.bones = figures()
            .map(|f| f.bones() + f.faces.names.len().div_ceil(12))
            .chain(soft)
            .max()
            .map_or([0; 2], |wide| [wide, MOST_FIGURES + MOST_KINDS]);
        let holds = |k: &'_ Kind| k.figure.as_ref().map(|f| f.holds.to_vec()).or_else(|| Some(k.soft.as_ref()?.holds.clone()));
        let all = game.kinds.iter().map(|k| (k.drawn(), holds(k)));
        let small = [mesh::shape("box 1 1 1"), mesh::shape("plane 1 1"), Ok(puffs::tuft(false)), Ok(puffs::tuft(true))];
        for k in &game.kinds {
            s.firsts.push(s.faces.len() as f32 * mesh::FACE);
            if let Some(f) = &k.figure {
                let more = f.bones() as f32 * 12.0;
                s.faces.extend(
                    f.faces
                        .list
                        .iter()
                        .map(|[x, y, z, which, a, b, c, d]| [*x, *y, *z, which + more * which.signum(), *a, *b, *c, *d]),
                );
            }
        }
        for (m, holds) in all.chain(small.into_iter().flatten().map(|m| (Cow::Owned(m), None))) {
            s.holds.extend(holds.into_iter().flatten());
            s.holds.resize(s.corners.len() / 16 + m.vertices.len(), [0; 8]);
            s.put(&m, s.meshes.len());
        }
        s.kinds = (0..s.meshes.len()).collect();
        s.looks = s.kinds.iter().map(|i| [*i; 4]).collect();
        s.ground = Maps::new(game.kinds.iter().filter_map(|k| k.land.as_ref()));
        s.leafy = s.kinds.clone();
        for (i, k) in game.kinds.iter().enumerate().filter(|(_, k)| k.land.is_none()) {
            let model = k.model.as_ref().filter(|m| k.far.is_none() && m.indices.len() > FINE * 3);
            let mut last = model.map(|m| (m.clone(), k.figure.as_ref().map_or_else(Vec::new, |f| f.holds.to_vec())));
            for (look, cells) in GRID.into_iter().enumerate() {
                let new = match &mut last {
                    Some((m, holds)) => {
                        let (new, from) = mesh::merged(m, cells);
                        *holds = from.iter().filter_map(|n| holds.get(*n).copied()).collect();
                        *m = new;
                        Some((m.clone(), holds.clone()))
                    }
                    None => k.rough(look).filter(|_| many(game)).map(|m| (m, Vec::new())),
                };
                let before = s.looks[i][look];
                let fewer = new.filter(|m| m.0.indices.len() * 5 < s.meshes[before].len() * 4);
                s.looks[i][look + 1] = fewer.map_or(before, |(m, holds)| s.more(i, &m, &holds));
            }
        }
        if game.look.real {
            for (i, k) in game.kinds.iter().enumerate().filter(|(_, k)| k.figure.is_none() && k.soft.is_none()) {
                if let Some(m) = mesh::leafy(&k.mesh(), LEAVES) {
                    s.leafy[i] = s.more(i, &m, &[]);
                }
            }
        }
        // In the real style hills and lawns have the ground that is painted there too.
        let lawn = || s.corners.as_chunks::<16>().0.iter().any(|c| c[11] == TURF);
        if s.cards.iter().zip(&s.meshes).any(|(c, m)| *c < m.end) || (game.look.real && (s.ground.size[2] > 0 || lawn())) {
            s.leaves = (tree::pictures(), tree::MANY);
        }
        s.masks = Masks::new(&game.masks);
        s.woods = game.sown.iter().map(|all| s.woods(all, &game.masks)).collect();
        // `worth` in shader.wgsl is 0 from 0.45 on, and what is worn is smoother there by up to a fifth. Textures know it themselves.
        s.mirrors = s.corners.as_chunks::<16>().0.iter().any(|c| c[12] < 0.57 || c[11] > 99.0)
            || game.covers.iter().any(|l| l[3] > 99.0 || l[4] < 0.57)
            || game.kinds.iter().any(|k| k.land.as_ref().is_some_and(|l| !l.rivers().is_empty()));
        s
    }

    /// Those that cover the most ground.
    fn woods(&self, all: &[Sown], masks: &[Arc<Grey>]) -> [[f32; 12]; WOODS] {
        let one = |s: &Sown| {
            let only = s.only.as_ref().and_then(|g| masks.iter().position(|m| Arc::ptr_eq(m, g))).map_or(0.0, |i| i as f32 + 1.0);
            let own = Vec3::from(linear(s.like.paint.unwrap_or(s.paint).color));
            let (mut color, mut seen, mut whole) = (Vec3::ZERO, Vec3::ZERO, 1e-6);
            let range = self.meshes[s.like.kind].clone();
            for three in self.indices[range.start as usize..range.end as usize].as_chunks::<3>().0 {
                let c = three.map(|i| &self.corners[i as usize * 16..][..16]);
                let [a, b, d] = c.map(|c| Vec3::new(c[0], c[1], c[2]));
                let area = (b - a).cross(d - a).abs() / 2.0;
                color += Vec3::new(c[0][6], c[0][7], c[0][8]) * if c[0][9] % 2.0 > 0.5 { own } else { Vec3::ONE } * area.length();
                (seen, whole) = (seen + area, whole + area.length());
            }
            let [a, b] = s.sizes;
            // What one sees of a closed shape is half of its sides.
            let (Vec3 { x: r, y: g, z: b }, seen) = (color / whole, seen * (a * a + a * b + b * b) / 6.0 * s.many());
            [r, g, b, (seen.x + seen.z) / 2.0, s.area[0], s.area[1], s.area[2], s.area[3], s.high[0], s.high[1], seen.y, only]
        };
        let mut all: Vec<_> = all.iter().map(one).collect();
        all.sort_by(|a, b| b[3].total_cmp(&a[3]));
        std::array::from_fn(|i| all.get(i).copied().unwrap_or_default())
    }

    /// Adds a mesh of a kind.
    fn put(&mut self, m: &mesh::Mesh, i: usize) {
        let first = self.firsts.get(i).copied().unwrap_or(0.0);
        let (from, base) = (self.indices.len() as u32, self.corners.len() as u32 / 16);
        let card = |t: &&[u32; 3]| (tree::CARDS..99.0).contains(&m.vertices[t[0] as usize].skin[1]);
        let all = m.indices.as_chunks::<3>().0;
        self.indices.extend(all.iter().filter(|t| !card(t)).flatten().map(|i| i + base));
        self.cards.push(self.indices.len() as u32);
        self.indices.extend(all.iter().filter(card).flatten().map(|i| i + base));
        self.meshes.push(from..self.indices.len() as u32);
        for v in &m.vertices {
            let [r, g, b, flags] = v.color;
            let color = [r, g, b, if flags >= mesh::FACE { flags + first } else { flags }];
            self.corners.extend([&v.at[..], &v.normal, &color, &v.skin, &v.uv].into_iter().flatten());
        }
    }

    /// Adds another look of a kind, and says which mesh it is.
    fn more(&mut self, i: usize, m: &mesh::Mesh, holds: &[[u8; 8]]) -> usize {
        self.put(m, i);
        self.holds.extend(holds);
        self.holds.resize(self.corners.len() / 16, [0; 8]);
        self.kinds.push(i);
        self.meshes.len() - 1
    }
}

/// Whether a game is so large that not all of it is drawn.
pub fn many(game: &Game) -> bool {
    game.kinds.iter().any(|k| k.land.is_some()) || game.levels.iter().any(|l| l.1.len() > MANY)
}

/// What can be seen: the sides of the view, and the box that throws shadows into it.
struct Seen {
    eye: Vec3,
    /// In a small world everything is drawn.
    all: bool,
    sides: [Vec4; 4],
    /// That box, and the smaller one around the player: what says how far to its sides something is, and how wide each is.
    suns: [([Vec4; 2], f32); 2],
    /// How high half the view is, one unit away.
    half: f32,
    /// For `WAYS` directions around the eye, how steeply one looks up to see over the hills that are at most as far away as each of
    /// `RINGS` rings. Nothing without hills.
    over: Vec<f32>,
}

const WAYS: usize = 256;
const RINGS: usize = 40;

/// How far away a ring is: four of them, equally far apart, make it twice as far.
fn ring(n: usize) -> f32 {
    f32::from_bits(4.0f32.to_bits() + ((n as u32) << 21))
}

/// The last ring that is not further away than this, which is at least as far as the first.
fn inside(far: f32) -> usize {
    (((far.to_bits() - 4.0f32.to_bits()) >> 21) as usize).min(RINGS - 1)
}

/// Which way this is, from 0 to 4 around a square instead of a circle, which needs no angles. It grows at most as fast as the angle.
fn around(x: f32, z: f32) -> f32 {
    let part = z / (x.abs() + z.abs());
    if x < 0.0 {
        2.0 - part
    } else if part < 0.0 {
        part + 4.0
    } else {
        part
    }
}

/// Things are drawn in this order, so that each pass draws one part: those that only throw shadows from far away, those in the
/// box around the player, of which the last are also in view, those in view in the far box, and the others in view.
const IN_ALL: usize = 2;

impl Seen {
    fn new(eye: Vec3, view: Mat4, suns: [Mat4; 2], all: bool) -> Self {
        let suns = suns.map(|s| ([s.row(0), s.row(1)], 1.0 / s.row(0).truncate().length()));
        let side = |s: Vec4| s / s.truncate().length();
        let w = view.row(3);
        let sides = [w + view.row(0), w - view.row(0), w + view.row(1), w - view.row(1)].map(side);
        Self { eye, all, sides, suns, half: HALF_VIEW.tan(), over: Vec::new() }
    }

    /// What is behind these hills is not in view then.
    fn behind(&mut self, land: &Land, at: Vec3) {
        let eye = self.eye - at;
        // ponytail: of several hills only the last hides something. Those that are too wide to be stored hide nothing, as their
        // heights take long to work out.
        self.over = vec![f32::MIN; WAYS * RINGS];
        for (way, all) in self.over.as_chunks_mut::<RINGS>().0.iter_mut().enumerate() {
            let way = way as f32 * 4.0 / WAYS as f32;
            let (x, z) = ((way - 2.0).abs() - 1.0, 1.0 - (way - 1.0).abs().min((way - 5.0).abs()));
            let long = (x * x + z * z).sqrt();
            let (x, z) = (x / long, z / long);
            let mut most = f32::MIN;
            for (n, to) in all.iter_mut().enumerate() {
                let far = ring(n);
                // A little lower, as far away the ground is drawn with fewer corners.
                let high = land.at(eye.x + x * far, eye.z + z * far).map_or(f32::MIN, |h| h - 0.5 - far * 0.002 - eye.y);
                most = most.max(high / far);
                *to = most;
            }
        }
    }

    /// Whether hills hide all of a ball.
    fn hidden(&self, at: Vec3, radius: f32) -> bool {
        let way = at - self.eye;
        let far = (way.x * way.x + way.z * way.z).sqrt();
        let near = far - radius;
        if self.over.is_empty() || near < ring(1) {
            return false;
        }
        let ring = inside(near);
        let top = way.y + radius;
        let steep = top / if top > 0.0 { near } else { far + radius };
        let parts = WAYS as f32 / 4.0;
        let (middle, wide) = (around(way.x, way.z) * parts, radius / near * parts);
        let (from, to) = ((middle - wide).floor() as i32, (middle + wide).ceil() as i32);
        to - from < WAYS as i32 / 4 && (from..=to).all(|n| self.over[n.rem_euclid(WAYS as i32) as usize * RINGS + ring] > steep)
    }

    /// How large a ball around this is on the screen, as a part of its height, and when to draw it. None: it can neither be seen
    /// nor throw a shadow.
    fn size(&self, at: Vec3, radius: f32) -> Option<(f32, usize)> {
        // The root of std is one instruction in a browser, and that of `length` is not.
        let size = radius / ((at - self.eye).length_squared().sqrt() * self.half).max(1e-3);
        if self.all {
            return Some((size, IN_ALL));
        }
        if size <= TINY {
            return None;
        }
        let in_view = self.sides.iter().all(|s| s.dot(at.extend(1.0)) > -radius) && !self.hidden(at, radius);
        let shady = |(rows, reach): &([Vec4; 2], f32)| rows.iter().all(|r| r.dot(at.extend(1.0)).abs() < 1.0 + radius / reach);
        let far = shady(&self.suns[0]);
        if !in_view && !far {
            return None;
        }
        let near = shady(&self.suns[1]);
        let turn = match (in_view, near) {
            (false, false) => 0,
            (false, true) => 1,
            (true, true) => IN_ALL,
            (true, false) => 4 - usize::from(far),
        };
        Some((size, turn))
    }

    /// Whether `size` could find one of some balls of this radius, whose middles are at most `around` away from here.
    fn any(&self, at: Vec3, around: f32, radius: f32) -> bool {
        let near = ((at - self.eye).length() - around).max(1e-3);
        self.all || radius / (near * self.half) > TINY * 0.99 && self.size(at, radius + around).is_some()
    }
}

/// Where the parts of a draw are, which begins at `from` and is in the order of `Seen::size`.
fn divided(from: u32, turns: impl Iterator<Item = usize>) -> [Range<u32>; 3] {
    let mut ends = [from; 6];
    turns.for_each(|t| ends[t + 1..].iter_mut().for_each(|e| *e += 1));
    [(1, 3), (0, 4), (2, 5)].map(|(a, b)| ends[a]..ends[b])
}

/// Things are drawn roughly from near to far, as the near ones hide others: so many shelves, each a fifth deeper than the last.
const SHELVES: usize = 64;

fn shelf(far: f32) -> usize {
    ((far.max(1.0).to_bits() - 1.0f32.to_bits()) >> 21).min(SHELVES as u32 - 1) as usize
}

/// Puts things in the order of their numbers, which are small, and leaves those with the same number as they are.
fn shelved<'a>(all: &[(usize, &'a Thing)]) -> Vec<(usize, &'a Thing)> {
    let mut ends = [0; 5 * SHELVES + 1];
    all.iter().for_each(|t| ends[t.0 + 1] += 1);
    (1..ends.len()).for_each(|i| ends[i] += ends[i - 1]);
    let mut out = all.to_vec();
    for t in all {
        out[ends[t.0]] = *t;
        ends[t.0] += 1;
    }
    out
}

/// One picture of a world.
pub struct Picture {
    pub globals: Globals,
    /// Sixteen numbers for each thing, as in shader.wgsl.
    pub things: Vec<f32>,
    /// Three times four numbers for each bone, in lines as wide as `Shapes::bones` says: one for each figure.
    pub bones: Vec<f32>,
    /// Lines of `CELLS`: which lights reach each part of the world. Nothing when no light shines.
    pub cells: Vec<[u8; 4]>,
    /// Which mesh to draw, and for which of the things.
    pub draws: Vec<(usize, Range<u32>)>,
    /// The parts of each that are in the shadows around the player, in those of far away things, and in view.
    pub parts: Vec<[Range<u32>; 3]>,
    /// How many of the last of them are grass, which throws no shadows and is not mirrored.
    pub grass: usize,
    /// What throws the shadows of lamps: which side of which one (six for each), which mesh, and for which of the things.
    pub lamps: Vec<(u32, usize, Range<u32>)>,
    /// What one can see through: which mesh, which thing, and how much it glows. The furthest comes first.
    pub clear: Vec<(usize, u32, f32)>,
    /// Smoke and the like, drawn last: which things, and how much they glow.
    pub puffs: Vec<(Range<u32>, f32)>,
    /// Each flat box: its middle from -1 to 1, the size of a pixel, then its shape in pixels and its color.
    pub rects: Vec<[f32; 12]>,
}

impl Picture {
    pub fn new(game: &Game, shapes: &mut Shapes, w: &World, size: (u32, u32), extra: &Extra) -> Self {
        if game.look.real && !shapes.counting && shapes.bounce.as_ref().is_none_or(|b| b.level != w.level) {
            shapes.bounce = Some(Bounce::new(game, shapes, w.level));
        }
        if let Some(bounce) = shapes.bounce.as_mut().filter(|_| game.look.real) {
            bounce.relight(game, w, w.tick + extra.after);
        }
        let mut meadow = std::mem::take(&mut shapes.meadow);
        let size = (size.0.max(1), size.1.max(1));
        let now = w.tick + extra.after;
        let edit = extra.edit.as_ref();
        let (eye, target) = edit.map_or_else(|| filmed(game, w, extra.player, extra.look, now), |e| (e.eye, e.target));
        let (eye, target) = (eye + shaken(w, now), target + shaken(w, now));
        // Far from the middle of the world numbers are coarse, so the graphics card counts from a place that is never far away.
        let middle = Vec3::new((eye.x / MIDDLES).round(), 0.0, (eye.z / MIDDLES).round()) * MIDDLES;
        let (near_eye, near_target) = (eye - middle, target - middle);
        let (from_middle, near_view) = (Mat4::from_translation(-middle), view(near_eye, near_target, size));
        let view = near_view * from_middle;
        if !shapes.counting {
            shapes.ground.follow(eye.x, eye.z);
        }

        let water = puffs::under(game, w, eye, &shapes.half);
        let (mut globals, cells) = globals(game, w, now, near_eye, near_target, near_view, middle, shapes);
        globals.valley[3] = f32::from(u8::from(shapes.mirrors));
        if let Some(bounce) = &shapes.bounce {
            globals.points[3] = bounce.mirrors.len() as f32;
            globals.mirrors.iter_mut().zip(&bounce.mirrors).for_each(|(to, m)| *to = (m.at - middle).extend(1.0).to_array());
        }
        if let Some([r, g, b]) = water {
            let day = w.show.scene(game, 1, now).into_iter().fold(0.0, f32::max);
            globals.sky[..3].copy_from_slice(&[r, g, b].map(|c| c * (0.25 + 0.6 * day)));
            globals.sunlight[..3].iter_mut().zip([0.3, 0.6, 0.7]).for_each(|(s, part)| *s *= part);
            (globals.eye[3], globals.look[3]) = (MURKY, 1.0);
        }
        // Shadows from far away count too, where there are any.
        let far_sun = if globals.look[2] > 0.0 { globals.sun_far } else { globals.sun_view };
        let suns = [far_sun, globals.sun_view].map(|s| Mat4::from_cols_array(&s) * from_middle);
        let mut seen = Seen::new(eye, view, suns, !many(game));
        for (i, land) in game.kinds.iter().enumerate().filter_map(|(i, k)| Some((i, k.land.as_ref()?))).filter(|l| !l.1.wide()) {
            for t in w.alive(i).map(|n| &w.things[n]).filter(|t| t.pose().rotation == Rotation::IDENTITY) {
                let looks = paint(game, t).looks;
                if looks[3..5] == [1.0; 2] {
                    seen.behind(land, t.at.into());
                }
            }
        }
        let shot = w.show.shot(extra.player, now).is_some();
        let me = w.followed(game, extra.player).filter(|_| game.look.view != View::Fixed && edit.is_none() && !shot);
        // What is drawn between the camera and what it follows turns see-through. But who is in a house wants to see it.
        let covers = |t: &Thing| {
            me.filter(|me| me.id != t.id && game.kinds[t.kind].land.is_none()).is_some_and(|me| {
                // Most things are too far away for that.
                let reach = eye.distance(me.at.into()) + shapes.half[t.kind].length();
                if eye.distance_squared(t.at.into()) > reach * reach {
                    return false;
                }
                let pose = t.pose();
                let [eye, at] = [eye, me.at.into()].map(|p| pose.inverse_transform_point(p));
                let area = |part: f32| Aabb::from_half_extents(Vec3::ZERO, shapes.half[t.kind] * part);
                // What only touches it from behind, like the edge of a roof, does not cover it.
                let near = 1.0 - 1.2 / (at - eye).length().max(1.2);
                area(1.0).intersects_local_ray(&Ray::new(eye, at - eye), near) && !area(0.8).contains_local_point(at)
            })
        };
        let mut things: Vec<f32> = Vec::new();
        let mut draws: Vec<(usize, Range<u32>)> = Vec::new();
        let mut parts = Vec::new();
        let mut seen_through: Vec<&Thing> = Vec::new();
        let mut bones: Vec<f32> = Vec::new();
        let line = shapes.bones[0] * 12;
        let mut first = vec![None; game.kinds.len()];
        // Where each thing is in `things`, for the shadows of lamps.
        let placed = RefCell::new(BTreeMap::new());
        let shady = globals.lights.iter().any(|l| l[7] % BOUNCES > 0.0);
        // What grows on wide hills is only there around the players.
        let sown: Vec<usize> = game.sown.get(w.level).into_iter().flatten().map(|s| s.like.kind).collect();
        let grown = |t: &Thing| {
            let far = || (Vec3::from(t.at) - eye).length();
            let [from, to] = SHRINKS;
            if sown.contains(&t.kind) { ((to - far()) / (to - from)).clamp(0.0, 1.0) } else { 1.0 }
        };
        // Things of one kind mostly have the same color.
        let mut known = (0, linear(0));
        let turned = |t: &Thing| Rotation::from_rotation_y(t.motion.face.to_radians());
        let mut add = |things: &mut Vec<f32>, t: &Thing| {
            if shady {
                placed.borrow_mut().insert(t.id, things.len() as u32 / 16);
            }
            let p = paint(game, t);
            let [glow, _, _, size, opacity, arc] = p.looks;
            let size = size * grown(t);
            let [wide, high] = squashed(t, now);
            let flash = t.flash.filter(|f| now < f + FLASH).map_or(0.0, |f| 1.0 - (now - f) as f32 / FLASH as f32);
            if known.0 != p.color {
                known = (p.color, linear(p.color));
            }
            let [r, g, b] = known.1;
            // Squashed toward its feet.
            let ([x, y, z], low) = (t.at, shapes.half[t.kind].y * (1.0 - high) * size);
            let (mut last, mut turn) = (arc, t.pose().rotation);
            let (figure, points) = (&game.kinds[t.kind].figure, w.points(t));
            if figure.is_some() || points.is_some() {
                // More than 1 is the line of its bones.
                let full = bones.len() / line >= MOST_FIGURES;
                let own = first[t.kind].filter(|_| full).unwrap_or(bones.len() / line);
                first[t.kind].get_or_insert(own);
                if own * line == bones.len() {
                    if let Some(figure) = figure {
                        let (turn, scale) = (turned(t), Vec3::new(wide, high, wide) * size);
                        let level = y - shapes.half[t.kind].y * size;
                        let ground = |p: Vec3, lift: f32| {
                            let (up, way) =
                                tread(game, w, t, turn * (p * scale) + Vec3::new(x, y - low, z), level, lift * scale.y);
                            (up / scale.y, turn.inverse() * way)
                        };
                        let near = t.rot.is_none() && scale.y > 0.01 && (Vec3::from(t.at) - eye).length() < WALKS;
                        let lies = if w.limps.is_empty() { None } else { w.find(t.id).and_then(|i| w.lies(i)) };
                        figure.pose_limp(&t.motion, extra.after, near.then_some(&ground), lies, &mut bones);
                        bones.resize(own * line + figure.bones() * 12, 0.0);
                        figure.feels(&t.motion, extra.after, &mut bones);
                    }
                    if let (Some(soft), Some(points)) = (&game.kinds[t.kind].soft, points) {
                        soft.pose(&points, t.at.into(), &mut bones);
                    }
                    bones.resize((own + 1) * line, 0.0);
                }
                last = own as f32 + 2.0;
                if t.rot.is_none() && figure.is_some() {
                    turn = turned(t);
                }
            }
            things.extend([x, y - low, z, last]);
            things.extend(turn.to_array());
            let opacity = if covers(t) { opacity * 0.3 } else { opacity };
            things.extend([r, g, b, glow, opacity, flash, wide * size, high * size]);
        };
        let radius = |kind: usize| shapes.half[kind].length() * 1.3;
        let largest = |kind: usize, s: &Square| radius(kind) * s.size.max(game.kinds[kind].paint.looks[3]);
        let near = w.things.some(game.kinds.len(), |kind, at, around, s| seen.any(at.into(), around, largest(kind, s)));
        for i in (0..game.kinds.len()).filter(|i| !shapes.meshes[*i].is_empty()) {
            let from = things.len() as u32 / 16;
            if let Some(land) = &game.kinds[i].land {
                let layer = game.kinds[..i].iter().filter(|k| k.land.is_some()).count();
                let mut patches = Vec::new();
                for (t, p) in
                    w.alive(i).map(|n| (&w.things[n], paint(game, &w.things[n]))).filter(|(_, p)| p.looks[3] * p.looks[4] > 0.0)
                {
                    let pose = t.pose();
                    let eye = pose.inverse_transform_point(eye);
                    let [r, g, b] = linear(p.color);
                    let turn = |at, radius| seen.size(pose * at, radius).map(|s| s.1);
                    patches.extend(land.patches([eye.x, eye.z], &turn).into_iter().map(|(patch, turn)| {
                        let [x, y, z, w] = pose.rotation.to_array();
                        let [c, d, e, f] = land.numbers(patch);
                        let wide = if land.wide() { 256 } else { 0 };
                        let last = -((1 + layer + patch.twice * 8 + wide) as f32);
                        (turn, [t.at[0], t.at[1], t.at[2], last, x, y, z, w, r, g, b, p.looks[0], c, d, e, f])
                    }));
                }
                patches.sort_by_key(|p| p.0);
                things.extend(patches.iter().flat_map(|p| p.1));
                parts.push(divided(from, patches.iter().map(|p| p.0)));
                draws.push((i, from..things.len() as u32 / 16));
                continue;
            }
            // First with its sprigs of leaves, and then one list for each of its looks.
            let mut looks = [const { Vec::<(usize, &Thing)>::new() }; 5];
            let [a, b, c, d] = shapes.looks[i];
            let meshes = [i, a, b, c, d];
            let radius = radius(i);
            for t in (near[i].iter().map(|n| &w.things[*n]))
                .filter(|t| t.alive && !(game.look.view == View::Eyes && me.is_some_and(|me| me.id == t.id)))
            {
                let [.., size, opacity, _] = paint(game, t).looks;
                let size = size * grown(t);
                let large = seen.size(t.at.into(), radius * size);
                if opacity < 1.0 || covers(t) {
                    seen_through.extend(large.map(|_| t));
                } else if let Some((n, turn)) = large.filter(|_| size > 0.0) {
                    let far = (Vec3::from(t.at) - eye).length();
                    let leaves = shapes.leafy[i] != i;
                    let n = if leaves || shapes.cards[i] < shapes.meshes[i].end { n / 2.0 } else { n };
                    let simple = meshes[1 + SMALL.iter().filter(|s| n < **s).count()];
                    let look =
                        if leaves && far < LEAFY { 0 } else { 1 + meshes[1..].iter().position(|m| *m == simple).unwrap_or(0) };
                    looks[look].push((turn * SHELVES + shelf(far), t));
                }
            }
            for (look, all) in looks.iter().enumerate() {
                if !all.is_empty() {
                    let (all, mesh) = (shelved(all), meshes[look]);
                    let from = things.len() as u32 / 16;
                    all.iter().for_each(|t| add(&mut things, t.1));
                    let turns = all.iter().map(|t| t.0 / SHELVES);
                    let (which, part) = (from..things.len() as u32 / 16, divided(from, turns));
                    if look == 0 {
                        // The shadows of far away things are too coarse for them.
                        parts.push([part[0].clone(), 0..0, part[2].clone()]);
                        draws.push((shapes.leafy[i], which.clone()));
                    }
                    parts.push(part);
                    draws.push((mesh, which));
                }
            }
        }
        // Sparks are always the same few triangles, so they do not count for the budget.
        let from = things.len() as u32 / 16;
        for burst in &w.show.bursts {
            let [r, g, b] = linear(game.kinds[burst.2].paint.color);
            for (at, turn, left) in sparks(*burst, now) {
                things.extend([
                    at.x,
                    at.y,
                    at.z,
                    1.0,
                    turn.x,
                    turn.y,
                    turn.z,
                    turn.w,
                    r,
                    g,
                    b,
                    2.5 * left,
                    1.0,
                    0.0,
                    0.1 * left,
                    0.1 * left,
                ]);
            }
        }
        draws.push((game.kinds.len(), from..things.len() as u32 / 16));
        // Last, as it throws no shadows.
        let grass = if game.kinds.iter().any(|k| k.grass > 0.0) { 2 } else { 0 };
        if grass > 0 {
            let (from, sees) = (things.len() as u32 / 16, puffs::in_view(view));
            let whole = game.look.real.then(|| meadow.grass(game, w, eye, &sees, &mut things));
            if whole.is_none() {
                puffs::grass(game, w, now, eye, sees, &mut things);
            }
            let to = things.len() as u32 / 16;
            let thin = whole.map_or(to, |n| from + n);
            draws.extend([(game.kinds.len() + 2, from..thin), (game.kinds.len() + 3, thin..to)]);
        }
        // Sparks and grass are whole.
        parts.extend(draws[parts.len()..].iter().map(|d| [(); 3].map(|()| d.1.clone())));
        seen_through.retain(|t| paint(game, t).looks[3..5].iter().all(|n| *n > 0.0));
        seen_through.sort_by(|a, b| {
            let far = |at: [f32; 3]| (Vec3::from(at) - eye).length_squared();
            far(b.at).total_cmp(&far(a.at)).then(a.id.cmp(&b.id))
        });
        let mut clear = Vec::new();
        for t in seen_through {
            add(&mut things, t);
            let (which, glow) = (things.len() as u32 / 16 - 1, paint(game, t).looks[0].min(1.0));
            // Its leaves first, as they hide the crown behind them.
            if shapes.leafy[t.kind] != t.kind && (Vec3::from(t.at) - eye).length() < LEAFY {
                clear.push((shapes.leafy[t.kind], which, glow));
            }
            clear.push((t.kind, which, glow));
        }
        let mut lamps: Vec<(u32, usize, Range<u32>)> = Vec::new();
        for (i, l) in globals.lights.iter().enumerate().filter(|l| l.1[7] % BOUNCES > 0.0 && !shapes.counting) {
            let (from, reach) = (Vec3::from([l[0], l[1], l[2]]) + middle, l[3]);
            // A lamp does not stand in its own light, and neither does who carries it.
            let holds = |t: &Thing| {
                let at = t.pose().inverse_transform_point(from);
                game.kinds[t.kind].body == Body::Character && at.abs().cmple(shapes.half[t.kind]).all()
            };
            let own = |t: &Thing| {
                holds(t) || paint(game, t).looks[1] > 0.0 && lamps_at(game, t).any(|[at, _]| at.distance_squared(from) < 1e-6)
            };
            let mut sides = [const { Vec::<(usize, u32)>::new() }; 6];
            let close =
                |kind: usize, at: [f32; 3], around: f32, s: &Square| from.distance(at.into()) < reach + around + largest(kind, s);
            let mut all = w.things.some(game.kinds.len(), close).concat();
            all.sort_unstable();
            for t in all
                .into_iter()
                .map(|n| &w.things[n])
                .filter(|t| t.alive && game.kinds[t.kind].land.is_none() && !shapes.meshes[t.kind].is_empty())
            {
                let [.., size, opacity, _] = paint(game, t).looks;
                let (way, radius) = (Vec3::from(t.at) - from, shapes.half[t.kind].length() * 1.3 * size);
                if size <= 0.0 || opacity < 1.0 || way.length() > reach + radius || own(t) || covers(t) {
                    continue;
                }
                for (side, all) in sides.iter_mut().enumerate() {
                    let axis = side / 2;
                    let far = way[axis] * [1.0, -1.0][side % 2] + radius * std::f32::consts::SQRT_2;
                    if far > way[(axis + 1) % 3].abs().max(way[(axis + 2) % 3].abs()) {
                        // What is not in view has no place among the things yet.
                        let known = placed.borrow().get(&t.id).copied();
                        let n = known.unwrap_or_else(|| {
                            add(&mut things, t);
                            things.len() as u32 / 16 - 1
                        });
                        all.push((t.kind, n));
                    }
                }
            }
            // What a beam does not reach throws no shadow. A side reaches 54.7 degrees from its middle.
            let wide = (l[11].acos() + 0.956).cos();
            let lit = |side: &usize| l[11] == 0.0 || l[8 + side / 2] * [1.0, -1.0][side % 2] > wide;
            for (side, mut all) in sides.into_iter().enumerate().filter(|s| lit(&s.0)) {
                all.sort_unstable();
                for (kind, n) in all {
                    // The same once more, and its color says for what.
                    let to = things.len() as u32 / 16;
                    things.extend_from_within(n as usize * 16..n as usize * 16 + 16);
                    things[to as usize * 16 + 8..][..2].copy_from_slice(&[i as f32, side as f32]);
                    let line = ((l[7] % BOUNCES) as u32 - 1) * 6 + side as u32;
                    match lamps.last_mut() {
                        Some((s, k, which)) if *s == line && *k == kind && which.end == to => which.end += 1,
                        _ => lamps.push((line, kind, to..to + 1)),
                    }
                }
            }
        }
        // Where there is fog, one sees the beams of the nearest lamps in it.
        let beams = |l: &&[f32; 12]| l[11] > 0.0 && game.look.real && globals.eye[3] > 0.0 && water.is_none();
        let beam = |(i, l): (usize, &[f32; 12])| {
            let mut l = *l;
            l[4..7].iter_mut().for_each(|c| *c *= ((MOST_BEAMS - i) as f32 / 8.0).min(1.0));
            (Vec3::new(l[0], l[1], l[2]) + middle, Vec3::new(l[8], l[9], l[10]), l)
        };
        let beams: Vec<_> = globals.lights.iter().filter(beams).take(MOST_BEAMS).enumerate().map(beam).collect();
        let (from, (numbers, bright)) = (things.len() as u32 / 16, puffs::puffs(game, w, now, eye, water.is_some(), &beams));
        things.extend(&numbers);
        let (half, to) = (from + bright as u32, things.len() as u32 / 16);
        let puffs = [(from..half, 1.0), (half..to, 0.0)].into_iter().filter(|p| !p.0.is_empty()).collect();
        if middle != Vec3::ZERO {
            things.as_chunks_mut::<16>().0.iter_mut().for_each(|t| (t[0], t[2]) = (t[0] - middle.x, t[2] - middle.z));
        }
        shapes.meadow = meadow;
        let flat = over(game, w, target, view, size, extra);
        // From pixels to the graphics card's -1 to 1.
        let (x, y) = (2.0 / size.0 as f32, 2.0 / size.1 as f32);
        let place = |[left, top, a, b, c, d, e, f, g, h]: &[f32; 10]| {
            [left * x - 1.0, 1.0 - top * y, x, -y, *a, *b, *c, *d, *e, *f, *g, *h]
        };
        Self {
            globals,
            things,
            bones,
            cells,
            draws,
            parts,
            grass,
            lamps,
            clear,
            puffs,
            rects: flat.rects.iter().map(place).collect(),
        }
    }
}

impl Picture {
    /// How many kinds and triangles are drawn.
    pub fn count(&self, shapes: &Shapes) -> (usize, usize) {
        // Sparks are always the same few triangles, so they do not count for the budget.
        let sparks = self.draws.len() - 1 - self.grass;
        let solid = self.draws.iter().enumerate().filter(|d| d.0 != sparks).map(|d| d.1).map(|(mesh, all)| (*mesh, all.len()));
        let all: Vec<(usize, usize)> = solid.chain(self.clear.iter().map(|c| (c.0, 1))).collect();
        let kinds = all.iter().map(|a| shapes.kinds[a.0]).collect::<std::collections::BTreeSet<_>>().len();
        (kinds, all.iter().map(|(mesh, n)| shapes.meshes[*mesh].len() / 3 * n).sum())
    }
}

/// Where the light of a thing comes from, and where its beam goes.
fn lamps_at(game: &Game, t: &Thing) -> impl Iterator<Item = [Vec3; 2]> {
    lamps_of(game, t.kind, t.at.into(), t.pose().rotation, paint(game, t).looks[3])
}

pub fn lamps_of(game: &Game, kind: usize, at: Vec3, turn: Rotation, size: f32) -> impl Iterator<Item = [Vec3; 2]> {
    game.kinds[kind].lamps.iter().map(move |[from, way]| [at + turn * (Vec3::from(*from) * size), turn * Vec3::from(*way)])
}

/// How a thing looks now.
fn paint(game: &Game, t: &Thing) -> Paint {
    t.paint.unwrap_or(game.kinds[t.kind].paint)
}

/// The same as in shader.wgsl.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Globals {
    pub view: [f32; 16],
    pub back: [f32; 16],
    pub sun_view: [f32; 16],
    pub eye: [f32; 4],
    pub sun: [f32; 4],
    /// The last number says how many of the lights shine.
    pub sky: [f32; 4],
    pub sunlight: [f32; 4],
    /// 1 for the real style, and how far from a corner it is darker.
    pub look: [f32; 4],
    /// How wide each texture is in the world.
    pub tiles: [f32; MOST],
    /// The first of the points that saw the light bounce, and how many of them there are on one unit. 0 is none.
    pub low: [f32; 4],
    pub points: [f32; 4],
    /// The same as `sun_view`, for a much larger part of the world. Only where the third number of `look` is 1.
    pub sun_far: [f32; 16],
    /// How high the lowest ground is, and how fast the fog gets thinner above it. 0 is no more fog there than elsewhere.
    /// Then how many of the parts of `cells` are on one unit, and 1 if anything can mirror.
    pub valley: [f32; 4],
    pub woods: [[f32; 12]; WOODS],
    /// Exposure, contrast, saturation and 1 by the focus, and then the tint.
    pub film: [[f32; 4]; 2],
    /// x and z of the place that all of this is counted from, and how wide and deep wide hills are.
    pub shift: [f32; 4],
    /// From where mirrors see pictures.
    pub mirrors: [[f32; 4]; MIRRORS],
    pub layers: [Cover; MOST_COVERS],
    /// Last, as web/player.js knows where `look` is.
    pub lights: [[f32; 12]; MOST_LIGHTS],
}

/// Which lights reach each part of the world, and how many of these parts are on one unit. Parts that are too far away from each
/// other for the same light have the same place in the picture, so each light is in the list of every part that it reaches, and
/// none has to be left out.
fn cells(lights: &[[f32; 12]]) -> (f32, Vec<[u8; 4]>) {
    if lights.is_empty() {
        return Default::default();
    }
    // To look at a few everywhere is faster: then all of the world is one part.
    let few = lights.len() <= 4;
    let size = (lights.iter().map(|l| l[3]).sum::<f32>() / lights.len() as f32 / 3.0).max(0.5);
    let mut lists = vec![Vec::new(); if few { 1 } else { CELL.iter().product() }];
    for (n, l) in lights.iter().enumerate() {
        if few {
            lists[0].push(n as u8);
            continue;
        }
        // The smallest ball around a beam.
        let (mut reach, mut at) = (l[3], [l[0], l[1], l[2]]);
        if l[11] > 0.0 {
            let far = if l[11] > 0.707 { reach / 2.0 / l[11] } else { reach * l[11] };
            at = [0, 1, 2].map(|k| at[k] + l[8 + k] * far);
            reach = far.max(reach * (1.0 - l[11] * l[11]).sqrt());
        }
        reach += 0.01;
        // How far the nearest of all parts with each number is, squared.
        let [x, y, z] = [0, 1, 2].map(|k| {
            let mut far = [f32::MAX; 32];
            for i in ((at[k] - reach) / size).floor() as i32..=((at[k] + reach) / size).floor() as i32 {
                let out = (i as f32 * size - at[k]).max(at[k] - (i as f32 + 1.0) * size).max(0.0);
                let far = &mut far[i.rem_euclid(CELL[k] as i32) as usize];
                *far = far.min(out * out);
            }
            far
        });
        for (i, z) in z.iter().enumerate() {
            for (k, y) in y[..CELL[1]].iter().enumerate().filter(|y| z + y.1 <= reach * reach) {
                let row = lists[(i * CELL[1] + k) * CELL[0]..].iter_mut();
                row.zip(&x).filter(|(_, x)| *x + y + z <= reach * reach).for_each(|(list, _)| list.push(n as u8));
            }
        }
    }
    let mut all = vec![[0; 4]; lists.len()];
    let add = |all: &mut Vec<[u8; 4]>, list: &[u8]| {
        all.extend(list.chunks(4).map(|c| [0, 1, 2, 3].map(|i| c.get(i).copied().unwrap_or(0))));
        all.len() - list.len().div_ceil(4)
    };
    let every: Vec<u8> = (0..lights.len() as u8).collect();
    let first = add(&mut all, &every);
    let mut last = (&every, first);
    for (i, list) in lists.iter().enumerate().filter(|l| !l.1.is_empty()) {
        // Neighbors often have the same lights. When there is no more room, all lights are right too, but take longer.
        if list != last.0 {
            let room = all.len() + list.len().div_ceil(4) <= (CELLS.0 * CELLS.1) as usize;
            last = if room { (list, add(&mut all, list)) } else { (&every, first) };
        }
        all[i] = [last.1 as u8, (last.1 >> 8) as u8, last.0.len() as u8, 0];
    }
    all.resize(all.len().next_multiple_of(CELLS.0 as usize), [0; 4]);
    (if few { 0.0 } else { 1.0 / size }, all)
}

/// `eye` and `target` are seen from `middle`, as is everything in the globals.
#[allow(clippy::too_many_arguments)]
fn globals(
    game: &Game,
    w: &World,
    now: u32,
    eye: Vec3,
    target: Vec3,
    view: Mat4,
    middle: Vec3,
    shapes: &Shapes,
) -> (Globals, Vec<[u8; 4]>) {
    let bounce = shapes.bounce.as_ref();
    let four = |v: Vec3, last: f32| [v.x, v.y, v.z, last];
    let sun = Vec3::from(game.look.sun).normalize();
    // Shadows cover what is around the camera's target. Further away there are none, or all of them would be coarse.
    let reach = ((eye - target).length() * 1.6).clamp(10.0, 150.0);
    let turned = look_at_mat4(Vec3::ZERO, -sun, upward(sun));
    let around = |reach: f32| {
        // Moves in whole steps of a texel, or the edges of shadows would crawl when the camera moves.
        let texel = 2.0 * reach / SHADOW_SIZE as f32;
        let mut middle = turned.transform_point3(target);
        middle.x = (middle.x / texel).round() * texel;
        middle.y = (middle.y / texel).round() * texel;
        let deep = 4.0 * reach + 1000.0;
        let view = directx::orthographic(-reach, reach, -reach, reach, 0.0, 2.0 * deep)
            * Mat4::from_translation(Vec3::new(-middle.x, -middle.y, -middle.z - deep))
            * turned;
        (view, texel)
    };
    let (sun_view, texel) = around(reach);
    let hills = game.kinds.iter().any(|k| k.land.is_some());
    let land = w.of(game, |k| k.land.is_some()).first().copied();
    // Toy games have neither.
    let real = game.look.real;
    let valley = land.filter(|_| real).zip(land.and_then(|t| game.kinds[t.kind].land.as_ref())).map_or([0.0; 2], |(t, l)| {
        let high = l.size()[1];
        [t.at[1] - high / 2.0, 1.0 / (high * 0.14).clamp(1.5, 16.0)]
    });
    let wide = game.kinds.iter().find_map(|k| Some(k.land.as_ref().filter(|l| l.wide())?.size())).unwrap_or([1.0; 3]);
    let mut woods = shapes.woods.get(w.level).copied().filter(|_| real).unwrap_or_default();
    for wood in &mut woods {
        [4, 6].iter().for_each(|i| (wood[*i], wood[i + 1]) = (wood[*i] - middle.x, wood[i + 1] - middle.z));
    }

    // One that shines although its kind does not never sleeps.
    let mut shining = w.of(game, |k| k.paint.looks[1] > 0.0);
    shining.extend(w.things.awake().map(|i| &w.things[i]).filter(|t| t.alive && game.kinds[t.kind].paint.looks[1] <= 0.0));
    shining.retain(|t| paint(game, t).looks[1] > 0.0);
    let far = |t: &Thing| (Vec3::from(t.at) - middle - target).length();
    shining.sort_by(|a, b| far(a).total_cmp(&far(b)).then(a.id.cmp(&b.id)));
    // Something with a beam can have several lamps.
    let one = |[at, way]: [Vec3; 2]| (at - middle, way);
    let mut shining: Vec<(&Thing, (Vec3, Vec3))> =
        shining.iter().flat_map(|t| lamps_at(game, t).map(one).map(|l| (*t, l))).collect();
    let shady: Vec<_> = shining.iter().filter(|t| game.kinds[t.0.kind].shadows).take(MOST_SHADY + 1).copied().collect();
    // What is left out must have faded before, or one would see it come and go. The last ones shine less by their place in the line,
    // as that does not change when more come after them. Those that are equally far away do not all go together: each counts as a
    // little further away, by a number of its own.
    let fades = |far: f32, end: f32, over: f32| ((end - far) / (end * over).max(1e-6)).clamp(0.0, 1.0);
    let last = |t: &Thing| (far(t) + 1.0) * (1.0 + 0.25 * ((t.id % 1024) as f32 * 0.618_034).fract());
    if shining.len() > MOST_LIGHTS - LAST_LIGHTS {
        let sides = Seen::new(eye, view, [Mat4::IDENTITY; 2], false).sides;
        shining.retain(|(t, (at, _))| sides.iter().all(|s| s.dot(at.extend(1.0)) > -paint(game, t).looks[1]));
        shining.sort_by(|(a, _), (b, _)| last(a).total_cmp(&last(b)).then(a.id.cmp(&b.id)));
        shining.truncate(MOST_LIGHTS);
    }
    let mut lights = [[0.0; 12]; MOST_LIGHTS];
    for (i, (to, (t, (at, way)))) in lights.iter_mut().zip(&shining).enumerate() {
        let p = paint(game, t);
        let [_, reach, bright, ..] = p.looks;
        let [r, g, b] = linear(p.color).map(|c| c * bright * ((MOST_LIGHTS - i) as f32 / LAST_LIGHTS as f32).min(1.0));
        let whole = fades(far(t), shady.get(MOST_SHADY).map_or(f32::MAX, |t| far(t.0)), 0.1);
        let line =
            shady[..shady.len().min(MOST_SHADY)].iter().position(|s| (s.0.id, s.1.0) == (t.id, *at)).filter(|_| whole > 0.001);
        let beam = game.kinds[t.kind].beam;
        let beam = if beam > 0.0 { (beam.to_radians() / 2.0).cos() } else { 0.0 };
        let line = line.map_or(0.0, |l| l as f32 + 2.0 - whole);
        let line = if bounce.is_some_and(|b| b.on.binary_search(&t.id).is_ok()) { line + BOUNCES } else { line };
        *to = [at.x, at.y, at.z, reach, r, g, b, line, way.x, way.y, way.z, beam];
    }
    let (each, cells) = cells(&lights[..shining.len()]);
    let all = Globals {
        view: view.to_cols_array(),
        back: view.inverse().to_cols_array(),
        sun_view: sun_view.to_cols_array(),
        eye: four(eye, w.show.scene(game, 2, now)[0]),
        sun: four(sun, texel),
        sky: four(w.show.scene(game, 0, now).into(), shining.len() as f32),
        // Starts again after some hours, before the steps between two seconds get too large.
        sunlight: four(w.show.scene(game, 1, now).into(), (now % 1_000_000) as f32 / 60.0),
        look: [f32::from(u8::from(game.look.real)), (eye - target).length() * 0.1, f32::from(u8::from(hills)), 0.0],
        tiles: std::array::from_fn(|i| game.textures.get(i).map_or(1.0, |t| t.size)),
        low: bounce.map_or([0.0; 4], |b| four(b.low - middle, 1.0 / b.step)),
        points: bounce.map_or([1.0; 4], |b| four(Vec3::from(b.points.map(|n| n as f32)), 0.0)),
        sun_far: if hills { around(reach * FURTHER).0 } else { sun_view }.to_cols_array(),
        valley: [valley[0], valley[1], each, 0.0],
        woods,
        shift: [middle.x, wide[0], middle.z, wide[2]],
        mirrors: Default::default(),
        layers: std::array::from_fn(|i| game.covers.get(i).copied().unwrap_or([0.0; 20])),
        film: [[3, 4, 5, 6].map(|i| w.show.scene(game, i, now)[0]), four(w.show.scene(game, 7, now).into(), 0.0)],
        lights,
    };
    (all, cells)
}

/// How long a bar is, in dots.
const BAR: f32 = 62.0;
/// After so many boxes, the rest of the HUD is left out. No screen shows more, and a graphics card has no room for millions.
const MOST_RECTS: usize = 20_000;
/// The box of a line of the HUD, in dots: how high, and the space beside the text.
const BOX: f32 = 14.0;
const BUTTON: f32 = 20.0;
const PAD: f32 = 5.0;

/// More space on each side of a button, in dots. Texts are small on an upright phone, but thumbs are not.
fn spare(h: &Hud, size: (u32, u32)) -> f32 {
    if h.button.is_some() && size.0 < size.1 { 8.0 } else { 0.0 }
}

/// Lines of the HUD, and how many of them one list can have.
const MOST_LINES: usize = 200;
const MOST_EACH: usize = 20;

/// The lines of the HUD now, with their texts: one for each value of a list, and those of a menu only while it is open, at the end.
pub fn lines<'a>(game: &'a Game, w: &World) -> Vec<(&'a Hud, String)> {
    let here = |menu: bool| game.hud.iter().filter(move |h| h.menu.is_some() == menu);
    let open = here(true).filter(|h| h.menu == w.menu.map(|m| m.0));
    let short = |text: String, most: usize| text.chars().take(most).collect::<String>();
    let all = here(false).chain(open).flat_map(|h| {
        let text = fill(&h.text, &game.fields, &w.game);
        match h.each.map(|f| &w.game[f]) {
            None => vec![(h, text)],
            Some(Value::List(all)) => {
                let line = |v: &Value| (h, short(text.replace("{each}", &short(v.to_string(), 200)), 1000));
                all.iter().take(MOST_EACH).map(line).collect()
            }
            Some(_) => Vec::new(),
        }
    });
    all.take(MOST_LINES).collect()
}

/// The controls that the open menu has buttons for.
pub fn choices(game: &Game, w: &World) -> Vec<usize> {
    lines(game, w).iter().filter(|l| l.0.menu.is_some()).filter_map(|l| l.0.button).collect()
}

/// A line of the HUD, and its box in pixels: left, top, width and height. What is in it begins at `from`.
struct Line<'a> {
    hud: &'a Hud,
    text: String,
    /// How many of its list are not there, because the screen is too small for them.
    more: usize,
    from: f32,
    at: [f32; 4],
}

/// Where each line of the HUD is. Lines without anything to see are not there.
fn places<'a>(game: &'a Game, w: &World, size: (u32, u32), caption: bool) -> Vec<Line<'a>> {
    let flat = Flat::new(size);
    let (wide, high, d) = (size.0 as f32, size.1 as f32, flat.dot);
    let edge = 4.0 * d;
    // A caption has the lowest line for itself.
    let floor = if caption { high - 13.0 * d } else { high };
    let full = lines(game, w).into_iter().filter(|(h, t)| !t.trim().is_empty() || h.bar.is_some() || h.picture.is_some());
    let mut all: Vec<Line> = full
        .map(|(hud, text)| {
            let gap = if text.is_empty() { 0.0 } else { PAD * d };
            let (picture, tall) = hud.picture.as_ref().map_or((0.0, 0.0), |p| (p.0.wide * p.1 * d + gap, (p.1 + 4.0) * d));
            let long = flat.width(&text) + 2.0 * (PAD + spare(hud, size)) * d + hud.bar.map_or(0.0, |_| BAR * d + gap);
            let high = if hud.button.is_some() { (BUTTON + 2.0 * spare(hud, size)) * d } else { BOX * d };
            Line { hud, text, more: 0, from: (PAD + spare(hud, size)) * d, at: [0.0, 0.0, long + picture, high.max(tall)] }
        })
        .collect();
    // A list that is too long for the screen ends with how many more there are, so that it pushes nothing else out.
    while let Some(last) = {
        let same = |i: &usize, j: &usize| std::ptr::eq(all[*i].hud, all[*j].hud);
        let room = |at: &str| all.iter().filter(|l| l.hud.at == at).map(|l| l.at[3] + 2.0 * d).sum::<f32>() + 20.0 * d <= floor;
        // The longest gives first, and keeps one line.
        let long = |i: &usize| (0..all.len()).filter(|j| same(i, j)).count();
        let lists = (0..all.len()).filter(|i| all[*i].hud.each.is_some() && long(i) > 1 && !room(&all[*i].hud.at));
        lists.max_by_key(|i| (long(i), *i))
    } {
        let more = all.remove(last).more + 1;
        let (text, before) = (format!("... {} more", more + 1), &mut all[last - 1]);
        before.at[2] += flat.width(&text) - flat.width(&before.text);
        (before.text, before.more) = (text, more);
    }
    // The buttons of a menu are all as wide.
    let widest = all.iter().filter(|l| l.hud.menu.is_some()).map(|l| l.at[2]).fold(0.0, f32::max);
    for l in all.iter_mut().filter(|l| l.hud.menu.is_some()) {
        l.from += (widest - l.at[2]) / 2.0;
        l.at[2] = widest;
    }
    // Lines in the same place go below each other.
    let below = |before: &[Line], at: &str| -> f32 { before.iter().filter(|l| l.hud.at == at).map(|l| l.at[3] + 2.0 * d).sum() };
    for i in 0..all.len() {
        let (at, [_, _, long, tall]) = (all[i].hud.at.as_str(), all[i].at);
        let x = match at {
            a if a.ends_with("left") => edge,
            a if a.ends_with("right") => wide - edge - long,
            _ => (wide - long) / 2.0,
        };
        let whole = below(&all, at) - 2.0 * d;
        let y = match at {
            a if a.starts_with("top") => edge,
            a if a.starts_with("bottom") => floor - edge - whole,
            _ => (high - whole) / 2.0,
        };
        all[i].at = [x.round(), (y + below(&all[..i], at)).round(), long.round(), tall];
    }
    // On a narrow screen, those in the middle make room for those at the sides.
    for (at, way) in [("top", 1.0), ("bottom", -1.0)] {
        let sides: Vec<[f32; 4]> = all.iter().filter(|l| l.hud.at.starts_with(at) && l.hud.at != at).map(|l| l.at).collect();
        let hits =
            |[x, y, w, h]: [f32; 4]| sides.iter().any(|s| x < s[0] + s[2] && s[0] < x + w && y < s[1] + s[3] && s[1] < y + h);
        while let Some(size) = all.iter().filter(|l| l.hud.at == at).find(|l| hits(l.at)).map(|l| l.at[3]) {
            all.iter_mut().filter(|l| l.hud.at == at).for_each(|l| l.at[1] += way * size);
        }
    }
    all
}

/// The way from the eye through a pixel.
pub(crate) fn through(eye: Vec3, target: Vec3, size: (u32, u32), (x, y): (f32, f32)) -> Vec3 {
    let back = view(eye, target, size).inverse();
    let on_screen = Vec3::new(x / size.0 as f32 * 2.0 - 1.0, 1.0 - y / size.1 as f32 * 2.0, 0.5);
    (back.project_point3(on_screen) - eye).normalize_or(Vec3::NEG_Y)
}

/// The thing at a pixel: the first solid one, or what has no body, or is a trigger, in front of it.
pub fn thing_at(
    game: &Game,
    shapes: &crate::sim::Shapes,
    w: &World,
    look: (usize, Option<[f32; 2]>),
    at: ((f32, f32), (u32, u32)),
) -> Option<usize> {
    let (eye, target) = camera(game, w, look.0, look.1);
    let way = through(eye, target, at.1, at.0) * 2000.0;
    let solid = w.first_on(game, shapes, eye, way, None);
    let (sizes, ray) = (sizes(game), Ray::new(eye, way));
    let soft =
        w.things.iter().enumerate().filter(|(_, t)| t.alive && matches!(game.kinds[t.kind].body, Body::None | Body::Trigger));
    let soft = soft.filter_map(|(i, t)| {
        let size = sizes[t.kind].max(Vec3::splat(0.15));
        // What surrounds the eye is not meant.
        Aabb::from_half_extents(Vec3::ZERO, size).cast_ray(&t.pose(), &ray, 1.0, true).filter(|p| *p > 0.0).map(|p| (i, p))
    });
    soft.chain(solid).min_by(|a, b| a.1.total_cmp(&b.1)).map(|h| h.0)
}

/// Where a player points whose pointer is at this pixel, when the camera does not turn with the player.
pub fn pointed(game: &Game, shapes: &crate::sim::Shapes, w: &World, size: (u32, u32), (x, y): (f32, f32), player: usize) -> Aim {
    let (eye, target) = camera(game, w, player, None);
    let way = through(eye, target, size, (x, y)) * 2000.0;
    if let Some((_, part)) = w.first_on(game, shapes, eye, way, None) {
        return Aim::place((eye + way * part).into());
    }
    // Beside everything: as high as the player is.
    let high = w.followed(game, player).or_else(|| w.player(game)).map_or(0.0, |t| t.at[1]);
    let part = Some((high - eye.y) / way.y).filter(|p| (0.0..1.0).contains(p)).unwrap_or(0.05);
    Aim::place((eye + way * part).into())
}

/// The control whose button is at this pixel.
pub fn button_at(game: &Game, w: &World, size: (u32, u32), (x, y): (f32, f32)) -> Option<usize> {
    let hit = |[left, top, wide, high]: [f32; 4]| (left..left + wide).contains(&x) && (top..top + high).contains(&y);
    // What lies over others is last.
    places(game, w, size, false).iter().rev().filter(|l| hit(l.at)).find_map(|l| l.hud.button)
}

/// Everything flat that lies over the game.
fn over(game: &Game, w: &World, target: Vec3, view: Mat4, size: (u32, u32), extra: &Extra) -> Flat {
    let mut flat = Flat::new(size);
    let (wide, high, d) = (size.0 as f32, size.1 as f32, flat.dot);
    if extra.labels {
        labels(game, w.things.iter().filter(|t| t.alive).collect(), target, view, (wide, high), &mut flat);
    }
    if let Some(t) = extra.marked.and_then(|i| w.things.get(i)).filter(|_| !extra.labels) {
        labels(game, vec![t], target, view, (wide, high), &mut flat);
    }
    let edge = 5.0 * d;
    if let Some(edit) = &extra.edit {
        let some = edit.chosen.iter().filter_map(|i| w.things.get(*i)).filter(|_| !extra.labels);
        labels(game, some.collect(), target, view, (wide, high), &mut flat);
        let lines: Vec<String> =
            edit.lines.iter().flat_map(|l| wrap(l, ((wide - 2.0 * edge) / flat.width("n")) as usize)).collect();
        for (i, line) in lines.iter().rev().enumerate() {
            flat.plate(edge, high - edge - 7.0 * d - i as f32 * (HIGH + 1.0) * d, line, WHITE);
        }
        return flat;
    }
    let all = places(game, w, size, !extra.caption.is_empty());
    let first = all.iter().position(|l| l.hud.menu.is_some());
    for (i, l) in all.iter().enumerate() {
        if flat.rects.len() > MOST_RECTS {
            break;
        }
        let (h, [x, y, long, tall]) = (l.hud, l.at);
        if first == Some(i) {
            let (more, last) = (8.0 * d, all[all.len() - 1].at);
            let at = [x - more, y - more, long + 2.0 * more, last[1] + last[3] - y + 2.0 * more];
            if w.menu.is_some_and(|m| m.1) {
                flat.rect(0.0, 0.0, wide, high, [0.01, 0.01, 0.03, 0.35]);
            }
            flat.round(at, 8.0 * d, [0.03, 0.035, 0.08, 0.9]);
            flat.frame(at, 8.0 * d, [1.0, 1.0, 1.0, 0.3]);
        }
        let color = seen(h.color);
        let [r, g, b, _] = color;
        // A menu is a box already.
        if h.menu.is_none() || h.button.is_some() {
            let light = h.menu.is_some() && h.button.is_some() && extra.chosen == h.button;
            flat.round([x, y, long, tall], 4.0 * d, if light { [r * 0.4, g * 0.4, b * 0.4, 1.0] } else { DARK });
            flat.frame([x, y, long, tall], 4.0 * d, [r, g, b, if h.button.is_some() { 0.9 } else { 0.28 }]);
        }
        let mut from = x + l.from;
        if let Some((icon, size)) = &h.picture {
            let (size, top) = (size * d, y + (tall - size * d) / 2.0);
            for ([a, b, c, e], color) in &icon.boxes {
                // Each ends on the pixel where the next one begins.
                let [a, b, c, e] = [from + a * size, top + b * size, from + c * size, top + e * size].map(f32::round);
                flat.rect(a, b, c - a, e - b, *color);
            }
            from += icon.wide * size + PAD * d;
        }
        flat.text(from, y + (tall - 7.0 * d) / 2.0, &l.text, color);
        if let Some((field, of)) = h.bar {
            let now = match w.game[field] {
                Value::Int(n) => n as f32,
                Value::Float(n) => n as f32,
                _ => 0.0,
            };
            let (x, y, full) =
                (x + long - (PAD + spare(h, size) + BAR) * d, y + (tall - 6.0 * d) / 2.0, (now / of).clamp(0.0, 1.0));
            flat.round([x, y, BAR * d, 6.0 * d], 3.0 * d, [1.0, 1.0, 1.0, 0.18]);
            // Red when little is left.
            let color = if full > 0.3 { color } else { [1.0, 0.35, 0.25, 1.0] };
            if full > 0.0 {
                flat.round([x, y, (BAR * full).max(6.0) * d, 6.0 * d], 3.0 * d, color);
            }
        }
    }
    let playing = w.over.is_none() && !extra.paused && w.show.shot(extra.player, w.tick).is_none();
    if game.aims && game.look.view != View::Fixed && playing && w.followed(game, extra.player).is_some() {
        // What is in the middle is what the player points at.
        for [x, y] in
            [[wide, high], [wide + 9.0 * d, high], [wide - 9.0 * d, high], [wide, high + 9.0 * d], [wide, high - 9.0 * d]]
        {
            let at = |n: f32| (n / 2.0 - d / 2.0).round();
            flat.rect(at(x) - 1.0, at(y) - 1.0, d + 2.0, d + 2.0, [0.0, 0.0, 0.0, 0.35]);
            flat.rect(at(x), at(y), d, d, [1.0, 1.0, 1.0, 0.9]);
        }
    }
    if !extra.labels {
        end(game, w, size, extra, &mut flat);
    }
    let fits = ((wide - 2.0 * edge) / flat.width("n")) as usize;
    for (i, line) in extra.caption.lines().flat_map(|l| wrap(l, fits)).rev().enumerate() {
        flat.plate(edge, high - edge - 7.0 * d - i as f32 * (HIGH + 1.0) * d, &line, WHITE);
    }
    if !extra.alarm.is_empty() {
        let lines = wrap(&extra.alarm, ((wide - 2.0 * edge) / flat.width(" ")) as usize);
        flat.rect(0.0, 0.0, wide, 2.0 * edge + lines.len() as f32 * HIGH * d, [0.35, 0.02, 0.02, 0.92]);
        for (i, line) in lines.iter().enumerate() {
            flat.text(edge, edge + i as f32 * HIGH * d, line, WHITE);
        }
    }
    flat
}

/// The color of a text as it is on the screen.
fn seen(color: u32) -> [f32; 4] {
    let part = |by: u32| (color >> by & 255) as f32 / 255.0;
    [part(16), part(8), part(0), 1.0]
}

/// Over the game when it is over or stands still: what happened, and how to go on.
fn end(game: &Game, w: &World, size: (u32, u32), extra: &Extra, flat: &mut Flat) {
    let (wide, high) = (size.0 as f32, size.1 as f32);
    let words = |text: &str| fill(text, &game.fields, &w.game);
    let (title, more, color) = match &w.over {
        _ if extra.paused => ("Paused".to_string(), String::new(), WHITE),
        None => return,
        Some(Over::Won) => (words(&game.end[0]), words(&w.show.said), [1.0, 0.84, 0.45, 1.0]),
        Some(Over::Lost(why)) => (words(&game.end[1]), words(why), [0.66, 0.74, 1.0, 1.0]),
    };
    let key = if game.uses("Enter") { "F5" } else { "Enter" };
    let hint = match (extra.paused, extra.touch) {
        (true, true) => "Tap to go on".to_string(),
        (true, false) => "Press any key of the game to go on".to_string(),
        (false, true) => "Tap to play again".to_string(),
        (false, false) => format!("Press {key} to play again"),
    };
    let small = flat.dot;
    let most = wide * 0.8;
    // The title is as large as fits.
    let large = (small * 2.2).min(small * most / flat.width(&title).max(1.0));
    flat.dot = small * 1.25;
    let texts = [more, extra.note.clone()];
    let lines: Vec<String> =
        texts.iter().filter(|t| !t.trim().is_empty()).flat_map(|t| wrap(t, (most / flat.width("n")) as usize)).collect();
    let longest = lines.iter().map(|l| flat.width(l)).fold(0.0, f32::max);
    let (step, pill) = (HIGH * flat.dot, 15.0 * small);
    let all = 7.0 * large + 4.0 * small + lines.len() as f32 * step + 3.0 * small + pill;
    flat.rect(0.0, 0.0, wide, high, [0.01, 0.01, 0.03, 0.2]);
    flat.dot = large;
    let title_wide = flat.width(&title);
    flat.dot = small;
    let long = flat.width(&hint) + 16.0 * small;
    // The camera looks at who has won, so the panel stays above the middle, below what the game shows at the top.
    let (side, edge) = (14.0 * small, 8.0 * small);
    let panel = title_wide.max(longest).max(long) + 2.0 * side;
    let (left, right) = ((wide - panel) / 2.0, (wide + panel) / 2.0);
    let placed = places(game, w, size, false);
    let above = placed.iter().filter(|l| l.hud.at.starts_with("top")).map(|l| l.at);
    let hits = above.filter(|p| p[0] < right && left < p[0] + p[2]);
    let top = hits.map(|p| p[1] + p[3]).fold(0.0, f32::max) + 4.0 * small;
    let mut y = (top + edge).min((high - all) / 2.0).round();
    let at = [left.round(), y - edge, panel.round(), (all + 2.0 * edge).round()];
    flat.round(at, 8.0 * small, [0.03, 0.035, 0.08, 0.9]);
    flat.frame(at, 8.0 * small, [color[0], color[1], color[2], 0.45]);
    let line = |flat: &mut Flat, dot: f32, y: f32, text: &str, color| {
        flat.dot = dot;
        flat.text((wide - flat.width(text)) / 2.0, y, text, color);
    };
    line(flat, large, y, &title, color);
    y += 7.0 * large + 4.0 * small;
    for text in &lines {
        line(flat, small * 1.25, y, text, WHITE);
        y += step;
    }
    y += 3.0 * small;
    flat.dot = small;
    let at = [((wide - long) / 2.0).round(), y, long, pill];
    flat.round(at, 6.0 * small, DARK);
    flat.frame(at, 6.0 * small, [color[0], color[1], color[2], 0.8]);
    line(flat, small, y + (pill - 7.0 * small) / 2.0, &hint, WHITE);
}

/// A box around each thing on the screen, with the same names as in the description of the world.
fn labels(game: &Game, mut all: Vec<&Thing>, target: Vec3, view: Mat4, (wide, high): (f32, f32), flat: &mut Flat) {
    let sizes = sizes(game);
    if all.len() > MOST_LABELS {
        all.sort_by(|a, b| {
            let far = |at: [f32; 3]| (Vec3::from(at) - target).length_squared();
            far(a.at).total_cmp(&far(b.at)).then(a.id.cmp(&b.id))
        });
        all.truncate(MOST_LABELS);
    }
    for t in all {
        let (kind, size) = (&game.kinds[t.kind], sizes[t.kind]);
        let pose = t.pose();
        let corners: Vec<_> = (0..8)
            .map(|i| size * Vec3::new([-1.0, 1.0][i & 1], [-1.0, 1.0][i >> 1 & 1], [-1.0, 1.0][i >> 2]))
            .map(|c| view * (pose.rotation * c + pose.translation).extend(1.0))
            .collect();
        // What is behind the camera has no place on the screen, so edges that go there are cut off in front of it.
        let edges = (0..8).flat_map(|a| [1, 2, 4].map(|b| (corners[a], corners[a ^ b])));
        let seen: Vec<Vec4> = edges
            .filter(|(a, b)| a.w.max(b.w) > 0.05)
            .map(|(a, b)| if a.w > 0.05 { a } else { a.lerp(b, (0.05 - a.w) / (b.w - a.w)) })
            .collect();
        if seen.is_empty() {
            continue;
        }
        let on_screen = |c: &Vec4| ((c.x / c.w * 0.5 + 0.5) * wide, (0.5 - c.y / c.w * 0.5) * high);
        let (mut left, mut top, mut right, mut bottom) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for (x, y) in seen.iter().map(on_screen) {
            (left, right) = (left.min(x), right.max(x));
            (top, bottom) = (top.min(y), bottom.max(y));
        }
        if right < 0.0 || left > wide || bottom < 0.0 || top > high {
            continue;
        }
        // Just outside the picture is far enough.
        let out = 2.0 * flat.dot;
        (left, right) = (left.max(-out), right.min(wide + out));
        (top, bottom) = (top.max(-out), bottom.min(high + out));
        let color = match kind.body {
            Body::None => [0.8, 0.8, 0.8, 1.0],
            Body::Trigger => [1.0, 0.85, 0.2, 1.0],
            Body::Fixed => [0.45, 0.75, 1.0, 1.0],
            Body::Moving | Body::Dynamic | Body::Soft => [1.0, 0.55, 0.9, 1.0],
            Body::Character => [0.4, 1.0, 0.5, 1.0],
        };
        flat.frame([left, top, right - left, bottom - top], 0.0, color);
        let line = 11.0 * flat.dot;
        flat.plate(left.max(2.0 * flat.dot), (top - line).clamp(2.0 * flat.dot, high - line), &kind.name, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::Keys;
    use crate::sim::Sim;
    use std::rc::Rc;

    /// As the shader finds them: the lights in the list for a place.
    fn listed(each: f32, all: &[[u8; 4]], at: [f32; 3]) -> Vec<usize> {
        let [x, y, z] = [0, 1, 2].map(|k| (at[k] * each).floor() as i32 as usize & (CELL[k] - 1));
        let [low, high, many, _] = all[x + y * 32 + z * 256].map(usize::from);
        (0..many).map(|n| all[low + high * 256 + n / 4][n % 4].into()).collect()
    }

    #[test]
    fn a_long_list_pushes_no_button_off_the_screen() {
        let json = r#"{ "smolengine": 1, "name": "T", "controls": { "leave": "Q" }, "game": { "all": [0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19] },
            "kinds": { "one": { "body": "none" } }, "levels": { "a": [{ "kind": "one", "at": [0, 0, 0] }] },
            "hud": [{ "text": "Bag", "menu": "bag" }, { "text": "n{each}", "each": "all", "menu": "bag" }, { "text": "Leave", "button": "leave", "menu": "bag" }] }"#;
        let game = Rc::new(Game::parse(json, r#"fn one_start(g, me) { menu("bag", true); }"#).unwrap());
        let s = Sim::new(&game, 1, 0).unwrap();
        s.step(Keys::default()).unwrap();
        for (size, some) in [((1280, 720), true), ((400, 300), true), ((1280, 4000), false)] {
            let all = places(&game, &s.world(), size, false);
            let (first, last) = (&all[0], &all[all.len() - 1]);
            assert!(first.at[1] > 0.0 && last.at[1] + last.at[3] < size.1 as f32 && last.text == "Leave", "{size:?}");
            let more = &all[all.len() - 2];
            assert_eq!(more.text, if some { format!("... {} more", 20 - (all.len() - 3)) } else { "n19".into() });
        }
    }

    #[test]
    fn every_place_knows_the_lights_that_reach_it() {
        let dice = |n: u32| (hash(&n.to_le_bytes()) >> 20 & 0xffff) as f32 / 65536.0;
        // A few, many small ones, large and small ones far apart, and so many large ones that not all lists fit.
        for (many, wide, reach) in [(3, 20.0, 9.0), (200, 60.0, 6.0), (90, 900.0, 100.0), (200, 150.0, 60.0), (200, 1e7, 0.01)] {
            let light = |n: u32| {
                let [x, y, z, r] = [0, 1, 2, 3].map(|k| dice(n * 4 + k));
                let way = Vec3::new(x - y, z - 0.5, y - z).normalize();
                let beam = if n.is_multiple_of(3) { 0.0 } else { dice(n + 77777) * 0.99 };
                let [x, y, z] = [(x - 0.5) * wide, (y - 0.5) * 20.0, (z - 0.5) * wide];
                [x, y, z, r * reach, 1.0, 1.0, 1.0, 0.0, way.x, way.y, way.z, beam]
            };
            let lights: Vec<[f32; 12]> = (0..many).map(light).collect();
            let (each, all) = cells(&lights);
            assert!(all.len() <= (CELLS.0 * CELLS.1) as usize && all.len().is_multiple_of(256), "{}", all.len());
            for (n, l) in lights.iter().enumerate() {
                for k in 0..40 {
                    let [x, y, z] = [0, 1, 2].map(|i| dice(n as u32 * 200 + k * 3 + i + 9999) * 2.0 - 1.0);
                    let way = Vec3::new(x, y, z).normalize();
                    if l[11] > 0.0 && way.dot(Vec3::new(l[8], l[9], l[10])) < l[11] {
                        continue;
                    }
                    let at = Vec3::new(l[0], l[1], l[2]) + way * l[3] * 0.999;
                    let mut found = listed(each, &all, at.into());
                    assert!(found.contains(&n), "light {n} of {many} is missing at {at}");
                    let all = found.len();
                    found.dedup();
                    assert!(found.len() == all, "none counts twice");
                }
            }
        }
        assert!(cells(&[]).1.is_empty());
    }

    /// What is left out because of hills is really behind them, whichever way one looks.
    #[test]
    fn only_what_is_behind_a_hill_is_hidden() {
        let dice = |n: u32| (hash(&n.to_le_bytes()) >> 20 & 0xffff) as f32 / 65536.0;
        let land = Land::new(&crate::land::parse("hills 2000 120 2000 5").unwrap(), None);
        let mut many = 0;
        for eye in 0..6 {
            let [x, z] = [0, 1].map(|k| (dice(eye * 2 + k) - 0.5) * 1000.0);
            let eye = Vec3::new(x, land.at(x, z).unwrap() + 2.0, z);
            let mut seen = Seen::new(eye, Mat4::IDENTITY, [Mat4::IDENTITY; 2], false);
            seen.behind(&land, Vec3::ZERO);
            for n in 0..2000 {
                let [x, z, r] = [0, 1, 2].map(|k| dice(n * 3 + k + 99));
                let (x, z, r) = ((x - 0.5) * 1900.0, (z - 0.5) * 1900.0, 1.0 + r * 5.0);
                let at = Vec3::new(x, land.at(x, z).unwrap(), z);
                if !seen.hidden(at, r) {
                    continue;
                }
                many += 1;
                let side = (at - eye).cross(Vec3::Y).normalize();
                for to in [at + Vec3::Y * r, at + side * r, at - side * r] {
                    let under = |k: i32| eye.lerp(to, k as f32 / 1000.0);
                    assert!((1..1000).map(under).any(|p| land.at(p.x, p.z).unwrap() > p.y), "{to} is seen from {eye}");
                }
            }
        }
        assert!(many > 3000, "{many}");
    }

    /// Who walks past more lamps than can shine sees none of them, and no shadow, come or go at once. From high above all are in view,
    /// and from near the ground sometimes more and sometimes fewer than can shine.
    #[test]
    fn lamps_fade_before_they_are_left_out() {
        let lamp = |i: i32| format!(r#", {{ "kind": "lamp", "at": [{}, 1, {}] }}"#, (i % 30 - 15) * 5, i / -30 * 5);
        for (camera, all_in_view) in [("[0, 300, 200]", true), ("[0, 9, 14]", false)] {
            let json = format!(
                r##"{{ "smolengine": 1, "name": "T", "look": {{ "camera": {camera}, "follow": "me" }},
                "kinds": {{ "me": {{ "body": "none" }}, "lamp": {{ "body": "none", "color": "#ffffff", "light": 9, "shadows": true }} }},
                "levels": {{ "a": [ {{ "kind": "me", "at": [0, 1, 0] }} {} ] }} }}"##,
                (0..if all_in_view { 600 } else { 390 }).map(lamp).collect::<String>()
            );
            let game = Rc::new(Game::parse(&json, "fn me_tick(g, me) { me.vx = 3.0; me.vz = -2.0; }").unwrap());
            let (sim, mut shapes) = (Sim::new(&game, 1, 0).unwrap(), Shapes::new(&game));
            // How bright each lamp is, and how much of its shadow there is, by where it stands.
            let mut see = || {
                sim.step(Keys::default()).unwrap();
                let g = Picture::new(&game, &mut shapes, &sim.world(), (320, 180), &Extra::default()).globals;
                let shade = |l: &[f32; 12]| if l[7] == 0.0 { 0.0 } else { 1.0 - l[7].fract() };
                let all =
                    g.lights[..g.sky[3] as usize].iter().map(|l| ([l[0], l[2]].map(|n| n.round() as i32), [l[4], shade(l)]));
                all.collect::<BTreeMap<_, _>>()
            };
            let mut before = see();
            let (mut least, mut most, mut full, mut free) = (1.0f32, 0.0f32, 0, 0);
            for tick in 0..900 {
                let now = see();
                *if now.len() == MOST_LIGHTS { &mut full } else { &mut free } += 1;
                for at in now.keys().chain(before.keys()) {
                    let [a, b] = [&before, &now].map(|all| all.get(at).copied());
                    // What is beside the view reaches nothing in it.
                    let (Some(a), Some(b)) = (if all_in_view { (a.or(Some([0.0; 2])), b.or(Some([0.0; 2]))) } else { (a, b) })
                    else {
                        continue;
                    };
                    assert!(
                        (a[0] - b[0]).abs() < 0.16 && (a[1] - b[1]).abs() < 0.25,
                        "{camera}, tick {tick}, {at:?}: {a:?} {b:?}"
                    );
                    (least, most) = (least.min(b[0]), most.max(b[0]));
                }
                before = now;
            }
            assert!(least < 0.1 && most == 1.0 && full > 9 && (free > 9) != all_in_view, "{least} {most} {full} {free}");
        }
    }
}
