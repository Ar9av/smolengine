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
    let start = || host(&json, &rules, None, 7, Rc::new(files), |s| println!("host: {s}")).unwrap();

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
    live.restart();
    live.advance(0.02);
    assert!(live.sim.world().over.is_none() && live.mistake.is_empty(), "{}", live.mistake);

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

    // Letting go and pressing again between two ticks is a new press for both, also over the network. And when a rule fails,
    // this one can start again alone.
    let game = r#"{ "smolengine": 1, "name": "T", "controls": { "jump": "Space", "jump2": "Up" }, "game": { "a": 0, "b": 0 },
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
        live.sim.world().game.clone()
    });
    let mut live = host(game, rules, None, 7, Rc::new(files), |_| {}).unwrap();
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
    live.restart();
    live.advance(0.02);
    assert!(live.mistake.is_empty() && live.link.is_none() && count(&live, 0) == "0", "{}", live.mistake);
    assert_eq!(knock.join().unwrap()[1].to_string(), "3");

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
    let said = fake(concat!("{\"version\":\"", env!("CARGO_PKG_VERSION"), "\",\"game\":9000000000}\n").as_bytes());
    assert!(said.contains("sends too much"), "{said}");
}
