//! Figures that move: the bones and movements of a `.glb` model, which of them a thing shows now, and how it stands then.
//! Nearly all of it is only to be seen: rules cannot read it, and no world ends differently because of it. Only how long a movement takes,
//! its `Move::events` and its `Move::root` reach the world.

use crate::mesh::Mesh;
use crate::model::{File, whole};
use crate::play::TICKS_PER_SECOND;
use crate::world::unknown;
use rapier3d::glamx::{Mat3, Mat4, Quat, Vec2, Vec3, Vec4};
use rapier3d::math::Pose;
use std::collections::{BTreeMap, HashMap, btree_map::Entry};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

#[path = "layers.rs"]
pub mod layers;

/// As many as one byte can name.
pub const MOST_BONES: usize = 256;
/// Movements in one file.
pub const MOST_MOVES: usize = 1000;
/// Other kinds that one carries.
pub const MOST_CARRIED: usize = 8;
/// Kinds with movements in one game.
pub const MOST_KINDS: usize = 100;
/// All movements of a game together: their keys in the file, and their frames for every bone, part and track.
pub const ROOM: usize = 2_000_000;
const LONGEST: f32 = 60.0;
const FRAMES_PER_SECOND: f32 = 30.0;
const DT: f32 = 1.0 / TICKS_PER_SECOND as f32;
/// How much of one movement gives way to the next in a tick.
const FADE: f32 = 0.1;
/// Movements between which one stance blends, and events in one movement.
pub const MOST_STEPS: usize = 24;
pub const MOST_EVENTS: usize = 32;

/// The movements that a thing shows by itself, and words in the names of movements that mean them, the best first.
pub const PLAIN: [(&str, &[&str]); 7] = [
    ("idle", &["idle", "stand", "standing", "survey", "rest", "breathing"]),
    ("walk", &["walk", "walking"]),
    ("run", &["run", "running", "jog", "jogging", "sprint", "gallop"]),
    ("air", &["jump", "jumping", "fall", "falling", "air", "hop"]),
    ("back", &["back", "backward", "backwards", "bwd"]),
    ("left", &["left", "l"]),
    ("right", &["right", "r"]),
];

/// Those of `PLAIN` that go over the ground.
pub fn steps(name: &str) -> bool {
    !["idle", "air"].contains(&name) && PLAIN.iter().any(|p| p.0 == name)
}

/// A part of a model, after the one it hangs on.
pub struct Node {
    pub id: usize,
    pub parent: usize,
    pub own: Mat4,
}

/// How a part stands, seen from the one that it hangs on.
#[derive(Clone, Copy, Debug)]
struct Stand {
    size: Vec3,
    turn: Quat,
    at: Vec3,
}

impl Stand {
    fn new(m: Mat4) -> Self {
        let (size, turn, at) = m.to_scale_rotation_translation();
        // What has no size has no direction either.
        Self { size, turn: if turn.is_finite() { turn } else { Quat::IDENTITY }, at }
    }

    fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.size, self.turn, self.at)
    }

    /// Something between the two.
    fn toward(&self, to: &Self, part: f32) -> Self {
        Self { size: self.size.lerp(to.size, part), turn: self.turn.lerp(to.turn, part), at: self.at.lerp(to.at, part) }
    }
}

/// A part that can move.
#[derive(Clone, Debug)]
struct Joint {
    called: String,
    /// The words of its name.
    name: Vec<String>,
    parent: usize,
    /// What hangs on it comes right after it, up to this one.
    end: usize,
    /// From the one that it hangs on to where it begins: parts that never move.
    from: Mat4,
    rest: Stand,
}

/// The parts of a model that can move, and which of them are what. Each comes after the one that it hangs on.
#[derive(Clone, Debug, Default)]
pub struct Rig {
    joints: Vec<Joint>,
    /// The hip, the knee and the foot of each leg.
    legs: Vec<[usize; 3]>,
    /// The shoulder, the elbow and the hand of the right arm and of the left one.
    arms: [Option<[usize; 3]>; 2],
    head: Option<usize>,
    /// Where the body above the legs begins, and what holds the head and the arms.
    waist: Option<usize>,
    chest: Option<usize>,
}

/// What a model needs to move, and the file with its movements.
pub struct Bones {
    pub file: File,
    pub rig: Arc<Rig>,
    /// For each part of the file, by its number, which one that can move it is.
    pub known: HashMap<usize, usize>,
    /// The joint of each bone, and what brings a corner into its space.
    pub bones: Vec<(usize, Mat4)>,
    /// For each corner, four bones and how much each of them holds it, 255 in all.
    pub holds: Arc<Vec<[u8; 8]>>,
    pub faces: Faces,
}

/// Other forms of a model, like a smile, each of which can be seen a little or wholly.
#[derive(Clone, Debug, Default)]
pub struct Faces {
    pub names: Vec<String>,
    /// How much is seen of each when nothing moves it.
    pub rest: Vec<f32>,
    /// How far one of them moves a corner, and how its normal changes. In between stands which one it is, from 1, and below 0 for
    /// the last one of this corner.
    pub list: Vec<[f32; 8]>,
    /// Why it has none, although the file has some.
    pub lost: Option<String>,
}

/// One movement: how every joint stands in each of its frames.
#[derive(Debug)]
pub struct Clip {
    /// As the file calls it, or nothing if it has no name.
    pub name: String,
    /// One after the other for each joint, and then the next frame.
    frames: Vec<Stand>,
    /// The faces that it moves, and how much is seen of each of them in each frame.
    faces: (Vec<usize>, Vec<f32>),
    pub seconds: f32,
    /// The legs are a part of it, as when somebody falls or sits down.
    pub whole: bool,
    /// How far the feet carry it in a second, as large as it is in the file.
    speed: Option<f32>,
    /// How often its first foot rises, and how much of a step is over when it begins.
    strides: f32,
    ahead: f32,
    /// How far its hips went until each frame, as large as in the file, if that was taken out of it.
    pub gone: Vec<Vec3>,
}

/// One that a kind can show.
#[derive(Clone, Debug)]
pub struct Move {
    /// The name for rules.
    pub name: String,
    pub clip: Arc<Clip>,
    /// Its legs must move too.
    pub whole: bool,
    /// After how many ticks which rules run.
    pub events: Vec<(u32, String)>,
    /// Where it carries who does it, until each tick, and whether that goes up or down too. Empty before `Figure::new`.
    pub root: Option<(Vec<[f32; 3]>, bool)>,
    /// How far it goes ahead in all, if that is not as in the file.
    pub far: Option<f32>,
    /// It goes over the others, instead of being the one that is seen.
    pub layer: Option<layers::Layer>,
}

/// What a thing shows by itself in one of its stances.
#[derive(Clone, Debug, Default)]
pub struct Set {
    /// Those of `PLAIN`.
    pub plain: [Option<usize>; 7],
    /// Instead of those that go over the ground: movements, and how fast to its left and ahead each of them is the right one.
    pub steps: Vec<(usize, [f32; 2])>,
}

/// What brings a file into the form in which a kind shows one of its movements.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Path {
    /// As it is.
    Stays,
    /// It goes over the ground at one speed, which is taken out of it.
    Steps,
    /// However its hips go is taken out of it, and moves the thing.
    Root,
}

impl Clip {
    /// Where the joints are, one frame after the other.
    pub fn places(&self, rig: &Rig) -> Vec<Mat4> {
        self.frames.chunks(rig.joints.len()).flat_map(|own| rig.stand(own)).collect()
    }

    /// How long it takes.
    pub fn ticks(&self) -> u32 {
        (self.seconds * TICKS_PER_SECOND as f32).ceil() as u32
    }

    /// The same for faces. Those that do not move in it stay as they are.
    fn mix_faces(&self, part: f32, all: &mut [f32], share: f32) {
        let (which, frames) = &self.faces;
        if which.is_empty() {
            return;
        }
        let last = frames.len() / which.len() - 1;
        let at = part.clamp(0.0, 1.0) * last as f32;
        let from = (at as usize).min(last);
        let [a, b] = [from, (from + 1).min(last)].map(|n| &frames[n * which.len()..]);
        for (i, n) in which.iter().enumerate() {
            let to = a[i] + (b[i] - a[i]) * (at - from as f32);
            all[*n] += (to - all[*n]) * share;
        }
    }

    /// Brings joints toward how they stand in it, each as much as `share` says. `part` is how much of it is over.
    fn mix(&self, part: f32, own: &mut [Stand], share: impl Fn(usize) -> f32) {
        let last = self.frames.len() / own.len() - 1;
        let at = part.clamp(0.0, 1.0) * last as f32;
        let from = (at as usize).min(last);
        let [a, b] = [from, (from + 1).min(last)].map(|n| &self.frames[n * own.len()..]);
        for (i, now) in own.iter_mut().enumerate() {
            let share = share(i);
            if share > 0.0 {
                *now = now.toward(&a[i].toward(&b[i], at - from as f32), share);
            }
        }
    }
}

fn place(m: &Mat4) -> Vec3 {
    m.w_axis.truncate()
}

/// Turns a joint and all that hang on it, around where it is.
fn turn(at: &mut [Mat4], part: Range<usize>, by: Quat) {
    let middle = place(&at[part.start]);
    turn_around(at, part, middle, by);
}

fn turn_around(at: &mut [Mat4], part: Range<usize>, middle: Vec3, by: Quat) {
    let m = Mat4::from_rotation_translation(by, middle - by * middle);
    at[part].iter_mut().for_each(|a| *a = m * *a);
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

impl Rig {
    /// Those of the parts of a file that can move, because a bone is there. Also says which of them each part is, or hangs on.
    pub fn new(nodes: &[Node], bones: &[usize], name: impl Fn(usize) -> String) -> (Self, Vec<usize>) {
        let (mut joints, mut which, mut between) = (Vec::<Joint>::new(), Vec::new(), Vec::new());
        let moves: std::collections::BTreeSet<usize> = bones.iter().copied().chain([0]).collect();
        for (i, n) in nodes.iter().enumerate() {
            let (parent, from) = if i == 0 { (0, Mat4::IDENTITY) } else { (which[n.parent], between[n.parent]) };
            if moves.contains(&i) {
                which.push(joints.len());
                between.push(Mat4::IDENTITY);
                let called = name(n.id);
                joints.push(Joint { name: words(&called), called, parent, end: 0, from, rest: Stand::new(n.own) });
            } else {
                which.push(parent);
                between.push(from * n.own);
            }
        }
        for i in (0..joints.len()).rev() {
            let (end, parent) = (joints[i].end.max(i + 1), joints[i].parent);
            joints[i].end = end;
            joints[parent].end = joints[parent].end.max(end);
        }
        let mut rig = Self { joints, ..Self::default() };
        // A leg can have more parts than two, with the same name.
        let above = |i: usize| {
            let mut at = rig.joints[i].parent;
            while at > 0 && rig.joints[at].name == rig.joints[rig.joints[at].parent].name {
                at = rig.joints[at].parent;
            }
            at
        };
        let legs = rig.named(&["foot", "ankle", "paw", "hoof"]).into_iter().map(|foot| [above(above(foot)), above(foot), foot]);
        let legs = legs.filter(|l| l[0] > 0).take(8).collect();
        let head = rig.named(&["head"]).first().copied();
        (rig.legs, rig.head) = (legs, head);
        let hand = rig.hand("r").or(rig.hand("l"));
        // The last one above `top` that does not hold `other` too.
        let below = |top: usize, other: usize| {
            let mut at = top;
            while !rig.part(rig.joints[at].parent).contains(&other) {
                at = rig.joints[at].parent;
            }
            at
        };
        let waist = head.or(hand).zip(rig.legs.first()).map(|(top, leg)| below(top, leg[2]));
        let chest = head.zip(hand).map(|(head, hand)| rig.joints[below(head, hand)].parent);
        (rig.waist, rig.chest) = (waist, chest);
        rig.arms = ["r", "l"].map(|side| {
            let hand = rig.hand(side)?;
            let above = |i: usize| rig.joints[i].parent;
            Some([above(above(hand)), above(hand), hand]).filter(|a| a[0] > 0)
        });
        (rig, which)
    }

    /// The joints with one of these words in their names, but not what hangs on them.
    fn named(&self, known: &[&str]) -> Vec<usize> {
        let (mut all, mut next) = (Vec::new(), 1);
        while let Some(j) = self.joints.get(next) {
            let has = |known: &[&str]| j.name.iter().any(|w| known.contains(&w.as_str()));
            let found = has(known) && !has(&["ik", "target", "pole"]);
            all.extend(found.then_some(next));
            next = if found { j.end } else { next + 1 };
        }
        all
    }

    /// The hand on one side: `l` or `r`.
    fn hand(&self, side: &str) -> Option<usize> {
        let on =
            |i: &usize| self.joints[*i].name.iter().any(|w| w.starts_with(side) && [side, "left", "right"].contains(&w.as_str()));
        self.named(&["hand", "wrist"]).into_iter().find(on)
    }

    /// Where something can be carried: `hand`, `left hand`, `head`, `back`, or a bone as the file calls it.
    fn spot(&self, name: &str) -> Option<usize> {
        match name {
            "hand" => self.hand("r"),
            "left hand" => self.hand("l"),
            "head" => self.head,
            "back" => self.chest,
            _ => self.joints.iter().skip(1).position(|j| j.called == name).map(|i| i + 1),
        }
    }

    /// A joint and all that hang on it.
    fn part(&self, i: usize) -> Range<usize> {
        i..self.joints[i].end
    }

    /// Where the joints are when they stand like this.
    fn stand(&self, own: &[Stand]) -> Vec<Mat4> {
        let mut all: Vec<Mat4> = Vec::with_capacity(own.len());
        for (i, (j, own)) in self.joints.iter().zip(own).enumerate() {
            all.push(if i == 0 { own.matrix() } else { all[j.parent] * j.from * own.matrix() });
        }
        all
    }

    fn rest(&self) -> Vec<Stand> {
        self.joints.iter().map(|j| j.rest).collect()
    }

    /// Whether the hips come close to the height of the feet or go far, so that it means nothing without the legs.
    fn whole(&self, joints: &[Vec3]) -> bool {
        let Some((waist, leg)) = self.waist.zip(self.legs.first()) else { return true };
        let (hips, foot, many) = (self.joints[waist].parent, leg[2], self.joints.len());
        let all = self.stand(&self.rest());
        let high = place(&all[hips]).y - place(&all[foot]).y;
        let (low, far) = mesh_bounds(joints.chunks(many).map(|f| f[hips] - Vec3::Y * f[foot].y));
        low.y < high * 0.3 || (far - low).with_y(0.0).length() > high
    }

    /// Where the hips go in a movement, seen from its first frame. Up and down only if it ends higher or lower than it began,
    /// and then without what they bob: who rolls goes down and comes up again, which is not a way.
    fn goes(&self, joints: &[Vec3], hips: usize) -> Vec<Vec3> {
        let many = self.joints.len();
        let way: Vec<Vec3> = joints.chunks(many).map(|f| f[hips] - joints[hips]).collect();
        let last = way.last().map_or(0.0, |w| w.y);
        let (low, high) = mesh_bounds(joints[..many].iter().copied());
        let climbs = last.abs() > (high.y - low.y) * 0.1;
        let mut most = 0.0_f32;
        let one = |w: &Vec3| {
            most = most.max((w.y / last).min(1.0));
            w.with_y(if climbs { most * last } else { 0.0 })
        };
        way.iter().map(one).collect()
    }
}

impl Bones {
    /// The names of all movements in the file.
    pub fn names(&self) -> Vec<String> {
        let all = self.file.json["animations"].as_array().into_iter().flatten().enumerate();
        all.map(|(i, a)| a["name"].as_str().map_or_else(|| format!("{i}"), |n| n.chars().take(60).collect())).collect()
    }

    /// The model as it stands in the file, for one that does not move.
    pub fn still(&self, mut mesh: Mesh) -> Mesh {
        let all = self.rig.stand(&self.rig.rest());
        let bones: Vec<_> = self.bones.iter().map(|(n, m)| rows(all[*n] * *m)).collect();
        for (v, hold) in mesh.vertices.iter_mut().zip(self.holds.iter()) {
            let (at, tip) = (Vec3::from(v.at), Vec3::from(v.at) + Vec3::from(v.normal));
            let now = bent(at, hold, &bones);
            (v.at, v.normal) = (now.to_array(), (bent(tip, hold, &bones) - now).normalize_or_zero().to_array());
        }
        mesh
    }

    /// Works one movement out, for these bones or for those of another file. `room` is what is left for all.
    pub fn clip(&self, which: usize, path: Path, room: &mut usize, fit: Option<&Fit>) -> Result<Clip, String> {
        struct Track {
            joint: usize,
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
        let rig = fit.map_or(&self.rig, |f| &f.rig);
        let many = rig.joints.len();
        take(many + self.rig.joints.len())?;
        let mut tracks = Vec::new();
        let mut clocks: BTreeMap<usize, Rc<Vec<f32>>> = BTreeMap::new();
        for c in j["animations"][which]["channels"].as_array().into_iter().flatten() {
            // ponytail: only its own faces. Those of another file, by their names, when a library has some.
            let faces = c["target"]["path"] == "weights" && fit.is_none() && !self.faces.names.is_empty();
            let Some(part) =
                ["translation", "rotation", "scale"].iter().position(|p| c["target"]["path"] == *p).or(faces.then_some(3))
            else {
                continue;
            };
            let Some(joint) = c["target"]["node"].as_u64().and_then(|id| self.known.get(&(id as usize))) else { continue };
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
            let cubic = s["interpolation"] == "CUBICSPLINE";
            if part == 3 {
                let names = self.file.faces(whole(&j["nodes"][whole(&c["target"]["node"])]["mesh"]));
                take(names.len())?;
                let all = self.file.numbers::<1>(&s["output"])?;
                if all.len() != times.len() * names.len() * if cubic { 3 } else { 1 } {
                    return Err(broken());
                }
                for (i, name) in names.iter().enumerate() {
                    // Each key has the values of all of them one after the other, for curves between those for its two sides.
                    let at = |k: usize| all[if cubic { (k * 3 + 1) * names.len() } else { k * names.len() } + i][0];
                    let values = (0..times.len()).map(|k| Vec4::splat(at(k))).collect();
                    if let Some(joint) = self.faces.names.iter().position(|n| n == name) {
                        tracks.push(Track { joint, part, jumps: s["interpolation"] == "STEP", times: times.clone(), values });
                    }
                }
                continue;
            }
            let mut values: Vec<Vec4> = if part == 1 {
                self.file.numbers::<4>(&s["output"])?.into_iter().map(Vec4::from).collect()
            } else {
                self.file.numbers::<3>(&s["output"])?.into_iter().map(|v| Vec3::from(v).extend(0.0)).collect()
            };
            if cubic {
                // ponytail: straight lines between the keys, without their curves. Exporters set keys close to each other.
                values = values.into_iter().skip(1).step_by(3).collect();
            }
            if values.len() != times.len() {
                return Err(broken());
            }
            tracks.push(Track { joint: *joint, part, jumps: s["interpolation"] == "STEP", times, values });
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
        take(count * (many + tracks.len() + fit.map_or(0, |_| self.rig.joints.len())))?;

        let usual = self.rig.rest();
        let mut faces = (tracks.iter().filter(|t| t.part == 3).map(|t| t.joint).collect(), Vec::new());
        // Where the joints are, for the feet below.
        let (mut frames, mut joints) = (Vec::with_capacity(count * many), Vec::<Vec3>::new());
        for i in 0..count {
            let now = start + long * i as f32 / (count - 1).max(1) as f32;
            let mut own = usual.clone();
            for t in &tracks {
                let after = t.times.partition_point(|at| *at <= now).min(t.times.len() - 1);
                let before = if t.times[after] <= now { after } else { after.saturating_sub(1) };
                let gap = t.times[after] - t.times[before];
                let part = if gap > 0.0 && !t.jumps { ((now - t.times[before]) / gap).clamp(0.0, 1.0) } else { 0.0 };
                let (a, b) = (t.values[before], t.values[after]);
                // The short way round.
                let b = if t.part == 1 && a.dot(b) < 0.0 { -b } else { b };
                let v = a.lerp(b, part);
                if t.part == 3 {
                    faces.1.push(v.x);
                    continue;
                }
                let own = &mut own[t.joint];
                match t.part {
                    0 => own.at = v.truncate(),
                    1 => own.turn = Quat::from_vec4(v.try_normalize().unwrap_or(Vec4::W)),
                    _ => own.size = v.truncate(),
                }
            }
            if let Some(fit) = fit {
                own = fit.bring(&self.rig.stand(&own));
            }
            joints.extend(rig.stand(&own).iter().map(place));
            frames.extend(own);
        }
        let name = j["animations"][which]["name"].as_str().unwrap_or_default().to_string();
        let whole = rig.whole(&joints);
        let (seconds, gone) = (long.max(DT), Vec::new());
        let mut clip = Clip { name, frames, faces, seconds, whole, speed: None, strides: 1.0, ahead: 0.0, gone };
        if path == Path::Root {
            let hips = rig.legs.first().map_or(1, |l| rig.joints[l[0]].parent).min(many - 1);
            clip.gone = rig.goes(&joints, hips);
            clip.gone.iter().enumerate().for_each(|(i, gone)| clip.frames[i * many].at -= *gone);
        }
        if path == Path::Steps {
            let middle = |i: usize| joints[i * many..][..many].iter().sum::<Vec3>() / many as f32;
            let gone = (middle(count - 1) - middle(0)) * Vec3::new(1.0, 0.0, 1.0);
            for i in 0..count {
                let back = gone * i as f32 / (count - 1).max(1) as f32;
                joints[i * many..][..many].iter_mut().for_each(|j| *j -= back);
                clip.frames[i * many].at -= back;
            }
            clip.speed = pace(&joints, many).map(|far| far * (count - 1) as f32 / clip.seconds);
            if let [[.., a], [.., b], ..] = rig.legs[..] {
                // The wave that fits best to how much higher the first foot is than the second.
                let high = |i: usize| joints[i * many + a].y - joints[i * many + b].y;
                let wave = |n: f32| {
                    let turns = std::f32::consts::TAU * n / (count - 1).max(1) as f32;
                    (0..count - 1).map(|i| Vec2::from_angle(turns * i as f32) * high(i)).sum::<Vec2>()
                };
                let best = [1.0, 2.0, 3.0, 4.0].into_iter().max_by(|a, b| wave(*a).length().total_cmp(&wave(*b).length()));
                clip.strides = best.unwrap_or(1.0);
                clip.ahead = -wave(clip.strides).to_angle() / std::f32::consts::TAU;
            }
        }
        Ok(clip)
    }
}

/// The name of a bone without what programs write differently: `mixamorig:LeftArm`, `Arm.L` and `upperarm_l` are the same one.
fn bare(name: &str) -> String {
    const SAME: [(&str, &[&str]); 9] = [
        ("hips", &["hip", "pelvis"]),
        ("upleg", &["thigh", "upperleg"]),
        ("leg", &["shin", "calf", "lowerleg"]),
        ("foot", &["ankle"]),
        ("toe", &["toes", "ball", "toebase"]),
        ("shoulder", &["clavicle"]),
        ("arm", &["upperarm"]),
        ("forearm", &["fore", "lowerarm"]),
        ("hand", &["wrist"]),
    ];
    let own = name.rsplit([':', '|']).next().unwrap_or(name).to_lowercase();
    let (mut side, mut rest) = ("", String::new());
    for part in own.split(|c: char| !c.is_alphanumeric()) {
        match part {
            "l" | "left" => side = "l",
            "r" | "right" => side = "r",
            _ => rest += part.trim_start_matches('0'),
        }
    }
    let mut rest = rest.as_str();
    if let Some(own) = ["mixamorig", "bip", "ccbase"].iter().find_map(|p| rest.strip_prefix(p)) {
        rest = own.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    for (word, letter) in [("left", "l"), ("right", "r")] {
        if let Some(own) = rest.strip_prefix(word).or(rest.strip_suffix(word)) {
            (rest, side) = (own, letter);
        }
    }
    // `LeftHandIndex1` is `index_01_l`.
    let rest = rest.strip_prefix("hand").filter(|r| !r.is_empty()).unwrap_or(rest);
    let rest = SAME.iter().find(|s| s.1.contains(&rest)).map_or(rest, |s| s.0);
    if rest.is_empty() { String::new() } else { format!("{rest} {side}") }
}

/// How the bones of one file follow those of another, which has the movements. Turns come from there, and lengths stay.
#[derive(Clone, Debug)]
pub struct Fit {
    rig: Arc<Rig>,
    /// For each joint the one that it follows, and what comes between how the two are turned.
    pairs: Vec<Option<(usize, Quat)>>,
    /// What goes up, down and away: the hips here and there, where both are at rest, and how much larger this one is.
    hips: (usize, usize, Vec3, Vec3, f32),
}

impl Fit {
    /// Also says which bones stay as they are.
    pub fn new(rig: &Arc<Rig>, from: &Rig) -> Result<(Self, Vec<String>), String> {
        let names: HashMap<String, usize> =
            from.joints.iter().enumerate().skip(1).rev().map(|(i, j)| (bare(&j.called), i)).filter(|n| !n.0.is_empty()).collect();
        let mut found: Vec<Option<usize>> = rig.joints.iter().map(|j| names.get(&bare(&j.called)).copied()).collect();
        // What holds the head and the arms, and what holds the legs, can be found without a name.
        let holds = |r: &Rig| [r.chest, r.legs.first().map(|l| r.joints[l[0]].parent)];
        for (own, other) in holds(rig).into_iter().zip(holds(from)) {
            if let Some((own, other)) = own.zip(other).filter(|(own, _)| *own > 0 && found[*own].is_none()) {
                found[own] = Some(other);
            }
        }
        let (here, there) = (rig.stand(&rig.rest()), from.stand(&from.rest()));
        let Some(first) = found.iter().position(Option::is_some) else {
            let some = |r: &Rig| r.joints.iter().skip(1).take(6).map(|j| j.called.as_str()).collect::<Vec<_>>().join(", ");
            return Err(format!("no bone there has the name of one here: there are {}, and here {}", some(from), some(rig)));
        };
        // The next one above that follows another.
        let mut above = vec![0; found.len()];
        for (i, j) in rig.joints.iter().enumerate().skip(1) {
            above[i] = if found[j.parent].is_some() { j.parent } else { above[j.parent] };
        }
        let (mut pairs, mut fixes) = (vec![None; found.len()], vec![Quat::IDENTITY; found.len()]);
        for (i, there_i) in found.iter().enumerate().skip(1).filter_map(|(i, s)| Some((i, (*s)?))) {
            let mut next = rig.part(i).skip(1).filter(|n| found[*n].is_some() && above[*n] == i);
            let only = next.next().filter(|_| next.next().is_none());
            // One file may hold its arms out and the other down. The trunk and the soles are the same in both.
            let sole = rig.legs.iter().any(|l| rig.part(l[2]).contains(&i));
            if !sole && !rig.head.is_some_and(|head| rig.part(i).contains(&head)) {
                fixes[i] = fixes[above[i]];
                let way = |all: &[Mat4], a: usize, b: usize| (place(&all[b]) - place(&all[a])).try_normalize();
                let ways = only.and_then(|n| way(&here, i, n).zip(way(&there, there_i, found[n]?)));
                if let Some((own, other)) = ways {
                    fixes[i] = Quat::from_rotation_arc((fixes[i] * own).normalize(), other) * fixes[i];
                }
            }
            let (own, other) = (Stand::new(here[i]).turn, Stand::new(there[there_i]).turn);
            pairs[i] = Some((there_i, other.inverse() * fixes[i] * own));
        }
        let hips = rig.legs.first().map_or(first, |l| rig.joints[l[0]].parent);
        let (hips, other) = found[hips].map_or((first, found[first].unwrap_or(0)), |other| (hips, other));
        // As far as the feet are below it, or else as large as all of it.
        let high = |all: &[Mat4], hips: usize, foot: Option<usize>, some: &mut dyn Iterator<Item = usize>| {
            let (low, high) = mesh_bounds(some.map(|i| place(&all[i])));
            foot.map_or(high.y - low.y, |f| place(&all[hips]).y - place(&all[f]).y)
        };
        let foot = rig.legs.first().map(|l| l[2]).and_then(|f| Some((f, found[f]?)));
        let own = high(&here, hips, foot.map(|f| f.0), &mut (0..found.len()).filter(|i| found[*i].is_some()));
        let ratio = own / high(&there, other, foot.map(|f| f.1), &mut found.iter().copied().flatten());
        let ratio = if ratio.is_finite() && ratio > 0.0 { ratio } else { 1.0 };
        let lost = rig.joints.iter().zip(&found).skip(1).filter(|(_, f)| f.is_none()).map(|(j, _)| j.called.clone()).collect();
        let hips = (hips, other, place(&here[hips]), place(&there[other]), ratio);
        Ok((Self { rig: rig.clone(), pairs, hips }, lost))
    }

    /// How the joints stand when those of the other file are there.
    fn bring(&self, there: &[Mat4]) -> Vec<Stand> {
        let mut own = self.rig.rest();
        let mut all: Vec<Mat4> = Vec::with_capacity(own.len());
        for (i, (j, now)) in self.rig.joints.iter().zip(&mut own).enumerate() {
            let on = if i == 0 { Mat4::IDENTITY } else { all[j.parent] * j.from };
            if let Some((other, between)) = self.pairs[i] {
                now.turn = (Stand::new(on).turn.inverse() * Stand::new(there[other]).turn * between).normalize();
            }
            let (hips, other, here, was, ratio) = self.hips;
            if i == hips {
                let at = on.inverse().transform_point3(here + (place(&there[other]) - was) * ratio);
                now.at = if at.is_finite() { at } else { now.at };
            }
            all.push(on * now.matrix());
        }
        own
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

/// Which movement is meant to be which of `PLAIN`, by their names.
pub fn guess(names: &[String]) -> [Option<usize>; 7] {
    let side = |w: &String| PLAIN[4..].iter().any(|p| p.1.contains(&w.as_str())) || ["fwd", "forward"].contains(&w.as_str());
    let steps = ["walk", "walking", "strafe", "strafing", "step", "jog", "jogging", "run", "running"];
    let other = ["crouch", "crouching", "crawl", "sneak", "turn", "start", "stop", "to", "jump", "fall"];
    let mut all = PLAIN.map(|(plain, known)| {
        let fits = names.iter().enumerate().filter_map(|(i, name)| {
            let words = words(name);
            let has = |known: &[&str]| words.iter().position(|w| known.contains(&w.as_str()));
            let (mut at, sides) = (has(known)?, words.iter().filter(|w| side(w)).count());
            let mut rank = known.iter().position(|k| *k == words[at]);
            if PLAIN[4..].iter().any(|p| p.0 == plain) {
                // `Walk_Left`, but not `Walk_Fwd_Left`, `Turn_Left` or `Hand_Left`.
                at = has(&steps).filter(|_| sides == 1 && has(&other).is_none())?;
                rank = steps.iter().position(|k| *k == words[at]);
            } else if self::steps(plain) && PLAIN[4..].iter().any(|p| has(p.1).is_some()) {
                return None;
            }
            // `Idle_Loop` comes before `Crouch_Idle_Loop`, and `Jump_Loop` before `Jump_Land`.
            Some((at, rank, !words.iter().any(|w| w == "loop"), name.len(), i))
        });
        fits.min().map(|f| f.4)
    });
    if names.len() == 1 && all == [None; 7] {
        // A windmill, or a flag.
        all[0] = Some(0);
    }
    all
}

/// How much higher than the feet of a thing the ground is under a place, seen from the thing, and which way it faces. The
/// number is how high a foot is there, which is on its way then.
pub type Ground<'a> = &'a dyn Fn(Vec3, f32) -> (f32, Vec3);

/// The movements of a kind.
#[derive(Clone, Debug)]
pub struct Figure {
    /// The first is how it stands.
    pub moves: Vec<Move>,
    /// What it shows by itself: first as its kind, or in its first stance, and then in the others.
    sets: Vec<Set>,
    rig: Arc<Rig>,
    /// As in `Bones`.
    bones: Vec<(usize, Mat4)>,
    pub holds: Arc<Vec<[u8; 8]>>,
    /// As large as it is seen.
    pub faces: Faces,
    /// The eyes close by themselves with these.
    blinks: Vec<usize>,
    /// The kinds that it carries. The last bones are theirs.
    pub carried: Vec<usize>,
    /// The arm that helps to hold one of them, which one that is, and where on it the hand goes.
    second: Vec<(usize, usize, Vec3)>,
    /// How high its feet are when it stands, as large as in the file.
    sole: f32,
    /// How much larger than in the file, the same for a corner as it is kept, and how far it is moved then.
    scale: f32,
    ratio: f32,
    by: Vec3,
    /// How its bones follow those of `limp::rig`, if it has a body like that.
    falls: Option<Fit>,
    /// The other way round: how those follow its bones, when it falls with some strength left.
    strong: Option<Fit>,
}

impl Figure {
    /// Makes it as high as the shape, standing on its bottom. Its width does not count: arms can reach far.
    pub fn new(mut moves: Vec<Move>, sets: Vec<Set>, bones: &Bones, mesh: &mut Mesh, shape: &Mesh) -> Result<Self, String> {
        let (low, high) = mesh_bounds(shape.vertices.iter().map(|v| Vec3::from(v.at)));
        let mut first = bones.rig.rest();
        moves.first().ok_or("it has no movements")?.clip.mix(0.0, &mut first, |_| 1.0);
        let first = bones.rig.stand(&first);
        let sole = bones.rig.legs.iter().map(|l| place(&first[l[2]]).y).fold(f32::MAX, f32::min);
        let first: Vec<_> = bones.bones.iter().map(|(n, m)| rows(first[*n] * *m)).collect();
        let (from, to) =
            mesh_bounds(mesh.vertices.iter().zip(bones.holds.iter()).map(|(v, hold)| bent(Vec3::from(v.at), hold, &first)));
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
        for m in moves.iter_mut().filter(|m| m.root.is_some()) {
            let (gone, last) = (&m.clip.gone, m.clip.gone.len().saturating_sub(1));
            let large = m.far.map_or(scale, |far| far / gone[last].with_y(0.0).length());
            let at = |tick: u32| {
                let at = (tick as f32 * DT / m.clip.seconds).min(1.0) * last as f32;
                let n = (at as usize).min(last);
                (gone[n].lerp(gone[(n + 1).min(last)], at - n as f32) * large).to_array()
            };
            m.root = Some(((0..=m.clip.ticks()).map(at).collect(), gone[last].y != 0.0));
        }
        let (rig, holds) = (bones.rig.clone(), bones.holds.clone());
        let mut faces = bones.faces.clone();
        faces.list.iter_mut().for_each(|f| f[..3].iter_mut().for_each(|a| *a *= scale * inner));
        let words: Vec<String> = faces.names.iter().map(|n| n.to_lowercase()).collect();
        // One that closes both eyes, or else one for each.
        let both = words.iter().position(|n| ["blink", "eyesclosed", "eyes_closed"].contains(&n.as_str()));
        let blinks = both.map_or_else(|| (0..words.len()).filter(|i| words[*i].contains("blink")).collect(), |i| vec![i]);
        let body = Arc::new(crate::limp::rig());
        let [falls, strong] = [(&rig, &body), (&body, &rig)].map(|(a, b)| Fit::new(a, b).ok().map(|f| f.0));
        Ok(Self {
            falls,
            strong,
            moves,
            sets,
            rig,
            bones: bones.bones.clone(),
            holds,
            faces,
            blinks,
            carried: Vec::new(),
            second: Vec::new(),
            sole,
            scale,
            ratio: 1.0 / inner,
            by,
        })
    }

    /// Puts another kind, which looks like `item`, into its hand or to another place. In a hand its front is where the fingers
    /// begin, and its top is at the thumb. Everywhere else it stands like the figure.
    pub fn carry(
        &mut self,
        mesh: &mut Mesh,
        kind: usize,
        item: &Mesh,
        on: &str,
        pose: Pose,
        second: Option<[f32; 3]>,
    ) -> Result<(), String> {
        let joint = self.rig.spot(on).ok_or_else(|| {
            let usual = ["hand", "left hand", "head", "back"].into_iter().filter(|s| self.rig.spot(s).is_some());
            let all = self.rig.joints.iter().skip(1).take(60).map(|j| j.called.as_str());
            unknown("place", on, usual.chain(all.filter(|n| !n.is_empty())))
        })?;
        if self.bones.len() >= MOST_BONES {
            return Err(format!("a model that carries something can have {} bones", MOST_BONES - 1));
        }
        let mut first = self.rig.rest();
        self.moves[0].clip.mix(0.0, &mut first, |_| 1.0);
        let at = self.rig.stand(&first);
        let (rows, seen) = (self.rows(&at, 0), |i: usize| place(&at[i]) * self.scale + self.by);
        // Its middle is that of the corners there.
        let most = |h: &[u8; 8]| h[(0..4).max_by_key(|n| h[n + 4]).unwrap_or(0)] as usize;
        let own = mesh.vertices.iter().zip(self.holds.iter()).filter(|(_, h)| self.bones[most(h)].0 == joint);
        let (low, high) = mesh_bounds(own.map(|(v, hold)| bent(v.at.into(), hold, &rows)));
        let mut middle = if low.x <= high.x { (low + high) / 2.0 } else { seen(joint) };
        let mut turn = Quat::IDENTITY;
        if on == "back" {
            middle.z = low.z.min(middle.z);
        } else if on.ends_with("hand") {
            let finger = |n: &str| self.rig.part(joint).find(|i| self.rig.joints[*i].name.iter().any(|w| w == n)).map(seen);
            let thumb = finger("index").zip(finger("pinky")).map_or(Vec3::Z, |(a, b)| a - b);
            let front = (seen(joint) - seen(self.rig.joints[joint].parent)).normalize_or(Vec3::Z);
            let top = thumb.reject_from_normalized(front).try_normalize().unwrap_or(front.any_orthonormal_vector());
            turn = Quat::from_mat3(&Mat3::from_cols(top.cross(front), top, front));
        }
        let (turn, to) = (turn * pose.rotation, middle + turn * pose.translation);
        let stands = Mat4::from_scale_rotation_translation(Vec3::splat(1.0 / self.ratio), turn, (to - self.by) / self.scale);
        let held = at[joint].inverse() * stands;
        if !held.is_finite() {
            return Err(format!("the {on} of this model has no size"));
        }
        let hold = [self.bones.len() as u8, 0, 0, 0, 255, 0, 0, 0];
        Arc::make_mut(&mut self.holds).extend(vec![hold; item.vertices.len()]);
        mesh.add(item, &Pose::IDENTITY, None);
        if let Some(at) = second {
            let arm = usize::from(self.rig.arms[0].is_some_and(|a| self.rig.part(a[2]).contains(&joint)));
            self.rig.arms[arm].ok_or("its model has no other arm for \"second\"")?;
            self.second.push((arm, self.carried.len(), Vec3::from(at)));
        }
        self.bones.push((joint, held));
        self.carried.push(kind);
        Ok(())
    }

    /// Where the bones bring their corners, when the joints are there. `bare` has a bit for each carried thing that is put away.
    fn rows(&self, at: &[Mat4], bare: u8) -> Vec<[Vec4; 3]> {
        let (by, own) = (self.by.to_array(), self.bones.len() - self.carried.len());
        let one = |(i, (joint, m)): (usize, &(usize, Mat4))| {
            if i >= own && bare >> (i - own) & 1 == 1 {
                return [Vec4::ZERO; 3];
            }
            let r = rows(at[*joint] * *m);
            [0, 1, 2].map(|n| (r[n].truncate() * self.ratio).extend(r[n].w * self.scale + by[n]))
        };
        self.bones.iter().enumerate().map(one).collect()
    }

    /// The corners of this mesh, which its bones hold, where they are when it does nothing.
    pub fn still(&self, mesh: &Mesh) -> Mesh {
        let bones = self.rows(&self.rig.stand(&self.rig.rest()), 0);
        let mut mesh = mesh.clone();
        mesh.vertices.iter_mut().zip(self.holds.iter()).for_each(|(v, hold)| v.at = bent(v.at.into(), hold, &bones).into());
        mesh
    }

    /// How far its eyes are above its middle. None: it has no head.
    pub fn eyes(&self) -> Option<f32> {
        Some(place(&self.rig.stand(&self.rig.rest())[self.rig.head?]).y * self.scale + self.by.y)
    }

    pub fn bones(&self) -> usize {
        self.bones.len()
    }

    pub fn can_fall(&self) -> bool {
        self.falls.is_some()
    }

    /// The speed at which a movement goes as in the file.
    fn pace(&self, which: usize) -> f32 {
        let usual = if self.sets.iter().any(|s| s.plain[2] == Some(which)) { 3.0 } else { 1.2 };
        self.moves[which].clip.speed.map_or(usual, |s| s * self.scale)
    }

    /// How much of a movement that a thing shows by itself is over after this time.
    fn part(&self, which: usize, time: f32) -> f32 {
        let clip = &self.moves[which].clip;
        let part = time / clip.seconds;
        // A jump ends in one pose. What is made for falling goes on.
        let air = self.sets.iter().any(|s| s.plain[3] == Some(which));
        if !air || clip.name.ends_with("Loop") { part.rem_euclid(1.0) } else { part }
    }

    /// Bends a leg or an arm until its end is at a place, or as close as it can be. A straight one bends around `straight`.
    fn bend(&self, at: &mut [Mat4], [hip, knee, foot]: [usize; 3], goal: Vec3, straight: Vec3) -> bool {
        let [a, b, c] = [hip, knee, foot].map(|i| place(&at[i]));
        let (upper, lower) = (a.distance(b), b.distance(c));
        if upper.min(lower) * self.scale < 0.01 {
            return false;
        }
        let bend = |far: f32| {
            let far = far.clamp((upper - lower).abs() * 1.01, (upper + lower) * 0.9995);
            ((upper * upper + lower * lower - far * far) / (2.0 * upper * lower)).clamp(-1.0, 1.0).acos()
        };
        let axis = ((b - a).cross(c - b) + straight * upper * lower * 0.1).normalize_or(straight);
        turn(at, self.rig.part(knee), Quat::from_axis_angle(axis, bend(c.distance(a)) - bend(goal.distance(a))));
        let from = (place(&at[foot]) - a).normalize_or(Vec3::NEG_Y);
        turn(at, self.rig.part(hip), Quat::from_rotation_arc(from, (goal - a).normalize_or(Vec3::NEG_Y)));
        true
    }

    /// Brings a hand to a place in the space of the joints, so much of the way. The elbow goes down, out and back.
    fn reach(&self, at: &mut [Mat4], side: usize, goal: Vec3, share: f32) {
        let Some(arm) = self.rig.arms[side].filter(|_| share > 0.0) else { return };
        let [a, b, c] = arm.map(|i| place(&at[i]));
        let long = a.distance(b) + b.distance(c);
        // Nobody can hold what is far away or behind him, and it would look as if he tried.
        let far = 1.0 - ((goal.distance(a) / long - 1.15) / 0.35).clamp(0.0, 1.0);
        let behind = ((goal - a).normalize_or_zero().z + 0.75).clamp(0.0, 0.25) * 4.0;
        let share = share * far * behind;
        if share <= 0.0 || !self.bend(at, arm, c.lerp(goal, share), Vec3::NEG_X) {
            return;
        }
        let [a, b, c] = arm.map(|i| place(&at[i]));
        let Some(along) = (c - a).try_normalize() else { return };
        let out = if side == 0 { -0.45 } else { 0.45 };
        let [is, wanted] = [b - a, Vec3::new(out, -1.0, -0.35)].map(|v| v.reject_from_normalized(along).normalize_or_zero());
        if is != Vec3::ZERO && wanted != Vec3::ZERO {
            let turned = along.dot(is.cross(wanted)).atan2(is.dot(wanted));
            turn(at, self.rig.part(arm[0]), Quat::from_axis_angle(along, turned * share));
        }
    }

    /// Brings the feet to the ground: the whole body as low as the lowest foot needs, and then the knees bend.
    fn plant(&self, at: &mut [Mat4], much: f32, ground: Ground) {
        let legs = &self.rig.legs;
        let found = |foot: usize| {
            let p = place(&at[foot]);
            let lift = ((p.y - self.sole) * self.scale).max(0.0);
            let (up, way) = ground(p * self.scale + self.by, lift);
            (up * much / self.scale, Vec3::Y.lerp(way, much * (1.0 - lift * 8.0).max(0.0)).normalize_or(Vec3::Y))
        };
        let found: Vec<(f32, Vec3)> = legs.iter().map(|l| found(l[2])).collect();
        if found.iter().all(|f| f.0.abs() * self.scale < 0.002 && f.1.y > 0.9999) {
            return;
        }
        // The body goes with the lowest foot, and a little with the others, which are on their way up.
        let all = found.iter().map(|f| f.0);
        let low = all.clone().fold(f32::MAX, f32::min) * 0.65 + all.sum::<f32>() / legs.len() as f32 * 0.35;
        self.lower(at, low, found);
    }

    /// Moves the body up so far, and each foot by its own number, and leans it.
    fn lower(&self, at: &mut [Mat4], low: f32, found: Vec<(f32, Vec3)>) {
        let legs = &self.rig.legs;
        let feet: Vec<Vec<Mat4>> = legs.iter().map(|l| at[self.rig.part(l[2])].to_vec()).collect();
        at.iter_mut().for_each(|m| m.w_axis.y += low);
        for (([hip, knee, foot], (up, way)), kept) in legs.iter().copied().zip(found).zip(feet) {
            let (goal, was) = (place(&kept[0]) + Vec3::Y * up, place(&kept[0]));
            // A straight leg bends with its knee forward.
            if !self.bend(at, [hip, knee, foot], goal, Vec3::X) {
                continue;
            }
            // The foot itself stays as it was, apart from the slope.
            let lean = Quat::from_rotation_arc(Vec3::Y, way);
            let m = Mat4::from_rotation_translation(lean, place(&at[foot]) - lean * was);
            at[self.rig.part(foot)].iter_mut().zip(kept).for_each(|(now, kept)| *now = m * kept);
        }
    }

    /// Whether it has the right arm, or with 1 the left one.
    pub fn has_arm(&self, side: usize) -> bool {
        self.rig.arms[side].is_some()
    }

    fn set(&self, which: usize) -> &Set {
        &self.sets[which.min(self.sets.len() - 1)]
    }

    /// The movements that are seen now: which, how much of it is over, how much of it is seen over those before, and whether a rule
    /// asked for it.
    fn playing<'a>(&'a self, m: &'a Motion, after: u32) -> impl Iterator<Item = (&'a Clip, f32, f32, bool)> {
        // After the end of a game nobody walks on, but whoever falls still falls.
        let (more, mut sum) = (after as f32 * DT, 0.0);
        let plain = m.shares.iter().map(move |((slot, which), share)| {
            sum += share;
            // A game that was changed while it runs can have fewer movements.
            let which = (*which).min(self.moves.len() - 1);
            let clip = &*self.moves[which].clip;
            let part = match slot {
                0 => self.part(which, m.time + if self.set(m.set).plain[0].is_some() { more } else { 0.0 }),
                3 => self.part(which, m.fell),
                _ => ((m.stride - clip.ahead) / clip.strides).rem_euclid(1.0),
            };
            (clip, part, share / sum, false)
        });
        let acts = m.acts.iter().rev().filter(|a| a.share > 0.0).map(move |a| {
            let clip = &*self.moves[a.which.min(self.moves.len() - 1)].clip;
            (clip, (a.ticks + after) as f32 * DT / clip.seconds, a.share * a.share * (3.0 - 2.0 * a.share), true)
        });
        plain.chain(acts)
    }

    /// Of a movement of these bones, or of another file for them.
    pub fn rig_of<'a>(bones: &'a Bones, fit: Option<&'a Fit>) -> &'a Rig {
        fit.map_or(&bones.rig, |f| &f.rig)
    }

    /// How much is seen of each of its faces. What a rule said counts more than its movements.
    pub fn feels(&self, m: &Motion, after: u32, out: &mut Vec<f32>) {
        let from = out.len();
        out.extend(&self.faces.rest);
        let all = &mut out[from..];
        if all.is_empty() {
            return;
        }
        self.playing(m, after).for_each(|(clip, part, share, _)| clip.mix_faces(part, all, share));
        // Every few seconds for a moment, and not in the same rhythm.
        let time = m.time + after as f32 * DT;
        let beat = (time / 3.7).fract() * 3.7 - if (time / 3.7) as u32 % 3 == 1 { 1.1 } else { 0.0 };
        let closed = if (0.0..0.2).contains(&beat) { (beat * std::f32::consts::PI / 0.2).sin() } else { 0.0 };
        self.blinks.iter().for_each(|i| all[*i] = all[*i].max(closed));
        // A game that was changed while it runs can have fewer.
        m.feels.iter().for_each(|f| all.get_mut(f.which).into_iter().for_each(|now| *now = f.now));
    }

    /// Twelve numbers for each bone, as the shaders want them.
    pub fn pose(&self, m: &Motion, after: u32, ground: Option<Ground>, out: &mut Vec<f32>) {
        self.pose_limp(m, after, ground, None, out);
    }

    /// The same for one that is limp, as `World::lies` says.
    pub fn pose_limp(
        &self,
        m: &Motion,
        after: u32,
        ground: Option<Ground>,
        lies: Option<(Vec<Mat4>, f32, f32)>,
        out: &mut Vec<f32>,
    ) {
        let at = self.joints(m, after, ground, lies, &mut Vec::new());
        out.extend(self.rows(&at, m.bare).iter().flatten().flat_map(|r| r.to_array()));
    }

    /// The kinds of what it carries whose place for the other hand that hand does not get to, and how far away it stays.
    pub fn misses(&self, m: &Motion) -> Vec<(usize, f32)> {
        let mut out = Vec::new();
        if !self.second.is_empty() {
            self.joints(m, 0, None, None, &mut out);
        }
        out
    }

    /// Where all joints are. What a second hand does not reach goes into `misses`.
    fn joints(
        &self,
        m: &Motion,
        after: u32,
        ground: Option<Ground>,
        lies: Option<(Vec<Mat4>, f32, f32)>,
        misses: &mut Vec<(usize, f32)>,
    ) -> Vec<Mat4> {
        let mut own = self.rig.rest();
        let upper = self.rig.waist.map_or(0..own.len(), |w| self.rig.part(w));
        for (clip, part, share, asked) in self.playing(m, after) {
            let legs = if asked { share * (1.0 - m.apart) } else { share };
            clip.mix(part, &mut own, |i| if upper.contains(&i) { share } else { legs });
        }
        self.over(m, after, &mut own);
        let (mut awake, mut squats) = (1.0, 0.0);
        if let (Some(fit), Some((lies, share, low))) = (&self.falls, lies) {
            (awake, squats) = (1.0 - share, low);
            own.iter_mut().zip(fit.bring(&lies)).for_each(|(now, lies)| *now = now.toward(&lies, share));
        }
        let (aside, look) = (m.aside * awake, m.look.map(|l| l * awake));
        let mut at = self.rig.stand(&own);
        if let Some(waist) = self.rig.waist.filter(|_| aside != 0.0) {
            // The legs go to the side, and the body above them looks ahead.
            let hips = place(&at[self.rig.joints[waist].parent]);
            turn_around(&mut at, 0..own.len(), hips, Quat::from_rotation_y(aside));
            for (joint, part) in [(waist, 0.5), (self.rig.chest.unwrap_or(waist), 0.4)] {
                turn(&mut at, self.rig.part(joint), Quat::from_rotation_y(-aside * part));
            }
        }
        if squats > 0.0
            && let Some([hip, _, foot]) = self.rig.legs.first()
        {
            let low = (place(&at[*hip]).y - place(&at[*foot]).y).max(0.0) * squats;
            self.lower(&mut at, -low, vec![(0.0, Vec3::Y); self.rig.legs.len()]);
        }
        if let Some(ground) = ground.filter(|_| m.planted * awake > 0.0) {
            self.plant(&mut at, m.planted * awake, ground);
        }
        if let (Some(head), [side, up]) = (self.rig.head, look)
            && look != [0.0; 2]
        {
            // The chest helps a little.
            let chest = self.rig.chest.map(|c| (c, 0.3));
            for (joint, part) in chest.into_iter().chain([(head, if chest.is_some() { 0.7 } else { 1.0 })]) {
                turn(&mut at, self.rig.part(joint), Quat::from_rotation_y(side * part) * Quat::from_rotation_x(-up * part));
            }
        }
        self.hang(m, &mut at, awake);
        for (side, hold) in m.hands.iter().enumerate() {
            let goal = (Vec3::from(hold.goal) - self.by) / self.scale;
            self.reach(&mut at, side, goal, hold.share * awake * m.strength(side));
        }
        for (side, item, spot) in self.second.iter().filter(|s| m.bare >> s.1 & 1 == 0) {
            let (joint, held) = self.bones[self.bones.len() - self.carried.len() + item];
            let goal = (at[joint] * held).transform_point3(*spot * self.ratio / self.scale);
            let share = awake * (1.0 - m.hands[*side].share) * m.strength(*side);
            self.reach(&mut at, *side, goal, share);
            let far = self.rig.arms[*side].map_or(0.0, |a| place(&at[a[2]]).distance(goal) * self.scale);
            if share > 0.9 && far > 0.05 {
                misses.push((self.carried[*item], far));
            }
        }
        at
    }
}

fn mesh_bounds(all: impl Iterator<Item = Vec3>) -> (Vec3, Vec3) {
    all.fold((Vec3::MAX, Vec3::MIN), |(low, high), v| (low.min(v), high.max(v)))
}

/// A movement that a rule asked for.
#[derive(Clone, Copy, Debug, Default)]
struct Act {
    which: usize,
    ticks: u32,
    /// How much of it is seen.
    share: f32,
    /// It is not over, or stays as it ends.
    on: bool,
    stay: bool,
    /// How much of it should be seen, for layers.
    much: f32,
}

/// A face that a rule asked for.
#[derive(Clone, Debug)]
struct Feel {
    which: usize,
    now: f32,
    to: f32,
    /// How much it changes in a tick.
    by: f32,
}

/// Where a hand goes.
#[derive(Clone, Copy, Debug, Default)]
struct Hand {
    /// A thing by its id, and the place seen from it. Without a thing it is a place in the world.
    to: Option<(Option<u32>, [f32; 3])>,
    /// Where that is, seen from who reaches for it, and how much of the way the hand has gone.
    goal: [f32; 3],
    share: f32,
}

/// Which of the seven in `PLAIN` a movement is shown as, or 7 for one of `Set::steps`, and which one it is.
type Shown = (usize, usize);

/// Which movements a thing shows, and how far it is in them.
#[derive(Clone, Debug)]
pub struct Motion {
    /// How much is seen of each of those that it shows by itself, in order.
    shares: Vec<(Shown, f32)>,
    /// Which of `Figure::sets` that is, how much one of them gives way to the next in a tick, and for how many ticks.
    set: usize,
    fade: (f32, u32),
    hands: [Hand; 2],
    /// How long it stood and fell, and how many steps it made: all movements that go over the ground are at the same one.
    time: f32,
    fell: f32,
    stride: f32,
    /// How far its legs are turned to its left, in radians, and whether they walk backward.
    aside: f32,
    backs: bool,
    /// What a rule asked for goes over these, and then what it asked for before.
    acts: [Act; 2],
    over: Vec<Act>,
    slack: Vec<layers::Slack>,
    /// Not more than it has faces, and mostly none.
    feels: Vec<Feel>,
    /// How much the legs go on by themselves meanwhile.
    apart: f32,
    /// How much the feet look for the ground.
    planted: f32,
    /// A bit for each of `Figure::carried` that is put away.
    bare: u8,
    /// The thing that it looks at, by its id.
    pub gaze: Option<u32>,
    /// How far its head is turned for that, to its left and up, and how far it should be.
    look: [f32; 2],
    goal: [f32; 2],
    /// Degrees. It turns a moment later than the thing.
    pub face: f32,
    /// How fast a character really went over the ground in the last tick, along x and z.
    pub went: [f32; 2],
}

/// One step closer.
fn near(now: &mut f32, to: f32, by: f32) {
    *now += (to - *now).clamp(-by, by);
}

impl Motion {
    pub fn new(id: u32, turn: f32, figure: Option<&Figure>) -> Self {
        // Many of them must not all breathe at once.
        let time = figure
            .filter(|f| f.sets[0].plain[0].is_some())
            .map_or(0.0, |f| (id as f32 * 0.618).fract() * f.moves[0].clip.seconds);
        Self {
            shares: figure.map_or_else(Vec::new, |f| vec![((0, f.sets[0].plain[0].unwrap_or(0)), 1.0)]),
            set: 0,
            fade: (FADE, 0),
            hands: [Hand::default(); 2],
            time,
            fell: 0.0,
            stride: 0.0,
            aside: 0.0,
            backs: false,
            acts: [Act::default(); 2],
            over: Vec::new(),
            slack: Vec::new(),
            feels: Vec::new(),
            apart: 0.0,
            planted: 1.0,
            bare: 0,
            gaze: None,
            look: [0.0; 2],
            goal: [0.0; 2],
            face: turn,
            went: [0.0; 2],
        }
    }

    /// Plays a movement once. The same one goes on if it is under way.
    pub fn act(&mut self, figure: &Figure, which: usize, stay: bool) {
        let now = self.acts[0];
        if !(now.on && now.which == which && (now.stay || now.ticks < figure.moves[which].clip.ticks())) {
            // ponytail: what was seen of a third one is gone at once. Keep the last pose if that is ever seen.
            self.acts = [Act { which, on: true, ..Act::default() }, now];
        }
        self.acts[0].stay = stay;
    }

    /// Shows so much of a face after so many ticks. Nothing of it leaves it to the movements again.
    pub fn face(&mut self, figure: &Figure, which: usize, to: f32, ticks: f32) {
        let i = self.feels.iter().position(|f| f.which == which).unwrap_or_else(|| {
            let mut all = Vec::new();
            figure.feels(self, 0, &mut all);
            self.feels.push(Feel { which, now: all[which], to, by: 0.0 });
            self.feels.len() - 1
        });
        let f = &mut self.feels[i];
        (f.to, f.by) = (to, (to - f.now).abs() / ticks.max(1.0));
    }

    /// One tick of all faces.
    pub fn feel(&mut self) {
        self.feels.iter_mut().for_each(|f| f.now += (f.to - f.now).clamp(-f.by, f.by));
        self.feels.retain(|f| f.to != 0.0 || f.now != 0.0);
    }

    /// Shows another of `Figure::sets` after so many ticks, and ends the movement that belongs to the one before.
    pub(crate) fn enter(&mut self, set: usize, act: Option<usize>, ticks: u32) {
        (self.set, self.fade) = (set, (1.0 / ticks.max(1) as f32, ticks));
        if Some(self.acts[0].which) == act {
            self.acts[0].on = false;
        }
        if ticks == 0 {
            self.shares.clear();
        }
    }

    /// Sends a hand to a thing or a place, or lets it go.
    pub(crate) fn reach(&mut self, hand: usize, to: Option<(Option<u32>, [f32; 3])>) {
        self.hands[hand].to = to;
    }

    /// Whether a hand is anywhere else than its movement has it.
    pub(crate) fn reaches(&self) -> bool {
        self.hands.iter().any(|h| h.to.is_some() || h.share > 0.0)
    }

    /// What each hand goes to.
    pub(crate) fn hands(&self) -> [Option<(Option<u32>, [f32; 3])>; 2] {
        self.hands.map(|h| h.to)
    }

    /// One tick of a hand that goes to a place, as far from the thing as that is. None: back to where its movement has it.
    pub(crate) fn hand(&mut self, hand: usize, to: Option<[f32; 3]>) {
        let h = &mut self.hands[hand];
        // Its body turns a little later than the thing.
        let turned = Quat::from_rotation_y(-self.face.to_radians());
        h.goal = to.map_or(h.goal, |to| (turned * Vec3::from(to)).to_array());
        near(&mut h.share, f32::from(u8::from(to.is_some())), FADE);
    }

    /// The next `act` begins anew.
    pub fn end(&mut self) {
        self.acts[0].on = false;
    }

    /// Takes one of `Figure::carried` into its place, or puts it away.
    pub fn carry(&mut self, which: usize, there: bool) {
        self.bare = self.bare & !(1 << which) | u8::from(!there) << which;
    }

    /// Where the thing is that it looks at, seen from its eyes. None: it is gone.
    pub fn sees(&mut self, to: Option<[f32; 3]>) {
        self.goal = to.map_or([0.0; 2], |[x, y, z]| {
            let side = (x.atan2(z).to_degrees() - self.face + 540.0).rem_euclid(360.0) - 180.0;
            // Nobody can look at what is behind, and it would go from one side to the other all the time.
            if side.abs() > 125.0 {
                [0.0; 2]
            } else {
                [side.clamp(-75.0, 75.0), y.atan2(x.hypot(z)).to_degrees().clamp(-40.0, 35.0)]
            }
        });
    }

    /// How much of each movement fits to a speed and a direction, in radians to its left.
    fn fits(&mut self, figure: &Figure, speed: f32, way: f32) -> Vec<(Shown, f32)> {
        let set = figure.set(self.set);
        let [idle, walk, run, _, back, left, right] = set.plain;
        let stands = (0, idle.unwrap_or(0));
        if !set.steps.is_empty() {
            return self.between(set, stands, [speed * way.sin(), speed * way.cos()]);
        }
        let Some(slow) = walk.or(run).map(|w| figure.pace(w)) else { return vec![(stands, 1.0)] };
        // Slow steps are short too.
        let some = ((speed / slow - 0.05) / 0.95).clamp(0.0, 1.0).sqrt();
        let some = if idle.is_none() { some.ceil() } else { some };
        let (ahead, side) = (way.cos(), way.sin());
        let sides = back.and(left).and(right).is_some();
        // It does not change its mind all the time when it goes right to the side.
        self.backs = !sides && ahead < if self.backs { -0.1 } else { -0.25 };
        let [ahead, behind, left, right] = match (sides, self.backs && back.is_some()) {
            (true, _) => [ahead, -ahead, side, -side].map(|s| s.max(0.0) / (ahead.abs() + side.abs())),
            (_, true) => [0.0, 1.0, 0.0, 0.0],
            _ => [1.0, 0.0, 0.0, 0.0],
        };
        let runs = match walk.zip(run) {
            // Nobody runs backward in the movement for running forward.
            Some(_) if self.backs => 0.0,
            Some((w, r)) => ((speed / (figure.pace(w) * figure.pace(r)).sqrt() - 0.85) / 0.3).clamp(0.0, 1.0),
            None => f32::from(u8::from(walk.is_none())),
        };
        let all = [1.0 - some, some * ahead * (1.0 - runs), some * ahead * runs, 0.0, some * behind, some * left, some * right];
        all.into_iter().enumerate().filter(|s| s.1 > 0.0).map(|(i, s)| ((i, set.plain[i].unwrap_or(0)), s)).collect()
    }

    /// The same between movements that stand at places: each has all of it at its own, and nothing at that of another.
    fn between(&mut self, set: &Set, stands: Shown, at: [f32; 2]) -> Vec<(Shown, f32)> {
        let behind = set.steps.iter().any(|s| s.1[1] < 0.0);
        self.backs = !behind && at[1] < if self.backs { 0.1 } else { -0.1 };
        let at = Vec2::from(if self.backs { at.map(|n| -n) } else { at });
        let all = || [(stands, Vec2::ZERO)].into_iter().chain(set.steps.iter().map(|s| ((7, s.0), Vec2::from(s.1))));
        let share = |(which, own): (Shown, Vec2)| {
            let left = all().filter(|o| o.1 != own).map(|o| 1.0 - (at - own).dot(o.1 - own) / (o.1 - own).length_squared());
            (which, left.fold(1.0, f32::min).max(0.0))
        };
        let mut out: Vec<(Shown, f32)> = all().map(share).filter(|s| s.1 > 0.0).collect();
        let sum: f32 = out.iter().map(|s| s.1).sum();
        out.iter_mut().for_each(|s| s.1 /= sum);
        out
    }

    /// One tick of a thing that goes this fast along x and z. `flies`: it has no ground below it, and then whether it goes up or
    /// down fast.
    pub fn step(&mut self, figure: &Figure, turn: f32, went: [f32; 2], flies: Option<bool>) {
        let left = (turn - self.face + 540.0).rem_euclid(360.0) - 180.0;
        self.face = if left.abs() < 1.0 { turn } else { self.face + left * 0.3 };
        let set = figure.set(self.set);
        // At the top of a jump it is slow for a moment.
        let falls = self.shares.iter().any(|s| s.0.0 == 3);
        let air = set.plain[3].filter(|_| flies.is_some_and(|fast| fast || falls));
        let (speed, way) = (went[0].hypot(went[1]), went[0].atan2(went[1]) - turn.to_radians());
        let to = air.map_or_else(|| self.fits(figure, speed, way), |air| vec![((3, air), 1.0)]);
        // All steps go on together, so that the same foot stays in front from one into the next.
        let (mut pace, mut long) = (0.0, 0.0);
        for ((slot, which), share) in to.iter().filter(|s| ![0, 3].contains(&s.0.0)) {
            let (clip, which) = (&figure.moves[*which].clip, *which);
            // What has no feet that say how fast it goes is as fast as the place where it stands.
            let own = set.steps.iter().find(|s| *slot == 7 && s.0 == which && clip.speed.is_none());
            let fast = own.map_or_else(|| figure.pace(which), |s| s.1[0].hypot(s.1[1])) * share;
            (pace, long) = (pace + fast, long + fast * clip.seconds / clip.strides);
        }
        if long > 0.0 {
            let on = speed.min(pace * 3.0) * DT / long;
            let on = if self.backs && set.plain[4].is_none() { -on } else { on };
            // A broken model can be larger than any number.
            self.stride = if on.is_finite() { (self.stride + on).rem_euclid(12.0) } else { 0.0 };
        }
        self.time += if set.plain[0].is_some() { DT } else { 0.0 };
        self.fell = if falls { self.fell + if air.is_some() { DT } else { 0.0 } } else { 0.0 };
        let (fade, left) = self.fade;
        let fade = if left > 0 { fade } else { FADE };
        self.fade.1 = left.saturating_sub(1);
        if self.shares.is_empty() {
            self.shares.clone_from(&to);
        }
        for (which, _) in &to {
            if let Err(i) = self.shares.binary_search_by_key(which, |s| s.0) {
                self.shares.insert(i, (*which, 0.0));
            }
        }
        for (which, share) in &mut self.shares {
            near(share, to.iter().find(|t| t.0 == *which).map_or(0.0, |t| t.1), fade);
        }
        self.shares.retain(|s| s.1 > 0.0);

        let [now, before] = &mut self.acts;
        let Move { clip, whole, .. } = &figure.moves[now.which.min(figure.moves.len() - 1)];
        let apart = f32::from(u8::from(to.iter().find(|s| s.0.0 == 0).is_none_or(|s| s.1 < 0.7) && !whole));
        // What begins while it walks leaves the legs alone from the start.
        if now.share > 0.0 {
            near(&mut self.apart, apart, FADE)
        } else {
            self.apart = apart
        }
        for a in [&mut *now, &mut *before] {
            a.ticks = a.ticks.saturating_add(1);
        }
        near(&mut self.planted, f32::from(u8::from(flies.is_none() && !(now.on && *whole))), FADE);
        // Without movements to the side its legs turn there, if it has two.
        let sides = set.plain[5].is_some() || set.steps.iter().any(|s| s.1[0] != 0.0);
        let turns = long > 0.0 && !sides && figure.rig.legs.len() == 2 && !(now.on && *whole);
        let way = if self.backs { way + std::f32::consts::PI } else { way };
        let aside = if turns { way.sin().atan2(way.cos()).clamp(-1.3, 1.3) - self.aside } else { -self.aside };
        self.aside = if aside.abs() < 1e-3 { self.aside + aside } else { self.aside + (aside * 0.2).clamp(-0.12, 0.12) };
        // Who lies on the ground looks at nothing.
        let goal = if self.gaze.is_none() || now.on && *whole { [0.0; 2] } else { self.goal.map(f32::to_radians) };
        for (now, to) in self.look.iter_mut().zip(goal) {
            let left = to - *now;
            *now = if left.abs() < 1e-3 { to } else { *now + (left * 0.15).clamp(-0.08, 0.08) };
        }
        now.on &= now.stay || now.ticks < clip.ticks();
        near(&mut now.share, f32::from(u8::from(now.on)), fade);
        if now.share >= 1.0 {
            before.share = 0.0;
        } else if !now.on {
            near(&mut before.share, 0.0, fade);
        }
        self.step_layers(figure, went);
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
        assert_eq!(find(&many)[..4], ["Idle_Loop", "Walk_Loop", "Jog_Fwd_Loop", "Jump_Loop"]);
        assert_eq!(find(&["Survey", "Walk", "Run"])[..4], ["Survey", "Walk", "Run", ""]);
        assert_eq!(find(&["Armature|WalkForward", "Armature|TPose"])[..4], ["", "WalkForward", "", ""]);
        assert_eq!(find(&["Take 001"])[..4], ["Take 001", "", "", ""]);
        assert_eq!(find(&["Hit", "Trunk", "Restart", "Turn_Left", "Hand_R", "Get_Back"]), [""; 7]);
        let many = ["Jog_Left", "Walk_Bwd", "Walk_Fwd_L", "Walk_L", "Walk_R", "Run_Back", "Walk_Fwd", "Walk_To_Stop_L"];
        assert_eq!(find(&many), ["", "Walk_Fwd", "", "", "Walk_Bwd", "Walk_L", "Walk_R"]);
    }
}
