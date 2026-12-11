//! Quick settings: speaker volume and mute, microphone mute, Wi-Fi and
//! Bluetooth state (and switching them), lock and power. A worker thread
//! owns the audio/radio objects; the UI reads a snapshot and sends commands.
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Networking::Connectivity::NetworkInformation;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eCapture, eConsole, eRender, EDataFlow, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct QsState {
    pub volume: f32,
    pub muted: bool,
    pub mic_present: bool,
    pub mic_muted: bool,
    pub wifi_present: bool,
    pub wifi_on: bool,
    /// Network name when connected over Wi-Fi.
    pub ssid: String,
    /// 0..=4, when connected over Wi-Fi.
    pub bars: u8,
    pub online: bool,
    pub bt_present: bool,
    pub bt_on: bool,
}

#[derive(Debug, Clone, Copy)]
pub enum QsCommand {
    SetVolume(f32),
    ToggleMute,
    ToggleMic,
    SetWifi(bool),
    SetBluetooth(bool),
}

pub struct QsHandle {
    pub state: Arc<Mutex<QsState>>,
    tx: Sender<QsCommand>,
}

impl QsHandle {
    pub fn send(&self, c: QsCommand) {
        let _ = self.tx.send(c);
    }
}

pub fn spawn() -> QsHandle {
    let state = Arc::new(Mutex::new(QsState::default()));
    let (tx, rx) = channel();
    let s = state.clone();
    let _ = std::thread::Builder::new().name("orion-qs".into()).spawn(move || worker(s, rx));
    QsHandle { state, tx }
}

fn endpoint(flow: EDataFlow) -> Option<IAudioEndpointVolume> {
    unsafe {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let dev = en.GetDefaultAudioEndpoint(flow, eConsole).ok()?;
        dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()
    }
}

fn radio(kind: RadioKind) -> Option<Radio> {
    let list = Radio::GetRadiosAsync().ok()?.join().ok()?;
    list.into_iter().find(|r| r.Kind().ok() == Some(kind))
}

fn read() -> QsState {
    let mut s = QsState::default();
    if let Some(v) = endpoint(eRender) {
        unsafe {
            s.volume = v.GetMasterVolumeLevelScalar().unwrap_or(0.0);
            s.muted = v.GetMute().map(|b| b.as_bool()).unwrap_or(false);
        }
    }
    if let Some(m) = endpoint(eCapture) {
        s.mic_present = true;
        s.mic_muted = unsafe { m.GetMute().map(|b| b.as_bool()).unwrap_or(false) };
    }
    if let Some(r) = radio(RadioKind::WiFi) {
        s.wifi_present = true;
        s.wifi_on = r.State().ok() == Some(RadioState::On);
    }
    if let Some(r) = radio(RadioKind::Bluetooth) {
        s.bt_present = true;
        s.bt_on = r.State().ok() == Some(RadioState::On);
    }
    if let Ok(p) = NetworkInformation::GetInternetConnectionProfile() {
        s.online = true;
        if p.IsWlanConnectionProfile().unwrap_or(false) {
            s.ssid = p.ProfileName().map(|h| h.to_string_lossy()).unwrap_or_default();
            s.bars = p.GetSignalBars().and_then(|b| b.Value()).unwrap_or(0).min(5);
            s.bars = ((s.bars as u32 * 4).div_ceil(5)) as u8;
        }
    }
    s
}

fn apply(c: QsCommand) {
    unsafe {
        match c {
            QsCommand::SetVolume(v) => {
                if let Some(e) = endpoint(eRender) {
                    let _ = e.SetMasterVolumeLevelScalar(v.clamp(0.0, 1.0), std::ptr::null());
                    if v > 0.0 {
                        let _ = e.SetMute(false, std::ptr::null());
                    }
                }
            }
            QsCommand::ToggleMute => {
                if let Some(e) = endpoint(eRender) {
                    let m = e.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                    let _ = e.SetMute(!m, std::ptr::null());
                }
            }
            QsCommand::ToggleMic => {
                if let Some(e) = endpoint(eCapture) {
                    let m = e.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                    let _ = e.SetMute(!m, std::ptr::null());
                }
            }
            QsCommand::SetWifi(on) | QsCommand::SetBluetooth(on) => {
                let kind = if matches!(c, QsCommand::SetWifi(_)) { RadioKind::WiFi } else { RadioKind::Bluetooth };
                let _ = Radio::RequestAccessAsync().and_then(|o| o.join());
                if let Some(r) = radio(kind) {
                    let st = if on { RadioState::On } else { RadioState::Off };
                    match r.SetStateAsync(st).and_then(|o| o.join()) {
                        Ok(a) => tracing::info!("radio {kind:?} -> {on}: {a:?}"),
                        Err(e) => tracing::warn!("radio {kind:?} switch failed: {e}"),
                    }
                }
            }
        }
    }
}

fn worker(state: Arc<Mutex<QsState>>, rx: Receiver<QsCommand>) {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    loop {
        let s = read();
        *state.lock().unwrap() = s;
        match rx.recv_timeout(Duration::from_millis(1500)) {
            Ok(mut c) => {
                // Volume drags send many values: only the last one matters.
                while let Ok(next) = rx.try_recv() {
                    if matches!((c, next), (QsCommand::SetVolume(_), QsCommand::SetVolume(_))) {
                        c = next;
                    } else {
                        apply(c);
                        c = next;
                    }
                }
                apply(c);
            }
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

pub fn lock() {
    unsafe {
        let _ = windows::Win32::System::Shutdown::LockWorkStation();
    }
}

pub fn sleep() {
    unsafe {
        let _ = windows::Win32::System::Power::SetSuspendState(0, 0, 0);
    }
}

/// Restart or shut down normally (apps get the usual chance to save).
pub fn power(restart: bool) {
    let _ = std::process::Command::new("shutdown.exe").args([if restart { "/r" } else { "/s" }, "/t", "0"]).spawn();
}

/// The speaker level as the volume keys change it: (level, muted, changes).
/// Read ~8 times a second from a cached endpoint, so a key press shows in
/// the pill at once. No keyboard hook: safe with anti-cheat.
#[derive(Clone, Copy, Default)]
pub struct VolumeNow {
    pub level: f32,
    pub muted: bool,
    pub rev: u64,
}

pub fn watch_volume() -> Arc<Mutex<VolumeNow>> {
    let out = Arc::new(Mutex::new(VolumeNow::default()));
    let o = out.clone();
    let _ = std::thread::Builder::new().name("orion-vol".into()).spawn(move || {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let mut ep: Option<IAudioEndpointVolume> = None;
        let mut fresh = std::time::Instant::now();
        let mut last: Option<(u32, bool)> = None;
        loop {
            // follow a change of output device
            if ep.is_none() || fresh.elapsed() > Duration::from_secs(5) {
                ep = endpoint(eRender);
                fresh = std::time::Instant::now();
            }
            if let Some(e) = ep.as_ref() {
                let (lv, m) = unsafe { (e.GetMasterVolumeLevelScalar().unwrap_or(0.0), e.GetMute().map(|b| b.as_bool()).unwrap_or(false)) };
                let key = ((lv * 1000.0).round() as u32, m);
                if last != Some(key) {
                    let mut g = o.lock().unwrap();
                    g.level = lv;
                    g.muted = m;
                    // the first reading is not a change
                    if last.is_some() {
                        g.rev += 1;
                    }
                    last = Some(key);
                }
            }
            if Arc::strong_count(&o) == 1 {
                return;
            }
            std::thread::sleep(Duration::from_millis(120));
        }
    });
    out
}
