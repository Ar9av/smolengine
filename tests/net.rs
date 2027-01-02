//! Two computers in one game: here two programs that talk over this computer's own network.
use smolengine::live::Live;
use smolengine::net::{PORT, host, join, play_along};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::rc::Rc;
use std::time::{Duration, Instant};

fn files(path: &str) -> Result<Vec<u8>, String> {
    Err(format!("no {path}"))
}

/// Lets time pass on the host as a window would, until the test is true.
fn wait(live: &mut Live, what: &str, done: impl Fn(&Live) -> bool) {
    let began = Instant::now();
    while !done(live) {
        assert!(began.elapsed() < Duration::from_secs(20), "waited too long for {what}: {}", live.mistake);
        live.advance(0.05);
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn connect_to_host() -> TcpStream {
    let began = Instant::now();
    loop {
        match TcpStream::connect(("127.0.0.1", PORT)) {
            Ok(s) => return s,
            Err(_) => assert!(began.elapsed() < Duration::from_secs(10)),
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// One test, because there is one port.
#[test]
fn two_computers_play_in_the_same_world() {
    let read = |f: &str| std::fs::read_to_string(format!("games/two-friends/{f}")).unwrap();
    let (json, rules) = (read("game.json"), read("game.rhai"));
    let connect = |f: &dyn Fn() -> Result<Live, Vec<String>>| {
        let began = Instant::now();
        loop {
            match f() {
                Err(e) if e[0].contains("cannot reach") && began.elapsed() < Duration::from_secs(10) => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                other => return other.unwrap(),
            }
        }
    };
    let start = || host(&json, &rules, None, 7, "", Rc::new(files), Vec::new(), |s| println!("host: {s}")).unwrap();

    // The second player presses `right` and moves the second friend. It has no files of the game.
    let guest = std::thread::spawn(move || {
        let mut live = connect(&|| join("127.0.0.1"));
        play_along(&mut live, "hold right 40s").unwrap();
        let w = live.sim.world();
        (w.tick, w.hash())
    });
    let mut live = start();
    live.key("D", true);
    // Ember stands on the plate, and moss goes through.
    wait(&mut live, "ember", |l| l.sim.world().things[3].at[0] > -2.4);
    live.key("D", false);
    wait(&mut live, "moss", |l| l.sim.world().things[4].at[0] > 3.0);
    // Moss only walks and stays at the step, so the gate closes, and the night ends for both.
    live.key("D", true);
    wait(&mut live, "the end", |l| l.sim.world().over.is_some());
    let mine = { (live.sim.world().tick, live.sim.world().hash()) };
    assert_eq!(guest.join().unwrap(), mine);
    // The other one has gone. That is no mistake after the end, and this one can start again alone.
    wait(&mut live, "going on alone", |l| l.link.is_none());
    assert_eq!((live.note.as_str(), live.mistake.as_str()), ("the other computer has left the game", ""));
    live.restart();
    live.advance(0.02);
    assert!(live.sim.world().over.is_none() && live.mistake.is_empty() && live.note.is_empty(), "{}", live.mistake);

    // The door is still open, so somebody else can come, and both begin anew.
    let guest = std::thread::spawn(move || {
        let mut live = connect(&|| join("127.0.0.1"));
        // Nobody else fits in.
        let said = join("127.0.0.1").err().unwrap().join("\n");
        assert!(said.contains("somebody else plays there"), "{said}");
        wait(&mut live, "some time", |l| l.sim.world().tick > 30);
    });
    wait(&mut live, "the next guest", |l| l.link.is_some());
    assert!(live.sim.world().tick < 10 && live.seed >= 1007, "{}", live.seed);
    wait(&mut live, "it to leave", |l| l.link.is_none());
    guest.join().unwrap();
    drop(live);

    // Starting again happens on both, and leaving in the middle is said.
    let guest = std::thread::spawn(move || {
        let mut live = connect(&|| join("127.0.0.1"));
        wait(&mut live, "some time", |l| l.sim.world().tick > 60);
        live.restart();
        wait(&mut live, "a new start", |l| l.sim.world().tick < 30);
        wait(&mut live, "some more time", |l| l.sim.world().tick > 70);
    });
    let mut live = start();
    wait(&mut live, "some time", |l| l.sim.world().tick > 60);
    wait(&mut live, "a new start", |l| l.sim.world().tick < 30);
    wait(&mut live, "the other to leave", |l| !l.mistake.is_empty());
    assert_eq!(live.mistake, "the other computer has left the game; F5 starts again alone");
    assert!(live.sim.world().tick > 60);
    guest.join().unwrap();
    live.restart();
    live.advance(0.02);
    assert!(live.mistake.is_empty() && live.sim.world().tick < 5, "{}", live.mistake);
    drop(live);

    // A network that fails without a word: the other one is there, but silent.
    let (go, wait_here) = std::sync::mpsc::channel::<()>();
    let guest = std::thread::spawn(move || {
        let live = connect(&|| join("127.0.0.1"));
        let _ = wait_here.recv();
        drop(live);
    });
    let mut live = start();
    wait(&mut live, "patience to end", |l| !l.mistake.is_empty());
    assert!(live.mistake.contains("nothing was heard"), "{}", live.mistake);
    go.send(()).unwrap();
    guest.join().unwrap();
    drop(live);

    // Letting go and pressing again between two ticks is a new press for both, also over the network. And when a rule fails,
    // this one can start again alone.
    let game = r#"{ "smolengine": 1, "name": "T", "controls": { "jump": "Space", "jump2": "Up" }, "game": { "a": 0, "b": 0, "best": 0 }, "saved": ["best", "b"],
        "kinds": { "one": { "body": "none" } }, "levels": { "l": [{ "kind": "one", "at": [0, 0, 0] }] } }"#;
    let rules = r#"fn one_tick(g, me) { if pressed("jump") { g.a += 1; } if pressed("jump2") { g.b += 1; }
        if g.a == 7 { let l = []; l[5]; } }"#;
    let knock = std::thread::spawn(move || {
        // Others knock first: one that leaves, and one that speaks something else.
        drop(connect_to_host());
        let mut s = connect_to_host();
        let _ = s.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n");
        let _ = s.read_to_end(&mut Vec::new());
        let mut live = connect(&|| join("127.0.0.1"));
        let _ = play_along(&mut live, "tap jump 0; tap jump 40; tap jump 60");
        assert!(live.saved().is_none(), "what the host has reached is not for the guest to keep");
        live.sim.world().game.clone()
    });
    let mut live = host(game, rules, None, 7, r#"{"best":5}"#, Rc::new(files), Vec::new(), |_| {}).unwrap();
    let count = |l: &Live, i: usize| l.sim.world().game[i].to_string();
    for n in 1..=6 {
        live.key("Space", false);
        live.key("Space", true);
        // The arrow belongs to the other player here.
        live.key("Up", n % 2 == 0);
        wait(&mut live, "the press", |l| count(l, 0) == n.to_string());
    }
    wait(&mut live, "the other presses", |l| count(l, 1) == "3");
    live.key("Space", false);
    live.key("Space", true);
    wait(&mut live, "the rule to fail", |l| !l.mistake.is_empty());
    assert!(live.link.is_none(), "the place is still taken");
    live.restart();
    live.advance(0.02);
    assert!(live.mistake.is_empty() && live.link.is_none() && count(&live, 0) == "0", "{}", live.mistake);
    assert_eq!(live.saved().unwrap(), r#"{"b":3,"best":5}"#);
    let theirs = knock.join().unwrap();
    assert_eq!([1, 2].map(|i| theirs[i].to_string()), ["3", "5"], "the guest begins with what the host had saved");
    drop(live);

    // Cloth in the wind, a mouse on each side, and a later night that only the host keeps.
    let read = |f: &str| std::fs::read_to_string(format!("games/moth-watch/{f}")).unwrap();
    let game = read("game.json").replace(r#""fire": ["#, r#""fire2": "F", "fire": ["#).replace(
        r#"{ "kind": "keeper", "at": [-1, 0.87, 2.6] }"#,
        r#"{ "kind": "keeper", "at": [-1, 0.87, 2.6] }, { "kind": "friend", "at": [3, 0.87, 3] }"#,
    );
    let game = game.replace(r#""spark": {"#, r#""friend": { "shape": "capsule .38 1.7", "body": "character" }, "spark": {"#);
    let more = r#"fn friend_tick(g, me) { aim(me, 2); if held("fire2") == 1 && every(0.3) { shoot(create("spark", me.x, 1.3, me.z), 20, 2); } }"#;
    let rules =
        read("game.rhai").replace(r#"other.kind != "keeper""#, r#"other.kind != "keeper" && other.kind != "friend""#) + more;
    let guest = std::thread::spawn(move || {
        let mut live = connect(&|| join("127.0.0.1"));
        let _ = play_along(&mut live, "aim moth; hold fire 0-60s");
        assert!(live.saved().is_none() && live.game.saved.len() == 1);
        let w = live.sim.world();
        (w.tick, w.hash(), w.game.clone())
    });
    let mut live = host(&game, &rules, None, 7, r#"{"night":3}"#, Rc::new(files), Vec::new(), |_| {}).unwrap();
    live.point((427.0, 180.0), (1280, 720));
    live.key("Mouse", true);
    wait(&mut live, "the night to end", |l| l.sim.world().over.is_some());
    {
        let (w, theirs) = (live.sim.world(), guest.join().unwrap());
        assert_eq!((w.tick, w.hash(), w.game.clone()), theirs);
        // Fields are sorted by name.
        assert!(w.over == Some(smolengine::sim::Over::Won), "{:?}", w.over);
        assert_eq!([3, 4].map(|i| w.game[i].to_string()), ["14", "4"], "need and night");
    }
    assert_eq!(live.saved().unwrap(), r#"{"night":4}"#);
    drop(live);

    // A computer that knows the greeting and then sends anything else is refused.
    let other = std::thread::spawn(|| {
        let mut s = connect_to_host();
        s.write_all(b"smolengine\n!!!!GET / HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let _ = s.read_to_end(&mut Vec::new());
    });
    let mut live = start();
    wait(&mut live, "a refusal", |l| !l.mistake.is_empty());
    assert!(live.mistake.contains("not from smolengine"), "{}", live.mistake);
    drop(live);
    other.join().unwrap();

    // A browser that is not one sends messages that say nothing, without an end. The game of the host goes on.
    let (go, wait_here) = std::sync::mpsc::channel::<()>();
    let flood = std::thread::spawn(move || {
        let mut s = connect_to_host();
        let _ = s.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n");
        let mut page = String::new();
        let _ = s.read_to_string(&mut page);
        assert!(page.contains("X-Frame-Options: DENY"), "{page}");
        let mut s = connect_to_host();
        write!(s, "GET /play HTTP/1.1\r\nHost: x:1\r\nOrigin: http://x:1\r\nSec-WebSocket-Key: a\r\n\r\n").unwrap();
        s.write_all(&b"\x82\x81\0\0\0\0!".repeat(4)).unwrap();
        while wait_here.try_recv().is_err() && s.write_all(&b"\x8a\x80\0\0\0\0".repeat(1000)).is_ok() {}
    });
    let mut live = start();
    // Without the limit it stands still for as long as the messages come. Slow computers in the cloud need more than a second.
    let began = Instant::now();
    for _ in 0..50 {
        live.advance(0.02);
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(began.elapsed() < Duration::from_secs(5) && live.link.is_some(), "{:?} {}", began.elapsed(), live.mistake);
    go.send(()).unwrap();
    drop(live);
    flood.join().unwrap();

    // And what is not a game is not opened.
    let fake = |says: &'static [u8]| {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let server = std::thread::spawn(move || {
            let mut s = listener.accept().unwrap().0;
            s.read_exact(&mut [0; 11]).unwrap();
            s.write_all(says).unwrap();
        });
        let said = join(&address).err().unwrap().join("\n");
        server.join().unwrap();
        said
    };
    let said = fake(b"220 mail ready\n");
    assert!(said.contains("is not smolengine"), "{said}");
    let said = fake(format!("{{\"version\":\"{}\",\"game\":9000000000}}\n", smolengine::link::version()).leak().as_bytes());
    assert!(said.contains("sends too much"), "{said}");
}

/// Waits for a browser, for a test by hand: `cargo test --test net browser -- --ignored --nocapture`, and then open the address.
/// It runs for 65 s without a window, and says how the world ends here.
#[test]
#[ignore]
fn a_browser_plays_along() {
    let read = |f: &str| std::fs::read(f).unwrap();
    let pages = ["index.html", "player.js", "shaders.bin", "engine.bin"].map(|f| (f, read(&format!("target/web/player/{f}"))));
    // Longer than the game of the folder, and random() decides something in every tick.
    let json = r##"{ "smolengine": 1, "name": "Two boxes", "controls": { "left": "A", "right": "D", "jump": "Space", "left2": "Left",
        "right2": "Right", "jump2": "Up" }, "game": { "sum": 0.0 }, "look": { "camera": [0, 6, 16] }, "kinds": {
        "floor": { "shape": "box 30 1 10", "body": "fixed", "color": "#446644" }, "ball": { "shape": "sphere 0.4", "body": "dynamic" },
        "one": { "shape": "capsule 0.4 1.6", "body": "character", "color": "#ff8844" },
        "two": { "shape": "capsule 0.4 1.6", "body": "character", "color": "#4488ff" } }, "levels": { "a": [
        { "kind": "floor", "at": [0, -0.5, 0] }, { "kind": "one", "at": [-3, 1, 0] }, { "kind": "two", "at": [3, 1, 0] } ] },
        "hud": [{ "at": "top left", "text": "{sum}" }] }"##;
    let rules = r#"fn one_tick(g, me) { me.vx = 5 * (held("right") - held("left")); jump(me, "jump", 1.5); g.sum += sin(me.x) * random();
        if tick() % 60 == 0 && count("ball") < 40 { create("ball", random() * 8 - 4, 8, random() * 4 - 2); }
        if tick() >= 3900 { win(); } }
    fn two_tick(g, me) { me.vx = 5 * (held("right2") - held("left2")); jump(me, "jump2", 1.5); g.sum += cos(me.x) * random(); }"#;
    let mut live = host(json, rules, None, 7, "", Rc::new(files), pages.into(), |s| println!("host: {s}")).unwrap();
    let (mut before, mut alone, mut said) = (Instant::now(), Instant::now(), false);
    loop {
        let now = Instant::now();
        live.advance((now - before).as_secs_f64());
        before = now;
        let tick = live.sim.world().tick;
        live.key("D", tick / 90 % 2 == 0);
        live.key("Space", tick % 70 < 5);
        let w = live.sim.world();
        if w.over.is_some() && !said {
            println!("END tick {} hash {:016x}", w.tick, w.hash());
            said = true;
        }
        if live.link.is_some() {
            alone = now;
        }
        // Whoever loads the page again comes back.
        if alone.elapsed() > Duration::from_secs(5) {
            println!("GONE tick {} {}", w.tick, live.mistake);
            break;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}
