//! Listening to the microphone for the teleprompter, with Windows' own
//! speech recogniser (Windows.Media.SpeechRecognition, dictation). Words
//! arrive as the person speaks ("hypotheses") and again when a phrase ends.
//! Dictation needs "Online speech recognition" switched on in Windows'
//! privacy settings and microphone access for desktop apps.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::core::HSTRING;
use windows::Foundation::TypedEventHandler;
use windows::Globalization::Language;
use windows::Media::SpeechRecognition::{
    SpeechContinuousRecognitionResultGeneratedEventArgs, SpeechContinuousRecognitionSession, SpeechRecognitionCompilationResult, SpeechRecognitionHypothesisGeneratedEventArgs,
    SpeechRecognitionResultStatus, SpeechRecognitionScenario, SpeechRecognitionTopicConstraint, SpeechRecognizer,
};
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

#[derive(Default, Clone, PartialEq)]
pub struct Heard {
    /// The phrase being spoken, as far as it is understood.
    pub text: String,
    /// Bumped on every new text.
    pub rev: u64,
    /// Why listening is not working (shown to the person).
    pub error: Option<String>,
    pub listening: bool,
}

pub struct Listener {
    pub heard: Arc<Mutex<Heard>>,
    stop: Arc<AtomicBool>,
}

impl Listener {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Start listening. `language` is a tag like "en-US"; empty = Windows' own.
pub fn start(language: &str) -> Listener {
    let heard = Arc::new(Mutex::new(Heard::default()));
    let stop = Arc::new(AtomicBool::new(false));
    let (h, s, lang) = (heard.clone(), stop.clone(), language.to_string());
    let _ = std::thread::Builder::new().name("orion-speech".into()).spawn(move || {
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
        if let Err(e) = run(&h, &s, &lang) {
            tracing::warn!("speech: {e}");
            let mut g = h.lock().unwrap();
            g.listening = false;
            g.error.get_or_insert_with(|| friendly(&e.to_string()));
        }
    });
    Listener { heard, stop }
}

fn friendly(e: &str) -> String {
    if e.contains("0x80045509") || e.contains("privacy") {
        "Turn on Online speech recognition in Windows Settings → Privacy → Speech.".into()
    } else if e.contains("0x80070005") || e.to_lowercase().contains("access") {
        "Allow microphone access for desktop apps in Windows Settings → Privacy → Microphone.".into()
    } else {
        format!("Listening failed: {e}")
    }
}

fn run(h: &Arc<Mutex<Heard>>, stop: &Arc<AtomicBool>, lang: &str) -> windows::core::Result<()> {
    let rec = if lang.is_empty() { SpeechRecognizer::new()? } else { SpeechRecognizer::Create(&Language::CreateLanguage(&HSTRING::from(lang))?)? };
    let topic = SpeechRecognitionTopicConstraint::Create(SpeechRecognitionScenario::Dictation, &HSTRING::from("dictation"))?;
    rec.Constraints()?.Append(&topic)?;
    let compiled: SpeechRecognitionCompilationResult = rec.CompileConstraintsAsync()?.join()?;
    if compiled.Status()? != SpeechRecognitionResultStatus::Success {
        return Err(windows::core::Error::new(windows::core::HRESULT(0x80045509u32 as i32), "speech constraints did not compile (privacy setting?)"));
    }
    let hh = h.clone();
    rec.HypothesisGenerated(&TypedEventHandler::new(move |_, args: windows::core::Ref<SpeechRecognitionHypothesisGeneratedEventArgs>| {
        if let Some(a) = args.as_ref() {
            let t = a.Hypothesis()?.Text()?.to_string_lossy();
            let mut g = hh.lock().unwrap();
            g.text = t;
            g.rev += 1;
        }
        Ok(())
    }))?;
    let session: SpeechContinuousRecognitionSession = rec.ContinuousRecognitionSession()?;
    let hr = h.clone();
    session.ResultGenerated(&TypedEventHandler::new(move |_, args: windows::core::Ref<SpeechContinuousRecognitionResultGeneratedEventArgs>| {
        if let Some(a) = args.as_ref() {
            let t = a.Result()?.Text()?.to_string_lossy();
            if !t.is_empty() {
                let mut g = hr.lock().unwrap();
                g.text = t;
                g.rev += 1;
            }
        }
        Ok(())
    }))?;
    session.StartAsync()?.join()?;
    h.lock().unwrap().listening = true;
    // The session ends by itself after a long silence: start it again.
    while !stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(500));
        if rec.State().map(|s| s == windows::Media::SpeechRecognition::SpeechRecognizerState::Idle).unwrap_or(false) {
            let _ = session.StartAsync().and_then(|o| o.join());
        }
    }
    let _ = session.StopAsync().and_then(|o| o.join());
    h.lock().unwrap().listening = false;
    Ok(())
}
