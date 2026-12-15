use crate::timeline::{Clock, Line, Timeline};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::io::{self, Read, Write};
use std::marker::PhantomData;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::{Command as Process, Stdio};
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const MAX_REPLY: usize = 1024 * 1024;

pub struct Playback {
    pub event: String,
    pub key: String,
    pub player: String,
    pub track: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    artwork: String,
    pub source: String,
    pub clock: Clock,
    pub playing: bool,
    pub toggle: bool,
    pub previous: bool,
    pub next: bool,
    pub seek: bool,
}

pub enum Event {
    Artwork(String, Vec<u8>),
    Palette(String, (u32, u32)),
    Playback(Box<Playback>),
    Disconnected,
    Lyrics(String, Result<Timeline, &'static str>),
    ControlFailed,
}

pub enum Control {
    Play,
    Pause,
    Previous,
    Next,
    Seek(u64),
}

struct Command {
    control: Control,
    player: String,
    track: String,
}

pub struct Bridge {
    pub events: mpsc::Receiver<Event>,
    lookup: mpsc::Sender<String>,
    palette: mpsc::Sender<String>,
    commands: mpsc::Sender<Command>,
    stopped: Arc<AtomicBool>,
    feed: JoinHandle<()>,
}

impl Bridge {
    pub fn connect(port: u16, wake: fn()) -> Self {
        let (events, receiver) = mpsc::channel();
        let (palette, palette_jobs) = mpsc::channel::<String>();
        let (lookup, lookup_jobs) = mpsc::channel::<String>();
        let (commands, control_jobs) = mpsc::channel::<Command>();
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = stopped.clone();
        let notify = events.clone();
        let feed = thread::spawn(move || {
            let mut cursor = String::new();
            let mut disconnected = false;
            let mut artwork_key = String::new();
            let mut started = None;
            while !stop.load(Ordering::Relaxed) {
                let path = format!("/media/events?since={}", encode(&cursor));
                let result = request(port, &path, None, 16).and_then(|json| playback(&json));
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                match result {
                    Ok(state) => {
                        cursor.clone_from(&state.event);
                        disconnected = false;
                        let art_state = if artwork_key != state.key {
                            artwork_key.clone_from(&state.key);
                            (!state.key.is_empty()).then(|| {
                                (
                                    state.key.clone(),
                                    state.player.clone(),
                                    state.artwork.clone(),
                                )
                            })
                        } else {
                            None
                        };
                        if notify.send(Event::Playback(Box::new(state))).is_err() {
                            break;
                        }
                        if let Some((key, player, artwork)) = art_state {
                            let notify = notify.clone();
                            thread::spawn(move || {
                                if let Some(bytes) = load_artwork(&player, &artwork)
                                    && notify.send(Event::Artwork(key, bytes)).is_ok()
                                {
                                    wake();
                                }
                            });
                        }
                        wake();
                    }
                    Err(error) => {
                        cursor.clear();
                        if error.kind() == io::ErrorKind::ConnectionRefused
                            && started
                                .is_none_or(|at: Instant| at.elapsed() >= Duration::from_secs(30))
                        {
                            started = Some(Instant::now());
                            if start_local_bridge(port) {
                                thread::park_timeout(Duration::from_millis(350));
                                continue;
                            }
                        }
                        if !disconnected {
                            if notify.send(Event::Disconnected).is_err() {
                                break;
                            }
                            wake();
                            disconnected = true;
                            artwork_key.clear();
                        }
                        thread::park_timeout(Duration::from_secs(3));
                    }
                }
            }
        });

        let notify = events.clone();
        thread::spawn(move || {
            while let Ok(mut key) = lookup_jobs.recv() {
                for latest in lookup_jobs.try_iter() {
                    key = latest;
                }
                let result = request(
                    port,
                    &format!("/media/lyrics?track={}", encode(&key)),
                    None,
                    18,
                )
                .map_err(|_| "Lyrics lookup timed out.")
                .and_then(|json| lyrics(&json));
                if notify.send(Event::Lyrics(key, result)).is_err() {
                    break;
                }
                wake();
            }
        });

        let notify = events.clone();
        thread::spawn(move || {
            while let Ok(mut key) = palette_jobs.recv() {
                for latest in palette_jobs.try_iter() {
                    key = latest;
                }
                let path = format!("/media/lyrics/palette?track={}", encode(&key));
                if let Ok(json) = request(port, &path, None, 8)
                    && let Some(colors) = parse_palette(&json)
                    && notify.send(Event::Palette(key, colors)).is_ok()
                {
                    wake();
                }
            }
        });

        thread::spawn(move || {
            let mut token = None;
            while let Ok(command) = control_jobs.recv() {
                if send_control(port, &command, &mut token).is_err() {
                    token = None;
                    if events.send(Event::ControlFailed).is_err() {
                        break;
                    }
                    wake();
                }
            }
        });

        Self {
            events: receiver,
            lookup,
            palette,
            commands,
            stopped,
            feed,
        }
    }

    pub fn palette(&self, key: &str) {
        let _ = self.palette.send(key.to_owned());
    }

    pub fn lookup(&self, key: &str) {
        let _ = self.lookup.send(key.to_owned());
    }

    pub fn command(&self, state: &Playback, control: Control) {
        let _ = self.commands.send(Command {
            control,
            player: state.player.clone(),
            track: state.track.clone(),
        });
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        self.feed.thread().unpark();
    }
}

fn load_artwork(player: &str, supplied: &str) -> Option<Vec<u8>> {
    let metadata;
    let uri = if supplied.is_empty() {
        if !player.starts_with("org.mpris.MediaPlayer2.") {
            return None;
        }
        let output = Process::new("gdbus")
            .args([
                "call",
                "--session",
                "--timeout",
                "3",
                "--dest",
                player,
                "--object-path",
                "/org/mpris/MediaPlayer2",
                "--method",
                "org.freedesktop.DBus.Properties.Get",
                "org.mpris.MediaPlayer2.Player",
                "Metadata",
            ])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        metadata = String::from_utf8(output.stdout).ok()?;
        metadata
            .split_once("'mpris:artUrl': <'")?
            .1
            .split_once("'>")?
            .0
    } else {
        supplied
    };
    if !uri.starts_with("https://") && !uri.starts_with("file:///") {
        return None;
    }
    let output = Process::new("curl")
        .args([
            "--disable",
            "--fail",
            "--silent",
            "--max-time",
            "8",
            "--max-filesize",
            "15728640",
            "--proto",
            "=https,file",
            "--",
            uri,
        ])
        .output()
        .ok()?;
    output.status.success().then_some(output.stdout)
}

fn start_local_bridge(port: u16) -> bool {
    let path = std::env::var_os("AUXORA_PHONEDECK")
        .map(PathBuf::from)
        .or_else(|| {
            let executable = std::env::current_exe().ok()?;
            executable
                .ancestors()
                .map(|dir| dir.join("phonedeck").join("phonedeck.py"))
                .find(|path| path.is_file())
        });
    let Some(path) = path.filter(|path| path.is_file()) else {
        return false;
    };
    let Ok(mut child) = Process::new("python3")
        .arg(path)
        .args(["--port", &port.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    // The phone and other Auxora windows may continue using this shared bridge.
    thread::spawn(move || {
        let _ = child.wait();
    });
    true
}

fn request(port: u16, path: &str, form: Option<&str>, timeout: u64) -> io::Result<Json> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut socket = TcpStream::connect_timeout(&address, Duration::from_secs(1))?;
    socket.set_read_timeout(Some(Duration::from_secs(timeout)))?;
    socket.set_write_timeout(Some(Duration::from_secs(1)))?;
    let method = if form.is_some() { "POST" } else { "GET" };
    write!(
        socket,
        "{method} {path} HTTP/1.0\r\nHost: {address}\r\nX-PhoneDeck: app\r\nConnection: close\r\n"
    )?;
    if let Some(form) = form {
        write!(
            socket,
            "Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{form}",
            form.len()
        )?;
    } else {
        socket.write_all(b"\r\n")?;
    }

    let mut response = Vec::new();
    socket
        .take(MAX_REPLY as u64 + 1)
        .read_to_end(&mut response)?;
    if response.len() > MAX_REPLY {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "PhoneDeck reply is too large",
        ));
    }
    let split = response
        .windows(4)
        .position(|bytes| bytes == b"\r\n\r\n")
        .ok_or_else(invalid_reply)?;
    let status = response.split(|&byte| byte == b' ').nth(1);
    match status {
        Some(b"200") => Json::parse(&response[split + 4..]),
        Some(b"403") => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "PhoneDeck token expired",
        )),
        _ => Err(invalid_reply()),
    }
}

fn invalid_reply() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid PhoneDeck reply")
}

fn encode(value: &str) -> String {
    use std::fmt::Write;
    let mut result = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            result.push(char::from(byte));
        } else {
            let _ = write!(result, "%{byte:02X}");
        }
    }
    result
}

fn send_control(port: u16, command: &Command, token: &mut Option<String>) -> io::Result<()> {
    if token.is_none() {
        let current = request(port, "/connection", None, 3)?
            .value()
            .string(c"token");
        if current.is_empty() {
            return Err(invalid_reply());
        }
        *token = Some(current);
    }
    let (action, value) = match command.control {
        Control::Play => ("Play", 0),
        Control::Pause => ("Pause", 0),
        Control::Previous => ("Previous", 0),
        Control::Next => ("Next", 0),
        Control::Seek(ms) => ("seek", ms.saturating_mul(1000)),
    };
    let form = |token: &str| {
        format!(
            "action={action}&value={value}&token={}&player={}&track={}",
            encode(token),
            encode(&command.player),
            encode(&command.track)
        )
    };
    let result = request(
        port,
        "/media",
        Some(&form(token.as_deref().unwrap_or_default())),
        4,
    );
    if result
        .as_ref()
        .is_err_and(|error| error.kind() == io::ErrorKind::PermissionDenied)
    {
        // The bridge rejected the old token before executing the command.
        let current = request(port, "/connection", None, 3)?
            .value()
            .string(c"token");
        if current.is_empty() {
            return Err(invalid_reply());
        }
        let result = request(port, "/media", Some(&form(&current)), 4);
        *token = Some(current);
        return result.map(|_| ());
    }
    result.map(|_| ())
}

fn playback(json: &Json) -> io::Result<Playback> {
    let json = json.value();
    let event = json.string(c"event");
    if event.is_empty() {
        return Err(invalid_reply());
    }
    let playing = json.string(c"status") == "Playing";
    let rate = json.get(c"rate").map_or(1., Value::number);
    let duration = json.integer(c"length") / 1000;
    let position = json.integer(c"position") / 1000;
    Ok(Playback {
        event,
        key: json.string(c"trackKey"),
        player: json.string(c"player"),
        track: json.string(c"track"),
        title: json.string(c"title"),
        artist: json.string(c"artist"),
        album: json.string(c"album"),
        artwork: json.string(c"artUrl"),
        source: json.string(c"source"),
        clock: Clock {
            anchor: Instant::now(),
            position,
            rate: if playing && rate.is_finite() && rate > 0. {
                rate
            } else {
                f64::from(playing)
            },
            duration,
        },
        playing,
        toggle: json.boolean(c"toggle"),
        previous: json.boolean(c"previous"),
        next: json.boolean(c"next"),
        seek: json.boolean(c"seek"),
    })
}

fn parse_palette(json: &Json) -> Option<(u32, u32)> {
    let color = |key| {
        let value = json.value().string(key);
        let hex = value.strip_prefix('#')?;
        if hex.len() != 6 {
            return None;
        }
        u32::from_str_radix(hex, 16).ok()
    };
    Some((color(c"accent")?, color(c"secondary")?))
}

fn lyrics(json: &Json) -> Result<Timeline, &'static str> {
    let json = json.value();
    match json.string(c"status").as_str() {
        "ready" => {}
        "instrumental" => return Err("This track is instrumental."),
        "offline" => return Err("The lyrics service is offline."),
        _ => return Err("No synced lyrics found."),
    }
    let mut lines: Vec<_> = json
        .get(c"lines")
        .into_iter()
        .flat_map(Value::items)
        .take(600)
        .filter_map(|row| {
            let start = row.integer(c"start");
            let end = row.integer(c"end");
            let text = row.string(c"text");
            if start >= end {
                return None;
            }
            let words = row
                .get(c"words")
                .into_iter()
                .flat_map(Value::items)
                .take(80)
                .filter_map(|word| {
                    Some((
                        word.index(0)?.unsigned(),
                        word.index(1)?.unsigned(),
                        word.index(2)?.text(),
                    ))
                })
                .collect();
            Some(Line::new(start, end, text, words))
        })
        .collect();
    lines.sort_by_key(|line| line.start);
    lines.dedup_by_key(|line| line.start);
    let duration = lines
        .iter()
        .map(|line| line.end)
        .max()
        .ok_or("No synced lyrics found.")?;
    Ok(Timeline::new(lines, duration))
}

struct Json(NonNull<c_void>);

impl Json {
    fn parse(bytes: &[u8]) -> io::Result<Self> {
        let input = std::ffi::CString::new(bytes).map_err(|_| invalid_reply())?;
        // json-c owns the parsed tree and each borrowed value lives as long as the root.
        NonNull::new(unsafe { json_tokener_parse(input.as_ptr()) })
            .map(Self)
            .ok_or_else(invalid_reply)
    }

    fn value(&self) -> Value<'_> {
        Value(self.0, PhantomData)
    }
}

impl Drop for Json {
    fn drop(&mut self) {
        unsafe {
            json_object_put(self.0.as_ptr());
        }
    }
}

#[derive(Clone, Copy)]
struct Value<'a>(NonNull<c_void>, PhantomData<&'a Json>);

impl<'a> Value<'a> {
    fn get(self, key: &CStr) -> Option<Self> {
        let mut child = ptr::null_mut();
        unsafe {
            json_object_object_get_ex(self.0.as_ptr(), key.as_ptr(), &mut child);
        }
        NonNull::new(child).map(|child| Self(child, PhantomData))
    }
    fn text(self) -> String {
        let raw = unsafe { json_object_get_string(self.0.as_ptr()) };
        if raw.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(raw) }
                .to_string_lossy()
                .into_owned()
        }
    }
    fn unsigned(self) -> u64 {
        unsafe { json_object_get_int64(self.0.as_ptr()) }.max(0) as u64
    }
    fn number(self) -> f64 {
        unsafe { json_object_get_double(self.0.as_ptr()) }
    }
    fn string(self, key: &CStr) -> String {
        self.get(key).map(Self::text).unwrap_or_default()
    }
    fn integer(self, key: &CStr) -> u64 {
        self.get(key).map_or(0, Self::unsigned)
    }
    fn boolean(self, key: &CStr) -> bool {
        self.get(key)
            .is_some_and(|value| unsafe { json_object_get_boolean(value.0.as_ptr()) != 0 })
    }
    fn index(self, index: usize) -> Option<Self> {
        if unsafe { json_object_is_type(self.0.as_ptr(), 5) } == 0 {
            return None;
        }
        NonNull::new(unsafe { json_object_array_get_idx(self.0.as_ptr(), index) })
            .map(|child| Self(child, PhantomData))
    }
    fn items(self) -> impl Iterator<Item = Value<'a>> {
        let len = if unsafe { json_object_is_type(self.0.as_ptr(), 5) } != 0 {
            unsafe { json_object_array_length(self.0.as_ptr()) }
        } else {
            0
        };
        (0..len).filter_map(move |index| self.index(index))
    }
}

#[link(name = "libjson-c.so.5", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn json_tokener_parse(text: *const c_char) -> *mut c_void;
    fn json_object_put(object: *mut c_void) -> c_int;
    fn json_object_object_get_ex(
        object: *mut c_void,
        key: *const c_char,
        value: *mut *mut c_void,
    ) -> c_int;
    fn json_object_get_string(object: *mut c_void) -> *const c_char;
    fn json_object_get_int64(object: *mut c_void) -> i64;
    fn json_object_get_double(object: *mut c_void) -> f64;
    fn json_object_get_boolean(object: *mut c_void) -> c_int;
    fn json_object_array_get_idx(object: *mut c_void, index: usize) -> *mut c_void;
    fn json_object_is_type(object: *mut c_void, kind: c_int) -> c_int;
    fn json_object_array_length(object: *mut c_void) -> usize;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aura_palette_requires_two_rgb_colors() {
        let colors = Json::parse(br##"{"accent":"#d8d8d8","secondary":"#929292"}"##).unwrap();
        assert_eq!(parse_palette(&colors), Some((0xd8d8d8, 0x929292)));
        assert_eq!(
            parse_palette(&Json::parse(br#"{"status":"stale"}"#).unwrap()),
            None
        );
    }

    #[test]
    fn bridge_timing_uses_mpris_microseconds_and_lyric_milliseconds() {
        let state = Json::parse(br#"{"event":"epoch-2","trackKey":"track","status":"Playing","rate":1.5,"position":2200000,"length":9000000}"#).unwrap();
        let state = playback(&state).unwrap();
        assert_eq!(state.clock.position, 2200);
        assert_eq!(state.clock.duration, 9000);
        assert_eq!(state.clock.rate, 1.5);

        let response = Json::parse(br#"{"status":"ready","lines":[{"start":1200,"end":4000,"text":"After glow","words":[[1200,2000,"After "],[2000,4000,"glow"]]}]}"#).unwrap();
        let timeline = lyrics(&response).unwrap();
        let (_, line) = timeline.at(state.clock.position).unwrap();
        assert_eq!(
            &line.text[line.word_at(state.clock.position).unwrap().bytes.clone()],
            "glow"
        );

        let invalid = Json::parse(br#"{"status":"ready","lines":{}}"#).unwrap();
        assert!(lyrics(&invalid).is_err());
    }
}
