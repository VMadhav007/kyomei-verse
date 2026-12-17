//! Session-bus calls run exclusively on background workers. GIO owns the
//! shared connection. Each reply and extracted value owns one GLib reference.
use super::{Clock, Command, Control, Playback};
use std::{
    ffi::{CStr, CString, c_char, c_void},
    ptr,
    time::Instant,
};

type Ptr = *mut c_void;
type Str = *const c_char;
const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &CStr = c"/org/mpris/MediaPlayer2";
const PLAYER: &CStr = c"org.mpris.MediaPlayer2.Player";

#[link(name = "libgio-2.0.so.0", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn g_dbus_connection_set_exit_on_close(bus: Ptr, exit: i32);
    fn g_bus_get_sync(kind: i32, cancel: Ptr, error: Ptr) -> Ptr;
    fn g_dbus_connection_call_sync(
        bus: Ptr,
        name: Str,
        path: Str,
        iface: Str,
        method: Str,
        args: Ptr,
        result_type: Str,
        flags: i32,
        timeout: i32,
        cancel: Ptr,
        error: Ptr,
    ) -> Ptr;
}
#[link(name = "libglib-2.0.so.0", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn g_variant_is_object_path(path: Str) -> i32;
    fn g_variant_new(fmt: Str, ...) -> Ptr;
    fn g_variant_unref(v: Ptr);
    fn g_variant_lookup_value(v: Ptr, key: Str, ty: Str) -> Ptr;
    fn g_variant_get_child_value(v: Ptr, i: usize) -> Ptr;
    fn g_variant_n_children(v: Ptr) -> usize;
    fn g_variant_get_string(v: Ptr, len: *mut usize) -> Str;
    fn g_variant_get_int64(v: Ptr) -> i64;
    fn g_variant_get_boolean(v: Ptr) -> i32;
    fn g_variant_get_double(v: Ptr) -> f64;
    fn g_variant_get_size(v: Ptr) -> usize;
}
fn valid_track(path: &str) -> bool {
    path != "/org/mpris/MediaPlayer2/TrackList/NoTrack"
        && CString::new(path).is_ok_and(|p| unsafe { g_variant_is_object_path(p.as_ptr()) != 0 })
}

struct Value(Ptr);
impl Drop for Value {
    fn drop(&mut self) {
        unsafe { g_variant_unref(self.0) }
    }
}
impl Value {
    fn owned(p: Ptr) -> Option<Self> {
        if p.is_null() { None } else { Some(Self(p)) }
    }
    fn get(&self, key: &CStr, ty: &CStr) -> Option<Self> {
        Self::owned(unsafe { g_variant_lookup_value(self.0, key.as_ptr(), ty.as_ptr()) })
    }
    fn child(&self, i: usize) -> Self {
        Self(unsafe { g_variant_get_child_value(self.0, i) })
    }
    fn strings(&self, limit: usize) -> impl Iterator<Item = String> + '_ {
        (0..unsafe { g_variant_n_children(self.0) }.min(limit)).map(|i| self.child(i).text())
    }
    fn text(&self) -> String {
        let mut n = 0;
        let raw = unsafe { g_variant_get_string(self.0, &mut n) };
        if n > 16384 || raw.is_null() {
            return String::new();
        }
        unsafe { CStr::from_ptr(raw) }
            .to_string_lossy()
            .into_owned()
    }
    fn string(&self, key: &CStr) -> String {
        self.get(key, c"s").map_or_else(String::new, |v| v.text())
    }
    fn flag(&self, key: &CStr) -> bool {
        self.get(key, c"b")
            .is_some_and(|v| unsafe { g_variant_get_boolean(v.0) != 0 })
    }
    fn millis(&self, key: &CStr) -> u64 {
        self.get(key, c"x").map_or(0, |v| unsafe {
            g_variant_get_int64(v.0).max(0) as u64 / 1000
        })
    }
}

pub(super) struct Bus(Ptr);
impl Drop for Bus {
    fn drop(&mut self) {
        unsafe { crate::native::g_object_unref(self.0) }
    }
}
impl Bus {
    pub fn open() -> Option<Self> {
        let bus = unsafe { g_bus_get_sync(2, ptr::null_mut(), ptr::null_mut()) };
        if bus.is_null() {
            return None;
        }
        unsafe { g_dbus_connection_set_exit_on_close(bus, 0) };
        Some(Self(bus))
    }
    // GIO consumes floating parameter tuples. NO_AUTO_START prevents playback
    // polling from launching applications that have already exited.
    fn call(
        &self,
        name: &CStr,
        path: &CStr,
        iface: &CStr,
        method: &CStr,
        args: Ptr,
        result: &CStr,
    ) -> Option<Value> {
        let v = Value::owned(unsafe {
            g_dbus_connection_call_sync(
                self.0,
                name.as_ptr(),
                path.as_ptr(),
                iface.as_ptr(),
                method.as_ptr(),
                args,
                result.as_ptr(),
                1,
                450,
                ptr::null_mut(),
                ptr::null_mut(),
            )
        })?;
        (unsafe { g_variant_get_size(v.0) } <= 1024 * 1024).then_some(v)
    }
    fn names(&self) -> Option<Vec<String>> {
        let names = self
            .call(
                c"org.freedesktop.DBus",
                c"/org/freedesktop/DBus",
                c"org.freedesktop.DBus",
                c"ListNames",
                ptr::null_mut(),
                c"(as)",
            )?
            .child(0);
        Some(
            names
                .strings(4096)
                .filter(|s| s.starts_with(PREFIX) && s != "org.mpris.MediaPlayer2.playerctld")
                .take(16)
                .collect(),
        )
    }
    fn state(&self, name: &str) -> Option<Playback> {
        let dest = CString::new(name).ok()?;
        let args = unsafe { g_variant_new(c"(s)".as_ptr(), PLAYER.as_ptr()) };
        let props = self
            .call(
                &dest,
                PATH,
                c"org.freedesktop.DBus.Properties",
                c"GetAll",
                args,
                c"(a{sv})",
            )?
            .child(0);
        let meta = props.get(c"Metadata", c"a{sv}")?;
        let title = meta.string(c"xesam:title");
        if title.is_empty() {
            return None;
        }
        let artist = meta
            .get(c"xesam:artist", c"as")
            .map(|a| a.strings(8).collect::<Vec<_>>().join(" · "))
            .unwrap_or_default();
        let album = meta.string(c"xesam:album");
        if [title.len(), album.len(), artist.len()]
            .into_iter()
            .any(|n| n > 4096)
        {
            return None;
        }
        let track = meta
            .get(c"mpris:trackid", c"o")
            // Spotify exposes the object path as a string on Linux.
            .or_else(|| meta.get(c"mpris:trackid", c"s"))
            .map(|v| v.text())
            .filter(|path| valid_track(path))
            .unwrap_or_default();
        let duration = meta.millis(c"mpris:length");
        let position = props.millis(c"Position");
        let playing = props.string(c"PlaybackStatus") == "Playing";
        let rate = props
            .get(c"Rate", c"d")
            .map(|v| unsafe { g_variant_get_double(v.0) })
            .filter(|r| r.is_finite() && *r > 0. && *r <= 16.)
            .unwrap_or(1.);
        let key = format!("{name}\0{track}\0{title}\0{artist}\0{album}");
        let control = props.flag(c"CanControl");
        Some(Playback {
            event: key.clone(),
            key,
            player: name.into(),
            seek: control && props.flag(c"CanSeek") && !track.is_empty() && duration > 0,
            toggle: control && props.flag(if playing { c"CanPause" } else { c"CanPlay" }),
            previous: control && props.flag(c"CanGoPrevious"),
            next: control && props.flag(c"CanGoNext"),
            source: {
                let mut source = name
                    .trim_start_matches(PREFIX)
                    .split('.')
                    .next()
                    .unwrap_or(name)
                    .to_owned();
                if let Some(first) = source.get_mut(..1) {
                    first.make_ascii_uppercase()
                }
                source
            },
            track,
            title,
            artist,
            album,
            artwork: meta.string(c"mpris:artUrl"),
            playing,
            clock: Clock {
                anchor: Instant::now(),
                position,
                duration,
                rate: if playing { rate } else { 0. },
            },
        })
    }
    pub fn current(&self, preferred: &str) -> Option<Playback> {
        // During uninterrupted playback one GetAll is sufficient.
        let mut paused = if preferred.is_empty() {
            None
        } else {
            self.state(preferred)
        };
        if paused.as_ref().is_some_and(|s| s.playing) {
            return paused;
        }
        let mut names = self.names()?;
        names.sort_by_key(|n| !n.eq_ignore_ascii_case("org.mpris.MediaPlayer2.spotify"));
        for name in names.into_iter().filter(|name| name != preferred) {
            if let Some(state) = self.state(&name) {
                if state.playing {
                    return Some(state);
                }
                if paused.is_none() {
                    paused = Some(state)
                }
            }
        }
        paused
    }
    pub fn control(&self, cmd: &Command) -> Option<()> {
        let dest = CString::new(cmd.player.as_str()).ok()?;
        let mut args = ptr::null_mut();
        let method = match cmd.control {
            Control::Play => c"Play",
            Control::Pause => c"Pause",
            Control::Previous => c"Previous",
            Control::Next => c"Next",
            Control::Seek(ms) => {
                if !valid_track(&cmd.track) {
                    return None;
                }
                let track = CString::new(cmd.track.as_str()).ok()?;
                let us = i64::try_from(ms.checked_mul(1000)?).ok()?;
                args = unsafe { g_variant_new(c"(ox)".as_ptr(), track.as_ptr(), us) };
                c"SetPosition"
            }
        };
        self.call(&dest, PATH, PLAYER, method, args, c"()")
            .map(|_| ())
    }
}

#[test]
#[ignore = "requires tests/mpris.py on a private session bus"]
fn fixture_controls() {
    let bus = Bus::open().unwrap();
    let name = "org.mpris.MediaPlayer2.KyomeiFixture";
    let read = || bus.state(name).unwrap();
    let first = bus.current(name).unwrap();
    assert_eq!(first.player, name);
    assert_eq!(first.artist, "Artist · Guest");
    assert_eq!(first.clock.duration, 180000);
    assert_eq!(first.clock.position, 2400);
    assert!(first.toggle && first.previous && first.next && first.seek);
    let send = |control| {
        bus.control(&Command {
            player: name.into(),
            track: read().track,
            control,
        })
        .unwrap()
    };
    send(Control::Pause);
    assert_eq!(read().clock.rate, 0.);
    send(Control::Play);
    assert!(read().playing);
    send(Control::Seek(7777));
    assert_eq!(read().clock.position, 7777);
    send(Control::Next);
    assert_ne!(first.key, read().key);
    assert!(read().seek);
    send(Control::Seek(12345));
    assert_eq!(read().clock.position, 12345);
    send(Control::Previous);
    assert_eq!(first.key, read().key);

    // Exercise the same queue and capability checks that the dock uses.
    let mut state = crate::State::new(false);
    state.bridge = Some(super::Bridge::connect(|| {}, false));
    let wait = |state: &mut crate::State, ready: fn(&Playback) -> bool| {
        let deadline = Instant::now() + std::time::Duration::from_secs(3);
        loop {
            state.process_events();
            if state.playback.as_deref().is_some_and(ready) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "player did not acknowledge control"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    use crate::view::Action;
    wait(&mut state, |p| p.playing);
    for action in [Action::Toggle, Action::Prev, Action::Next, Action::Seek] {
        assert!(state.enabled(action));
    }
    state.control(Action::Toggle, None);
    wait(&mut state, |p| !p.playing);
    state.control(Action::Next, None);
    wait(&mut state, |p| p.title == "Song 2");
    state.control(Action::Seek, Some(6789));
    wait(&mut state, |p| p.clock.position == 6789);
    state.control(Action::Prev, None);
    wait(&mut state, |p| p.title == "Song 1");
    state.control(Action::Toggle, None);
    wait(&mut state, |p| p.playing);
}

#[test]
fn seek_requires_a_real_object_path() {
    assert!(valid_track("/org/mpris/MediaPlayer2/track/abc"));
    for id in [
        "",
        "spotify:track:abc",
        "/bad path",
        "/org/mpris/MediaPlayer2/TrackList/NoTrack",
    ] {
        assert!(!valid_track(id));
    }
}
