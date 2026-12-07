// Relay — a Bale or Telegram bot is a mailbox between the phone and this PC. The phone texts the bot
// (or drops files on it) and everything lands here: texts appear as bubbles in the Relay panel, files
// are saved under Downloads\Wink Relay and can be opened from the panel. The laptop can answer with
// text or files. Bale and Telegram share one Bot API shape; only the host differs.
//
// HTTP goes through Windows' own curl.exe (schannel TLS, ships with every Windows 10+): the 2.6.4
// attempt used an in-process TLS stack and its handshake against tapi.bale.ai was the one thing that
// could not be tested on the build box — a subprocess is boring, testable from any Linux with the
// very same command line, and multipart uploads come for free. Every spawn hides its console window.
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};

use crate::{settings, sys};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const TAGS: [&str; 2] = ["bale", "tg"];

fn api(tag: &str) -> &'static str {
    if tag == "bale" { "https://tapi.bale.ai" } else { "https://api.telegram.org" }
}
fn label(tag: &str) -> &'static str {
    if tag == "bale" { "Bale" } else { "Telegram" }
}
fn slot(tag: &str) -> usize {
    if tag == "bale" { 0 } else { 1 }
}
fn key(tag: &str, suffix: &str) -> String {
    format!("relay_{tag}_{suffix}")
}
fn token(tag: &str) -> String {
    settings::get(&key(tag, "token")).as_str().unwrap_or_default().trim().to_string()
}
fn chat_id(tag: &str) -> i64 {
    settings::get(&key(tag, "chat")).as_i64().unwrap_or(0)
}

static MSGS: Mutex<Vec<Value>> = Mutex::new(Vec::new()); // the chat log, oldest first, both messengers
static OFFSET: [Mutex<i64>; 2] = [Mutex::new(-1), Mutex::new(-1)]; // -1 = "seed from the last update first"

pub fn start() {
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_millis(1500));
        for (i, tag) in TAGS.iter().enumerate() {
            if token(tag).is_empty() {
                continue;
            }
            let mut off = OFFSET[i].lock().unwrap_or_else(|p| p.into_inner());
            if *off < 0 {
                // first round after launch: look only at the very last pending update so a backlog from
                // before the restart does not flood the panel, and continue from just past it
                if let Some(v) = call(tag, "getUpdates", Some(&json!({ "offset": -1, "limit": 1, "timeout": 0 })), None) {
                    let last = v["result"].as_array().and_then(|a| a.last()).and_then(|u| u["update_id"].as_i64());
                    *off = last.map(|id| id + 1).unwrap_or(0);
                }
                continue;
            }
            if let Some(v) = call(tag, "getUpdates", Some(&json!({ "offset": *off, "limit": 10, "timeout": 0 })), None) {
                if let Some(list) = v["result"].as_array() {
                    for u in list {
                        *off = u["update_id"].as_i64().unwrap_or(*off) + 1;
                        if let Some(msg) = u.get("message").filter(|m| !m.is_null()) {
                            take(tag, msg);
                        }
                    }
                }
            }
        }
    });
}

// ---------------------------------------------------------------- HTTP plumbing (curl.exe)
fn curl_path() -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    format!("{root}\\System32\\curl.exe")
}
/// One curl call: a JSON POST (body), a plain GET (no body, no form), or a multipart form POST.
/// Returns the parsed {"ok":..} answer, or None (logged).
fn call(tag: &str, method: &str, body: Option<&Value>, form: Option<Vec<String>>) -> Option<Value> {
    let t = token(tag);
    if t.is_empty() {
        return None;
    }
    let url = format!("{}/bot{}/{}", api(tag), t, method);
    let mut c = std::process::Command::new(curl_path());
    c.creation_flags(CREATE_NO_WINDOW).arg("-sS").arg("-m").arg("25");
    if let Some(form) = form {
        c.arg("-X").arg("POST");
        for f in form {
            c.arg("-F").arg(f);
        }
    } else if let Some(b) = body {
        c.arg("-X").arg("POST").arg("-H").arg("Content-Type: application/json").arg("--data-binary").arg(b.to_string());
    }
    let Ok(out) = c.arg(&url).output() else { return None };
    if !out.status.success() {
        sys::log(&format!("relay {tag} {method}: curl {}", String::from_utf8_lossy(&out.stderr).chars().take(160).collect::<String>()));
        return None;
    }
    serde_json::from_str(&String::from_utf8_lossy(&out.stdout)).ok()
}

/// Validates a token with getMe and returns "@user", or a short reason it was refused.
fn get_me_with(tag: &str, tok: &str) -> Result<String, String> {
    let url = format!("{}/bot{}/getMe", api(tag), tok);
    let out = std::process::Command::new(curl_path())
        .creation_flags(CREATE_NO_WINDOW)
        .arg("-sS").arg("-m").arg("20").arg(&url)
        .output()
        .map_err(|_| "network".to_string())?;
    if !out.status.success() {
        return Err("network".into()); // curl itself says: no route, TLS trouble, timeout
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let v: Value = serde_json::from_str(&text).map_err(|_| "bad-answer".to_string())?;
    if v["ok"].as_bool() != Some(true) {
        return Err(v["description"].as_str().unwrap_or("refused").chars().take(60).collect());
    }
    let user = v["result"]["username"].as_str().unwrap_or_default().to_string();
    Ok(format!("@{user}"))
}

// ---------------------------------------------------------------- incoming
fn take(tag: &str, msg: &Value) {
    let cid = msg["chat"]["id"].as_i64().unwrap_or(0);
    let saved = chat_id(tag);
    if saved == 0 {
        if cid != 0 {
            settings::put(&key(tag, "chat"), json!(cid)); // the first phone that talks to the bot claims it
        }
    } else if cid != saved {
        return; // a stranger found the bot: ignore
    }
    let at = msg["date"].as_i64().unwrap_or(0) * 1000;
    if let Some(t) = msg["text"].as_str().filter(|t| !t.trim().is_empty()) {
        push(json!({ "m": tag, "mine": false, "kind": "text", "text": t, "at": at }));
        sys::helper(json!({ "t": "relay", "m": tag, "kind": "text" }));
        return;
    }
    // everything else arrives as a file: document, photo, voice, audio, video
    let (file_id, name): (String, String) = if let Some(d) = msg.get("document") {
        let n = d["file_name"].as_str().unwrap_or("file").chars().take(120).collect();
        (d["file_id"].as_str().unwrap_or_default().into(), n)
    } else if let Some(photos) = msg["photo"].as_array() {
        let best = photos.last().cloned().unwrap_or(Value::Null);
        (best["file_id"].as_str().unwrap_or_default().into(), format!("photo_{}.jpg", sys::now_ms()))
    } else if let Some(v) = msg.get("voice") {
        (v["file_id"].as_str().unwrap_or_default().into(), format!("voice_{}.ogg", sys::now_ms()))
    } else if let Some(a) = msg.get("audio") {
        let n = a["file_name"].as_str().unwrap_or("audio").chars().take(120).collect();
        (a["file_id"].as_str().unwrap_or_default().into(), n)
    } else if let Some(v) = msg.get("video") {
        let n = v["file_name"].as_str().unwrap_or("video").chars().take(120).collect();
        (v["file_id"].as_str().unwrap_or_default().into(), n)
    } else {
        return;
    };
    if file_id.is_empty() {
        return;
    }
    let shown = if name.is_empty() { "file".into() } else { name };
    match download(tag, &file_id) {
        Some((path, size)) => push(json!({ "m": tag, "mine": false, "kind": "file", "name": shown, "size": size, "path": path.to_string_lossy(), "at": at })),
        None => push(json!({ "m": tag, "mine": false, "kind": "text", "text": format!("Receiving {shown} failed"), "at": at })),
    }
    sys::helper(json!({ "t": "relay", "m": tag, "kind": "file" }));
}

fn dir(tag: &str) -> PathBuf {
    let base = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(sys::data_dir);
    let d = base.join("Downloads").join("Wink Relay").join(label(tag));
    let _ = std::fs::create_dir_all(&d);
    d
}
fn dedupe(dir: &PathBuf, name: &str) -> PathBuf {
    let p = dir.join(name);
    if !p.exists() {
        return p;
    }
    let stem = std::path::Path::new(name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    let ext = std::path::Path::new(name).extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
    for n in 2..99 {
        let q = dir.join(format!("{stem} ({n}){ext}"));
        if !q.exists() {
            return q;
        }
    }
    dir.join(format!("{stem} (){}.tmp", sys::now_ms()))
}

fn download(tag: &str, file_id: &str) -> Option<(PathBuf, u64)> {
    let t = token(tag);
    if t.is_empty() || file_id.is_empty() {
        return None;
    }
    let v = call(tag, "getFile", Some(&json!({ "file_id": file_id })), None)?;
    let fp = v["result"]["file_path"].as_str()?.to_string();
    let url = format!("{}/file/bot{}/{}", api(tag), t, fp);
    let fname = fp.rsplit('/').next().unwrap_or("file").to_string();
    let to = dedupe(&dir(tag), &fname);
    let out = std::process::Command::new(curl_path())
        .creation_flags(CREATE_NO_WINDOW)
        .arg("-sS").arg("-m").arg("600").arg("-L").arg("--fail").arg("-o")
        .arg(&to).arg(&url)
        .output();
    let ok = matches!(out, Ok(o) if o.status.success());
    let size = std::fs::metadata(&to).map(|m| m.len()).unwrap_or(0);
    if ok && size > 0 {
        Some((to, size))
    } else {
        let _ = std::fs::remove_file(&to); // a half-written file is worse than no file
        None
    }
}

fn push(v: Value) {
    let mut g = MSGS.lock().unwrap_or_else(|p| p.into_inner());
    g.push(v);
    if g.len() > 80 {
        let keep_from = g.len() - 80;
        g.drain(..keep_from);
    }
}

// ---------------------------------------------------------------- outgoing
pub fn send_text(tag: &str, text: &str) -> Value {
    let cid = chat_id(tag);
    if cid == 0 {
        return json!({ "ok": false, "state": "no-chat" });
    }
    let body = json!({ "chat_id": cid, "text": text });
    let ok = call(tag, "sendMessage", Some(&body), None).map(|v| v["ok"].as_bool() == Some(true)).unwrap_or(false);
    if ok {
        push(json!({ "m": tag, "mine": true, "kind": "text", "text": text, "at": sys::now_ms() }));
    }
    json!({ "ok": ok, "state": if ok { "sent" } else { "failed" } })
}

pub fn send_file(tag: &str, path: &str) -> Value {
    let cid = chat_id(tag);
    if cid == 0 {
        return json!({ "ok": false, "state": "no-chat" });
    }
    let Ok(meta) = std::fs::metadata(path) else { return json!({ "ok": false, "state": "unreadable" }) };
    if meta.len() > 48 * 1024 * 1024 {
        return json!({ "ok": false, "state": "too-big" }); // the Bot API takes documents up to 50 MB
    }
    let name = std::path::Path::new(path).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    let name: String = name.chars().filter(|c| !c.is_control() && *c != '"' && *c != '\\').take(120).collect();
    let form = vec![format!("chat_id={cid}"), format!("document=@\"{path}\";filename=\"{name}\"")];
    let ok = call(tag, "sendDocument", None, Some(form)).map(|v| v["ok"].as_bool() == Some(true)).unwrap_or(false);
    if ok {
        push(json!({ "m": tag, "mine": true, "kind": "file", "name": name, "size": meta.len(), "path": path, "at": sys::now_ms() }));
    }
    json!({ "ok": ok, "state": if ok { "sent" } else { "failed" } })
}

// ---------------------------------------------------------------- page-facing
pub fn list() -> Value {
    let g = MSGS.lock().unwrap_or_else(|p| p.into_inner());
    Value::Array(g.clone())
}
pub fn status() -> Value {
    json!(TAGS.iter().map(|tag| {
        let tok = token(tag);
        json!({
            "tag": tag,
            "set": !tok.is_empty(),
            "chat": chat_id(tag) != 0,
            "user": settings::get(&key(tag, "user")).as_str().unwrap_or_default(),
        })
    }).collect::<Vec<_>>())
}
pub fn set_token(tag: &str, raw: &str) -> Value {
    if !TAGS.contains(&tag) {
        return json!({ "ok": false, "state": "bad-tag" });
    }
    let tok = raw.trim().trim_start_matches("bot").to_string();
    if tok.is_empty() {
        return json!({ "ok": false, "state": "empty" });
    }
    match get_me_with(tag, &tok) {
        Ok(user) => {
            settings::put(&key(tag, "token"), json!(tok));
            settings::put(&key(tag, "user"), json!(user));
            json!({ "ok": true, "user": user })
        }
        Err(e) => json!({ "ok": false, "state": e }),
    }
}
