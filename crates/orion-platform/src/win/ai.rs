//! AI chat with the user's own key: Claude (Anthropic Messages API) or
//! ChatGPT (OpenAI Chat Completions). One blocking request per message, run
//! on a worker thread by the caller. The key is read from `keys` for each
//! request and only ever sent to its own service.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use windows::core::HSTRING;
use windows::Foundation::Uri;
use windows::Storage::Streams::UnicodeEncoding;
use windows::Web::Http::{HttpClient, HttpMethod, HttpRequestMessage, HttpStringContent};

use super::keys;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Turn {
    /// true: the user wrote it
    pub mine: bool,
    pub text: String,
    /// Claude's reply exactly as it came (thinking blocks included), sent back
    /// unchanged on the next request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw: Option<Value>,
    /// a failed request: shown, never sent back
    #[serde(default)]
    pub error: bool,
}

const SYSTEM: &str = "You are the assistant in Orion, a taskbar for Windows 11. \
Answer clearly and briefly. The reply is shown as plain text in a small window: \
use short paragraphs and simple lists, no tables and no headings.";

/// Models that take the server-side fallback on a refusal.
fn takes_fallback(model: &str) -> bool {
    matches!(model, "claude-opus-5-5" | "claude-opus-5" | "claude-sonnet-5-5" | "claude-fable-5-1" | "claude-fable-5-2")
}

/// Ask for the next reply. `provider` is "claude" or "chatgpt".
pub fn ask(provider: &str, model: &str, history: &[Turn]) -> Result<Turn, String> {
    let turns: Vec<&Turn> = history.iter().filter(|t| !t.error).collect();
    if provider == "chatgpt" {
        let key = keys::get("openai").ok_or("Add your OpenAI key in Settings, AI chat.")?;
        let mut msgs = vec![json!({"role": "system", "content": SYSTEM})];
        for t in &turns {
            msgs.push(json!({"role": if t.mine { "user" } else { "assistant" }, "content": t.text}));
        }
        let body = json!({"model": model, "messages": msgs});
        let (code, text) = post("https://api.openai.com/v1/chat/completions", &[("Authorization", &format!("Bearer {key}"))], &body.to_string())?;
        let v: Value = serde_json::from_str(&text).map_err(|_| format!("OpenAI answered {code} with something unreadable."))?;
        if let Some(m) = v.pointer("/error/message").and_then(Value::as_str) {
            return Err(format!("OpenAI: {m}"));
        }
        let reply = v.pointer("/choices/0/message/content").and_then(Value::as_str).ok_or(format!("OpenAI answered {code} without a reply."))?;
        return Ok(Turn { mine: false, text: reply.trim().to_string(), raw: None, error: false });
    }
    let key = keys::get("anthropic").ok_or("Add your Anthropic key in Settings, AI chat.")?;
    let msgs: Vec<Value> = turns
        .iter()
        .map(|t| {
            if t.mine {
                json!({"role": "user", "content": t.text})
            } else {
                json!({"role": "assistant", "content": t.raw.clone().unwrap_or_else(|| json!(t.text))})
            }
        })
        .collect();
    let mut body = json!({"model": model, "max_tokens": 16000, "system": SYSTEM, "messages": msgs});
    let mut headers: Vec<(&str, &str)> = vec![("x-api-key", key.as_str()), ("anthropic-version", "2026-10-21")];
    if takes_fallback(model) {
        // a refusal is retried by the server on another model
        body["fallbacks"] = json!("default");
        headers.push(("anthropic-beta", "server-side-fallback-2026-07-01"));
    }
    let (code, text) = post("https://api.anthropic.com/v1/messages", &headers, &body.to_string())?;
    let v: Value = serde_json::from_str(&text).map_err(|_| format!("Anthropic answered {code} with something unreadable."))?;
    if let Some(m) = v.pointer("/error/message").and_then(Value::as_str) {
        return Err(format!("Anthropic: {m}"));
    }
    if v.get("stop_reason").and_then(Value::as_str) == Some("refusal") {
        return Err("Claude declined to answer this one.".into());
    }
    let content = v.get("content").cloned().ok_or(format!("Anthropic answered {code} without a reply."))?;
    let reply: String = content
        .as_array()
        .map(|a| a.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("text")).filter_map(|b| b.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n\n"))
        .unwrap_or_default();
    let mut reply = reply.trim().to_string();
    if v.get("stop_reason").and_then(Value::as_str) == Some("max_tokens") {
        reply.push_str("\n\n(cut off: the reply was too long)");
    }
    Ok(Turn { mine: false, text: reply, raw: Some(content), error: false })
}

fn post(url: &str, headers: &[(&str, &str)], body: &str) -> Result<(u16, String), String> {
    let run = || -> windows::core::Result<(u16, String)> {
        let c = HttpClient::new()?;
        let req = HttpRequestMessage::Create(&HttpMethod::Post()?, &Uri::CreateUri(&HSTRING::from(url))?)?;
        let h = req.Headers()?;
        for (k, v) in headers {
            h.TryAppendWithoutValidation(&HSTRING::from(*k), &HSTRING::from(*v))?;
        }
        let content = HttpStringContent::CreateFromStringWithEncodingAndMediaType(&HSTRING::from(body), UnicodeEncoding::Utf8, &HSTRING::from("application/json"))?;
        req.SetContent(&content)?;
        let resp = c.SendRequestAsync(&req)?.join()?;
        let code = resp.StatusCode()?.0 as u16;
        let text = resp.Content()?.ReadAsStringAsync()?.join()?.to_string_lossy();
        Ok((code, text))
    };
    run().map_err(|_| "No connection to the service. Check the internet and try again.".to_string())
}

/// The chat kept on this PC (`chat.json` next to the config's state).
/// One saved conversation.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Chat {
    pub id: u64,
    pub title: String,
    /// seconds since 1970
    pub updated: i64,
    pub turns: Vec<Turn>,
}

/// The first line of the first message, short.
pub fn title_of(turns: &[Turn]) -> String {
    let first = turns.iter().find(|t| t.mine).map(|t| t.text.as_str()).unwrap_or("New chat");
    let line = first.lines().next().unwrap_or("").trim();
    let mut s: String = line.chars().take(56).collect();
    if line.chars().count() > 56 {
        s.push('…');
    }
    if s.is_empty() { "New chat".into() } else { s }
}

/// Every saved chat, newest first. The single chat of older versions
/// (chat.json) becomes the first entry.
pub fn load_all() -> Vec<Chat> {
    let dir = crate::state::data_dir();
    if let Some(v) = std::fs::read(dir.join("chats.json")).ok().and_then(|b| serde_json::from_slice::<Vec<Chat>>(&b).ok()) {
        return v;
    }
    let old: Vec<Turn> = std::fs::read(dir.join("chat.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    if old.is_empty() {
        return Vec::new();
    }
    vec![Chat { id: 1, title: title_of(&old), updated: chrono::Local::now().timestamp(), turns: old }]
}

pub fn save_all(chats: &[Chat]) {
    if let Ok(b) = serde_json::to_vec(chats) {
        let _ = std::fs::write(crate::state::data_dir().join("chats.json"), b);
        let _ = std::fs::remove_file(path());
    }
}

fn path() -> std::path::PathBuf {
    crate::state::data_dir().join("chat.json")
}
