//! Quick settings: speaker volume and mute, microphone mute, Wi-Fi and
//! Bluetooth state (and switching them), lock and power. A worker thread
//! owns the audio/radio objects; the UI reads a snapshot and sends commands.
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Networking::Connectivity::NetworkInformation;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eCapture, eCommunications, eConsole, eMultimedia, eRender, EDataFlow, ERole, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE};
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
    /// Sound outputs, filled once the output panel asked for them.
    pub outputs: Vec<OutDev>,
    /// Screen brightness 0..=1; None when this screen cannot be dimmed.
    pub brightness: Option<f32>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct OutDev {
    pub id: String,
    pub name: String,
    pub current: bool,
}

#[derive(Debug, Clone, Copy)]
pub enum QsCommand {
    /// List the sound outputs again (the output panel opened).
    RefreshOutputs,
    /// Make this output (by its id) the default.
    SetOutput(usize),
    /// Read the brightness again (the control centre opened).
    RefreshBrightness,
    SetBrightness(f32),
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

pub(super) fn endpoint(flow: EDataFlow) -> Option<IAudioEndpointVolume> {
    unsafe {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let dev = en.GetDefaultAudioEndpoint(flow, eConsole).ok()?;
        dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()
    }
}

/// The active sound outputs, the default one marked.
fn list_outputs() -> Vec<OutDev> {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::System::Com::STGM_READ;
    let mut out = Vec::new();
    unsafe {
        let Ok(en) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return out };
        let default = en.GetDefaultAudioEndpoint(eRender, eConsole).ok().and_then(|d| d.GetId().ok()).map(|p| p.to_string().unwrap_or_default());
        let Ok(col) = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else { return out };
        for i in 0..col.GetCount().unwrap_or(0) {
            let Ok(dev) = col.Item(i) else { continue };
            let Ok(id) = dev.GetId() else { continue };
            let id = id.to_string().unwrap_or_default();
            let name = dev
                .OpenPropertyStore(STGM_READ)
                .ok()
                .and_then(|ps| ps.GetValue(&PKEY_Device_FriendlyName).ok())
                .map(|v| v.to_string())
                .unwrap_or_default();
            out.push(OutDev { current: default.as_deref() == Some(id.as_str()), id, name });
        }
    }
    out
}

// The shell's own (undocumented but long stable) interface for choosing the
// default sound device, the same one SoundSwitch and the audio PowerShell
// modules use. Only SetDefaultEndpoint is called; the others keep the slots.
#[windows::core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: windows::core::IUnknown {
    unsafe fn GetMixFormat(&self, a: PCWSTR, b: *mut core::ffi::c_void) -> windows::core::HRESULT;
    unsafe fn GetDeviceFormat(&self, a: PCWSTR, b: i32, c: *mut core::ffi::c_void) -> windows::core::HRESULT;
    unsafe fn ResetDeviceFormat(&self, a: PCWSTR) -> windows::core::HRESULT;
    unsafe fn SetDeviceFormat(&self, a: PCWSTR, b: *mut core::ffi::c_void, c: *mut core::ffi::c_void) -> windows::core::HRESULT;
    unsafe fn GetProcessingPeriod(&self, a: PCWSTR, b: i32, c: *mut i64, d: *mut i64) -> windows::core::HRESULT;
    unsafe fn SetProcessingPeriod(&self, a: PCWSTR, b: *mut i64) -> windows::core::HRESULT;
    unsafe fn GetShareMode(&self, a: PCWSTR, b: *mut core::ffi::c_void) -> windows::core::HRESULT;
    unsafe fn SetShareMode(&self, a: PCWSTR, b: *mut core::ffi::c_void) -> windows::core::HRESULT;
    unsafe fn GetPropertyValue(&self, a: PCWSTR, b: i32, c: *const core::ffi::c_void, d: *mut core::ffi::c_void) -> windows::core::HRESULT;
    unsafe fn SetPropertyValue(&self, a: PCWSTR, b: i32, c: *const core::ffi::c_void, d: *mut core::ffi::c_void) -> windows::core::HRESULT;
    unsafe fn SetDefaultEndpoint(&self, a: PCWSTR, role: ERole) -> windows::core::HRESULT;
    unsafe fn SetEndpointVisibility(&self, a: PCWSTR, b: i32) -> windows::core::HRESULT;
}

fn set_default_output(id: &str) -> bool {
    const POLICY_CONFIG: windows::core::GUID = windows::core::GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    unsafe {
        let Ok(pc) = CoCreateInstance::<_, IPolicyConfig>(&POLICY_CONFIG, None, CLSCTX_ALL) else {
            tracing::warn!("cannot switch the sound output: no policy config");
            return false;
        };
        let w: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
        let mut ok = true;
        for role in [eConsole, eMultimedia, eCommunications] {
            if pc.SetDefaultEndpoint(PCWSTR(w.as_ptr()), role).is_err() {
                ok = false;
            }
        }
        if !ok {
            tracing::warn!("switching the sound output failed");
        }
        ok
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
            QsCommand::RefreshOutputs | QsCommand::SetOutput(_) | QsCommand::RefreshBrightness | QsCommand::SetBrightness(_) => {}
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
    let mut outs: Vec<OutDev> = Vec::new();
    let mut bright: Option<f32> = None;
    loop {
        let mut s = read();
        s.outputs = outs.clone();
        s.brightness = bright;
        *state.lock().unwrap() = s;
        match rx.recv_timeout(Duration::from_millis(1500)) {
            Ok(QsCommand::RefreshOutputs) => outs = list_outputs(),
            Ok(QsCommand::RefreshBrightness) => bright = super::brightness::get(),
            Ok(QsCommand::SetBrightness(v)) => {
                // a drag sends many values: only the last one is applied
                let mut v = v;
                let mut other: Option<QsCommand> = None;
                while let Ok(next) = rx.try_recv() {
                    match next {
                        QsCommand::SetBrightness(n) => v = n,
                        o => other = Some(o),
                    }
                }
                if super::brightness::set(v) {
                    bright = Some(v);
                }
                if let Some(o) = other {
                    apply(o);
                }
            }
            Ok(QsCommand::SetOutput(i)) => {
                if let Some(d) = outs.get(i) {
                    if set_default_output(&d.id) {
                        outs = list_outputs();
                    }
                }
            }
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
