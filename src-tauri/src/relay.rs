// Relay — a Bale or Telegram bot is a mailbox between the phone and this PC. The phone texts the bot
// (or drops files on it) and everything lands here: texts appear as bubbles in the Relay panel, files
// are saved under Downloads\Wink Relay and can be opened from the panel. The laptop can answer with
// text or files. Bale and Telegram share one Bot API shape; only the host differs. HTTP goes through
// ureq with Windows' own TLS (schannel) — no extra certificate bundles, no C to compile.
use std::io::{BufWriter, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};
use ureq::{Agent, AgentBuilder};

use crate::{settings, sys};

// one slot per messenger: 0 = Bale, 1 = Telegram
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

static API_AGENT: OnceLock<Agent> = OnceLock::new();
static FILE_AGENT: OnceLock<Agent> = OnceLock::new();
static MSGS: Mutex<Vec<Value>> = Mutex::new(Vec::new()); // the chat log, oldest first, both messengers
static OFFSET: [AtomicI64; 2] = [AtomicI64::new(-1), AtomicI64::new(-1)]; // -1 = "seed from the last update first"

pub fn start() {
    let _ = API_AGENT.set(AgentBuilder::new().timeout(Duration::from_secs(25)).build());
    let _ = FILE_AGENT.set(AgentBuilder::new().timeout(Duration::from_secs(600)).build());
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_millis(1500));
        for (i, tag) in TAGS.iter().enumerate() {
            if token(tag).is_empty() {
                continue;
            }
            let cur = OFFSET[i].load(Ordering::SeqCst);
            if cur < 0 {
                // first round after launch: look only at the very last pending update so a backlog from
                // before the restart does not flood the panel, and continue from just past it
                if let Some(v) = call(tag, "getUpdates", &json!({ "offset": -1, "limit": 1, "timeout": 0 })) {
                    let last = v["result"].as_array().and_then(|a| a.last()).and_then(|u| u["update_id"].as_i64());
                    OFFSET[i].store(last.map(|id| id + 1).unwrap_or(0), Ordering::SeqCst);
                }
                continue;
            }
            if let Some(v) = call(tag, "getUpdates", &json!({ "offset": cur, "limit": 10, "timeout": 0 })) {
                if let Some(list) = v["result"].as_array() {
                    for u in list {
                        OFFSET[i].store(u["update_id"].as_i64().unwrap_or(cur) + 1, Ordering::SeqCst);
                        if let Some(msg) = u.get("message").filter(|m| !m.is_null()) {
                            take(tag, msg);
                        }
                    }
                }
            }
        }
    });
}

// ---------------------------------------------------------------- HTTP plumbing
fn call(tag: &str, method: &str, body: &Value) -> Option<Value> {
    let t = token(tag);
    if t.is_empty() {
        return None;
    }
    let url = format!("{}/bot{}/{}", api(tag), t, method);
    let r = API_AGENT.get()?.post(&url).set("Content-Type", "application/json").send_string(&body.to_string()).ok()?;
    r.into_string().ok().and_then(|s| serde_json::from_str::<Value>(&s).ok())
}

/// Validates a token with getMe and returns "@user", or a short reason it was refused.
fn get_me_with(tag: &str, tok: &str) -> Result<String, String> {
    let url = format!("{}/bot{}/getMe", api(tag), tok);
    let r = API_AGENT.get().expect("agents built at start").get(&url).call().map_err(|e| match e {
        ureq::Error::Status(_, r) => r.into_string().unwrap_or_default(),
        _ => "network".into(),
    })?;
    let v: Value = serde_json::from_str(&r.into_string().map_err(|_| "network".to_string())?.as_str()).map_err(|_| "bad-answer".to_string())?;
    let user = v["result"]["username"].as_str().unwrap_or_default().to_string();
    if v["ok"].as_bool() != Some(true) {
        return Err(v["description"].as_str().unwrap_or("refused").chars().take(60).collect());
    }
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
        None => push(json!({ "m": tag, "mine": false, "kind": "text", "text": sys_text_fail(&shown), "at": at })),
    }
    sys::helper(json!({ "t": "relay", "m": tag, "kind": "file" }));
}

fn sys_text_fail(name: &str) -> String {
    // English on the backend; the page's tr() has the same sentence for Persian UIs
    format!("Receiving {name} failed")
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
    let v = call(tag, "getFile", &json!({ "file_id": file_id }))?;
    let fp = v["result"]["file_path"].as_str()?.to_string();
    let url = format!("{}/file/bot{}/{}", api(tag), t, fp);
    let r = FILE_AGENT.get()?.get(&url).call().ok()?;
    let fname = fp.rsplit('/').next().unwrap_or("file").to_string();
    let to = dedupe(&dir(tag), &fname);
    let mut out = BufWriter::new(std::fs::File::create(&to).ok()?);
    let mut reader = r.into_reader();
    let mut buf = [0u8; 65536];
    // a half-written file is worse than no file: on any read/write failure the partial is removed
    let copied = (|| -> std::io::Result<u64> {
        let mut n = 0u64;
        loop {
            let got = reader.read(&mut buf)?;
            if got == 0 {
                return Ok(n);
            }
            out.write_all(&buf[..got])?;
            n += got as u64;
        }
    })();
    let _ = out.flush();
    match copied {
        Ok(n) => Some((to, n)),
        Err(_) => {
            let _ = std::fs::remove_file(&to);
            None
        }
    }
}

fn push(v: Value) {
    let mut g = MSGS.lock().unwrap();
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
    let ok = call(tag, "sendMessage", &body).map(|v| v["ok"].as_bool() == Some(true)).unwrap_or(false);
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
    let Ok(bytes) = std::fs::read(path) else { return json!({ "ok": false, "state": "unreadable" }) };
    if bytes.len() > 48 * 1024 * 1024 {
        return json!({ "ok": false, "state": "too-big" }); // the Bot API takes documents up to 50 MB
    }
    let name = std::path::Path::new(path).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    let name: String = name.chars().filter(|c| !c.is_control() && *c != '"').take(120).collect();
    let b = format!("WinkRelay{}", sys::now_ms());
    let mut body = Vec::with_capacity(bytes.len() + 512);
    body.extend_from_slice(format!("--{b}\r\nContent-Disposition: form-data; name=\"chat_id\"\r\n\r\n{cid}\r\n").as_bytes());
    body.extend_from_slice(format!("--{b}\r\nContent-Disposition: form-data; name=\"document\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes());
    body.extend_from_slice(&bytes);
    body.extend_from_slice(format!("\r\n--{b}--\r\n").as_bytes());
    let t = token(tag);
    let url = format!("{}/bot{}/sendDocument", api(tag), t);
    let Some(agent) = FILE_AGENT.get() else { return json!({ "ok": false, "state": "internal" }) };
    let r = agent.post(&url)
        .set("Content-Type", &format!("multipart/form-data; boundary={b}"))
        .send_bytes(&body);
    let ok = match r {
        Ok(resp) => resp.into_string().ok().and_then(|s| serde_json::from_str::<Value>(&s).ok()).map(|v| v["ok"].as_bool() == Some(true)).unwrap_or(false),
        Err(_) => false,
    };
    if ok {
        push(json!({ "m": tag, "mine": true, "kind": "file", "name": name, "size": bytes.len(), "path": path, "at": sys::now_ms() }));
    }
    json!({ "ok": ok, "state": if ok { "sent" } else { "failed" } })
}

// ---------------------------------------------------------------- page-facing
pub fn list() -> Value {
    Value::Array(MSGS.lock().unwrap().clone())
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
