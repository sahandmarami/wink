// Bale plumbing for Wink Phone. The old Relay panel (a Bale/Telegram bot mailbox) is gone since 2.8.0;
// what is left is the bot itself, which Wink Phone uses as its internet road. The settings keys keep
// their old names (relay_bale_token, relay_bale_chat, relay_bale_user) so existing pairings survive.
//
// HTTP goes through Windows' own curl.exe (schannel TLS, ships with every Windows 10+). Every spawn
// hides its console window.
use std::os::windows::process::CommandExt;
use std::path::PathBuf;

use serde_json::{json, Value};

use crate::{settings, sys};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const API: &str = "https://tapi.bale.ai";

pub(crate) fn token() -> String {
    settings::get("relay_bale_token").as_str().unwrap_or_default().trim().to_string()
}
pub(crate) fn chat_id() -> i64 {
    settings::get("relay_bale_chat").as_i64().unwrap_or(0)
}
pub(crate) fn user() -> String {
    settings::get("relay_bale_user").as_str().unwrap_or_default().to_string()
}

pub(crate) fn curl_path() -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    format!("{root}\\System32\\curl.exe")
}

/// One JSON POST to the bot. Returns the parsed {"ok":..} answer, or None (logged).
pub(crate) fn call(method: &str, body: &Value) -> Option<Value> {
    let t = token();
    if t.is_empty() {
        return None;
    }
    let url = format!("{API}/bot{t}/{method}");
    let out = std::process::Command::new(curl_path())
        .creation_flags(CREATE_NO_WINDOW)
        .arg("-sS").arg("-m").arg("25").arg("--connect-timeout").arg("12")
        .arg("-X").arg("POST").arg("-H").arg("Content-Type: application/json").arg("--data-binary").arg(body.to_string())
        .arg(&url)
        .output()
        .ok()?;
    if !out.status.success() {
        sys::log(&format!("bale {method}: curl {}", String::from_utf8_lossy(&out.stderr).chars().take(160).collect::<String>()));
        return None;
    }
    serde_json::from_str(&String::from_utf8_lossy(&out.stdout)).ok()
}

/// Validates a token with getMe and returns "@user", or a short reason it was refused.
fn get_me_with(tok: &str) -> Result<String, String> {
    let url = format!("{API}/bot{tok}/getMe");
    let out = std::process::Command::new(curl_path())
        .creation_flags(CREATE_NO_WINDOW)
        .arg("-sS").arg("-m").arg("20").arg(&url)
        .output()
        .map_err(|_| "network".to_string())?;
    if !out.status.success() {
        return Err("network".into());
    }
    let v: Value = serde_json::from_str(&String::from_utf8_lossy(&out.stdout)).map_err(|_| "bad-answer".to_string())?;
    if v["ok"].as_bool() != Some(true) {
        return Err(v["description"].as_str().unwrap_or("refused").chars().take(60).collect());
    }
    Ok(format!("@{}", v["result"]["username"].as_str().unwrap_or_default()))
}

/// Saves a bot token after getMe accepted it. A new token forgets the old chat.
pub fn set_token(raw: &str) -> Value {
    let tok = raw.trim().trim_start_matches("bot").to_string();
    if tok.is_empty() {
        return json!({ "ok": false, "state": "empty" });
    }
    match get_me_with(&tok) {
        Ok(user) => {
            if tok != token() {
                settings::put("relay_bale_chat", json!(0));
            }
            settings::put("relay_bale_token", json!(tok));
            settings::put("relay_bale_user", json!(user));
            discover_chat();
            json!({ "ok": true, "user": user })
        }
        Err(e) => json!({ "ok": false, "state": e }),
    }
}

/// The bot learns whose chat it serves from the first /start the user sends it in the Bale app.
/// The Relay panel used to see that in its getUpdates loop; Wink Phone asks once, here, while the
/// token is set and the chat is not (called on Refresh and every few seconds while waiting). Nothing
/// else in the app reads the update queue, so taking from it costs nothing.
pub fn discover_chat() -> bool {
    if chat_id() != 0 {
        return true;
    }
    if token().is_empty() {
        return false;
    }
    let Some(v) = call("getUpdates", &json!({ "limit": 20, "timeout": 0 })) else { return false };
    let Some(list) = v["result"].as_array() else { return false };
    for u in list {
        let msg = if !u["message"].is_null() { &u["message"] } else { &u["edited_message"] };
        let cid = msg["chat"]["id"].as_i64().unwrap_or(0);
        let private = msg["chat"]["type"].as_str().map(|t| t == "private").unwrap_or(true);
        if cid != 0 && private {
            settings::put("relay_bale_chat", json!(cid));
            sys::log("bale: chat found");
            // move the queue past what was read, so a later look starts clean
            if let Some(last) = list.last().and_then(|u| u["update_id"].as_i64()) {
                let _ = call("getUpdates", &json!({ "offset": last + 1, "limit": 1, "timeout": 0 }));
            }
            return true;
        }
    }
    false
}

/// Keeps looking for the chat in the background while a token is set and no chat is known.
pub fn start() {
    std::thread::spawn(|| loop {
        std::thread::sleep(std::time::Duration::from_secs(6));
        if !token().is_empty() && chat_id() == 0 && discover_chat() {
            sys::emit("phone", json!({ "t": "changed" }));
        }
    });
}

pub(crate) fn dedupe(dir: &PathBuf, name: &str) -> PathBuf {
    let p = dir.join(name);
    if !p.exists() {
        return p;
    }
    let stem = std::path::Path::new(name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    let ext = std::path::Path::new(name).extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
    for n in 2..999 {
        let q = dir.join(format!("{stem} ({n}){ext}"));
        if !q.exists() {
            return q;
        }
    }
    dir.join(format!("{stem} {}{ext}", sys::now_ms()))
}

pub(crate) fn mime_of(ext: &str) -> &'static str {
    match ext {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "heic" => "image/heic",
        "mp4" => "video/mp4",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "m4v" => "video/x-m4v",
        "avi" => "video/x-msvideo",
        "wmv" => "video/x-ms-wmv",
        "3gp" => "video/3gpp",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "ogg" | "oga" => "audio/ogg",
        "pdf" => "application/pdf",
        "apk" => "application/vnd.android.package-archive",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

/// base64 of a picture on disk, for inline previews in the chat. Only images, only small ones:
/// this hands bytes to the webview, so keep both a type and a size gate on it.
pub fn read_file_b64(path: &str) -> Option<String> {
    let ext = std::path::Path::new(path).extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
    if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp") {
        return None;
    }
    if std::fs::metadata(path).map(|m| m.len()).unwrap_or(u64::MAX) > 15 * 1024 * 1024 {
        return None;
    }
    std::fs::read(path).ok().map(|b| sys::b64(&b))
}
