#[cfg(unix)]
mod mpris;
#[cfg(unix)]
use mpris as platform;
#[cfg(windows)]
#[path = "bridge/windows.rs"]
mod platform;
use crate::timeline::{Clock, MAX_LRC, Timeline};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::io::{self, Read};
use std::marker::PhantomData;
use std::process::{Command as Process, Stdio};
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const MAX_REPLY: usize = 1024 * 1024;

pub struct Playback {
    pub event: String,
    pub key: String,
    pub player: String,
    pub track: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub artwork: String,
    pub source: String,
    pub clock: Clock,
    pub playing: bool,
    pub toggle: bool,
    pub previous: bool,
    pub next: bool,
    pub seek: bool,
}

pub enum Event {
    Artwork(String, String, Vec<u8>),
    Playback(Box<Playback>),
    Disconnected,
    Lyrics(String, Result<Timeline, &'static str>),
    ControlFailed,
}

pub enum Control {
    Toggle,
    Previous,
    Next,
    Seek(u64),
}

struct Command {
    control: Control,
    player: String,
    track: String,
}

// A slow worker needs only the newest track. A single wake token keeps
// submissions nonblocking, including when the UI is draining bridge events.
struct Latest<T> {
    slot: Arc<Mutex<Option<T>>>,
    signal: mpsc::SyncSender<()>,
}

impl<T> Latest<T> {
    fn channel() -> (Self, impl Iterator<Item = T>) {
        let (signal, ready) = mpsc::sync_channel(1);
        let slot = Arc::new(Mutex::new(None));
        let pending = Arc::clone(&slot);
        (
            Self { slot, signal },
            ready
                .into_iter()
                .filter_map(move |_| pending.lock().unwrap().take()),
        )
    }

    fn submit(&self, value: T) {
        *self.slot.lock().unwrap() = Some(value);
        let _ = self.signal.try_send(());
    }
}

struct Query {
    key: String,
    title: String,
    artist: String,
    album: String,
    duration: u64,
}
pub struct Bridge {
    pub events: mpsc::Receiver<Event>,
    lookup: Latest<Query>,
    commands: mpsc::SyncSender<Command>,
    stopped: Arc<AtomicBool>,
    feed: JoinHandle<()>,
}
impl Bridge {
    pub fn connect(wake: fn(), online: bool) -> Self {
        let (events, receiver) = mpsc::sync_channel(4);
        let (commands, controls) = mpsc::sync_channel(8);
        let (lookup, queries) = Latest::<Query>::channel();
        let (art, covers) = Latest::<(String, String)>::channel();
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = stopped.clone();
        // Some players acknowledge a command before publishing their new metadata.
        // Schedule one short follow-up sample without increasing steady-state polling.
        let control_refresh = Arc::new(AtomicBool::new(false));
        let pending_refresh = control_refresh.clone();
        let notify = events.clone();
        let feed = thread::spawn(move || {
            let mut preferred = String::new();
            let mut last_art = None;
            let mut disconnected = false;
            let mut bus = None;
            while !stop.load(Ordering::Relaxed) {
                if bus.is_none() {
                    bus = platform::Bus::open();
                }
                let state = bus.as_ref().and_then(|bus| bus.current(&preferred));
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                if let Some(state) = state {
                    preferred.clone_from(&state.player);
                    disconnected = false;
                    let job = (state.key.clone(), state.artwork.clone());
                    let playing = state.playing;
                    if notify.send(Event::Playback(Box::new(state))).is_err() {
                        break;
                    }
                    wake();
                    if last_art.as_ref() != Some(&job) {
                        if !job.1.is_empty() {
                            art.submit(job.clone())
                        }
                        last_art = Some(job);
                    }
                    let wait = if pending_refresh.swap(false, Ordering::Relaxed) {
                        100
                    } else if playing {
                        500
                    } else {
                        1000
                    };
                    thread::park_timeout(Duration::from_millis(wait));
                } else {
                    if !disconnected {
                        if notify.send(Event::Disconnected).is_err() {
                            break;
                        }
                        wake();
                        disconnected = true;
                        last_art = None;
                    }
                    bus = None;
                    thread::park_timeout(Duration::from_secs(2));
                }
            }
        });
        let notify = events.clone();
        let stop = stopped.clone();
        thread::spawn(move || {
            for (key, uri) in covers {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                if let Some(bytes) = load_artwork(&uri, online) {
                    if notify.send(Event::Artwork(key, uri, bytes)).is_err() {
                        break;
                    }
                    wake();
                }
            }
        });
        let notify = events.clone();
        let stop = stopped.clone();
        thread::spawn(move || {
            for q in queries {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let result = if online {
                    lyrics(&q)
                } else {
                    Err("Open a local LRC file.")
                };
                if notify.send(Event::Lyrics(q.key, result)).is_err() {
                    break;
                }
                wake();
                // Bound requests when a user skips many tracks.
                thread::sleep(Duration::from_secs(1));
            }
        });
        let stop = stopped.clone();
        let refresh = feed.thread().clone();
        thread::spawn(move || {
            let mut bus = None;
            for command in controls {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                if bus.is_none() {
                    bus = platform::Bus::open();
                }
                if bus.as_ref().and_then(|b| b.control(&command)).is_none() {
                    bus = None;
                    if events.send(Event::ControlFailed).is_err() {
                        break;
                    }
                    wake();
                }
                control_refresh.store(true, Ordering::Relaxed);
                refresh.unpark();
            }
        });
        Self {
            events: receiver,
            lookup,
            commands,
            stopped,
            feed,
        }
    }
    pub fn lookup(&self, p: &Playback) {
        self.lookup.submit(Query {
            key: p.key.clone(),
            title: p.title.clone(),
            artist: p.artist.split(" · ").next().unwrap_or_default().into(),
            album: p.album.clone(),
            duration: p.clock.duration,
        });
    }
    pub fn command(&self, state: &Playback, control: Control) -> bool {
        self.commands
            .try_send(Command {
                control,
                player: state.player.clone(),
                track: state.track.clone(),
            })
            .is_ok()
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        self.feed.thread().unpark();
    }
}

fn bounded_output(command: &mut Process, limit: usize) -> Option<Vec<u8>> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut bytes = Vec::new();
    let result = child
        .stdout
        .take()
        .unwrap()
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes);
    if result.is_err() || bytes.len() > limit {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    child.wait().ok()?.success().then_some(bytes)
}

fn download(uri: &str, limit: usize) -> Option<Vec<u8>> {
    if !uri.starts_with("https://") || uri.len() > 32768 {
        return None;
    }
    bounded_output(
        Process::new("curl").args([
            "--disable",
            "--globoff",
            "--silent",
            "--fail",
            "--proto",
            "=https",
            "--connect-timeout",
            "3",
            "--max-time",
            "8",
            "--max-filesize",
            &limit.to_string(),
            "--user-agent",
            concat!(
                "KyomeiVerse/",
                env!("CARGO_PKG_VERSION"),
                " (https://github.com/VMadhav007/kyomei-verse)"
            ),
            "--",
            uri,
        ]),
        limit,
    )
}

fn load_artwork(uri: &str, online: bool) -> Option<Vec<u8>> {
    #[cfg(windows)]
    if let Some(key) = uri.strip_prefix("session:") {
        return platform::artwork(key);
    }
    #[cfg(unix)]
    if let Some(path) = uri.strip_prefix("file://").filter(|p| p.starts_with('/')) {
        use std::os::unix::ffi::OsStringExt;
        let mut bytes = path.bytes();
        let mut decoded = Vec::new();
        while let Some(b) = bytes.next() {
            decoded.push(if b == b'%' {
                let mut digit = || (bytes.next()? as char).to_digit(16);
                (digit()? * 16 + digit()?) as u8
            } else {
                b
            });
        }
        let path = std::path::PathBuf::from(std::ffi::OsString::from_vec(decoded));
        if !path.is_file() {
            return None;
        }
        let mut data = Vec::new();
        std::fs::File::open(path)
            .ok()?
            .take(crate::view::MAX_COVER as u64 + 1)
            .read_to_end(&mut data)
            .ok()?;
        return (data.len() <= crate::view::MAX_COVER).then_some(data);
    }
    if !online {
        return None;
    }
    download(uri, crate::view::MAX_COVER)
}

fn invalid_reply() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid lyric response")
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

fn lyrics(q: &Query) -> Result<Timeline, &'static str> {
    if q.artist.is_empty() || q.title.is_empty() {
        return Err("No synced lyrics found.");
    }
    let query = format!(
        "track_name={}&artist_name={}",
        encode(&q.title),
        encode(&q.artist)
    );
    if !q.album.is_empty() && q.duration > 0 {
        let url = format!(
            "https://lrclib.net/api/get?{query}&album_name={}&duration={}",
            encode(&q.album),
            (q.duration + 500) / 1000
        );
        if let Some(data) = download(&url, MAX_REPLY)
            && let Ok(json) = Json::parse(&data)
        {
            if json.value().boolean(c"instrumental") {
                return Err("This track is instrumental.");
            }
            if let Some(t) = timed(json.value(), q.duration) {
                return Ok(t);
            }
        }
    }
    let data = download(&format!("https://lrclib.net/api/search?{query}"), MAX_REPLY)
        .ok_or("The lyrics service is offline.")?;
    let json = Json::parse(&data).map_err(|_| "Invalid lyrics response.")?;
    select(&json, q).ok_or("No synced lyrics found.")
}
fn timed(v: Value<'_>, duration: u64) -> Option<Timeline> {
    let lrc = v.string(c"syncedLyrics");
    if lrc.is_empty() || lrc.len() > MAX_LRC {
        return None;
    }
    Timeline::parse(&lrc, (duration != 0).then_some(duration))
}
fn select(json: &Json, q: &Query) -> Option<Timeline> {
    let mut matches: Vec<_> = json
        .value()
        .items()
        .take(25)
        .filter_map(|item| {
            if item.string(c"trackName").to_lowercase() != q.title.to_lowercase() {
                return None;
            }
            let delta = if q.duration == 0 {
                0
            } else {
                ((item.get(c"duration")?.number() * 1000.) as u64).abs_diff(q.duration)
            };
            if delta > 5000 {
                return None;
            }
            Some((delta, item))
        })
        .collect();
    matches.sort_by_key(|x| x.0);
    matches.into_iter().find_map(|(_, v)| timed(v, q.duration))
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
    fn number(self) -> f64 {
        unsafe { json_object_get_double(self.0.as_ptr()) }
    }
    fn string(self, key: &CStr) -> String {
        self.get(key).map(Self::text).unwrap_or_default()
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

#[cfg_attr(
    unix,
    link(name = "libjson-c.so.5", kind = "dylib", modifiers = "+verbatim")
)]
#[cfg_attr(windows, link(name = "json-c"))]
unsafe extern "C" {
    fn json_tokener_parse(text: *const c_char) -> *mut c_void;
    fn json_object_put(object: *mut c_void) -> c_int;
    fn json_object_object_get_ex(
        object: *mut c_void,
        key: *const c_char,
        value: *mut *mut c_void,
    ) -> c_int;
    fn json_object_get_string(object: *mut c_void) -> *const c_char;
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
    fn slow_worker_only_receives_latest_job() {
        let (queue, mut jobs) = Latest::channel();
        for i in 0..10000 {
            queue.submit(i);
        }
        assert_eq!(jobs.next(), Some(9999));
        queue.submit(10000);
        drop(queue);
        assert_eq!(jobs.collect::<Vec<_>>(), vec![10000]);
    }

    #[cfg(unix)]
    #[test]
    fn output_limit_is_inclusive() {
        assert_eq!(
            bounded_output(Process::new("printf").arg("abcd"), 4).unwrap(),
            b"abcd"
        );
        assert!(bounded_output(Process::new("printf").arg("abcde"), 4).is_none());
    }

    #[test]
    fn direct_lyrics_choose_synced_version_with_matching_length() {
        let json=Json::parse(br#"[{"trackName":"Example","duration":50,"syncedLyrics":"[00:01]Wrong"},{"trackName":"Example","duration":20,"syncedLyrics":"[00:01]Right"}]"#).unwrap();
        let q = Query {
            key: String::new(),
            title: "Example".into(),
            artist: "Band".into(),
            album: String::new(),
            duration: 20000,
        };
        let timeline = select(&json, &q).unwrap();
        assert_eq!(timeline.at(1500).unwrap().1.text, "Right");
        assert_eq!(timeline.duration, 20000);
        assert_eq!(encode("a & b"), "a%20%26%20b");
    }
    #[test]
    #[ignore = "uses the public LRCLIB API"]
    fn online_sample() {
        let q = Query {
            key: String::new(),
            title: "Yellow".into(),
            artist: "Coldplay".into(),
            album: "Parachutes".into(),
            duration: 269000,
        };
        let timeline = lyrics(&q).unwrap();
        assert!(timeline.lines.len() > 5);
    }

    #[test]
    fn offline_rejects_remote_covers_and_devices() {
        assert!(load_artwork("https://example.invalid/art", false).is_none());
        assert!(load_artwork("file:///dev/zero", true).is_none());
    }
}
