//! The rules language: Rhai, with the world behind checked handles, and every rule read before any of them runs.

use crate::figure::layers::SLACK;
use crate::play::{Keys, TICKS_PER_SECOND};
use crate::saved;
use crate::sim::{Event, Fade, MOST_SCENE, Over, SCENE, Shapes, Shot, What, World, focus, leap};
use crate::world::{BUILT_IN, Body, DEEPEST_FIELD, Game, Kind, LOOKS, Table, Value, hex, linear, unknown};
use rhai::{
    AST, ASTNode, CallFnOptions, Dynamic, Engine, EvalAltResult, Expr, FnCallExpr, ImmutableString, Position, Scope, Stmt,
};
use std::{cell::Cell, cell::RefCell, collections::BTreeMap, collections::HashMap, rc::Rc, sync::Arc};

type Res<T> = Result<T, Box<EvalAltResult>>;

/// Script steps in one tick that can only mean a loop that never ends.
/// ponytail: sorting or splitting something long counts as one step, so the worst tick still takes 10 s. Count those if it matters.
pub const ENDLESS: u64 = 500_000;
const LONGEST_TEXT: usize = 10_000;
/// Letters in a field of a thing. There can be thousands of things.
pub const LONGEST_FIELD: usize = 1_000;
const LONGEST_ARRAY: usize = 10_000;
/// What a list in a field holds.
pub const LONGEST_LIST: usize = 200;
/// What can wait for `after`, and what things can be told in one tick.
const MOST_LATER: usize = 10_000;
/// Effects with one name that a thing can have at once.
const MOST_STACKS: i64 = 100;
/// Loops that can be on.
const MOST_LOOPS: usize = 10_000;
/// Events kept for one play. Later ones are dropped, so that a rule that prints without end cannot fill the memory.
pub const MOST_EVENTS: usize = 50_000;
/// The last two came later: a function that takes something else can have their names, and a movement too.
pub const EVENTS: [&str; 7] = ["start", "tick", "touch", "break", "hear", "hit", "leave"];
pub const HIT: usize = 5;
pub const LEAVE: usize = 6;

/// A thing, as rules see it: its place in the list. That place only changes between ticks, when no rule runs.
#[derive(Clone, Copy, PartialEq)]
pub struct Me(pub usize);
/// The game's own fields, as rules see them.
#[derive(Clone, Copy)]
struct G;
/// A table of the game, or a part of one, which rules can only read.
#[derive(Clone)]
struct Rows(Arc<Table>);

/// What one rule used: how often it ran, and its script steps in all, in the tick where it is now, and in the worst one.
#[derive(Clone, Copy, Default)]
pub struct Cost {
    pub runs: u64,
    pub steps: u64,
    now: (u32, u64),
    pub worst: u64,
}

/// A value that is looked at after every rule and move.
#[derive(Default)]
pub struct Watch {
    question: AST,
    now: String,
    /// The tick, what changed it, and the value before and after.
    pub log: Vec<(u32, String, String, String)>,
}

/// Everything a rule can reach.
pub struct Shared {
    pub game: Rc<Game>,
    pub shapes: Shapes,
    pub world: RefCell<World>,
    pub keys: RefCell<Keys>,
    pub events: RefCell<Vec<Event>>,
    /// Script steps so far in this tick.
    pub steps: Cell<u64>,
    call: Cell<u64>,
    /// A question is asked, which must not change anything.
    asking: Cell<bool>,
    pub watch: RefCell<Option<Watch>>,
    /// What each rule used, for somebody who asks.
    pub costs: RefCell<Option<std::collections::BTreeMap<String, Cost>>>,
    /// A clock, for a window that shows where the time goes: a browser has none here.
    pub clock: Cell<Option<fn() -> f64>>,
    /// Seconds that physics took by that clock.
    pub physics: Cell<f64>,
    /// `ENDLESS`, and more for somebody who watches the rules, as that is none of the game.
    pub most: Cell<u64>,
    /// Writes down where the rules go, for somebody who stops them.
    #[cfg(not(target_family = "wasm"))]
    pub trace: RefCell<Option<Box<crate::stop::Trace>>>,
}

impl Shared {
    pub fn new(game: Rc<Game>, shapes: Shapes, world: World) -> Rc<Self> {
        Rc::new(Self {
            game,
            shapes,
            world: world.into(),
            keys: Keys::default().into(),
            events: Vec::new().into(),
            steps: 0.into(),
            call: 0.into(),
            asking: false.into(),
            watch: None.into(),
            costs: None.into(),
            clock: None.into(),
            physics: 0.0.into(),
            most: ENDLESS.into(),
            #[cfg(not(target_family = "wasm"))]
            trace: None.into(),
        })
    }

    pub fn log(&self, what: What) {
        let mut events = self.events.borrow_mut();
        if events.len() < MOST_EVENTS {
            events.push(Event { tick: self.world.borrow().tick, what });
        }
    }

    /// Lets a sound begin, from a thing or from nowhere. One that goes on is changed.
    pub(crate) fn sound(&self, i: Option<usize>, which: usize, how: [f32; 2]) -> Result<(), String> {
        let sound = &self.game.sounds[which];
        let (from, new) = {
            let w = &mut *self.world.borrow_mut();
            let t = i.map(|i| &w.things[i]);
            let new = !sound.loops || w.show.loops.insert((t.map(|t| t.id), which), how).is_none();
            (t.map(|t| (t.kind, t.at)), new)
        };
        if self.world.borrow().show.loops.len() > MOST_LOOPS {
            return Err(format!("more than {MOST_LOOPS} loops are on: end some with hush(me, \"{}\")", sound.name));
        }
        if new {
            self.log(What::Sound(which, from, how));
        }
        Ok(())
    }

    /// Finds a kind to look through all its things. Looking counts as script steps, or a loop around it could run for minutes.
    fn search(&self, name: &str) -> Res<usize> {
        let kind = self.kind(name)?;
        let things = &self.world.borrow().things;
        // Where most of them sleep, only the closest are looked at.
        let many = things.of(kind).len().min(things.awake().len() + 1000);
        self.steps.set(self.steps.get() + many as u64 / 8);
        Ok(kind)
    }

    /// The same for what looks at all things that are awake, and at those of the others that the physics engine finds.
    fn look<T>(&self, parts: u64, read: impl FnOnce() -> T) -> T {
        self.world.borrow().looked.set(0);
        let out = read();
        let w = self.world.borrow();
        self.steps.set(self.steps.get() + (w.things.awake().len() as u64 + w.looked.get()) / parts);
        out
    }

    /// Each time that a rule reads a field it gets a copy, and one of maps takes long to make.
    fn read(&self, v: &Value) {
        if v.maps() {
            self.steps.set(self.steps.get() + v.many() as u64);
        }
    }

    /// Things as a list for a rule.
    fn list(all: Vec<usize>, what: &str) -> Res<rhai::Array> {
        if all.len() > LONGEST_ARRAY {
            return Err(format!("{what}, and a list can hold {LONGEST_ARRAY}").into());
        }
        Ok(all.into_iter().map(|i| Dynamic::from(Me(i))).collect())
    }

    /// The same, the closest to `m` first. Of two that are equally close, the older one stays first.
    fn near_first(&self, m: Me, mut all: Vec<usize>, what: &str, smaller: &str) -> Res<rhai::Array> {
        self.steps.set(self.steps.get() + all.len() as u64 / 8);
        let w = self.world.borrow();
        crate::sort::sort_by(&mut all, |a, b| w.distance(m.0, *a).total_cmp(&w.distance(m.0, *b)));
        let many = all.len();
        Self::list(all, &format!("{what} finds {many} things: use a smaller {smaller}"))
    }

    fn overlaps(&self, m: Me, shape: &str, [x, y, z]: [Dynamic; 3], kind: Option<usize>) -> Res<rhai::Array> {
        let (shape, at) = (looking(shape)?, [coordinate(&x)?, coordinate(&y)?, coordinate(&z)?]);
        if let Some(k) = kind.map(|k| &self.game.kinds[k]).filter(|k| k.body == Body::None) {
            return Err(format!("{} has the body \"none\", and nothing overlaps that: use \"trigger\", or around", k.name).into());
        }
        let all = self.look(1, || self.world.borrow().overlaps(&self.game, &self.shapes, m.0, &shape, at, kind));
        self.near_first(m, all, "overlaps", "shape")
    }

    /// The speed for a jump of this height.
    fn leap(&self, gravity: f32, height: &Dynamic) -> Res<f32> {
        let n = number(height)?;
        if !(0.01..=1000.0).contains(&n) {
            return Err(format!("a jump rises by 0.01 to 1000 units, not {n}").into());
        }
        if gravity < 0.01 {
            return Err("without gravity a jump has no height: set me.vy instead".into());
        }
        Ok(leap(gravity, n as f32))
    }

    fn kind(&self, name: &str) -> Res<usize> {
        self.game.kind(name).ok_or_else(|| unknown("kind", name, self.game.kind_names()).into())
    }
}

fn to_script(v: &Value, w: &World) -> Dynamic {
    match v {
        // Gone is the same as none.
        Value::Thing(id) => id.and_then(|id| w.find(id)).map_or(Dynamic::UNIT, |i| Dynamic::from(Me(i))),
        Value::List(all) => all.iter().map(|v| to_script(v, w)).collect::<rhai::Array>().into(),
        Value::Map(all) => all.iter().map(|(k, v)| (k.as_str().into(), to_script(v, w))).collect::<rhai::Map>().into(),
        Value::Bool(v) => (*v).into(),
        Value::Int(v) => (*v).into(),
        Value::Float(v) => (*v).into(),
        Value::Text(v) => v.into(),
    }
}

fn from_script(v: &Dynamic, w: &World) -> Result<Value, String> {
    held(v, w, DEEPEST_FIELD, &mut { LONGEST_LIST })
}

/// The same for something inside a list or a map, which can be so deep, and for which there is so much room.
fn held(v: &Dynamic, w: &World, deep: usize, room: &mut usize) -> Result<Value, String> {
    let enter = |room: &mut usize, what: &str, many: usize| {
        *room = room.checked_sub(many).filter(|_| deep > 0).ok_or_else(|| {
            format!("a {what} in a field holds up to {LONGEST_LIST} values, in all, and can be {DEEPEST_FIELD} deep")
        })?;
        Ok::<_, String>(())
    };
    if let Ok(v) = v.as_int() {
        Ok(Value::Int(v))
    } else if v.is_float() {
        number(v).map(Value::Float)
    } else if let Ok(v) = v.as_bool() {
        Ok(Value::Bool(v))
    } else if let Ok(v) = v.as_immutable_string_ref() {
        Ok(Value::Text(v.to_string()))
    } else if let Some(me) = v.clone().try_cast::<Me>() {
        Ok(Value::Thing(w.things.get(me.0).filter(|t| t.alive).map(|t| t.id)))
    } else if v.is_unit() {
        Ok(Value::Thing(None))
    } else if let Ok(all) = v.as_array_ref() {
        if all.iter().any(Dynamic::is_array) {
            return Err("a list in a field holds no other lists directly: put them into maps, like #{ row: [1, 2] }".into());
        }
        enter(room, "list", all.len())?;
        all.iter().map(|v| held(v, w, deep - 1, room)).collect::<Result<_, _>>().map(Value::List)
    } else if let Some(all) = v.read_lock::<rhai::Map>() {
        enter(room, "map", all.len())?;
        let all = all.iter().map(|(k, v)| Ok((k.to_string(), held(v, w, deep - 1, room)?)));
        all.collect::<Result<_, String>>().map(|all| Value::Map(Arc::new(all)))
    } else if let Some(Rows(all)) = v.read_lock::<Rows>().as_deref() {
        // All of it may be far too much to make a copy first.
        enter(&mut room.clone(), "map", Value::Map(all.clone()).many())?;
        let all = all.iter().map(|(k, v)| (k.as_str().into(), row(v, w))).collect::<rhai::Map>();
        held(&all.into(), w, deep, room)
    } else {
        Err(format!("a field holds a number, text, true or false, a thing, a list, or a map, not {}", v.type_name()))
    }
}

/// A value of a table.
fn row(v: &Value, w: &World) -> Dynamic {
    match v {
        Value::Map(all) => Dynamic::from(Rows(all.clone())),
        Value::List(all) => all.iter().map(|v| row(v, w)).collect::<rhai::Array>().into(),
        v => to_script(v, w),
    }
}

/// The name of an effect, as it is kept.
fn cut(name: &str) -> String {
    name.chars().take(100).collect()
}

fn no_row(all: &Table, name: &str) -> String {
    format!("{} (tables are in game.json under tables)", unknown("row", name, all.keys().map(String::as_str)))
}

fn number(v: &Dynamic) -> Result<f64, String> {
    let n = v.as_float().or_else(|_| v.as_int().map(|i| i as f64)).map_err(|t| format!("needs a number, not {t}"))?;
    if n.is_finite() { Ok(n) } else { Err("the number is not finite, look for a division by 0".into()) }
}

/// A position, speed or angle. The limit keeps physics numbers meaningful.
fn coordinate(v: &Dynamic) -> Result<f32, String> {
    let n = number(v)?;
    if n.abs() <= 1e6 { Ok(n as f32) } else { Err(format!("{n} is too large, the limit is 1000000")) }
}

fn color(v: &Dynamic) -> Result<u32, String> {
    let text = v.as_immutable_string_ref().ok().and_then(|t| hex(&t));
    text.ok_or_else(|| "a color is a text like \"#ff8a3d\"".into())
}

/// A shape to look with. Simple ones only: a rule can ask for a new one each time, and others take long to make.
fn looking(text: &str) -> Res<rapier3d::prelude::SharedShape> {
    let well = |(name, n): &(&str, Vec<f32>)| {
        ["box", "sphere", "capsule", "cylinder", "cone"].contains(name) && n.iter().all(|n| (0.02..=100.0).contains(n))
    };
    crate::mesh::parse(text).ok().filter(well).and_then(|_| crate::sim::shape(text)).ok_or_else(|| {
        let how = "write a box, sphere, capsule, cylinder or cone with sizes from 0.02 to 100, like \"box 2 1 2\"";
        format!("\"{text}\" is no shape to look with: {how}").into()
    })
}

fn within(what: &str, v: &Dynamic, from: f32, to: f32) -> Result<f32, String> {
    let n = number(v)? as f32;
    if (from..=to).contains(&n) { Ok(n) } else { Err(format!("{what} takes a number from {from} to {to}, not {n}")) }
}

/// How many letters it holds.
fn letters(v: &Value) -> usize {
    match v {
        Value::Text(t) => t.chars().count(),
        Value::List(all) => all.iter().map(letters).sum(),
        Value::Map(all) => all.iter().map(|(k, v)| k.chars().count() + letters(v)).sum(),
        _ => 0,
    }
}

fn set(slot: &mut Value, name: &str, new: Result<Value, String>, longest: usize) -> Res<()> {
    let new = new.and_then(|new| slot.accepts(&new).map(|()| new)).and_then(|new| match &new {
        v if letters(v) > longest => Err(format!("it has {} letters, and a thing's field holds up to {longest}", letters(v))),
        _ => Ok(new),
    });
    *slot = new.map_err(|e| format!("cannot set \"{name}\": {e}"))?.like(slot);
    Ok(())
}

fn missing(kind: &Kind, name: &str) -> String {
    let known = kind.fields.iter().map(|f| f.0.as_str()).chain(BUILT_IN);
    format!(
        "{} (declare fields in game.json under kinds.{}.fields)",
        unknown(&format!("field on {}", kind.name), name, known),
        kind.name
    )
}

fn no_move(kind: &Kind, name: &str) -> String {
    let known = kind.figure.iter().flat_map(|f| &f.moves).map(|m| m.name.as_str());
    format!("{} (declare it in game.json under kinds.{}.moves)", unknown("movement", name, known), kind.name)
}

fn missing_game(game: &Game, name: &str) -> String {
    format!("{} (declare fields in game.json under game)", unknown("game field", name, game.fields.iter().map(|f| f.0.as_str())))
}

type One = fn(f64) -> f64;
type Two = fn(f64, f64) -> f64;
const ONE_NUMBER: [(&str, One); 16] = [
    ("sin", libm::sin),
    ("cos", libm::cos),
    ("tan", libm::tan),
    ("asin", libm::asin),
    ("acos", libm::acos),
    ("atan", libm::atan),
    ("sinh", libm::sinh),
    ("cosh", libm::cosh),
    ("tanh", libm::tanh),
    ("asinh", libm::asinh),
    ("acosh", libm::acosh),
    ("atanh", libm::atanh),
    ("exp", libm::exp),
    ("ln", libm::log),
    ("log", libm::log10),
    ("sqrt", libm::sqrt),
];
const TWO_NUMBERS: [(&str, Two); 4] =
    [("atan", libm::atan2), ("hypot", libm::hypot), ("pow", libm::pow), ("log", |x, base| libm::log(x) / libm::log(base))];

fn engine(s: &Rc<Shared>) -> Engine {
    let mut e = Engine::new();
    e.set_strict_variables(true).set_fail_on_invalid_map_property(true).disable_symbol("eval");
    // Small servers have little memory, and the language's own limits differ between test and release builds.
    e.set_max_call_levels(32).set_max_expr_depths(64, 32);
    e.set_max_string_size(LONGEST_TEXT).set_max_array_size(LONGEST_ARRAY).set_max_map_size(LONGEST_ARRAY);
    // One that holds itself twice, again and again, fills any memory in a few steps.
    e.disable_symbol("curry");
    // Reachable by name as text, past the check of the rules.
    let no_clock = || -> Res<()> { Err("rules cannot use the clock of the computer: use tick()".into()) };
    e.register_fn("timestamp", no_clock).register_fn("sleep", move |_: Dynamic| no_clock());
    e.register_fn("sleep", move |_: i64| no_clock()).register_fn("sleep", move |_: f64| no_clock());
    // The language would ask the system for these, and each system rounds them differently.
    e.disable_symbol("**").disable_symbol("**=");
    for (name, f) in ONE_NUMBER {
        e.register_fn(name, move |x: f64| f(x)).register_fn(name, move |x: i64| f(x as f64));
    }
    for (name, f) in TWO_NUMBERS {
        e.register_fn(name, move |x: f64, y: f64| f(x, y));
        e.register_fn(name, move |x: Dynamic, y: Dynamic| -> Res<f64> { Ok(f(number(&x)?, number(&y)?)) });
    }
    for name in ["floor", "ceiling", "round"] {
        e.register_fn(name, |x: i64| x);
    }
    e.register_type_with_name::<Me>("thing").register_type_with_name::<G>("game");
    e.register_fn("==", |a: Me, b: Me| a == b).register_fn("!=", |a: Me, b: Me| a != b);

    let c = s.clone();
    e.on_progress(move |n| {
        c.call.set(n);
        (c.steps.get() + n > c.most.get()).then(|| "this looks like a loop that never ends".into())
    });
    let c = s.clone();
    e.on_print(move |text| c.log(What::Print(text.chars().take(500).collect())));
    let c = s.clone();
    e.on_debug(move |text, _, _| c.log(What::Print(text.chars().take(500).collect())));

    for (i, name) in BUILT_IN[..7].iter().enumerate() {
        let c = s.clone();
        e.register_get(*name, move |m: &mut Me| {
            let t = &c.world.borrow().things[m.0];
            f64::from(if i < 3 {
                t.at[i]
            } else if i < 6 {
                t.vel[i - 3]
            } else {
                t.turn
            })
        });
        let c = s.clone();
        e.register_set(*name, move |m: &mut Me, v: Dynamic| -> Res<()> {
            let n = coordinate(&v).map_err(|e| format!("cannot set \"{name}\": {e}"))?;
            let t = &mut c.world.borrow_mut().things[m.0];
            let kind = &c.game.kinds[t.kind];
            if (3..6).contains(&i) && kind.body == Body::Fixed {
                return Err(format!("{} cannot have a speed: its body is \"fixed\", make it \"moving\"", kind.name).into());
            }
            // Put somewhere else, or thrown up: it no longer stands, so a jump would be one in the air.
            if (i < 3 && (n - t.at[i]).abs() > 1.0) || (i == 4 && n > 0.0) {
                (t.stood, t.climb) = (None, None);
            }
            if i < 3 {
                // It would fly back to its way at a great speed.
                t.glide = None;
                t.at[i] = n;
            } else if i < 6 {
                t.vel[i - 3] = n;
            } else {
                if t.soft.is_some() {
                    return Err(format!("{} cannot be turned: something soft has no direction of its own", kind.name).into());
                }
                t.turn = n;
                t.rot = None;
            }
            Ok(())
        });
    }
    for (i, (name, _, most)) in LOOKS.into_iter().enumerate() {
        let c = s.clone();
        e.register_get(name, move |m: &mut Me| {
            let t = &c.world.borrow().things[m.0];
            f64::from(t.paint.unwrap_or(c.game.kinds[t.kind].paint).looks[i])
        });
        let c = s.clone();
        e.register_set(name, move |m: &mut Me, v: Dynamic| -> Res<()> {
            let n = number(&v).map_err(|e| format!("cannot set \"{name}\": {e}"))?;
            let t = &mut c.world.borrow_mut().things[m.0];
            // Fading out may go a little too far, which is no mistake.
            t.paint.get_or_insert(c.game.kinds[t.kind].paint).looks[i] = (n as f32).clamp(0.0, most);
            Ok(())
        });
    }
    let c = s.clone();
    e.register_get("color", move |m: &mut Me| {
        let t = &c.world.borrow().things[m.0];
        format!("#{:06x}", t.paint.unwrap_or(c.game.kinds[t.kind].paint).color)
    });
    let c = s.clone();
    e.register_set("color", move |m: &mut Me, v: Dynamic| -> Res<()> {
        let color = color(&v)?;
        let t = &mut c.world.borrow_mut().things[m.0];
        t.paint.get_or_insert(c.game.kinds[t.kind].paint).color = color;
        Ok(())
    });
    for timed in [false, true] {
        let c = s.clone();
        let change = move |name: &str, v: Dynamic, seconds: Dynamic| -> Res<()> {
            let which = SCENE.iter().position(|s| *s == name).ok_or_else(|| unknown("look", name, SCENE))?;
            let most = MOST_SCENE[which];
            let to = match which {
                6 => [focus(within(name, &v, 0.0, most)?); 3],
                _ if most > 0.0 => [within(name, &v, 0.0, most)?; 3],
                _ => linear(color(&v)?),
            };
            let ticks = (within("look", &seconds, 0.0, 600.0)? * TICKS_PER_SECOND as f32) as u32;
            let mut w = c.world.borrow_mut();
            let (start, from) = (w.tick, w.show.scene(&c.game, which, w.tick));
            // 0 is no fog, which is the same as fog that is very far away.
            let far = |f: [f32; 3]| if which == 2 && ticks > 0 && f[0] == 0.0 { [500.0; 3] } else { f };
            w.show.scene[which] = Some(Fade { from: far(from), to: far(to), start, ticks });
            Ok(())
        };
        if timed {
            e.register_fn("look", change);
        } else {
            e.register_fn("look", move |name: &str, v: Dynamic| change(name, v, 0_i64.into()));
        }
    }
    let c = s.clone();
    let names: Vec<ImmutableString> = s.game.kind_names().map(Into::into).collect();
    e.register_get("kind", move |m: &mut Me| names[c.world.borrow().things[m.0].kind].clone());
    let c = s.clone();
    e.register_get("grounded", move |m: &mut Me| c.world.borrow().things[m.0].grounded);
    let c = s.clone();
    e.register_indexer_get(move |m: &mut Me, name: ImmutableString| -> Res<Dynamic> {
        let t = &c.world.borrow().things[m.0];
        let kind = &c.game.kinds[t.kind];
        let i = kind.fields.iter().position(|f| f.0 == name).ok_or_else(|| missing(kind, &name))?;
        c.read(&t.fields[i]);
        Ok(to_script(&t.fields[i], &c.world.borrow()))
    });
    let c = s.clone();
    e.register_indexer_set(move |m: &mut Me, name: ImmutableString, v: Dynamic| -> Res<()> {
        // `player.bag.len()` writes the bag back, whether it changed or not.
        if c.asking.get() {
            return Ok(());
        }
        let new = from_script(&v, &c.world.borrow());
        let t = &mut c.world.borrow_mut().things[m.0];
        let kind = &c.game.kinds[t.kind];
        if BUILT_IN.contains(&name.as_str()) {
            let how = if ["kind", "grounded"].contains(&name.as_str()) {
                "can be read but not set"
            } else {
                "is set with a dot, like me.x = 1"
            };
            return Err(format!("\"{name}\" {how}").into());
        }
        let i = kind.fields.iter().position(|f| f.0 == name).ok_or_else(|| missing(kind, &name))?;
        new.as_ref().map_or(Ok(()), |v| kind.has_stance(&name, v))?;
        set(&mut t.fields[i], &name, new, LONGEST_FIELD)
    });
    let c = s.clone();
    e.register_indexer_get(move |_: &mut G, name: ImmutableString| -> Res<Dynamic> {
        let i = c.game.fields.iter().position(|f| f.0 == name).ok_or_else(|| missing_game(&c.game, &name))?;
        c.read(&c.world.borrow().game[i]);
        Ok(to_script(&c.world.borrow().game[i], &c.world.borrow()))
    });
    let c = s.clone();
    e.register_fn("tables", move || Rows(c.game.tables.clone()));
    let c = s.clone();
    let read = move |t: &Rows, name: &str| {
        let v = t.0.get(name)?;
        // The rows of a map wait until somebody asks for them.
        c.steps.set(c.steps.get() + if let Value::List(_) = v { v.many() as u64 } else { 0 });
        Some(row(v, &c.world.borrow()))
    };
    let get = read.clone();
    let c = s.clone();
    e.register_indexer_get(move |t: &mut Rows, name: ImmutableString| -> Res<Dynamic> {
        Ok(get(t, &name).ok_or_else(|| {
            // It looks for a name that is close.
            c.steps.set(c.steps.get() + t.0.len() as u64 * 10);
            no_row(&t.0, &name)
        })?)
    });
    e.register_fn("get", move |t: Rows, name: &str| read(&t, name).unwrap_or(Dynamic::UNIT));
    let c = s.clone();
    e.register_indexer_set(move |t: &mut Rows, name: ImmutableString, v: Dynamic| -> Res<()> {
        // `tables().waves.len()` writes the list back, whether it changed or not.
        let same = |old| row(old, &c.world.borrow()).to_string() == v.to_string();
        if t.0.get(name.as_str()).is_some_and(same) {
            Ok(())
        } else {
            Err("tables can only be read: keep what changes in a field".into())
        }
    });
    e.register_fn("contains", |t: Rows, name: &str| t.0.contains_key(name));
    e.register_fn("len", |t: Rows| t.0.len() as i64);
    let c = s.clone();
    e.register_fn("keys", move |t: Rows| {
        c.steps.set(c.steps.get() + t.0.len() as u64);
        t.0.keys().map(|k| k.clone().into()).collect::<rhai::Array>()
    });
    let c = s.clone();
    e.register_fn("values", move |t: Rows| {
        c.steps.set(c.steps.get() + Value::Map(t.0.clone()).many() as u64);
        t.0.values().map(|v| row(v, &c.world.borrow())).collect::<rhai::Array>()
    });
    let c = s.clone();
    e.register_indexer_set(move |_: &mut G, name: ImmutableString, v: Dynamic| -> Res<()> {
        let i = c.game.fields.iter().position(|f| f.0 == name).ok_or_else(|| missing_game(&c.game, &name))?;
        let new = from_script(&v, &c.world.borrow());
        set(&mut c.world.borrow_mut().game[i], &name, new, LONGEST_TEXT)
    });

    let action = |s: &Shared, name: &str| -> Res<()> {
        let known = s.game.controls.iter().map(|c| c.0.as_str());
        if known.clone().any(|k| k == name) { Ok(()) } else { Err(unknown("control", name, known).into()) }
    };
    let c = s.clone();
    e.register_fn("held", move |name: &str| action(&c, name).map(|()| i64::from(c.keys.borrow().held.iter().any(|k| k == name))));
    let c = s.clone();
    e.register_fn("amount", move |name: &str| action(&c, name).map(|()| c.keys.borrow().amount(name)));
    let c = s.clone();
    e.register_fn("pressed", move |name: &str| action(&c, name).map(|()| c.keys.borrow().pressed.iter().any(|k| k == name)));
    let c = s.clone();
    e.register_fn("jump", move |m: Me, name: &str, height: Dynamic| -> Res<bool> {
        action(&c, name)?;
        let speed = c.leap(c.game.pull(c.world.borrow().things[m.0].kind), &height)?;
        let mut w = c.world.borrow_mut();
        let kind = &c.game.kinds[w.things[m.0].kind];
        if kind.body != Body::Character {
            return Err(format!("only a \"character\" can jump, and {} is not one: set me.vy", kind.name).into());
        }
        let control = c.game.controls.iter().position(|c| c.0 == name).unwrap_or(0);
        Ok(w.jump(m.0, control, c.keys.borrow().pressed.iter().any(|k| k == name), speed))
    });
    let c = s.clone();
    e.register_fn("leap", move |height: Dynamic| c.leap(c.game.gravity, &height).map(f64::from));
    let c = s.clone();
    e.register_fn("ray", move |m: Me, x: Dynamic, y: Dynamic, z: Dynamic| -> Res<Dynamic> {
        let way = [coordinate(&x)?, coordinate(&y)?, coordinate(&z)?];
        // Each thing is asked exactly, which costs much more than a look at its place.
        let hit = c.look(1, || c.world.borrow().ray(&c.game, &c.shapes, m.0, way));
        Ok(hit.map_or(Dynamic::UNIT, |i| Dynamic::from(Me(i))))
    });
    let map = |at: [f32; 3]| -> rhai::Map {
        ["x", "y", "z"].into_iter().zip(at).map(|(n, v)| (n.into(), f64::from(v).into())).collect()
    };
    let met = move |hit: Option<(usize, [f32; 3], [f32; 3], f32)>| {
        hit.map_or(Dynamic::UNIT, |(i, at, faces, far)| {
            let mut all = map(at);
            all.extend([("thing".into(), Dynamic::from(Me(i))), ("normal".into(), map(faces).into())]);
            all.insert("distance".into(), f64::from(far).into());
            all.into()
        })
    };
    for (name, whole) in [("probe", false), ("sweep", true)] {
        let c = s.clone();
        e.register_fn(name, move |m: Me, x: Dynamic, y: Dynamic, z: Dynamic| -> Res<Dynamic> {
            let way = [coordinate(&x)?, coordinate(&y)?, coordinate(&z)?];
            let kind = c.world.borrow().things[m.0].kind;
            if whole && c.shapes[kind].is_none() {
                return Err(format!("{} has no shape for sweep: probe is a ray from its middle", c.game.kinds[kind].name).into());
            }
            let w = c.world.borrow();
            Ok(met(c.look(1, || {
                if whole { w.sweep(&c.game, &c.shapes, m.0, way, None) } else { w.probe(&c.game, &c.shapes, m.0, way) }
            })))
        });
    }
    let c = s.clone();
    e.register_fn("sweep", move |m: Me, x: Dynamic, y: Dynamic, z: Dynamic, shape: &str| -> Res<Dynamic> {
        let (way, shape) = ([coordinate(&x)?, coordinate(&y)?, coordinate(&z)?], looking(shape)?);
        Ok(met(c.look(1, || c.world.borrow().sweep(&c.game, &c.shapes, m.0, way, Some(shape)))))
    });
    let c = s.clone();
    e.register_fn("blow", move |m: Me, other: Me, speed: Dynamic| -> Res<f64> {
        let w = c.world.borrow();
        // What nothing moves is as heavy as can be, and two of these give no blow.
        let light: f32 = [m, other].map(|m| w.heavy(&c.game, m.0).recip()).iter().sum();
        Ok(if light > 1e-9 { number(&speed)? / f64::from(light) } else { 0.0 })
    });
    let c = s.clone();
    e.register_fn("overlaps", move |m: Me, shape: &str, x: Dynamic, y: Dynamic, z: Dynamic| {
        c.overlaps(m, shape, [x, y, z], None)
    });
    let c = s.clone();
    e.register_fn("overlaps", move |m: Me, shape: &str, x: Dynamic, y: Dynamic, z: Dynamic, kind: &str| {
        c.overlaps(m, shape, [x, y, z], Some(c.kind(kind)?))
    });
    let around = |c: &Shared, m: Me, radius: Dynamic, kind: Option<usize>| -> Res<rhai::Array> {
        let radius = within("around", &radius, 0.0, 1e6)?;
        let all = c.look(4, || c.world.borrow().around(&c.game, m.0, radius, |t| kind.is_none_or(|k| k == t.kind)));
        c.near_first(m, all, "around", "distance")
    };
    let c = s.clone();
    e.register_fn("around", move |m: Me, radius: Dynamic| around(&c, m, radius, None));
    let c = s.clone();
    e.register_fn("around", move |m: Me, radius: Dynamic, kind: &str| around(&c, m, radius, Some(c.kind(kind)?)));
    // Each of these takes 2 at its end for the second player.
    let second = |player: i64| -> Res<usize> {
        if let 1 | 2 = player { Ok(player as usize - 1) } else { Err(format!("there are players 1 and 2, not {player}").into()) }
    };
    let aim = |c: &Shared, m: Me, player: usize| {
        let mut w = c.world.borrow_mut();
        if let Some([turn, _]) = w.aimed_from(&c.game, w.things[m.0].at, player) {
            (w.things[m.0].turn, w.things[m.0].rot) = (turn, None);
        }
    };
    let c = s.clone();
    e.register_fn("aim", move |m: Me| aim(&c, m, 0));
    let c = s.clone();
    e.register_fn("aim", move |m: Me, player: i64| -> Res<()> {
        aim(&c, m, second(player)?);
        Ok(())
    });
    let spot = |c: &Shared, player: usize| {
        // Each thing is asked, as for a ray.
        c.look(1, || c.world.borrow().spot(&c.game, &c.shapes, player))
    };
    let aimed =
        move |c: &Shared, player: usize| spot(c, player).and_then(|s| s.1).map_or(Dynamic::UNIT, |i| Dynamic::from(Me(i)));
    let c = s.clone();
    e.register_fn("aimed", move || aimed(&c, 0));
    let c = s.clone();
    e.register_fn("aimed", move |player: i64| -> Res<Dynamic> { Ok(aimed(&c, second(player)?)) });
    // Nobody has pointed yet: straight ahead.
    let place = move |c: &Shared, player: usize| -> [f32; 3] {
        let ahead = |w: &World| {
            let me = w.followed(&c.game, player).or_else(|| w.player(&c.game));
            me.map_or([0.0; 3], |t| {
                (rapier3d::math::Vector::from(t.at) + crate::aim::way([t.turn, 0.0]) * rapier3d::math::Vector::Z * 10.0).into()
            })
        };
        spot(c, player).map_or_else(|| ahead(&c.world.borrow()), |s| s.0)
    };
    let c = s.clone();
    e.register_fn("spot", move || map(place(&c, 0)));
    let c = s.clone();
    e.register_fn("spot", move |player: i64| -> Res<rhai::Map> { Ok(map(place(&c, second(player)?))) });
    let shoot = move |c: &Shared, m: Me, speed: Dynamic, player: usize| -> Res<()> {
        let speed = within("shoot", &speed, 0.0, 1000.0)?;
        let kind = &c.game.kinds[c.world.borrow().things[m.0].kind];
        if kind.body == Body::Fixed {
            return Err(format!("{} cannot fly: its body is \"fixed\"", kind.name).into());
        }
        c.world.borrow_mut().things[m.0].shot = true;
        let to = place(c, player);
        c.world.borrow_mut().throw(m.0, to, speed);
        Ok(())
    };
    let c = s.clone();
    e.register_fn("shoot", move |m: Me, speed: Dynamic| shoot(&c, m, speed, 0));
    let c = s.clone();
    e.register_fn("shoot", move |m: Me, speed: Dynamic, player: i64| shoot(&c, m, speed, second(player)?));
    let c = s.clone();
    e.register_fn("height", move |x: Dynamic, z: Dynamic| -> Res<Dynamic> {
        c.steps.set(c.steps.get() + c.world.borrow().hills() as u64 / 8);
        let high = c.world.borrow().height(&c.game, coordinate(&x)?, coordinate(&z)?);
        Ok(high.map_or(Dynamic::UNIT, |h| f64::from(h).into()))
    });
    let c = s.clone();
    e.register_fn("ahead", move |m: Me, speed: Dynamic| -> Res<()> {
        let speed = within("ahead", &speed, -1000.0, 1000.0)?;
        let t = &mut c.world.borrow_mut().things[m.0];
        let (sin, cos) = libm::sincosf(t.turn.to_radians());
        (t.vel[0], t.vel[2]) = (sin * speed, cos * speed);
        Ok(())
    });
    let join = |c: &Shared, a: Me, b: Me, how: &str, at: Option<[f32; 3]>| -> Res<()> {
        Ok(c.world.borrow_mut().join(&c.game, a.0, b.0, how, at)?)
    };
    let c = s.clone();
    e.register_fn("join", move |a: Me, b: Me, how: &str| join(&c, a, b, how, None));
    let c = s.clone();
    e.register_fn("join", move |a: Me, b: Me, how: &str, x: Dynamic, y: Dynamic, z: Dynamic| -> Res<()> {
        join(&c, a, b, how, Some([coordinate(&x)?, coordinate(&y)?, coordinate(&z)?]))
    });
    let c = s.clone();
    e.register_fn("cut", move |m: Me| c.world.borrow_mut().cut(m.0));
    let motor = |c: &Shared, m: Me, n: Dynamic, to: bool, strength: Option<Dynamic>| -> Res<()> {
        let most = if to { 1000.0 } else { 5000.0 };
        let n = within("motor", &n, -most, most)?;
        let strength = strength.map(|n| within("the strength of a motor", &n, 0.0, 1e6)).transpose()?;
        if c.world.borrow_mut().motor(m.0, n, to, strength) {
            return Ok(());
        }
        Err("only what was joined to something with a \"hinge\" or a \"slide\" has a motor: join(me, other, \"hinge y\")".into())
    };
    let c = s.clone();
    e.register_fn("motor", move |m: Me, speed: Dynamic| motor(&c, m, speed, false, None));
    let c = s.clone();
    let motor_to = move |c: &Shared, m: Me, place: Dynamic, to: &str, strength: Option<Dynamic>| -> Res<()> {
        if to != "to" {
            return Err(format!("write motor(me, 45, \"to\") to go to a place, not \"{to}\"").into());
        }
        motor(c, m, place, true, strength)
    };
    e.register_fn("motor", move |m: Me, place: Dynamic, to: &str| motor_to(&c, m, place, to, None));
    let c = s.clone();
    e.register_fn("motor", move |m: Me, place: Dynamic, to: &str, most: Dynamic| motor_to(&c, m, place, to, Some(most)));
    let limit = |c: &Shared, m: Me, from: Option<Dynamic>, to: Dynamic| -> Res<()> {
        let to = within("limit", &to, if from.is_some() { -1000.0 } else { 0.0 }, 1000.0)?;
        let from = from.map(|n| within("limit", &n, -1000.0, to)).transpose()?;
        if c.world.borrow_mut().limit(m.0, from, to) {
            return Ok(());
        }
        Err("limit(me, -10, 90) is for what was joined with a \"hinge\" or a \"slide\", and limit(me, 3) for a \"ball\", \"rope\" or \"spring\"".into())
    };
    let c = s.clone();
    e.register_fn("limit", move |m: Me, from: Dynamic, to: Dynamic| limit(&c, m, Some(from), to));
    let c = s.clone();
    e.register_fn("limit", move |m: Me, to: Dynamic| limit(&c, m, None, to));
    let c = s.clone();
    e.register_fn("joint", move |m: Me| -> Dynamic {
        let Some((other, at, strain)) = c.look(1, || c.world.borrow().held_by(m.0)) else { return Dynamic::UNIT };
        let mut all = rhai::Map::from([("thing".into(), Dynamic::from(Me(other)))]);
        all.extend([("at", at), ("strain", strain)].map(|(name, n)| (name.into(), f64::from(n).into())));
        all.into()
    });
    let loose = |c: &Shared, what: &str, m: Me| -> Res<()> {
        let kind = &c.game.kinds[c.world.borrow().things[m.0].kind];
        if kind.body == Body::Dynamic {
            Ok(())
        } else {
            Err(format!("{what} needs the body \"dynamic\", and {} has another", kind.name).into())
        }
    };
    let c = s.clone();
    e.register_fn("spin", move |m: Me, x: Dynamic, y: Dynamic, z: Dynamic| -> Res<()> {
        loose(&c, "spin", m)?;
        let speed = |v: &Dynamic| within("spin", v, -5000.0, 5000.0);
        c.world.borrow_mut().spin(m.0, [speed(&x)?, speed(&y)?, speed(&z)?]);
        Ok(())
    });
    let c = s.clone();
    e.register_fn("push", move |m: Me, x: Dynamic, y: Dynamic, z: Dynamic| -> Res<()> {
        loose(&c, "push", m)?;
        let force = [coordinate(&x)?, coordinate(&y)?, coordinate(&z)?];
        c.world.borrow_mut().force(m.0, force);
        Ok(())
    });
    let c = s.clone();
    let wheels = |c: &Shared, m: Me, what: &str| -> Res<usize> {
        let kind = &c.game.kinds[c.world.borrow().things[m.0].kind];
        let gears = kind.wheels.as_ref().map(|w| w.gears.len());
        gears.ok_or_else(|| format!("{} cannot {what}: it has no \"wheels\" in game.json", kind.name).into())
    };
    let drive = move |c: &Shared, m: Me, how: [Dynamic; 3]| -> Res<()> {
        wheels(c, m, "drive")?;
        let [gas, steer, hand] = [number(&how[0])?, number(&how[1])?, number(&how[2])?].map(|n| (n as f32).clamp(-1.0, 1.0));
        c.world.borrow_mut().things[m.0].drive = Some([gas, steer, hand.max(0.0)]);
        Ok(())
    };
    e.register_fn("drive", move |m: Me, gas: Dynamic, steer: Dynamic| drive(&c, m, [gas, steer, 0_i64.into()]));
    let c = s.clone();
    e.register_fn("drive", move |m: Me, gas: Dynamic, steer: Dynamic, hand: Dynamic| drive(&c, m, [gas, steer, hand]));
    let c = s.clone();
    e.register_fn("gear", move |m: Me, gear: i64| -> Res<()> {
        let most = wheels(&c, m, "shift")?;
        let fits = i8::try_from(gear).ok().filter(|g| (0..=most as i64).contains(&i64::from(*g)) && most > 0);
        let Some(gear) = fits else {
            let why = if most == 0 {
                "its \"wheels\" have no \"gears\"".into()
            } else {
                format!("it has the gears 1 to {most}, and 0 lets it shift by itself")
            };
            return Err(format!("there is no gear {gear}: {why}").into());
        };
        c.world.borrow_mut().gear(m.0, gear);
        Ok(())
    });
    let c = s.clone();
    e.register_fn("engine", move |m: Me| -> Res<Dynamic> {
        wheels(&c, m, "say what its engine does")?;
        let Some(now) = c.world.borrow().engine(&c.game, m.0) else { return Ok(Dynamic::UNIT) };
        let mut all = rhai::Map::new();
        for (name, n) in [("speed", now.speed), ("turns", now.turns), ("slides", now.slides)] {
            all.insert(name.into(), f64::from(n).into());
        }
        all.insert("gear".into(), i64::from(now.gear).into());
        Ok(all.into())
    });
    let c = s.clone();
    e.register_fn("depth", move |m: Me| f64::from(c.look(8, || c.world.borrow().depth(&c.game, &c.shapes, m.0))));
    let c = s.clone();
    e.register_fn("blast", move |m: Me, radius: Dynamic, speed: Dynamic| -> Res<rhai::Array> {
        let (radius, speed) = (within("blast", &radius, 0.1, 1000.0)?, within("blast", &speed, 0.0, 1000.0)?);
        let hit = c.look(4, || c.world.borrow_mut().blast(&c.game, &c.shapes, m.0, radius, speed))?;
        let many = hit.len();
        Shared::list(hit, &format!("blast reaches {many} things: use a smaller radius"))
    });
    let c = s.clone();
    e.register_fn("shatter", move |m: Me, kind: &str| -> Res<rhai::Array> {
        let (into, was) = (c.kind(kind)?, c.world.borrow().things[m.0].kind);
        if !c.world.borrow().things[m.0].alive {
            return Ok(rhai::Array::new());
        }
        let new = c.world.borrow_mut().shatter(&c.game, &c.shapes, m.0, into)?;
        // Making a thing costs much more than a look at one.
        c.steps.set(c.steps.get() + new.len() as u64 * 10);
        c.log(What::Removed(was));
        c.log(What::Created(into));
        Ok(new.into_iter().map(|i| Dynamic::from(Me(i))).collect())
    });
    let apart = |c: &Shared, m: Me, at: Option<[f32; 3]>, speed: f32| -> Res<rhai::Array> {
        let mut w = c.world.borrow_mut();
        let t = &w.things[m.0];
        if !t.alive {
            return Ok(rhai::Array::new());
        }
        let (was, from) = (t.kind, at.unwrap_or(t.at).into());
        let new = w.come_apart(&c.game, &c.shapes, m.0, from, speed)?;
        drop(w);
        c.steps.set(c.steps.get() + new.len() as u64 * 10);
        c.log(What::Removed(was));
        Ok(new.into_iter().map(|i| Dynamic::from(Me(i))).collect())
    };
    let c = s.clone();
    e.register_fn("shatter", move |m: Me| apart(&c, m, None, 0.0));
    let c = s.clone();
    e.register_fn("shatter", move |m: Me, x: Dynamic, y: Dynamic, z: Dynamic, speed: Dynamic| -> Res<rhai::Array> {
        let at = [coordinate(&x)?, coordinate(&y)?, coordinate(&z)?];
        apart(&c, m, Some(at), within("shatter", &speed, 0.0, 1000.0)?)
    });
    let named = |c: &Shared, name: &str| -> Res<usize> {
        let known = c.game.sounds.iter().map(|s| s.name.as_str());
        known.clone().position(|k| k == name).ok_or_else(|| unknown("sound", name, known).into())
    };
    let sound = move |c: &Shared, m: Option<Me>, name: &str, how: [Dynamic; 2]| -> Res<()> {
        let (which, [high, loud]) = (named(c, name)?, how);
        // An engine that runs a little too fast is no mistake.
        let how = [(number(&high)? as f32).clamp(0.1, 8.0), (number(&loud)? as f32).clamp(0.0, 4.0)];
        Ok(c.sound(m.map(|m| m.0), which, how)?)
    };
    // How high and how loud may be left out.
    let usual = || Dynamic::from(1_i64);
    let c = s.clone();
    e.register_fn("sound", move |name: &str| sound(&c, None, name, [usual(), usual()]));
    let c = s.clone();
    e.register_fn("sound", move |name: &str, high: Dynamic| sound(&c, None, name, [high, usual()]));
    let c = s.clone();
    e.register_fn("sound", move |name: &str, high: Dynamic, loud: Dynamic| sound(&c, None, name, [high, loud]));
    let c = s.clone();
    e.register_fn("sound", move |m: Me, name: &str| sound(&c, Some(m), name, [usual(), usual()]));
    let c = s.clone();
    e.register_fn("sound", move |m: Me, name: &str, high: Dynamic| sound(&c, Some(m), name, [high, usual()]));
    let c = s.clone();
    e.register_fn("sound", move |m: Me, name: &str, high: Dynamic, loud: Dynamic| sound(&c, Some(m), name, [high, loud]));
    let c = s.clone();
    e.register_fn("volume", move |group: &str, loud: Dynamic| -> Res<()> {
        let known = || c.game.groups.iter().map(|g| g.name.as_str());
        let which = known().position(|k| k == group).ok_or_else(|| unknown("group of sounds", group, known()))?;
        c.world.borrow_mut().show.volumes[which] = Some(within("volume", &loud, 0.0, 4.0)?);
        Ok(())
    });
    let hush = move |c: &Shared, m: Option<Me>, name: Option<&str>| -> Res<()> {
        let which = name.map(|name| named(c, name)).transpose()?;
        if let Some(s) = which.map(|i| &c.game.sounds[i]).filter(|s| !s.loops) {
            return Err(format!("\"{0}\" ends by itself: only a sound with \"loop\": true needs hush", s.name).into());
        }
        let ended: std::collections::BTreeSet<usize> = {
            let w = &mut *c.world.borrow_mut();
            let id = m.map(|m| w.things[m.0].id);
            c.steps.set(c.steps.get() + w.show.loops.len() as u64 / 8);
            let ends = |of: Option<u32>, s: usize| (id.is_none() || of == id) && which.is_none_or(|w| w == s);
            let ended = w.show.loops.keys().filter(|k| ends(k.0, k.1)).map(|k| k.1).collect();
            w.show.loops.retain(|k, _| !ends(k.0, k.1));
            ended
        };
        ended.into_iter().for_each(|s| c.log(What::Hush(s)));
        Ok(())
    };
    let c = s.clone();
    e.register_fn("hush", move |name: &str| hush(&c, None, Some(name)));
    let c = s.clone();
    e.register_fn("hush", move |m: Me| hush(&c, Some(m), None));
    let c = s.clone();
    e.register_fn("hush", move |m: Me, name: &str| hush(&c, Some(m), Some(name)));
    let c = s.clone();
    e.register_fn("burst", move |m: Me| {
        c.world.borrow_mut().burst(m.0);
        let kind = c.world.borrow().things[m.0].kind;
        c.log(What::Burst(kind));
    });
    let c = s.clone();
    e.register_fn("flash", move |m: Me| {
        let kind = {
            let mut w = c.world.borrow_mut();
            let now = w.tick;
            w.things[m.0].flash = Some(now);
            w.things[m.0].kind
        };
        c.log(What::Flash(kind));
    });
    let c = s.clone();
    e.register_fn("squash", move |m: Me, height: Dynamic| -> Res<()> {
        let height = within("squash", &height, 0.2, 3.0)?;
        let kind = {
            let mut w = c.world.borrow_mut();
            let now = w.tick;
            w.things[m.0].squash = Some((now, height));
            w.things[m.0].kind
        };
        c.log(What::Squash(kind));
        Ok(())
    });
    let act = |c: &Shared, m: Me, name: &str, how: Dynamic| -> Res<()> {
        let kind = c.world.borrow().things[m.0].kind;
        let k = &c.game.kinds[kind];
        let Some(figure) = &k.figure else {
            return Err(format!("{} cannot act: it has no \"model\" with movements", k.name).into());
        };
        let Some(which) = figure.moves.iter().position(|known| known.name == name) else {
            return Err(no_move(k, name).into());
        };
        let (much, layer) = (
            how.as_bool().map_or_else(|_| within("act", &how, -2.0, 2.0), |stay| Ok(f32::from(u8::from(stay))))?,
            figure.layer(which),
        );
        match layer {
            // Who leans says so on every tick.
            Some(_) if !c.world.borrow_mut().begin_layer(&c.game, m.0, which, much) => return Ok(()),
            Some(_) => {}
            None if how.is_bool() => c.world.borrow_mut().begin(&c.game, m.0, which, much > 0.0),
            None => {
                let says =
                    "how much of it is seen is for movements that go over the others, with \"only\", \"adds\" or \"turns\"";
                return Err(format!("act(me, \"{name}\", true) lets it stay as it ends: {says}").into());
            }
        }
        c.log(What::Act(kind, name.into()));
        Ok(())
    };
    let c = s.clone();
    e.register_fn("act", move |m: Me, name: &str| {
        let figure = c.game.kinds[c.world.borrow().things[m.0].kind].figure.as_ref();
        let over = figure.is_some_and(|f| f.moves.iter().any(|m| m.name == name && m.layer.is_some()));
        act(&c, m, name, over.into())
    });
    let c = s.clone();
    e.register_fn("act", move |m: Me, name: &str, how: Dynamic| act(&c, m, name, how));
    let carry = |c: &Shared, m: Me, name: &str, there: bool| -> Res<()> {
        let (kind, t) = (c.kind(name)?, &mut c.world.borrow_mut().things[m.0]);
        let k = &c.game.kinds[t.kind];
        let Some(which) = k.figure.as_ref().and_then(|f| f.carried.iter().position(|k| *k == kind)) else {
            return Err(format!("{} has no {name} to carry: name it in game.json under kinds.{}.carries", k.name, k.name).into());
        };
        t.motion.carry(which, there);
        Ok(())
    };
    let c = s.clone();
    e.register_fn("carry", move |m: Me, name: &str| carry(&c, m, name, true));
    let c = s.clone();
    e.register_fn("carry", move |m: Me, name: &str, there: bool| carry(&c, m, name, there));
    let c = s.clone();
    e.register_fn("gaze", move |m: Me, to: Dynamic| -> Res<()> {
        let mut w = c.world.borrow_mut();
        let kind = &c.game.kinds[w.things[m.0].kind];
        if kind.figure.as_ref().and_then(|f| f.eyes()).is_none() {
            return Err(format!("{} cannot gaze: it has no \"model\" with movements and a bone called head", kind.name).into());
        }
        let Value::Thing(to) = from_script(&to, &w)? else {
            return Err("gaze(me, other) needs a thing to look at, or () to look ahead again".into());
        };
        w.things[m.0].motion.gaze = to;
        Ok(())
    });
    let reach = |c: &Shared, m: Me, hand: &str, to: Option<(Option<u32>, [f32; 3])>| -> Res<()> {
        let t = &mut c.world.borrow_mut().things[m.0];
        let k = &c.game.kinds[t.kind];
        let side = HANDS.iter().position(|h| *h == hand).ok_or_else(|| unknown("hand", hand, HANDS))? / 2;
        if !k.figure.as_ref().is_some_and(|f| f.has_arm(side)) {
            return Err(format!("{} cannot reach: its model needs movements and bones for this arm and its hand", k.name).into());
        }
        t.motion.reach(side, to);
        Ok(())
    };
    let thing = |c: &Shared, to: &Dynamic| -> Res<Option<u32>> {
        match from_script(to, &c.world.borrow())? {
            Value::Thing(to) => Ok(to),
            _ => Err("reach(me, \"hand\", other) needs a thing, a place x, y, z, or () to let go".into()),
        }
    };
    let c = s.clone();
    e.register_fn("reach", move |m: Me, hand: &str, to: Dynamic| {
        let to = thing(&c, &to)?;
        reach(&c, m, hand, to.map(|id| (Some(id), [0.0; 3])))
    });
    let c = s.clone();
    e.register_fn("reach", move |m: Me, hand: &str, x: Dynamic, y: Dynamic, z: Dynamic| -> Res<()> {
        reach(&c, m, hand, Some((None, [coordinate(&x)?, coordinate(&y)?, coordinate(&z)?])))
    });
    let c = s.clone();
    e.register_fn("reach", move |m: Me, hand: &str, to: Dynamic, x: Dynamic, y: Dynamic, z: Dynamic| -> Res<()> {
        let place = [coordinate(&x)?, coordinate(&y)?, coordinate(&z)?];
        reach(&c, m, hand, thing(&c, &to)?.map(|id| (Some(id), place)))
    });
    let c = s.clone();
    e.register_fn("climb", move |m: Me, high: Dynamic| -> Res<bool> {
        let high = within("climb", &high, 0.0, 100.0)?;
        let kind = c.world.borrow().things[m.0].kind;
        let k = &c.game.kinds[kind];
        if k.body != Body::Character {
            return Err(format!("only a \"character\" can climb, and {} is not one", k.name).into());
        }
        // A few rays, and the whole shape three times.
        c.steps.set(c.steps.get() + 30);
        let goes = c.world.borrow_mut().climb(&c.game, &c.shapes, m.0, high);
        if goes {
            c.log(What::Act(kind, "climb".into()));
        }
        Ok(goes)
    });
    let face = |c: &Shared, m: Me, name: &str, much: Dynamic, seconds: Dynamic| -> Res<()> {
        let (much, seconds) = (within("face", &much, 0.0, 1.0)?, within("face", &seconds, 0.0, 60.0)?);
        let t = &mut c.world.borrow_mut().things[m.0];
        let k = &c.game.kinds[t.kind];
        let all = k.figure.as_ref().map_or(&[][..], |f| &f.faces.names);
        let (Some(figure), Some(which)) = (&k.figure, all.iter().position(|n| n == name)) else {
            return Err(match all {
                [] => format!("{} has no faces: its model needs movements and shape keys (morph targets)", k.name),
                _ => unknown("face", name, all.iter().map(String::as_str)),
            }
            .into());
        };
        t.motion.face(figure, which, much, seconds * TICKS_PER_SECOND as f32);
        Ok(())
    };
    let c = s.clone();
    e.register_fn("face", move |m: Me, name: &str| face(&c, m, name, 1.0.into(), 0.15.into()));
    let c = s.clone();
    e.register_fn("face", move |m: Me, name: &str, much: Dynamic| face(&c, m, name, much, 0.15.into()));
    let c = s.clone();
    e.register_fn("face", move |m: Me, name: &str, much: Dynamic, seconds: Dynamic| face(&c, m, name, much, seconds));
    let menu = |c: &Shared, name: &str, waits: bool| -> Res<()> {
        let (menus, mut w) = (&c.game.menus, c.world.borrow_mut());
        if c.asking.get() {
            return Err("a question can only look: menu()".into());
        }
        if name.is_empty() {
            w.menu = None;
            return Ok(());
        }
        let Some(which) = menus.iter().position(|m| m == name) else {
            return Err(unknown("menu", name, menus.iter().map(String::as_str)).into());
        };
        if waits && !c.game.hud.iter().any(|h| h.menu == Some(which) && h.button.is_some()) {
            return Err(format!("the game cannot wait for the menu {name}: it has no line with a \"button\"").into());
        }
        w.menu = Some((which, waits));
        Ok(())
    };
    let c = s.clone();
    e.register_fn("menu", move |name: &str| menu(&c, name, false));
    let c = s.clone();
    e.register_fn("menu", move |name: &str, waits: bool| menu(&c, name, waits));
    let c = s.clone();
    e.register_fn("menu", move || c.world.borrow().menu.and_then(|m| c.game.menus.get(m.0)).cloned().unwrap_or_default());
    let limp = |c: &Shared, m: Me, falls: bool, drive: Option<(usize, f32)>| -> Res<bool> {
        let was = c.world.borrow().things[m.0].limp;
        let now = c.world.borrow_mut().limp(&c.game, &c.shapes, m.0, falls, drive)?;
        // Eleven bodies and their joints are made or taken away.
        c.steps.set(c.steps.get() + if was == now { 0 } else { 110 });
        Ok(now)
    };
    let c = s.clone();
    e.register_fn("limp", move |m: Me| limp(&c, m, true, None));
    let c = s.clone();
    // Whether all of it falls, only an arm, or all of it with some strength left, which brings it toward a movement.
    let some = move |c: &Shared, m: Me, what: Dynamic, more: Option<Dynamic>| -> Res<bool> {
        let kind = &c.game.kinds[c.world.borrow().things[m.0].kind];
        let more = more.as_ref();
        if let (Ok(falls), None) = (what.as_bool(), more) {
            return limp(c, m, falls, None);
        }
        if let (Ok(part), Some(falls)) = (what.as_immutable_string_ref(), more.map_or(Some(true), |m| m.as_bool().ok())) {
            let known = (0..SLACK.len()).filter(|n| kind.figure.as_ref().is_some_and(|f| f.can_hang(*n)));
            let Some(part) = known.clone().find(|n| SLACK[*n] == part.as_str()) else {
                return Err(unknown(&format!("limb of {}", kind.name), &part, known.map(|n| SLACK[n])).into());
            };
            c.world.borrow_mut().things[m.0].motion.hangs(part, falls);
            if falls {
                c.log(What::Act(c.world.borrow().things[m.0].kind, format!("limp {}", SLACK[part])));
            }
            return Ok(falls);
        }
        let strength = within("limp", &what, 0.0, 1.0)?;
        let name = more.map(|m| m.clone().into_immutable_string()).transpose();
        let name =
            name.map_err(|_| "write limp(me, 0.5, \"cower\") with the name of a movement, or limp(me, \"left arm\", false)")?;
        let moves = kind.figure.iter().flat_map(|f| &f.moves);
        let which = name.map_or(Some(0), |name| moves.clone().position(|m| m.name == name.as_str()));
        let which = which.ok_or_else(|| no_move(kind, more.map(|m| m.to_string()).unwrap_or_default().as_str()))?;
        limp(c, m, true, Some((which, strength)))
    };
    let c2 = c.clone();
    e.register_fn("limp", move |m: Me, what: Dynamic| some(&c, m, what, None));
    e.register_fn("limp", move |m: Me, what: Dynamic, more: Dynamic| some(&c2, m, what, Some(more)));
    let c = s.clone();
    e.register_fn("shake", move |far: Dynamic| -> Res<()> {
        let far = within("shake", &far, 0.0, 5.0)?;
        {
            let mut w = c.world.borrow_mut();
            w.show.shake = Some((w.tick, far));
        }
        c.log(What::Shake);
        Ok(())
    });
    let rumble = |c: &Shared, much: &Dynamic, seconds: &Dynamic, player: usize| -> Res<()> {
        let (much, seconds) = (within("rumble", much, 0.0, 1.0)?, within("rumble", seconds, 0.01, 5.0)?);
        c.log(What::Rumble([much, seconds], player));
        Ok(())
    };
    let c = s.clone();
    e.register_fn("rumble", move |much: Dynamic, seconds: Dynamic| rumble(&c, &much, &seconds, 0));
    let c = s.clone();
    e.register_fn("rumble", move |much: Dynamic, seconds: Dynamic, player: i64| rumble(&c, &much, &seconds, second(player)?));
    let shot = move |c: &Shared, to: Option<[Dynamic; 6]>, seconds: f32, player: usize| -> Res<()> {
        let at = |v: &[Dynamic]| -> Res<[f32; 3]> { Ok([coordinate(&v[0])?, coordinate(&v[1])?, coordinate(&v[2])?]) };
        let to = to.map(|v| Ok::<_, Box<EvalAltResult>>([at(&v[..3])?, at(&v[3..])?])).transpose()?;
        if to.is_some_and(|[a, b]| (0..3).all(|i| (a[i] - b[i]).abs() < 0.1)) {
            return Err("a shot needs two places: where the camera is, and what it looks at".into());
        }
        let mut w = c.world.borrow_mut();
        let now = w.show.shot(player, w.tick);
        // It is on its way already, or there: a rule may say so on every tick.
        if to == now.and_then(|s| s.to) {
            return Ok(());
        }
        let from = match now {
            None => None,
            // Of two shots at once, the last one counts, but it can begin where the first one cuts to.
            Some(s) if s.start == w.tick => {
                if s.ticks == 0 {
                    s.to
                } else {
                    s.from
                }
            }
            Some(s) if s.part(w.tick) >= 1.0 => s.to,
            Some(_) => {
                let (eye, target) = crate::picture::camera(&c.game, &w, player, None);
                Some([eye.into(), target.into()])
            }
        };
        let ticks = (seconds * TICKS_PER_SECOND as f32).round() as u32;
        w.show.shot[player] = Some(Shot { from, to, start: w.tick, ticks, fixed: None });
        drop(w);
        c.log(What::Shot);
        Ok(())
    };
    let c = s.clone();
    e.register_fn("shot", move || shot(&c, None, 1.0, 0));
    let c = s.clone();
    e.register_fn("shot", move |player: i64| -> Res<()> { shot(&c, None, 1.0, second(player)?) });
    type D = Dynamic;
    let c = s.clone();
    e.register_fn("shot", move |x: D, y: D, z: D, tx: D, ty: D, tz: D, seconds: D| -> Res<()> {
        shot(&c, Some([x, y, z, tx, ty, tz]), within("shot", &seconds, 0.0, 600.0)?, 0)
    });
    let c = s.clone();
    e.register_fn("shot", move |x: D, y: D, z: D, tx: D, ty: D, tz: D, seconds: D, player: i64| -> Res<()> {
        shot(&c, Some([x, y, z, tx, ty, tz]), within("shot", &seconds, 0.0, 600.0)?, second(player)?)
    });
    let c = s.clone();
    e.register_fn("glide", move |m: Me, x: Dynamic, y: Dynamic, z: Dynamic, seconds: Dynamic| -> Res<bool> {
        let to = [coordinate(&x)?, coordinate(&y)?, coordinate(&z)?];
        let ticks = within("glide", &seconds, 0.02, 600.0)? * TICKS_PER_SECOND as f32;
        let mut w = c.world.borrow_mut();
        let kind = &c.game.kinds[w.things[m.0].kind];
        if !matches!(kind.body, Body::None | Body::Trigger | Body::Moving) {
            return Err(
                format!("only things with the body \"moving\", \"trigger\" or \"none\" can glide, not {}", kind.name).into()
            );
        }
        Ok(w.glide(m.0, to, ticks.round() as u32))
    });
    let c = s.clone();
    e.register_fn("seek", move |m: Me, to: Me, speed: Dynamic| -> Res<()> {
        let speed = within("seek", &speed, 0.0, 1000.0)?;
        let mut w = c.world.borrow_mut();
        let kind = &c.game.kinds[w.things[m.0].kind];
        if kind.body == Body::Fixed {
            return Err(format!("{} cannot move: its body is \"fixed\"", kind.name).into());
        }
        let to = w.things[to.0].at;
        w.head(&c.game, m.0, to, speed);
        Ok(())
    });
    let route = |c: &Shared, m: Me, to: [f32; 3], thing: bool, speed: Dynamic| -> Res<bool> {
        let speed = within("route", &speed, 0.0, 1000.0)?;
        let mut w = c.world.borrow_mut();
        let kind = &c.game.kinds[w.things[m.0].kind];
        if !matches!(kind.body, Body::Character | Body::Moving) {
            return Err(format!("route needs the body \"character\" or \"moving\", and {} has another", kind.name).into());
        }
        let (found, looked) = w.route(&c.game, &c.shapes, m.0, to, thing, speed);
        c.steps.set(c.steps.get() + looked as u64 * 5);
        Ok(found)
    };
    let c = s.clone();
    e.register_fn("route", move |m: Me, to: Me, speed: Dynamic| {
        let to = c.world.borrow().things[to.0].at;
        route(&c, m, to, true, speed)
    });
    let c = s.clone();
    e.register_fn("route", move |m: Me, x: Dynamic, y: Dynamic, z: Dynamic, speed: Dynamic| -> Res<bool> {
        route(&c, m, [coordinate(&x)?, coordinate(&y)?, coordinate(&z)?], false, speed)
    });
    let sees =
        |c: &Shared, m: Me, to: Me, degrees: f32| c.look(1, || c.world.borrow().sees(&c.game, &c.shapes, m.0, to.0, degrees));
    let c = s.clone();
    e.register_fn("sees", move |m: Me, to: Me| sees(&c, m, to, 360.0));
    let c = s.clone();
    e.register_fn("sees", move |m: Me, to: Me, degrees: Dynamic| -> Res<bool> {
        Ok(sees(&c, m, to, within("sees", &degrees, 1.0, 360.0)?))
    });
    let ticks = |what: &str, v: &Dynamic| -> Res<u32> {
        Ok((within(what, v, 0.01, 36000.0)? * TICKS_PER_SECOND as f32).round().max(1.0) as u32)
    };
    let c = s.clone();
    e.register_fn("every", move |seconds: Dynamic| -> Res<bool> {
        Ok(c.world.borrow().tick.is_multiple_of(ticks("every", &seconds)?))
    });
    let c = s.clone();
    e.register_fn("after", move |m: Me, seconds: Dynamic, rule: &str| -> Res<()> {
        let ticks = ticks("after", &seconds)?;
        let mut w = c.world.borrow_mut();
        if w.later.len() >= MOST_LATER {
            return Err(format!("{MOST_LATER} rules already wait for their time: call after() once, not on every tick").into());
        }
        w.put_off(ticks, m.0, rule.chars().take(100).collect());
        Ok(())
    });
    // Of a thing, or of the whole game: then it is left out.
    let timeline = |c: &Shared, what: &str, m: Option<Me>, name: &Dynamic, speed: &Dynamic| -> Res<Dynamic> {
        let name = name.as_immutable_string_ref().map_err(|t| format!("{what} needs the name of a timeline, not {t}"))?;
        let (who, speed) = (m.map(|m| m.0), within(what, speed, -100.0, 100.0)?);
        let kind = who.map(|i| c.world.borrow().things[i].kind);
        let Some(which) = c.game.timelines.iter().position(|t| t.kind == kind && t.name == name.as_str()) else {
            let known = c.game.timelines.iter().filter(|t| t.kind == kind).map(|t| t.name.as_str());
            let of = kind.map_or("the game", |k| &c.game.kinds[k].name);
            return Err(unknown(&format!("timeline of {of}"), &name, known).into());
        };
        match what {
            // Questions of a play ask this too, while they read the world.
            "playing" => return Ok(c.world.borrow().playing(which, who).into()),
            "skip" => c.world.borrow_mut().skip_timeline(which, who),
            _ => c.world.borrow_mut().begin_timeline(&c.game, which, who, speed.into())?,
        }
        Ok(Dynamic::UNIT)
    };
    for what in ["timeline", "playing", "skip"] {
        let c = s.clone();
        e.register_fn(what, move |name: Dynamic| timeline(&c, what, None, &name, &1_i64.into()));
        let c = s.clone();
        e.register_fn(what, move |a: Dynamic, b: Dynamic| match a.clone().try_cast::<Me>() {
            None if what == "timeline" => timeline(&c, what, None, &a, &b),
            None => Err(format!("write {what}(me, \"open\") or {what}(\"intro\")").into()),
            me => timeline(&c, what, me, &b, &1_i64.into()),
        });
    }
    let c = s.clone();
    e.register_fn("timeline", move |m: Me, name: Dynamic, speed: Dynamic| timeline(&c, "timeline", Some(m), &name, &speed));
    // All fields and slots are gone through, whether that helps or not.
    let carry = |c: &Shared| {
        let w = c.world.borrow();
        let fields: usize = w.game.iter().map(|v| 1 + v.many() + letters(v) / 8).sum();
        let slots: usize = w.slots.values().map(|t| t.len() / 8).sum();
        c.steps.set(c.steps.get() + (fields + slots) as u64);
    };
    let c = s.clone();
    e.register_fn("save", move |name: &str| -> Res<bool> {
        carry(&c);
        let w = &mut *c.world.borrow_mut();
        Ok(saved::save(&c.game, &w.game, &mut w.slots, name)?)
    });
    // The fields as they are with what is in a slot. What does not fit the game any more stays as it is.
    let slot = move |c: &Shared, name: &str| {
        carry(c);
        let w = c.world.borrow();
        let text = w.slots.get(name)?;
        let mut values = w.game.clone();
        saved::put(&c.game, text, &mut values, &mut BTreeMap::new());
        Some(values)
    };
    let c = s.clone();
    e.register_fn("load", move |name: &str| {
        let Some(values) = slot(&c, name) else { return false };
        c.world.borrow_mut().game = values;
        true
    });
    let c = s.clone();
    e.register_fn("forget", move |name: &str| c.world.borrow_mut().slots.remove(name).is_some());
    let c = s.clone();
    e.register_fn("slot", move |name: &str| {
        let Some(values) = slot(&c, name) else { return Dynamic::UNIT };
        let field = |i: &usize| (c.game.fields[*i].0.as_str().into(), to_script(&values[*i], &c.world.borrow()));
        c.game.saved.iter().map(field).collect::<rhai::Map>().into()
    });
    // With `most`, one more of the same. Without, the same one again, which never makes it shorter.
    let wait = move |c: &Shared, m: Me, which: (bool, &str), seconds: Dynamic, most: Option<i64>| -> Res<()> {
        let w = &mut *c.world.borrow_mut();
        let key = (w.things[m.0].id, which.0, cut(which.1));
        if number(&seconds)? == 0.0 {
            w.waits.remove(&key);
            return Ok(());
        }
        let end = w.tick + ticks("effect", &seconds)?;
        if w.waits.len() >= MOST_LATER && !w.waits.contains_key(&key) {
            return Err(format!("there are already {MOST_LATER} effects and waits: give them fewer names").into());
        }
        let ends = w.waits.entry(key).or_default();
        let most = most.unwrap_or(1);
        if !(1..=MOST_STACKS).contains(&most) {
            return Err(format!("effect takes a number of stacks from 1 to {MOST_STACKS}, not {most}").into());
        }
        ends.push(end);
        ends.sort();
        ends.drain(..ends.len().saturating_sub(most as usize));
        Ok(())
    };
    let c = s.clone();
    e.register_fn("effect", move |m: Me, name: &str, seconds: Dynamic| wait(&c, m, (false, name), seconds, None));
    let c = s.clone();
    e.register_fn("effect", move |m: Me, name: &str, seconds: Dynamic, most: i64| {
        wait(&c, m, (false, name), seconds, Some(most))
    });
    let ends = |c: &Shared, m: Me, ready: bool, name: &str| -> (usize, f64) {
        let w = c.world.borrow();
        let all = w.waits.get(&(w.things[m.0].id, ready, cut(name)));
        let last = all.and_then(|all| all.last()).map_or(0, |end| end - w.tick);
        (all.map_or(0, Vec::len), f64::from(last) / f64::from(TICKS_PER_SECOND))
    };
    let c = s.clone();
    e.register_fn("ready", move |m: Me, name: &str, seconds: Dynamic| -> Res<bool> {
        let free = ends(&c, m, true, name).0 == 0;
        if free {
            wait(&c, m, (true, name), seconds, None)?;
        }
        Ok(free)
    });
    let c = s.clone();
    e.register_fn("cooldown", move |m: Me, name: &str| ends(&c, m, true, name).1);
    let c = s.clone();
    e.register_fn("left", move |m: Me, name: &str| ends(&c, m, false, name).1);
    let c = s.clone();
    e.register_fn("stacks", move |m: Me, name: &str| ends(&c, m, false, name).0 as i64);
    let tell = |c: &Shared, to: Me, rule: &str, with: Option<Value>| -> Res<()> {
        let mut w = c.world.borrow_mut();
        if w.told.len() >= MOST_LATER {
            return Err(format!("things were already told {MOST_LATER} times in this tick").into());
        }
        if with.as_ref().is_some_and(|v| letters(v) > LONGEST_FIELD) {
            return Err(format!("a text to tell holds up to {LONGEST_FIELD} letters").into());
        }
        let id = w.things[to.0].id;
        w.told.push((id, rule.chars().take(100).collect(), with));
        Ok(())
    };
    let c = s.clone();
    e.register_fn("tell", move |to: Me, rule: &str| tell(&c, to, rule, None));
    let c = s.clone();
    e.register_fn("tell", move |to: Me, rule: &str, with: Dynamic| -> Res<()> {
        let with = from_script(&with, &c.world.borrow())?;
        tell(&c, to, rule, Some(with))
    });
    // Kinds that somebody has senses for.
    let senses: Vec<usize> =
        (0..s.game.kinds.len()).filter(|of| (0..s.game.kinds.len()).any(|k| World::minds(&s.game, k, *of))).collect();
    // Most kinds have no ears.
    let hears: Vec<bool> = s.game.kind_names().map(|k| s.game.rules.contains(&format!("{k}_hear"))).collect();
    let c = s.clone();
    e.register_fn("noise", move |m: Me, radius: Dynamic| -> Res<()> {
        let radius = within("noise", &radius, 0.0, 1e6)?;
        let all = c.look(4, || c.world.borrow().around(&c.game, m.0, radius, |t| hears[t.kind]));
        let from = c.world.borrow().things[m.0].id;
        all.into_iter().try_for_each(|i| tell(&c, Me(i), "hear", Some(Value::Thing(Some(from)))))?;
        let kind = c.world.borrow().things[m.0].kind;
        if senses.contains(&kind) {
            let all = c.look(4, || c.world.borrow().around(&c.game, m.0, radius, |t| World::minds(&c.game, t.kind, kind)));
            // Each of them can tell many others.
            all.into_iter().for_each(|i| c.look(4, || c.world.borrow_mut().notice(&c.game, i, m.0, "noise")));
        }
        Ok(())
    });
    let notice = |c: &Shared, m: Me, other: Me, by: &str| -> Res<()> {
        let kind = &c.game.kinds[c.world.borrow().things[m.0].kind];
        if kind.mind.is_none() {
            return Err(format!("notice needs \"senses\" in game.json for {}", kind.name).into());
        }
        c.look(4, || c.world.borrow_mut().notice(&c.game, m.0, other.0, &by.chars().take(20).collect::<String>()));
        Ok(())
    };
    let c = s.clone();
    e.register_fn("notice", move |m: Me, other: Me| notice(&c, m, other, "rule"));
    let c = s.clone();
    e.register_fn("notice", move |m: Me, other: Me, by: &str| notice(&c, m, other, by));
    let c = s.clone();
    e.register_fn("done", move |m: Me| c.world.borrow_mut().done(m.0));
    e.register_fn("toward", |from: Dynamic, to: Dynamic, step: Dynamic| -> Res<f64> {
        let (from, to, step) = (number(&from)?, number(&to)?, number(&step)?.abs());
        Ok(from + (to - from).clamp(-step, step))
    });
    let c = s.clone();
    e.register_fn("remove", move |m: Me| {
        let kind = c.world.borrow_mut().remove(m.0);
        if let Some(kind) = kind {
            c.log(What::Removed(kind));
        }
    });
    let c = s.clone();
    e.register_fn("create", move |kind: &str, x: Dynamic, y: Dynamic, z: Dynamic| -> Res<Me> {
        let kind = c.kind(kind)?;
        let at = [coordinate(&x)?, coordinate(&y)?, coordinate(&z)?];
        let fields = c.game.kinds[kind].fields.iter().map(|f| f.1.clone()).collect();
        let me = c.world.borrow_mut().add(&c.game, &c.shapes, kind, at, 0.0, fields)?;
        c.log(What::Created(kind));
        Ok(Me(me))
    });
    let c = s.clone();
    e.register_fn("count", move |kind: &str| -> Res<i64> { Ok(c.world.borrow().count(c.search(kind)?) as i64) });
    let c = s.clone();
    e.register_fn("all", move |kind: &str| -> Res<rhai::Array> {
        let all: Vec<usize> = c.world.borrow().alive(c.search(kind)?).collect();
        c.steps.set(c.steps.get() + all.len() as u64 / 8);
        let many = all.len();
        Shared::list(all, &format!("there are {many} things of the kind {kind}"))
    });
    let c = s.clone();
    e.register_fn("nearest", move |m: Me, kind: &str| -> Res<Dynamic> {
        let (kind, w) = (c.search(kind)?, c.world.borrow());
        let best = w.nearest(m.0, kind);
        Ok(best.map_or(Dynamic::UNIT, |i| Dynamic::from(Me(i))))
    });
    let c = s.clone();
    e.register_fn("distance", move |a: Me, b: Me| f64::from(c.world.borrow().distance(a.0, b.0)));
    let c = s.clone();
    e.register_fn("level", move |name: &str| -> Res<()> {
        let known = c.game.levels.iter().map(|l| l.0.as_str());
        let i = known.clone().position(|k| k == name).ok_or_else(|| unknown("level", name, known))?;
        c.world.borrow_mut().next_level = Some(i);
        Ok(())
    });
    let c = s.clone();
    e.register_fn("win", move || {
        c.world.borrow_mut().over.get_or_insert(Over::Won);
    });
    let c = s.clone();
    e.register_fn("win", move |why: &str| {
        let mut w = c.world.borrow_mut();
        if w.over.is_none() {
            (w.over, w.show.said) = (Some(Over::Won), why.into());
        }
    });
    let c = s.clone();
    e.register_fn("lose", move |why: &str| {
        c.world.borrow_mut().over.get_or_insert(Over::Lost(why.into()));
    });
    let c = s.clone();
    e.register_fn("tick", move || i64::from(c.world.borrow().tick));
    let c = s.clone();
    e.register_fn("random", move || f64::from(c.world.borrow_mut().rng.unit()));
    e
}

/// Why a question about a thing has no answer.
pub const GONE: &str = "no such thing is there (count(\"...\") > 0 can ask that first)";

/// The rules of one game, ready to run.
pub struct Rules {
    engine: Engine,
    ast: AST,
    shared: Rc<Shared>,
    /// For each kind, the names of the rules it has, in the order of `EVENTS`.
    hooks: Vec<[Option<String>; EVENTS.len()]>,
    /// For each kind, which field says what it does now, and the names of its rules for that.
    states: Vec<(usize, Vec<String>)>,
}

impl Rules {
    /// Reads the rules, or returns every mistake found without running them.
    pub fn load(shared: &Rc<Shared>) -> Result<Self, Vec<String>> {
        let engine = engine(shared);
        let ast = engine.compile(&shared.game.rules).map_err(|e| {
            let hint = match e.err_type() {
                rhai::ParseErrorType::VariableUndefined(name) if name == "other" => " (only a touch rule has it: fn coin_touch(g, me, other))",
                rhai::ParseErrorType::VariableUndefined(name) if name == "PI" => " (write PI())",
                rhai::ParseErrorType::VariableUndefined(_) => " (a rule sees only its parameters and its own `let`s; keep shared values in game.json under game, and read them as g.name)",
                rhai::ParseErrorType::Reserved(_) => " (the language keeps this word for itself)",
                other if other.to_string().contains("'**") => " (write pow(x, 2))",
                _ => "",
            };
            vec![line(e.position(), format!("{}{hint}", e.err_type()))]
        })?;
        let (mistakes, states) = Reading::new(&shared.game, functions(&ast), &ast).rules(&ast);
        if !mistakes.is_empty() {
            return Err(mistakes);
        }
        let names = functions(&ast);
        let hook = |kind: &str, event: usize| {
            let name = format!("{kind}_{}", EVENTS[event]);
            let fits = names.get(&name).is_some_and(|n| event < 3 || n.contains(&form(event).0));
            fits.then_some(name)
        };
        let hooks = shared.game.kind_names().map(|k| std::array::from_fn(|e| hook(k, e))).collect();
        Ok(Self { engine, ast, shared: shared.clone(), hooks, states })
    }

    pub fn has(&self, kind: usize, event: usize) -> bool {
        self.hooks[kind][event].is_some() || event == 1 && !self.states[kind].1.is_empty()
    }

    /// Runs the rule that the thing's field `state` names. One inside others comes after those.
    pub fn state(&self, me: usize) -> Result<(), String> {
        let all: Option<Vec<String>> = {
            let w = self.shared.world.borrow();
            let (kind, t) = (&self.shared.game.kinds[w.things[me].kind], &w.things[me]);
            let names = |now| kind.mind.iter().flat_map(|m| m.names(now)).map(|n| format!("{}_{n}", kind.name)).collect();
            t.mind.as_ref().map(names)
        };
        if let Some(all) = all {
            let known = &self.states[self.shared.world.borrow().things[me].kind].1;
            for name in all.iter().filter(|n| known.contains(n)) {
                if self.shared.world.borrow().things[me].alive {
                    self.run(name, me, None)?;
                }
            }
            return Ok(());
        }
        let (name, known) = {
            let w = self.shared.world.borrow();
            let (kind, t) = (&self.shared.game.kinds[w.things[me].kind], &w.things[me]);
            let (field, known) = &self.states[t.kind];
            match t.fields.get(*field) {
                Some(Value::Text(state)) if !known.is_empty() && !state.is_empty() => (format!("{}_{state}", kind.name), known),
                _ => return Ok(()),
            }
        };
        if !known.contains(&name) {
            return Err(format!(
                "game.rhai: its state needs the rule fn {name}(g, me), or \"\" for none; there is {}",
                known.join(", ")
            ));
        }
        self.run(&name, me, None)
    }

    /// Runs one rule, if the thing's kind has it.
    pub fn call(&self, event: usize, me: usize, other: Option<usize>) -> Result<(), String> {
        let kind = self.shared.world.borrow().things[me].kind;
        self.hooks[kind][event].as_ref().map_or(Ok(()), |name| self.run(name, me, other.map(|o| Dynamic::from(Me(o)))))
    }

    /// Runs the rule for the beginning of a touch, if the thing's kind has it.
    pub fn hit(&self, me: usize, other: usize, speed: f32) -> Result<(), String> {
        let kind = self.shared.world.borrow().things[me].kind;
        let with = [Dynamic::from(Me(other)), f64::from(speed).into()];
        self.hooks[kind][HIT].as_ref().map_or(Ok(()), |name| self.run(name, me, with))
    }

    /// Runs what `after` put off.
    pub fn later(&self, me: usize, rule: &str) -> Result<(), String> {
        let name = format!("{}_{rule}", self.shared.game.kinds[self.shared.world.borrow().things[me].kind].name);
        if !self.ast.iter_fn_def().any(|f| f.name == name.as_str() && f.params.len() == 2) {
            return Err(format!("game.rhai: after(me, ..., \"{rule}\") needs the rule fn {name}(g, me)"));
        }
        self.run(&name, me, None)
    }

    /// Runs what somebody told a thing, if its kind has such a rule.
    pub fn told(&self, me: usize, rule: &str, with: Option<&Value>) -> Result<(), String> {
        let with = with.map(|v| {
            let w = self.shared.world.borrow();
            // One that was removed in this tick can still be asked where it was.
            let there = |id: &u32| w.things.binary_search_by_key(id, |t| t.id).ok().map(|i| Dynamic::from(Me(i)));
            if let Value::Thing(Some(id)) = v { there(id).unwrap_or(Dynamic::UNIT) } else { to_script(v, &w) }
        });
        let name = format!("{}_{rule}", self.shared.game.kinds[self.shared.world.borrow().things[me].kind].name);
        let counts: Vec<usize> = self.ast.iter_fn_def().filter(|f| f.name == name.as_str()).map(|f| f.params.len()).collect();
        // Who made that noise is gone for good.
        if counts.is_empty() || EVENTS[..5].contains(&rule) && with.as_ref().is_some_and(Dynamic::is_unit) {
            return Ok(());
        }
        if !counts.contains(&(2 + usize::from(with.is_some()))) {
            let form = if with.is_some() { "(g, me, value)" } else { "(g, me)" };
            return Err(format!("game.rhai: what it was told needs the rule fn {name}{form}"));
        }
        self.run(&name, me, with)
    }

    fn run(&self, name: &str, me: usize, with: impl IntoIterator<Item = Dynamic>) -> Result<(), String> {
        let with: Vec<Dynamic> = with.into_iter().collect();
        let options = CallFnOptions::new().eval_ast(false);
        let scope = &mut Scope::new();
        let before = self.shared.steps.get();
        let args: Vec<Dynamic> = [Dynamic::from(G), Dynamic::from(Me(me))].into_iter().chain(with.iter().cloned()).collect();
        let result = self.engine.call_fn_with_options::<Dynamic>(options, scope, &self.ast, name, args);
        self.shared.steps.set(self.shared.steps.get() + self.shared.call.replace(0));
        if let Some(costs) = &mut *self.shared.costs.borrow_mut() {
            let (c, tick) = (costs.entry(name.to_string()).or_default(), self.shared.world.borrow().tick);
            // Looking for things counts too, not only what the script itself does.
            let steps = self.shared.steps.get() - before;
            c.now = (tick, steps + if c.now.0 == tick { c.now.1 } else { 0 });
            (c.runs, c.steps, c.worst) = (c.runs + 1, c.steps + steps, c.worst.max(c.now.1));
        }
        self.look(|| {
            let w = self.shared.world.borrow();
            let show = |v: &Dynamic| {
                let Some(Me(i)) = v.clone().try_cast::<Me>() else { return shown(v) };
                let t = &w.things[i];
                format!("{} at {}", self.shared.game.kinds[t.kind].name, crate::describe::point(t.at))
            };
            // Not where it is, or one that moves would seem to be another one on each tick.
            with.first().map_or_else(|| name.to_string(), |v| format!("{name} with {}", show(v)))
        });
        result.map(drop).map_err(|e| {
            let (at, text) = explain(*e);
            line(at, format!("{text} (in {name}, tick {})", self.shared.world.borrow().tick))
        })
    }

    /// Begins to look at a value. Gives what it is now.
    pub fn watch(&self, question: AST) -> Result<String, String> {
        let now = self.value(&question)?;
        *self.shared.watch.borrow_mut() = Some(Watch { question, now: now.clone(), log: Vec::new() });
        Ok(now)
    }

    /// Fractions are not rounded here: a small change is a change too.
    fn value(&self, question: &AST) -> Result<String, String> {
        match self.answer(question) {
            // Adding 0 makes -0 the same as 0.
            Ok(v) if v.is_float() => Ok(format!("{:?}", v.as_float().unwrap_or(0.0) + 0.0)),
            Ok(v) => Ok(shown(&v)),
            Err(e) if e == GONE => Ok("nothing".into()),
            Err(e) => Err(e),
        }
    }

    /// Looks at the watched value, if there is one, after something that `who` names.
    pub fn look(&self, who: impl Fn() -> String) {
        #[cfg(not(target_family = "wasm"))]
        if self.shared.trace.borrow().is_some() {
            crate::stop::after(&self.shared, &self.engine, &who);
        }
        if let Some(watch) = &mut *self.shared.watch.borrow_mut() {
            let now = self.value(&watch.question).unwrap_or_else(|e| e);
            if now != watch.now && watch.log.len() < MOST_EVENTS {
                let tick = self.shared.world.borrow().tick;
                watch.log.push((tick, who(), std::mem::replace(&mut watch.now, now.clone()), now));
            }
        }
    }

    /// Reads an `until` or `expect` expression, which can look at the world but not change it.
    pub fn question(&self, text: &str) -> Result<AST, String> {
        self.question_about(text, &[])
    }

    /// The same, where more names mean something, like those of a rule.
    pub fn question_about(&self, text: &str, more: &[String]) -> Result<AST, String> {
        let mut names = names(&self.shared);
        for name in more {
            names.push_dynamic(name.as_str(), Dynamic::UNIT);
        }
        let ast = self.engine.compile_expression_with_scope(&names, text).map_err(|e| match e.err_type() {
            rhai::ParseErrorType::VariableUndefined(name) => {
                let known: Vec<String> = names.iter().map(|v| v.0.to_string()).collect();
                format!("`{text}`: {}", unknown("name", name, known.iter().map(String::as_str)))
            }
            e => format!("`{text}`: {e}"),
        })?;
        let mut reading = Reading::new(&self.shared.game, HashMap::new(), &ast);
        let roles =
            self.shared.game.kind_names().map(|k| (k.to_string(), Role::Kind(self.shared.game.kind(k).unwrap_or(0)))).collect();
        ast.statements().iter().for_each(|s| reading.walk(s, &roles));
        for name in reading.used.iter().filter(|u| changes(u)) {
            reading.out.push(format!("{name}() is for rules, a question can only look"));
        }
        match reading.out.into_iter().next() {
            Some(e) => Err(format!(
                "`{text}`: {}",
                e.split_once(": ").filter(|p| p.0.starts_with("game.rhai")).map_or(e.as_str(), |p| p.1)
            )),
            None => Ok(ast),
        }
    }

    /// The value of a question now. The error is `GONE` when it asks about a thing that is not there.
    pub fn answer(&self, question: &AST) -> Result<Dynamic, String> {
        ask(&self.shared, &self.engine, &mut names(&self.shared), question)
    }

    /// For somebody who changes the rules so that they say where they are.
    #[cfg(not(target_family = "wasm"))]
    pub fn open(&mut self) -> (&mut Engine, &mut AST) {
        (&mut self.engine, &mut self.ast)
    }

    /// Whether a question is true now.
    pub fn is_true(&self, question: &AST) -> Result<bool, String> {
        let answer = self.answer(question)?;
        answer.as_bool().map_err(|_| {
            let hint = if answer.is_string() {
                ", so compare it: lost == \"fell\", or lost != \"\" for any reason"
            } else {
                ", so compare it"
            };
            format!("this is {}, not true or false{hint}", shown(&answer))
        })
    }

    /// The parts of a question that have a value of their own.
    pub fn pieces(&self, text: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for part in text.split(['=', '<', '>', '!', '&', '|']).map(str::trim).filter(|p| p.contains(char::is_alphabetic)) {
            if !part.starts_with('"') && !out.iter().any(|p| p == part) && self.question(part).is_ok() {
                out.push(part.to_string());
            }
        }
        out
    }

    /// What the parts of a question are now, to show why it is not true: `score is 1, lost is "fell"`.
    pub fn parts(&self, text: &str) -> String {
        let value = |part: String| match self.answer(&self.question(&part).ok()?) {
            Ok(v) => Some(format!("{part} is {}", shown(&v))),
            Err(e) if e == GONE => Some(format!("{part} is nothing, {e}")),
            Err(_) => None,
        };
        self.pieces(text).into_iter().filter_map(value).collect::<Vec<_>>().join(", ")
    }
}

/// What a question can name: `level`, game fields, `won`, `lost`, and each kind that has a thing alive (the first one).
pub(crate) fn names(s: &Shared) -> Scope<'static> {
    let (game, w) = (&s.game, s.world.borrow());
    let mut scope = Scope::new();
    // First, so that a game field with this name wins.
    scope.push("level", game.levels[w.level].0.clone());
    for (i, kind) in game.kind_names().enumerate() {
        scope.push_dynamic(kind, w.alive(i).next().map_or(Dynamic::UNIT, |i| Dynamic::from(Me(i))));
    }
    for ((name, _), v) in game.fields.iter().zip(&w.game) {
        scope.push_dynamic(name.as_str(), to_script(v, &w));
    }
    scope.push("won", w.over == Some(Over::Won));
    scope.push("lost", if let Some(Over::Lost(why)) = &w.over { why.clone() } else { String::new() });
    scope
}

/// Asks without changing anything, not even how much script the tick has used.
pub(crate) fn ask(s: &Shared, engine: &Engine, names: &mut Scope, question: &AST) -> Result<Dynamic, String> {
    let used = (s.steps.replace(0), s.call.get());
    s.asking.set(true);
    let answer = engine.eval_ast_with_scope::<Dynamic>(names, question);
    s.asking.set(false);
    s.steps.set(used.0);
    s.call.set(used.1);
    answer
        .map_err(|e| explain(*e).1)
        .map_err(|e| if ["'()'", "(()", ", ()"].iter().any(|gone| e.contains(gone)) { GONE.into() } else { e })
}

/// Whether a function does more than look.
pub(crate) fn changes(name: &str) -> bool {
    CALLS.iter().any(|c| c.0 == name)
        && ![
            "count", "all", "nearest", "distance", "ray", "toward", "height", "depth", "sees", "probe", "around", "menu",
            "tables", "left", "stacks", "cooldown", "slot", "sweep", "engine", "joint", "overlaps", "blow", "playing",
        ]
        .contains(&name)
}

pub(crate) fn shown(v: &Dynamic) -> String {
    match (v.as_immutable_string_ref(), v.as_float()) {
        (Ok(text), _) => format!("\"{}\"", *text),
        (_, Ok(n)) => Value::Float(n).to_string(),
        _ if v.is::<Me>() => "a thing".into(),
        _ if v.is_unit() => "nothing".into(),
        _ => v.to_string(),
    }
}

fn line(at: Position, text: impl std::fmt::Display) -> String {
    at.line().map_or_else(|| format!("game.rhai: {text}"), |n| format!("game.rhai:{n}: {text}"))
}

/// Finds the innermost error, where the mistake is, and drops the language's own wrapping around it.
fn explain(mut e: EvalAltResult) -> (Position, String) {
    let mut called_at = Position::NONE;
    while let EvalAltResult::ErrorInFunctionCall(_, _, inner, at) = e {
        e = *inner;
        called_at = if at.is_none() { called_at } else { at };
    }
    let at = Some(e.take_position()).filter(|p| !p.is_none()).unwrap_or(called_at);
    let text = match e {
        EvalAltResult::ErrorStackOverflow(_) => "functions call each other more than 32 deep".into(),
        EvalAltResult::ErrorDataTooLarge(what, _) => {
            format!("{what} is too large: a text holds up to {LONGEST_TEXT} letters, a list or map up to {LONGEST_LIST} values")
        }
        EvalAltResult::ErrorRuntime(text, _) | EvalAltResult::ErrorTerminated(text, _) => text.to_string(),
        e => e.to_string(),
    };
    let hint = if text.contains("expecting bool") { " (held(...) is 1 or 0, so write held(...) == 1)" } else { "" };
    (at, format!("{text}{hint}"))
}

/// Words that cannot name a field or kind: Rhai refuses some after a dot, and answers `tag` itself.
pub fn reserved(name: &str) -> bool {
    name == "tag"
        || Engine::new_raw().compile_expression(format!("x.{name}")).is_err()
        || Engine::new_raw().compile_expression(name).is_err()
}

/// The hands that can go to a place. Those of the right arm come first.
const HANDS: [&str; 3] = ["hand", "right hand", "left hand"];

/// What a function's text argument must name.
#[derive(Clone, Copy, PartialEq)]
enum Names {
    Control,
    Sound,
    Group,
    Kind,
    Level,
    Menu,
    /// A movement of the thing before it.
    Move,
    Face,
    Hand,
    Stance,
    /// What follows the kind in the name of a rule, which takes this.
    Rule(&'static str),
    /// What this function began somewhere.
    Wait(&'static str),
    Timeline,
    Any,
}
use Names::{Any, Control, Level, Sound};

/// What rules can call: name, how to write it, and what each argument names.
const CALLS: [(&str, &str, &[Names]); 83] = [
    ("volume", "volume(\"music\", 0.3)", &[Names::Group, Any]),
    ("amount", "amount(\"right\")", &[Control]),
    ("rumble", "rumble(0.5, 0.2)", &[Any, Any, Any]),
    ("sweep", "sweep(me, 0, 0, 2) or sweep(me, 0, 0, 2, \"sphere 1\")", &[Any, Any, Any, Any, Any]),
    (
        "overlaps",
        "overlaps(me, \"box 2 1 2\", x, y, z) or overlaps(me, \"box 2 1 2\", x, y, z, \"bat\")",
        &[Any, Any, Any, Any, Any, Names::Kind],
    ),
    ("blow", "blow(me, other, speed)", &[Any, Any, Any]),
    ("save", "save(\"one\")", &[Any]),
    ("load", "load(\"one\")", &[Any]),
    ("slot", "slot(\"one\")", &[Any]),
    ("forget", "forget(\"one\")", &[Any]),
    ("ready", "ready(me, \"dash\", 2)", &[Any, Any, Any]),
    ("cooldown", "cooldown(me, \"dash\")", &[Any, Names::Wait("ready")]),
    ("effect", "effect(me, \"slow\", 3) or effect(me, \"poison\", 3, 5)", &[Any, Any, Any, Any]),
    ("left", "left(me, \"slow\")", &[Any, Names::Wait("effect")]),
    ("stacks", "stacks(me, \"poison\")", &[Any, Names::Wait("effect")]),
    ("tables", "tables().swords.iron", &[]),
    ("held", "held(\"right\")", &[Control]),
    ("pressed", "pressed(\"jump\")", &[Control]),
    ("jump", "jump(me, \"jump\", 1.6)", &[Any, Control, Any]),
    ("leap", "leap(1.6)", &[Any]),
    ("ray", "ray(me, 0, -2, 0)", &[Any, Any, Any, Any]),
    ("probe", "probe(me, 0, -2, 0)", &[Any, Any, Any, Any]),
    ("around", "around(me, 5, \"bat\")", &[Any, Any, Names::Kind]),
    ("aim", "aim(me)", &[Any, Any]),
    ("aimed", "aimed()", &[Any]),
    ("spot", "spot()", &[Any]),
    ("shoot", "shoot(thing, 30)", &[Any, Any, Any]),
    ("height", "height(me.x, me.z)", &[Any, Any]),
    ("ahead", "ahead(me, 5)", &[Any, Any]),
    ("join", "join(me, other, \"hinge y\", x, y, z)", &[Any, Any, Any, Any, Any, Any]),
    ("cut", "cut(me)", &[Any]),
    ("motor", "motor(me, 90) or motor(me, 45, \"to\") or motor(me, 45, \"to\", 50)", &[Any, Any, Any, Any]),
    ("limit", "limit(me, -10, 90) or limit(me, 3)", &[Any, Any, Any]),
    ("joint", "joint(me).at", &[Any]),
    ("spin", "spin(me, 0, 90, 0)", &[Any, Any, Any, Any]),
    ("push", "push(me, 0, 30, 0)", &[Any, Any, Any, Any]),
    ("drive", "drive(me, 1, 0) or drive(me, 1, 0, held(\"brake\"))", &[Any, Any, Any, Any]),
    ("gear", "gear(me, 2)", &[Any, Any]),
    ("engine", "engine(me).turns", &[Any]),
    ("depth", "depth(me)", &[Any]),
    ("blast", "blast(me, 6, 12)", &[Any, Any, Any]),
    ("shatter", "shatter(me), shatter(me, x, y, z, 6) or shatter(me, \"chip\")", &[Any, Names::Kind, Any, Any, Any]),
    ("sound", "sound(\"ping\") or sound(me, \"ping\", 1.2, 0.5)", &[Sound, Sound, Any, Any]),
    ("hush", "hush(me, \"engine\")", &[Sound, Sound]),
    ("burst", "burst(me)", &[Any]),
    ("flash", "flash(me)", &[Any]),
    ("squash", "squash(me, 0.6)", &[Any, Any]),
    ("act", "act(me, \"wave\", true) or act(me, \"lean\", 0.5)", &[Any, Names::Move, Any]),
    ("carry", "carry(me, \"sword\", false)", &[Any, Names::Kind, Any]),
    ("gaze", "gaze(me, other)", &[Any, Any]),
    (
        "reach",
        "reach(me, \"hand\", other), reach(me, \"hand\", other, x, y, z), reach(me, \"hand\", x, y, z) or reach(me, \"hand\", ())",
        &[Any, Names::Hand, Any, Any, Any, Any],
    ),
    ("climb", "climb(me, 2.2)", &[Any, Any]),
    ("face", "face(me, \"smile\", 1, 0.2)", &[Any, Names::Face, Any, Any]),
    ("shake", "shake(0.3)", &[Any]),
    ("shot", "shot(x, y, z, tx, ty, tz, 2) or shot()", &[Any; 8]),
    ("glide", "glide(me, x, y, z, 1.5)", &[Any, Any, Any, Any, Any]),
    ("seek", "seek(me, other, 3)", &[Any, Any, Any]),
    ("route", "route(me, other, 3) or route(me, x, y, z, 3)", &[Any, Any, Any, Any, Any]),
    ("sees", "sees(me, other, 90)", &[Any, Any, Any]),
    ("notice", "notice(me, other, \"pain\")", &[Any, Any, Any]),
    ("done", "done(me)", &[Any]),
    ("every", "every(0.5)", &[Any]),
    ("after", "after(me, 2, \"explode\")", &[Any, Any, Names::Rule("(g, me)")]),
    (
        "timeline",
        "timeline(me, \"open\"), timeline(\"intro\") or timeline(me, \"open\", -1)",
        &[Names::Timeline, Names::Timeline, Any],
    ),
    ("playing", "playing(me, \"open\") or playing(\"intro\")", &[Names::Timeline, Names::Timeline]),
    ("skip", "skip(me, \"open\") or skip(\"intro\")", &[Names::Timeline, Names::Timeline]),
    ("tell", "tell(other, \"hurt\", 5)", &[Any, Names::Rule("(g, me, value)"), Any]),
    ("noise", "noise(me, 10)", &[Any, Any]),
    ("toward", "toward(me.x, 5, 0.1)", &[Any, Any, Any]),
    ("remove", "remove(me)", &[Any]),
    ("create", "create(\"bat\", x, y, z)", &[Names::Kind, Any, Any, Any]),
    ("count", "count(\"bat\")", &[Names::Kind]),
    ("all", "all(\"bat\")", &[Names::Kind]),
    ("nearest", "nearest(me, \"bat\")", &[Any, Names::Kind]),
    ("distance", "distance(me, other)", &[Any, Any]),
    ("level", "level(\"cave\")", &[Level]),
    ("look", "look(\"sky\", \"#ffb070\", 3)", &[Any, Any, Any]),
    ("win", "win(\"a new record\")", &[Any]),
    ("lose", "lose(\"fell\")", &[Any]),
    ("limp", "limp(me), limp(me, false), limp(me, \"left arm\") or limp(me, 0.5, \"cower\")", &[Any, Any, Any]),
    ("menu", "menu(\"shop\", true) or menu(\"\") or menu()", &[Names::Menu, Any]),
    ("tick", "tick()", &[]),
    ("random", "random()", &[]),
];

/// Rhai's own functions and properties, listed with its `metadata` feature. Left out: `sleep`, `exit` and reading files or JSON.
const LANGUAGE: &str = " E PI abs acos acosh all append as_string asin asinh atan atanh bits blob bytes call ceiling chars chop clear contains cos \
cosh crop curry debug dedup drain end ends_with exp extract fill_with filter find find_map floor for_each fraction get get_bit get_bits hypot \
index_of insert int is_anonymous is_def_fn is_def_var is_empty is_even is_exclusive is_finite is_inclusive is_infinite is_nan is_odd is_shared \
is_zero keys len ln log make_lower make_upper map max min mixin name order order_by order_desc pad parse_float parse_int pop pow print push range \
reduce reduce_rev remove replace retain reverse round set set_bit set_bits shift sign sin sinh some sort sort_by sort_desc splice split \
split_rev sqrt start starts_with sub_string take tan tanh to_array to_binary to_chars to_debug to_degrees to_float to_hex to_int to_lower \
to_octal to_radians to_string to_upper trim truncate type_of values zip Fn ";

fn in_language(name: &str) -> bool {
    LANGUAGE.contains(&format!(" {name} "))
}

/// Whether the rules use maps, whose keys can be any name. A caught error is one too.
fn maps(ast: &AST) -> bool {
    fn holds_map(v: &Dynamic) -> bool {
        v.is_map() || v.as_array_ref().is_ok_and(|list| list.iter().any(holds_map))
    }
    let mut found = false;
    ast.walk(&mut |path: &[ASTNode]| {
        found |= match path.last() {
            Some(ASTNode::Expr(Expr::Map(..)) | ASTNode::Stmt(Stmt::TryCatch(..))) => true,
            Some(ASTNode::Expr(Expr::DynamicConstant(v, _))) => holds_map(v),
            _ => false,
        };
        !found
    });
    found
}

/// How many values the rule for an event takes, and how it is written.
fn form(event: usize) -> (usize, &'static str) {
    match event {
        0 | 1 => (2, "(g, me)"),
        HIT => (4, "(g, me, other, speed)"),
        _ => (3, "(g, me, other)"),
    }
}

/// Function names, each with the parameter counts it is defined with. Unnamed inline functions are left out.
fn functions(ast: &AST) -> HashMap<String, Vec<usize>> {
    let mut out: HashMap<String, Vec<usize>> = HashMap::new();
    for f in ast.iter_fn_def().filter(|f| !f.name.starts_with("anon$")) {
        out.entry(f.name.to_string()).or_default().push(f.params.len());
    }
    out
}

/// What a name in a rule stands for.
#[derive(Clone, Copy)]
enum Role {
    Game,
    Kind(usize),
    /// A thing of any kind.
    Thing,
}

/// Reads rules without running them, so a mistake in a branch that rarely runs is still found.
struct Reading<'a> {
    game: &'a Game,
    functions: HashMap<String, Vec<usize>>,
    used: Vec<String>,
    out: Vec<String>,
    /// Names of effects and waits that are asked for, and what begins them.
    waits: Vec<(&'static str, String, Position)>,
    /// What they are called where they begin. None: that is worked out there.
    begun: Vec<(String, Option<String>)>,
    /// Whether the rules make maps, `#{ ... }`.
    maps: bool,
}

impl<'a> Reading<'a> {
    fn new(game: &'a Game, functions: HashMap<String, Vec<usize>>, ast: &AST) -> Self {
        let maps = maps(ast) || game.maps();
        Self { game, functions, used: Vec::new(), out: Vec::new(), waits: Vec::new(), begun: Vec::new(), maps }
    }

    /// The mistakes, and for each kind what it does in its states.
    fn rules(mut self, ast: &AST) -> (Vec<String>, Vec<(usize, Vec<String>)>) {
        if let Some(s) = ast.statements().iter().find(|s| !matches!(s, Stmt::Noop(_))) {
            self.out.push(line(s.position(), "only functions go at the top level; keep shared values in game.json under game"));
        }
        let mut others = Vec::new();
        for f in ast.iter_fn_def() {
            let mut roles = HashMap::new();
            let hook =
                f.name.rsplit_once('_').and_then(|(k, e)| Some((self.game.kind(k)?, EVENTS.iter().position(|x| *x == e)?)));
            // Other functions could already have the names of these.
            let hook = hook.filter(|h| h.1 < 3 || f.params.len() == form(h.1).0);
            let rhai::ScriptFuncPayload::Statements(body) = &f.body;
            if let Some((kind, event)) = hook {
                let (many, form) = form(event);
                if f.params.len() != many {
                    self.out.push(line(body.position(), format!("write it as fn {}{form}", f.name)));
                }
                if matches!(event, 2 | 3 | HIT | LEAVE) && self.game.kinds[kind].body == Body::None {
                    self.out.push(line(
                        body.position(),
                        format!("{} never runs: the body of {} is \"none\"", f.name, self.game.kinds[kind].name),
                    ));
                }
                body.statements().iter().for_each(|s| self.lost_answers(s));
                for (p, role) in f.params.iter().zip([Role::Game, Role::Kind(kind), Role::Thing]) {
                    roles.insert(p.to_string(), role);
                }
            } else if !f.name.starts_with("anon$") {
                others.push((f.name.to_string(), body.position()));
            }
            // `for me in all("bat")` gives the name another meaning.
            for s in body.statements() {
                s.walk(&mut Vec::new(), &mut |path: &[ASTNode]| {
                    match path.last() {
                        Some(ASTNode::Stmt(Stmt::Var(v, ..))) => {
                            roles.remove(v.0.name.as_str());
                        }
                        Some(ASTNode::Stmt(Stmt::For(v, _))) => {
                            roles.remove(v.0.name.as_str());
                            if let Some(counter) = &v.1 {
                                roles.remove(counter.name.as_str());
                            }
                        }
                        _ => {}
                    }
                    true
                });
            }
            body.statements().iter().for_each(|s| self.walk(s, &roles));
        }
        for (kind, rule) in self.game.timelines.iter().flat_map(|t| t.calls()) {
            let name = format!("{}_{rule}", self.game.kinds[kind].name);
            if self.functions.get(&name).is_none_or(|n| !n.contains(&2)) {
                self.out.push(format!("game.rhai: a timeline in game.json has a \"call\" for this: write fn {name}(g, me)"));
            }
            self.used.push(name);
        }
        for k in &self.game.kinds {
            for (name, needs) in k.mind.iter().flat_map(|m| m.all_names()) {
                let name = format!("{}_{name}", k.name);
                if needs && self.functions.get(&name).is_none_or(|n| !n.contains(&2)) {
                    self.out.push(format!("game.rhai: \"thinks\" of {} in game.json names this: write fn {name}(g, me)", k.name));
                }
            }
            if k.mind.is_some() {
                self.used.push(format!("{}_notice", k.name));
            }
            let knock = format!("{}_knock", k.name);
            if k.ways.door.is_some() {
                if self.functions.get(&knock).is_none_or(|n| !n.contains(&3)) {
                    self.out.push(format!(
                        "game.rhai: {} is a \"door\" in game.json: write fn {knock}(g, me, other), which runs when somebody \
                         on his way stands before it",
                        k.name
                    ));
                }
                self.used.push(knock);
            }
            for (_, event) in k.figure.iter().flat_map(|f| &f.moves).flat_map(|m| &m.events) {
                let name = format!("{}_{event}", k.name);
                if self.functions.get(&name).is_none_or(|n| !n.contains(&2)) {
                    self.out
                        .push(format!("game.rhai: {name} has an \"at\" in game.json: write fn {name}(g, me), which runs then"));
                }
                self.used.push(name);
            }
            self.out.extend(self.never(k).map(|name| {
                format!(
                    "game.json: kinds.{}.stances.{name}: nothing leads here: give it a \"when\", name it in the \"to\" of another one, \
                     or write me.stance = \"{name}\" in a rule",
                    k.name
                )
            }));
        }
        let hooks: Vec<String> = self.game.kind_names().flat_map(|k| EVENTS.map(|e| format!("{k}_{e}"))).collect();
        let mut states: Vec<(usize, Vec<String>)> = vec![(0, Vec::new()); self.game.kinds.len()];
        for (name, at) in others {
            if let Some((kind, field)) = self.is_state(&name) {
                states[kind].0 = field;
                states[kind].1.push(name);
                continue;
            }
            // A helper that is not used yet is fine. One that was meant to be a rule is not.
            let text = unknown("rule", &name, hooks.iter().map(String::as_str));
            let meant = text.contains("did you mean")
                || EVENTS[..5].iter().any(|e| name.ends_with(&format!("_{e}")))
                || self.game.kind_names().any(|k| name.starts_with(&format!("{k}_")));
            if meant && !self.used.contains(&name) {
                let wrong = format!("nothing ever calls {name}: {text}");
                let form = format!("write it as fn {name}{}", form(if name.ends_with("_hit") { HIT } else { LEAVE }).1);
                self.out.push(line(at, if hooks.contains(&name) { form } else { wrong }));
            }
        }
        for (by, name, at) in std::mem::take(&mut self.waits) {
            let all: Option<Vec<&str>> = self.begun.iter().filter(|b| b.0 == by).map(|b| b.1.as_deref()).collect();
            if let Some(all) = all.filter(|all| !all.contains(&name.as_str())) {
                self.out.push(line(at, format!("no {by}(...) begins this: {}", unknown("name", &name, all))));
            }
        }
        // Rhai keeps functions in no fixed order, so sort by line.
        let of = |m: &str| m.split(':').nth(1).and_then(|n| n.parse::<usize>().ok());
        crate::sort::sort_by(&mut self.out, |a, b| of(a).cmp(&of(b)));
        self.out.dedup();
        states.iter_mut().for_each(|s| s.1.sort());
        (self.out, states)
    }

    /// Whether any kind has stances. Without them a field of this name can hold what it wants.
    fn stances(&self) -> bool {
        self.game.kinds.iter().any(|k| !k.stances.is_empty())
    }

    /// The stances of a kind in which nobody ever is.
    fn never<'b>(&self, k: &'b Kind) -> impl Iterator<Item = &'b str> + use<'b> {
        let of = |p: &&crate::world::Place| self.game.kinds[p.kind].name == k.name;
        let placed: Vec<&Value> = self.game.levels.iter().flat_map(|l| &l.1).filter(of).flat_map(|p| &p.fields).collect();
        let named = |name: &str| {
            self.game.rules.contains(&format!("\"{name}\"")) || placed.iter().any(|v| matches!(v, Value::Text(t) if t == name))
        };
        let mut seen: Vec<bool> =
            k.stances.iter().enumerate().map(|(i, s)| i == 0 || s.when.is_some() || named(&s.name)).collect();
        for _ in &k.stances {
            for (i, s) in k.stances.iter().enumerate() {
                s.to.iter().for_each(|t| seen[t.0] |= seen[i]);
            }
        }
        k.stances.iter().zip(seen).filter(|s| !s.1).map(|s| s.0.name.as_str())
    }

    /// Whether a function is what a kind does while its field `state` has that name: a name that is written down somewhere,
    /// and nothing else calls the function.
    fn is_state(&self, name: &str) -> Option<(usize, usize)> {
        if self.used.iter().any(|u| u == name) || self.functions.get(name) != Some(&vec![2]) {
            return None;
        }
        self.game.kinds.iter().enumerate().find_map(|(i, k)| {
            let state = name.strip_prefix(&k.name)?.strip_prefix('_')?;
            let field = k.fields.iter().position(|f| f.0 == "state")?;
            let is = |v: &Value| matches!(v, Value::Text(t) if t == state);
            let mut placed = self.game.levels.iter().flat_map(|l| &l.1).filter(|p| p.kind == i);
            let thinks = k.mind.iter().flat_map(|m| m.all_names()).any(|n| n.0 == state);
            let written = thinks || self.game.rules.contains(&format!("\"{state}\"")) || is(&k.fields[field].1);
            (written || placed.any(|p| is(&p.fields[field]))).then_some((i, field))
        })
    }

    /// `g.score == 1;` where `=` was meant: it compares, and nothing uses the answer.
    fn lost_answers(&mut self, s: &Stmt) {
        s.walk(&mut Vec::new(), &mut |path: &[ASTNode]| {
            let alone = path.iter().all(|n| matches!(n, ASTNode::Stmt(_)));
            if let Some(ASTNode::Stmt(Stmt::FnCall(call, at))) = path.last()
                && alone
                && call.op_token.is_some()
                && call.name == "=="
            {
                self.out.push(line(*at, "== only compares, and nothing uses the answer: write = to set it"));
            }
            true
        });
    }

    fn walk(&mut self, s: &Stmt, roles: &HashMap<String, Role>) {
        s.walk(&mut Vec::new(), &mut |path: &[ASTNode]| {
            match path.last() {
                Some(ASTNode::Expr(Expr::FnCall(call, at)) | ASTNode::Stmt(Stmt::FnCall(call, at))) => {
                    self.call(call, 0, *at, roles)
                }
                Some(ASTNode::Stmt(Stmt::Assignment(pair))) => {
                    if let (Expr::Dot(to, _, _), Expr::StringConstant(text, at)) = (&pair.1.lhs, &pair.1.rhs)
                        && self.stances()
                        && property(&to.rhs).is_some_and(|p| p.0 == crate::stance::FIELD)
                    {
                        self.named(Names::Stance, text, *at);
                    }
                }
                Some(ASTNode::Expr(Expr::MethodCall(call, at))) => self.call(call, 1, *at, roles),
                Some(ASTNode::Expr(Expr::DynamicConstant(v, _))) if v.is_fnptr() => {
                    self.used.extend(v.clone().try_cast::<rhai::FnPtr>().map(|f| f.fn_name().to_string()));
                }
                // A function can also be handed over by name.
                Some(ASTNode::Expr(Expr::Variable(v, _, _))) if self.functions.contains_key(v.1.as_str()) => {
                    self.used.push(v.1.to_string());
                }
                Some(ASTNode::Expr(Expr::Dot(pair, _, _))) if matches!(&pair.lhs, Expr::FnCall(c, _) if c.name == "tables") => {
                    self.rows(&pair.rhs, &self.game.tables);
                }
                Some(ASTNode::Expr(Expr::Dot(pair, _, _))) => {
                    if let (Some(owner), Some((name, at))) = (self.owner(&pair.lhs, roles), property(&pair.rhs)) {
                        self.property(owner, name, at);
                    }
                }
                _ => {}
            }
            true
        });
    }

    /// What is written after `tables()`, as far as that is names.
    fn rows(&mut self, e: &Expr, all: &Table) {
        let (first, rest) = if let Expr::Dot(pair, _, _) = e { (&pair.lhs, Some(&pair.rhs)) } else { (e, None) };
        let Some((name, at)) = property(first) else { return };
        match (all.get(name), rest) {
            (None, _) => self.out.push(line(at, no_row(all, name))),
            (Some(Value::Map(all)), Some(rest)) if matches!(first, Expr::Property(..)) => self.rows(rest, all),
            _ => {}
        }
    }

    /// What is left of a dot: a known thing, or `None` inside when it could be anything. `None` when it is itself a property.
    fn owner(&self, e: &Expr, roles: &HashMap<String, Role>) -> Option<Option<Role>> {
        match e {
            Expr::Property(..) => None,
            Expr::Variable(v, _, _) => Some(roles.get(v.1.as_str()).copied()),
            Expr::FnCall(call, _) if call.name == "create" || call.name == "nearest" => Some(
                call.args
                    .iter()
                    .find_map(|a| if let Expr::StringConstant(k, _) = a { self.game.kind(k) } else { None })
                    .map(Role::Kind),
            ),
            _ => Some(None),
        }
    }

    fn property(&mut self, owner: Option<Role>, name: &str, at: Position) {
        let (game, has) = (self.game, |fields: &crate::world::Fields| fields.iter().any(|f| f.0 == name));
        let wrong = match owner {
            Some(Role::Game) => (!has(&game.fields)).then(|| missing_game(game, name)),
            Some(Role::Kind(k)) if name == "grounded" && game.kinds[k].body != Body::Character => {
                Some(format!("grounded is always false here: only a \"character\" has it, and {} is not one", game.kinds[k].name))
            }
            Some(Role::Kind(k)) => {
                (!has(&game.kinds[k].fields) && !BUILT_IN.contains(&name)).then(|| missing(&game.kinds[k], name))
            }
            // Maps have whatever keys the rules give them.
            None if self.maps => None,
            None | Some(Role::Thing) => {
                // `probe`, `engine` and `joint` answer with these.
                let any = owner.is_none()
                    && (has(&game.fields)
                        || ["thing", "normal", "distance", "gear", "turns", "slides", "speed", "at", "strain"].contains(&name));
                let anywhere = any || game.kinds.iter().any(|k| has(&k.fields)) || BUILT_IN.contains(&name) || in_language(name);
                let known = game.kinds.iter().flat_map(|k| &k.fields).map(|f| f.0.as_str()).chain(BUILT_IN);
                (!anywhere).then(|| {
                    format!("{} (no kind declares it)", unknown("field", name, known.collect::<std::collections::BTreeSet<_>>()))
                })
            }
        };
        self.out.extend(wrong.map(|w| line(at, w)));
    }

    fn call(&mut self, call: &FnCallExpr, receiver: usize, at: Position, roles: &HashMap<String, Role>) {
        let name = call.name.as_str();
        // `x in list` is written down as contains(list, x).
        if let ("contains", 0, [list, item]) = (name, receiver, &call.args[..])
            && self.is_kind(item, roles)
        {
            match list {
                Expr::Array(all, _) => all.iter().for_each(|k| self.kind_text(k)),
                Expr::DynamicConstant(v, at) => {
                    for k in v.as_array_ref().iter().flat_map(|l| l.iter()).filter_map(|k| k.as_immutable_string_ref().ok()) {
                        self.named(Names::Kind, &k, *at);
                    }
                }
                _ => {}
            }
        }
        if call.op_token.is_some() {
            return self.compare(call, at, roles);
        }
        self.used.push(name.to_string());
        if name == "Fn" {
            self.used.extend(
                call.args.iter().filter_map(|a| if let Expr::StringConstant(s, _) = a { Some(s.to_string()) } else { None }),
            );
        }
        if let Some(counts) = self.functions.get(name) {
            // In `me.hurt(1)` the thing before the dot becomes `this`, and is not counted.
            let given = call.args.len();
            if !counts.contains(&given) && !in_language(name) {
                let how = if receiver == 1 && counts.contains(&(given + 1)) {
                    format!(": write {name}(me, ...), not me.{name}(...)")
                } else {
                    String::new()
                };
                self.out.push(line(at, format!("{name} takes {} values, not {given}{how}", counts[0])));
            }
            return;
        }
        let given = call.args.len() + receiver;
        let Some((_, form, args)) = CALLS.iter().find(|c| c.0 == name) else {
            if !in_language(name) && name.starts_with(|c: char| c.is_alphabetic() || c == '_') {
                let known = CALLS.iter().map(|c| c.0).chain(self.functions.keys().map(String::as_str));
                let text = unknown("function", name, known);
                self.out.push(line(at, text));
            }
            return;
        };
        // These can also be called with one value less, a joint without a place, and a route to a thing. The last one of aiming is the player.
        let shorter = [
            "look", "win", "act", "carry", "sees", "aim", "aimed", "spot", "shoot", "around", "drive", "tell", "effect", "limp",
            "rumble", "sweep", "overlaps", "limit", "notice",
        ]
        .contains(&name)
            && given + 1 == args.len()
            || ["join", "route"].contains(&name) && given == 3
            || name == "menu" && given < 2
            || name == "limp" && (1..3).contains(&given)
            || name == "shatter" && given < 3
            || name == "reach" && [3, 5].contains(&given)
            || ["face", "motor"].contains(&name) && (2..4).contains(&given)
            || name == "shot" && [0, 1, 7].contains(&given)
            || ["sound", "hush", "timeline", "playing", "skip"].contains(&name) && (1..args.len()).contains(&given);
        // Lists have a `push` of their own.
        if args.len() != given && !shorter && !(name == "push" && given == 2) {
            // Lists have their own `remove` and `all`, which take more.
            if !in_language(name) || given < args.len() {
                self.out.push(line(at, format!("{name} takes {} values, not {given}: write {form}", args.len())));
            }
            return;
        }
        if matches!(name, "save" | "load" | "slot" | "forget") && self.game.saved.is_empty() {
            self.out.push(line(
                at,
                format!("{name}() is for the fields that \"saved\" in game.json names, like \"saved\": [\"coins\"]"),
            ));
        }
        if let ("ready" | "effect", Some(arg)) = (name, call.args.get(1 - receiver)) {
            let text = if let Expr::StringConstant(text, _) = arg { Some(text.to_string()) } else { None };
            self.begun.push((name.to_string(), text));
        }
        for (names, arg) in args[receiver..].iter().zip(&call.args) {
            if let Expr::StringConstant(text, at) = arg {
                self.named(*names, text, *at);
            }
        }
    }

    /// Reports a written-out name that does not exist.
    fn named(&mut self, names: Names, text: &str, at: Position) {
        let g = self.game;
        let (what, known): (&str, Vec<&str>) = match names {
            Any => return,
            Control => ("control", g.controls.iter().map(|c| c.0.as_str()).collect()),
            Sound => ("sound", g.sounds.iter().map(|s| s.name.as_str()).collect()),
            Names::Group => ("group of sounds", g.groups.iter().map(|s| s.name.as_str()).collect()),
            Names::Kind => ("kind", g.kind_names().collect()),
            Names::Menu if text.is_empty() => return,
            Names::Menu => ("menu", g.menus.iter().map(String::as_str).collect()),
            Names::Hand => ("hand", HANDS.to_vec()),
            Names::Stance => {
                let all = g.kinds.iter().flat_map(|k| &k.stances).map(|s| s.name.as_str());
                ("stance", all.collect::<std::collections::BTreeSet<_>>().into_iter().collect())
            }
            Names::Face => {
                let all = g.kinds.iter().flat_map(|k| &k.figure).flat_map(|f| &f.faces.names).map(String::as_str);
                ("face", all.collect::<std::collections::BTreeSet<_>>().into_iter().collect())
            }
            Names::Move => {
                let all = g
                    .kinds
                    .iter()
                    .flat_map(|k| &k.figure)
                    .flat_map(|f| &f.moves)
                    .map(|m| m.name.as_str())
                    .filter(|n| !n.contains(' '));
                ("movement", all.collect::<std::collections::BTreeSet<_>>().into_iter().collect())
            }
            Names::Rule(form) => {
                let all: Vec<String> =
                    g.kind_names().map(|k| format!("{k}_{text}")).filter(|n| self.functions.contains_key(n)).collect();
                if all.is_empty() {
                    let kind = g.kind_names().next().unwrap_or("bomb");
                    self.out.push(line(at, format!("no rule has this name: write one like fn {kind}_{text}{form}")));
                }
                self.used.extend(all);
                return;
            }
            Names::Timeline => ("timeline", g.timelines.iter().map(|t| t.name.as_str()).collect()),
            Names::Wait(by) => return self.waits.push((by, text.to_string(), at)),
            Level => ("level", g.levels.iter().map(|l| l.0.as_str()).collect()),
        };
        if !known.contains(&text) {
            self.out.push(line(at, unknown(what, text, known)));
        }
    }

    /// Whether this is `something.kind`, and not the key of a map.
    fn is_kind(&self, e: &Expr, roles: &HashMap<String, Role>) -> bool {
        let Expr::Dot(pair, _, _) = e else { return false };
        let of_a_thing = matches!(self.owner(&pair.lhs, roles), Some(Some(Role::Thing | Role::Kind(_))));
        property(&pair.rhs).is_some_and(|p| p.0 == "kind") && (of_a_thing || !self.maps)
    }

    fn kind_text(&mut self, e: &Expr) {
        if let Expr::StringConstant(kind, at) = e {
            self.named(Names::Kind, kind, *at);
        }
    }

    /// Comparisons that are always false, which the language would accept in silence.
    fn compare(&mut self, call: &FnCallExpr, at: Position, roles: &HashMap<String, Role>) {
        if !["==", "!="].contains(&call.name.as_str()) || call.args.len() != 2 {
            return;
        }
        for (a, b) in [(&call.args[0], &call.args[1]), (&call.args[1], &call.args[0])] {
            if let (Expr::Variable(v, _, _), Expr::StringConstant(kind, _)) = (a, b)
                && let Some(Role::Thing | Role::Kind(_)) = roles.get(v.1.as_str())
            {
                self.out.push(line(at, format!("{0} is a thing, not a text: write {0}.kind {1} \"{kind}\"", v.1, call.name)));
            }
            let asked = match a {
                Expr::FnCall(f, _) => f.name.as_str(),
                Expr::Dot(pair, _, _) => property(&pair.rhs).map_or("", |p| p.0),
                _ => "",
            };
            match (asked, b) {
                ("kind", _) if self.is_kind(a, roles) => self.kind_text(b),
                ("stance", Expr::StringConstant(text, at)) if self.stances() => self.named(Names::Stance, text, *at),
                ("pressed" | "grounded", Expr::IntegerConstant(..)) => {
                    self.out.push(line(at, format!("{asked} is true or false, so test it without a number")));
                }
                ("held", Expr::BoolConstant(..)) => self.out.push(line(at, "held(...) is 1 or 0, so write held(...) == 1")),
                _ => {}
            }
        }
    }
}

/// The first property after a dot.
fn property(e: &Expr) -> Option<(&str, Position)> {
    match e {
        Expr::Property(p, at) => Some((p.2.as_str(), *at)),
        Expr::Dot(pair, _, _) | Expr::Index(pair, _, _) => property(&pair.lhs),
        _ => None,
    }
}
