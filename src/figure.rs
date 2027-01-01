//! Figures that move: the bones and movements of a `.glb` model, which of them a thing shows now, and how it stands then.
//! All of it is only to be seen. Rules cannot read it, and no world ends differently because of it.

use crate::mesh::Mesh;
use crate::model::{File, whole};
use crate::play::TICKS_PER_SECOND;
use rapier3d::glamx::{Mat3, Mat4, Quat, Vec3, Vec4};
use std::collections::{BTreeMap, HashMap, btree_map::Entry};
use std::rc::Rc;
use std::sync::Arc;

/// As many as one byte can name.
pub const MOST_BONES: usize = 256;
/// Movements in one file.
pub const MOST_MOVES: usize = 1000;
/// Kinds with movements in one game.
pub const MOST_KINDS: usize = 100;
/// All movements of a game together: their keys in the file, and their frames for every bone, part and track.
pub const ROOM: usize = 2_000_000;
const LONGEST: f32 = 60.0;
const FRAMES_PER_SECOND: f32 = 30.0;
const DT: f32 = 1.0 / TICKS_PER_SECOND as f32;
/// Ticks from one movement to the next.
const FADE: f32 = 10.0;

/// The movements that a thing shows by itself, and words in the names of movements that mean them, the best first.
pub const PLAIN: [(&str, &[&str]); 4] = [
    ("idle", &["idle", "stand", "standing", "survey", "rest", "breathing"]),
    ("walk", &["walk", "walking"]),
    ("run", &["run", "running", "jog", "jogging", "sprint", "gallop"]),
    ("air", &["jump", "jumping", "fall", "falling", "air", "hop"]),
];

/// A part of a model, after the one it hangs on.
pub struct Node {
    pub id: usize,
    pub parent: usize,
    pub own: Mat4,
}

/// What a model needs to move, and the file with its movements.
pub struct Bones {
    pub file: File,
    /// The first one holds all others and never moves.
    pub nodes: Vec<Node>,
    /// The node of each bone, and what brings a corner into its space.
    pub bones: Vec<(usize, Mat4)>,
    /// For each corner, four bones and how much each of them holds it, 255 in all.
    pub holds: Arc<Vec<[u8; 8]>>,
}

/// One movement: where every bone is in each of its frames.
#[derive(Debug)]
pub struct Clip {
    /// As the file calls it, or nothing if it has no name.
    pub name: String,
    /// Three rows of four numbers for each bone.
    frames: Vec<[Vec4; 3]>,
    bones: usize,
    pub seconds: f32,
    /// How far the feet carry it in a second, as large as it is in the file.
    speed: Option<f32>,
}

fn rows(m: Mat4) -> [Vec4; 3] {
    [m.row(0), m.row(1), m.row(2)]
}

/// Where a corner is when its bones stand like this.
fn bent(at: Vec3, hold: &[u8; 8], bones: &[[Vec4; 3]]) -> Vec3 {
    let part = |n: usize| {
        let b = bones[hold[n] as usize];
        Vec3::from(b.map(|row| row.dot(at.extend(1.0)))) * f32::from(hold[n + 4]) / 255.0
    };
    part(0) + part(1) + part(2) + part(3)
}

impl Bones {
    /// The names of all movements in the file.
    pub fn names(&self) -> Vec<String> {
        let all = self.file.json["animations"].as_array().into_iter().flatten().enumerate();
        all.map(|(i, a)| a["name"].as_str().map_or_else(|| format!("{i}"), |n| n.chars().take(60).collect())).collect()
    }

    /// Where the parts are, for these places of theirs.
    fn stand(&self, own: impl Fn(usize) -> Mat4) -> Vec<Mat4> {
        let mut all: Vec<Mat4> = Vec::with_capacity(self.nodes.len());
        for (i, n) in self.nodes.iter().enumerate() {
            let above = if i == 0 { Mat4::IDENTITY } else { all[n.parent] };
            all.push(above * own(i));
        }
        all
    }

    /// The model as it stands in the file, for one that does not move.
    pub fn still(&self, mut mesh: Mesh) -> Mesh {
        let all = self.stand(|i| self.nodes[i].own);
        let bones: Vec<_> = self.bones.iter().map(|(n, m)| rows(all[*n] * *m)).collect();
        for (v, hold) in mesh.vertices.iter_mut().zip(self.holds.iter()) {
            let (at, tip) = (Vec3::from(v.at), Vec3::from(v.at) + Vec3::from(v.normal));
            let now = bent(at, hold, &bones);
            (v.at, v.normal) = (now.to_array(), (bent(tip, hold, &bones) - now).normalize_or_zero().to_array());
        }
        mesh
    }

    /// Works one movement out. With `steps` it stays in its place, however far it goes in the file. `room` is what is left for all.
    pub fn clip(&self, which: usize, steps: bool, room: &mut usize) -> Result<Clip, String> {
        struct Track {
            node: usize,
            part: usize,
            jumps: bool,
            times: Rc<Vec<f32>>,
            values: Vec<Vec4>,
        }
        let j = &self.file.json;
        let broken = || "it is cut off or broken".to_string();
        // Before the work is done, because the file may come from a stranger.
        let mut take = |n: usize| {
            *room = room.checked_sub(n).ok_or("all movements together are too long")?;
            Ok::<_, String>(())
        };
        take(self.nodes.len())?;
        let known: HashMap<usize, usize> = self.nodes.iter().enumerate().skip(1).rev().map(|(i, n)| (n.id, i)).collect();
        let mut tracks = Vec::new();
        let mut clocks: BTreeMap<usize, Rc<Vec<f32>>> = BTreeMap::new();
        for c in j["animations"][which]["channels"].as_array().into_iter().flatten() {
            let Some(part) = ["translation", "rotation", "scale"].iter().position(|p| c["target"]["path"] == *p) else {
                continue;
            };
            let Some(node) = c["target"]["node"].as_u64().and_then(|id| known.get(&(id as usize))) else { continue };
            let s = &j["animations"][which]["samplers"][whole(&c["sampler"])];
            take(whole(&j["accessors"][whole(&s["output"])]["count"]).saturating_add(1))?;
            let clock = whole(&s["input"]);
            if let Entry::Vacant(new) = clocks.entry(clock) {
                take(whole(&j["accessors"][clock]["count"]))?;
                let times: Vec<f32> = self.file.numbers::<1>(&s["input"])?.iter().map(|t| t[0]).collect();
                if times.is_empty() || times.windows(2).any(|t| t[0] > t[1]) {
                    return Err(broken());
                }
                new.insert(Rc::new(times));
            }
            let times = clocks[&clock].clone();
            let mut values: Vec<Vec4> = if part == 1 {
                self.file.numbers::<4>(&s["output"])?.into_iter().map(Vec4::from).collect()
            } else {
                self.file.numbers::<3>(&s["output"])?.into_iter().map(|v| Vec3::from(v).extend(0.0)).collect()
            };
            if s["interpolation"] == "CUBICSPLINE" {
                // ponytail: straight lines between the keys, without their curves. Exporters set keys close to each other.
                values = values.into_iter().skip(1).step_by(3).collect();
            }
            if values.len() != times.len() {
                return Err(broken());
            }
            tracks.push(Track { node: *node, part, jumps: s["interpolation"] == "STEP", times, values });
        }
        let start = clocks.values().map(|t| t[0]).fold(f32::MAX, f32::min);
        let long = clocks.values().map(|t| t[t.len() - 1]).fold(start, f32::max) - start;
        if tracks.is_empty() {
            return Err("nothing that is drawn moves in it".into());
        }
        if long > LONGEST {
            return Err(format!("it takes {long:.0} seconds, and the limit is {LONGEST}"));
        }
        let count = (long * FRAMES_PER_SECOND).ceil() as usize + 1;
        take(count * (self.nodes.len() + self.bones.len() + tracks.len()))?;

        let usual: Vec<_> = self.nodes.iter().map(|n| n.own.to_scale_rotation_translation()).collect();
        // Where the bones are, for the feet below.
        let (mut frames, mut joints) = (Vec::with_capacity(count * self.bones.len()), Vec::<Vec3>::new());
        for i in 0..count {
            let now = start + long * i as f32 / (count - 1).max(1) as f32;
            let mut own = usual.clone();
            let mut moved = vec![false; own.len()];
            for t in &tracks {
                let after = t.times.partition_point(|at| *at <= now).min(t.times.len() - 1);
                let before = if t.times[after] <= now { after } else { after.saturating_sub(1) };
                let gap = t.times[after] - t.times[before];
                let part = if gap > 0.0 && !t.jumps { ((now - t.times[before]) / gap).clamp(0.0, 1.0) } else { 0.0 };
                let (a, b) = (t.values[before], t.values[after]);
                // The short way round.
                let b = if t.part == 1 && a.dot(b) < 0.0 { -b } else { b };
                let v = a.lerp(b, part);
                moved[t.node] = true;
                match t.part {
                    0 => own[t.node].2 = v.truncate(),
                    1 => own[t.node].1 = Quat::from_vec4(v.try_normalize().unwrap_or(Vec4::W)),
                    _ => own[t.node].0 = v.truncate(),
                }
            }
            let place = |n: usize| {
                let (scale, turn, at) = own[n];
                if moved[n] { Mat4::from_scale_rotation_translation(scale, turn, at) } else { self.nodes[n].own }
            };
            let all = self.stand(place);
            frames.extend(self.bones.iter().map(|(n, m)| rows(all[*n] * *m)));
            joints.extend(self.bones.iter().map(|(n, _)| all[*n].w_axis.truncate()));
        }
        let bones = self.bones.len();
        let name = j["animations"][which]["name"].as_str().unwrap_or_default().to_string();
        let mut clip = Clip { name, frames, bones, seconds: long.max(DT), speed: None };
        if steps {
            let middle = |i: usize| joints[i * bones..][..bones].iter().sum::<Vec3>() / bones as f32;
            let gone = (middle(count - 1) - middle(0)) * Vec3::new(1.0, 0.0, 1.0);
            for i in 0..count {
                let back = gone * i as f32 / (count - 1).max(1) as f32;
                joints[i * bones..][..bones].iter_mut().for_each(|j| *j -= back);
                for b in &mut clip.frames[i * bones..][..bones] {
                    b[0].w -= back.x;
                    b[2].w -= back.z;
                }
            }
            clip.speed = pace(&joints, bones).map(|far| far * (count - 1) as f32 / clip.seconds);
        }
        Ok(clip)
    }
}

/// How far a foot on the ground goes back from one frame to the next. That is how fast the whole figure has to go forward,
/// or its feet would slide.
fn pace(joints: &[Vec3], bones: usize) -> Option<f32> {
    let size = mesh_bounds(joints.iter().copied());
    // Many figures have a bone on the ground between their feet, which holds all others and stays where it is.
    let moves: Vec<usize> = (0..bones)
        .filter(|b| {
            let (from, to) = mesh_bounds(joints.iter().skip(*b).step_by(bones).copied());
            to.distance(from) > (size.1.y - size.0.y) * 0.1
        })
        .collect();
    let (low, high) = mesh_bounds(joints.chunks(bones).flat_map(|f| moves.iter().map(|b| f[*b])));
    let (low, high) = (low.y, high.y);
    let frames: Vec<&[Vec3]> = joints.chunks(bones).collect();
    let mut far: Vec<f32> = (frames.windows(2))
        .filter_map(|two| {
            let foot = *moves.iter().min_by(|a, b| two[0][**a].y.total_cmp(&two[0][**b].y))?;
            let way = two[1][foot] - two[0][foot];
            let far = way.x.hypot(way.z);
            // While a foot rolls over its heel or its toes, or is in the air, it goes up or down too.
            (two[0][foot].y - low <= (high - low) * 0.1 && way.y.abs() < far * 0.1).then_some(far)
        })
        .collect();
    far.sort_by(f32::total_cmp);
    let middle = *far.get(far.len() / 2)?;
    // Something that floats has no feet.
    (middle * FRAMES_PER_SECOND > (high - low) * 0.1).then_some(middle)
}

/// The words of a name like `Armature|Walk_Fwd` or `WalkForward`.
fn words(name: &str) -> Vec<String> {
    let (mut out, mut small) = (vec![String::new()], false);
    for c in name.rsplit('|').next().unwrap_or(name).chars() {
        if !c.is_alphabetic() || c.is_uppercase() && small {
            out.push(String::new());
        }
        if let (true, Some(last)) = (c.is_alphabetic(), out.last_mut()) {
            last.extend(c.to_lowercase());
        }
        small = c.is_lowercase();
    }
    out.retain(|w| !w.is_empty());
    out
}

/// Which movement is meant to be idle, walk, run and air, by their names.
pub fn guess(names: &[String]) -> [Option<usize>; 4] {
    let mut all = PLAIN.map(|(_, known)| {
        let fits = names.iter().enumerate().filter_map(|(i, name)| {
            let words = words(name);
            let at = words.iter().position(|w| known.contains(&w.as_str()))?;
            let rank = known.iter().position(|k| *k == words[at]);
            // `Idle_Loop` comes before `Crouch_Idle_Loop`, and `Jump_Loop` before `Jump_Land`.
            Some((at, rank, !words.iter().any(|w| w == "loop"), name.len(), i))
        });
        fits.min().map(|f| f.4)
    });
    if names.len() == 1 && all == [None; 4] {
        // A windmill, or a flag.
        all[0] = Some(0);
    }
    all
}

/// The movements of a kind.
#[derive(Clone, Debug)]
pub struct Figure {
    /// The name for rules, and the movement. The first is how it stands.
    pub moves: Vec<(String, Arc<Clip>)>,
    /// Those of `PLAIN`.
    plain: [Option<usize>; 4],
    pub holds: Arc<Vec<[u8; 8]>>,
    /// How much larger than in the file, the same for a corner as it is kept, and how far it is moved then.
    scale: f32,
    ratio: f32,
    by: Vec3,
}

impl Figure {
    /// Makes it as high as the shape, standing on its bottom. Its width does not count: arms can reach far.
    pub fn new(moves: Vec<(String, Arc<Clip>)>, bones: &Bones, mesh: &mut Mesh, shape: &Mesh) -> Result<Self, String> {
        let (low, high) = mesh_bounds(shape.vertices.iter().map(|v| Vec3::from(v.at)));
        let first = moves.first().map(|m| &m.1.frames[..bones.bones.len()]).ok_or("it has no movements")?;
        let (from, to) =
            mesh_bounds(mesh.vertices.iter().zip(bones.holds.iter()).map(|(v, hold)| bent(Vec3::from(v.at), hold, first)));
        let scale = (high.y - low.y) / (to.y - from.y);
        if !((to - from).is_finite() && to.y - from.y > 1e-6 && scale.is_finite() && scale > 0.0) {
            return Err("it has no size".into());
        }
        // Corners are kept about as large as they are seen, because patterns are as wide as they say.
        let [x, y, z] = first[0];
        let inner = Mat3::from_cols(x.truncate(), y.truncate(), z.truncate()).determinant().abs().cbrt();
        let inner = if inner.is_finite() && inner > 1e-9 { inner } else { 1.0 };
        mesh.vertices.iter_mut().for_each(|v| v.at = v.at.map(|a| a * scale * inner));
        let middle = (from + to) / 2.0;
        let by = Vec3::new((low.x + high.x) / 2.0, low.y, (low.z + high.z) / 2.0) - Vec3::new(middle.x, from.y, middle.z) * scale;
        let plain = PLAIN.map(|p| moves.iter().position(|m| m.0 == p.0));
        Ok(Self { moves, plain, holds: bones.holds.clone(), scale, ratio: 1.0 / inner, by })
    }

    pub fn bones(&self) -> usize {
        self.moves[0].1.bones
    }

    /// The speed at which a movement goes as in the file.
    fn pace(&self, which: usize) -> f32 {
        let usual = if self.plain[2] == Some(which) { 3.0 } else { 1.2 };
        self.moves[which].1.speed.map_or(usual, |s| s * self.scale)
    }

    fn loops(&self, which: usize) -> bool {
        // A jump ends in one pose. What is made for falling goes on.
        self.plain[..3].contains(&Some(which)) || self.plain[3] == Some(which) && self.moves[which].1.name.ends_with("Loop")
    }

    /// Twelve numbers for each bone, as the shaders want them.
    pub fn pose(&self, m: &Motion, now: u32, after: u32, out: &mut Vec<f32>) {
        // After the end of a game nobody walks on, but whoever falls still falls.
        let more = if m.act.is_some() || self.plain[0] == Some(m.now.0) { after as f32 * DT } else { 0.0 };
        let [a, b] = [(m.now.0, m.now.1 + more), m.was].map(|(which, time)| {
            // A game that was changed while it runs can have fewer movements.
            let which = which.min(self.moves.len() - 1);
            let clip = &self.moves[which].1;
            let time = if self.loops(which) && m.act.is_none() { time % clip.seconds } else { time.min(clip.seconds) };
            let count = clip.frames.len() / clip.bones;
            let at = time / clip.seconds * (count - 1) as f32;
            let from = (at as usize).min(count - 1);
            let [from, to] = [from, (from + 1).min(count - 1)].map(|n| &clip.frames[n * clip.bones..][..clip.bones]);
            (from, to, at.fract())
        });
        let old = 1.0 - (now.saturating_sub(m.since) as f32 / FADE).min(1.0);
        let old = if m.since == 0 { 0.0 } else { old * old * (3.0 - 2.0 * old) };
        for i in 0..self.bones() {
            for (row, by) in self.by.to_array().into_iter().enumerate() {
                let [new, before] = [&a, &b].map(|(from, to, part)| from[i][row].lerp(to[i][row], *part));
                let r = new.lerp(before, old);
                out.extend([r.x * self.ratio, r.y * self.ratio, r.z * self.ratio, r.w * self.scale + by]);
            }
        }
    }
}

fn mesh_bounds(all: impl Iterator<Item = Vec3>) -> (Vec3, Vec3) {
    all.fold((Vec3::MAX, Vec3::MIN), |(low, high), v| (low.min(v), high.max(v)))
}

/// Which movement a thing shows, and how far it is in it.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    now: (usize, f32),
    was: (usize, f32),
    /// The tick on which `now` began. 0: there was nothing before it.
    since: u32,
    /// A rule asked for it. True when it then stays as it ends.
    act: Option<bool>,
    /// Stands, and has no movement for that.
    frozen: bool,
    /// Degrees. It turns a moment later than the thing.
    pub face: f32,
    /// How fast a character really went over the ground in the last tick.
    pub speed: f32,
}

impl Motion {
    pub fn new(id: u32, turn: f32, figure: Option<&Figure>) -> Self {
        // Many of them must not all breathe at once.
        let time = figure.filter(|f| f.plain[0].is_some()).map_or(0.0, |f| (id as f32 * 0.618).fract() * f.moves[0].1.seconds);
        Self { now: (0, time), was: (0, 0.0), since: 0, act: None, frozen: false, face: turn, speed: 0.0 }
    }

    fn change(&mut self, to: usize, time: f32, tick: u32) {
        let gone = tick.saturating_sub(self.since);
        if self.since > 0 && gone < FADE as u32 && self.was.0 == to {
            // Back to where it just came from, as after a short press: the same way back, from where it is now.
            (self.was, self.now, self.since) = (self.now, self.was, tick.saturating_sub(FADE as u32 - gone).max(1));
            return;
        }
        // ponytail: a third movement within these ticks starts from the whole second one. Keep the last pose if that is ever seen.
        (self.was, self.now, self.since) = (self.now, (to, time), tick.max(1));
    }

    /// Plays a movement once. The same one goes on if it is under way.
    pub fn act(&mut self, figure: &Figure, which: usize, stay: bool, tick: u32) {
        let long = figure.moves[which].1.seconds;
        if self.act.is_none_or(|held| self.now.0 != which || self.now.1 >= long && !held) {
            (self.was, self.now, self.since) = (self.now, (which, 0.0), tick.max(1));
        }
        self.act = Some(stay);
    }

    /// One tick of a thing that goes this fast. `flies`: it has no ground below it, and then whether it goes up or down fast.
    pub fn step(&mut self, figure: &Figure, tick: u32, turn: f32, speed: f32, flies: Option<bool>) {
        let left = (turn - self.face + 540.0).rem_euclid(360.0) - 180.0;
        self.face = if left.abs() < 1.0 { turn } else { self.face + left * 0.3 };
        self.now.0 = self.now.0.min(figure.moves.len() - 1);
        if let Some(stay) = self.act {
            let long = figure.moves[self.now.0].1.seconds;
            if stay || self.now.1 < long {
                self.now.1 = (self.now.1 + DT).min(long);
                return;
            }
        }
        let [idle, walk, run, air] = figure.plain;
        let go = match (walk, run) {
            (Some(w), Some(r)) if speed * speed > figure.pace(w) * figure.pace(r) => Some(r),
            (w, r) => w.or(r),
        };
        // At the top of a jump it is slow for a moment.
        let air = air.filter(|a| flies.is_some_and(|fast| fast || self.act.is_none() && self.now.0 == *a));
        let (to, rate, frozen) = match (air, go.filter(|g| speed > figure.pace(*g) * 0.1)) {
            (Some(a), _) => (a, 1.0, false),
            (_, Some(g)) => (g, (speed / figure.pace(g)).min(3.0), false),
            _ => (idle.unwrap_or(0), 1.0, idle.is_none()),
        };
        let long = figure.moves[to].1.seconds;
        if self.act.take().is_some() || to != self.now.0 || frozen != self.frozen {
            // From one step into the next: the same foot stays in front.
            let steps = |which: usize| Some(which) == walk || Some(which) == run;
            let same = steps(to) && steps(self.now.0) && !self.frozen && !frozen;
            let time = if same { self.now.1 / figure.moves[self.now.0].1.seconds * long } else { 0.0 };
            self.change(to, time, tick);
            self.frozen = frozen;
        }
        if !frozen {
            let time = self.now.1 + DT * rate;
            self.now.1 = if figure.loops(to) { time % long } else { time.min(long) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movements_are_found_by_their_names() {
        let find = |names: &[&str]| {
            let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
            guess(&names).map(|g| g.map_or("", |i| names[i].split('|').next_back().unwrap_or("")).to_string())
        };
        let many = [
            "Crouch_Idle_Loop",
            "Idle_Loop",
            "Jog_Fwd_Loop",
            "Jump_Land",
            "Jump_Loop",
            "Sprint_Loop",
            "Walk_Formal_Loop",
            "Walk_Loop",
        ];
        assert_eq!(find(&many), ["Idle_Loop", "Walk_Loop", "Jog_Fwd_Loop", "Jump_Loop"]);
        assert_eq!(find(&["Survey", "Walk", "Run"]), ["Survey", "Walk", "Run", ""]);
        assert_eq!(find(&["Armature|WalkForward", "Armature|TPose"]), ["", "WalkForward", "", ""]);
        assert_eq!(find(&["Take 001"]), ["Take 001", "", "", ""]);
        assert_eq!(find(&["Hit", "Trunk", "Restart"]), ["", "", "", ""]);
    }
}
