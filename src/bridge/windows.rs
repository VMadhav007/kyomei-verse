//! Windows Global System Media Transport Controls. All WinRT work stays on
//! the bridge workers, including thumbnail reads and asynchronous commands.
use super::{Clock, Command, Control, Playback};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use windows::{
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Storage::Streams::DataReader,
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
};

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

// Release WinRT objects before uninitializing the worker's apartment.
pub(super) struct Bus {
    manager: Manager,
    _apartment: Apartment,
}

fn metadata(session: &Session) -> Option<(String, String, String, String, Properties)> {
    let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let title = props.Title().ok()?.to_string_lossy();
    let artist = props.Artist().ok()?.to_string_lossy();
    let album = props.AlbumTitle().ok()?.to_string_lossy();
    if [&title, &artist, &album]
        .iter()
        .any(|s| s.len() > 4096 || s.contains('\0'))
    {
        return None;
    }
    let player = session.SourceAppUserModelId().ok()?.to_string_lossy();
    let key = format!("{player}\0{title}\0{artist}\0{album}");
    Some((key, title, artist, album, props))
}

impl Bus {
    pub(super) fn open() -> Option<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.ok()?;
        let apartment = Apartment;
        Some(Self {
            manager: Manager::RequestAsync().ok()?.join().ok()?,
            _apartment: apartment,
        })
    }

    pub(super) fn current(&self, _: &str) -> Option<Playback> {
        let session = self.manager.GetCurrentSession().ok()?;
        let player = session.SourceAppUserModelId().ok()?.to_string_lossy();
        let (key, title, artist, album, props) = metadata(&session)?;
        let info = session.GetPlaybackInfo().ok()?;
        let controls = info.Controls().ok()?;
        let playing = info.PlaybackStatus().ok()? == Status::Playing;
        let rate = if playing {
            info.PlaybackRate()
                .and_then(|r| r.Value())
                .ok()
                .filter(|r| *r > 0. && *r <= 16.)
                .unwrap_or(1.)
        } else {
            0.
        };
        let mut position = 0;
        let mut duration = 0;
        if let Ok(timeline) = session.GetTimelineProperties() {
            let start = timeline.StartTime().map_or(0, |t| t.Duration);
            let millis = |ticks: i64| ticks.saturating_sub(start).max(0) as u64 / 10_000;
            duration = timeline.EndTime().map_or(0, |t| millis(t.Duration));
            position = timeline.Position().map_or(0, |t| millis(t.Duration));
            // Windows reports the position at LastUpdatedTime, often only on
            // pause or seek. Advance it before anchoring the monotonic clock.
            if playing && let Ok(stamp) = timeline.LastUpdatedTime() {
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .ok()?
                    .as_millis() as u64;
                let unix_ms = stamp.UniversalTime / 10_000 - 11_644_473_600_000;
                if unix_ms > 0 {
                    let elapsed = now.saturating_sub(unix_ms as u64);
                    position = position.saturating_add((elapsed as f64 * rate) as u64);
                }
            }
        }
        let artwork = if props.Thumbnail().is_ok() {
            format!("session:{key}")
        } else {
            String::new()
        };
        Some(Playback {
            event: key.clone(),
            track: key.clone(),
            key,
            source: player.split('!').next().unwrap_or(&player).to_owned(),
            player,
            title,
            artist,
            album,
            artwork,
            playing,
            clock: Clock {
                anchor: Instant::now(),
                position,
                duration,
                rate,
            },
            toggle: controls.IsPlayPauseToggleEnabled().unwrap_or(false)
                || if playing {
                    controls.IsPauseEnabled()
                } else {
                    controls.IsPlayEnabled()
                }
                .unwrap_or(false),
            previous: controls.IsPreviousEnabled().unwrap_or(false),
            next: controls.IsNextEnabled().unwrap_or(false),
            seek: duration > 0 && controls.IsPlaybackPositionEnabled().unwrap_or(false),
        })
    }

    pub(super) fn control(&self, command: &Command) -> Option<()> {
        let session = self.manager.GetCurrentSession().ok()?;
        if session.SourceAppUserModelId().ok()?.to_string_lossy() != command.player {
            return None;
        }
        let result = match command.control {
            Control::Toggle => {
                let info = session.GetPlaybackInfo().ok()?;
                if info.Controls().ok()?.IsPlayPauseToggleEnabled().ok()? {
                    session.TryTogglePlayPauseAsync()
                } else if info.PlaybackStatus().ok()? == Status::Playing {
                    session.TryPauseAsync()
                } else {
                    session.TryPlayAsync()
                }
            }
            Control::Next => session.TrySkipNextAsync(),
            Control::Previous => session.TrySkipPreviousAsync(),
            Control::Seek(ms) => {
                if metadata(&session)?.0 != command.track {
                    return None;
                }
                let start = session
                    .GetTimelineProperties()
                    .ok()?
                    .StartTime()
                    .ok()?
                    .Duration;
                let ticks = i64::try_from(ms.checked_mul(10_000)?).ok()?;
                session.TryChangePlaybackPositionAsync(start.checked_add(ticks)?)
            }
        };
        result.ok()?.join().ok()?.then_some(())
    }
}

pub(super) fn artwork(key: &str) -> Option<Vec<u8>> {
    let bus = Bus::open()?;
    let session = bus.manager.GetCurrentSession().ok()?;
    let (current, _, _, _, props) = metadata(&session)?;
    if current != key {
        return None;
    }
    let stream = props.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
    let size = usize::try_from(stream.Size().ok()?).ok()?;
    if !(1..=crate::view::MAX_COVER).contains(&size) {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0).ok()?).ok()?;
    if reader.LoadAsync(size as u32).ok()?.join().ok()? as usize != size {
        return None;
    }
    let mut bytes = vec![0; size];
    reader.ReadBytes(&mut bytes).ok()?;
    Some(bytes)
}
