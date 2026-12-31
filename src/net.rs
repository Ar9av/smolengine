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
/// The longest line with keys that is taken from another computer.
const LONGEST_LINE: usize = 4096;
/// What a game may be made of: the list of its parts, each of its two texts, and all its files.
const LARGEST_LIST: u64 = 64 << 10;
const LARGEST_TEXT: usize = 1 << 20;
const LARGEST_FILES: usize = 100 << 20;
const PATIENCE: Duration = Duration::from_secs(10);
/// After this without a word, somebody may want to go on alone.
const SILENCE: Duration = Duration::from_secs(2);
/// Who comes says this first, so that a visitor by mistake is known at once.
const HELLO: &[u8] = b"smolengine\n";
const HELLO_TIME: Duration = Duration::from_secs(3);
/// For the whole game to arrive.
const GREETING: Duration = Duration::from_secs(60);
/// Stands between the controls when somebody starts the game again. No control can have this name.
const AGAIN: &str = "!";

/// The controls that are down in one tick, those that went down in it with a + before them, and now and then what the world
/// looks like.
type Turn = (Vec<String>, u64);

pub struct Link {
    stream: TcpStream,
    /// The start of a line whose end has not arrived.
    part: Vec<u8>,
    mine: VecDeque<Turn>,
    theirs: VecDeque<Turn>,
    turns: u64,
    /// In ticks.
    pub delay: usize,
    /// This computer came to the other one, so its player is the second.
    second: bool,
    /// When the other computer was last heard. A network that fails says nothing.
    heard: Instant,
    /// When this side last looked. While it stood still, it could not hear anything.
    looked: Instant,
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
            turns: 0,
            delay,
            second,
            heard: Instant::now(),
            looked: Instant::now(),
            again: false,
        })
    }

    /// The game stands still because nothing comes from the other computer.
    pub fn silent(&self) -> bool {
        self.heard.elapsed() > SILENCE
    }

    /// Takes the keys of this computer, and gives those of both players for the next tick once they are known. `controls` are
    /// all that the game has, and `world` gives a number that differs when the worlds do.
    pub fn next(&mut self, keys: impl FnOnce() -> Keys, controls: &[&str], world: impl FnOnce() -> u64) -> Result<Next, String> {
        let away = self.looked.elapsed();
        self.looked = Instant::now();
        if away > Duration::from_secs(1) {
            self.heard += away;
        }
        let mut sent = Ok(());
        // Only once for each tick, however long the other computer takes.
        if self.mine.len() <= self.delay {
            // The first player does not move the second one, who has the controls that end in 2.
            let own = |name: &String| {
                let second = format!("{name}2");
                match self.second {
                    true if controls.contains(&second.as_str()) => Some(second),
                    false if name.strip_suffix('2').is_some_and(|n| controls.contains(&n)) => None,
                    _ => Some(name.clone()),
                }
            };
            let keys = keys();
            let pressed = keys.pressed.iter().filter_map(own).map(|p| format!("+{p}"));
            let mut held: Vec<String> = keys.held.iter().filter_map(own).chain(pressed).collect();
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
            return Ok(Next::Again);
        }
        let pressed = held.iter().filter_map(|h| h.strip_prefix('+')).map(str::to_string).collect();
        held.retain(|h| !h.starts_with('+'));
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
                Ok(n) => self.part.extend(&some[..n]),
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
                self.heard = Instant::now();
                self.theirs.push_back(turn.ok_or("the other computer sent something that is not from smolengine")?);
            }
            if self.part.len() > LONGEST_LINE {
                return Err("the other computer sent something that is not from smolengine".into());
            }
        }
        Ok(())
    }
}

/// Reads and writes until a moment. The limits of a stream are for each call, so a slow other side could take for ever.
struct Within<'a>(&'a TcpStream, Instant);

impl Within<'_> {
    fn left(&self) -> std::io::Result<Option<Duration>> {
        let left = self.1.checked_duration_since(Instant::now()).filter(|d| !d.is_zero());
        left.map(Some).ok_or_else(|| ErrorKind::TimedOut.into())
    }
}

impl Read for Within<'_> {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        self.0.set_read_timeout(self.left()?)?;
        self.0.read(to)
    }
}

impl Write for Within<'_> {
    fn write(&mut self, from: &[u8]) -> std::io::Result<usize> {
        self.0.set_write_timeout(self.left()?)?;
        self.0.write(from)
    }

    fn flush(&mut self) -> std::io::Result<()> {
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
    let used = Rc::new(RefCell::new(BTreeMap::<String, Vec<u8>>::new()));
    let noted: Files = {
        let used = used.clone();
        Rc::new(move |path: &str| {
            let bytes = files(path)?;
            used.borrow_mut().insert(path.to_string(), bytes.clone());
            Ok(bytes)
        })
    };
    let mut live = Live::open(json, rules, level, noted)?;
    live.new_game(seed);
    let used = used.borrow();
    let sizes: BTreeMap<&String, usize> = used.iter().map(|(path, bytes)| (path, bytes.len())).collect();
    let list = json!({
        "version": env!("CARGO_PKG_VERSION"), "level": level, "seed": seed, "game": json.len(), "rules": rules.len(), "files": sizes
    });
    let list = format!("{list}\n");
    if list.len() as u64 > LARGEST_LIST
        || json.len().max(rules.len()) > LARGEST_TEXT
        || sizes.values().sum::<usize>() > LARGEST_FILES
    {
        return Err(one("this game is too large to send: 1 MB for each text and 100 MB for all files are the limits".into()));
    }
    let listener = TcpListener::bind(("0.0.0.0", PORT)).map_err(|e| one(format!("cannot wait on port {PORT}: {e}")))?;
    let here = address().unwrap_or_else(|| "<address of this computer>".into());
    say(format!("waiting for the other computer; write there: smolengine join {here}"));
    let greet = |stream: &TcpStream| -> std::io::Result<usize> {
        stream.set_nodelay(true)?;
        let mut hello = [0; HELLO.len()];
        Within(stream, Instant::now() + HELLO_TIME).read_exact(&mut hello)?;
        if hello != HELLO {
            return Err(std::io::Error::other("it is not smolengine"));
        }
        let mut stream = Within(stream, Instant::now() + GREETING);
        for part in [list.as_bytes(), json.as_bytes(), rules.as_bytes()].into_iter().chain(used.values().map(Vec::as_slice)) {
            stream.write_all(part)?;
        }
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
    loop {
        let (stream, from) = listener.accept().map_err(|e| one(e.to_string()))?;
        match greet(&stream) {
            Ok(delay) => {
                say(format!("{} is here; keys count after {delay} ticks", from.ip()));
                live.link = Some(Link::new(stream, false, delay).map_err(one)?);
                return Ok(live);
            }
            // Anything in the network can knock.
            Err(e) => say(format!("{} did not take the game: {e}; still waiting", from.ip())),
        }
    }
}

/// Goes to a computer that waits, and takes its game. The game only runs in memory: nothing is written to the disk.
pub fn join(address: &str) -> Result<Live, Vec<String>> {
    let one = |e: String| vec![e];
    let full = if address.contains(':') { address.to_string() } else { format!("{address}:{PORT}") };
    let no = |e: std::io::Error| one(format!("cannot reach {full}: {e}; is `smolengine run <folder> --host` waiting there?"));
    let stream = TcpStream::connect(&full).map_err(no)?;
    stream.set_nodelay(true).map_err(no)?;
    let until = Instant::now() + GREETING;
    let mut to = Within(&stream, until);
    to.write_all(HELLO).map_err(no)?;
    // After the game the host waits for our answer, so this reader never holds more than the game.
    let mut from = BufReader::new(Within(&stream, until));
    let mut list = Vec::new();
    from.by_ref().take(LARGEST_LIST).read_until(b'\n', &mut list).map_err(no)?;
    let odd = || one(format!("what waits at {full} is not smolengine"));
    let list: Value = serde_json::from_slice(&list).map_err(|_| odd())?;
    let (theirs, mine) = (list["version"].as_str().ok_or_else(odd)?, env!("CARGO_PKG_VERSION"));
    if theirs != mine {
        return Err(one(format!("the other computer has smolengine {theirs}, and this one {mine}: both need the same")));
    }
    // Sizes are checked before anything is read.
    let mut part = |size: &Value, most: usize| -> Result<Vec<u8>, Vec<String>> {
        let size = size.as_u64().filter(|s| *s <= most as u64).ok_or_else(|| one("the other computer sends too much".into()))?;
        let mut bytes = Vec::new();
        from.by_ref().take(size).read_to_end(&mut bytes).map_err(no)?;
        if bytes.len() as u64 == size { Ok(bytes) } else { Err(one("the game was cut off on the way".into())) }
    };
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).map_err(|_| odd());
    let (game, rules) = (text(part(&list["game"], LARGEST_TEXT)?)?, text(part(&list["rules"], LARGEST_TEXT)?)?);
    let (mut files, mut room) = (BTreeMap::new(), LARGEST_FILES);
    for (path, size) in list["files"].as_object().into_iter().flatten() {
        let bytes = part(size, room)?;
        room -= bytes.len();
        files.insert(path.clone(), bytes);
    }
    let unpack = move |path: &str| files.get(path).cloned().ok_or_else(|| "the other computer did not send it".to_string());
    let mut live = Live::open(&game, &rules, list["level"].as_str(), Rc::new(unpack))?;
    live.new_game(list["seed"].as_u64().unwrap_or(1).min(u64::MAX / 2));
    let mut greet = || -> std::io::Result<usize> {
        // Without the reader from above: the keys of the host follow the last answer at once, and it would keep them.
        let (mut asked, mut from) = ([0], Within(&stream, until));
        to.write_all(b"!")?;
        for _ in 0..3 {
            from.read_exact(&mut asked)?;
            to.write_all(b"!")?;
        }
        from.read_exact(&mut asked)?;
        Ok(usize::from(asked[0]).clamp(*DELAY.start(), *DELAY.end()))
    };
    let delay = greet().map_err(no)?;
    live.link = Some(Link::new(stream, true, delay).map_err(one)?);
    Ok(live)
}

/// Plays along without a window, with these keys, until the game is over. For a server, a test or an agent. All keys count a
/// little later than written, by the delay of the link, so that none is lost.
pub fn play_along(live: &mut Live, keys: &str) -> Result<(), Vec<String>> {
    let controls: Vec<String> = live.game.controls.iter().map(|c| c.0.clone()).collect();
    let input = Inputs::parse(keys, &controls.iter().map(String::as_str).collect::<Vec<_>>())?;
    while live.sim.world().over.is_none() {
        let tick = live.sim.world().tick;
        if !live.tick(|| input.keys(tick)) {
            std::thread::sleep(Duration::from_millis(1));
        }
        if !live.mistake.is_empty() {
            return Err(vec![live.mistake.clone()]);
        }
    }
    // The other one is a little behind and still needs our last keys. Leaving with its messages unread could lose them.
    if let Some(link) = live.link.take() {
        let _ = link.stream.shutdown(Shutdown::Write);
        let _ = link.stream.set_nonblocking(false);
        let mut rest = Within(&link.stream, Instant::now() + Duration::from_secs(1));
        while rest.read(&mut [0; 1024]).is_ok_and(|n| n > 0) {}
    }
    Ok(())
}
