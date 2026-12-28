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
pub(crate) fn token(tag: &str) -> String {
    settings::get(&key(tag, "token")).as_str().unwrap_or_default().trim().to_string()
}
pub(crate) fn chat_id(tag: &str) -> i64 {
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
                // first round after launch: pick up what was sent while the app was closed. A
                // negative offset tells the server to THROW AWAY everything before it, so the
                // old "offset -1, limit 1" silently destroyed photos and videos that went to a
                // shut laptop — the sender saw nothing, ever. A plain call keeps them: up to the
                // 20 newest arrive in order, and the pointer moves just past the last one.
                if let Some(v) = call(tag, "getUpdates", Some(&json!({ "limit": 20, "timeout": 0 })), None) {
                    if let Some(list) = v["result"].as_array() {
                        for u in list {
                            if let Some(msg) = u.get("message").filter(|m| !m.is_null()) {
                                take(tag, msg);
                            }
                        }
                        *off = list.last().and_then(|u| u["update_id"].as_i64()).map(|id| id + 1).unwrap_or(0);
                    }
                }
                continue;
            }
            // long-poll: the server holds the answer up to 20 s, so a spawn per cycle instead of one
// every 1.5 s — far lighter, and new messages still return instantly
if let Some(v) = call(tag, "getUpdates", Some(&json!({ "offset": *off, "limit": 10, "timeout": 20 })), None) {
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
pub(crate) fn curl_path() -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    format!("{root}\\System32\\curl.exe")
}
/// One curl call: a JSON POST (body), a plain GET (no body, no form), or a multipart form POST.
/// Returns the parsed {"ok":..} answer, or None (logged).
pub(crate) fn call(tag: &str, method: &str, body: Option<&Value>, form: Option<Vec<String>>) -> Option<Value> {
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
        Ok((path, size)) => push(json!({ "m": tag, "mine": false, "kind": "file", "name": shown, "size": size, "path": path.to_string_lossy(), "at": at })),
        // the reason goes into the bubble: a failure nobody can read is a failure nobody can fix
        Err(e) => push(json!({ "m": tag, "mine": false, "kind": "error", "name": shown, "why": e.chars().take(110).collect::<String>(), "at": at })),
    }
    sys::helper(json!({ "t": "relay", "m": tag, "kind": "file" }));
}

fn dir(tag: &str) -> PathBuf {
    let base = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(sys::data_dir);
    let d = base.join("Downloads").join("Wink Relay").join(label(tag));
    let _ = std::fs::create_dir_all(&d);
    d
}

/// The panel's "open the folder" button: the folder already exists after the first file,
/// but create it here too so the button works even before anything arrived.
pub fn open_dir(tag: &str) -> bool {
    if !TAGS.contains(&tag) {
        return false;
    }
    let d = dir(tag);
    std::process::Command::new("explorer").arg(&d).spawn().is_ok()
}
pub(crate) fn dedupe(dir: &PathBuf, name: &str) -> PathBuf {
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

fn download(tag: &str, file_id: &str) -> Result<(PathBuf, u64), String> {
    let t = token(tag);
    if t.is_empty() || file_id.is_empty() {
        return Err("no token".into());
    }
    let v = call(tag, "getFile", Some(&json!({ "file_id": file_id })), None).ok_or("getFile: no answer")?;
    if v["ok"].as_bool() != Some(true) {
        let d = v["description"].as_str().unwrap_or("refused");
        return Err(format!("getFile: {}", d.chars().take(70).collect::<String>()));
    }
    // the messenger will not hand a bot files over 20 MB: say so plainly instead of letting
    // curl grind on it for minutes (file_size rides along with getFile, so this costs nothing)
    if v["result"]["file_size"].as_i64().unwrap_or(0) > 20 * 1024 * 1024 {
        return Err("بزرگ‌تر از ۲۰ مگابایت است؛ بله فایل‌های بزرگ‌تر از این را به ربات نمی‌دهد — کوچک‌تر بفرست".into());
    }
    let fp = v["result"]["file_path"].as_str().ok_or("getFile: no path")?.to_string();
    // the docs give a relative path; if a host ever sends a ready URL, take it as-is
    let url = if fp.starts_with("http") { fp.clone() } else { format!("{}/file/bot{}/{}", api(tag), t, fp) };
    let fname = fp.rsplit('/').next().unwrap_or("file").to_string();
    let fname: String = fname.chars().filter(|c| !c.is_control() && !"\"\\/:*?<>|".contains(*c)).take(120).collect();
    let fname = if fname.is_empty() { format!("file_{}.bin", sys::now_ms()) } else { fname };
    // curl streams to STDOUT and Rust writes the file: curl's own -o chokes on non-ASCII user-profile
    // paths (a Persian Windows account name is enough to break it), Rust does not. The Bot API caps
    // downloads at 20 MB, so the memory buffer is fine; one retry for flaky radio links.
    let mut bytes: Option<Vec<u8>> = None;
    let mut last_err = String::new();
    for attempt in 0..2 {
        let out = std::process::Command::new(curl_path())
            .creation_flags(CREATE_NO_WINDOW)
            .arg("-sS").arg("-m").arg("600").arg("-L").arg("--fail").arg(&url)
            .output();
        match out {
            Ok(o) if o.status.success() && !o.stdout.is_empty() => { bytes = Some(o.stdout); break; }
            Ok(o) => last_err = format!("curl {}: {}", o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr).chars().take(90).collect::<String>()),
            Err(e) => last_err = format!("curl: {e}"),
        }
        if attempt == 0 {
            std::thread::sleep(Duration::from_millis(700));
        }
    }
    let Some(bytes) = bytes else { return Err(last_err) };
    // a sender's app can re-label a png as .jpg on the way: if the bytes are really a PNG,
    // name the file honestly so it previews and opens right
    let fname = if fname.to_lowercase().ends_with(".jpg") && bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        format!("{}png", &fname[..fname.len() - 4])
    } else {
        fname
    };
    let to = dedupe(&dir(tag), &fname);
    std::fs::write(&to, &bytes).map_err(|e| format!("save: {e}"))?;
    sys::log(&format!("relay {tag} saved {} ({} bytes)", to.display(), bytes.len()));
    Ok((to, bytes.len() as u64))
}

fn push(v: Value) {
    let mut g = MSGS.lock().unwrap_or_else(|p| p.into_inner());
    g.push(v);
    if g.len() > 80 {
        let keep_from = g.len() - 80;
        g.drain(..keep_from);
    }
}

/// Removes one chat entry (matched by its timestamp) and, for files, the saved file itself.
/// This is the حذف of the chat's right-click menu: what is gone stays gone for this session.
pub fn del(tag: &str, at: i64) -> bool {
    let mut g = MSGS.lock().unwrap_or_else(|p| p.into_inner());
    let Some(pos) = g.iter().position(|v| v["m"] == tag && v["at"] == at) else { return false };
    let msg = g.remove(pos);
    if let Some(p) = msg["path"].as_str() {
        let _ = std::fs::remove_file(p);
    }
    true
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
    // Rust reads the file itself: the picked path may carry Persian digits curl cannot open
    let Ok(bytes) = std::fs::read(path) else { return json!({ "ok": false, "state": "unreadable" }) };
    if bytes.len() > 48 * 1024 * 1024 {
        return json!({ "ok": false, "state": "too-big" }); // the Bot API takes documents up to 50 MB
    }
    let name = std::path::Path::new(path).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    let name: String = name.chars().filter(|c| !c.is_control() && *c != '"' && *c != '\\').take(120).collect();
    // messenger-style: a picture goes as a picture, a clip as a video, sound as sound — and whatever
    // the server refuses falls back to a plain document, which always works
    let ext = std::path::Path::new(&name).extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
    let (method, field) = match ext.as_str() {
        "jpg" | "jpeg" | "png" | "webp" => ("sendPhoto", "photo"),
        "mp4" | "mkv" | "mov" | "m4v" | "avi" | "wmv" | "3gp" => ("sendVideo", "video"),
        "mp3" | "m4a" | "wav" | "flac" => ("sendAudio", "audio"),
        "ogg" | "oga" => ("sendVoice", "voice"),
        _ => ("sendDocument", "document"),
    };
    let mut why = String::new();
    let mut ok = upload(tag, method, field, &name, mime_of(&ext), &bytes)
        .map(|_| true).unwrap_or_else(|e| { why = e; false });
    if !ok {
        ok = upload(tag, "sendDocument", "document", &name, "application/octet-stream", &bytes)
            .map(|_| true).unwrap_or_else(|e| { why = e; false });
    }
    if ok {
        push(json!({ "m": tag, "mine": true, "kind": "file", "name": name, "size": bytes.len() as u64, "path": path, "at": sys::now_ms() }));
    }
    json!({ "ok": ok, "state": if ok { "sent" } else { "failed" }, "why": why })
}

/// One multipart upload: the file's bytes ride on curl's STDIN (`-F "field=@-;filename=…"`).
/// curl's own @file reading fails on non-ASCII paths — the same Windows encoding trap the
/// receive side had, mirrored: the user's screenshots literally carry Persian digits. With
/// stdin curl sends a plain Content-Length (verified locally), no chunked trickery.
fn upload(tag: &str, method: &str, field: &str, name: &str, mime: &str, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let t = token(tag);
    if t.is_empty() {
        return Err("no token".into());
    }
    let url = format!("{}/bot{}/{}", api(tag), t, method);
    let mut c = std::process::Command::new(curl_path());
    c.creation_flags(CREATE_NO_WINDOW)
        // Expect: 100-continue made some mobile networks stall the whole upload at 0 bytes;
        // without it curl just streams the body. connect-timeout keeps a dead route from eating 150 s.
        .arg("-sS").arg("-m").arg("150").arg("--connect-timeout").arg("15").arg("-H").arg("Expect:").arg("-X").arg("POST")
        .arg("-F").arg(format!("chat_id={}", chat_id(tag)))
        .arg("-F").arg(format!("{field}=@-;filename=\"{name}\";type={mime}"))
        .arg(&url)
        .stdin(std::process::Stdio::piped());
    let mut child = c.spawn().map_err(|e| format!("spawn: {e}"))?;
    let mut inp = child.stdin.take().ok_or("no stdin")?;
    inp.write_all(bytes).map_err(|e| format!("pipe: {e}"))?;
    drop(inp); // curl sees EOF and finishes the part
    let out = child.wait_with_output().map_err(|e| format!("wait: {e}"))?;
    if !out.status.success() {
        return Err(format!("curl {}: {}", out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stderr).chars().take(80).collect::<String>()));
    }
    let v: Value = serde_json::from_str(&String::from_utf8_lossy(&out.stdout)).map_err(|_| "bad-answer".to_string())?;
    if v["ok"].as_bool() == Some(true) {
        Ok(())
    } else {
        Err(v["description"].as_str().unwrap_or("refused").chars().take(70).collect())
    }
}

pub(crate) fn mime_of(ext: &str) -> &'static str {
    match ext {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "mp4" => "video/mp4",
        "mkv" => "video/x-matroska",
        "mov" => "video/quicktime",
        "m4v" => "video/x-m4v",
        "avi" => "video/x-msvideo",
        "wmv" => "video/x-ms-wmv",
        "3gp" => "video/3gpp",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "ogg" | "oga" => "audio/ogg",
        _ => "application/octet-stream",
    }
}

/// base64 of a picture on disk, for inline previews in the chat. Only images, only small ones:
/// this hands bytes to the webview, so keep both a type and a size gate on it.
pub fn read_file_b64(path: &str) -> Option<String> {
    use base64::Engine;
    let ext = std::path::Path::new(path).extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
    if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp") {
        sys::log(&format!("preview: no inline preview, ext is {ext:?}"));
        return None;
    }
    if std::fs::metadata(path).map(|m| m.len()).unwrap_or(u64::MAX) > 12 * 1024 * 1024 {
        sys::log("preview: file is over 12 MB, no inline preview");
        return None;
    }
    match std::fs::read(path) {
        Ok(b) => Some(base64::engine::general_purpose::STANDARD.encode(b)),
        Err(e) => {
            sys::log(&format!("preview: reading {} failed: {e}", path));
            None
        }
    }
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
