//! Checks what is on the screen by the color of single spots. Without a graphics card these tests have nothing to check.
#![cfg(not(target_env = "musl"))]

use smolengine::film::{Film, film, movements};
use smolengine::play::Keys;
use smolengine::render::{Extra, Renderer};
use smolengine::run::{Play, play};
use smolengine::sim::Sim;
use smolengine::world::Game;
use std::rc::Rc;

const SIZE: (u32, u32) = (321, 181);

struct Picture(Vec<u8>);

impl Picture {
    /// Red, green and blue at a place given from 0 to 1, from the top left.
    fn at(&self, x: f32, y: f32) -> [i32; 3] {
        let i = ((y * SIZE.1 as f32) as usize * SIZE.0 as usize + (x * SIZE.0 as f32) as usize) * 4;
        [0, 1, 2].map(|c| self.0[i + c].into())
    }

    fn light(&self, x: f32, y: f32) -> i32 {
        self.at(x, y).iter().sum()
    }
}

/// A game that shows `things` from straight ahead, 10 away. The view is then 8.3 high.
fn game(look: &str, kinds: &str, things: &str, hud: &str) -> Rc<Game> {
    let json = format!(
        r##"{{ "smolengine": 1, "name": "T", "look": {{ "camera": [0, 0, 10], "follow": "aim", "sun": [0, 1, 2] {look} }},
            "game": {{ "score": 7 }}, "kinds": {{ "aim": {{ "body": "none" }}, {kinds} }},
            "levels": {{ "a": [ {{ "kind": "aim", "at": [0, 0, 0] }}, {things} ] }}, "hud": [{hud}] }}"##
    );
    Rc::new(Game::parse(&json, "").unwrap_or_else(|e| panic!("{e:?}")))
}

/// None without a graphics card. On a Mac there is always one, so there this must not pass by itself.
fn look(game: &Rc<Game>, extra: &Extra) -> Option<Picture> {
    let mut r = match pollster::block_on(Renderer::offscreen(game)) {
        Ok(r) => r,
        Err(e) if cfg!(target_os = "macos") => panic!("{e}"),
        Err(_) => return None,
    };
    let sim = Sim::new(game, 1, 0).unwrap();
    // Twice, because the second picture uses the textures and buffers of the first.
    r.draw(game, &sim.world(), SIZE, extra);
    r.draw(game, &sim.world(), SIZE, extra);
    Some(Picture(r.pixels().unwrap()))
}

const BOX: &str = r##""red": { "shape": "box 2 2 2", "color": "#ff0000", "body": "none" }"##;

/// A wall that is red, and green where a layer is.
#[test]
fn layers_lie_where_they_should() {
    let load = |path: &str| std::fs::read(format!("tests/drawn/{path}")).map_err(|e| e.to_string());
    let see = |style: &str, layer: &str| {
        let kinds = format!(r##""wall": {{ "shape": "box 20 8 1", "body": "none", "color": "#ff0000", "layers": [{layer}] }}"##);
        look(&game(&format!(r#", "style": "{style}""#), &kinds, r#"{ "kind": "wall", "at": [0, 0, 0] }"#, ""), &Extra::default())
    };
    let green = |p: &Picture, x: f32, y: f32| p.at(x, y)[1] > p.at(x, y)[0];
    for style in ["real", "toy"] {
        let layer = |more: &str| see(style, &format!(r##"{{ "color": "#00ff00"{more} }}"##));
        let Some(all) = layer("") else { return };
        let (roof, wall) = (layer(r#", "steep": [0, 50]"#).unwrap(), layer(r#", "steep": [70, 110]"#).unwrap());
        assert!(green(&all, 0.5, 0.5) && !green(&roof, 0.5, 0.5) && green(&wall, 0.5, 0.5), "{style}");
        let high = layer(r#", "high": [0, 50], "soft": 0.2"#).unwrap();
        assert!(green(&high, 0.5, 0.3) && !green(&high, 0.5, 0.7), "{style}");
        let spots = layer(r#", "spots": [0.5, 0.5]"#).unwrap();
        let many = (0..900).filter(|i| green(&spots, 0.1 + (i % 30) as f32 * 0.025, 0.15 + (i / 30) as f32 * 0.025)).count();
        assert!((250..650).contains(&many), "{style}: {many} of 900");
        let dark = |more: &str| see(style, &format!(r##"{{ "color": "#008000"{more} }}"##)).unwrap().light(0.5, 0.5);
        let (dull, glows) = (dark(""), dark(r#", "glow": 1"#));
        assert!(glows > dull + 20, "{style}: {glows} glows, {dull} does not");
    }

    // A material is only another way to write the same.
    let layers = r##""layers": [{ "color": "#00ff00", "spots": [1, 0.5] }]"##;
    let open = |more: &str, wall: &str| {
        Game::parse(
            &format!(
                r##"{{ "smolengine": 1, "name": "T", {more} "look": {{ "camera": [0, 0, 10], "follow": "wall" }}, "kinds": {{
                "wall": {{ "body": "none", "shape": "box 9 9 1", "parts": [{{ "shape": "box 9 9 1", {wall} }}] }} }},
                "levels": {{ "a": [{{ "kind": "wall", "at": [0, 0, 0] }}] }} }}"##
            ),
            "",
        )
    };
    let rusty = format!(r##""materials": {{ "rusty": {{ "color": "#ff0000", "rough": 0.9, {layers} }} }},"##);
    let (named, written) = (
        open(&rusty, r##""material": "rusty", "color": "#0000ff""##).unwrap(),
        open("", &format!(r##""color": "#0000ff", "rough": 0.9, {layers}"##)).unwrap(),
    );
    let [named, written] = [named, written].map(|g| look(&Rc::new(g), &Extra::default()).unwrap());
    assert!(named.0 == written.0 && named.at(0.5, 0.5)[0] < 90);

    let says = |more: &str, wall: &str| open(more, wall).unwrap_err().join("\n");
    assert!(says(&rusty, r#""material": "rusti""#).contains("rusty"));
    assert!(says(r#""materials": { "a": { "shape": "box 1 1 1" } },"#, "\"glow\": 1").contains("materials.a"));
    for (layer, word) in [
        (r#"{ "rough": 1 }"#, "needs a"),
        (r##"{ "color": "#ffffff", "steep": [50, 10] }"##, "smaller number first"),
        (r##"{ "color": "#ffffff", "where": "assets/woods.png" }"##, "picture of hills"),
        (r##"{ "color": "#ffffff", "spots": [0, 1] }"##, "at least 0.01"),
        (r#"{ "pattern": "leaves" }"#, "one of the others"),
        (
            r##"{ "color": "#ffffff" }, { "color": "#ffffff" }, { "color": "#ffffff" }, { "color": "#ffffff" }, { "color": "#ffffff" }"##,
            "up to 4",
        ),
    ] {
        let said = says("", &format!(r#""layers": [{layer}]"#));
        assert!(said.contains(word), "{layer}: {said}");
    }

    // Every 4096 units the graphics card counts from another place, and nothing may jump there.
    let spots = |x: f32| {
        let json = format!(
            r##"{{ "smolengine": 1, "name": "T", "look": {{ "style": "real", "camera": [0, 700, 1], "follow": "aim", "fog": 0 }},
            "kinds": {{ "aim": {{ "body": "none" }}, "land": {{ "shape": "hills 9000 1 9000 3", "body": "fixed", "color": "#ff0000",
              "layers": [{{ "color": "#00ff00", "spots": [60, 0.5] }}] }} }},
            "levels": {{ "a": [{{ "kind": "aim", "at": [{x}, 1, 900] }}, {{ "kind": "land", "at": [0, 0, 0] }}] }} }}"##
        );
        let game = Rc::new(Game::parse(&json, "").unwrap());
        look(&game, &Extra::default()).unwrap()
    };
    let (before, after) = (spots(2047.9), spots(2048.1));
    let places = || (0..2500).map(|i| ((i % 50) as f32 / 50.0, (i / 50) as f32 / 50.0));
    let greens = places().filter(|(x, y)| green(&before, *x, *y)).count();
    let other = places().filter(|(x, y)| green(&before, *x, *y) != green(&after, *x, *y)).count();
    assert!((700..1800).contains(&greens) && other < 125, "{greens} of 2500 are green, {other} changed");

    // On hills a picture says where, for stored and for wide ones, also for the grass.
    let grows = smolengine::texture::Grey::new(&load("assets/woods.png").unwrap()).unwrap();
    for side in [1000.0_f32, 8000.0] {
        let json = format!(
            r##"{{ "smolengine": 1, "name": "T", "look": {{ "style": "real", "camera": [0, 700, 1], "follow": "aim", "fog": 0 }}, "kinds": {{
            "aim": {{ "body": "none" }}, "land": {{ "shape": "hills {side} 1 {side} 3", "body": "fixed", "color": "#ff0000",
              "layers": [{{ "color": "#00ff00", "where": "assets/woods.png" }}] }} }},
            "levels": {{ "a": [{{ "kind": "aim", "at": [0, 1, 0] }}, {{ "kind": "land", "at": [0, 0, 0] }}] }} }}"##
        );
        let game = Rc::new(Game::open(&json, "", &load).unwrap());
        let p = look(&game, &Extra::default()).unwrap();
        let land = game.kinds.iter().find(|k| k.land.is_some()).unwrap();
        let (mut covered, mut bare) = (0, 0);
        for (i, k) in (0..400).map(|n| (n % 20, n / 20)) {
            // So much one sees from 700 up, half of it to each side.
            let (u, v) = (i as f32 / 40.0 - 0.245, k as f32 / 40.0 - 0.245);
            let half = 700.0 * 0.41421;
            let (x, z) = (u * 2.0 * half * SIZE.0 as f32 / SIZE.1 as f32, v * 2.0 * half);
            let part = grows.over([side, 1.0, side], x, z);
            assert_eq!(game.hidden(land, [x, 0.0, z], 1.0), part > 0.5);
            if part > 0.85 {
                assert!(green(&p, 0.5 + u, 0.5 + v), "{side}: bare at {x} {z}");
                covered += 1;
            } else if part < 0.15 {
                assert!(!green(&p, 0.5 + u, 0.5 + v), "{side}: covered at {x} {z}");
                bare += 1;
            }
        }
        assert!(covered + bare > 40 && (side > 1000.0 || covered > 10 && bare > 10), "{side}: {covered} {bare}");
    }
}

/// A bush a few steps away has its leaves, and right in front of a crown none of them fills the picture.
#[test]
fn leaves_near_the_eye_are_neither_gone_nor_giant() {
    let see = |radius: f32, z: f32| {
        let kind =
            format!(r##""bush": {{ "shape": "sphere {radius}", "color": "#4f8a35", "pattern": "leaves", "body": "none" }}"##);
        look(&game(r#", "style": "real""#, &kind, &format!(r#"{{ "kind": "bush", "at": [0, 0, {z}] }}"#), ""), &Extra::default())
    };
    let (Some(bush), Some(crown)) = (see(0.8, 6.0), see(3.0, 6.0)) else { return };
    // A little outside of the sphere itself, 4 units away, there are only leaves.
    let edge = (0.8_f32 / 4.0).asin().tan() / 0.828 * 1.06;
    let leafy = (0..200).filter(|i| {
        let (y, x) = (*i as f32 / 200.0 * std::f32::consts::TAU).sin_cos();
        let [_, g, b] = bush.at(0.5 + x * edge * 9.0 / 16.0, 0.5 + y * edge);
        g > b
    });
    let leafy = leafy.count();
    // How often the color changes from one spot to the next.
    let all = (10..90).flat_map(|y| (10..90).map(move |x| (x as f32 / 100.0, y as f32 / 100.0)));
    let edges = all.filter(|(x, y)| (crown.light(*x, *y) - crown.light(x + 0.01, *y)).abs() > 12).count();
    // 144 when they were too small, and 1082 when one of them lay over all others.
    assert!(leafy > 180 && edges > 1700, "{leafy} of 200 places at the edge have leaves, {edges} changes right in front");
}

#[test]
fn a_thing_is_drawn_where_it_is_in_its_color() {
    let Some(p) = look(&game(r##", "sky": "#0000ff""##, BOX, r#"{ "kind": "red", "at": [3, 2, 0] }"#, ""), &Extra::default())
    else {
        return;
    };
    // 3 of the 14.7 that the view is wide to the right, 2 of 8.3 up.
    let [r, g, b] = p.at(0.72, 0.24);
    assert!(r > 150 && g < 60 && b < 90, "the box: {r} {g} {b}");
    for (x, y) in [(0.28, 0.24), (0.72, 0.76), (0.5, 0.5)] {
        let [r, _, b] = p.at(x, y);
        assert!(b > 150 && r < 90, "sky at {x} {y}: {r} {b}");
    }
}

#[test]
fn near_things_hide_far_ones_and_turned_things_are_drawn_turned() {
    let kinds = format!(r##"{BOX}, "bar": {{ "shape": "box .4 1 6", "color": "#00ff00", "body": "none" }}"##);
    let things = r#"{ "kind": "red", "at": [0, 0, 3] }, { "kind": "bar", "at": [0, 0, -3], "turn": 90 }"#;
    let Some(p) = look(&game(r##", "sky": "#0000ff""##, &kinds, things, ""), &Extra::default()) else { return };
    let ([r, g, _], [side, green, _]) = (p.at(0.5, 0.5), p.at(0.37, 0.5));
    assert!(r > 150 && g < 60, "the red box is in front");
    assert!(green > 100 && side < 90, "the bar lies across, so its end shows beside the box: {side} {green}");
}

#[test]
fn things_throw_shadows() {
    let kinds = r##""ground": { "shape": "box 40 1 40", "color": "#cccccc", "body": "fixed" }, "roof": { "shape": "box 3 .2 3", "body": "fixed" }"##;
    let lit = |things: &str| {
        // The sun is straight above: the case in which a camera has no obvious "up".
        let json = game("", kinds, things, "");
        let mut g = (*json).clone();
        (g.look.sun, g.look.camera) = ([0.0, 1.0, 0.0], Some([0.0, 6.0, 10.0]));
        look(&Rc::new(g), &Extra::default()).map(|p| (p.light(0.5, 0.5), p.light(0.1, 0.5)))
    };
    let ground = r#"{ "kind": "ground", "at": [0, -0.5, 0] }"#;
    let (Some(open), Some(under)) = (lit(ground), lit(&format!(r#"{ground}, {{ "kind": "roof", "at": [0, 4, 0] }}"#))) else {
        return;
    };
    assert!((open.0 - open.1).abs() < 25, "open ground is evenly lit, without stripes: {open:?}");
    assert!(under.0 < open.0 * 3 / 4, "under the roof it is darker: {under:?} against {open:?}");
    assert!((under.1 - open.1).abs() < 5, "beside the roof nothing changes");
}

/// A lamp in the middle of a room, and something in front of each wall.
#[test]
fn lamps_throw_shadows_to_all_sides() {
    let see = |shadows: bool, from: f32, hills: bool| {
        let kinds = format!(
            r##""wall": {{ "shape": "box 6 1 6", "color": "#cccccc", "body": "fixed" }}, "side": {{ "shape": "box 1 6 6", "color": "#cccccc", "body": "fixed" }},
            "back": {{ "shape": "box 6 6 1", "color": "#cccccc", "body": "fixed" }}, "small": {{ "shape": "box .6 .6 .6", "body": "fixed" }},
            "far": {{ "shape": "{}", "body": "fixed" }},
            "lamp": {{ "shape": "box .1 .1 .1", "color": "#ffffff", "light": 8, "shadows": {shadows}, "body": "none" }}"##,
            if hills { "hills 40 2 40 3" } else { "box 9 1 9" }
        );
        let z = -from.signum();
        let things = format!(
            r#"{{ "kind": "lamp", "at": [0, 0, 0] }}, {{ "kind": "wall", "at": [0, 3.5, 0] }}, {{ "kind": "wall", "at": [0, -3.5, 0] }},
            {{ "kind": "side", "at": [3.5, 0, 0] }}, {{ "kind": "side", "at": [-3.5, 0, 0] }}, {{ "kind": "back", "at": [0, 0, {}] }},
            {{ "kind": "small", "at": [1.5, 0, 0] }}, {{ "kind": "small", "at": [-1.5, 0, 0] }}, {{ "kind": "small", "at": [0, 1.5, 0] }},
            {{ "kind": "small", "at": [0, -1.5, 0] }}, {{ "kind": "small", "at": [0.75, 0.75, {}] }}, {{ "kind": "far", "at": [0, -60, 0] }}"#,
            3.5 * z,
            1.5 * z
        );
        let mut g = (*game(r##", "sky": "#000000", "sunlight": "#000000""##, &kinds, &things, "")).clone();
        g.look.camera = Some([0.0, 0.0, from]);
        look(&Rc::new(g), &Extra::default())
    };
    for (from, hills) in [(10.0, false), (-10.0, false), (10.0, true)] {
        let (Some(open), Some(shady)) = (see(false, from, hills), see(true, from, hills)) else { return };
        let right = if from > 0.0 { 0.5 + 0.0785 } else { 0.5 - 0.0785 };
        for (x, y) in [(0.704, 0.5), (0.296, 0.5), (0.5, 0.862), (0.5, 0.138), (right, 0.361)] {
            let (open, shady) = (open.light(x, y), shady.light(x, y));
            assert!(open > 100 && shady < open / 2, "from {from}, hills {hills}, at {x} {y}: {open} {shady}");
        }
        // Between them the light comes through, also where two sides of the lamp meet.
        for (x, y) in [(0.42, 0.64), (0.58, 0.64), (0.5, 0.61), (0.66, 0.74), (0.34, 0.3)] {
            let (open, shady) = (open.light(x, y), shady.light(x, y));
            assert!((open - shady).abs() < 12, "from {from}, hills {hills}, at {x} {y}: {open} {shady}");
        }
    }
}

/// Seen from the front and from behind, before and after it was moved.
#[test]
fn cloth_and_jelly_are_drawn_where_their_points_are() {
    let kinds = r##""it": { "shape": "cloth 3 3", "color": "#ff0000", "body": "soft", "pins": "top" }, "jelly": { "shape": "box 2 2 2", "color": "#00ff00", "body": "soft" },
        "ball": { "shape": "sphere 1", "color": "#00ff00", "body": "soft" }, "floor": { "shape": "box 20 1 20", "color": "#0000ff", "body": "fixed" }"##;
    for (from, kind) in [(10.0, "it"), (-10.0, "it"), (10.0, "jelly"), (10.0, "ball")] {
        let things = format!(r#"{{ "kind": "{kind}", "at": [-3, 1, 0] }}, {{ "kind": "floor", "at": [0, -2.5, 0] }}"#);
        let mut g = (*game(r##", "sky": "#0000ff""##, kinds, &things, "")).clone();
        g.look.camera = Some([0.0, 0.0, from]);
        let game = Rc::new(g);
        let Ok(mut r) = pollster::block_on(Renderer::offscreen(&game)) else { return };
        let sim = Sim::new(&game, 1, 0).unwrap();
        let mut see = |x: f32, y: f32| {
            r.draw(&game, &sim.world(), SIZE, &Extra::default());
            let [r, g, b] = Picture(r.pixels().unwrap()).at(0.5 + x * from.signum() / 14.7, 0.5 - y / 8.3);
            let (own, other) = if kind == "it" { (r, g) } else { (g, r) };
            own > other + 60 && own > b
        };
        assert!(see(-3.0, 1.0) && !see(3.0, 1.0), "{kind} from {from} at the start");
        sim.shared.world.borrow_mut().things[1].at[0] = 3.0;
        for _ in 0..200 {
            sim.step(Keys::default()).unwrap();
        }
        // The cloth hangs on its pins, and the others lie on the floor.
        let y = if kind == "it" { 1.0 } else { -1.2 };
        assert!(see(3.0, y) && !see(-3.0, y) && !see(1.0, y), "{kind} from {from} at the end");
    }
}

#[test]
fn glow_light_and_fog_do_what_they_say() {
    let wall = |color: &str, extra: &str| {
        format!(
            r##""red": {{ "shape": "box 1 1 1", "color": "{color}", "body": "none" {extra} }}, "back": {{ "shape": "box 40 40 1", "color": "#606060", "body": "none" }}"##
        )
    };
    let things = r#"{ "kind": "red", "at": [0, 0, 0] }, { "kind": "back", "at": [0, 0, -1.5] }"#;
    let see = |look_: &str, color: &str, extra: &str| look(&game(look_, &wall(color, extra), things, ""), &Extra::default());
    let (Some(plain), Some(glow), Some(dark), Some(light), Some(fog)) = (
        see("", "#808080", ""),
        see("", "#808080", r#", "glow": 5"#),
        see("", "#ffffff", ""),
        see("", "#ffffff", r#", "light": 6"#),
        see(r##", "fog": 3, "sky": "#00ff00""##, "#808080", ""),
    ) else {
        return;
    };
    assert!(glow.light(0.5, 0.5) > plain.light(0.5, 0.5) + 100, "glowing things are brighter");
    assert!(glow.light(0.55, 0.5) > plain.light(0.55, 0.5) + 10, "and shine over their edge");
    assert!(light.light(0.6, 0.5) > dark.light(0.6, 0.5) + 20, "a light reaches the wall behind");
    let [r, g, b] = fog.at(0.1, 0.5);
    assert!(g > 200 && r < 60 && b < 60, "far things take the color of the sky: {r} {g} {b}");
}

#[test]
fn the_camera_has_film_and_a_focus() {
    let kinds = r##""back": { "shape": "box 40 40 1", "color": "#c04020", "body": "none" },
        "far": { "shape": "box 2 8 1", "color": "#ffffff", "body": "none" }"##;
    let things = r#"{ "kind": "back", "at": [0, 0, -1.5] }, { "kind": "far", "at": [0, 0, -0.5] }"#;
    let see = |look_: &str| look(&game(&format!(r#", "style": "real"{look_}"#), kinds, things, ""), &Extra::default());
    let Some(plain) = see("") else { return };
    let (gray, bright, blue) =
        (see(r#", "saturation": 0"#).unwrap(), see(r#", "exposure": 1.8"#).unwrap(), see(r##", "tint": "#4040ff""##).unwrap());
    let [r, g, b] = plain.at(0.1, 0.5);
    assert!(r > g + 30 && r > b + 30, "red: {r} {g} {b}");
    let [r2, g2, b2] = gray.at(0.1, 0.5);
    assert!((r2 - g2).abs() < 12 && (g2 - b2).abs() < 12, "gray: {r2} {g2} {b2}");
    assert!(bright.light(0.1, 0.5) > plain.light(0.1, 0.5) + 10, "brighter");
    assert!(blue.at(0.1, 0.5)[0] < r - 30, "less red behind blue glass");
    // Everything is further away than where the camera is sharp, so the edge of the white box gets wider.
    let steps = |p: &Picture| {
        let row: Vec<i32> = (0..400).map(|i| p.light(0.3 + i as f32 / 1000.0, 0.5)).collect();
        row.windows(2).map(|w| (w[0] - w[1]).abs()).max().unwrap()
    };
    let soft = see(r#", "focus": 0.5"#).unwrap();
    assert!(steps(&soft) * 2 < steps(&plain), "{} against {}", steps(&soft), steps(&plain));

    // Rules change it too, and when a focus has faded back to 0 the picture is the same as if there had been none.
    let after = |rules: &str, ticks: usize| {
        let json = format!(
            r#"{{ "smolengine": 1, "name": "T", "look": {{ "camera": [0, 0, 10], "follow": "aim", "style": "real" }}, "game": {{ "step": 0 }},
                "kinds": {{ "aim": {{ "body": "none" }}, {kinds} }}, "levels": {{ "a": [ {{ "kind": "aim", "at": [0, 0, 0] }}, {things} ] }} }}"#
        );
        let game = Rc::new(Game::parse(&json, rules).unwrap_or_else(|e| panic!("{e:?}")));
        let sim = Sim::new(&game, 1, 0).unwrap();
        (0..ticks).for_each(|_| sim.step(Keys::default()).unwrap());
        let mut r = pollster::block_on(Renderer::offscreen(&game)).unwrap();
        r.draw(&game, &sim.world(), SIZE, &Extra::default());
        Picture(r.pixels().unwrap())
    };
    let rules = r#"fn aim_tick(g, me) { g.step += 1;
        if g.step == 1 { look("focus", 0.5); look("saturation", 0); }
        if g.step == 10 { look("focus", 0, 0.2); look("saturation", 1, 0.2); } }"#;
    let (changed, back, never) = (after(rules, 5), after(rules, 40), after("", 40));
    let [r, _, b] = changed.at(0.1, 0.5);
    assert!((r - b).abs() < 12 && steps(&changed) * 2 < steps(&never), "gray and blurred: {r} {b} {}", steps(&changed));
    assert!(back.0 == never.0, "the same picture as without");
}

#[test]
fn what_one_can_see_through_does_not_show_its_own_insides() {
    let see = |inside: &str| {
        let ghost = format!(
            r##""ghost": {{ "shape": "box 2 2 2", "color": "#ff0000", "glow": 0.5, "opacity": 0.5, "body": "none", "parts": [
                {inside} {{ "shape": "box 2 2 2" }}] }}"##
        );
        look(&game(r##", "sky": "#0000ff""##, &ghost, r#"{ "kind": "ghost", "at": [0, 0, 0] }"#, ""), &Extra::default())
    };
    let (Some(one), Some(two)) = (see(""), see(r#"{ "shape": "box 1 1 1" },"#)) else { return };
    let ([r, _, b], [r2, _, b2]) = (one.at(0.5, 0.5), two.at(0.5, 0.5));
    assert!(b > 60 && r > 60, "the sky shows through: {r} {b}");
    assert!((r - r2).abs() < 4 && (b - b2).abs() < 4, "a part inside shows: {r} {b} against {r2} {b2}");
}

#[test]
fn the_hud_labels_and_mistakes_are_drawn() {
    let blank = game(r##", "sky": "#000000""##, BOX, r#"{ "kind": "red", "at": [0, 0, 0] }"#, "");
    let score = game(
        r##", "sky": "#000000""##,
        BOX,
        r#"{ "kind": "red", "at": [0, 0, 0] }"#,
        r#"{ "text": "{score}{score}{score}", "at": "top left" }"#,
    );
    let white = |p: &Picture, x: [f32; 2], y: [f32; 2]| {
        let spots = (0..60)
            .flat_map(|i| (0..60).map(move |k| (x[0] + (x[1] - x[0]) * i as f32 / 60.0, y[0] + (y[1] - y[0]) * k as f32 / 60.0)));
        spots.filter(|(x, y)| p.light(*x, *y) > 600).count()
    };
    let extra = Extra { labels: true, caption: "tick 1".into(), ..Extra::default() };
    let alarm = Extra { alarm: "broken ".repeat(30), ..Extra::default() };
    let (Some(a), Some(b), Some(c), Some(d)) =
        (look(&blank, &Extra::default()), look(&score, &Extra::default()), look(&blank, &extra), look(&blank, &alarm))
    else {
        return;
    };
    let corner = ([0.0, 0.2], [0.0, 0.2]);
    assert!(white(&a, corner.0, corner.1) == 0 && white(&b, corner.0, corner.1) > 50, "the score is at the top left");
    assert!(white(&c, [0.0, 0.2], [0.8, 1.0]) > 50, "the caption is at the bottom left");
    let above = ([0.42, 0.55], [0.24, 0.35]);
    assert!(white(&a, above.0, above.1) == 0 && white(&c, above.0, above.1) > 10, "a name is above the box");
    let [r, g, _] = d.at(0.001, 0.02);
    assert!(r > 60 && g < 30, "a mistake is on red");
}

/// Looking must not change anything, or a film would show another game than the one that was played.
#[test]
fn filming_changes_nothing() {
    let read = |f: &str| std::fs::read_to_string(format!("{}/games/starter/{f}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let game = Rc::new(Game::parse(&read("game.json"), &read("game.rhai")).unwrap());
    let one = Play::parse("win", &read("plays/win.json")).unwrap();
    let before = play(&game, &one).unwrap();
    let filmed = match film(&game, &one, &before, &Film::default()) {
        Err(e) if cfg!(target_os = "macos") => panic!("{e}"),
        filmed => filmed,
    };
    if let Ok((png, ticks)) = filmed {
        assert_eq!((ticks.len(), ticks[0], ticks[5]), (6, 0, before.ticks));
        assert!(png.starts_with(b"\x89PNG") && png.len() > 10_000);
        // Late and repeated ticks are not an error.
        let few = film(&game, &one, &before, &Film { at: vec![9999, 10, 10], labels: true, ..Film::default() }).unwrap();
        assert_eq!(few.1, [10, before.ticks]);
    }
    assert_eq!(play(&game, &one).unwrap().hash, before.hash);
}

/// The budget in `game.json` is checked without drawing, so it must count what is really drawn.
#[test]
fn the_budget_counts_what_is_drawn() {
    let kinds = format!(r##"{BOX}, "ball": {{ "shape": "sphere 1", "body": "none" }}"##);
    let g = game(
        "",
        &kinds,
        r#"{ "kind": "red", "at": [0, 0, 0] }, { "kind": "red", "at": [2, 0, 0] }, { "kind": "ball", "at": [1, 0, 0] }"#,
        "",
    );
    let Ok(mut r) = pollster::block_on(Renderer::offscreen(&g)) else { return };
    r.draw(&g, &Sim::new(&g, 1, 0).unwrap().world(), SIZE, &Extra::default());
    let said = play(&g, &Play { ticks: Some(1), ..Play::default() }).unwrap();
    assert_eq!((r.draws, r.triangles), (said.draws, said.triangles));
}

const FLAT: &str = r##""floor": { "shape": "box 400 1 400", "color": "#ffffff", "rough": 1, "body": "fixed" }"##;

#[test]
fn small_things_keep_their_shadow_from_far_away() {
    // 100 away, looking down, with the sun from the left. Without a box the same spot is in the sun.
    let kinds = format!(r##"{FLAT}, "box": {{ "shape": "box 8 .6 8", "body": "fixed" }}"##);
    let show = |things: &str| {
        let g = game("", &kinds, &format!(r#"{{ "kind": "floor", "at": [0, -0.5, 0] }} {things}"#), "");
        let mut g = Rc::unwrap_or_clone(g);
        (g.look.camera, g.look.sun) = (Some([0.0, 100.0, 1.0]), [-3.0, 1.0, 0.0]);
        look(&Rc::new(g), &Extra::default())
    };
    let (Some(with), Some(without)) = (show(r#", { "kind": "box", "at": [0, 0.3, 0] }"#), show("")) else { return };
    // The view is 147 wide. The shadow goes from x = 4 to 5.8, and its end is soft.
    let x = 0.5 + 4.4 / 147.0;
    assert!(with.light(x, 0.5) * 10 < without.light(x, 0.5) * 9, "{} {}", with.light(x, 0.5), without.light(x, 0.5));
}

#[test]
fn a_level_without_anyone_to_follow_is_shown_whole() {
    for camera in ["", r#""camera": [0, 1, 1],"#] {
        let json = format!(
            r##"{{ "smolengine": 1, "name": "T", "look": {{ {camera} "sky": "#0000ff" }}, "kinds": {{
                "big": {{ "shape": "box 100 60 100", "color": "#ff0000", "body": "fixed" }} }},
                "levels": {{ "a": [ {{ "kind": "big", "at": [0, 0, 0] }} ] }} }}"##
        );
        let Some(p) = look(&Rc::new(Game::parse(&json, "").unwrap()), &Extra::default()) else { return };
        let [r, _, b] = p.at(0.5, 0.5);
        assert!(r > b, "the box is in the middle: {r} {b}");
        for (x, y) in [(0.01, 0.5), (0.99, 0.5), (0.5, 0.01), (0.5, 0.99)] {
            let [r, _, b] = p.at(x, y);
            assert!(b > r, "there is sky around it at {x} {y}: {r} {b}");
        }
    }
}

#[test]
fn labels_reach_behind_the_camera_and_can_be_many() {
    let labels = Extra { labels: true, ..Extra::default() };
    // The camera is above the floor, so half of the floor is behind it.
    let floor = game("", FLAT, r#"{ "kind": "floor", "at": [0, -3, 0] }"#, "");
    let (Some(with), Some(without)) = (look(&floor, &labels), look(&floor, &Extra::default())) else { return };
    let changed = with.0.iter().zip(&without.0).filter(|(a, b)| a != b).count();
    assert!(changed > 400, "the floor has a name and a box: {changed}");

    let name = "m".repeat(40);
    let many: Vec<String> = (0..9000).map(|i| format!(r#"{{ "kind": "{name}", "at": [{}, 0, 0] }}"#, i % 7 - 3)).collect();
    let many = game("", &format!(r#""{name}": {{ "shape": "box 1 1 1", "body": "none" }}"#), &many.join(","), "");
    assert!(look(&many, &labels).is_some());
}

#[test]
fn an_upright_screen_shows_the_sides_too() {
    let sides = r#"{ "kind": "red", "at": [-3, 0, 0] }, { "kind": "red", "at": [3, 0, 0] }"#;
    let g = game(r##", "sky": "#0000ff""##, BOX, sides, "");
    let Ok(mut r) = pollster::block_on(Renderer::offscreen(&g)) else { return };
    r.draw(&g, &Sim::new(&g, 1, 0).unwrap().world(), (180, 320), &Extra::default());
    let p = r.pixels().unwrap();
    // The view is 8.3 wide here, as it is high on other screens.
    let red = |x: f32| p[(160 * 180 + ((0.5 + x / 8.3) * 180.0) as usize) * 4] > 100;
    assert_eq!([-3.0, 0.0, 3.0].map(red), [true, false, true]);
}

#[test]
fn a_caption_does_not_cover_the_text_of_the_game() {
    // The game's text is all blocks of white at the bottom left, and the caption is empty dark space.
    let g = game("", BOX, r#"{ "kind": "red", "at": [90, 0, 0] }"#, r#"{ "text": "MMMMMM", "at": "bottom left" }"#);
    let white = |p: &Picture| p.0.chunks(4).filter(|c| c[..3] == [255, 255, 255]).count();
    let caption = Extra { caption: "      ".into(), ..Extra::default() };
    let (Some(with), Some(without)) = (look(&g, &caption), look(&g, &Extra::default())) else { return };
    assert!(white(&without) > 60 && white(&with) == white(&without), "{} {}", white(&with), white(&without));
}

#[test]
fn effects_bars_and_buttons_are_drawn() {
    use smolengine::render::button_at;
    // What is seen some ticks after this rule ran once.
    let see = |rule: &str, ticks: u32, after: u32| {
        let mut g = Rc::unwrap_or_clone(game(r##", "sky": "#000000""##, BOX, r#"{ "kind": "red", "at": [0, 0, 0] }"#, ""));
        g.rules = format!("fn red_tick(g, me) {{ if tick() == 0 {{ {rule} }} }}");
        let g = Rc::new(g);
        let sim = Sim::new(&g, 1, 0).unwrap();
        (0..ticks).for_each(|_| sim.step(Keys::default()).unwrap());
        let mut r = pollster::block_on(Renderer::offscreen(&g)).ok()?;
        r.draw(&g, &sim.world(), SIZE, &Extra { after, ..Extra::default() });
        Some(r.pixels().unwrap())
    };
    let Some(plain) = see("g.score = 7;", 3, 0) else { return };
    let Some(won) = see("win();", 1, 0) else { return };
    let differ = |p: Option<Vec<u8>>, from: &[u8]| p.unwrap().chunks(4).zip(from.chunks(4)).filter(|(a, b)| a != b).count();
    let changed = |p| differ(p, &plain);
    assert!(changed(Some(won.clone())) > 20_000, "the end is seen");
    let said = see("g.score = 7; win(\"{score} left\");", 1, 0).unwrap();
    assert_eq!(differ(see("g.score = 7; win(\"7 left\");", 1, 0), &said), 0, "the end text can name fields of the game");
    assert_eq!(changed(see("g.score = 7;", 9, 0)), 0);
    // Sparks begin inside the box and need a moment to come out.
    for (rule, soon) in [("burst(me);", 25), ("flash(me);", 3), ("squash(me, 0.5);", 3), ("shake(1);", 3)] {
        assert!(changed(see(rule, soon, 0)) > 100, "{rule} is seen");
        assert_eq!(changed(see(rule, 100, 0)), 0, "{rule} ends");
        // The world stands still once the game is won, but its effects go on and end.
        assert!(differ(see(&format!("{rule} win();"), 1, soon), &won) > 100, "{rule} is seen after the end");
        assert_eq!(differ(see(&format!("{rule} win();"), 1, 100), &won), 0, "{rule} ends after the end");
    }

    let bar = r#"{ "text": "hp", "bar": "score", "of": 14, "at": "top left" }"#;
    let g = game(r##", "sky": "#000000""##, BOX, r#"{ "kind": "red", "at": [90, 0, 0] }"#, bar);
    let Some(p) = look(&g, &Extra::default()) else { return };
    // The bar begins after the edge, two spaces and two letters, and is 62 long, half of it full.
    let spot = |dots: f32| p.light((dots * 1.4) / SIZE.0 as f32, (11.0 * 1.4) / SIZE.1 as f32);
    assert!(spot(26.0 + 20.0) > 700 && spot(26.0 + 45.0) < 200, "{} {}", spot(46.0), spot(71.0));

    let mut g = Rc::unwrap_or_clone(g);
    g.controls = vec![("jump".into(), vec!["Space".into()])];
    (g.hud[0].bar, g.hud[0].button, g.hud[0].at) = (None, Some(0), "bottom right".into());
    let sim = Sim::new(&Rc::new(g.clone()), 1, 0).unwrap();
    let hit = |x, y| button_at(&g, &sim.world(), SIZE, (x, y));
    assert_eq!((hit(300.0, 155.0), hit(10.0, 10.0), hit(160.0, 90.0)), (Some(0), None, None));
}

/// What rules do to a thing of two parts, the left one red in itself, the right one as the thing is.
#[test]
fn parts_and_what_rules_change_are_drawn() {
    let kind = r##""red": { "body": "none", "color": "#00ff00", "parts": [
        { "shape": "box 2 2 2", "at": [-3, 0, 0], "color": "#ff0000", "glow": 0 }, { "shape": "box 1 1 1", "at": [2.5, 0, 0], "copies": 2, "step": [1, 0, 0] },
        { "shape": "ring 4 .8", "turn": [90, 0, 0], "color": "#ffffff" } ] }"##;
    let see = |rule: &str| {
        let mut g = Rc::unwrap_or_clone(game(r##", "sky": "#000000""##, kind, r#"{ "kind": "red", "at": [0, 0, 0] }"#, ""));
        g.rules = format!("fn red_start(g, me) {{ {rule} }}");
        let g = Rc::new(g);
        let sim = Sim::new(&g, 1, 0).unwrap();
        sim.step(Keys::default()).unwrap();
        let mut r = pollster::block_on(Renderer::offscreen(&g)).ok()?;
        r.draw(&g, &sim.world(), SIZE, &Extra { after: 60, ..Extra::default() });
        Some(Picture(r.pixels().unwrap()))
    };
    // Left part, right part, and the ring above and below. The view is 14.7 wide and 8.3 high.
    let spots = |rule: &str| {
        see(rule).map(|p| [(-3.0, 0.0), (3.0, 0.0), (0.3, 4.0), (-0.3, -4.0)].map(|(x, y)| p.at(0.5 + x / 14.7, 0.5 - y / 8.3)))
    };
    let is = |[r, g, b]: [i32; 3]| [r > 100, g > 100, b > 100];
    let Some(plain) = spots("") else { return };
    assert_eq!(plain.map(is), [[true, false, false], [false, true, false], [true; 3], [true; 3]], "{plain:?}");
    let blue = spots("me.color = \"#0000ff\";").unwrap();
    assert_eq!(
        blue.map(is)[..2],
        [[true, false, false], [false, false, true]],
        "only the part without a color follows: {blue:?}"
    );
    let lit = spots("me.glow = 3;").unwrap();
    assert!(lit[1][0] > plain[1][0] + 80 && lit[0][1] < plain[0][1] + 60, "only the part without a glow follows: {lit:?}");
    let half = spots("me.opacity = 0.5; me.glow = 0;").unwrap();
    assert!((30..plain[0][0] - 20).contains(&half[0][0]), "one sees through it: {half:?}");
    assert_eq!(spots("me.arc = 0.25;").unwrap().map(is)[2..], [[true; 3], [false; 3]], "a quarter of the ring");
    assert_eq!(spots("me.size = 0;").unwrap().map(is), [[false; 3]; 4]);
    let sky = spots("me.size = 0; look(\"sky\", \"#ff0000\", 0.5);").unwrap();
    assert_eq!(is(sky[0]), [true, false, false], "{sky:?}");
}

#[test]
fn the_long_view_has_forests_valley_fog_and_stars() {
    let see = |look_: &str, kinds: &str, things: &str| {
        let look_ = format!(r#", "style": "real", {look_}"#);
        look(&game(&look_, kinds, things, ""), &Extra::default())
    };
    let land = |size: &str| format!(r##""land": {{ "shape": "hills {size}", "color": "#306030", "body": "fixed" }}"##);
    // Plants are only drawn up to 920 away, and this is some 2000 away.
    let wide = land("8000 1 8000 3") + r##", "plant": { "shape": "cone 2 8", "color": "#ff0000", "body": "none" }"##;
    let (flat, plants) = (r#"{ "kind": "land", "at": [0, -60, 0] }"#, r#"{ "kind": "plant", "scatter": 300000, "apart": 4 }"#);
    let Some(bare) = see(r#""fog": 0"#, &wide, flat) else { return };
    let forest = see(r#""fog": 0"#, &wide, &format!("{flat}, {plants}")).unwrap();
    let red = |p: &Picture, y: f32| p.at(0.5, y)[0] - p.at(0.5, y)[1];
    assert!(red(&bare, 0.53) < 0 && red(&forest, 0.53) > 30, "{:?} {:?}", bare.at(0.5, 0.53), forest.at(0.5, 0.53));

    // A high wall stands in the fog, and its top does not.
    let kinds =
        land("2000 100 2000 3 0 0 400") + r##", "wall": { "shape": "box 300 260 1", "color": "#ff0000", "body": "none" }"##;
    let things = r#"{ "kind": "land", "at": [0, 37, 0] }, { "kind": "wall", "at": [0, 0, -300] }"#;
    let p = see(r#""fog": 600"#, &kinds, things).unwrap();
    assert!(red(&p, 0.1) > red(&p, 0.48) + 30, "{:?} {:?}", p.at(0.5, 0.1), p.at(0.5, 0.48));

    // Toy hills have the same fog everywhere.
    let p = look(&game(r#", "fog": 600"#, &kinds, things, ""), &Extra::default()).unwrap();
    assert!(red(&p, 0.1) < red(&p, 0.48) + 15, "{:?} {:?}", p.at(0.5, 0.1), p.at(0.5, 0.48));

    let sky = |color: &str| {
        let p = see(&format!(r#""sky": "{color}", "sunlight": "{}""#, "#101020"), BOX, r#"{ "kind": "red", "at": [0, -3, 0] }"#);
        let p = p.unwrap();
        let bright = |x: u32, y: u32| p.light(x as f32 / 320.9, y as f32 / 180.9);
        (1..320).flat_map(|x| (1..60).map(move |y| (x, y))).filter(|(x, y)| bright(*x, *y) > bright(x - 1, y + 2) + 60).count()
    };
    assert!(sky("#040814") > 20 && sky("#6fa3d8") == 0, "{} {}", sky("#040814"), sky("#6fa3d8"));
}

#[test]
fn the_real_style_looks_like_a_film() {
    let wall = |glow: f32| {
        format!(
            r##""red": {{ "shape": "box 1 1 1", "color": "#ffffff", "glow": {glow}, "body": "none" }}, "back": {{ "shape": "box 40 40 1", "color": "#606060", "body": "none" }}"##
        )
    };
    let things = r#"{ "kind": "red", "at": [0, 0, 0] }, { "kind": "back", "at": [0, 0, -1.5] }"#;
    let see = |look_: &str, glow| look(&game(look_, &wall(glow), things, ""), &Extra::default());
    let (Some(toy), Some(dull), Some(bright)) =
        (see("", 0.0), see(r#", "style": "real""#, 0.0), see(r#", "style": "real""#, 5.0))
    else {
        return;
    };
    let fades = |p: &Picture| (p.light(0.5, 0.1) - p.light(0.02, 0.03)).abs();
    assert!(fades(&dull) > 2 * fades(&toy) + 8, "its corners are darker: {} {}", fades(&toy), fades(&dull));
    assert!(bright.light(0.6, 0.5) > dull.light(0.6, 0.5) + 30, "what glows has a wide halo");
}

#[test]
fn smoke_is_soft_where_it_meets_a_wall() {
    let kinds = r##""red": { "emits": "dust 4 #ff0000", "body": "none" }, "wall": { "shape": "box 40 40 1", "color": "#606060", "body": "none" }"##;
    // So near that all of it that is in front of the wall is close to it.
    let see = |look_: &str| {
        look(
            &game(look_, kinds, r#"{ "kind": "red", "at": [0, 0, 0.4] }, { "kind": "wall", "at": [0, 0, -0.5] }"#, ""),
            &Extra::default(),
        )
    };
    let (Some(toy), Some(real)) = (see(""), see(r#", "style": "real""#)) else { return };
    let red = |p: &Picture| (40..60).map(|x| p.at(x as f32 / 100.0, 0.5)).map(|c| c[0] - c[1]).sum::<i32>() / 20;
    assert!(red(&real) + 5 < red(&toy), "{} {}", red(&toy), red(&real));
}

/// Every movement has a field with its name, also when the name would end a text in a rule.
#[test]
fn a_model_is_shown_with_all_its_movements() {
    let model = include_bytes!("../games/stroll/assets/figure.glb").to_vec();
    let (png, said) = match movements(&model, None) {
        Err(e) if e[0].contains("graphics") => return eprintln!("skipped: {e:?}"),
        other => other.unwrap(),
    };
    assert!(said.lines().count() == 12 && said.contains("Wave, 1.8 s\n"), "{said}");
    let read = |png: &[u8]| {
        let mut r = png::Decoder::new(std::io::Cursor::new(png.to_vec())).read_info().unwrap();
        let mut out = vec![0; r.output_buffer_size().unwrap()];
        let info = r.next_frame(&mut out).unwrap();
        (info.width as usize, info.height as usize, out)
    };
    let (wide, high, all) = read(&png);
    assert_eq!((wide, high), (1440, 1080));
    // The one that lies at the end of "Fall" leaves the place empty where one that stands has its head.
    let differ = |a: [usize; 2], b: [usize; 2]| {
        let at = |[column, row]: [usize; 2], x: usize, y: usize| ((row * 270 + y) * wide + column * 480 + x) * 3;
        (40..200)
            .flat_map(|y| (330..460).map(move |x| (x, y)))
            .filter(|(x, y)| all[at(a, *x, *y)].abs_diff(all[at(b, *x, *y)]) > 40)
            .count()
    };
    assert!(differ([0, 0], [2, 1]) > 300 && differ([0, 0], [1, 0]) > 50, "{} {}", differ([0, 0], [2, 1]), differ([0, 0], [1, 0]));
    let mut odd = model.clone();
    let name = odd.windows(6).position(|w| w == b"\"Wave\"").unwrap();
    odd[name + 1..name + 5].copy_from_slice(br#"W\"e"#);
    assert!(movements(&odd, None).unwrap().1.contains("We, 1.8 s"));
    assert!(movements(b"nothing", None).unwrap_err()[0].contains(".glb"));
}

/// While the time stands still, the thing under the pointer has a frame and a name, and nothing else has.
#[test]
fn a_thing_under_the_pointer_gets_a_frame() {
    let json = r##"{ "smolengine": 1, "name": "T", "look": { "camera": [0, 0, 10] }, "kinds": { "one": { "shape": "box 2 2 2", "body": "fixed" },
        "air": { "shape": "box 2 2 2", "body": "trigger", "color": "#ff0000" } },
        "levels": { "a": [{ "kind": "one", "at": [-3, 0, 0] }, { "kind": "air", "at": [3, 0, 0] }] } }"##;
    let game = Rc::new(Game::parse(json, "").unwrap());
    let sim = Sim::new(&game, 1, 0).unwrap();
    let w = sim.world();
    let size = (640, 360);
    let at = |x: f32| smolengine::picture::thing_at(&game, &sim.shared.shapes, &w, (0, None), ((x, 180.0), size));
    assert_eq!([at(190.0), at(320.0), at(450.0)], [Some(0), None, Some(1)]);
    let mut r = match pollster::block_on(Renderer::offscreen(&game)) {
        Ok(r) => r,
        Err(e) if cfg!(target_os = "macos") => panic!("{e}"),
        Err(_) => return,
    };
    let mut see = |marked| {
        r.draw(&game, &w, size, &Extra { marked, ..Extra::default() });
        r.pixels().unwrap()
    };
    let (plain, left, right) = (see(None), see(Some(0)), see(Some(1)));
    // How many pixels are new on each side.
    let new = |all: &[u8]| {
        let differ = |i: &usize| plain[i * 4..i * 4 + 3] != all[i * 4..i * 4 + 3];
        let (a, b): (Vec<usize>, Vec<usize>) = (0..640 * 360).filter(differ).partition(|i| i % 640 < 320);
        [a.len(), b.len()]
    };
    assert!(new(&left)[0] > 300 && new(&left)[1] == 0, "{:?}", new(&left));
    assert!(new(&right)[1] > 300 && new(&right)[0] == 0, "{:?}", new(&right));
}

/// Each of them lights its own part of a wall, in its own color.
#[test]
fn many_lamps_shine_at_once() {
    let kinds = r##""red": { "body": "none", "color": "#ff0000", "light": 1.6 }, "blue": { "body": "none", "color": "#0000ff", "light": 1.6 },
        "back": { "shape": "box 40 40 1", "color": "#ffffff", "body": "none" }"##;
    let lamp = |i: i32| {
        let kind = if (i % 12 + i / 12) % 2 == 0 { "red" } else { "blue" };
        format!(r#"{{ "kind": "{kind}", "at": [{}, {}, 0.6] }}, "#, f64::from(i % 12) * 1.2 - 6.6, f64::from(i / 12) * 1.2 - 3.0)
    };
    let things = (0..72).map(lamp).collect::<String>() + r#"{ "kind": "back", "at": [0, 0, -0.5] }"#;
    for style in ["toy", "real"] {
        let look_ = format!(r##", "sky": "#000000", "sunlight": "#000000", "style": "{style}""##);
        let Some(p) = look(&game(&look_, kinds, &things, ""), &Extra::default()) else { return };
        for (x, y, is_red) in [(0, 0, true), (11, 0, false), (0, 5, false), (11, 5, true), (5, 2, false)] {
            let (x, y) = (x as f32 * 1.2 - 6.6, y as f32 * 1.2 - 3.0);
            let [r, _, b] = p.at(0.5 + x / 14.72, 0.5 - y / 8.28);
            assert!(r.max(b) > 120 && (r > b + 60) == is_red && (b > r + 60) != is_red, "{style}, at {x} {y}: {r} {b}");
        }
    }
}

/// It shines where the thing looks, each copy of its first glowing part for itself, and not to the sides.
#[test]
fn a_beam_is_a_cone() {
    let kinds = r##""car": { "body": "none", "color": "#ffffff", "light": 20, "beam": 20, "bright": 0.5, "parts": [
            { "shape": "sphere .05", "at": [-3, 0, 0], "glow": 1, "copies": 2, "step": [6, 0, 0] },
            { "shape": "sphere .05", "at": [0, 0, 0], "glow": 1 } ] },
        "back": { "shape": "box 40 40 1", "color": "#ffffff", "body": "none" }"##;
    for style in ["toy", "real"] {
        let look_ = format!(r##", "sky": "#000000", "sunlight": "#000000", "style": "{style}""##);
        // Turned around, so that it looks at the wall.
        let things = r#"{ "kind": "car", "at": [0, 0, 5], "turn": 180 }, { "kind": "back", "at": [0, 0, -0.5] }"#;
        let Some(p) = look(&game(&look_, kinds, things, ""), &Extra::default()) else { return };
        let at = |x: f32, y: f32| p.at(0.5 + x / 14.72, 0.5 - y / 8.28).into_iter().max().unwrap();
        for x in [-3.0, 3.0] {
            assert!(at(x, 0.3) > 120, "{style}: the middle of the light at {x} is dark: {}", at(x, 0.3));
            assert!(at(x, 1.6) < 30 && at(x, -1.6) < 30, "{style}: it is too wide at {x}");
        }
        assert!(at(0.0, 1.0) < 30, "{style}: the other parts that glow do not shine");
        let soft = at(3.0, 0.75);
        assert!(
            soft < at(3.0, 0.2) && soft > at(3.0, 1.2),
            "{style}: its edge is soft: {:?}",
            [0.0, 0.2, 0.5, 0.6, 0.7, 0.75, 0.8, 0.85, 0.9, 1.2].map(|y| at(3.0, y))
        );
    }
}

/// Blocks are not flat: near by, light from the left and from the right finds other sides of them. Far away they are calm.
#[test]
fn patterns_have_relief_near_by_and_are_calm_far_away() {
    for pattern in ["bricks", "cobbles", "planks", "tiles", "shingles"] {
        let see = |x: f32, far: f32| {
            let wall = format!(
                r##""wall": {{ "shape": "box 500 500 1", "color": "#999999", "pattern": "{pattern}", "body": "none" }}"##
            );
            let mut game = game(r#", "style": "real""#, &wall, &format!(r#"{{ "kind": "wall", "at": [0, 0, {far}] }}"#), "");
            Rc::get_mut(&mut game).unwrap().look.sun = [x, 1.0, 1.0];
            look(&game, &Extra::default())
        };
        let differ = |far: f32| -> Option<f32> {
            let (a, b) = (see(-3.0, far)?, see(3.0, far)?);
            let places = || (10..90).flat_map(|x| (10..90).map(move |y| (x as f32 / 100.0, y as f32 / 100.0)));
            let light = |p: &Picture, (x, y)| p.at(x, y)[1] as f32;
            // The whole wall may be a little brighter from one side.
            let mean = places().map(|p| light(&a, p) - light(&b, p)).sum::<f32>() / 6400.0;
            Some(places().map(|p| (light(&a, p) - light(&b, p) - mean).abs()).sum::<f32>() / 6400.0)
        };
        let (Some(near), Some(far)) = (differ(5.0), differ(-200.0)) else { return };
        assert!(near > 2.0 && far < near / 2.0, "{pattern}: {near} near by, {far} far away");
    }
}

/// Blue must stay far below green, also where it is much brighter than a screen can show.
#[test]
fn glowing_orange_is_not_pink() {
    for glow in [2, 6] {
        let kinds = format!(r##""hot": {{ "shape": "box 4 4 1", "body": "none", "color": "#ff5a10", "glow": {glow} }}"##);
        let hot = game(r#", "style": "real""#, &kinds, r#"{ "kind": "hot", "at": [0, 0, 0] }"#, "");
        let Some(hot) = look(&hot, &Extra::default()) else { return };
        let [red, green, blue] = hot.at(0.5, 0.5);
        assert!(red > 240 && green > 100 && blue < green - 60, "glow {glow}: {red} {green} {blue}");
    }
}

/// The ball stands in a room without windows, and turns to the wall behind the eye, which is not in the picture.
#[test]
fn a_mirror_in_a_room_shows_the_room() {
    let kinds = r##""slab": { "shape": "box 9 1 9", "color": "#ffffff", "body": "fixed" }, "side": { "shape": "box 1 9 9", "color": "#ffffff", "body": "fixed" },
        "green": { "shape": "box 9 9 1", "color": "#00ff00", "body": "fixed" }, "ball": { "shape": "sphere 1.5", "metal": 1, "rough": 0.05, "body": "fixed" },
        "lamp": { "shape": "sphere .1", "light": 14, "body": "none" }"##;
    let things = r#"{ "kind": "slab", "at": [0, -5, 0] }, { "kind": "slab", "at": [0, 5, 0] }, { "kind": "side", "at": [-5, 0, 0] }, { "kind": "side", "at": [5, 0, 0] },
        { "kind": "green", "at": [0, 0, -5] }, { "kind": "green", "at": [0, 0, 5] }, { "kind": "lamp", "at": [2, 3, 2] }, { "kind": "ball", "at": [0, 0, -2] }"#;
    let mut g = (*game(r##", "style": "real", "sky": "#000000", "sunlight": "#000000""##, kinds, things, "")).clone();
    g.look.camera = Some([0.0, 0.0, 4.0]);
    let Some(p) = look(&Rc::new(g), &Extra::default()) else { return };
    let [red, green, blue] = p.at(0.5, 0.5);
    assert!(green > 60 && green > red + 40 && green > blue + 40, "{red} {green} {blue}");
}
