//! A second computer in the same game. Worlds with the same keys end the same everywhere, so only the keys are sent, and each
//! computer works out the world by itself. Nobody can see another world than the other: the slower one is waited for.

use crate::live::{Files, Live};
use crate::play::{Inputs, Keys};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream, UdpSocket};
use std::rc::Rc;
use std::time::{Duration, Instant};

pub const PORT: u16 = 7777;
/// Keys count some ticks after they are pressed, on both computers. The keys of the other one travel meanwhile, so the delay is
/// longer when it is far away, but not longer than half a second: then the game is slow instead.
const DELAY: std::ops::RangeInclusive<usize> = 3..=30;
/// How often both compare their worlds, in ticks.
const COMPARE: u64 = 60;
/// The longest line with keys, and the largest game, that is taken from another computer.
const LONGEST_LINE: usize = 4096;
const LARGEST_GAME: u64 = 100 << 20;
const PATIENCE: Duration = Duration::from_secs(10);
/// Stands between the controls when somebody starts the game again. No control can have this name.
const AGAIN: &str = "!";

/// The controls that are down in one tick, and now and then what the world looks like.
type Turn = (Vec<String>, u64);

pub struct Link {
    stream: TcpStream,
    /// The start of a line whose end has not arrived.
    part: Vec<u8>,
    mine: VecDeque<Turn>,
    theirs: VecDeque<Turn>,
    before: Vec<String>,
    turns: u64,
    /// In ticks.
    pub delay: usize,
    /// This computer came to the other one, so its player is the second.
    second: bool,
    /// When the other computer was last heard. A network that fails says nothing.
    heard: Instant,
    /// Somebody here wants to start again.
    pub again: bool,
}

/// What both do next.
pub enum Next {
    Step(Keys),
    Again,
    Wait,
}

impl Link {
    fn new(stream: TcpStream, second: bool, delay: usize) -> Result<Self, String> {
        // Without this, small messages wait to travel together.
        stream.set_nodelay(true).and_then(|()| stream.set_nonblocking(true)).map_err(|e| e.to_string())?;
        let quiet = || VecDeque::from(vec![Turn::default(); delay]);
        let (mine, theirs) = (quiet(), quiet());
        Ok(Self {
            stream,
            part: Vec::new(),
            mine,
            theirs,
            before: Vec::new(),
            turns: 0,
            delay,
            second,
            heard: Instant::now(),
            again: false,
        })
    }

    /// Takes the keys that are down here, and gives those of both players for the next tick once they are known. `controls` are
    /// all that the game has, and `world` gives a number that differs when the worlds do.
    pub fn next(
        &mut self,
        held: impl FnOnce() -> Vec<String>,
        controls: &[&str],
        world: impl FnOnce() -> u64,
    ) -> Result<Next, String> {
        let mut sent = Ok(());
        // Only once for each tick, however long the other computer takes.
        if self.mine.len() <= self.delay {
            let own = |name: String| {
                let second = format!("{name}2");
                if self.second && controls.contains(&second.as_str()) { second } else { name }
            };
            let mut held: Vec<String> = held().into_iter().map(own).collect();
            held.extend(std::mem::take(&mut self.again).then(|| AGAIN.to_string()));
            let seen = if self.turns.is_multiple_of(COMPARE) { world() } else { 0 };
            self.turns += 1;
            let line = format!("{} {seen:x}\n", held.join(","));
            sent = self.stream.write_all(line.as_bytes());
            self.mine.push_back((held, seen));
        }
        self.receive()?;
        if self.theirs.is_empty() {
            if self.heard.elapsed() > PATIENCE {
                return Err("nothing was heard from the other computer for 10 s".into());
            }
            return sent.map(|()| Next::Wait).map_err(|_| self.left());
        }
        let (Some(a), Some(b)) = (self.mine.pop_front(), self.theirs.pop_front()) else { return Ok(Next::Wait) };
        if a.1 != b.1 {
            return Err("the two computers do not see the same world any more: do both have the same smolengine?".into());
        }
        let mut held = [a.0, b.0].concat();
        held.sort();
        held.dedup();
        if held.iter().any(|h| h == AGAIN) {
            self.before.clear();
            return Ok(Next::Again);
        }
        let pressed = held.iter().filter(|h| !self.before.contains(h)).cloned().collect();
        self.before.clone_from(&held);
        Ok(Next::Step(Keys { held, pressed }))
    }

    fn left(&self) -> String {
        "the other computer has left the game".into()
    }

    fn receive(&mut self) -> Result<(), String> {
        let mut some = [0; 1024];
        // The other one is never more than a few ticks ahead, so there is never much to read.
        while self.theirs.len() <= self.delay * 2 {
            match self.stream.read(&mut some) {
                // Its last keys still count.
                Ok(0) if !self.theirs.is_empty() => break,
                Ok(0) => return Err(self.left()),
                Ok(n) => {
                    self.heard = Instant::now();
                    self.part.extend(&some[..n]);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) if !self.theirs.is_empty() => break,
                Err(_) => return Err(self.left()),
            }
            while let Some(end) = self.part.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.part.drain(..=end).collect();
                let line = String::from_utf8_lossy(&line);
                let turn = line.trim_end().split_once(' ').and_then(|(held, seen)| {
                    let held = held.split(',').filter(|h| !h.is_empty()).map(str::to_string).collect();
                    Some((held, u64::from_str_radix(seen, 16).ok()?))
                });
                self.theirs.push_back(turn.ok_or("the other computer sent something that is not from smolengine")?);
            }
            if self.part.len() > LONGEST_LINE {
                return Err("the other computer sent something that is not from smolengine".into());
            }
        }
        Ok(())
    }
}

/// The address of this computer in its own network. Nothing is sent: this only asks which way a message would go.
fn address() -> Option<String> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    Some(s.local_addr().ok()?.ip().to_string())
}

/// Waits for another computer, and gives it the game: it does not need the files.
pub fn host(
    json: &str,
    rules: &str,
    level: Option<&str>,
    seed: u64,
    files: Files,
    say: impl Fn(String),
) -> Result<Live, Vec<String>> {
    let one = |e: String| vec![e];
    // The models and sounds are known once the game has asked for them.
    let used = Rc::new(RefCell::new(BTreeMap::new()));
    let noted: Files = {
        let used = used.clone();
        Rc::new(move |path: &str| {
            let bytes = files(path)?;
            used.borrow_mut().insert(path.to_string(), bytes.iter().map(|b| format!("{b:02x}")).collect::<String>());
            Ok(bytes)
        })
    };
    let mut live = Live::open(json, rules, level, noted)?;
    live.new_game(seed);
    let listener = TcpListener::bind(("0.0.0.0", PORT)).map_err(|e| one(format!("cannot wait on port {PORT}: {e}")))?;
    let here = address().unwrap_or_else(|| "<address of this computer>".into());
    say(format!("waiting for the other computer; write there: smolengine join {here}"));
    let game = json!({
        "version": env!("CARGO_PKG_VERSION"), "game": json, "rules": rules, "level": level, "seed": seed, "files": *used.borrow()
    });
    let (mut stream, from) = listener.accept().map_err(|e| one(e.to_string()))?;
    let mut greet = || -> std::io::Result<usize> {
        stream.set_write_timeout(Some(PATIENCE)).and_then(|()| stream.set_read_timeout(Some(PATIENCE)))?;
        stream.set_nodelay(true)?;
        stream.write_all(format!("{game}\n").as_bytes())?;
        // It answers once when it has opened the game, and then to measure how far away it is.
        let (mut answer, mut trip) = ([0], Duration::MAX);
        stream.read_exact(&mut answer)?;
        for _ in 0..3 {
            let asked = Instant::now();
            stream.write_all(b"?")?;
            stream.read_exact(&mut answer)?;
            trip = trip.min(asked.elapsed());
        }
        // Keys travel one way. Two ticks more, because no way takes always the same time.
        let delay = ((trip.as_secs_f64() / 2.0 * 60.0).ceil() as usize + 2).clamp(*DELAY.start(), *DELAY.end());
        stream.write_all(&[delay as u8])?;
        Ok(delay)
    };
    let delay = greet().map_err(|e| one(format!("the other computer did not take the game: {e}")))?;
    say(format!("{} is here; keys count after {delay} ticks", from.ip()));
    live.link = Some(Link::new(stream, false, delay).map_err(one)?);
    Ok(live)
}

/// Goes to a computer that waits, and takes its game. The game only runs in memory: nothing is written to the disk.
pub fn join(address: &str) -> Result<Live, Vec<String>> {
    let one = |e: String| vec![e];
    let full = if address.contains(':') { address.to_string() } else { format!("{address}:{PORT}") };
    let no = |e: std::io::Error| one(format!("cannot reach {full}: {e}; is `smolengine run <folder> --host` waiting there?"));
    let mut stream = TcpStream::connect(&full).map_err(no)?;
    stream.set_read_timeout(Some(PATIENCE)).map_err(no)?;
    let mut line = String::new();
    // The host says nothing more before it has heard from us, so nothing is lost with this reader.
    BufReader::new((&mut stream).take(LARGEST_GAME)).read_line(&mut line).map_err(no)?;
    let j: Value = serde_json::from_str(&line).map_err(|_| one(format!("what waits at {full} is not smolengine")))?;
    let text = |name: &str| j[name].as_str().unwrap_or_default().to_string();
    let (theirs, mine) = (text("version"), env!("CARGO_PKG_VERSION"));
    if theirs != mine {
        return Err(one(format!("the other computer has smolengine {theirs}, and this one {mine}: both need the same")));
    }
    let files = j["files"].clone();
    let unpack = move |path: &str| -> Result<Vec<u8>, String> {
        let hex = files[path].as_str().ok_or("the other computer did not send it")?.as_bytes();
        let digit = |b: u8| char::from(b).to_digit(16).map(|d| d as u8);
        let byte = |b: &[u8]| Some(digit(b[0])? << 4 | digit(*b.get(1)?)?);
        hex.chunks(2).map(byte).collect::<Option<_>>().ok_or_else(|| "it was damaged on the way".into())
    };
    let mut live = Live::open(&text("game"), &text("rules"), j["level"].as_str(), Rc::new(unpack))?;
    live.new_game(j["seed"].as_u64().unwrap_or(1).min(u64::MAX / 2));
    let mut greet = || -> std::io::Result<usize> {
        let mut asked = [0];
        stream.set_nodelay(true)?;
        stream.write_all(b"!")?;
        for _ in 0..3 {
            stream.read_exact(&mut asked)?;
            stream.write_all(b"!")?;
        }
        stream.read_exact(&mut asked)?;
        Ok(usize::from(asked[0]).clamp(*DELAY.start(), *DELAY.end()))
    };
    let delay = greet().map_err(no)?;
    live.link = Some(Link::new(stream, true, delay).map_err(one)?);
    Ok(live)
}

/// Plays along without a window, with these keys, until the game is over. For a server, a test or an agent.
pub fn play_along(live: &mut Live, keys: &str) -> Result<(), Vec<String>> {
    let controls: Vec<String> = live.game.controls.iter().map(|c| c.0.clone()).collect();
    let input = Inputs::parse(keys, &controls.iter().map(String::as_str).collect::<Vec<_>>())?;
    let delay = live.link.as_ref().map_or(0, |l| l.delay as u32);
    while live.sim.world().over.is_none() {
        let tick = live.sim.world().tick;
        // Keys take a while to count, so they are sent ahead to be there in the tick that was meant.
        if !live.tick(|| input.keys(tick + delay).held) {
            std::thread::sleep(Duration::from_millis(1));
        }
        if !live.mistake.is_empty() {
            return Err(vec![live.mistake.clone()]);
        }
    }
    // The other one is a little behind and still needs our last keys. Leaving with its messages unread could lose them.
    if let Some(mut link) = live.link.take() {
        let _ = link.stream.shutdown(Shutdown::Write);
        let _ = link.stream.set_nonblocking(false).and_then(|()| link.stream.set_read_timeout(Some(Duration::from_secs(1))));
        while link.stream.read(&mut [0; 1024]).is_ok_and(|n| n > 0) {}
    }
    Ok(())
}
