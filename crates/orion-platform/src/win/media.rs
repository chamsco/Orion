//! Now-playing via Windows' system media controls (the same source as the
//! volume flyout). Works for any app that publishes to it: Spotify, browsers,
//! most players. A worker thread polls; the UI thread only reads a snapshot.
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

#[derive(Debug, Clone, Default)]
pub struct Artwork {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Dominant colour, for the panel's background glow.
    pub accent: (u8, u8, u8),
}

#[derive(Debug, Clone, Default)]
pub struct MediaSnapshot {
    pub has_session: bool,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
    /// Changes whenever the track changes; use it to know when to rebuild artwork.
    pub track_rev: u64,
    pub artwork: Option<Arc<Artwork>>,
    /// The app playing it (its AppUserModelID, e.g. `Spotify.exe`,
    /// `MSEdge`, or a packaged app's `Package_x!App`).
    pub source: String,
}

#[derive(Debug, Clone, Copy)]
pub enum MediaCommand {
    PlayPause,
    Next,
    Previous,
}

pub struct MediaHandle {
    pub snapshot: Arc<Mutex<MediaSnapshot>>,
    tx: Sender<MediaCommand>,
}

impl MediaHandle {
    pub fn send(&self, c: MediaCommand) {
        let _ = self.tx.send(c);
    }
}

pub fn spawn() -> MediaHandle {
    let snapshot = Arc::new(Mutex::new(MediaSnapshot::default()));
    let (tx, rx) = channel();
    let snap = snapshot.clone();
    std::thread::Builder::new()
        .name("orion-media".into())
        .spawn(move || worker(snap, rx))
        .expect("spawn media thread");
    MediaHandle { snapshot, tx }
}

fn worker(snap: Arc<Mutex<MediaSnapshot>>, rx: Receiver<MediaCommand>) {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let mut mgr: Option<GlobalSystemMediaTransportControlsSessionManager> = None;
    let mut last_key = String::new();
    let mut rev = 0u64;
    loop {
        if mgr.is_none() {
            mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().ok().and_then(|o| o.join().ok());
        }
        let session = mgr.as_ref().and_then(|m| m.GetCurrentSession().ok());
        match rx.recv_timeout(Duration::from_millis(700)) {
            Ok(cmd) => {
                if let Some(s) = &session {
                    run_command(s, cmd);
                }
                continue; // refresh immediately on the next pass
            }
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        let Some(s) = session else {
            *snap.lock().unwrap() = MediaSnapshot { track_rev: rev, ..Default::default() };
            continue;
        };
        match read(&s) {
            Ok(mut cur) => {
                let key = format!("{}\u{1}{}", cur.title, cur.artist);
                if key != last_key {
                    last_key = key;
                    rev += 1;
                    cur.artwork = artwork(&s).map(Arc::new);
                } else {
                    cur.artwork = snap.lock().unwrap().artwork.clone();
                }
                cur.track_rev = rev;
                *snap.lock().unwrap() = cur;
            }
            Err(e) => tracing::debug!("media read failed: {e}"),
        }
    }
}

fn run_command(s: &GlobalSystemMediaTransportControlsSession, c: MediaCommand) {
    let r = match c {
        MediaCommand::PlayPause => s.TryTogglePlayPauseAsync().and_then(|o| o.join()),
        MediaCommand::Next => s.TrySkipNextAsync().and_then(|o| o.join()),
        MediaCommand::Previous => s.TrySkipPreviousAsync().and_then(|o| o.join()),
    };
    if let Err(e) = r {
        tracing::debug!("media command {c:?} failed: {e}");
    }
}

fn read(s: &GlobalSystemMediaTransportControlsSession) -> windows::core::Result<MediaSnapshot> {
    let props = s.TryGetMediaPropertiesAsync()?.join()?;
    let tl = s.GetTimelineProperties()?;
    let playing = s.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing;
    let ms = |t: windows::Foundation::TimeSpan| (t.duration.max(0) / 10_000) as u64;
    let start = ms(tl.StartTime()?);
    let end = ms(tl.EndTime()?);
    let pos = ms(tl.Position()?);
    Ok(MediaSnapshot {
        has_session: true,
        title: props.Title()?.to_string_lossy(),
        artist: props.Artist()?.to_string_lossy(),
        playing,
        position_ms: pos.saturating_sub(start),
        duration_ms: end.saturating_sub(start),
        track_rev: 0,
        artwork: None,
        source: s.SourceAppUserModelId().map(|h| h.to_string_lossy()).unwrap_or_default(),
    })
}

fn artwork(s: &GlobalSystemMediaTransportControlsSession) -> Option<Artwork> {
    let props = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let thumb: IRandomAccessStreamReference = props.Thumbnail().ok()?;
    let stream = thumb.OpenReadAsync().ok()?.join().ok()?;
    let size = stream.Size().ok()? as u32;
    if size == 0 || size > 8 * 1024 * 1024 {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    reader.LoadAsync(size).ok()?.join().ok()?;
    let mut buf = vec![0u8; size as usize];
    reader.ReadBytes(&mut buf).ok()?;
    let img = image::load_from_memory(&buf).ok()?.thumbnail(160, 160).to_rgba8();
    let accent = crate::palette::accent_from_rgba(img.as_raw(), img.width(), img.height());
    Some(Artwork { width: img.width(), height: img.height(), rgba: img.into_raw(), accent })
}
