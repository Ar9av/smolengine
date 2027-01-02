//! Layers of a figure: movements that go over the others, each in a place of its own. Some are seen on a part of the body only, and
//! some are added to whatever is there, like breathing, leaning and recoil. Those can be written in game.json, without a file. And
//! arms and heads that hang down without strength while the rest goes on.

use super::{Act, Clip, DT, FADE, FRAMES_PER_SECOND, Figure, LONGEST, MOST_BONES, Motion, Move, Rig, Stand, near, place, turn};
use crate::sim::World;
use crate::world::{Game, Reader, unknown};
use rapier3d::glamx::{Mat4, Quat, Vec3};
use serde_json::{Map, Value as Json};
use std::ops::Range;
use std::sync::Arc;

/// Layers of one kind.
pub const MOST: usize = 8;
/// Joints and keys of a movement in game.json.
const MOST_TURNED: usize = 24;
const MOST_KEYS: usize = 64;

/// How a movement goes over the others.
#[derive(Clone, Debug, Default)]
pub struct Layer {
    /// The joints that it is seen on. None: all.
    only: Vec<Range<usize>>,
    /// Its frames say how far each joint is turned and moved from where it is anyway.
    adds: bool,
    /// It lasts until a rule ends it.
    pub again: bool,
}

/// An arm or a head that hangs down: how far it swings to its left and ahead, and how fast, for the upper part and the lower one.
#[derive(Clone, Debug)]
pub(super) struct Slack {
    /// The right arm, the left arm or the head.
    part: usize,
    on: bool,
    share: f32,
    at: [[f32; 2]; 2],
    speed: [[f32; 2]; 2],
    /// How fast the thing went in the tick before.
    went: [f32; 2],
}

pub const SLACK: [&str; 3] = ["right arm", "left arm", "head"];

impl Layer {
    fn show(&self, clip: &Clip, ticks: u32, share: f32, own: &mut [Stand]) {
        let part = ticks as f32 * DT / clip.seconds;
        let part = if self.again { part.fract() } else { part };
        let share = |i: usize| if self.only.is_empty() || self.only.iter().any(|r| r.contains(&i)) { share } else { 0.0 };
        if self.adds { clip.add(part, own, share) } else { clip.mix(part, own, share) }
    }
}

impl Rig {
    /// One joint, by the name of a bone or of a part of the body.
    fn joint(&self, name: &str) -> Option<usize> {
        let arm = |side: usize, n: usize| self.arms[side].map(|a| a[n]);
        self.spot(name).or_else(|| match name {
            "right arm" => arm(0, 0),
            "left arm" => arm(1, 0),
            "right forearm" => arm(0, 1),
            "left forearm" => arm(1, 1),
            "chest" => self.chest,
            "waist" | "upper body" => self.waist,
            _ => None,
        })
    }

    /// The same with all that hangs on it, and for more than one.
    fn region(&self, name: &str) -> Vec<Range<usize>> {
        let all: Vec<usize> = match name {
            "arms" => self.arms.iter().flatten().map(|a| a[0]).collect(),
            "legs" => self.legs.iter().map(|l| l[0]).collect(),
            _ => self.joint(name).into_iter().collect(),
        };
        all.into_iter().map(|i| self.part(i)).collect()
    }

    /// What `region` knows, for messages.
    fn parts(&self) -> Vec<&str> {
        let usual =
            ["left arm", "right arm", "arms", "legs", "head", "chest", "waist", "upper body", "right forearm", "left forearm"];
        let bones = self.joints.iter().skip(1).take(60).map(|j| j.called.as_str()).filter(|n| !n.is_empty());
        usual.into_iter().filter(|n| !self.region(n).is_empty()).chain(bones).collect()
    }
}

impl Clip {
    /// Only what changes in it, from its first frame on.
    fn added(&self, joints: usize) -> Self {
        let change = |(i, s): (usize, &Stand)| {
            let first = self.frames[i % joints];
            Stand { size: Vec3::ONE, turn: (s.turn * first.turn.inverse()).normalize(), at: s.at - first.at }
        };
        let frames = self.frames.iter().enumerate().map(change).collect();
        let (name, faces) = (self.name.clone(), self.faces.clone());
        Self { name, frames, faces, gone: Vec::new(), ..*self }
    }

    /// Adds so much of it to joints that stand in any way. Below 0 it goes the other way.
    fn add(&self, part: f32, own: &mut [Stand], share: impl Fn(usize) -> f32) {
        let last = self.frames.len() / own.len() - 1;
        let at = part.clamp(0.0, 1.0) * last as f32;
        let from = (at as usize).min(last);
        let [a, b] = [from, (from + 1).min(last)].map(|n| &self.frames[n * own.len()..]);
        for (i, now) in own.iter_mut().enumerate() {
            let share = share(i);
            if share != 0.0 {
                let more = a[i].toward(&b[i], at - from as f32);
                let by = if more.turn.w < 0.0 { -more.turn } else { more.turn };
                // A body that falls is turned toward this, so the angle must be the same on every system.
                let (axis, half) = (by.xyz().normalize_or_zero(), libm::atan2f(by.xyz().length(), by.w));
                now.turn = (Quat::from_scaled_axis(axis * (half * 2.0 * share)) * now.turn).normalize();
                now.at += more.at * share;
            }
        }
    }
}

impl Figure {
    /// Brings the layers over a pose: first those of some joints, and then what is added.
    pub(super) fn over(&self, m: &Motion, after: u32, own: &mut [Stand]) {
        for adds in [false, true] {
            for a in &m.over {
                // A game that was changed while it runs can have fewer.
                let Some((m, layer)) = self.layer(a.which).filter(|l| l.1.adds == adds) else { continue };
                let share = if adds { a.share } else { a.share * a.share * (3.0 - 2.0 * a.share) };
                layer.show(&m.clip, a.ticks + after, share, own);
            }
        }
    }

    /// How a movement holds each body of `limp::rig` against the one that it hangs on, after so many ticks.
    pub(crate) fn holds_itself(&self, which: usize, ticks: u32) -> Option<Vec<Quat>> {
        let (fit, m) = (self.strong.as_ref()?, self.moves.get(which)?);
        let mut own = self.rig.rest();
        self.moves[0].clip.mix(0.0, &mut own, |_| 1.0);
        match &m.layer {
            Some(layer) => layer.show(&m.clip, ticks, 1.0, &mut own),
            None => m.clip.mix((ticks as f32 * DT / m.clip.seconds).fract(), &mut own, |_| 1.0),
        }
        Some(fit.bring(&self.rig.stand(&own)).iter().skip(1).map(|s| s.turn).collect())
    }

    pub(crate) fn layer(&self, which: usize) -> Option<(&Move, &Layer)> {
        self.moves.get(which).and_then(|m| Some((m, m.layer.as_ref()?)))
    }

    /// Whether it has this one of `SLACK`.
    pub fn can_hang(&self, part: usize) -> bool {
        self.rig.arms.get(part).map_or(self.rig.head, |a| a.map(|a| a[0])).is_some()
    }

    /// Lets arms and heads hang. An arm points down and a little out, wherever the body leans.
    pub(super) fn hang(&self, m: &Motion, at: &mut [Mat4], much: f32) {
        for s in &m.slack {
            let share = s.share * s.share * (3.0 - 2.0 * s.share) * much;
            let Some(arm) = self.rig.arms.get(s.part) else {
                let Some(head) = self.rig.head else { continue };
                let by = Quat::from_rotation_z(-s.at[0][0] * 0.5) * Quat::from_rotation_x(0.6 + s.at[0][1] * 0.5);
                turn(at, self.rig.part(head), Quat::IDENTITY.slerp(by, share));
                continue;
            };
            let Some([a, b, c]) = *arm else { continue };
            let side = if s.part == 0 { -1.0 } else { 1.0 };
            for ((from, to), [x, z]) in [(a, b), (b, c)].into_iter().zip(s.at) {
                let Some(is) = (place(&at[to]) - place(&at[from])).try_normalize() else { continue };
                let way = Vec3::new((x * side).max(-0.05) * side + 0.12 * side, -1.0, z).normalize();
                turn(at, self.rig.part(from), Quat::IDENTITY.slerp(Quat::from_rotation_arc(is, way), share));
            }
        }
    }
}

impl Motion {
    /// Shows so much of a layer. What lasts goes on until that is nothing, and the same one goes on if it is under way. Says whether
    /// it begins.
    fn show(&mut self, figure: &Figure, which: usize, much: f32) -> bool {
        let Some((m, layer)) = figure.layer(which) else { return false };
        if let Some(a) = self.over.iter_mut().find(|a| a.which == which && a.on && (layer.again || a.ticks < m.clip.ticks())) {
            (a.much, a.on) = (much, much != 0.0);
            return false;
        }
        if much != 0.0 {
            // What adds something begins with nothing, and it can be as short as a shot.
            let share = if layer.adds && !layer.again { much } else { 0.0 };
            self.over.retain(|a| a.which != which);
            self.over.push(Act { which, ticks: 0, share, much, on: true, stay: false });
        }
        much != 0.0
    }

    /// One tick of all layers, and of all that hangs.
    pub(super) fn step_layers(&mut self, figure: &Figure, went: [f32; 2]) {
        for a in &mut self.over {
            a.ticks = a.ticks.saturating_add(1);
            a.on &= figure.layer(a.which).is_some_and(|(m, l)| l.again || a.ticks < m.clip.ticks());
            near(&mut a.share, if a.on { a.much } else { 0.0 }, FADE);
        }
        self.over.retain(|a| a.on || a.share != 0.0);
        let (face, stride) = (Quat::from_rotation_y(-self.face.to_radians()), (self.stride * std::f32::consts::TAU).sin());
        for s in &mut self.slack {
            // Whatever it hangs on goes ahead, and it stays behind. Steps shake it a little.
            let pull = face * Vec3::new(went[0] - s.went[0], 0.0, went[1] - s.went[1]) / DT;
            let pull = pull.clamp_length_max(30.0) + Vec3::Z * stride * went[0].hypot(went[1]) * 1.5;
            s.went = went;
            for (n, [stiff, slow]) in [[30.0, 2.0], [60.0, 3.0]].into_iter().enumerate() {
                let on = if n == 0 { [0.0; 2] } else { s.at[0] };
                for (axis, pull) in [pull.x, pull.z].into_iter().enumerate() {
                    let (at, speed) = (s.at[n][axis], &mut s.speed[n][axis]);
                    *speed += ((on[axis] - at) * stiff - pull - *speed * slow) * DT;
                    s.at[n][axis] = (at + *speed * DT).clamp(-1.5, 1.5);
                }
            }
            near(&mut s.share, f32::from(u8::from(s.on)), FADE / 2.0);
        }
        self.slack.retain(|s| s.on || s.share > 0.0);
    }

    /// Takes the strength out of one of `SLACK`, or gives it back.
    pub(crate) fn hangs(&mut self, part: usize, falls: bool) {
        let old = self.slack.iter_mut().find(|s| s.part == part);
        let new = old.is_none() && falls;
        old.into_iter().for_each(|s| s.on = falls);
        if new {
            // It was hit, so it begins with a swing.
            let speed = [[0.0, -5.0], [0.0, -9.0]];
            self.slack.push(Slack { part, on: true, share: 0.0, at: [[0.0; 2]; 2], speed, went: self.went });
        }
    }

    /// Which of `SLACK` hang, for the hash of the world.
    pub(crate) fn hanging(&self) -> impl Iterator<Item = u8> {
        self.slack.iter().filter(|s| s.on).map(|s| s.part as u8)
    }

    /// How much of an arm does what it is told.
    pub(super) fn strength(&self, side: usize) -> f32 {
        1.0 - self.slack.iter().find(|s| s.part == side).map_or(0.0, |s| s.share)
    }
}

impl World {
    /// Lets a thing do one of its layers, or ends it with nothing of it. Its moments count, so those are a part of the world.
    /// Says whether it begins.
    pub(crate) fn begin_layer(&mut self, game: &Game, i: usize, which: usize, much: f32) -> bool {
        let (now, t) = (self.tick, &mut self.things[i]);
        let Some(figure) = &game.kinds[t.kind].figure else { return false };
        let Some((m, layer)) = figure.layer(which) else { return false };
        let begins = t.motion.show(figure, which, much);
        if !m.events.is_empty() {
            let old = self.deeds.iter().position(|d| (d.0, d.2) == (t.id, which));
            let goes_on = old.is_some_and(|n| layer.again || now - self.deeds[n].1 < m.clip.ticks());
            if !goes_on || much == 0.0 {
                old.map(|n| self.deeds.remove(n));
            }
            if !goes_on && much != 0.0 {
                self.deeds.push((t.id, now, which));
            }
        }
        begins
    }

    /// The layers that are at one of their moments in this tick.
    pub(crate) fn layer_moments<'a>(&mut self, game: &'a Game, all: &mut Vec<(usize, &'a str)>) {
        for (id, since, which) in std::mem::take(&mut self.deeds) {
            let Some(i) = self.find(id) else { continue };
            let Some((m, layer)) = game.kinds[self.things[i].kind].figure.as_ref().and_then(|f| f.layer(which)) else { continue };
            let (gone, long) = (self.tick - since, m.clip.ticks().max(1));
            let at = if layer.again { gone % long } else { gone };
            all.extend(m.events.iter().filter(|e| e.0 == at).map(|e| (i, e.1.as_str())));
            if layer.again || gone < long {
                self.deeds.push((id, since, which));
            }
        }
    }
}

impl Reader {
    /// What a movement says about being a layer, and the movement itself if it is written there. `first`: how the figure stands.
    pub(crate) fn layer(
        &mut self,
        at: &str,
        more: &Map<String, Json>,
        rig: &Rig,
        first: Option<&Move>,
        clip: Option<Arc<Clip>>,
    ) -> Option<(Arc<Clip>, Option<Layer>)> {
        let mut layer = Layer { adds: more.contains_key("turns"), ..Layer::default() };
        for (key, to) in [("adds", &mut layer.adds), ("loop", &mut layer.again)] {
            match more.get(key) {
                None => {}
                Some(Json::Bool(yes)) => *to |= *yes,
                Some(_) => self.say(&format!("{at}.{key}"), "must be true or false"),
            }
        }
        let only = match more.get("only") {
            None => &[][..],
            Some(Json::Array(all)) => &all[..all.len().min(16)],
            Some(one) => std::slice::from_ref(one),
        };
        for v in only {
            let name = v.as_str().unwrap_or("");
            let found = rig.region(name);
            if found.is_empty() {
                self.say(&format!("{at}.only"), unknown("part of the body", name, rig.parts()));
            }
            layer.only.extend(found);
        }
        if !layer.adds && only.is_empty() {
            self.say(at, "\"loop\" is for a movement with \"adds\", \"only\" or \"turns\", which goes over the others");
            return None;
        }
        if more.contains_key("root") || more.contains_key("whole") {
            self.say(at, "goes over the others, so \"root\" and \"whole\" do not fit to it");
        }
        let Some(v) = more.get("turns") else {
            let clip = clip?;
            let clip = if layer.adds { Arc::new(clip.added(rig.joints.len())) } else { clip };
            return self.takes(at, if layer.adds { clip.frames.len() } else { 0 }).then_some((clip, Some(layer)));
        };
        let (many, mut long, mut tracks) = (rig.joints.len().min(MOST_BONES), 0.0_f32, Vec::new());
        for (name, v) in self.object(&format!("{at}.turns"), Some(v), &[]).into_iter().take(MOST_TURNED) {
            let at = format!("{at}.turns.{name}");
            let Some(joint) = rig.joint(name) else {
                self.say(&at, unknown("part of the body", name, rig.parts()));
                continue;
            };
            let three = |v: &Json| -> Option<Vec3> {
                let n: Vec<f32> = v.as_array()?.iter().map(|n| n.as_f64().map_or(f32::NAN, |n| n as f32)).collect();
                <[f32; 3]>::try_from(n)
                    .ok()
                    .filter(|n| n.iter().all(|n| n.abs() <= 180.0))
                    .map(|n| Vec3::from(n) * 1.0_f32.to_radians())
            };
            let (mut keys, mut good) = (Vec::<(f32, Vec3)>::new(), true);
            if let Some(stays) = three(v) {
                keys.push((0.0, stays));
                // It has no end of its own.
                layer.again = true;
            } else {
                let all = v.as_array().map(Vec::as_slice).unwrap_or_default();
                good = (1..=MOST_KEYS).contains(&all.len());
                for k in all {
                    let time = k.get(0).and_then(Json::as_f64).map(|t| t as f32).filter(|t| (0.0..=LONGEST).contains(t));
                    let key = time.zip(k.get(1).and_then(three)).filter(|k| keys.last().is_none_or(|l| l.0 < k.0));
                    good &= key.is_some();
                    keys.extend(key);
                }
            }
            if !good {
                self.say(&at, format!("needs degrees [down, left, right] like [-12, 0, 0], or 1 to {MOST_KEYS} keys [seconds, [-12, 0, 0]] in the order of time"));
                continue;
            }
            long = long.max(keys.last().map_or(0.0, |k| k.0));
            tracks.push((joint, keys));
        }
        if tracks.is_empty() {
            self.say(
                &format!("{at}.turns"),
                format!("needs a part of the body, like \"chest\", and up to {MOST_TURNED} of them"),
            );
            return None;
        }
        let count = (long * FRAMES_PER_SECOND).ceil() as usize + 1;
        if !self.takes(at, count * many) {
            return None;
        }
        // The axes are those of the whole figure, so that the same numbers mean the same for every model.
        let mut own = rig.rest();
        first.into_iter().for_each(|m| m.clip.mix(0.0, &mut own, |_| 1.0));
        let stands = rig.stand(&own);
        let mut frames = vec![Stand { size: Vec3::ONE, turn: Quat::IDENTITY, at: Vec3::ZERO }; count * many];
        for (joint, keys) in tracks {
            let j = &rig.joints[joint];
            let on = Stand::new(stands[j.parent] * j.from).turn;
            for n in 0..count {
                let now = long * n as f32 / (count - 1).max(1) as f32;
                let next = keys.partition_point(|k| k.0 <= now);
                let (from, to) = (next.checked_sub(1).map_or((0.0, Vec3::ZERO), |n| keys[n]), keys.get(next));
                let part = to.map_or(0.0, |to| (now - from.0) / (to.0 - from.0));
                let Vec3 { x, y, z } = from.1.lerp(to.map_or(from.1, |to| to.1), part * part * (3.0 - 2.0 * part));
                let by = Quat::from_rotation_y(y) * Quat::from_rotation_x(x) * Quat::from_rotation_z(z);
                frames[n * many + joint].turn = (on.inverse() * by * on).normalize();
            }
        }
        // One that stays has no length, but everything divides by it.
        let seconds = if long > 0.0 { long } else { 1.0 };
        let (name, faces, gone) = (String::new(), (Vec::new(), Vec::new()), Vec::new());
        let clip = Clip { name, frames, faces, seconds, whole: false, speed: None, strides: 1.0, ahead: 0.0, gone };
        Some((Arc::new(clip), Some(layer)))
    }

    /// Whether there is still room for so many joints in frames.
    fn takes(&mut self, at: &str, many: usize) -> bool {
        let left = self.room.checked_sub(many);
        if left.is_none() {
            self.say(at, "all movements together are too long");
        }
        self.room = left.unwrap_or(self.room);
        left.is_some()
    }

    /// They are looked through on every tick.
    pub(crate) fn many_layers(&mut self, at: &str, moves: &[Move]) {
        if moves.iter().filter(|m| m.layer.is_some()).count() > MOST {
            self.say(at, format!("a kind has up to {MOST} movements with \"adds\", \"only\" or \"turns\""));
        }
    }
}
