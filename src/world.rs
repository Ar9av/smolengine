//! The game format: reads `game.json` into plain data, and reports every mistake in it at once.

use crate::broken::{self, Breaks};
use crate::figure::{self, Bones, Clip, Figure, Fit, Move, Path, Set};
use crate::forces;
use crate::land::{self, Does, Land, Line, Stroke, Way};
use crate::links::Ways;
use crate::mesh::{self, Mesh};
use crate::mind::Mind;
use crate::play::TICKS_PER_SECOND;
use crate::puffs::{self, Emits, Weather};
use crate::rules::{EVENTS, LONGEST_FIELD, LONGEST_LIST};
use crate::sim::{self, MOST_SCENE, Rng, SCENE};
use crate::soft::{self, Soft};
use crate::sow::{self, Sown, Spot};
use crate::stance::{self, Low, Stance, When};
use crate::texture::{self, Grey, Icon, Texture};
use crate::timeline::{self, Timeline};
use crate::{audio, model};
use rapier3d::math::{Pose, Rotation, Vector};
use rapier3d::parry::bounding_volume::Aabb;
use rapier3d::parry::partitioning::{Bvh, BvhBuildStrategy};
use rapier3d::prelude::{Group as Layer, InteractionGroups};
use serde_json::{Map, Value as Json};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Display;
use std::rc::Rc;
use std::sync::Arc;

/// What a field can hold. Nothing else is allowed in, so a world can always be copied, compared and sent between threads.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    /// Another thing, by its id.
    Thing(Option<u32>),
    List(Vec<Value>),
    Map(Arc<Table>),
}

/// Values by their names.
pub type Table = BTreeMap<String, Value>;

impl Value {
    /// Whether it is a map or a list with maps.
    pub fn maps(&self) -> bool {
        matches!(self, Self::Map(_)) || matches!(self, Self::List(all) if all.iter().any(Self::maps))
    }

    fn type_name(&self) -> &'static str {
        match self {
            Self::Bool(_) => "true or false",
            Self::Int(_) | Self::Float(_) => "a number",
            Self::Text(_) => "text",
            Self::Thing(_) => "a thing",
            Self::List(_) => "a list",
            Self::Map(_) => "a map",
        }
    }

    /// How many values it has in it, in all.
    pub fn many(&self) -> usize {
        match self {
            Self::List(all) => all.iter().map(|v| 1 + v.many()).sum(),
            Self::Map(all) => all.values().map(|v| 1 + v.many()).sum(),
            _ => 0,
        }
    }

    /// This value for a field that holds `old`. One that was declared as 0.0 stays a fraction, or `me.time / 2` would
    /// sometimes round.
    pub fn like(self, old: &Self) -> Self {
        if let (Self::Float(_), Self::Int(n)) = (old, &self) { Self::Float(*n as f64) } else { self }
    }

    /// A field keeps the type it was declared with. Whole numbers and fractions count as one type.
    pub fn accepts(&self, new: &Self) -> Result<(), String> {
        if self.type_name() == new.type_name() {
            Ok(())
        } else if let Self::Thing(Some(_)) = new {
            Err(format!("it holds {}, not a thing: declare it as null to keep one", self.type_name()))
        } else {
            let new = if *new == Self::Thing(None) { "nothing" } else { new.type_name() };
            Err(format!("it holds {}, not {new}", self.type_name()))
        }
    }
}

impl Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Bool(v) => write!(f, "{v}"),
            Self::Int(v) => write!(f, "{v}"),
            Self::Float(v) => write!(f, "{}", (v * 100.0).round() / 100.0),
            Self::Text(v) => write!(f, "{v}"),
            // Not which one: its number means nothing to anybody.
            Self::Thing(v) => write!(f, "{}", if v.is_some() { "a thing" } else { "nothing" }),
            Self::List(all) => all.iter().enumerate().try_for_each(|(i, v)| write!(f, "{}{v}", if i > 0 { ", " } else { "" })),
            Self::Map(all) => {
                all.iter().enumerate().try_for_each(|(i, (k, v))| write!(f, "{}{k} {v}", if i > 0 { ", " } else { "" }))
            }
        }
    }
}

/// How a thing takes part in the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    None,
    Trigger,
    Fixed,
    Moving,
    Dynamic,
    Character,
    Soft,
}

const BODIES: [(&str, Body); 7] = [
    ("none", Body::None),
    ("trigger", Body::Trigger),
    ("fixed", Body::Fixed),
    ("moving", Body::Moving),
    ("dynamic", Body::Dynamic),
    ("soft", Body::Soft),
    ("character", Body::Character),
];

pub type Fields = Vec<(String, Value)>;

#[derive(Clone, Debug)]
pub struct Kind {
    pub name: String,
    pub shape: Option<String>,
    /// Its parts, if others touch these instead of one shape.
    pub solid: Solid,
    /// What is drawn instead of the shape: its parts, or a model already as large as the shape.
    pub model: Option<Mesh>,
    /// Where its light is, seen from its middle, and where its beam goes. Only what has a beam can have several.
    pub lamps: Vec<[[f32; 3]; 2]>,
    /// How wide its light is, in degrees, when it shines only to where the thing looks. 0: to all sides.
    pub beam: f32,
    /// Rough and metal, and a pattern: 0 is plain, the rest count from the start of `PATTERNS`.
    pub(crate) skin: [f32; 4],
    /// What is drawn of its parts when it is further away, see `mesh::SIMPLER`.
    pub far: Option<[Mesh; 3]>,
    /// The same as it is drawn near the camera, when that is finer than what rules and physics know.
    pub fine: Option<Mesh>,
    /// What lies under everything, if its shape is hills.
    pub land: Option<Arc<Land>>,
    /// The hills whose rivers have this water.
    pub river: Option<Arc<Land>>,
    /// How heavy it is, if that is not its size: a cube of 1 unit has 1.
    pub mass: Option<f32>,
    /// How heavy this water is. What is lighter for its size swims. 0: no water.
    pub liquid: f32,
    /// How strongly gravity pulls it, as a part of that of the game.
    pub gravity: f32,
    /// How fast what is inside goes along, and where to, seen from the thing.
    pub flow: [f32; 3],
    /// Smoke and the like.
    pub emits: Vec<Emits>,
    /// How high grass grows on it. 0: none.
    pub grass: f32,
    /// Whether its light throws shadows.
    pub shadows: bool,
    pub wheels: Option<Wheels>,
    /// What stands above its things on the screen: one line or box, and all in it.
    pub label: Vec<Hud>,
    /// What makes it break into its own pieces.
    pub breaks: Option<Breaks>,
    /// The kind whose pieces these are. Such a kind is in no file, and comes after all others.
    pub of: Option<usize>,
    /// The points that it is made of, if it is soft.
    pub soft: Option<Arc<Soft>>,
    /// The movements of its model.
    pub figure: Option<Figure>,
    /// What it can do with its whole body, like standing and crouching. Mostly none.
    pub stances: Vec<Stance>,
    /// Its senses, and what it does about what it knows.
    pub mind: Option<Arc<Mind>>,
    /// What it is to those on a way, and how it goes around others.
    pub ways: Ways,
    /// What `check` says about its model.
    pub note: Option<String>,
    pub body: Body,
    /// What goes through what, as the physics engine wants it.
    pub layer: InteractionGroups,
    pub bounce: f32,
    pub friction: f32,
    pub paint: Paint,
    pub fields: Fields,
}

impl Kind {
    /// Whether there is something of it that others can touch.
    pub fn has_shape(&self) -> bool {
        self.shape.is_some() || !self.solid.is_empty()
    }

    /// Whether it is laid of bricks, which are at the start of `PATTERNS`.
    pub(crate) fn is_bricks(&self) -> bool {
        self.skin[1] == 1.0
    }

    /// Whether a field can have this value, if it is the one for the stance.
    pub fn has_stance(&self, field: &str, v: &Value) -> Result<(), String> {
        let known = || self.stances.iter().map(|s| s.name.as_str());
        match v {
            Value::Text(t) if field == stance::FIELD && !self.stances.is_empty() && !known().any(|n| n == t) => {
                Err(unknown("stance", t, known()))
            }
            _ => Ok(()),
        }
    }

    /// What is drawn.
    pub fn mesh(&self) -> Cow<'_, Mesh> {
        if let Some(soft) = &self.soft {
            return Cow::Owned(soft.mesh.clone().skin(self.skin));
        }
        let shape = || self.shape.as_ref().and_then(|s| mesh::shape(s).ok()).unwrap_or_default().skin(self.skin);
        self.model.as_ref().map_or_else(|| Cow::Owned(shape()), Cow::Borrowed)
    }

    /// The same, but rocks are finer. Only for pictures: how high a thing stands comes from `mesh`.
    pub fn drawn(&self) -> Cow<'_, Mesh> {
        let plain = self.model.is_none() && self.soft.is_none() && self.skin[1] != crate::picture::LEAVES;
        let rock = || mesh::fine(self.shape.as_ref().filter(|_| plain)?).map(|m| m.skin(self.skin));
        self.fine.as_ref().map(Cow::Borrowed).or_else(|| rock().map(Cow::Owned)).unwrap_or_else(|| self.mesh())
    }

    /// One of the three looks with fewer corners, for a thing that is further away. None: it has no simpler look.
    pub fn rough(&self, look: usize) -> Option<Mesh> {
        let round = |s: &&String| {
            let simpler = ["sphere", "capsule", "cylinder", "cone", "dome", "rock", "turned"];
            simpler.iter().copied().chain(crate::tree::PLANTS.map(|p| p.0)).any(|r| s.starts_with(r))
        };
        let leaves = self.skin[1] == crate::picture::LEAVES;
        let shape = || Some(mesh::rough(self.shape.as_ref().filter(round)?, mesh::SIMPLER[look], leaves).ok()?.skin(self.skin));
        if self.model.is_some() { Some(self.far.as_ref()?[look].clone()) } else { shape().filter(|_| self.soft.is_none()) }
    }

    /// From its middle down to what it stands on, and half its width and depth there.
    fn feet(&self) -> [f32; 3] {
        let plant = || mesh::parse(self.shape.as_ref()?).ok().and_then(|(name, n)| Some((n[0], crate::tree::trunk(name, n[0])?)));
        if let Some((high, wide)) = plant() {
            return [high / 2.0, wide, wide];
        }
        let solid = self.shape.as_ref().and_then(|s| mesh::shape(s).ok());
        let mesh = solid.map_or_else(|| self.mesh(), Cow::Owned);
        let most = |f: fn([f32; 3]) -> f32| mesh.vertices.iter().map(|v| f(v.at)).fold(0.0, f32::max);
        [most(|p| -p[1]), most(|p| p[0].abs()), most(|p| p[2].abs())]
    }
}

/// How a thing looks. Colors are the number in `#rrggbb`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paint {
    pub color: u32,
    /// Those of `LOOKS`: glow, how far its light reaches (0 is no light), how bright that is, how large it is drawn,
    /// how much hides what is behind it, and how far its rings go around.
    pub looks: [f32; 6],
}

/// What rules can change about how a thing looks, besides its color: the name, the usual value and the most.
pub const LOOKS: [(&str, f32, f32); 6] = [
    ("glow", 0.0, 100.0),
    ("light", 0.0, 100.0),
    ("bright", 1.0, 20.0),
    ("size", 1.0, 100.0),
    ("opacity", 1.0, 1.0),
    ("arc", 1.0, 1.0),
];

/// The number in a color like "#ff8a3d".
pub fn hex(text: &str) -> Option<u32> {
    let h = text.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    u32::from_str_radix(h, 16).ok()
}

/// The light of a color. Only for pictures: systems can differ in the last digit.
pub fn linear(color: u32) -> [f32; 3] {
    [color >> 16, color >> 8, color].map(|c| {
        let c = (c & 255) as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    })
}

/// How the camera goes with what it follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// Always from the same side.
    Fixed,
    /// Turns with it, from behind.
    Behind,
    /// Sees what it sees.
    Eyes,
}

#[derive(Clone, Debug)]
pub struct Look {
    /// Where the sunlight comes from.
    pub sun: [f32; 3],
    /// Its color, which is also its strength: black is no sun.
    pub sunlight: u32,
    pub sky: u32,
    /// The distance at which most of a thing is hidden. 0 is no fog.
    pub fog: f32,
    /// Where the camera is, seen from what it follows.
    pub camera: Option<[f32; 3]>,
    /// For the first and the second player.
    pub follow: [Option<usize>; 2],
    pub view: View,
    pub weather: Weather,
    /// A sky with clouds, and light and colors as on film.
    pub real: bool,
    /// Exposure, contrast and saturation, all usually 1, and how far away the camera is sharp. 0 is everywhere.
    pub film: [f32; 4],
    /// The color of a glass before the camera.
    pub tint: u32,
}

#[derive(Clone, Debug)]
pub struct Wheels {
    /// What is drawn for each.
    pub kind: usize,
    /// The front ones first. In the middle there is one on each axle, as under a bicycle, and otherwise there are two.
    pub places: Vec<[f32; 3]>,
    pub radius: f32,
    /// The highest speed.
    pub speed: f32,
    pub grip: f32,
    /// The highest speed in each gear. Without any it pulls as if it had endless ones.
    pub gears: Vec<f32>,
    /// How much faster it gets in a second at the most, in the first gear.
    pub pull: f32,
    /// For each wheel: whether the engine turns it, and how far it steers, below 0 the other way.
    pub ways: Vec<(bool, f32)>,
    /// How stiff the springs are and how much they are damped, in front and behind. 1: as usual.
    pub springs: [[f32; 2]; 2],
    /// How much of its grip is left on some kinds of ground.
    pub on: Vec<(usize, f32)>,
}

/// One thing in a level, as written.
#[derive(Clone, Debug)]
pub struct Place {
    pub kind: usize,
    pub at: [f32; 3],
    pub turn: f32,
    /// The kind's fields, with this thing's own values filled in.
    pub fields: Vec<Value>,
    /// If it looks different from its kind.
    pub paint: Option<Paint>,
    /// One of many that grow on the hills.
    pub scattered: bool,
}

impl Place {
    pub fn pose(&self) -> Pose {
        Pose::from_parts(self.at.into(), Rotation::from_rotation_y(self.turn.to_radians()))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Budget {
    pub draws: usize,
    pub triangles: usize,
    pub script: u64,
}

/// How the lines in a box stand.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Form {
    /// No box, but a line.
    #[default]
    Line,
    Row,
    Column,
    /// In so many columns, or as many as fit with 0.
    Grid(usize),
}

/// How wide or high something on the screen is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Long {
    /// In dots, of which a letter is 7 high.
    Dots(f32),
    /// A part of the box that it is in, or of the screen.
    Part(f32),
    /// What the others in its row leave.
    Rest,
}

/// How a line of the HUD looks where it does not look as usual.
#[derive(Clone, Copy, Debug, Default)]
pub struct Style {
    pub wide: Option<Long>,
    pub high: Option<Long>,
    /// How far it is moved from its place, to the right and down.
    pub shift: [Option<Long>; 2],
    pub fill: Option<[f32; 4]>,
    pub border: Option<[f32; 4]>,
    /// The radius of its corners, the space between its edge and what is in it, and that between the lines in it, all in dots.
    pub round: Option<f32>,
    pub pad: Option<f32>,
    pub gap: Option<f32>,
    /// How much cannot be seen.
    pub clear: f32,
    /// How high its large letters are, in dots.
    pub letters: Option<f32>,
    /// 0 is at the left, 1 at the right.
    pub align: Option<f32>,
    /// It grows for a moment when its text or its bar changes.
    pub pops: bool,
    /// So many seconds after such a change it is gone.
    pub fades: f32,
}

/// What a line of the HUD lets a player change: a field of the game, and which values it can get.
#[derive(Clone, Debug)]
pub struct Sets {
    pub field: usize,
    pub how: How,
}

#[derive(Clone, Debug, PartialEq)]
pub enum How {
    /// From here to there, in such steps.
    Slide([f64; 3]),
    Switch,
    /// One of these, or its number if the field holds one.
    Choice(Vec<String>),
    /// The number of a line of the list in this field.
    Pick(usize),
}

impl Sets {
    /// How many values there are to choose from.
    pub fn many(&self, values: &[Value]) -> u32 {
        match &self.how {
            How::Slide([from, to, step]) => ((to - from) / step + 1e-6) as u32 + 1,
            How::Switch => 2,
            How::Choice(all) => all.len() as u32,
            How::Pick(list) => {
                if let Value::List(all) = &values[*list] {
                    all.len() as u32
                } else {
                    0
                }
            }
        }
    }

    /// Which of them the field has now, or the closest one.
    pub fn now(&self, values: &[Value]) -> u32 {
        let number = match &values[self.field] {
            Value::Bool(b) => f64::from(u8::from(*b)),
            Value::Int(n) => *n as f64,
            Value::Float(n) => *n,
            Value::Text(t) => {
                if let How::Choice(all) = &self.how {
                    all.iter().position(|c| c == t).unwrap_or(0) as f64
                } else {
                    0.0
                }
            }
            _ => 0.0,
        };
        let n = if let How::Slide([from, _, step]) = self.how { ((number - from) / step).round() } else { number };
        (n.max(0.0) as u32).min(self.many(values).saturating_sub(1))
    }

    /// The value with this number. None: there is none, because it comes from another computer, or the list got shorter.
    pub fn value(&self, n: u32, values: &[Value]) -> Option<Value> {
        let old = &values[self.field];
        (n < self.many(values)).then(|| match &self.how {
            How::Slide([from, _, step]) => {
                // So that it is 0.3, and not 0.30000000000000004.
                let v = ((from + step * f64::from(n)) * 1e6).round() / 1e6;
                if v.fract() == 0.0 { Value::Int(v as i64).like(old) } else { Value::Float(v) }
            }
            How::Switch => Value::Bool(n == 1),
            How::Choice(all) if matches!(old, Value::Text(_)) => Value::Text(all[n as usize].clone()),
            How::Choice(_) | How::Pick(_) => Value::Int(n.into()).like(old),
        })
    }
}

/// A picture on the screen.
#[derive(Clone, Debug)]
pub enum Shown {
    /// Its place in `Game::icons`.
    One(usize),
    /// A text with { } that gives its name in `Game::pictures`.
    Named(String),
}

/// How everything on the screen looks that does not say it itself.
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    /// Letters for games that look real.
    pub smooth: bool,
    pub color: u32,
    /// Of what has the light, sliders and switches.
    pub light: Option<[f32; 4]>,
    pub fill: Option<[f32; 4]>,
    pub border: Option<[f32; 4]>,
    pub round: Option<f32>,
}

/// A line on the screen, or a box with others in it.
#[derive(Clone, Debug, Default)]
pub struct Hud {
    pub text: String,
    pub at: String,
    pub form: Form,
    /// Where the lines in it are in the same list.
    pub inside: Vec<usize>,
    /// It is in another one.
    pub within: bool,
    pub style: Style,
    pub sets: Option<Sets>,
    /// Of the list in `each` only the value with the number in this field.
    pub only: Option<usize>,
    /// Above a thing that is further away from what the camera looks at, it is not there.
    pub far: f32,
    /// It is only there while this field is not 0, false or empty.
    pub when: Option<usize>,
    /// A game field drawn as a bar, and the value at which it is full.
    pub bar: Option<(usize, f32)>,
    /// A control that a click on this presses.
    pub button: Option<usize>,
    pub color: u32,
    /// A picture before the text, and how high it is in dots.
    pub picture: Option<(Shown, f32)>,
    /// The game field with a list that has one line for each of its values.
    pub each: Option<usize>,
    /// The menu that must be open.
    pub menu: Option<usize>,
}

/// One of the game's own sounds.
#[derive(Clone, Debug)]
pub struct Sound {
    pub name: String,
    /// What it is made of, which can also be a file in `waves`.
    pub text: String,
    pub volume: f32,
    /// It goes on until a rule ends it.
    pub loops: bool,
    /// From so far away nobody hears it, if it has a place.
    pub far: f32,
    pub seconds: f32,
    /// The place of its group in `groups`.
    pub group: Option<usize>,
}

/// Sounds that are made louder or quieter together.
#[derive(Clone, Debug)]
pub struct SoundGroup {
    pub name: String,
    pub volume: f32,
    /// The group that makes this one quieter while it is heard, and how loud this one is then.
    pub under: Option<(usize, f32)>,
}
pub const MOST_GROUPS: usize = 8;

/// Gives the content of a file in the game's folder.
pub type Load<'a> = &'a dyn Fn(&str) -> Result<Vec<u8>, String>;

#[derive(Clone, Debug)]
pub struct Game {
    pub name: String,
    pub gravity: f32,
    /// In units per second. It only moves cloth.
    pub wind: [f32; 3],
    pub controls: Vec<(String, Vec<String>)>,
    pub fields: Fields,
    /// What rules read with `tables()`.
    pub tables: Arc<Table>,
    /// Those of the fields that stay when the game is closed.
    pub saved: Vec<usize>,
    pub sounds: Vec<Sound>,
    pub groups: Vec<SoundGroup>,
    /// Whether walls and rooms change what one hears.
    pub acoustics: bool,
    pub waves: BTreeMap<String, Vec<u8>>,
    pub look: Look,
    pub budget: Budget,
    pub kinds: Vec<Kind>,
    pub timelines: Vec<Timeline>,
    pub textures: Vec<Texture>,
    /// What lies on surfaces over their first look. Each thing knows its own by how metal it is, see `COVERED`.
    pub covers: Vec<Cover>,
    /// The pictures that say where these are, and where plants grow on wide hills.
    pub masks: Vec<Arc<Grey>>,
    /// Pictures that the world follows from. Made smaller, they would give another one.
    pub exact: Vec<String>,
    pub levels: Vec<(String, Vec<Place>)>,
    /// For each level what grows on hills that are too wide to hold all of it.
    pub sown: Vec<Vec<Sown>>,
    /// For each level the files whose things are only there while a player is near.
    pub spots: Vec<Vec<Spot>>,
    pub first: usize,
    /// Also the lines in boxes, each after its box.
    pub hud: Vec<Hud>,
    /// The names of the menus that lines of the HUD are in.
    pub menus: Vec<String>,
    /// The pictures on the screen, and the names of some of them.
    pub icons: Vec<Icon>,
    pub pictures: BTreeMap<String, usize>,
    pub theme: Theme,
    /// The words when the game is won, and when it is lost.
    pub end: [String; 2],
    /// What `check` says about the levels.
    pub notes: Vec<String>,
    /// Another number when one of the files with things for levels changes.
    pub pages: u64,
    /// The text of `game.rhai`.
    pub rules: String,
    /// Whether the rules ask where a player points.
    pub aims: bool,
}

/// Whether a control can have this key.
pub fn is_key(name: &str) -> bool {
    let single = name.len() == 1 && name.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
    single || NAMED_KEYS.contains(&name)
}

/// What is known while the lines of the HUD are read.
#[derive(Default)]
struct Screen<'a> {
    fields: &'a [(String, Value)],
    controls: &'a [(String, Vec<String>)],
    all: Vec<Hud>,
    menus: Vec<String>,
    icons: Vec<Icon>,
    pictures: BTreeMap<String, usize>,
    /// These stand above a thing, where nobody presses anything.
    label: bool,
    /// Of texts that do not say it.
    color: u32,
}

/// What every thing has, on top of its declared fields.
pub const BUILT_IN: [&str; 16] =
    ["x", "y", "z", "vx", "vy", "vz", "turn", "kind", "grounded", "color", "glow", "light", "bright", "size", "opacity", "arc"];
const ANCHORS: [&str; 9] = ["top left", "top", "top right", "left", "center", "right", "bottom left", "bottom", "bottom right"];
const PATTERNS: [&str; 13] = [
    "bricks", "checks", "stripes", "cobbles", "planks", "tiles", "grass", "water", "grain", "cracks", "shingles", "land",
    "leaves",
];
/// Faster than this, a flow would carry things through walls.
const MOST_FLOW: f32 = 30.0;
/// The number of the pattern "land".
const LAND: f32 = 12.0;
/// The pattern of the first texture, as in shader.wgsl.
pub(crate) const TEXTURES: f32 = 100.0;
const NAMED_KEYS: [&str; 24] = [
    "Space",
    "Enter",
    "Tab",
    "Escape",
    "Shift",
    "Control",
    "Alt",
    "Left",
    "Right",
    "Up",
    "Down",
    "Mouse",
    "MouseRight",
    "PadA",
    "PadB",
    "PadX",
    "PadY",
    "PadL1",
    "PadR1",
    "PadL2",
    "PadR2",
    "PadL3",
    "PadR3",
    "PadSelect",
];

/// Four times what `Layer` in shader.wgsl says.
pub type Cover = [f32; 20];
/// Layers in a game, and on one surface.
pub const MOST_COVERS: usize = 16;
const MOST_OVER: usize = 4;
/// How metal a surface is goes up to 1. To it comes so many times the number of its first layer, times 8, and how many it has.
pub(crate) const COVERED: f32 = 2.0;
/// What a material can say, and how long it can be.
const MATERIAL: [&str; 7] = ["color", "glow", "pattern", "texture", "rough", "metal", "layers"];
const LONGEST_MATERIAL: usize = 5000;
/// And as often as it is used.
const MOST_MATERIAL: usize = 1_000_000;

impl Game {
    /// Why a browser does not take it. There models can have fewer corners.
    pub fn in_browser(&self) -> Result<(), String> {
        let corners = |k: &Kind| k.fine.as_ref().or(k.model.as_ref()).map_or(0, |m| m.vertices.len());
        let most = self.kinds.iter().max_by_key(|k| corners(k)).filter(|k| corners(k) > model::MOST_IN_BROWSER);
        if let Some(k) = most {
            let (many, most) = (corners(k), model::MOST_IN_BROWSER);
            return Err(format!("the model of {} has {many} corners, and a browser takes up to {most}", k.name));
        }
        let all: usize = self.kinds.iter().map(corners).sum();
        if all > MOST_IN_BROWSER {
            return Err(format!("all models together have {all} corners, and a browser takes up to {MOST_IN_BROWSER}"));
        }
        Ok(())
    }

    /// Whether the layers of some ground hide it here, so that no grass grows. `at`: x and z seen from its middle, how high it is in
    /// the world, and how much it faces up. Their ragged edges only the graphics card knows.
    pub fn hidden(&self, kind: &Kind, [x, high, z]: [f32; 3], flat: f32) -> bool {
        let code = (kind.skin[3] / COVERED) as usize;
        let steep = libm::acosf(flat.clamp(-1.0, 1.0)).to_degrees();
        self.covers.iter().skip(code / 8).take(code % 8).any(|l| {
            let only = |g: &Arc<Grey>| g.over([l[18], 1.0, l[19]], x, z) > 0.5;
            (l[8]..=l[9]).contains(&steep)
                && (l[10]..=l[11]).contains(&high)
                && l[14] > 0.5
                && (l[7] < 0.5 || self.masks.get(l[7] as usize - 1).is_some_and(only))
        })
    }

    pub fn parse(json: &str, rules: &str) -> Result<Self, Vec<String>> {
        Self::open(json, rules, &|_| Err("this game was opened without its folder".into()))
    }

    /// The same for a game that has files in its folder.
    pub fn open(json: &str, rules: &str, load: Load) -> Result<Self, Vec<String>> {
        let (mut r, root) = Reader::open("game.json", json)?;
        let game = Self { rules: rules.to_string(), aims: crate::aim::asks(rules), ..r.game(&root, load) };
        r.finish(game)
    }

    /// How much faster a kind falls with each second.
    pub fn pull(&self, kind: usize) -> f32 {
        self.gravity * self.kinds[kind].gravity
    }

    /// Whether things of these two kinds go through each other.
    pub fn passes(&self, a: usize, b: usize) -> bool {
        !self.kinds[a].layer.test(self.kinds[b].layer)
    }

    /// Whether rules can come upon maps, whose keys can be any name.
    pub fn maps(&self) -> bool {
        let mut fields = self.kinds.iter().flat_map(|k| &k.fields).chain(&self.fields);
        !self.tables.is_empty() || fields.any(|f| f.1.maps())
    }

    pub fn letters(&self) -> &'static crate::text::Letters {
        crate::text::letters(self.theme.smooth)
    }

    /// Which line of the HUD sets this field, and which of its values this text is. For a list, the lines count from 0.
    pub fn setting(&self, name: &str, to: &str) -> Result<(usize, u32), String> {
        let names = || self.hud.iter().filter_map(|h| h.sets.as_ref()).map(|s| self.fields[s.field].0.as_str());
        let found =
            self.hud.iter().enumerate().find_map(|(i, h)| Some((i, h.sets.as_ref().filter(|s| self.fields[s.field].0 == name)?)));
        let Some((line, sets)) = found else {
            return Err(unknown("slider, switch, choice or \"pick\"", name, names()));
        };
        let n = match &sets.how {
            How::Slide([from, to_, step]) => {
                let v = to.parse::<f64>().ok().filter(|v| (*from..=*to_).contains(v));
                v.map(|v| ((v - from) / step).round() as u32).ok_or(format!("a number from {from} to {to_}"))
            }
            How::Switch => ["false", "true"].iter().position(|t| *t == to).map(|n| n as u32).ok_or("true or false".to_string()),
            How::Choice(all) => all.iter().position(|t| t == to).map(|n| n as u32).ok_or(format!("one of {}", all.join(", "))),
            How::Pick(_) => to.parse().map_err(|_| "the number of a line of the list, from 0".to_string()),
        };
        n.map(|n| (line, n)).map_err(|needs| format!("{name} needs {needs}, not \"{to}\""))
    }

    /// Whether a control has this key.
    pub fn uses(&self, key: &str) -> bool {
        self.controls.iter().any(|c| c.1.iter().any(|k| k == key))
    }

    pub fn kind(&self, name: &str) -> Option<usize> {
        self.kinds.iter().position(|k| k.name == name)
    }

    pub fn kind_names(&self) -> impl Iterator<Item = &str> {
        self.kinds.iter().map(|k| k.name.as_str())
    }
}

/// These keep a game from somebody else from taking all memory.
const MOST_MISTAKES: usize = 100;
/// In seconds.
const MOST_SOUND: f32 = 300.0;
const MOST_IN_BROWSER: usize = 1_000_000;
const MOST_CORNERS: usize = if cfg!(target_arch = "wasm32") { MOST_IN_BROWSER } else { 3_000_000 };
/// Files in a level whose things come and go.
const MOST_SPOTS: usize = 1000;
/// Kinds of hills in a game, and things in all levels together.
const MOST_LANDS: usize = 8;
const MOST_PLACES: usize = 100_000;
/// Pictures for heights and for where things grow. Each can take 8 MB.
const MOST_GREYS: usize = 8;
/// How deep files with things for a level can lie in each other.
const DEEPEST: usize = 4;
/// Maps in maps and lists in a field.
pub const DEEPEST_FIELD: usize = 3;
/// Values in all tables of a game.
const MOST_ROWS: usize = 10_000;
const TABLES: &str = "tables";
/// The shape of a kind that is the water of all rivers.
const RIVER: &str = "river";
/// Earth that feet and wheels keep bare.
const WORN: u32 = 0x8a7350;
/// Shapes, and where they are in their thing.
type Solid = Vec<(Pose, String)>;
/// Parts of a kind that others touch.
const MOST_SOLID: usize = 100;
/// Lamps of one thing with a beam.
const MOST_LAMPS: usize = 8;
/// How many kinds of plants can grow on wide hills.
const MOST_SOWN: usize = 100;
/// The same for what grows on wide hills: how many things there are at once, and for each unit of area, of which kind.
fn crowded(kinds: &[Kind], dense: &[(f32, f32, usize)]) -> bool {
    let wide = |k: usize| {
        let k = &kinds[k];
        let around = sim::solid((k.body == Body::Fixed).then_some(k)?)?.compute_local_bounding_sphere();
        Some(around.radius * 2.0)
    };
    let all: Vec<[f32; 3]> = dense.iter().filter_map(|d| Some([d.0, d.1, wide(d.2)?])).collect();
    // Around each one of the first, as many of the second as fit there.
    let pairs = all.iter().flat_map(|a| all.iter().map(move |b| a[0] * (b[1] * (a[2] + b[2]).powi(2)).min(b[0])));
    pairs.sum::<f32>() / 2.0 > 1e7
}

/// How far from the middle of a level something can begin.
const FAR: f32 = 25000.0;
/// Whether so many solid things overlap that the physics engine would fill the memory with pairs of them.
fn piled(kinds: &[Kind], places: &[Place]) -> bool {
    const MOST: usize = 10_000_000;
    if places.len() * places.len() / 2 <= MOST {
        return false;
    }
    let solid = |k: &Kind| k.land.is_none() && !matches!(k.body, Body::None | Body::Trigger | Body::Soft);
    let shapes: Vec<_> = kinds.iter().map(|k| solid(k).then(|| sim::solid(k)).flatten()).collect();
    let boxes = places.iter().filter_map(|p| {
        let turn = Rotation::from_rotation_y(p.turn.to_radians());
        Some(shapes[p.kind].as_ref()?.compute_aabb(&Pose::from_parts(p.at.into(), turn)))
    });
    let boxes: Vec<Aabb> = boxes.collect();
    let tree = Bvh::from_leaves(BvhBuildStrategy::Binned, &boxes);
    // Each pair is found twice.
    boxes.iter().flat_map(|b| tree.intersect_aabb(b)).nth(MOST * 2).is_some()
}

/// How much looking for places `scatter` may do in a game.
const MOST_LOOKING: usize = 200_000_000;

/// Parts as one mesh, usually and near the camera, and then their simpler looks.
type Parts = ([Mesh; 2], [Mesh; 3]);

/// Collects mistakes instead of stopping at the first one. Each is `file: where: what`.
pub(crate) struct Reader {
    file: String,
    pub said: Vec<String>,
    /// Corners of all kinds so far.
    corners: usize,
    /// What each was called in the game, and what it is.
    textures: Vec<(String, Texture)>,
    /// For each list of layers its text, and which of these it has.
    covered: Vec<(String, f32)>,
    /// How many letters all materials have, as often as they were used.
    worn: usize,
    covers: Vec<Cover>,
    masks: Vec<Arc<Grey>>,
    /// Pictures for heights and for where things grow, by their files. None: something was wrong with it.
    greys: BTreeMap<String, Option<Arc<Grey>>>,
    /// By their files. None: something was wrong with it.
    models: BTreeMap<String, Option<model::Model>>,
    /// The bones of files that only give movements.
    movers: BTreeMap<String, Option<Rc<Bones>>>,
    /// The movements that were worked out, by their file, their number, and what was done to them.
    clips: BTreeMap<(String, usize, Path), Option<Arc<Clip>>>,
    /// How many kinds have movements, and how much room is left for all of these.
    figures: usize,
    /// Corners in the faces of all kinds.
    moved: usize,
    pub(crate) room: usize,
    lands: usize,
    /// Whether some are too wide to be stored.
    wide: bool,
    sown: Vec<Vec<Sown>>,
    spots: Vec<Vec<Spot>>,
    looking: usize,
    /// What `check` says about the levels.
    notes: Vec<String>,
    /// What is in the files that levels name, how many entries came from there, and a number that follows from all their bytes.
    files: BTreeMap<String, Vec<Json>>,
    brought: usize,
    /// How much work is left for the strokes of brushes.
    brushed: usize,
    pages: u64,
}

/// How the things of a file were moved: where its middle is, and how it is turned.
#[derive(Clone, Copy, Default)]
struct Group {
    at: [f32; 3],
    turn: f32,
    /// Its height counts from the ground of the hills here.
    on: Option<[f32; 2]>,
    /// The number of the place that comes and goes, and that this is a part of.
    spot: Option<usize>,
}

impl Group {
    fn put(&self, p: [f32; 3]) -> [f32; 3] {
        let turn = Rotation::from_rotation_y(self.turn.to_radians());
        (Pose::from_parts(self.at.into(), turn) * Vector::from(p)).into()
    }
}

/// Something in the list of a level: what messages call it, itself, and for that of another file how it was moved.
struct Entry<'a> {
    name: String,
    json: &'a Json,
    group: Option<Group>,
}

/// One movement as a kind names it.
struct Wanted<'a> {
    /// Where that is, for messages.
    at: String,
    name: String,
    which: usize,
    /// What else is said about it.
    more: Option<&'a Map<String, Json>>,
    /// How fast to the left and ahead it is the right one, if it is one of many.
    steps: Option<[f32; 2]>,
}

/// Instead of the number of a movement in a file: it is in game.json.
const WRITTEN: usize = usize::MAX;

/// The stances of a kind with their names, in their order: the first is how it begins.
fn each_stance(kind: &Json) -> impl Iterator<Item = (&str, &Json)> {
    let all = kind.get("stances").and_then(Json::as_array).into_iter().flatten();
    all.filter_map(|s| Some((s.get("name")?.as_str()?, s)))
}

/// What `steps` in the movements of a kind can say, and which way that is.
const WAYS: [(&str, [f32; 2]); 4] = [("ahead", [0.0, 1.0]), ("back", [0.0, -1.0]), ("left", [1.0, 0.0]), ("right", [-1.0, 0.0])];

/// Whether an entry of a level stands for all that is in a file. A kind can have a field with this name too.
fn names_file(v: &Json) -> bool {
    v.get("file").is_some() && v.get("kind").is_none()
}

impl Reader {
    pub fn open(file: &str, json: &str) -> Result<(Self, Map<String, Json>), Vec<String>> {
        let root = serde_json::from_str(json).map_err(|e| vec![format!("{file}: not valid JSON: {e}")])?;
        if let Some(twice) = repeated(json) {
            return Err(vec![format!("{file}:{twice}")]);
        }
        let Json::Object(root) = root else { return Err(vec![format!("{file}: must be one {{ ... }} object")]) };
        let new = Self {
            file: file.to_string(),
            said: Vec::new(),
            corners: 0,
            textures: Vec::new(),
            covered: Vec::new(),
            worn: 0,
            covers: Vec::new(),
            masks: Vec::new(),
            greys: BTreeMap::new(),
            models: BTreeMap::new(),
            movers: BTreeMap::new(),
            clips: BTreeMap::new(),
            figures: 0,
            moved: 0,
            room: figure::ROOM,
            lands: 0,
            wide: false,
            sown: Vec::new(),
            spots: Vec::new(),
            looking: 0,
            notes: Vec::new(),
            files: BTreeMap::new(),
            brought: 0,
            brushed: land::MOST_WORK,
            pages: 0,
        };
        Ok((new, root))
    }

    /// The value, if nothing was wrong.
    pub fn finish<T>(self, value: T) -> Result<T, Vec<String>> {
        if self.said.is_empty() { Ok(value) } else { Err(self.said) }
    }

    pub fn say(&mut self, at: &str, what: impl Display) {
        self.tell(at, &what);
    }

    fn tell(&mut self, at: &str, what: &dyn Display) {
        // What a level brings from another file begins with the name of that.
        let here = if at.contains(".json: ") { String::new() } else { format!("{}: ", self.file) };
        let said = format!("{here}{}: {what}", at.trim_end_matches(": "));
        if self.said.len() < MOST_MISTAKES && !self.said.contains(&said) {
            self.said.push(said);
        }
    }

    pub fn only(&mut self, root: &Map<String, Json>, known: &[&str]) {
        for key in root.keys().filter(|k| !known.contains(&k.as_str())) {
            self.say(key, unknown("setting", key, known.iter().copied()));
        }
    }

    /// The members of an object, after reporting any that are not in `known`.
    pub(crate) fn object<'a>(&mut self, at: &str, v: Option<&'a Json>, known: &[&str]) -> Vec<(&'a str, &'a Json)> {
        let Some(v) = v else { return Vec::new() };
        let Json::Object(map) = v else {
            self.say(at, "must be { ... }");
            return Vec::new();
        };
        for key in map.keys().filter(|k| !known.is_empty() && !known.contains(&k.as_str())) {
            self.say(at, unknown("setting", key, known.iter().copied()));
        }
        map.iter().map(|(k, v)| (k.as_str(), v)).collect()
    }

    pub fn list<'a>(&mut self, at: &str, v: Option<&'a Json>) -> &'a [Json] {
        match v {
            None => &[],
            Some(Json::Array(list)) => list,
            Some(_) => {
                self.say(at, "must be [ ... ]");
                &[]
            }
        }
    }

    pub fn number(&mut self, at: &str, v: Option<&Json>, default: f32, from: f32, to: f32) -> f32 {
        match v.map(|v| v.as_f64().map(|n| n as f32)) {
            None => default,
            Some(Some(n)) if (from..=to).contains(&n) => n,
            Some(_) => {
                self.say(at, format!("must be a number from {from} to {to}"));
                default
            }
        }
    }

    pub fn text<'a>(&mut self, at: &str, v: Option<&'a Json>) -> &'a str {
        match v {
            Some(Json::String(s)) if !s.trim().is_empty() => s,
            None => {
                self.say(at, "is missing");
                ""
            }
            _ => {
                self.say(at, "must be text");
                ""
            }
        }
    }

    pub(crate) fn position(&mut self, at: &str, v: Option<&Json>) -> [f32; 3] {
        let numbers: Vec<f32> =
            v.and_then(Json::as_array).into_iter().flatten().filter_map(Json::as_f64).map(|n| n as f32).collect();
        let whole = v.and_then(Json::as_array).is_some_and(|a| a.len() == 3);
        match numbers[..] {
            [x, y, z] if whole && numbers.iter().all(|n| n.abs() <= FAR) => [x, y, z],
            _ => {
                self.say(at, format!("must be [x, y, z], each from -{FAR} to {FAR}"));
                [0.0; 3]
            }
        }
    }

    fn color(&mut self, at: &str, v: Option<&Json>) -> Option<u32> {
        let found = v?.as_str().and_then(hex);
        if found.is_none() {
            self.say(at, "must be a color like \"#ff8a3d\"");
        }
        found
    }

    fn flag(&mut self, at: &str, v: Option<&Json>) -> bool {
        let Some(v) = v else { return false };
        v.as_bool().unwrap_or_else(|| {
            self.say(at, "must be true or false");
            false
        })
    }

    /// How something looks, where it does not look as before.
    fn paint(&mut self, at: &str, v: &Json, mut old: Paint) -> Paint {
        old.color = self.color(&format!("{at}.color"), v.get("color")).unwrap_or(old.color);
        for (now, (name, _, most)) in old.looks.iter_mut().zip(LOOKS) {
            *now = self.number(&format!("{at}.{name}"), v.get(name), *now, 0.0, most);
        }
        old
    }

    /// Glow (below 0 for that of the thing), pattern, rough and metal.
    fn skin(&mut self, at: &str, v: &Json, [glow, pattern, rough, metal]: [f32; 4], load: Load) -> [f32; 4] {
        // Layers and how metal it is are one number, and each can come from the thing that this is a part of.
        let old = (metal / COVERED).floor() * COVERED;
        let over = self.layers(at, v, load).unwrap_or(old);
        self.one_of(&format!("{at}.pattern"), "pattern", v.get("pattern"), &PATTERNS);
        let found = PATTERNS.iter().position(|p| v.get("pattern").is_some_and(|v| v == p));
        let (mut found, mut rough) = (found.map(|i| i as f32 + 1.0), rough);
        if let Some(t) = v.get("texture") {
            if found.is_some() {
                self.say(at, "has a pattern and a texture, and only one can be drawn");
            }
            let at = format!("{at}.texture");
            found = Some(self.textured(&at, t.to_string(), |r| r.texture(&at, t, load)));
            // What the picture says about it counts, not the usual.
            rough = if t.get("rough").is_some() { 1.0 } else { rough };
        }
        [
            glow,
            found.unwrap_or(pattern),
            self.number(&format!("{at}.rough"), v.get("rough"), rough, 0.0, 1.0),
            self.number(&format!("{at}.metal"), v.get("metal"), metal - old, 0.0, 1.0) + over,
        ]
    }

    /// What lies on a surface over its first look, as `COVERED` says it.
    fn layers(&mut self, at: &str, v: &Json, load: Load) -> Option<f32> {
        let list = v.get("layers")?;
        let hills = v.get("shape").and_then(Json::as_str).filter(|s| s.starts_with("hills")).and_then(|s| land::parse(s).ok());
        let [wide, deep] = hills.as_ref().map_or([0.0; 2], |n| [n[0], n[2]]);
        let (at, key) = (format!("{at}.layers"), format!("{list} {wide} {deep}"));
        if let Some(known) = self.covered.iter().find(|c| c.0 == key) {
            return Some(known.1);
        }
        let list = self.list(&at, Some(list));
        let first = self.covers.len();
        if list.len() > MOST_OVER || first + list.len() > MOST_COVERS {
            self.say(&at, format!("one surface can have up to {MOST_OVER} layers, and a game {MOST_COVERS} different ones"));
            return None;
        }
        for (i, v) in list.iter().enumerate() {
            let at = format!("{at}[{i}]");
            const KNOWN: [&str; 12] =
                ["color", "glow", "pattern", "texture", "rough", "metal", "steep", "high", "soft", "where", "spots", "moves"];
            self.object(&at, Some(v), &KNOWN);
            if ["color", "pattern", "texture"].iter().all(|k| v.get(k).is_none()) {
                self.say(&at, "needs a \"color\", a \"pattern\" or a \"texture\"");
            }
            if v.get("pattern").is_some_and(|p| p == "leaves" || p == "land") {
                self.say(&format!("{at}.pattern"), "must be one of the others for a layer");
            }
            let usual = if v.get("texture").is_some() { [1.0; 3] } else { [0.6; 3] };
            let [r, g, b] = self.color(&format!("{at}.color"), v.get("color")).map_or(usual, linear);
            let [_, pattern, rough, metal] = self.skin(&at, v, [0.0, 0.0, 0.8, 0.0], load);
            let glow = self.number(&format!("{at}.glow"), v.get("glow"), 0.0, 0.0, 100.0);
            let mut numbers = |name: &str, usual: [f32; 2], what: &str| {
                let n = self.numbers(&format!("{at}.{name}"), v.get(name), usual, what);
                if n[0] > n[1] && name != "spots" && name != "moves" {
                    self.say(&format!("{at}.{name}"), format!("must be {what}, the smaller number first"));
                }
                n
            };
            let steep = numbers("steep", [-1e3, 1e3], "[from, to] in degrees: 0 is level, 90 a wall, 180 a ceiling");
            let high = numbers("high", [-1e6, 1e6], "[from, to], how high it is in the world");
            let spots = numbers("spots", [1.0, 1.0], "[size, part]: how large they are, and how much they cover, from 0 to 1");
            let moves = numbers("moves", [0.0; 2], "[x, z], how far it moves in a second");
            if spots[0] < 0.01 || !(0.0..=1.0).contains(&spots[1]) {
                self.say(&format!("{at}.spots"), "must be [size, part]: at least 0.01, and from 0 to 1");
            }
            let soft = self.number(&format!("{at}.soft"), v.get("soft"), 1.0, 0.01, 500.0);
            let only = self.grey(&format!("{at}.where"), v.get("where"), hills.as_ref().map(|_| [wide, deep]), load);
            if v.get("where").is_some() && hills.is_none() {
                self.say(&format!("{at}.where"), "is a picture of hills, so only these can have it");
            }
            let only = only.map_or(0.0, |g| self.mask(&g));
            self.covers.push([
                r, g, b, pattern, rough, metal, glow, only, steep[0], steep[1], high[0], high[1], soft, spots[0], spots[1], 0.0,
                moves[0], moves[1], wide, deep,
            ]);
        }
        let code = (first * 8 + list.len()) as f32 * COVERED;
        self.covered.push((key, code));
        Some(code)
    }

    /// The number of a picture for the graphics card, from 1.
    fn mask(&mut self, grey: &Arc<Grey>) -> f32 {
        let known = self.masks.iter().position(|m| Arc::ptr_eq(m, grey)).unwrap_or_else(|| {
            self.masks.push(grey.clone());
            self.masks.len() - 1
        });
        known as f32 + 1.0
    }

    /// A kind whose materials, and those of its parts, are written out in it. What it says itself counts more.
    fn dressed(&mut self, at: &str, v: &Json, all: &Map<String, Json>) -> Json {
        let mut new = v.clone();
        let Some(own) = new.as_object_mut() else { return new };
        if let Some(name) = own.remove("material") {
            let at = format!("{at}.material");
            let name = self.text(&at, Some(&name));
            match all.get(name).and_then(Json::as_object) {
                Some(_) if self.worn > MOST_MATERIAL => self.say(&at, "this game uses long materials too often"),
                Some(material) => {
                    self.worn += all[name].to_string().len();
                    // A pattern and a texture stand for each other.
                    let drawn = own.contains_key("pattern") || own.contains_key("texture");
                    for (key, value) in material.iter().filter(|(k, _)| !drawn || *k != "pattern" && *k != "texture") {
                        own.entry(key.clone()).or_insert_with(|| value.clone());
                    }
                }
                None if name.is_empty() => {}
                None => self.say(&at, unknown("material", name, all.keys().map(String::as_str))),
            }
        }
        for (i, part) in own.get_mut("parts").and_then(Json::as_array_mut).into_iter().flatten().enumerate() {
            if part.get("material").is_some() {
                *part = self.dressed(&format!("{at}.parts[{i}]"), part, all);
            }
        }
        new
    }

    /// `"wood.png"`, or all that is known about a surface.
    fn texture(&mut self, at: &str, v: &Json, load: Load) -> Texture {
        const FILES: [&str; 3] = ["color", "normal", "rough"];
        let mut files = [const { None }; 3];
        if !v.is_string() {
            self.object(at, Some(v), &[&FILES[..], &["size"]].concat());
            if FILES.iter().all(|f| v.get(f).is_none()) {
                self.say(at, "needs a file, like \"wood.png\" or { \"color\": \"wood.png\", \"size\": 2 }");
            }
        }
        for (i, name) in FILES.iter().enumerate() {
            let Some(path) = v.get(name).or(Some(v).filter(|v| v.is_string() && i == 0)) else { continue };
            let path = self.text(at, Some(path));
            files[i] = if path.is_empty() { None } else { self.file(at, path, load) };
            if let Some(Err(e)) = files[i].as_ref().map(|f| texture::check(f)) {
                self.say(at, format!("{path}: {e}"));
            }
        }
        Texture { files, size: self.number(&format!("{at}.size"), v.get("size"), 1.0, 0.01, 1000.0) }
    }

    /// A picture that says something about each place on hills. Each is read only once, however often it is named.
    /// `size`: of the hills, if strokes can be there instead of a picture.
    fn grey(&mut self, at: &str, v: Option<&Json>, size: Option<[f32; 2]>, load: Load) -> Option<Arc<Grey>> {
        let v = v?;
        let brush = size.filter(|_| v.is_array() || v.as_str().is_some_and(|s| s.ends_with(".json")));
        let path = brush.map_or_else(|| self.text(at, Some(v)).to_string(), |[x, z]| format!("{v} {x} {z}"));
        if let Some(known) = self.greys.get(&path) {
            return known.clone();
        }
        if self.greys.len() == MOST_GREYS {
            self.say(at, format!("a game can have up to {MOST_GREYS} pictures for heights and for where things grow"));
            return None;
        }
        if let Some(size) = brush {
            let all = self.strokes(at, v, true, load);
            let new = land::painted(size, &all, &mut self.brushed).map_err(|e| self.say(at, e)).ok();
            return self.greys.entry(path).or_insert(new.map(Arc::new)).clone();
        }
        let bytes = Some(&path).filter(|p| !p.is_empty()).and_then(|p| self.file(at, p, load));
        let new = bytes.and_then(|b| {
            self.pages = self.pages.rotate_left(1) ^ sim::hash(&b);
            Grey::new(&b).map_err(|e| self.say(at, format!("{path}: {e}"))).ok()
        });
        self.greys.entry(path).or_insert(new.map(Arc::new)).clone()
    }

    /// The pattern that stands for a texture. Each is read only once: a small game could name a large picture very often.
    fn textured(&mut self, at: &str, key: String, read: impl FnOnce(&mut Self) -> Texture) -> f32 {
        let known = self.textures.iter().position(|t| t.0 == key);
        if known.is_none() && self.textures.len() == texture::MOST {
            self.say(at, format!("a game can have up to {} textures", texture::MOST));
            return 0.0;
        }
        TEXTURES
            + known.unwrap_or_else(|| {
                let new = read(self);
                self.textures.push((key, new));
                self.textures.len() - 1
            }) as f32
    }

    /// A model, whose corners know the textures that it brings.
    fn model(&mut self, at: &str, path: &str, load: Load) -> Option<model::Model> {
        let read = model::read(&self.file(at, path, load)?);
        let empty = |m: &model::Model| m.mesh.indices.is_empty();
        let none = "there is nothing to draw in it; a file with movements for another model belongs into \"clips\", and `smolengine look figure.glb this.glb out.png` shows them on that model";
        let read = read.and_then(|m| if empty(&m) { Err(none.into()) } else { Ok(m) });
        let mut model = read.map_err(|e| self.say(at, format!("{path}: {e}"))).ok()?;
        let mut places = Vec::new();
        for (i, t) in std::mem::take(&mut model.textures).into_iter().enumerate() {
            places.push(self.textured(at, format!("{path} {i}"), |r| {
                for e in t.files.iter().flatten().filter_map(|f| texture::check(f).err()) {
                    r.say(at, format!("{path}: a picture in it: {e}"));
                }
                t
            }));
        }
        for v in model.mesh.vertices.iter_mut().filter(|v| v.skin[1] > 0.0) {
            v.skin[1] = places[(v.skin[1] - TEXTURES) as usize];
        }
        Some(model)
    }

    /// The movements that an object names. `plain`: only those that a thing shows by itself.
    fn named<'a>(&mut self, at: &str, v: Option<&'a Json>, names: &[String], plain: bool) -> Vec<Wanted<'a>> {
        let mut out = Vec::new();
        for (name, v) in self.object(at, v, &[]) {
            let at = format!("{at}.{name}");
            if let (Json::Array(all), "steps") = (v, name) {
                if all.is_empty() || all.len() > figure::MOST_STEPS {
                    self.say(
                        &at,
                        format!("must be a list of 1 to {} movements, each with the speed for which it is", figure::MOST_STEPS),
                    );
                    continue;
                }
                let from = out.len();
                for (i, v) in all.iter().enumerate() {
                    let at = format!("{at}[{i}]");
                    self.object(&at, Some(v), &["move", "ahead", "back", "left", "right"]);
                    let mut way = [0.0; 2];
                    for (key, [left, ahead]) in WAYS {
                        let fast = self.number(&format!("{at}.{key}"), v.get(key), 0.0, 0.0, 100.0);
                        way = [way[0] + left * fast, way[1] + ahead * fast];
                    }
                    if out[from..].iter().any(|w: &Wanted| w.steps == Some(way)) {
                        self.say(&at, "is for the same speed as one before: say how fast it goes \"ahead\", \"back\", \"left\" or \"right\"");
                    } else if let Some(which) = self.movement(&at, v.get("move"), names) {
                        out.push(Wanted { at, name: format!("steps {i}"), which, more: None, steps: Some(way) });
                    }
                }
                continue;
            }
            self.name(&at, name);
            let more = v.as_object();
            if let Some(more) = more {
                self.object(&at, Some(v), &["move", "whole", "at", "root", "only", "adds", "loop", "turns"]);
                if more.get("whole").is_some_and(|w| !w.is_boolean()) {
                    self.say(&format!("{at}.whole"), "must be true or false: whether the legs move too while it walks");
                }
            }
            if plain && !figure::PLAIN.iter().any(|p| p.0 == name) {
                let all = figure::PLAIN.map(|p| p.0).join(", ");
                self.say(&at, format!("a stance has {all} and \"steps\": what act() plays goes into the \"moves\" of the kind"));
            } else if let Some(more) = more.filter(|m| m.contains_key("turns")) {
                if more.contains_key("move") || figure::PLAIN.iter().any(|p| p.0 == name) {
                    self.say(&at, "has \"turns\", which is a movement of its own for act(): leave out \"move\", and give it a name of its own");
                }
                out.push(Wanted { at, name: name.to_string(), which: WRITTEN, more: Some(more), steps: None });
            } else if let Some(which) = self.movement(&at, more.map_or(Some(v), |o| o.get("move")), names) {
                out.push(Wanted { at, name: name.to_string(), which, more, steps: None });
            }
        }
        out
    }

    /// The number of a movement in its file.
    fn movement(&mut self, at: &str, v: Option<&Json>, names: &[String]) -> Option<usize> {
        let name = self.text(at, v);
        let found = names.iter().position(|n| n == name);
        if found.is_none() && !name.is_empty() {
            self.say(at, unknown("movement", name, names.iter().take(60).map(String::as_str)));
        }
        found
    }

    /// Which movements of a model a kind shows, which of them by itself, and a line about them: those that `moves` names, for
    /// standing, walking, running and being in the air those whose names say so, and then those of each stance.
    fn moves(&mut self, at: &str, v: &Json, path: &str, bones: &Bones, fit: Option<&Fit>) -> (Vec<Move>, Vec<Set>, String) {
        let names = bones.names();
        let plain = figure::PLAIN.map(|p| p.0);
        let guess = plain.into_iter().zip(figure::guess(&names)).filter_map(|(name, i)| Some((name, i?)));
        let new = |(name, which): (&str, usize)| Wanted {
            at: format!("{at}.moves"),
            name: name.into(),
            which,
            more: None,
            steps: None,
        };
        let mut wanted: Vec<Wanted> = guess.map(new).collect();
        for w in self.named(&format!("{at}.moves"), v.get("moves"), &names, false) {
            wanted.retain(|old| old.name != w.name);
            wanted.push(w);
        }
        // The first is how it stands. A sort would be 6 KB larger in the web build.
        for name in plain.iter().rev() {
            if let Some(i) = wanted.iter().position(|w| w.name == *name) {
                let w = wanted.remove(i);
                wanted.insert(0, w);
            }
        }
        let of = |w: &Wanted| names.get(w.which).map_or(format!("{} is written", w.name), |n| format!("{} is \"{n}\"", w.name));
        let mut said: Vec<String> = wanted.iter().map(of).collect();
        let (mut used, mut moves): (Vec<usize>, _) = (wanted.iter().map(|w| w.which).collect(), Vec::new());
        let own = self.set(path, bones, fit, wanted, &mut moves, "");
        let mut sets = vec![own.clone()];
        for (i, (name, v)) in each_stance(v).take(stance::MOST).enumerate() {
            let wanted = self.named(&format!("{at}.stances.{name}.moves"), v.get("moves"), &names, true);
            said.extend((!wanted.is_empty()).then(|| {
                let all: Vec<String> = wanted.iter().map(of).collect();
                format!("{name}: {}", all.join(", "))
            }));
            used.extend(wanted.iter().map(|w| w.which));
            let mut new = self.set(path, bones, fit, wanted, &mut moves, name);
            // Whoever crouches does not run as if he stood, so all that go over the ground come from one of the two.
            if new.steps.is_empty() && [1, 2, 4, 5, 6].iter().all(|n| new.plain[*n].is_none()) {
                [1, 2, 4, 5, 6].iter().for_each(|n| new.plain[*n] = own.plain[*n]);
                new.steps.clone_from(&own.steps);
            }
            [0, 3].iter().for_each(|n| new.plain[*n] = new.plain[*n].or(own.plain[*n]));
            if i == 0 { sets[0] = new } else { sets.push(new) }
        }
        self.many_layers(&format!("{at}.moves"), &moves);
        let rest: Vec<&str> = names.iter().enumerate().filter(|(i, _)| !used.contains(i)).map(|(_, n)| n.as_str()).collect();
        let mut said = if said.is_empty() { "no movement is used".to_string() } else { said.join(", ") };
        if !rest.is_empty() {
            let more = if rest.len() > 60 { ", ..." } else { "" };
            said += &format!("; \"moves\" can also name {}{more}", rest[..rest.len().min(60)].join(", "));
        }
        (moves, sets, said)
    }

    /// Works these movements out and puts them to the others, and says which of them a thing shows by itself.
    fn set(
        &mut self,
        path: &str,
        bones: &Bones,
        fit: Option<&Fit>,
        wanted: Vec<Wanted>,
        moves: &mut Vec<Move>,
        stance: &str,
    ) -> Set {
        let (plain, mut set) = (figure::PLAIN.map(|p| p.0), Set::default());
        for Wanted { at, name, which, more, steps } in wanted {
            let get = |key: &str| more.and_then(|m| m.get(key));
            let usual = plain.iter().position(|p| *p == name);
            let own = usual.is_none() && steps.is_none();
            let goes = figure::steps(&name) || steps.is_some_and(|s| s != [0.0; 2]);
            let root = get("root").is_some_and(|r| *r != Json::Bool(false));
            if root && !own {
                self.say(
                    &format!("{at}.root"),
                    "is for movements that act() or a stance plays once: what walks goes as fast as its rules say",
                );
            }
            let key = (
                path.to_string(),
                which,
                if root {
                    Path::Root
                } else if goes {
                    Path::Steps
                } else {
                    Path::Stays
                },
            );
            if which != WRITTEN && !self.clips.contains_key(&key) {
                let new = bones.clip(which, key.2, &mut self.room, fit);
                let new = new.map_err(|e| self.say(&at, format!("{path}: the movement \"{}\": {e}", bones.names()[which])));
                self.clips.insert(key.clone(), new.ok().map(Arc::new));
            }
            let clip = self.clips.get(&key).cloned().flatten();
            let over = ["only", "adds", "loop", "turns"].iter().any(|key| get(key).is_some());
            let layered =
                more.filter(|_| over).map(|m| self.layer(&at, m, Figure::rig_of(bones, fit), moves.first(), clip.clone()));
            let Some((clip, layer)) = layered.unwrap_or(clip.map(|c| (c, None))) else { continue };
            if over && !own {
                self.say(&at, format!("goes over the others, so it is for act() and needs a name of its own, not {name}, which a figure shows by itself"));
            }
            let whole = get("whole").and_then(Json::as_bool).unwrap_or(clip.whole || root);
            let far = match get("root").filter(|_| root) {
                None | Some(Json::Bool(_)) => None,
                v => Some(self.number(&format!("{at}.root"), v, 1.0, 0.01, 100.0)),
            };
            let goes = clip.gone.last().map_or([0.0; 2], |g| [Vector::new(g.x, 0.0, g.z).length(), g.y.abs()]);
            if root && goes[0] < 1e-4 && (far.is_some() || goes[1] < 1e-4) {
                self.say(&format!("{at}.root"), "needs a movement that goes somewhere in its file: this one stays in its place");
            }
            let events = self.events(&at, &name, get("at"), clip.seconds, own);
            let root = root.then(Default::default);
            match (usual, steps) {
                (Some(n), _) => set.plain[n] = Some(moves.len()),
                (_, Some([0.0, 0.0])) => set.plain[0] = Some(moves.len()),
                (_, Some(at)) => set.steps.push((moves.len(), at)),
                _ => {}
            }
            // Rules cannot say the names of those that belong to a stance.
            let name = if stance.is_empty() { name } else { format!("{name} of {stance}") };
            moves.push(Move { name, whole, clip, events, root, far, layer });
        }
        set
    }

    /// When a movement runs rules: at one moment the one with its name, or `{ "step": [0.2, 0.7] }`.
    fn events(&mut self, at: &str, name: &str, v: Option<&Json>, seconds: f32, own: bool) -> Vec<(u32, String)> {
        let at = format!("{at}.at");
        let Some(v) = v else { return Vec::new() };
        if !own || v.as_object().is_none() && EVENTS[..5].contains(&name) {
            self.say(at.trim_end_matches(".at"), "cannot have \"at\": give the movement that act() plays a name of its own");
            return Vec::new();
        }
        let mut all: Vec<(String, &str, &Json)> = Vec::new();
        for (event, v) in self.object(&at, Some(v).filter(|v| v.is_object()), &[]) {
            let at = format!("{at}.{event}");
            self.name(&at, event);
            if EVENTS[..5].contains(&event) {
                self.say(&at, "this name is taken by a rule of every kind, pick another");
            }
            let list = v.as_array().map_or(std::slice::from_ref(v), Vec::as_slice);
            all.extend(list.iter().map(|v| (at.clone(), event, v)));
        }
        if !v.is_object() {
            all.push((at.clone(), name, v));
        }
        if all.len() > figure::MOST_EVENTS {
            self.say(&at, format!("has {} moments, and the limit is {}", all.len(), figure::MOST_EVENTS));
            return Vec::new();
        }
        let mut one = |(at, event, v): (String, &str, &Json)| {
            let seconds = self.number(&at, Some(v), 0.0, 0.0, seconds);
            // Those of this tick have already run.
            (((seconds * TICKS_PER_SECOND as f32).round() as u32).max(1), event.to_string())
        };
        let mut out = Vec::new();
        for event in all {
            let new = one(event);
            out.insert(out.partition_point(|o| *o <= new), new);
        }
        out
    }

    /// The stances of a kind, and the field that says which one a thing is in.
    fn stances(
        &mut self,
        at: &str,
        v: &Json,
        shape: Option<&String>,
        figure: Option<&Figure>,
        fields: &mut Fields,
    ) -> Vec<Stance> {
        let at = format!("{at}.stances");
        let members: Vec<(&str, &Json)> = each_stance(v).collect();
        let names: Vec<&str> = members.iter().map(|m| m.0).collect();
        let many = v.get("stances").and_then(Json::as_array).map_or(0, Vec::len);
        if v.get("stances").is_some() && (many == 0 || names.len() < many) {
            self.say(&at, "must be a list like [{ \"name\": \"upright\" }, { \"name\": \"crouched\", \"when\": \"low\" }], each with a name");
        }
        let Some(first) = names.first() else { return Vec::new() };
        if names.len() > stance::MOST {
            self.say(&at, format!("holds {} stances, and the limit is {}", names.len(), stance::MOST));
            return Vec::new();
        }
        for name in stance::ASKS.iter().filter(|a| fields.iter().any(|f| f.0 == **a)) {
            self.say(
                &format!("{at}: {name}"),
                "a field of this kind has this name, which stands for something else in \"when\": give it another",
            );
        }
        fields.push((stance::FIELD.into(), Value::Text(first.to_string())));
        let ticks = |seconds: f32| (seconds * TICKS_PER_SECOND as f32).round() as u32;
        let mut out = Vec::new();
        for (i, (name, v)) in members.iter().enumerate() {
            let at = format!("{at}.{name}");
            self.name(&at, name);
            if names[..i].contains(name) {
                self.say(&at, "two stances have this name");
            }
            self.object(&at, Some(v), &["name", "moves", "high", "act", "takes", "when", "to"]);
            let high = v.get("high").map(|h| self.number(&format!("{at}.high"), Some(h), 1.0, 0.0, 1000.0));
            let low = high.zip(shape).and_then(|(h, s)| Low::new(s, h).map_err(|e| self.say(&format!("{at}.high"), e)).ok());
            let act = v.get("act").map(|a| self.text(&format!("{at}.act"), Some(a))).filter(|a| !a.is_empty());
            let act = act.and_then(|name| {
                let known = || figure.iter().flat_map(|f| &f.moves).map(|m| m.name.as_str()).filter(|n| !n.contains(' '));
                let found = known().position(|n| n == name);
                if found.is_none() {
                    let how = "name it in the \"moves\" of the kind, which needs a \"model\" with movements";
                    self.say(&format!("{at}.act"), format!("{} ({how})", unknown("movement", name, known())));
                }
                found
            });
            if v.get("moves").is_some() && figure.is_none() {
                self.say(&format!("{at}.moves"), "needs a \"model\" with movements, as a .glb file can have them");
            }
            let acts = v.get("act").is_some();
            let when = v.get("when").map(|w| self.when(&format!("{at}.when"), w, fields, acts));
            if i == 0 && when.is_some() {
                self.say(&format!("{at}.when"), "the first stance is the one when no other is true: leave this out");
            }
            let mut to = Vec::new();
            for (next, way) in self.object(&format!("{at}.to"), v.get("to"), &names) {
                let at = format!("{at}.to.{next}");
                let more = way.as_object();
                more.iter().for_each(|_| drop(self.object(&at, Some(way), &["when", "takes"])));
                let slow = more
                    .and_then(|m| m.get("takes"))
                    .map(|t| ticks(self.number(&format!("{at}.takes"), Some(t), 0.0, 0.0, 10.0)));
                let when = more.map_or(Some(way), |m| m.get("when"));
                let when = self.when(&at, when.unwrap_or(&Json::Null), fields, acts);
                to.extend(names.iter().position(|n| *n == next).filter(|n| *n != i).map(|n| (n, slow, when)));
            }
            let takes = ticks(self.number(&format!("{at}.takes"), v.get("takes"), stance::TAKES, 0.0, 10.0));
            out.push(Stance { name: name.to_string(), low, act, takes, when, to });
        }
        out
    }

    /// One condition, or a list of them of which one must be true.
    pub(crate) fn when(&mut self, at: &str, v: &Json, fields: &Fields, acts: bool) -> When {
        let mut out = When::default();
        for v in v.as_array().map_or(std::slice::from_ref(v), Vec::as_slice) {
            match v.as_str() {
                Some(text) => out.add(text, fields, acts).unwrap_or_else(|e| self.say(at, e)),
                None => self.say(at, "must be a text like \"low && fast < 1\", or a list of them"),
            }
        }
        out
    }

    /// The file whose movements a model takes instead of its own, how its bones follow that, and a line about those that do not.
    fn clips(&mut self, at: &str, v: &Json, bones: &Bones, load: Load) -> Option<(Rc<Bones>, String, Fit, String)> {
        let at = format!("{at}.clips");
        let path = self.text(&at, Some(v)).to_string();
        if path.is_empty() {
            return None;
        }
        if !self.movers.contains_key(&path) {
            let read = model::read(&self.file(&at, &path, load)?);
            let found = read.and_then(|m| m.bones.filter(|b| !b.names().is_empty()).ok_or("it has no movements".into()));
            let found = found.map_err(|e| self.say(&at, format!("{path}: {e}"))).ok();
            self.movers.insert(path.clone(), found);
        }
        let from = self.movers[&path].clone()?;
        let (fit, lost) = Fit::new(&bones.rig, &from.rig).map_err(|e| self.say(&at, format!("{path}: {e}"))).ok()?;
        let more = if lost.len() > 20 { ", ..." } else { "" };
        let some = lost[..lost.len().min(20)].join(", ");
        let said = format!("; without a partner in {path}, these bones stay as they are: {some}{more}");
        Some((from, path, fit, if lost.is_empty() { String::new() } else { said }))
    }

    /// Degrees around the up axis, or around all three.
    fn turned(&mut self, at: &str, v: Option<&Json>) -> Rotation {
        let turn = match v {
            Some(Json::Array(_)) => self.position(at, v),
            one => [0.0, self.number(at, one, 0.0, -360.0, 360.0), 0.0],
        };
        let [x, y, z] = turn.map(f32::to_radians);
        Rotation::from_rotation_y(y) * Rotation::from_rotation_x(x) * Rotation::from_rotation_z(z)
    }

    /// What a figure carries: the names of other kinds, and where.
    fn carries(&mut self, at: &str, v: &Json, i: usize, kinds: &mut [Kind]) {
        let all = self.object(at, Some(v), &[]);
        if all.len() > figure::MOST_CARRIED {
            self.say(at, format!("holds {} kinds, and the limit is {}", all.len(), figure::MOST_CARRIED));
            return;
        }
        for (name, v) in all {
            let at = format!("{at}.{name}");
            let own = v.as_object();
            own.iter().for_each(|_| drop(self.object(&at, Some(v), &["on", "at", "turn", "second"])));
            let get = |key: &str| own.and_then(|o| o.get(key));
            let on = self.text(&at, own.map_or(Some(v), |o| o.get("on")));
            let place = get("at").map_or([0.0; 3], |p| self.position(&format!("{at}.at"), Some(p)));
            let pose = Pose::from_parts(place.into(), self.turned(&format!("{at}.turn"), get("turn")));
            let second = get("second").map(|p| self.position(&format!("{at}.second"), Some(p)));
            let Some(kind) = kinds.iter().position(|k| k.name == name) else {
                self.say(&at, unknown("kind", name, kinds.iter().map(|k| k.name.as_str())));
                continue;
            };
            if kinds[kind].land.is_some() || kinds[kind].soft.is_some() || kinds[kind].figure.is_some() {
                self.say(&at, "hills, soft things and other figures cannot be carried");
                continue;
            }
            let (mut item, paint) = (kinds[kind].mesh().into_owned(), kinds[kind].paint);
            for v in &mut item.vertices {
                v.at = v.at.map(|a| a * paint.looks[3]);
                // It keeps its own look, whatever happens to who carries it.
                if v.color[3] % 2.0 == mesh::FOLLOWS {
                    let (part, color) = (v.color, linear(paint.color));
                    v.color = [part[0] * color[0], part[1] * color[1], part[2] * color[2], part[3] - mesh::FOLLOWS];
                }
                v.skin[0] = if v.skin[0] < 0.0 { paint.looks[0] } else { v.skin[0] };
            }
            self.corners += item.vertices.len();
            if self.corners > MOST_CORNERS {
                self.say(&at, format!("the models and parts of all kinds together can have up to {MOST_CORNERS} corners"));
                return;
            }
            let who = &mut kinds[i];
            let (Some(figure), Some(model)) = (&mut who.figure, &mut who.model) else {
                self.say(&at, "needs a \"model\" with bones and movements, which carries it");
                return;
            };
            if let Err(e) = figure.carry(model, kind, &item, on, pose, second) {
                self.say(&at, e);
            }
        }
    }

    /// Many shapes as one, and where its light is: in the first part that glows, and then in the copies of it.
    fn parts(&mut self, at: &str, v: &Json, skin: [f32; 4], load: Load) -> (Parts, Vec<[[f32; 3]; 2]>, Solid) {
        const KNOWN: [&str; 12] =
            ["layers", "shape", "at", "turn", "color", "glow", "pattern", "texture", "rough", "metal", "copies", "step"];
        let ([mut all, mut near], mut far, mut lamps, mut solid) = <([Mesh; 2], [Mesh; 3], Vec<_>, Vec<_>)>::default();
        let list = self.list(at, Some(v));
        let dark = list.iter().any(|v| v.get("glow").is_some_and(|g| g.as_f64() == Some(0.0)));
        for (i, v) in list.iter().enumerate() {
            let at = format!("{at}[{i}]");
            self.object(&at, Some(v), &KNOWN);
            let text = self.text(&format!("{at}.shape"), v.get("shape"));
            let place = v.get("at").map_or([0.0; 3], |p| self.position(&format!("{at}.at"), Some(p)));
            let turn = self.turned(&format!("{at}.turn"), v.get("turn"));
            let color = self.color(&format!("{at}.color"), v.get("color")).map(linear);
            // A picture has its own colors.
            let color = color.or(v.get("texture").map(|_| [1.0; 3]));
            let glow = v.get("glow").map_or(-1.0, |g| self.number(&format!("{at}.glow"), Some(g), 0.0, 0.0, 100.0));
            let skin = self.skin(&at, v, [glow, skin[1], skin[2], skin[3]], load);
            let copies = self.number(&format!("{at}.copies"), v.get("copies"), 1.0, 1.0, 100.0) as usize;
            let step = v.get("step").map_or([0.0; 3], |p| self.position(&format!("{at}.step"), Some(p)));
            match mesh::shape(text) {
                Err(e) if !text.is_empty() => self.say(&format!("{at}.shape"), e),
                Err(_) => {}
                Ok(_) if text.starts_with("hills") => {
                    self.say(&format!("{at}.shape"), "hills are a kind of their own, not a part")
                }
                Ok(mesh) => {
                    let leaves = skin[1] == crate::picture::LEAVES;
                    let rough = mesh::SIMPLER.map(|n| mesh::rough(text, n, leaves).unwrap_or_default().skin(skin));
                    let mesh = mesh.skin(skin);
                    let fine = mesh::fine(text).filter(|_| !leaves).map_or_else(|| mesh.clone(), |m| m.skin(skin));
                    let shines = lamps.is_empty() && (glow > 0.0 || (glow < 0.0 && dark));
                    for n in 0..copies {
                        let place = [0, 1, 2].map(|a| place[a] + step[a] * n as f32);
                        lamps.extend((shines && n < MOST_LAMPS).then_some([place, (turn * Vector::Z).into()]));
                        let pose = Pose::from_parts(place.into(), turn);
                        // One more than there can be is enough to say so.
                        if !text.starts_with("ring") && solid.len() <= MOST_SOLID {
                            solid.push((pose, text.to_string()));
                        }
                        all.add(&mesh, &pose, color);
                        far.iter_mut().zip(&rough).for_each(|(f, r)| f.add(r, &pose, color));
                        near.add(&fine, &pose, color);
                        // It is said where these are counted. More would only fill the memory.
                        if self.corners + near.vertices.len() > MOST_CORNERS {
                            return (([all, near], far), lamps, solid);
                        }
                    }
                }
            }
        }
        if list.is_empty() {
            self.say(at, "needs at least one part, like { \"shape\": \"box 1 1 1\", \"at\": [0, 1, 0] }");
        }
        (([all, near], far), lamps, solid)
    }

    fn one_of(&mut self, at: &str, what: &str, v: Option<&Json>, known: &[&str]) {
        if v.is_some() {
            let name = self.text(at, v);
            if !name.is_empty() && !known.contains(&name) {
                self.say(at, unknown(what, name, known.iter().copied()));
            }
        }
    }

    /// Kinds, fields and controls are used as names inside rules, so they must read as names there.
    pub(crate) fn name(&mut self, at: &str, name: &str) {
        let mut chars = name.chars();
        let plain = chars.next().is_some_and(|c| c.is_ascii_lowercase())
            && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !plain {
            self.say(at, "a name must be lowercase letters, digits and _, starting with a letter");
        } else if crate::rules::reserved(name) {
            self.say(at, format!("\"{name}\" is a word the rules language keeps for itself, pick another"));
        }
    }

    fn short(&mut self, at: &str, text: &str) {
        let letters = text.chars().count();
        if letters > LONGEST_FIELD {
            self.say(at, format!("has {letters} letters, and the limit is {LONGEST_FIELD}"));
        }
    }

    pub fn value(&mut self, at: &str, v: &Json) -> Value {
        match v {
            Json::Bool(b) => Value::Bool(*b),
            Json::String(s) => {
                self.short(at, s);
                Value::Text(s.clone())
            }
            Json::Number(n) => n.as_i64().map_or_else(|| Value::Float(n.as_f64().unwrap_or(0.0)), Value::Int),
            Json::Null => Value::Thing(None),
            _ => self.deep(at, v, DEEPEST_FIELD, &mut { LONGEST_LIST }).unwrap_or_else(|| {
                self.say(
                    at,
                    format!(
                        "a field holds a number, text, true or false, null (for a thing), or a list or a map of up to {LONGEST_LIST} \
                         of them, in all and {DEEPEST_FIELD} deep, and no list directly in a list"
                    ),
                );
                Value::Int(0)
            }),
        }
    }

    /// A list or a map with what is in it, unless it is deeper than this, or has more values than there is room for.
    fn deep(&mut self, at: &str, v: &Json, deep: usize, room: &mut usize) -> Option<Value> {
        let many = v.as_array().map(Vec::len).or(v.as_object().map(Map::len));
        *room = room.checked_sub(many.unwrap_or(0))?;
        let inside = if many.is_some() { deep.checked_sub(1)? } else { deep };
        Some(match v {
            Json::Array(all) if at == TABLES || !all.iter().any(Json::is_array) => {
                Value::List(all.iter().map(|v| self.deep(at, v, inside, room)).collect::<Option<_>>()?)
            }
            Json::Array(_) => return None,
            Json::Object(all) => {
                let mut one = |(name, v): (&String, &Json)| {
                    self.short(at, name);
                    Some((name.clone(), self.deep(at, v, inside, room)?))
                };
                Value::Map(Arc::new(all.iter().map(&mut one).collect::<Option<_>>()?))
            }
            v => self.value(at, v),
        })
    }

    fn fields(&mut self, at: &str, v: Option<&Json>, taken: &[&str]) -> Fields {
        let members = self.object(at, v, &[]);
        let mut out = Fields::new();
        for (name, v) in members {
            let at = format!("{at}.{name}");
            self.name(&at, name);
            if taken.contains(&name) {
                self.say(&at, "this name is taken, pick another");
            }
            out.push((name.to_string(), self.value(&at, v)));
        }
        out
    }

    fn game(&mut self, root: &Map<String, Json>, load: Load) -> Game {
        const KNOWN: [&str; 22] = [
            "timelines",
            "pictures",
            "theme",
            "materials",
            "smolengine",
            "name",
            "gravity",
            "wind",
            "controls",
            "game",
            "saved",
            "tables",
            "sounds",
            "groups",
            "acoustics",
            "look",
            "budget",
            "kinds",
            "first",
            "levels",
            "hud",
            "end",
        ];
        self.only(root, &KNOWN);
        let get = |key: &str| root.get(key);
        match get("smolengine").and_then(Json::as_u64) {
            Some(1) => {}
            Some(n) if n > 1 => self.say("smolengine", "this game needs a newer smolengine"),
            _ => self.say("smolengine", "must be 1, the version of this format"),
        }
        let name = self.text("name", get("name")).to_string();
        self.short("name", &name);
        if name.contains(char::is_control) {
            self.say("name", "must be plain letters on one line");
        }
        let gravity = self.number("gravity", get("gravity"), 20.0, 0.0, 1000.0);

        let mut controls = Vec::new();
        for (action, keys) in self.object("controls", get("controls"), &[]) {
            let at = format!("controls.{action}");
            self.name(&at, action);
            let keys = if keys.is_array() { self.list(&at, Some(keys)) } else { std::slice::from_ref(keys) };
            let keys: Vec<String> = keys.iter().map(|k| self.text(&at, Some(k)).to_string()).filter(|k| !k.is_empty()).collect();
            if keys.is_empty() {
                self.say(&at, "needs at least one key, like \"Space\" or [\"A\", \"Left\"]");
            }
            for key in &keys {
                let single = key.len() == 1 && key.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
                if !single && !NAMED_KEYS.contains(&key.as_str()) {
                    self.say(&at, format!("{}, or a letter A-Z or digit", unknown("key", key, NAMED_KEYS)));
                }
            }
            controls.push((action.to_string(), keys));
        }
        // Two of them are pressed at once then. A game can want that, so it is only said.
        let named = || controls.iter().enumerate().flat_map(|(i, c)| c.1.iter().map(move |k| (i, k)));
        for (i, key) in named() {
            if let Some((first, _)) = named().find(|(j, k)| *j < i && *k == key) {
                let pad = if key.starts_with("Pad") { ": a gamepad then uses another button for the second one" } else { "" };
                let (a, b): (&(String, _), &(String, _)) = (&controls[first], &controls[i]);
                self.notes.push(format!("controls: {} and {} have the same key {key}{pad}", a.0, b.0));
            }
        }

        let fields = self.fields("game", get("game"), &["won", "lost"]);
        let tables = get(TABLES).map(|v| self.deep(TABLES, v, 8, &mut { MOST_ROWS }));
        let tables = match tables {
            None => Arc::default(),
            Some(Some(Value::Map(all))) => all,
            _ => {
                let says = "must be { ... }, like { \"swords\": { \"iron\": { \"damage\": 5 } } }, 8 deep and with up to";
                self.say(TABLES, format!("{says} {MOST_ROWS} values in all"));
                Arc::default()
            }
        };
        let mut saved = Vec::new();
        for v in self.list("saved", get("saved")) {
            let name = self.text("saved", Some(v));
            match fields.iter().position(|f| f.0 == name) {
                Some(i) if fields[i].1 == Value::Thing(None) => {
                    self.say("saved", format!("{name} holds a thing, and things cannot be kept"));
                }
                Some(i) if !saved.contains(&i) => saved.push(i),
                Some(_) => {}
                None => self.say("saved", unknown("field under \"game\"", name, fields.iter().map(|f| f.0.as_str()))),
            }
        }
        let listed = self.object("groups", get("groups"), &[]);
        let known = || listed.iter().map(|g| g.0);
        if listed.len() > MOST_GROUPS {
            self.say("groups", format!("a game can have up to {MOST_GROUPS}"));
        }
        let mut groups = Vec::new();
        for &(name, v) in listed.iter().take(MOST_GROUPS) {
            let at = format!("groups.{name}");
            self.name(&at, name);
            self.object(&at, Some(v).filter(|v| !v.is_number()), &["volume", "under", "to"]);
            let volume =
                self.number(&format!("{at}.volume"), if v.is_number() { Some(v) } else { v.get("volume") }, 1.0, 0.0, 4.0);
            let to = self.number(&format!("{at}.to"), v.get("to"), 0.3, 0.0, 1.0);
            let under = v.get("under").and_then(|u| {
                let u = self.text(&format!("{at}.under"), Some(u));
                let found = known().take(MOST_GROUPS).position(|k| k == u && k != name);
                if found.is_none() {
                    self.say(&format!("{at}.under"), unknown("other group", u, known().filter(|k| *k != name)));
                }
                Some((found?, to))
            });
            groups.push(SoundGroup { name: name.to_string(), volume, under });
        }
        let acoustics = get("acoustics").is_some_and(|v| {
            if !v.is_boolean() {
                self.say("acoustics", "must be true or false");
            }
            v == true
        });
        let (mut sounds, mut waves, mut seconds) = (Vec::new(), BTreeMap::new(), 0.0);
        for (name, v) in self.object("sounds", get("sounds"), &[]) {
            let at = format!("sounds.{name}");
            let more = v.is_object().then_some(v);
            self.object(&at, more, &["sound", "volume", "loop", "far", "group"]);
            let get = |key: &str| more.and_then(|m| m.get(key));
            let text = self.text(&at, if more.is_some() { get("sound") } else { Some(v) });
            let before = seconds;
            let group = get("group").and_then(|g| {
                let g = self.text(&format!("{at}.group"), Some(g));
                let found = groups.iter().position(|k| k.name == g);
                if found.is_none() {
                    self.say(&format!("{at}.group"), unknown("group under \"groups\"", g, known()));
                }
                found
            });
            let volume = self.number(&format!("{at}.volume"), get("volume"), 1.0, 0.0, 4.0);
            let far = self.number(&format!("{at}.far"), get("far"), 30.0, 1.0, 10_000.0);
            let loops = get("loop").is_some_and(|l| {
                if !l.is_boolean() {
                    self.say(&format!("{at}.loop"), "must be true or false");
                }
                l == true
            });
            if text.ends_with(".wav") {
                let bytes = self.file(&at, text, load);
                match bytes.as_ref().map(|b| audio::wav(b, 1000)) {
                    Some(Ok(sound)) => seconds += sound.len() as f32 / 1000.0,
                    Some(Err(e)) => self.say(&at, e),
                    None => {}
                }
                waves.insert(text.to_string(), bytes.unwrap_or_default());
            } else if [".ogg", ".mp3", ".flac", ".m4a"].iter().any(|e| text.to_lowercase().ends_with(e)) {
                self.say(&at, format!("{text}: only .wav files can be read, so save it as one, for example with ffmpeg"));
            } else if !text.is_empty() {
                match audio::sound(text, 1000, loops) {
                    Ok(sound) => seconds += sound.len() as f32 / 1000.0,
                    Err(e) => self.say(&at, e),
                }
            }
            if seconds > MOST_SOUND {
                self.say(&at, format!("all sounds together can last up to {MOST_SOUND} seconds"));
                break;
            }
            let (name, text, seconds) = (name.to_string(), text.to_string(), seconds - before);
            sounds.push(Sound { name, text, volume, loops, far, seconds, group });
        }

        let hills = get("kinds")
            .and_then(Json::as_object)
            .into_iter()
            .flat_map(|k| k.values())
            .any(|k| k.get("shape").and_then(Json::as_str).is_some_and(|s| s.starts_with("hills")));
        let budget = get("budget");
        self.object("budget", budget, &["draws", "triangles", "script"]);
        let mut limit = |key: &str, default: f32, most: f32| {
            self.number(&format!("budget.{key}"), budget.and_then(|b| b.get(key)), default, 1.0, most)
        };
        let budget = Budget {
            draws: limit("draws", 100.0, 1e9) as usize,
            // Hills alone can have 130,000.
            triangles: limit("triangles", if hills { 600_000.0 } else { 200_000.0 }, 1e9) as usize,
            script: limit("script", 50_000.0, crate::rules::ENDLESS as f32) as u64,
        };

        let mut materials = Map::new();
        for (name, v) in self.object("materials", get("materials"), &[]) {
            let at = format!("materials.{name}");
            self.object(&at, Some(v), &MATERIAL);
            if v.to_string().len() > LONGEST_MATERIAL {
                self.say(&at, format!("has more than {LONGEST_MATERIAL} letters"));
            } else {
                materials.insert(name.to_string(), v.clone());
            }
        }
        let members = self.object("kinds", get("kinds"), &[]);
        let mut kinds = Vec::new();
        for (name, v) in &members {
            let v = self.dressed(&format!("kinds.{name}"), v, &materials);
            kinds.push(self.kind(name, &v, load));
        }
        for (i, (name, v)) in members.iter().enumerate().filter(|m| m.1.1.get("wheels").is_some()) {
            kinds[i].wheels = self.wheels(&format!("kinds.{name}.wheels"), &v["wheels"], &kinds);
        }
        self.passes(&members, &mut kinds);
        for (i, (name, v)) in members.iter().enumerate().filter(|m| m.1.1.get("breaks").is_some()) {
            kinds[i].breaks = self.breaks(&format!("kinds.{name}.breaks"), &v["breaks"], &kinds[i]);
        }
        for i in 0..kinds.len() {
            if kinds[i].shape.as_ref().is_none_or(|s| s != RIVER) {
                continue;
            }
            let Some(land) = kinds.iter().filter_map(|k| k.land.as_ref()).find(|l| l.lines()[1]).cloned() else {
                self.say(&format!("kinds.{}.shape", members[i].0), "is the water of rivers, and no hills have \"rivers\"");
                continue;
            };
            let mut mesh = Mesh::default();
            for (top, _) in land.rivers() {
                let first = mesh.vertices.len() as u32;
                mesh.vertices.extend(top.map(|p| mesh::Vertex::new(p, [0.0, 1.0, 0.0], [1.0; 3])));
                mesh.indices.extend([0, 1, 2, 2, 1, 3].map(|n| first + n));
            }
            (kinds[i].model, kinds[i].river) = (Some(mesh.skin(kinds[i].skin)), Some(land));
            // Its hills show water where they are too far away for the bed.
            let hills = kinds.iter_mut().filter(|k| k.land.as_ref().is_some_and(|l| l.lines()[1]));
            hills.filter_map(|k| k.model.as_mut()).flat_map(|m| &mut m.vertices).for_each(|v| v.uv[0] = 1.0);
        }
        for (i, (name, v)) in members.iter().enumerate().filter(|m| m.1.1.get("carries").is_some()) {
            self.carries(&format!("kinds.{name}.carries"), &v["carries"], i, &mut kinds);
        }
        for (i, (name, v)) in members.iter().enumerate() {
            self.mind(&format!("kinds.{name}"), v, i, &mut kinds);
        }
        for (name, _) in fields.iter().filter(|f| kinds.iter().any(|k| k.name == f.0)) {
            self.say(&format!("game.{name}"), "a kind has this name too, pick another");
        }
        if kinds.is_empty() {
            self.say("kinds", "a game needs at least one kind of thing");
        }

        let mut timelines = Vec::new();
        let known = timeline::Known { kinds: &kinds, fields: &fields, sounds: &sounds, controls: &controls };
        self.timelines("timelines", get("timelines"), None, &known, &mut timelines);
        for (i, (name, v)) in members.iter().enumerate() {
            self.timelines(&format!("kinds.{name}.timelines"), v.get("timelines"), Some(i), &known, &mut timelines);
        }

        let look = self.look(get("look"), &kinds);

        // Only things on hills need to know where their feet are.
        let feet = |k: &Kind| if k.land.is_some() { [0.0, 1e9, 1e9] } else { k.feet() };
        let feet: Vec<[f32; 3]> = kinds.iter().filter(|_| hills).map(feet).collect();
        let mut levels = Vec::new();
        for (name, v) in self.object("levels", get("levels"), &[]) {
            self.sown.push(Vec::new());
            self.spots.push(Vec::new());
            let places = self.level(&format!("levels.{name}"), v, &kinds, &feet, load);
            // Water counts from the same middle as its hills, so anywhere else it is beside its beds.
            let river = kinds.iter().find_map(|k| k.river.as_ref());
            let hills = |p: &&Place| kinds[p.kind].land.as_ref().zip(river).is_some_and(|(a, b)| Arc::ptr_eq(a, b));
            if let Some(hills) = places.iter().find(hills) {
                let beside = |p: &&Place| kinds[p.kind].river.is_some() && (p.at, p.turn) != (hills.at, hills.turn);
                if let Some(water) = places.iter().find(beside) {
                    let ([x, y, z], name_of) = (hills.at, &kinds[water.kind].name);
                    let says = format!("{name_of} must stand where its hills are: \"at\": [{x}, {y}, {z}]");
                    self.say(&format!("levels.{name}"), says);
                }
            }
            levels.push((name.to_string(), places));
            // Nobody could come near to a player that is only there when one is near.
            for s in self.spots.last().into_iter().flatten() {
                if let Some(k) = look.follow.iter().flatten().find(|k| s.things.iter().any(|p| p.kind == **k)) {
                    let (name, file) = (&kinds[*k].name, &s.name);
                    let says = format!("{file}: the camera follows the {name}, so it must be in the level itself");
                    self.said.push(format!("{}: levels.{}: {says}", self.file, levels[levels.len() - 1].0));
                }
            }
            let spots = self.spots.iter().flatten().map(|s| s.things.len()).sum::<usize>();
            if levels.iter().map(|l| l.1.len()).sum::<usize>() + spots > MOST_PLACES {
                self.say("levels", format!("all levels together can hold up to {MOST_PLACES} things"));
                break;
            }
        }
        let first = match get("first") {
            None if levels.len() == 1 => 0,
            v => {
                let name = self.text("first", v);
                let found = levels.iter().position(|l| l.0 == name);
                if found.is_none() && !name.is_empty() {
                    self.say("first", unknown("level", name, levels.iter().map(|l| l.0.as_str())));
                }
                found.unwrap_or(0)
            }
        };
        if levels.is_empty() {
            self.say("levels", "a game needs at least one level");
        }

        let theme = self.theme(get("theme"), look.real);
        let mut screen = Screen { fields: &fields, controls: &controls, color: theme.color, ..Screen::default() };
        for (name, v) in self.object("pictures", get("pictures"), &[]) {
            let at = format!("pictures.{name}");
            self.short(&at, name);
            if let Some(i) = self.icon(&at, v, load, &mut screen) {
                screen.pictures.insert(name.to_string(), i);
            }
        }
        for (i, v) in self.list("hud", get("hud")).iter().enumerate() {
            self.line(&format!("hud[{i}]"), v, load, &mut screen, None, 0);
        }
        let Screen { all: hud, menus, .. } = screen;
        // Above things, the names in { } are first those of their own fields.
        let (mut icons, pictures) = (screen.icons, screen.pictures);
        for (i, (name, v)) in members.iter().enumerate().filter_map(|(i, m)| Some((i, (m.0, m.1.get("label")?)))) {
            let all: Fields = kinds[i].fields.iter().chain(&fields).cloned().collect();
            let pictures = pictures.clone();
            let mut above = Screen { fields: &all, icons, pictures, label: true, color: theme.color, ..Screen::default() };
            self.line(&format!("kinds.{name}.label"), v, load, &mut above, None, 0);
            (kinds[i].label, icons) = (above.all, above.icons);
        }
        // No name in a file has a space, so nothing there can mean these by mistake.
        for of in 0..kinds.len() {
            let piece = kinds.len();
            let Some(b) = &mut kinds[of].breaks else { continue };
            b.piece = piece;
            let whole = &kinds[of];
            kinds.push(Kind {
                name: format!("{} piece", whole.name),
                of: Some(of),
                body: Body::Dynamic,
                breaks: None,
                wheels: None,
                figure: None,
                note: None,
                stances: Vec::new(),
                ways: Ways::default(),
                mind: None,
                model: None,
                far: None,
                fine: None,
                fields: Vec::new(),
                emits: Vec::new(),
                label: Vec::new(),
                grass: 0.0,
                ..whole.clone()
            });
        }
        self.object("end", get("end"), &["won", "lost"]);
        let end = [("won", "You won"), ("lost", "You lost")].map(|(key, usual)| {
            let at = format!("end.{key}");
            let text = get("end").and_then(|e| e.get(key)).map_or(usual, |t| self.text(&at, Some(t)));
            self.shown(&at, text, &fields);
            text.to_string()
        });
        Game {
            name,
            gravity,
            wind: self.numbers("wind", get("wind"), [0.0; 3], "[x, y, z], how fast the wind blows each way, like [6, 0, 2]"),
            controls,
            fields,
            tables,
            saved,
            sounds,
            groups,
            acoustics,
            waves,
            look,
            budget,
            kinds,
            timelines,
            textures: std::mem::take(&mut self.textures).into_iter().map(|t| t.1).collect(),
            covers: std::mem::take(&mut self.covers),
            masks: std::mem::take(&mut self.masks),
            exact: self.greys.keys().cloned().collect(),
            levels,
            sown: std::mem::take(&mut self.sown),
            spots: std::mem::take(&mut self.spots),
            first,
            hud,
            menus,
            icons,
            pictures,
            theme,
            end,
            notes: std::mem::take(&mut self.notes),
            pages: self.pages,
            rules: String::new(),
            aims: false,
        }
    }

    /// A color like "#102030", or "#10203080", which one can see through.
    fn shade(&mut self, at: &str, v: Option<&Json>) -> Option<[f32; 4]> {
        let text = v?.as_str().unwrap_or_default();
        let (color, clear) = text.split_at_checked(7).unwrap_or((text, ""));
        let solid = if clear.is_empty() { Some(255) } else { u8::from_str_radix(clear, 16).ok().filter(|_| clear.len() == 2) };
        let found = hex(color).zip(solid).map(|(c, s)| [c >> 16, c >> 8, c, s.into()].map(|n| (n & 255) as f32 / 255.0));
        if found.is_none() {
            self.say(at, "must be a color like \"#ff8a3d\", or with two more digits for how solid it is, like \"#ff8a3d80\"");
        }
        found
    }

    /// How wide or high something is on the screen, or how far it is moved.
    fn long(&mut self, at: &str, v: Option<&Json>, from: f32) -> Option<Long> {
        let v = v?;
        let part = v.as_str().and_then(|t| t.strip_suffix('%')?.parse::<f32>().ok()).map(|n| n / 100.0);
        let found = match v.as_f64() {
            Some(n) => Some(Long::Dots(n as f32)).filter(|_| (from * 2000.0..=2000.0).contains(&(n as f32))),
            None if v == "rest" && from >= 0.0 => Some(Long::Rest),
            None => part.filter(|p| (from..=1.0).contains(p)).map(Long::Part),
        };
        if found.is_none() {
            let rest = if from < 0.0 { "" } else { ", or \"rest\" for what the others in its row leave" };
            self.say(at, format!("must be a number of dots, where a letter is 7 high, or a part like \"40%\"{rest}"));
        }
        found
    }

    fn theme(&mut self, v: Option<&Json>, real: bool) -> Theme {
        self.object("theme", v, &["font", "color", "light", "fill", "border", "round"]);
        let get = |key: &str| v.and_then(|v| v.get(key));
        self.one_of("theme.font", "font", get("font"), &["smooth", "dots"]);
        Theme {
            smooth: get("font").map_or(real, |f| f == "smooth"),
            color: self.color("theme.color", get("color")).unwrap_or(0xffffff),
            light: self.shade("theme.light", get("light")),
            fill: self.shade("theme.fill", get("fill")),
            border: self.shade("theme.border", get("border")),
            round: get("round").map(|r| self.number("theme.round", Some(r), 4.0, 0.0, 100.0)),
        }
    }

    /// A picture for the screen. Each is read only once.
    fn icon(&mut self, at: &str, v: &Json, load: Load, screen: &mut Screen) -> Option<usize> {
        let path = self.text(at, Some(v));
        if let Some(known) = screen.icons.iter().position(|i| i.path == path) {
            return Some(known);
        }
        if screen.icons.len() == MOST_ICONS {
            self.say(at, format!("the HUD can have up to {MOST_ICONS} different pictures"));
            return None;
        }
        let new = Icon::new(path, &self.file(at, path, load)?).map_err(|e| self.say(at, format!("{path}: {e}"))).ok()?;
        screen.icons.push(new);
        Some(screen.icons.len() - 1)
    }

    /// A line of the HUD, or a box with all that is in it. `menu` is that of the box around it.
    fn line(&mut self, at: &str, v: &Json, load: Load, screen: &mut Screen, menu: Option<usize>, deep: usize) {
        const KNOWN: [&str; 34] = [
            "text", "at", "bar", "of", "button", "color", "picture", "size", "each", "menu", "row", "column", "grid", "columns",
            "wide", "high", "move", "fill", "border", "round", "pad", "gap", "opacity", "letters", "align", "pops", "fades",
            "slider", "switch", "choice", "pick", "only", "when", "far",
        ];
        const MORE: [&str; 4] = ["from", "to", "step", "among"];
        if screen.all.len() >= MOST_LINES {
            self.say(at, format!("the HUD can have up to {MOST_LINES} lines and boxes"));
            return;
        }
        let known: Vec<&str> = KNOWN.into_iter().chain(MORE).filter(|k| *k != "far" || (screen.label && deep == 0)).collect();
        self.object(at, Some(v), &known);
        let fields = screen.fields;
        let say = |key: &str| format!("{at}.{key}");
        let mut field = |key: &str, what: &str, fits: fn(&Value) -> bool| {
            let name = self.text(&say(key), Some(v.get(key)?));
            let fits = || fields.iter().filter(|f| fits(&f.1)).map(|f| f.0.as_str());
            if !fits().any(|f| f == name) {
                // What exists but holds something else is still the closest name.
                self.say(&say(key), unknown(&format!("game field with {what}"), name, fits()));
                return None;
            }
            fields.iter().position(|f| f.0 == name)
        };
        let number = |v: &Value| matches!(v, Value::Int(_) | Value::Float(_));
        let bar = field("bar", "a number", number);
        let each = field("each", "a list", |v| matches!(v, Value::List(_)));
        let slider = field("slider", "a number", number);
        let switch = field("switch", "true or false", |v| matches!(v, Value::Bool(_)));
        let choice = field("choice", "text or a number", |v| matches!(v, Value::Int(_) | Value::Float(_) | Value::Text(_)));
        let pick = field("pick", "a number", number);
        let only = field("only", "a number", number);
        let when = v.get("when").and_then(|w| {
            let name = self.text(&say("when"), Some(w));
            let found = fields.iter().position(|f| f.0 == name);
            if found.is_none() {
                self.say(&say("when"), unknown("game field", name, fields.iter().map(|f| f.0.as_str())));
            }
            found
        });
        let bar = bar.map(|b| (b, self.number(&say("of"), v.get("of"), 1.0, 0.001, 1e9)));
        let button = v.get("button").and_then(|b| {
            let name = self.text(&say("button"), Some(b));
            let found = screen.controls.iter().position(|c| c.0 == name);
            if found.is_none() {
                self.say(&say("button"), unknown("control", name, screen.controls.iter().map(|c| c.0.as_str())));
            }
            found
        });
        let does = ["bar", "button", "slider", "switch", "choice"].map(|k| (k, v.get(k).is_some()));
        let does: Vec<&str> = does.into_iter().filter(|d| d.1).map(|d| d.0).collect();
        if let [a, b, ..] = does[..] {
            self.say(at, format!("cannot be a {a} and a {b} at once: make two lines"));
        }
        let plain = each.is_some() && v.get("pick").is_none() && v.get("only").is_none();
        if plain && button.is_some() {
            self.say(
                at,
                "cannot be a list and a button at once: a button presses one control. With \"pick\": \"<a game field with a \
                 number>\" the rules can read which line it was",
            );
        }
        if each.is_none() && (v.get("pick").is_some() || v.get("only").is_some()) {
            self.say(at, "\"pick\" and \"only\" need \"each\" with the name of a list");
        }
        if each.is_some() && !does.iter().all(|d| ["button", "bar"].contains(d)) {
            self.say(at, "a list can have buttons, but no sliders, switches and choices, as each belongs to one field");
        }
        if screen.label && (button.is_some() || !does.iter().all(|d| *d == "bar") || pick.is_some() || v.get("menu").is_some()) {
            self.say(at, "stands above a thing, where nobody can press it: only texts, pictures, bars and boxes");
        }
        let how = if let Some(field) = slider {
            let (from, to) =
                (self.number(&say("from"), v.get("from"), 0.0, -1e6, 1e6), self.number(&say("to"), v.get("to"), 1.0, -1e6, 1e6));
            let usual = if to - from > 1.0 { 1.0 } else { 0.1 };
            let step = self.number(&say("step"), v.get("step"), usual, 0.001, 1e6);
            if from >= to || (to - from) / step > 1000.0 {
                self.say(at, "a slider needs \"from\" below \"to\", and a \"step\" that is at least a thousandth of the way");
            }
            // As they are written, and not as the closest of the fewer numbers that `f32` has.
            let whole = |n: f32| (f64::from(n) * 1e4).round() / 1e4;
            Some((field, How::Slide([whole(from), whole(to.max(from)), whole(step).max(0.001)])))
        } else if let Some(field) = switch {
            Some((field, How::Switch))
        } else if let Some(field) = choice {
            let all: Vec<String> =
                self.list(&say("among"), v.get("among")).iter().map(|t| self.text(&say("among"), Some(t)).to_string()).collect();
            if !(2..=100).contains(&all.len()) {
                self.say(at, "a choice needs \"among\": [\"easy\", \"hard\"], with 2 to 100 texts");
            }
            if let Value::Text(t) = &fields[field].1
                && !all.contains(t)
            {
                self.say(
                    &say("choice"),
                    unknown(&format!("choice in the field {}", fields[field].0), t, all.iter().map(String::as_str)),
                );
            }
            Some((field, How::Choice(all)))
        } else {
            pick.zip(each).map(|(field, list)| (field, How::Pick(list)))
        };
        for k in MORE.into_iter().filter(|k| v.get(k).is_some()) {
            let (needs, there) = if k == "among" { ("choice", choice.is_some()) } else { ("slider", slider.is_some()) };
            if !there && v.get(needs).is_none() {
                self.say(&say(k), format!("is only for a \"{needs}\""));
            }
        }
        let menu = match v.get("menu") {
            Some(_) if deep > 0 => {
                self.say(at, "the \"menu\" belongs to the box around it");
                menu
            }
            Some(m) => {
                let name = self.text(&say("menu"), Some(m));
                self.short(&say("menu"), name);
                let boxed = ["row", "column", "grid"].iter().any(|k| v.get(k).is_some());
                if name.is_empty() || (v.get("at").is_some() && !boxed) {
                    self.say(at, "needs the name of a menu, and then no \"at\": a menu is in the middle, and only boxes can stand elsewhere");
                }
                Some(screen.menus.iter().position(|m| m == name).unwrap_or_else(|| {
                    screen.menus.push(name.to_string());
                    screen.menus.len() - 1
                }))
            }
            None => menu,
        };
        let picture = v.get("picture").and_then(|p| {
            let size = self.number(&say("size"), v.get("size"), 10.0, 4.0, 200.0);
            let at = say("picture");
            let path = self.text(&at, Some(p));
            if path.contains('{') {
                if screen.pictures.is_empty() {
                    self.say(
                        &at,
                        "gives the name of a picture, so name some: \"pictures\": { \"rope\": \"assets/rope.png\" } in game.json",
                    );
                }
                self.names(&at, path, fields, each.is_some() || deep > 0);
                return Some((Shown::Named(path.to_string()), size));
            }
            let known = screen.pictures.get(path).copied();
            Some((Shown::One(known.or_else(|| self.icon(&at, p, load, screen))?), size))
        });
        let forms = ["row", "column", "grid"].map(|k| v.get(k).map(|all| (k, all)));
        let text = match v.get("text") {
            None if bar.is_some()
                || picture.is_some()
                || slider.is_some()
                || choice.is_some()
                || forms.iter().any(Option::is_some) =>
            {
                ""
            }
            Some(t) if picture.is_some() && t == "" => "",
            text => self.text(&say("text"), text),
        };
        self.short(&say("text"), text);
        self.names(&say("text"), text, fields, each.is_some() || deep > 0);
        let color = self.color(&say("color"), v.get("color")).unwrap_or(screen.color);
        self.one_of(&say("at"), "place", v.get("at"), &ANCHORS);
        if deep > 0 && v.get("at").is_some() {
            self.say(&say("at"), "is for what stands on the screen: in a box, lines stand one after the other");
        }
        self.one_of(&say("align"), "side", v.get("align"), &["left", "center", "right"]);
        let usual = if menu.is_some() { "menu" } else { "top left" };
        let shift = self.list(&say("move"), v.get("move"));
        if v.get("move").is_some() && shift.len() != 2 {
            self.say(&say("move"), "must be [right, down], in dots or parts of the screen, like [10, \"-5%\"]");
        }
        let shift = [0, 1].map(|i| self.long(&say("move"), shift.get(i), -1.0));
        let mut some = |key: &str, from: f32, to: f32| v.get(key).map(|n| self.number(&say(key), Some(n), 0.0, from, to));
        let (round, pad, gap) = (some("round", 0.0, 100.0), some("pad", 0.0, 200.0), some("gap", 0.0, 200.0));
        let (letters, opacity, fades) = (some("letters", 4.0, 100.0), some("opacity", 0.0, 1.0), some("fades", 0.1, 600.0));
        let style = Style {
            wide: self.long(&say("wide"), v.get("wide"), 0.0),
            high: self.long(&say("high"), v.get("high"), 0.0),
            shift,
            fill: self.shade(&say("fill"), v.get("fill")),
            border: self.shade(&say("border"), v.get("border")),
            round,
            pad,
            gap,
            clear: 1.0 - opacity.unwrap_or(1.0),
            letters,
            align: v.get("align").map(|a| {
                if a == "left" {
                    0.0
                } else if a == "right" {
                    1.0
                } else {
                    0.5
                }
            }),
            pops: self.flag(&say("pops"), v.get("pops")),
            fades: fades.unwrap_or(0.0),
        };
        let form = match forms.iter().position(Option::is_some) {
            None => Form::Line,
            Some(0) => Form::Row,
            Some(1) => Form::Column,
            Some(_) => Form::Grid(self.number(&say("columns"), v.get("columns"), 0.0, 0.0, 50.0) as usize),
        };
        let place = screen.all.len();
        screen.all.push(Hud {
            text: text.to_string(),
            at: v.get("at").and_then(Json::as_str).unwrap_or(usual).to_string(),
            form,
            inside: Vec::new(),
            within: deep > 0,
            style,
            sets: how.map(|(field, how)| Sets { field, how }),
            only,
            far: self.number(&say("far"), v.get("far"), 20.0, 1.0, 1000.0),
            when,
            bar,
            button,
            color,
            picture,
            each,
            menu,
        });
        let mut forms = forms.into_iter().flatten();
        let Some((kind, all)) = forms.next() else { return };
        if forms.next().is_some() {
            self.say(at, "can be one of \"row\", \"column\" and \"grid\"");
        }
        if !does.iter().all(|d| *d == "button") || v.get("picture").is_some() || !text.is_empty() {
            self.say(at, format!("a {kind} holds lines: put its text, picture or what one can press into one of them"));
        }
        if deep == DEEPEST_BOX {
            self.say(at, format!("boxes can be {DEEPEST_BOX} deep"));
            return;
        }
        for (i, v) in self.list(&say(kind), Some(all)).iter().enumerate() {
            let next = screen.all.len();
            self.line(&format!("{at}.{kind}[{i}]"), v, load, screen, menu, deep + 1);
            if screen.all.len() > next {
                screen.all[place].inside.push(next);
            }
        }
    }

    /// The names in { } of a text, which are those of fields, or `each` and what is in it.
    fn names(&mut self, at: &str, text: &str, fields: &[(String, Value)], each: bool) {
        let of_each = |n: &str| each && (n == "each" || n.starts_with("each."));
        let rest = holes(text).filter(|n| of_each(n)).fold(text.to_string(), |t, n| t.replace(&format!("{{{n}}}"), ""));
        self.shown(at, &rest, fields);
    }

    /// A text for the screen, with the names of game fields in { }.
    fn shown(&mut self, at: &str, text: &str, fields: &[(String, Value)]) {
        if text.matches('{').count() != text.matches('}').count() {
            self.say(at, "a { needs a } after the name, like {score}");
        }
        self.short(at, text);
        for name in holes(text) {
            if !fields.iter().any(|f| f.0 == name) {
                self.say(at, unknown("game field", name, fields.iter().map(|f| f.0.as_str())));
            }
        }
        if let Some(c) = text.chars().find(|c| !crate::text::can_show(*c)) {
            self.say(at, format!("'{c}' cannot be drawn: use Latin letters, digits and plain signs"));
        }
    }

    /// A file of the game. Only from inside its folder, because a game can come from anybody.
    fn file(&mut self, at: &str, path: &str, load: Load) -> Option<Vec<u8>> {
        let inside = !path.starts_with('/') && !path.contains(['\\', ':']) && path.split('/').all(|p| p != ".." && !p.is_empty());
        if !inside {
            self.say(at, "must be a file inside the game's folder, like \"assets/ship.glb\"");
            return None;
        }
        load(path).map_err(|e| self.say(at, format!("cannot read {path}: {e}"))).ok()
    }

    fn look(&mut self, v: Option<&Json>, kinds: &[Kind]) -> Look {
        self.object(
            "look",
            v,
            &[
                "sun",
                "sunlight",
                "sky",
                "fog",
                "camera",
                "view",
                "follow",
                "weather",
                "style",
                "exposure",
                "contrast",
                "saturation",
                "focus",
                "tint",
            ],
        );
        self.one_of("look.view", "view", v.and_then(|l| l.get("view")), &["fixed", "behind", "eyes"]);
        self.one_of("look.style", "style", v.and_then(|l| l.get("style")), &["toy", "real"]);
        self.one_of("look.weather", "weather", v.and_then(|l| l.get("weather")), &["rain", "snow"]);
        let get = |key: &str| v.and_then(|l| l.get(key));
        let mut away = |key: &str, what: &str| {
            let at = format!("look.{key}");
            let p = get(key).map(|p| self.position(&at, Some(p)))?;
            if p == [0.0; 3] {
                self.say(&at, format!("is where {what}, and cannot be all 0"));
            }
            Some(p)
        };
        let sun = away("sun", "the sunlight comes from, like [-1, 2, 1]").unwrap_or([-1.0, 2.0, 1.0]);
        let camera = away("camera", "the camera is, seen from what it follows, like [0, 4, 14]");
        // One kind, or a list with one for each of two players.
        let follows = match get("follow") {
            Some(f) if f.is_array() => self.list("look.follow", Some(f)),
            Some(f) => std::slice::from_ref(f),
            None => &[],
        };
        if follows.len() > 2 {
            self.say("look.follow", "is one kind, or a list of two: what the camera of each player follows");
        }
        let mut follow = [None; 2];
        for (to, f) in follow.iter_mut().zip(follows) {
            let name = self.text("look.follow", Some(f));
            *to = kinds.iter().position(|k| k.name == name);
            if to.is_none() && !name.is_empty() {
                self.say("look.follow", unknown("kind", name, kinds.iter().map(|k| k.name.as_str())));
            }
        }
        if get("focus").is_some() && get("style").is_none_or(|s| s != "real") {
            self.say("look.focus", "needs \"style\": \"real\"");
        }
        Look {
            sun,
            sunlight: self.color("look.sunlight", get("sunlight")).unwrap_or(0xfffaef),
            sky: self.color("look.sky", get("sky")).unwrap_or(0x89b7dc),
            fog: self.number("look.fog", get("fog"), 0.0, 0.0, 10000.0),
            camera,
            follow,
            view: match get("view").and_then(Json::as_str) {
                Some("behind") => View::Behind,
                Some("eyes") => View::Eyes,
                _ => View::Fixed,
            },
            weather: match get("weather").and_then(Json::as_str) {
                Some("rain") => Weather::Rain,
                Some("snow") => Weather::Snow,
                _ => Weather::None,
            },
            real: get("style").is_some_and(|s| s == "real"),
            film: [(3, 1.0), (4, 1.0), (5, 1.0), (6, 0.0)]
                .map(|(i, usual)| self.number(&format!("look.{}", SCENE[i]), get(SCENE[i]), usual, 0.0, MOST_SCENE[i])),
            tint: self.color("look.tint", get("tint")).unwrap_or(0xffffff),
        }
    }

    fn kind(&mut self, name: &str, v: &Json, load: Load) -> Kind {
        const KNOWN: [&str; 50] = [
            "timelines",
            "senses",
            "thinks",
            "links",
            "door",
            "avoids",
            "label",
            "stances",
            "shape",
            "parts",
            "model",
            "moves",
            "carries",
            "color",
            "glow",
            "light",
            "bright",
            "size",
            "opacity",
            "arc",
            "metal",
            "rough",
            "pattern",
            "texture",
            "body",
            "bounce",
            "friction",
            "mass",
            "liquid",
            "wheels",
            "emits",
            "grass",
            "fields",
            "shadows",
            "pins",
            "stiff",
            "gravity",
            "flow",
            "beam",
            "roads",
            "rivers",
            "ridges",
            "worn",
            "passes",
            "solid",
            "clips",
            "heights",
            "layers",
            "breaks",
            "shaped",
        ];
        let at = format!("kinds.{name}");
        self.name(&at, name);
        if ["won", "lost"].contains(&name) {
            self.say(&at, "this name is taken, pick another");
        }
        self.object(&at, Some(v), &KNOWN);
        if v.get("shape").is_some_and(|s| !s.is_string()) {
            self.say(&format!("{at}.shape"), "must be text, like \"box 1 1 1\"");
        }
        let mut solid = Vec::new();
        let mut shape = v.get("shape").filter(|s| s.is_string()).map(|s| self.text(&format!("{at}.shape"), Some(s)).to_string());
        if let Some(Err(e)) = shape.as_ref().filter(|s| !s.is_empty() && *s != RIVER).map(|s| mesh::parse(s)) {
            self.say(&format!("{at}.shape"), e);
        }
        let hills = shape.as_ref().filter(|s| s.starts_with("hills")).and_then(|s| land::parse(s).ok());
        let usual = if hills.is_some() { LAND } else { 0.0 };
        let skin = self.skin(&at, v, [-1.0, usual, 0.7, 0.0], load);
        let (mut model, mut far, mut fine, mut figure, mut note, mut lamps) = (None, None, None, None, None, Vec::new());
        self.lands += usize::from(hills.is_some());
        let lines = self.lines(&at, v, hills.is_some());
        let strokes = v.get("shaped").map_or(Vec::new(), |s| self.strokes(&format!("{at}.shaped"), s, false, load));
        if v.get("shaped").is_some() && hills.is_none() {
            self.say(&format!("{at}.shaped"), "needs a shape with hills, like \"hills 400 30 400 7\"");
        }
        let worn = self.color(&format!("{at}.worn"), v.get("worn")).unwrap_or(WORN);
        let from = self.grey(&format!("{at}.heights"), v.get("heights"), None, load);
        if v.get("heights").is_some() && hills.is_none() {
            self.say(&format!("{at}.heights"), "needs a shape with hills, like \"hills 400 30 400 0\"");
        }
        let steps = hills.as_ref().zip(from.as_ref()).filter(|(_, g)| !g.fine).map(|(n, _)| n[1] / 255.0).filter(|h| *h > 0.1);
        let land = hills.filter(|_| self.lands <= MOST_LANDS).map(|n| {
            let mut land = Land::new(&n, from);
            if !strokes.is_empty() {
                land.brush(&strokes, &mut self.brushed).unwrap_or_else(|e| self.say(&format!("{at}.shaped"), e));
            }
            if !lines.is_empty() {
                land.lay(lines).unwrap_or_else(|e| self.say(&at, e));
            }
            Arc::new(land)
        });
        if self.lands > MOST_LANDS {
            self.say(&at, format!("only {MOST_LANDS} kinds can be hills"));
        }
        self.wide |= land.as_ref().is_some_and(|l| l.wide());
        if self.wide && self.lands > 1 {
            self.say(&at, format!("hills wider than {} must be the only kind of hills in a game", land::STORED));
        }
        if let Some(land) = &land {
            let coarse = steps.map_or_else(String::new, |h| {
                format!("; its picture has 8 bits, so heights come in steps of {h:.1}: save it with 16 bits for smooth ground")
            });
            note = Some(format!("note: {name}: {:.0}% of these hills can be walked on{coarse}", land.walkable() * 100.0));
            if v.get("parts").or(v.get("model")).is_some() {
                self.say(&at, "hills are drawn as they are: leave out \"parts\" and \"model\"");
            }
            for name in ["opacity", "size"] {
                if v.get(name).and_then(Json::as_f64).is_some_and(|n| n != 0.0 && n != 1.0) {
                    self.say(&format!("{at}.{name}"), "must be 0 or 1 for hills: they are there or not");
                }
            }
            if land.lines()[0] {
                // The shader takes the color of roads from the corners.
                let mut mesh = land::patch().skin(skin);
                let [r, g, b] = linear(worn);
                mesh.vertices.iter_mut().for_each(|v| v.color = [r, g, b, 0.0]);
                model = Some(mesh);
            }
            if v.get("pattern").is_some_and(|p| p == "leaves") {
                self.say(&format!("{at}.pattern"), "cannot be \"leaves\" for hills: these have holes");
            }
        }
        if let Some(parts) = v.get("parts") {
            let (([mesh, near], rough), at_lamps, all) = self.parts(&format!("{at}.parts"), parts, skin, load);
            fine = Some(near).filter(|m| *m != mesh);
            (model, far, lamps) = (Some(mesh), Some(rough), at_lamps);
            solid = all;
            if v.get("model").is_some() {
                self.say(&at, "has parts and a model, and only one can be drawn");
            }
        }
        let at_solid = format!("{at}.solid");
        match v.get("solid") {
            Some(Json::Bool(true)) if solid.is_empty() => {
                self.say(&at_solid, "needs \"parts\" that can be touched; a ring is only drawn")
            }
            Some(Json::Bool(true)) if solid.iter().any(|(_, part)| sim::shape(part).is_none()) => {
                self.say(&at_solid, "has a part that is too thin or too small to be touched");
            }
            Some(Json::Bool(true)) if solid.len() > MOST_SOLID => {
                self.say(
                    &at_solid,
                    format!("can have up to {MOST_SOLID} parts, with their copies: put small ones into a kind of their own"),
                );
                solid.clear();
            }
            // The parts say it all.
            Some(Json::Bool(true)) => shape = None,
            Some(Json::Bool(false)) | None => solid.clear(),
            _ => self.say(&at_solid, "must be true or false: whether others touch its parts, and not its shape"),
        }
        if let Some(path) = v.get("model") {
            let (kind, at) = (at.clone(), format!("{at}.model"));
            let path = self.text(&at, Some(path)).to_string();
            match shape.as_ref().and_then(|s| mesh::shape(s).ok()) {
                None => self.say(&at, "also needs a \"shape\": the model is made as large as it, and others touch it"),
                Some(shape) if !path.is_empty() => {
                    // Each file is read only once, however many kinds use it.
                    if !self.models.contains_key(&path) {
                        let new = self.model(&at, &path, load);
                        self.models.insert(path.clone(), new);
                    }
                    let found = self.models[&path].as_ref().filter(|_| self.corners <= MOST_CORNERS).cloned();
                    let found = found.map(|m| {
                        let Some(bones) = m.bones else { return model::fit(m.mesh, &shape) };
                        self.figures += 1;
                        if self.figures > figure::MOST_KINDS {
                            return Err(format!("only {} kinds can have a model with bones", figure::MOST_KINDS));
                        }
                        let other = v.get("clips").and_then(|v| self.clips(&kind, v, &bones, load));
                        let (moves, sets, said) = match &other {
                            Some((from, clips, fit, lost)) => {
                                let key = format!("{path} with {clips}");
                                let (moves, sets, said) = self.moves(&kind, v, &key, from, Some(fit));
                                (moves, sets, said + lost.as_str())
                            }
                            // Its mistake is known already, and its own movements have other names.
                            None if v.get("clips").is_some() => return model::fit(bones.still(m.mesh), &shape),
                            None => self.moves(&kind, v, &path, &bones, None),
                        };
                        if moves.is_empty() {
                            let (mesh, better) = model::fit(bones.still(m.mesh), &shape)?;
                            return Ok((mesh, better.or((!bones.names().is_empty()).then(|| format!("note: {name}: {said}")))));
                        }
                        let mut mesh = m.mesh;
                        let new = Figure::new(moves, sets, &bones, &mut mesh, &shape)?;
                        self.moved += new.faces.list.len();
                        if self.moved > model::MOST_MOVED {
                            return Err(format!("the faces of all kinds together move more than {} corners", model::MOST_MOVED));
                        }
                        let faces = &new.faces;
                        let faces = match &faces.lost {
                            Some(e) => format!("; its faces are not shown: {e}"),
                            None if faces.names.is_empty() => String::new(),
                            None => format!("; its faces for face() are {}", faces.names.join(", ")),
                        };
                        figure = Some(new);
                        Ok((mesh, Some(format!("note: {name}: {said}{faces}"))))
                    });
                    match found {
                        Some(Ok((mut mesh, said))) => {
                            for v in &mut mesh.vertices {
                                // Its own pictures, unless the kind has another look for all of it.
                                let own = skin[1] == 0.0 && v.skin[1] > 0.0;
                                v.skin = if own {
                                    [skin[0], v.skin[1], v.skin[2], v.skin[3] + (skin[3] / COVERED).floor() * COVERED]
                                } else {
                                    skin
                                };
                            }
                            (model, note) = (Some(mesh), said);
                        }
                        Some(Err(e)) => self.say(&at, format!("{path}: {e}")),
                        None => {}
                    }
                }
                _ => {}
            }
        }
        if v.get("moves").is_some() && (v.get("model").is_none() || model.is_some() && figure.is_none()) {
            self.say(&format!("{at}.moves"), "needs a \"model\" with movements, as a .glb file can have them");
        }
        if v.get("clips").is_some() && (v.get("model").is_none() || model.is_some() && figure.is_none()) {
            self.say(&format!("{at}.clips"), "needs a \"model\" with bones, which then moves as that file says");
        }
        self.corners += fine.as_ref().or(model.as_ref()).map_or(0, |m| m.vertices.len());
        if self.corners > MOST_CORNERS {
            (model, fine, figure) = (None, None, None);
            self.say(&at, format!("the models and parts of all kinds together can have up to {MOST_CORNERS} corners"));
        }
        let usual = Paint {
            color: if v.get("model").or(v.get("texture")).is_some() { 0xffffff } else { 0xcbcbcb },
            looks: LOOKS.map(|l| l.1),
        };
        let paint = self.paint(&at, v, usual);
        let names = BODIES.map(|b| b.0);
        self.one_of(&format!("{at}.body"), "body", v.get("body"), &names);
        let body = v.get("body").and_then(|b| BODIES.iter().find(|known| b == known.0)).map(|b| b.1);
        match (&shape, v.get("body")) {
            (Some(_), None) => self.say(&at, format!("a shape needs a \"body\": {}", names.join(", "))),
            (Some(s), Some(b)) if s == RIVER && b != "none" && b != "trigger" => {
                self.say(&at, "the water of rivers cannot be solid: its body must be \"none\" or \"trigger\"");
            }
            (Some(s), Some(b)) if s.starts_with("ring") && b != "none" && b != "trigger" => {
                self.say(&at, "a ring cannot be solid: its body must be \"none\" or \"trigger\"");
            }
            (Some(s), Some(b)) if s.starts_with("hills") && b != "fixed" => {
                self.say(&at, "hills never move: their body must be \"fixed\"")
            }
            (None, b) if !solid.is_empty() && b.is_none_or(|b| ["none", "soft", "character"].iter().any(|w| b == w)) => {
                self.say(&at_solid, "needs the body \"fixed\", \"moving\", \"dynamic\" or \"trigger\"");
            }
            (None, Some(b)) if b != "none" && solid.is_empty() => self.say(&at, "a body needs a \"shape\", like \"box 1 1 1\""),
            _ => {}
        }
        let sea = |s: &String| mesh::parse(s).is_ok_and(|(name, n)| name == "plane" && n.iter().any(|n| *n > mesh::LARGEST));
        if solid.iter().map(|s| &s.1).chain(&shape).any(sea) && !matches!(body, None | Some(Body::None | Body::Trigger)) {
            self.say(
                &at,
                format!("a plane wider than {} cannot be solid: its body must be \"none\" or \"trigger\"", mesh::LARGEST),
            );
        }
        let ground = shape.as_ref().is_some_and(|s| ["hills", "box", "plane"].iter().any(|g| s.starts_with(g)));
        if v.get("grass").is_some() && !(ground && body == Some(Body::Fixed)) {
            self.say(&format!("{at}.grass"), "grows on hills, a box or a plane with the body \"fixed\"");
        }
        if let Some(name) = shape.as_ref().and_then(|s| s.split_whitespace().next()).filter(|_| body == Some(Body::Soft)) {
            if mesh::SHAPES.iter().any(|s| s.0 == name) && !soft::SHAPES.contains(&name) {
                self.say(&at, format!("a {name} cannot be soft, only: {}", soft::SHAPES.join(", ")));
            }
            if v.get("parts").or(v.get("model")).is_some() {
                self.say(&at, "something soft is drawn as it is bent: leave out \"parts\" and \"model\"");
            }
            if v.get("bounce").is_some() {
                self.say(&format!("{at}.bounce"), "does nothing for something soft: \"stiff\" says how it springs back");
            }
        }
        self.one_of(&format!("{at}.pins"), "place for pins", v.get("pins"), &soft::PINS);
        let stiff = self.number(&format!("{at}.stiff"), v.get("stiff"), 0.5, 0.0, 1.0);
        let pins = v.get("pins").and_then(Json::as_str);
        if pins.is_some_and(|p| p == "corners" || p == "edges")
            && shape.as_ref().is_some_and(|s| !s.contains("cloth") && !s.contains("sheet"))
        {
            self.say(&format!("{at}.pins"), "only a cloth or a sheet has pins at its corners or edges");
        }
        for (key, needs) in [
            ("pins", Body::Soft),
            ("stiff", Body::Soft),
            ("mass", Body::Dynamic),
            ("wheels", Body::Dynamic),
            ("liquid", Body::Trigger),
            ("flow", Body::Trigger),
        ] {
            if v.get(key).is_some() && body != Some(needs) && !(key == "mass" && body == Some(Body::Soft)) {
                let name = BODIES.iter().find(|b| b.1 == needs).map_or("", |b| b.0);
                self.say(&format!("{at}.{key}"), format!("needs the body \"{name}\""));
            }
        }
        if v.get("gravity").is_some() && !matches!(body, Some(Body::Dynamic | Body::Character)) {
            self.say(&format!("{at}.gravity"), "needs the body \"dynamic\" or \"character\": nothing else falls");
        }
        let what = format!("[x, y, z], how fast it carries what is inside each way, each from -{MOST_FLOW} to {MOST_FLOW}");
        let mut flow = self.numbers(&format!("{at}.flow"), v.get("flow"), [0.0; 3], &what);
        if flow.iter().any(|n| n.abs() > MOST_FLOW) {
            self.say(&format!("{at}.flow"), format!("must be {what}"));
            flow = [0.0; 3];
        }
        let beam = v.get("beam").map_or(0.0, |b| self.number(&format!("{at}.beam"), Some(b), 0.0, 1.0, 170.0));
        if v.get("beam").is_some() && v.get("light").is_none() {
            self.say(&format!("{at}.beam"), "needs \"light\" beside it: how far the beam reaches");
        }
        lamps.resize(if beam > 0.0 { lamps.len().max(1) } else { 1 }, [[0.0; 3], [0.0, 0.0, 1.0]]);
        let mass = v.get("mass").map(|m| self.number(&format!("{at}.mass"), Some(m), 1.0, 0.001, 1e6));
        let bounce = self.number(&format!("{at}.bounce"), v.get("bounce"), 0.0, 0.0, 1.0);
        let friction = self.number(&format!("{at}.friction"), v.get("friction"), 0.5, 0.0, 10.0);
        let soft = shape.as_ref().filter(|_| body == Some(Body::Soft) && model.is_none());
        let soft = soft.and_then(|s| Soft::new(s, pins, stiff, mass, friction)).map(Arc::new);
        let mut fields = self.fields(&format!("{at}.fields"), v.get("fields"), &[&BUILT_IN[..], &["at"]].concat());
        if v.get("stances").is_some() && fields.iter().any(|f| f.0 == stance::FIELD) {
            self.say(&format!("{at}.fields.stance"), "this name is taken: it says which of \"stances\" it is in");
        }
        let lower = each_stance(v).any(|s| s.1.get("high").is_some());
        if lower && body != Some(Body::Character) {
            self.say(&format!("{at}.stances"), "only the body \"character\" can be lower in one of them: leave out \"high\"");
        }
        self.mind_fields(&at, v, &mut fields);
        let stances = self.stances(&at, v, shape.as_ref(), figure.as_ref(), &mut fields);
        let ways = self.ways(&at, v, body, &fields);
        Kind {
            name: name.to_string(),
            ways,
            mind: None,
            mass,
            soft,
            gravity: self.number(&format!("{at}.gravity"), v.get("gravity"), 1.0, -10.0, 10.0),
            flow,
            liquid: self.number(&format!("{at}.liquid"), v.get("liquid"), 0.0, 0.0, 100.0),
            emits: self.emits(&format!("{at}.emits"), v.get("emits")),
            grass: self.number(&format!("{at}.grass"), v.get("grass"), 0.0, 0.0, 5.0),
            shadows: match v.get("shadows") {
                None => false,
                Some(s) => s.as_bool().unwrap_or_else(|| {
                    self.say(&format!("{at}.shadows"), "must be true or false: whether the light of this kind throws shadows");
                    false
                }),
            },
            wheels: None,
            label: Vec::new(),
            breaks: None,
            of: None,
            shape,
            solid,
            model,
            far,
            fine,
            land,
            river: None,
            figure,
            note,
            lamps,
            beam,
            skin,
            body: body.unwrap_or(Body::None),
            layer: InteractionGroups::all(),
            bounce,
            friction,
            paint,
            fields,
            stances,
        }
    }

    /// Which kinds go through each other. Each one that is named gets a layer of its own.
    fn passes(&mut self, members: &[(&str, &Json)], kinds: &mut [Kind]) {
        const MOST: usize = 31;
        let mut named = Vec::new();
        for (i, (name, v)) in members.iter().enumerate().filter(|m| m.1.1.get("passes").is_some()) {
            let at = format!("kinds.{name}.passes");
            if matches!(kinds[i].body, Body::None | Body::Trigger) {
                self.say(&at, "needs a solid body: everything goes through \"none\" and \"trigger\"");
            }
            for v in self.list(&at, v.get("passes")) {
                let other = self.text(&at, Some(v));
                let Some(k) = kinds.iter().position(|k| k.name == other) else {
                    self.say(&at, unknown("kind", other, kinds.iter().map(|k| k.name.as_str())));
                    continue;
                };
                if !named.contains(&k) {
                    named.push(k);
                }
                let layer = named.iter().position(|n| *n == k).unwrap_or(0);
                if layer >= MOST {
                    return self.say(&at, format!("all lists \"passes\" together can name up to {MOST} kinds"));
                }
                let layer = Layer::from_bits_truncate(1 << layer);
                kinds[k].layer.memberships = layer;
                kinds[i].layer.filter -= layer;
            }
        }
    }

    /// The roads, rivers and ridges of hills.
    fn lines(&mut self, at: &str, v: &Json, hills: bool) -> Vec<Line> {
        let mut out = Vec::new();
        for (name, way, wide, high) in
            [("roads", Way::Road, 6.0, ""), ("rivers", Way::River, 8.0, "deep"), ("ridges", Way::Ridge, 60.0, "high")]
        {
            let at = format!("{at}.{name}");
            if v.get(name).is_some() && !hills {
                self.say(&at, "needs a shape with hills, like \"hills 400 30 400 7\"");
            }
            for (i, v) in self.list(&at, v.get(name)).iter().enumerate() {
                let at = format!("{at}[{i}]");
                self.object(&at, Some(v), &["through", "wide", high][..if high.is_empty() { 2 } else { 3 }]);
                let places = self.list(&format!("{at}.through"), v.get("through"));
                let mut through = Vec::new();
                for (n, p) in places.iter().enumerate() {
                    through.push(self.numbers(&format!("{at}.through[{n}]"), Some(p), [n as f32; 2], "[x, z]"));
                }
                let close = |p: &[[f32; 2]]| (p[0][0] - p[1][0]).abs().max((p[0][1] - p[1][1]).abs()) < 1.0;
                if !(2..=land::MOST_POINTS).contains(&through.len()) || through.windows(2).any(close) {
                    let most = land::MOST_POINTS;
                    self.say(&format!("{at}.through"), format!("needs 2 to {most} places, each at least 1 from the one before"));
                    continue;
                }
                let wide = self.number(&format!("{at}.wide"), v.get("wide"), wide, 1.0, 500.0);
                let high = match way {
                    Way::Road => 0.0,
                    Way::River => self.number(&format!("{at}.deep"), v.get("deep"), 2.0, 0.1, 50.0),
                    Way::Ridge => self.number(&format!("{at}.high"), v.get("high"), 20.0, -500.0, 500.0),
                };
                out.push(Line { way, through, wide, high });
            }
        }
        if out.len() > land::MOST_LINES {
            self.say(at, format!("has {} roads, rivers and ridges, and the limit is {}", out.len(), land::MOST_LINES));
            out.clear();
        }
        out
    }

    /// One text, or a list of them.
    fn emits(&mut self, at: &str, v: Option<&Json>) -> Vec<Emits> {
        let all = match v {
            None => return Vec::new(),
            Some(Json::Array(all)) if all.len() <= 4 => all.clone(),
            Some(one) => vec![one.clone()],
        };
        let mut read = |one: &Json| {
            if one.is_object() { self.own_emits(at, one) } else { puffs::parse(one.as_str().unwrap_or_default()) }
        };
        let all: Vec<_> = all.iter().map(&mut read).collect();
        all.into_iter().filter_map(|one| one.map_err(|e| self.say(at, e)).ok()).collect()
    }

    /// One whose numbers the game says. What it leaves out is as in the form that it is like.
    fn own_emits(&mut self, at: &str, v: &Json) -> Result<Emits, String> {
        const KNOWN: [&str; 18] = [
            "like", "many", "life", "size", "up", "side", "falls", "wide", "sways", "glow", "opacity", "color", "look", "ahead",
            "once", "lands", "spins", "slows",
        ];
        self.object(at, Some(v), &KNOWN);
        let on = |name: &str| format!("{at}.{name}");
        let like = v.get("like").map_or("smoke", |_| self.text(&on("like"), v.get("like")));
        if !puffs::FORMS.iter().any(|f| f.name == like) {
            self.say(&on("like"), unknown("form", like, puffs::FORMS.iter().map(|f| f.name)));
        }
        let mut e = puffs::parse(like).or_else(|_| puffs::parse("smoke"))?;
        let f = &mut e.form;
        f.many = self.number(&on("many"), v.get("many"), f.many as f32, 1.0, 400.0) as u32;
        let [up, side, falls] = &mut f.speed;
        for (name, n, from, to) in [
            ("life", &mut f.life, 0.05, 60.0),
            ("up", up, -100.0, 100.0),
            ("side", side, -100.0, 100.0),
            ("falls", falls, -100.0, 100.0),
            ("wide", &mut f.wide, 0.0, 100.0),
            ("sways", &mut f.sways, 0.0, 100.0),
            ("glow", &mut f.glow, 0.0, 20.0),
            ("opacity", &mut f.opacity, 0.0, 1.0),
            ("spins", &mut e.spins, -20.0, 20.0),
            ("slows", &mut e.slows, 0.0, 100.0),
        ] {
            *n = self.number(&on(name), v.get(name), *n, from, to);
        }
        // One value for the whole time, or one for its beginning and one for its end.
        let two =
            |v: &'_ Json| v.as_array().filter(|a| a.len() == 2).map_or([v.clone(), v.clone()], |a| [a[0].clone(), a[1].clone()]);
        if let Some(size) = v.get("size").map(two) {
            f.grows = size.map(|n| self.number(&on("size"), Some(&n), 1.0, 0.0, 50.0));
        }
        if let Some(color) = v.get("color").map(two) {
            e.colors = color.map(|c| linear(self.color(&on("color"), Some(&c)).unwrap_or(0)));
        }
        if let Some(name) = v.get("look").map(|_| self.text(&on("look"), v.get("look"))) {
            match puffs::LOOKS.iter().find(|l| l.0 == name) {
                Some(l) => e.look = l.1,
                None => self.say(&on("look"), unknown("look", name, puffs::LOOKS.iter().map(|l| l.0))),
            }
        }
        [e.ahead, e.once, e.lands] = ["ahead", "once", "lands"].map(|name| self.flag(&on(name), v.get(name)));
        Ok(e)
    }

    fn breaks(&mut self, at: &str, v: &Json, k: &Kind) -> Option<Breaks> {
        let simple = v.is_number().then_some(v);
        if simple.is_none() {
            self.object(at, Some(v), &["blow", "pieces", "seconds", "holds"]);
        }
        let blow = simple.or(v.get("blow"));
        let usual = if k.is_bricks() { 60.0 } else { 16.0 };
        let most = broken::MOST_CUT as f32;
        let holds = v.get("holds");
        self.one_of(&format!("{at}.holds"), "way to hold", holds, &["bottom", "edges"]);
        if holds.is_some() && k.body != Body::Fixed {
            self.say(&format!("{at}.holds"), "needs the body \"fixed\": nothing else stays where it is");
        }
        let solid = k.has_shape() && matches!(k.body, Body::Fixed | Body::Dynamic | Body::Moving);
        let flat = |s: &String| ["hills", "plane"].iter().any(|n| s.starts_with(n));
        if !solid || k.figure.is_some() || k.shape.as_ref().is_some_and(flat) {
            self.say(
                at,
                "needs a solid thing with the body \"fixed\", \"moving\" or \"dynamic\", and no hills, plane or model that moves",
            );
            return None;
        }
        let many = k.drawn().indices.len() / 3;
        if many > broken::MOST_TRIANGLES {
            self.say(at, format!("is for things with up to {} triangles, and this one has {many}", broken::MOST_TRIANGLES));
            return None;
        }
        Some(Breaks {
            blow: blow.map_or(f32::INFINITY, |b| self.number(&format!("{at}.blow"), Some(b), 8.0, 0.1, 1000.0)),
            pieces: self.number(&format!("{at}.pieces"), v.get("pieces"), usual, 2.0, most) as usize,
            ticks: (self.number(&format!("{at}.seconds"), v.get("seconds"), 8.0, 0.0, 3600.0) * TICKS_PER_SECOND as f32) as u32,
            holds: holds.map(|h| h == "edges"),
            piece: 0,
        })
    }

    fn wheels(&mut self, at: &str, v: &Json, kinds: &[Kind]) -> Option<Wheels> {
        self.object(
            at,
            Some(v),
            &["kind", "at", "axles", "speed", "grip", "gears", "pull", "drives", "steers", "stiff", "damping", "on"],
        );
        let name = self.text(&format!("{at}.kind"), v.get("kind")).to_string();
        let Some(kind) = kinds.iter().position(|k| k.name == name) else {
            self.say(&format!("{at}.kind"), unknown("kind", &name, kinds.iter().map(|k| k.name.as_str())));
            return None;
        };
        let radius = forces::wheel(kinds[kind].shape.as_ref()).filter(|_| kinds[kind].body == Body::None);
        if radius.is_none() {
            self.say(&format!("{at}.kind"), format!("{name} must have a \"cylinder\" as its shape and the body \"none\""));
        }
        let [x, y, z] = self.position(&format!("{at}.at"), v.get("at"));
        let axles: Vec<f32> = match v.get("axles").map(|a| (a, a.as_array())) {
            None => vec![-z],
            Some((_, Some(all)))
                if (1..4).contains(&all.len())
                    && all.iter().all(|a| a.as_f64().is_some_and(|a| a < z.into() && a.abs() <= FAR.into())) =>
            {
                all.iter().filter_map(Json::as_f64).map(|a| a as f32).collect()
            }
            _ => {
                let says = "must be 1 to 3 numbers: how far before the middle each other axle is, like [-1, -2], and all behind the front one";
                self.say(&format!("{at}.axles"), says);
                Vec::new()
            }
        };
        let sides: &[f32] = if x == 0.0 { &[0.0] } else { &[-1.0, 1.0] };
        let places: Vec<[f32; 3]> =
            [z].iter().chain(&axles).flat_map(|z| sides.iter().map(move |side| [x * side, y, *z])).collect();
        let gears: Vec<f32> =
            v.get("gears").and_then(Json::as_array).into_iter().flatten().filter_map(Json::as_f64).map(|n| n as f32).collect();
        let rise = gears.windows(2).all(|g| g[0] < g[1]) && gears.iter().all(|g| (1.0..=200.0).contains(g));
        if let Some(all) = v.get("gears")
            && !((1..=10).contains(&gears.len()) && rise && all.as_array().is_some_and(|a| a.len() == gears.len()))
        {
            self.say(
                &format!("{at}.gears"),
                "must be 1 to 10 numbers: the highest speed in each gear, each above the one before it, like [8, 14, 20, 27]",
            );
        }
        if !gears.is_empty() && v.get("speed").is_some() {
            self.say(&format!("{at}.speed"), "is not needed beside \"gears\": the last gear says how fast it goes");
        }
        const ENDS: [&str; 3] = ["front", "back", "all"];
        for key in ["drives", "steers"] {
            self.one_of(&format!("{at}.{key}"), "axles", v.get(key), &ENDS);
        }
        let of = |key: &str, usual| v.get(key).and_then(Json::as_str).unwrap_or(usual);
        let (drives, steers) = (of("drives", "all"), of("steers", "front"));
        let last = axles.iter().copied().fold(z, f32::min);
        let way = |p: &[f32; 3]| {
            let (front, back) = (p[2] == z, p[2] == last);
            // Wheels behind turn the other way, so that left stays left. Those in the middle do what is between.
            let turn = match steers {
                "back" => -f32::from(u8::from(back)),
                "all" => (2.0 * p[2] - z - last) / (z - last).max(1e-3),
                _ => f32::from(u8::from(front)),
            };
            (drives == "all" || front == (drives == "front"), turn)
        };
        let grip = self.number(&format!("{at}.grip"), v.get("grip"), 1.0, 0.1, 5.0);
        // One number for all, or one for the front and one for the rest.
        let mut pair = |key: &str, from: f32, to: f32| match v.get(key) {
            Some(Json::Array(a)) if a.len() == 2 => {
                [0, 1].map(|n| self.number(&format!("{at}.{key}[{n}]"), a.get(n), 1.0, from, to))
            }
            Some(Json::Array(_)) => {
                self.say(&format!("{at}.{key}"), format!("must be a number from {from} to {to}, or two: in front and behind"));
                [1.0; 2]
            }
            one => [self.number(&format!("{at}.{key}"), one, 1.0, from, to); 2],
        };
        let (stiff, damping) = (pair("stiff", 0.5, 5.0), pair("damping", 0.1, 5.0));
        let mut on = Vec::new();
        for (name, n) in self.object(&format!("{at}.on"), v.get("on"), &[]) {
            let at = format!("{at}.on.{name}");
            match kinds.iter().position(|k| k.name == name) {
                Some(k) => on.push((k, self.number(&at, Some(n), 1.0, 0.01, 2.0))),
                None => self.say(&at, unknown("kind", name, kinds.iter().map(|k| k.name.as_str()))),
            }
        }
        Some(Wheels {
            kind,
            ways: places.iter().map(way).collect(),
            places,
            radius: radius?,
            speed: gears.last().copied().unwrap_or_else(|| self.number(&format!("{at}.speed"), v.get("speed"), 25.0, 1.0, 200.0)),
            grip,
            gears,
            pull: self.number(&format!("{at}.pull"), v.get("pull"), 10.0 * grip, 0.5, 100.0),
            springs: [0, 1].map(|n| [stiff[n], damping[n]]),
            on,
        })
    }

    /// Everything in a level, with what is in the files that it names.
    fn level(&mut self, at: &str, v: &Json, kinds: &[Kind], feet: &[[f32; 3]], load: Load) -> Vec<Place> {
        let list = self.list(at, Some(v));
        let named = |at: &str, list: &[Json]| -> Vec<(String, String)> {
            let all = list.iter().enumerate().filter(|(_, v)| names_file(v));
            all.filter_map(|(i, v)| Some((format!("{at}[{i}].file"), v["file"].as_str()?.to_string()))).collect()
        };
        let mut wanted = named(at, list);
        while let Some((at, path)) = wanted.pop() {
            // Each is read only once, however often it is named.
            if self.files.contains_key(&path) {
                continue;
            }
            let all = self.listed(&at, &path, load, "things, as in a level");
            wanted.extend(named(&format!("{path}: "), &all));
            self.files.insert(path, all);
        }
        let (files, mut all) = (std::mem::take(&mut self.files), Vec::new());
        self.entries(at, list, &files, None, &mut Vec::new(), &mut all);
        let places = self.filled(at, &all, kinds, feet, load);
        self.files = files;
        places
    }

    /// The list in a file, or an empty one.
    fn listed(&mut self, at: &str, path: &str, load: Load, of: &str) -> Vec<Json> {
        if !path.ends_with(".json") {
            self.say(at, "must be a .json file in the game's folder, like \"levels/village.json\"");
            return Vec::new();
        }
        let Some(bytes) = self.file(at, path, load) else { return Vec::new() };
        self.pages = self.pages.rotate_left(1) ^ sim::hash(&bytes);
        let text = String::from_utf8_lossy(&bytes);
        match serde_json::from_str(&text) {
            Err(e) => self.say(&format!("{path}: "), format!("not valid JSON: {e}")),
            Ok(_) if repeated(&text).is_some() => self.say(&format!("{path}: "), repeated(&text).unwrap_or_default()),
            Ok(Json::Array(all)) => return all,
            Ok(_) => self.say(&format!("{path}: "), format!("must be a list [ ... ] of {of}")),
        }
        Vec::new()
    }

    /// The strokes of a brush on hills: a list of them, or a file with one. `plants`: they say where something grows.
    fn strokes(&mut self, at: &str, v: &Json, plants: bool, load: Load) -> Vec<Stroke> {
        let (mut at, mut read) = (at.to_string(), Vec::new());
        if let Some(path) = v.as_str() {
            read = self.listed(&at, path, load, "strokes, like { \"through\": [[0, 0], [40, 10]], \"wide\": 20 }");
            at = format!("{path}: ");
        }
        let all = if v.is_string() { &read } else { self.list(&at, Some(v)) };
        if all.len() > land::MOST_STROKES {
            self.say(&at, format!("has {} strokes, and the limit is {}", all.len(), land::MOST_STROKES));
            return Vec::new();
        }
        let mut out = Vec::new();
        for (i, v) in all.iter().enumerate() {
            let at = format!("{at}[{i}]");
            let names: &[&str] = if plants { &["much"] } else { &["by", "to", "smooth"] };
            self.object(&at, Some(v), &[&["through", "wide"], names].concat());
            let places = self.list(&format!("{at}.through"), v.get("through"));
            if !(1..=land::MOST_IN_STROKE).contains(&places.len()) {
                self.say(&format!("{at}.through"), format!("needs 1 to {} places [x, z]", land::MOST_IN_STROKE));
                continue;
            }
            let mut through = Vec::new();
            for (n, p) in places.iter().enumerate() {
                through.push(self.numbers(&format!("{at}.through[{n}]"), Some(p), [0.0; 2], "[x, z]"));
            }
            let wide = self.number(&format!("{at}.wide"), v.get("wide"), 20.0, 4.0, 1000.0);
            let given: Vec<&str> = names.iter().copied().filter(|n| v.get(*n).is_some()).collect();
            let mut number = |name: &str, usual, from, to| self.number(&format!("{at}.{name}"), v.get(name), usual, from, to);
            let does = match given[..] {
                [] if plants => Does::Much(1.0),
                ["much"] => Does::Much(number("much", 1.0, 0.0, 1.0)),
                ["by"] => Does::By(number("by", 0.0, -500.0, 500.0)),
                ["to"] => Does::To(number("to", 0.0, -500.0, 500.0)),
                ["smooth"] => Does::Smooth(number("smooth", 1.0, 0.0, 1.0)),
                _ => {
                    self.say(&at, "needs one of \"by\": 3 (higher), \"to\": 12 (as high as that) and \"smooth\": 0.5");
                    continue;
                }
            };
            out.push(Stroke { through, wide, does });
        }
        out
    }

    /// The entries of a list, and of the files in it. `inside`: the files in which this list is.
    fn entries<'a>(
        &mut self,
        at: &str,
        list: &'a [Json],
        files: &'a BTreeMap<String, Vec<Json>>,
        group: Option<Group>,
        inside: &mut Vec<&'a str>,
        out: &mut Vec<Entry<'a>>,
    ) {
        for (i, json) in list.iter().enumerate() {
            let name = format!("{at}[{i}]");
            self.brought += usize::from(group.is_some() || names_file(json));
            // A small file can be named very often, and hold others.
            if self.brought > MOST_PLACES {
                return self.say("levels", format!("all levels together can hold up to {MOST_PLACES} things"));
            }
            if !names_file(json) {
                out.push(Entry { name, json, group });
                continue;
            }
            self.object(&name, Some(json), &["file", "at", "turn", "near"]);
            let path = self.text(&format!("{name}.file"), json.get("file"));
            let turn = self.number(&format!("{name}.turn"), json.get("turn"), 0.0, -360.0, 360.0);
            let on = json.get("at").and_then(Json::as_array).is_some_and(|a| a.len() == 2);
            let to = match json.get("at") {
                None => [0.0; 3],
                v if on => {
                    let [x, z] = self.numbers(&format!("{name}.at"), v, [0.0; 2], "[x, z] on hills, or [x, y, z]");
                    [x, 0.0, z]
                }
                v => self.position(&format!("{name}.at"), v),
            };
            let old = group.unwrap_or_default();
            let mut new = Group { at: old.put(to), turn: (old.turn + turn) % 360.0, ..old };
            if on {
                (new.at[1], new.on) = (0.0, Some([new.at[0], new.at[2]]));
            }
            if let (Some(near), Some(spots)) = (json.get("near"), self.spots.last_mut()) {
                new.spot = Some(spots.len());
                spots.push(Spot { name: path.to_string(), at: [new.at[0], new.at[2]], near: 0.0, things: Vec::new() });
                let (many, near) = (spots.len(), self.number(&format!("{name}.near"), Some(near), 200.0, 10.0, 2000.0));
                if many > MOST_SPOTS {
                    return self.say(&name, format!("a level can have up to {MOST_SPOTS} files with \"near\""));
                }
                self.spots.last_mut().into_iter().flatten().last().expect("there is one").near = near;
            }
            if inside.contains(&path) {
                self.say(&name, format!("{path} holds itself: {} > {path}", inside.join(" > ")));
            } else if inside.len() == DEEPEST {
                self.say(&name, format!("files can lie in each other up to {DEEPEST} deep: {} > {path}", inside.join(" > ")));
            } else if let Some(all) = files.get(path) {
                inside.push(path);
                self.entries(&format!("{path}: "), all, files, Some(new), inside, out);
                inside.pop();
            }
        }
    }

    /// The things of a level. What has only `[x, z]` stands on the hills there, and `scatter` puts many things on them.
    fn filled(&mut self, at: &str, list: &[Entry], kinds: &[Kind], feet: &[[f32; 3]], load: Load) -> Vec<Place> {
        // Which place that comes and goes each belongs to.
        let (mut written, mut places, mut spots) = (Vec::new(), Vec::new(), Vec::new());
        // Those of game.json first: the editor counts them.
        let single = || list.iter().filter(|e| e.json.get("scatter").is_none());
        for e in single().filter(|e| e.group.is_none()).chain(single().filter(|e| e.group.is_some())) {
            let Some(mut p) = self.place(&e.name, e.json, kinds) else { continue };
            let mut above = None;
            if let Some(g) = e.group {
                let [x, y, z] = p.at;
                (p.at, p.turn) = (g.put([x, if y.is_nan() { 0.0 } else { y }, z]), (p.turn + g.turn) % 360.0);
                above = g.on.filter(|_| !y.is_nan()).map(|on| (on, p.at[1]));
                if p.at.iter().any(|n| n.abs() > FAR) {
                    self.say(&format!("{}.at", e.name), format!("is more than {FAR} from the middle where its file was put"));
                }
                if y.is_nan() || above.is_some() {
                    p.at[1] = f32::NAN;
                }
            }
            written.push((&e.name, above));
            places.push(p);
            spots.push(e.group.and_then(|g| g.spot));
        }
        let lands: Vec<(Pose, &Land)> = (places.iter().filter(|p| !p.at[1].is_nan()))
            .filter_map(|p| Some((p.pose(), &**kinds[p.kind].land.as_ref()?)))
            .collect();
        let stand = |kind: usize, x: f32, z: f32, size: f32| {
            // Nothing is known about feet in a game without hills.
            let feet = *feet.get(kind)?;
            let stays = matches!(kinds[kind].body, Body::Fixed | Body::None);
            sow::stand(feet, stays, size, x, z, |x, z| land::height(lands.iter().copied(), x, z))
        };
        if lands.len() > MOST_LANDS {
            self.say(at, format!("holds {} hills, and the limit is {MOST_LANDS}", lands.len()));
            return places;
        }
        let flat = |p: &Place| [p.at[0], p.at[2], p.turn] == [0.0; 3] && kinds[p.kind].body == Body::Fixed;
        if self.wide && (lands.len() > 1 || !places.iter().filter(|p| kinds[p.kind].land.is_some()).all(flat)) {
            self.say(
                at,
                format!("hills wider than {} must be \"fixed\", at [0, height, 0], not turned, and only once", land::STORED),
            );
            return places;
        }
        for ((name, above), p) in written.into_iter().zip(&mut places).filter(|(_, p)| p.at[1].is_nan()) {
            let found = match above {
                // Hills cannot stand on hills.
                Some(([x, z], up)) if kinds[p.kind].land.is_none() => {
                    land::height(lands.iter().copied(), x, z).map(|high| high + up)
                }
                _ => stand(p.kind, p.at[0], p.at[2], p.paint.unwrap_or(kinds[p.kind].paint).looks[3]),
            };
            match found {
                Some(y) => p.at[1] = y,
                None => {
                    p.at[1] = 0.0;
                    self.say(&format!("{name}.at"), "must be [x, y, z], or [x, z] where the level has hills: here it has none");
                }
            }
        }
        // Where something was placed by hand nothing grows, apart from what lies under everything.
        let wide = |k: usize| feet.get(k).map_or(0.0, |f| f[1].max(f[2]));
        let taken: Vec<[f32; 3]> = places.iter().map(|p| [p.at[0], p.at[2], wide(p.kind)]).filter(|t| t[2] < 20.0).collect();
        let taken = Arc::new(taken);
        let mut dense: Vec<(f32, f32, usize)> = Vec::new();
        for (i, e) in list.iter().enumerate().filter(|(_, e)| e.json.get("scatter").is_some()) {
            let (at, v) = (e.name.as_str(), e.json);
            let mut one = v.clone();
            let members = one.as_object_mut().into_iter();
            members.for_each(|o| {
                ["scatter", "in", "apart", "high", "seed", "size", "where"].iter().for_each(|k| drop(o.remove(*k)))
            });
            one["at"] = serde_json::json!([0, 0, 0]);
            let Some(like) = self.place(at, &one, kinds) else { continue };
            let Some((pose, land)) = lands.first() else {
                self.say(at, "\"scatter\" puts things on hills, and this level has none");
                continue;
            };
            let half = (land.size()[0] / 2.0, land.size()[2] / 2.0);
            let middle = pose.translation;
            let whole = [middle.x - half.0, middle.z - half.1, middle.x + half.0, middle.z + half.1];
            let most = if land.wide() { 2e7 } else { MOST_PLACES as f32 };
            let many = self.number(&format!("{at}.scatter"), v.get("scatter"), 1.0, 1.0, most) as usize;
            let area = self.numbers(&format!("{at}.in"), v.get("in"), whole, "[x, z, x, z], from one corner to the other");
            let area = match e.group {
                Some(g) if v.get("in").is_some() => {
                    // It goes along with its file, and its sides stay along x and z.
                    let [x, _, z] = g.put([(area[0] + area[2]) / 2.0, 0.0, (area[1] + area[3]) / 2.0]);
                    let (a, b) = ((area[2] - area[0]).abs() / 2.0, (area[3] - area[1]).abs() / 2.0);
                    let (a, b) = if (g.turn / 90.0).round() % 2.0 == 0.0 { (a, b) } else { (b, a) };
                    [x - a, z - b, x + a, z + b]
                }
                _ => area,
            };
            let high =
                self.numbers(&format!("{at}.high"), v.get("high"), [-1e4, 1e4], "[from, to], the height of the ground there");
            let sizes = match v.get("size") {
                Some(Json::Number(_)) => [self.number(&format!("{at}.size"), v.get("size"), 1.0, 0.05, 20.0); 2],
                v => self.numbers(&format!("{at}.size"), v, [1.0; 2], "a number, or [from, to]"),
            };
            let apart = self.number(&format!("{at}.apart"), v.get("apart"), 2.0, 0.1, 1000.0);
            let seed = self.number(&format!("{at}.seed"), v.get("seed"), i as f32, 0.0, 1e6);
            let between = |from: f32, to: f32, part: f32| from + (to - from) * part;
            let only = self.grey(&format!("{at}.where"), v.get("where"), Some([land.size()[0], land.size()[2]]), load);
            // How much of the area has room for them, so that as many grow as asked for.
            let room = only.as_ref().filter(|g| !g.painted).map_or(1.0, |g| {
                let on = |i: usize| ((i % 64) as f32 + 0.5) / 64.0;
                let at = |i| Vector::new(between(area[0], area[2], on(i)), 0.0, between(area[1], area[3], on(i / 64)));
                let one = |p: Vector| g.over(land.size(), p.x, p.z);
                (0..4096).map(|i| one(pose.inverse_transform_point(at(i)))).sum::<f32>() / 4096.0
            });
            if room < 0.001 {
                self.say(&format!("{at}.where"), "is black in all of this area, so nothing grows there");
                continue;
            }
            if land.wide() {
                let mut area = area;
                (0..4).for_each(|n| area[n] = area[n].clamp(whole[n % 2], whole[n % 2 + 2]));
                let area = [area[0].min(area[2]), area[1].min(area[3]), area[0].max(area[2]), area[1].max(area[3])];
                let (many, size) = (many as f32, ((area[2] - area[0]) * (area[3] - area[1])).max(1.0) * room);
                let Some(cell) = sow::cell(many / size, apart) else {
                    self.say(at, "so many never find a place: less \"apart\" or a larger \"in\" makes room");
                    continue;
                };
                if !matches!(kinds[like.kind].body, Body::Fixed | Body::None) {
                    self.say(at, "on hills this wide, only what has the body \"fixed\" or \"none\" can be scattered");
                }
                if kinds[like.kind].land.is_some() {
                    self.say(at, "hills cannot be scattered");
                }
                if dense.len() == MOST_SOWN {
                    self.say(at, format!("on hills this wide, the limit is {MOST_SOWN} times \"scatter\""));
                    return places;
                }
                if let Some(g) = &only {
                    self.mask(g);
                }
                let (paint, feet) = (kinds[like.kind].paint, feet.get(like.kind).copied().unwrap_or_default());
                let (seed, taken) = (seed as u32, taken.clone());
                dense.push((sow::nearby(many, size), many / size, like.kind));
                let sown = Sown { like, paint, seed, up: middle.y, area, apart, cell, high, only, sizes, feet, taken };
                self.sown.last_mut().expect("each level has one").push(sown);
                continue;
            }
            let mut rng = Rng(seed as u64);
            let mut near: BTreeMap<(i32, i32), Vec<[f32; 2]>> = BTreeMap::new();
            let (before, side, mut hidden) = (places.len(), |n: f32| (n / apart).floor() as i32, 0);
            for _ in 0..(many as f32 * 12.0 / room) as usize {
                let [a, b, c, d] = [(); 4].map(|()| rng.unit());
                let (x, z) = (between(area[0], area[2], a), between(area[1], area[3], b));
                self.looking += 50 + taken.len();
                if places.len() - before + hidden == many || self.looking > MOST_LOOKING {
                    break;
                }
                let p = pose.inverse_transform_point(Vector::new(x, 0.0, z));
                let far = |t: &[f32; 3]| (t[0] - x).powi(2) + (t[1] - z).powi(2) > (t[2] + apart).powi(2);
                let high = land.at(p.x, p.z).is_some_and(|h| (high[0]..=high[1]).contains(&(h + middle.y)));
                if !high || !land.grows(p.x, p.z) || !taken.iter().all(far) {
                    continue;
                }
                if only.as_ref().is_some_and(|g| !g.painted && rng.unit() >= g.over(land.size(), p.x, p.z)) {
                    continue;
                }
                let cell = (side(x), side(z));
                let around = (-1..=1).flat_map(|i| (-1..=1).map(move |k| (cell.0 + i, cell.1 + k)));
                let close = |o: &[f32; 2]| (o[0] - x).powi(2) + (o[1] - z).powi(2) < apart * apart;
                if around.filter_map(|c| near.get(&c)).flatten().any(close) {
                    continue;
                }
                let size = between(sizes[0], sizes[1], d);
                let Some(y) = stand(like.kind, x, z, size) else { continue };
                near.entry(cell).or_default().push([x, z]);
                // Strokes only show what would grow there anyway, so that the others stay where they are.
                if only.as_ref().is_some_and(|g| g.painted && c >= g.over(land.size(), p.x, p.z)) {
                    hidden += 1;
                    continue;
                }
                spots.push(e.group.and_then(|g| g.spot));
                let mut new = Place { at: [x, y, z], turn: c * 360.0, scattered: true, ..like.clone() };
                if size != 1.0 {
                    new.paint.get_or_insert(kinds[like.kind].paint).looks[3] = size;
                }
                places.push(new);
            }
            let placed = places.len() - before + hidden;
            if placed < many && self.notes.len() < MOST_MISTAKES {
                let what = &kinds[like.kind].name;
                self.notes.push(format!(
                    "note: {at}: only {placed} of {many} {what} found a place: less \"apart\" or a larger \"in\" makes room"
                ));
            }
        }
        if places.len() > MOST_PLACES {
            self.say(at, format!("holds {} things, and the limit is {MOST_PLACES}", places.len()));
        } else if dense.iter().map(|d| d.0).sum::<f32>() > MOST_PLACES as f32 {
            self.say(at, format!("has more than {MOST_PLACES} things within 1100 units of a player: \"scatter\" fewer"));
        } else if piled(kinds, &places) || crowded(kinds, &dense) {
            self.say(at, "has too many solid things inside of each other: give them more room, or use the body \"none\"");
        }
        if spots.iter().all(Option::is_none) {
            return places;
        }
        let (mut here, mut wrong) = (Vec::new(), None);
        for (p, spot) in places.into_iter().zip(spots) {
            let Some(s) = spot.and_then(|n| self.spots.last_mut()?.get_mut(n)) else {
                here.push(p);
                continue;
            };
            let far = libm::hypotf(p.at[0] - s.at[0], p.at[2] - s.at[1]);
            if kinds[p.kind].land.is_some() || kinds[p.kind].river.is_some() {
                wrong = Some(format!("{}: hills and their water cannot come and go: put them into the level itself", s.name));
            } else if far > s.near {
                let (kind, near) = (&kinds[p.kind].name, s.near);
                let says = format!("{}: \"near\" is {near}, but a {kind} in it is {far:.0} away from its \"at\"", s.name);
                wrong = Some(format!("{says}: one could be there before it comes"));
            }
            s.things.push(p);
        }
        if let Some(wrong) = wrong {
            self.say(at, wrong);
        }
        here
    }

    /// Some numbers in a list.
    fn numbers<const N: usize>(&mut self, at: &str, v: Option<&Json>, usual: [f32; N], what: &str) -> [f32; N] {
        let Some(v) = v else { return usual };
        let all: Vec<f32> = v.as_array().into_iter().flatten().filter_map(Json::as_f64).map(|n| n as f32).collect();
        match <[f32; N]>::try_from(all) {
            Ok(n) if n.iter().all(|n| n.abs() <= FAR) && v.as_array().is_some_and(|a| a.len() == N) => n,
            _ => {
                self.say(at, format!("must be {what}"));
                usual
            }
        }
    }

    fn place(&mut self, at: &str, v: &Json, kinds: &[Kind]) -> Option<Place> {
        if !v.is_object() {
            self.say(at, "must be { \"kind\": ..., \"at\": [x, y, z] }");
            return None;
        }
        let name = self.text(&format!("{at}.kind"), v.get("kind"));
        let Some(kind) = kinds.iter().position(|k| k.name == name) else {
            if !name.is_empty() {
                self.say(at, unknown("kind", name, kinds.iter().map(|k| k.name.as_str())));
            }
            return None;
        };
        let looks = || LOOKS.iter().map(|l| l.0).chain(["color"]);
        let known: Vec<&str> =
            ["kind", "at", "turn"].into_iter().chain(looks()).chain(kinds[kind].fields.iter().map(|f| f.0.as_str())).collect();
        self.object(at, Some(v), &known);
        let mut fields = Vec::new();
        for (name, old) in &kinds[kind].fields {
            fields.push(match v.get(name) {
                None => old.clone(),
                Some(new) => {
                    let at = format!("{at}.{name}");
                    let new = self.value(&at, new);
                    if let Err(e) = old.accepts(&new).and_then(|()| kinds[kind].has_stance(name, &new)) {
                        self.say(&at, e);
                    }
                    new.like(old)
                }
            });
        }
        let paint = looks().any(|l| v.get(l).is_some()).then(|| self.paint(at, v, kinds[kind].paint));
        // Two numbers: on the hills there. How high that is comes later.
        let on = v.get("at").and_then(Json::as_array).is_some_and(|a| a.len() == 2);
        Some(Place {
            kind,
            paint,
            scattered: false,
            at: if on {
                let [x, z] = self.numbers(&format!("{at}.at"), v.get("at"), [0.0; 2], "[x, z] on hills, or [x, y, z]");
                [x, f32::NAN, z]
            } else {
                self.position(&format!("{at}.at"), v.get("at"))
            },
            turn: self.number(&format!("{at}.turn"), v.get("turn"), 0.0, -360.0, 360.0),
            fields,
        })
    }
}

/// The first key that an object has twice. The JSON reader would silently keep only the last one.
fn repeated(json: &str) -> Option<String> {
    let mut open: Vec<Vec<&str>> = Vec::new();
    let mut rest = json;
    while let Some(i) = rest.find(['"', '{', '}']) {
        let (found, after) = (rest.as_bytes()[i], &rest[i + 1..]);
        rest = after;
        match found {
            b'{' => open.push(Vec::new()),
            b'}' => drop(open.pop()),
            _ => {
                let mut escaped = false;
                let end = after.find(|c| {
                    let quote = c == '"' && !escaped;
                    escaped = c == '\\' && !escaped;
                    quote
                })?;
                rest = &after[end + 1..];
                let (key, keys) = (&after[..end], open.last_mut());
                if let Some(keys) = keys.filter(|_| rest.trim_start().starts_with(':')) {
                    if keys.contains(&key) {
                        let line = json[..json.len() - rest.len()].matches('\n').count() + 1;
                        return Some(format!("{line}: \"{key}\" is here twice, and only one can count"));
                    }
                    keys.push(key);
                }
            }
        }
    }
    None
}

/// The names inside `{...}` in a HUD text.
fn holes(text: &str) -> impl Iterator<Item = &str> {
    text.split('{').skip(1).map(|rest| rest.split('}').next().unwrap_or(rest))
}

/// Different pictures in the HUD of a game.
const MOST_ICONS: usize = 100;
/// Lines and boxes of the HUD, and how deep boxes can be in each other.
const MOST_LINES: usize = 2000;
const DEEPEST_BOX: usize = 8;

/// A HUD text with its `{names}` filled in.
pub fn fill(text: &str, fields: &[(String, Value)], values: &[Value]) -> String {
    // Once through the text, so that a value with {names} in it stays as it is.
    let (mut out, mut rest) = (String::new(), text);
    while let Some((before, after)) = rest.split_once('{') {
        out += before;
        let found = after.split_once('}').and_then(|(name, on)| Some((fields.iter().position(|f| f.0 == name)?, on)));
        rest = match found.and_then(|(i, on)| Some((values.get(i)?, on))) {
            Some((value, on)) => {
                out += &value.to_string();
                on
            }
            None => {
                out.push('{');
                after
            }
        };
    }
    out += rest;
    // No screen shows more, and a line can name a long text many times.
    out.chars().take(1000).collect()
}

/// Without signs that a terminal would take as a command. Games can come from others.
pub fn plain(text: &str) -> String {
    text.chars().map(|c| if c.is_control() && c != '\n' && c != '\t' { ' ' } else { c }).collect()
}

/// Edit distance, counting a swap of two neighbours ("tuoch") as one edit.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut d = vec![vec![0; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    d[0] = (0..=b.len()).collect();
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let sub = d[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = sub.min(d[i - 1][j] + 1).min(d[i][j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[a.len()][b.len()]
}

/// The error text for a name that is not in `known`: says what was meant, or lists what exists.
pub fn unknown<'a>(what: &str, name: &str, known: impl IntoIterator<Item = &'a str>) -> String {
    closest(what, name, known.into_iter().collect())
}

/// Apart, so that it is not built again for each kind of list.
fn closest(what: &str, name: &str, mut known: Vec<&str>) -> String {
    known.sort();
    // Comparing takes room for both lengths multiplied.
    let short = |k: &str| k.len().max(name.len()) <= 100;
    let close = known.iter().filter(|k| short(k)).map(|k| (distance(name, k), *k)).min();
    match close {
        Some((d, k)) if d <= 1 + name.chars().count() / 4 => {
            format!("unknown {what} \"{name}\", did you mean \"{k}\"? known: {}", known.join(", "))
        }
        _ if known.is_empty() => format!("unknown {what} \"{name}\", none are declared"),
        _ => format!("unknown {what} \"{name}\", known: {}", known.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_from_somebody_else_cannot_take_all_memory() {
        let texts: Fields = ["a", "b"].map(|n| (n.to_string(), Value::Int(0))).into();
        let values = [Value::Text("{b}{b}".into()), Value::Text("{a}{a}".into())];
        assert_eq!(fill("{a} {b} {c} {", &texts, &values), "{b}{b} {a}{a} {c} {");
        let long = "x".repeat(50_000);
        assert!(unknown("kind", &long, [long.as_str(), "ship"]).starts_with("unknown kind"));
        assert_eq!(plain("a\u{1b}[2Jb\n"), "a [2Jb\n");
        for (name, text) in [("a\\u0000", "t"), ("T", long.as_str())] {
            let json = format!(
                r#"{{ "smolengine": 1, "name": "{name}", "game": {{ "t": "{text}" }}, "kinds": {{}}, "levels": {{ "l": [] }} }}"#
            );
            let said = Game::parse(&json, "").err().unwrap().join("\n");
            assert!(said.contains("one line") || said.contains("50000 letters"), "{said}");
        }
        let many = |n: usize, one: &str| (0..n).map(|i| one.replace('#', &i.to_string())).collect::<Vec<_>>().join(",");
        let layers = vec!["sine 440"; 17].join(" + ");
        for (sounds, kinds, why) in [
            (many(40, r##""s#": "noise 10""##), String::new(), "300 seconds"),
            (format!(r#""s": "{layers}""#), String::new(), "16 layers"),
            (String::new(), many(900, r##""k#": { "nonsense": 1 }"##), "nonsense"),
            (String::new(), many(180, r##""k#": { "parts": [{ "shape": "sphere 1", "copies": 100 }] }"##), "corners"),
        ] {
            let json = format!(
                r#"{{ "smolengine": 1, "name": "T", "sounds": {{ {sounds} }}, "kinds": {{ {kinds} }}, "levels": {{ "l": [] }} }}"#
            );
            let said = Game::parse(&json, "").err().unwrap_or_default();
            assert!(said.len() <= MOST_MISTAKES && said.join("\n").contains(why), "{why}: {said:?}");
        }
        let long = [Value::Text("x".repeat(900)), Value::Int(1)];
        assert_eq!(fill("{a}{a}{a}", &texts, &long).len(), 1000);
    }

    #[test]
    fn suggests_only_when_close() {
        let hooks = ["coin_touch", "player_tick"];
        assert!(unknown("hook", "coin_tuoch", hooks).ends_with("did you mean \"coin_touch\"? known: coin_touch, player_tick"));
        assert!(unknown("field", "helth", ["speed", "health"]).contains("\"health\""));
        assert_eq!(unknown("field", "colour", ["at", "hp"]), "unknown field \"colour\", known: at, hp");
        assert!(unknown("field", "x", []).contains("none are declared"));
    }
}
