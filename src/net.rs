//! Brings a second computer into a game, which then goes on in src/link.rs. It comes with `smolengine join`, or with a browser:
//! the same port answers both.

use crate::link::{DELAY, Link, Wire, version};
use crate::live::{Files, Live};
use crate::pack::{self, base64};
use crate::play::Inputs;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream, UdpSocket};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const PORT: u16 = 7777;
/// What a game may be made of: the list of its parts, each of its two texts, and all its files.
const LARGEST_LIST: u64 = 64 << 10;
const LARGEST_TEXT: usize = 1 << 20;
const LARGEST_FILES: usize = 100 << 20;
/// Who comes says this first, so that a visitor by mistake is known at once.
const HELLO: &[u8] = b"smolengine\n";
const HELLO_TIME: Duration = Duration::from_secs(3);
/// For the whole game to arrive.
const GREETING: Duration = Duration::from_secs(60);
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

impl Wire for TcpStream {
    /// Leaving with the messages of the other one unread could lose what was sent last.
    fn leave(&mut self) {
        let _ = self.shutdown(Shutdown::Write);
        let _ = self.set_nonblocking(false);
        let mut rest = Within(self, Instant::now() + Duration::from_secs(1));
        while rest.read(&mut [0; 1024]).is_ok_and(|n| n > 0) {}
    }
}

/// The wire to a browser: a WebSocket (RFC 6455), seen as a row of bytes. Each write is one message.
struct Web {
    stream: TcpStream,
    /// While greeting, it waits until this moment. Later it never waits.
    until: Option<Instant>,
    /// Came in, but not whole yet.
    raw: Vec<u8>,
    /// Unpacked, and not read yet.
    ready: Vec<u8>,
    shut: bool,
}

/// The longest message that is taken from a browser.
const LONGEST_MESSAGE: usize = 4096;

/// Takes one message from the start of `raw`: what kind it is, and what it says.
fn message(raw: &mut Vec<u8>) -> std::io::Result<Option<(u8, Vec<u8>)>> {
    let (Some(kind), Some(size)) = (raw.first(), raw.get(1)) else { return Ok(None) };
    let (kind, masked) = (kind & 15, size & 128 != 0);
    let (long, start) = match (size & 127, raw.get(2..4)) {
        (126, None) => return Ok(None),
        (126, Some(two)) => (usize::from(u16::from_be_bytes([two[0], two[1]])), 4),
        (n, _) => (usize::from(n), 2),
    };
    // 127 stands for a much longer one. A browser always hides its messages behind a mask.
    if !masked || size & 127 == 127 || long > LONGEST_MESSAGE {
        return Err(std::io::Error::other("this is not from the page of the game"));
    }
    let end = start + 4 + long;
    if raw.len() < end {
        return Ok(None);
    }
    let mask = [raw[start], raw[start + 1], raw[start + 2], raw[start + 3]];
    let text = raw[start + 4..end].iter().zip(mask.iter().cycle()).map(|(b, m)| b ^ m).collect();
    raw.drain(..end);
    Ok(Some((kind, text)))
}

impl Web {
    fn send(&mut self, kind: u8, from: &[u8]) -> std::io::Result<()> {
        let mut all = vec![128 | kind];
        match from.len() {
            n @ 0..126 => all.push(n as u8),
            n @ 126..65536 => all.extend([&[126], &(n as u16).to_be_bytes()[..]].concat()),
            n => all.extend([&[127], &(n as u64).to_be_bytes()[..]].concat()),
        }
        all.extend(from);
        match self.until {
            Some(until) => Within(&self.stream, until).write_all(&all),
            None => self.stream.write_all(&all),
        }
    }
}

impl Read for Web {
    fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
        let mut looked = false;
        while self.ready.is_empty() && !self.shut {
            match message(&mut self.raw)? {
                Some((0..=2, text)) => self.ready = text,
                Some((8, _)) => self.shut = true,
                Some((9, text)) => self.send(10, &text)?,
                Some(_) => {}
                // Messages that say nothing must not hold up the game, however many come.
                None if looked && self.until.is_none() => return Err(ErrorKind::WouldBlock.into()),
                None => {
                    looked = true;
                    let mut some = [0; 1024];
                    let n = match self.until {
                        Some(until) => Within(&self.stream, until).read(&mut some)?,
                        None => self.stream.read(&mut some)?,
                    };
                    self.shut = n == 0;
                    self.raw.extend(&some[..n]);
                }
            }
        }
        let n = to.len().min(self.ready.len());
        to[..n].copy_from_slice(&self.ready[..n]);
        self.ready.drain(..n);
        Ok(n)
    }
}

impl Write for Web {
    fn write(&mut self, from: &[u8]) -> std::io::Result<usize> {
        self.send(2, from).map(|()| from.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Wire for Web {}

/// Only for the first answer of a WebSocket, which protects nothing.
fn sha1(text: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476, 0xc3d2_e1f0];
    let mut all = text.to_vec();
    all.push(128);
    all.resize((text.len() + 9).next_multiple_of(64) - 8, 0);
    all.extend((text.len() as u64 * 8).to_be_bytes());
    for block in all.chunks(64) {
        let mut w = [0_u32; 80];
        for (to, b) in w.iter_mut().zip(block.chunks(4)) {
            *to = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, word) in w.iter().enumerate() {
            let (f, k) = match i / 20 {
                0 => ((b & c) | (!b & d), 0x5a82_7999),
                1 => (b ^ c ^ d, 0x6ed9_eba1),
                2 => ((b & c) | (b & d) | (c & d), 0x8f1b_bcdc),
                _ => (b ^ c ^ d, 0xca62_c1d6_u32),
            };
            let next = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*word);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, next);
        }
        for (to, more) in h.iter_mut().zip([a, b, c, d, e]) {
            *to = to.wrapping_add(more);
        }
    }
    let mut out = [0; 20];
    out.chunks_mut(4).zip(h).for_each(|(to, n)| to.copy_from_slice(&n.to_be_bytes()));
    out
}

/// The address of this computer in its own network. Nothing is sent: this only asks which way a message would go.
fn address() -> Option<String> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    Some(s.local_addr().ok()?.ip().to_string())
}

/// A computer that has opened the game and waits for the first tick.
pub struct Guest {
    wire: Box<dyn Wire + Send>,
    delay: usize,
    seed: u64,
    saved: String,
}

/// The door of a host. It stays open while the game goes on, so that somebody who left can come back.
pub struct Door {
    come: Receiver<Guest>,
    /// Somebody plays. Others are told so.
    busy: Arc<AtomicBool>,
    shut: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
    level: usize,
    saved: Arc<Mutex<String>>,
}

impl Drop for Door {
    fn drop(&mut self) {
        self.shut.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Door {
    /// The player who was here has left.
    pub fn free(&self) {
        self.busy.store(false, Ordering::Release);
    }

    /// What the host has reached so far, for whoever comes next.
    pub fn offer(&self, saved: String) {
        // The last ones that are not too long.
        if saved.len() <= crate::saved::LONGEST {
            *self.saved.lock().unwrap() = saved;
        }
    }

    /// Somebody new: the link, the level, the seed and the saved values. These are what the guest was told, so both begin alike.
    pub fn guest(&self) -> Option<(Link, usize, u64, String)> {
        self.come.try_recv().ok().map(|g| self.seat(g))
    }

    fn seat(&self, g: Guest) -> (Link, usize, u64, String) {
        (Link::new(g.wire, false, g.delay), self.level, g.seed, g.saved)
    }
}

/// What every visitor may need.
struct Offer {
    level: Option<String>,
    seed: u64,
    saved: Arc<Mutex<String>>,
    /// How many came so far. Each one starts with other random numbers.
    guests: AtomicU64,
    /// game.json, game.rhai, and then the other files.
    parts: Vec<Vec<u8>>,
    sizes: BTreeMap<String, usize>,
    /// For a browser: path and content.
    pages: Vec<(&'static str, Vec<u8>)>,
    busy: Arc<AtomicBool>,
    /// Visitors at this moment.
    here: AtomicUsize,
    come: Sender<Guest>,
}

/// Browsers open several connections at once. More than this is not a visit.
const MOST_VISITORS: usize = 32;

impl Offer {
    /// Greets a computer that is ready to talk, and says how many ticks its keys need.
    fn greet(&self, stream: &mut (impl Read + Write), whole: bool) -> std::io::Result<(usize, u64, String)> {
        let other = |text: &str| std::io::Error::other(text.to_string());
        if self.busy.load(Ordering::Acquire) {
            stream.write_all(b"{\"error\":\"somebody else plays there already\"}\n")?;
            return Err(other("somebody plays already"));
        }
        let seed = self.seed + 1000 * self.guests.fetch_add(1, Ordering::Relaxed);
        let saved = self.saved.lock().unwrap().clone();
        let list = json!({ "version": version(), "level": self.level, "seed": seed, "saved": saved, "game": self.parts[0].len(),
            "rules": self.parts[1].len(), "files": self.sizes });
        stream.write_all(format!("{list}\n").as_bytes())?;
        for part in self.parts.iter().filter(|_| whole) {
            stream.write_all(part)?;
        }
        // It answers once when it has opened the game, and then to measure how far away it is.
        let (mut answer, mut trip) = ([0], Duration::MAX);
        let mut hear = |stream: &mut dyn Read| match stream.read_exact(&mut answer) {
            Ok(()) if answer == *b"v" => Err(other("it has another version of smolengine")),
            heard => heard,
        };
        hear(stream)?;
        for _ in 0..3 {
            let asked = Instant::now();
            stream.write_all(b"?")?;
            hear(stream)?;
            trip = trip.min(asked.elapsed());
        }
        // Two could have come at the same time, and there is one place.
        if self.busy.swap(true, Ordering::AcqRel) {
            stream.write_all(&[0])?;
            return Err(other("somebody else was faster"));
        }
        // Keys travel one way. Two ticks more, because no way takes always the same time.
        let delay = ((trip.as_secs_f64() / 2.0 * 60.0).ceil() as usize + 2).clamp(*DELAY.start(), *DELAY.end());
        let last = stream.write_all(&[delay as u8]);
        if last.is_err() {
            self.busy.store(false, Ordering::Release);
        }
        last.map(|()| (delay, seed, saved))
    }

    /// Somebody who came to the port. Says who plays now, or nothing when it only wanted a page.
    fn visit(&self, stream: TcpStream) -> std::io::Result<Option<usize>> {
        stream.set_nodelay(true)?;
        let mut hello = [0; HELLO.len()];
        let mut first = Within(&stream, Instant::now() + HELLO_TIME);
        first.read_exact(&mut hello[..4])?;
        let (wire, delay, seed, saved): (Box<dyn Wire + Send>, _, _, _) = if hello[..4] == *b"GET " {
            let Some(mut web) = self.page(&stream)? else { return Ok(None) };
            let (delay, seed, saved) = self.greet(&mut web, false)?;
            web.until = None;
            web.stream.set_nonblocking(true)?;
            (Box::new(web), delay, seed, saved)
        } else {
            first.read_exact(&mut hello[4..])?;
            if hello != HELLO {
                return Err(std::io::Error::other("it is not smolengine"));
            }
            let (delay, seed, saved) = self.greet(&mut Within(&stream, Instant::now() + GREETING), true)?;
            stream.set_nonblocking(true)?;
            (Box::new(stream), delay, seed, saved)
        };
        let _ = self.come.send(Guest { wire, delay, seed, saved });
        Ok(Some(delay))
    }

    /// Answers a browser, after its "GET ". When it wants to play, this gives the wire for that.
    fn page(&self, stream: &TcpStream) -> std::io::Result<Option<Web>> {
        let mut talk = Within(stream, Instant::now() + HELLO_TIME);
        let (mut head, mut one) = (Vec::new(), [0]);
        while !head.ends_with(b"\r\n\r\n") {
            talk.read_exact(&mut one)?;
            head.extend(one);
            if head.len() > 8192 {
                return Err(std::io::Error::other("it asks for too much"));
            }
        }
        let head = String::from_utf8_lossy(&head);
        let path = head.split([' ', '?', '\r']).next().unwrap_or("");
        let field = |name: &str| {
            let of = |line: &str| {
                line.split_once(':').filter(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string())
            };
            head.lines().skip(1).find_map(of).unwrap_or_default()
        };
        // Other pages on the internet must not use this one, also not under a name that leads here.
        let host = field("Host");
        let name = host.rsplit_once(':').map_or(host.as_str(), |(name, port)| if port.contains(']') { &host } else { name });
        let own =
            name.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_ok() || !name.contains('.') || name.ends_with(".local");
        let mut answer = |status: &str, more: &str, body: &[u8]| {
            talk.1 = Instant::now() + GREETING;
            let long = body.len();
            write!(
                talk,
                "HTTP/1.1 {status}\r\nContent-Length: {long}\r\nCache-Control: no-cache\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nConnection: close\r\n{more}\r\n"
            )?;
            talk.write_all(body)
        };
        if !own {
            return answer("403 Forbidden", "", b"open this page by the address of the computer").map(|()| None);
        }
        if path == "/play" {
            let (key, origin) = (field("Sec-WebSocket-Key"), field("Origin"));
            if key.is_empty() || origin.split_once("://").is_none_or(|(_, from)| from != host) {
                return answer("403 Forbidden", "", b"this is for the page of the game").map(|()| None);
            }
            let accept = base64(&sha1(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes()), b"+/", "=");
            write!(
                talk,
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
            )?;
            let until = Some(Instant::now() + GREETING);
            return Ok(Some(Web { stream: stream.try_clone()?, until, raw: Vec::new(), ready: Vec::new(), shut: false }));
        }
        let file = if path == "/" { "index.html" } else { path.trim_start_matches('/') };
        let Some((_, body)) = self.pages.iter().find(|(name, _)| *name == file) else {
            let why: &[u8] = if self.pages.is_empty() {
                b"this computer has no player for browsers: run web/build.sh there"
            } else {
                b"there is no such page"
            };
            return answer("404 Not Found", "", why).map(|()| None);
        };
        let kind = match file.rsplit_once('.') {
            Some((_, "html")) => "text/html; charset=utf-8",
            Some((_, "js")) => "text/javascript; charset=utf-8",
            _ => "application/octet-stream",
        };
        answer("200 OK", &format!("Content-Type: {kind}\r\n"), body).map(|()| None)
    }
}

/// Opens a game for a second computer and waits for it. The other one does not need the files. `pages` are those of the player
/// for a browser, if they were built.
#[allow(clippy::too_many_arguments)]
pub fn host(
    json: &str,
    rules: &str,
    level: Option<&str>,
    seed: u64,
    saved: &str,
    files: Files,
    mut pages: Vec<(&'static str, Vec<u8>)>,
    say: impl Fn(String) + Send + Sync + 'static,
) -> Result<Live, Vec<String>> {
    let one = |e: String| vec![e];
    // The models and sounds are known once the game has asked for them.
    let used = Rc::new(RefCell::new(pack::Files::new()));
    let noted: Files = {
        let used = used.clone();
        Rc::new(move |path: &str| {
            let bytes = files(path)?;
            used.borrow_mut().insert(path.to_string(), bytes.clone());
            Ok(bytes)
        })
    };
    let mut live = Live::open(json, rules, level, noted)?;
    live.load(saved);
    let saved = Arc::new(Mutex::new(crate::saved::text(&live.game, &live.sim.world().game)));
    let used = used.borrow().clone();
    let sizes: BTreeMap<String, usize> = used.iter().map(|(path, bytes)| (path.clone(), bytes.len())).collect();
    if json!(sizes).to_string().len() as u64 > LARGEST_LIST / 2
        || json.len().max(rules.len()) > LARGEST_TEXT
        || sizes.values().sum::<usize>() > LARGEST_FILES
    {
        return Err(one("this game is too large to send: 1 MB for each text and 100 MB for all files are the limits".into()));
    }
    let listener = TcpListener::bind(("0.0.0.0", PORT)).map_err(|e| one(format!("cannot wait on port {PORT}: {e}")))?;
    listener.set_nonblocking(true).map_err(|e| one(e.to_string()))?;
    let here = address().unwrap_or_else(|| "<address of this computer>".into());
    say(format!("waiting for the other computer; write there: smolengine join {here}"));
    let parts: Vec<Vec<u8>> = [json.into(), rules.into()].into_iter().chain(used.values().cloned()).collect();
    if !pages.is_empty() {
        say(format!("or open this in a browser there: http://{here}:{PORT}"));
        let mut all = used;
        all.extend([("game.json".into(), json.into()), ("game.rhai".into(), rules.into()), (pack::TOGETHER.into(), Vec::new())]);
        pages.push(("game.bin", pack::pack(&all)));
    }
    let (come, guests) = channel();
    let (busy, shut) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let offer = Arc::new(Offer {
        level: level.map(str::to_string),
        seed,
        saved: saved.clone(),
        guests: AtomicU64::new(0),
        parts,
        sizes,
        pages,
        busy: busy.clone(),
        here: AtomicUsize::new(0),
        come,
    });
    let (say, over) = (Arc::new(say), shut.clone());
    let thread = thread::spawn(move || {
        while !over.load(Ordering::Relaxed) {
            let Ok((stream, from)) = listener.accept() else {
                thread::sleep(Duration::from_millis(10));
                continue;
            };
            if offer.here.fetch_add(1, Ordering::Relaxed) >= MOST_VISITORS || stream.set_nonblocking(false).is_err() {
                offer.here.fetch_sub(1, Ordering::Relaxed);
                continue;
            }
            let (offer, say) = (offer.clone(), say.clone());
            thread::spawn(move || {
                match offer.visit(stream) {
                    Ok(Some(delay)) => say(format!("{} is here; keys count after {delay} ticks", from.ip())),
                    Ok(None) => {}
                    // Anything in the network can knock.
                    Err(e) => say(format!("{} did not take the game: {e}", from.ip())),
                }
                offer.here.fetch_sub(1, Ordering::Relaxed);
            });
        }
    });
    let door = Door { come: guests, busy, shut, thread: Some(thread), level: live.sim.world().level, saved };
    let guest = door.come.recv().map_err(|_| one("nobody can come any more".into()))?;
    let (link, level, seed, saved) = door.seat(guest);
    live.welcome(link, level, seed, &saved);
    live.door = Some(door);
    Ok(live)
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
    if let Some(why) = list["error"].as_str() {
        return Err(one(crate::world::plain(why)));
    }
    let (theirs, mine) = (list["version"].as_str().ok_or_else(odd)?.to_string(), version());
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
    live.load(list["saved"].as_str().unwrap_or_default());
    live.lent = true;
    let mut greet = || -> std::io::Result<usize> {
        // Without the reader from above: the keys of the host follow the last answer at once, and it would keep them.
        let (mut asked, mut from) = ([0], Within(&stream, until));
        to.write_all(b"!")?;
        for _ in 0..3 {
            from.read_exact(&mut asked)?;
            to.write_all(b"!")?;
        }
        from.read_exact(&mut asked)?;
        Ok(usize::from(asked[0]))
    };
    let delay = match greet().map_err(no)? {
        0 => return Err(one("somebody else was faster and plays there now".into())),
        ticks => ticks.clamp(*DELAY.start(), *DELAY.end()),
    };
    stream.set_nonblocking(true).map_err(no)?;
    live.link = Some(Link::new(Box::new(stream), true, delay));
    Ok(live)
}

/// Plays along without a window, with these keys, until the game is over. For a server, a test or an agent. All keys count a
/// little later than written, by the delay of the link, so that none is lost.
pub fn play_along(live: &mut Live, keys: &str) -> Result<(), Vec<String>> {
    let input = Inputs::of(&live.game, keys)?;
    while live.sim.world().over.is_none() {
        let tick = live.sim.world().tick;
        if !live.tick(|| input.keys(tick)) {
            std::thread::sleep(Duration::from_millis(1));
        }
        if !live.mistake.is_empty() {
            return Err(vec![live.mistake.clone()]);
        }
    }
    if let Some(link) = live.link.take() {
        link.leave();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_example_of_the_standard_comes_out() {
        let all = b"dGhlIHNhbXBsZSBub25jZQ==258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
        assert_eq!(base64(&sha1(all), b"+/", "="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
        // "Hello" behind a mask, in two halves.
        let whole = [0x81, 0x85, 0x37, 0xfa, 0x21, 0x3d, 0x7f, 0x9f, 0x4d, 0x51, 0x58];
        let mut raw = whole[..7].to_vec();
        assert!(message(&mut raw).unwrap().is_none());
        raw.extend(&whole[7..]);
        assert_eq!(message(&mut raw).unwrap(), Some((1, b"Hello".to_vec())));
        assert!(raw.is_empty() && message(&mut vec![0x81, 5]).is_err() && message(&mut vec![0x82, 0xff]).is_err());
    }
}
