//! Output level of the default speakers (the same meter the volume flyout
//! shows), so the pill's waveform moves only when sound is actually playing.
//! A worker thread samples the peak; the UI thread reads one atomic.
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};

/// Peak level 0..1 as f32 bits.
#[derive(Clone)]
pub struct Meter(Arc<AtomicU32>);

impl Meter {
    pub fn level(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

pub fn spawn() -> Meter {
    let level = Arc::new(AtomicU32::new(0f32.to_bits()));
    let out = level.clone();
    let _ = std::thread::Builder::new().name("orion-audio".into()).spawn(move || worker(out));
    Meter(level)
}

fn open() -> Option<IAudioMeterInformation> {
    unsafe {
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let dev = en.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        dev.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None).ok()
    }
}

fn worker(out: Arc<AtomicU32>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut meter: Option<IAudioMeterInformation> = None;
    let mut opened = Instant::now() - Duration::from_secs(60);
    loop {
        // Re-open now and then: the default output device can change.
        if meter.is_none() || opened.elapsed() > Duration::from_secs(5) {
            meter = open();
            opened = Instant::now();
        }
        let v = meter.as_ref().and_then(|m| unsafe { m.GetPeakValue().ok() }).unwrap_or(0.0);
        out.store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(60));
    }
}
