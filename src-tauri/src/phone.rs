// Wink Phone — the Android companion app and this PC, chatting both ways.
//
// Two roads, picked per message:
//  1. LAN: when the phone is on the same network it talks straight to a tiny HTTP server here
//     (port 47821, every request signed with the pairing secret). No size limit, full Wi-Fi speed.
//     The phone finds the PC from the IPs in the pairing QR or by a UDP broadcast on 47822.
//  2. Bale: anywhere else, the user's own Bale bot (the one the Relay panel already uses) is the
//     post office. Every item is AES-256-GCM encrypted, cut into ≤18 MB chunks (the Bot API hands
//     a bot back at most 20 MB per file) and uploaded as documents into the user's chat with the
//     bot. A small encrypted manifest lists the chunks and links to the previous manifest, so
//     nothing is lost even when several items pile up. A bot never sees its own messages, so the
//     two sides signal each other through the bot's profile texts: the phone writes an encrypted
//     pointer (seq + manifest file_id + ack) into the bot's description, this PC writes its own
//     into the short description. Each side polls the other's pointer, walks the manifest chain
//     back to the last seq it saw, downloads, decrypts and checks the sha256. After the receiver's
//     ack the sender deletes the chunk messages again, so the Bale chat stays clean.
//
// Only bale::discover_chat reads the bot's update queue (once, to learn the user's chat id).
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

use aes_gcm::aead::rand_core::RngCore;
use aes_gcm::aead::{Aead, OsRng, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::{bale, settings, sys, toast};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CHUNK: usize = 18 * 1024 * 1024; // plaintext per chunk; +28 bytes of nonce/tag stays under Bale's 20 MB getFile cap
const PAR: usize = 3; // chunks in flight at once
pub const DEFAULT_PORT: u16 = 47821;
const DISCO_PORT: u16 = 47822;
// jsDelivr serves the dist branch fast where GitHub is slow or blocked (Iran)
const APK_URL: &str = "https://cdn.jsdelivr.net/gh/sahandmarami/wink@dist/Wink-Phone.apk";

type HmacSha256 = Hmac<Sha256>;

// ---------------------------------------------------------------- state
static MSGS: Mutex<Vec<Value>> = Mutex::new(Vec::new()); // the chat, oldest first
static SEEN: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new()); // item ids already taken (LAN and Bale both)
static PUBLISH: Mutex<()> = Mutex::new(()); // one pointer write at a time
static ACTIVE_POLLS: AtomicUsize = AtomicUsize::new(0); // phone long-polls open right now
static LAST_POLL: AtomicU64 = AtomicU64::new(0); // when the phone last spoke over the LAN
static LAN_UP: AtomicBool = AtomicBool::new(false);
static LAST_EMIT: AtomicU64 = AtomicU64::new(0);
static OUTBOX: OnceLock<Mutex<Sender<Out>>> = OnceLock::new();

/// PC → phone items offered over the LAN, waiting for the phone's poll.
struct LanItem {
    seq: u64,
    id: String,
    meta: Value,
    path: Option<String>,
    acked: bool,
}
static LANQ: Mutex<Vec<LanItem>> = Mutex::new(Vec::new());
static LANCV: Condvar = Condvar::new();

struct Out {
    id: String,
    text: Option<String>,
    path: Option<String>,
}

// ---------------------------------------------------------------- small helpers
fn s(key: &str) -> String {
    settings::get(key).as_str().unwrap_or_default().to_string()
}
fn n(key: &str) -> u64 {
    settings::get(key).as_u64().unwrap_or(0)
}
fn port() -> u16 {
    settings::get("phone_port").as_u64().filter(|p| (1024..65535).contains(p)).map(|p| p as u16).unwrap_or(DEFAULT_PORT)
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn rand_bytes(len: usize) -> Vec<u8> {
    let mut v = vec![0u8; len];
    OsRng.fill_bytes(&mut v);
    v
}
fn new_id() -> String {
    hex(&rand_bytes(8))
}
fn key() -> Option<[u8; 32]> {
    let k = sys::unb64(&s("phone_key"))?;
    k.try_into().ok()
}
fn secret() -> String {
    s("phone_secret")
}
fn pair_id() -> String {
    hex(&Sha256::digest(secret().as_bytes()))[..8].to_string()
}
fn computer() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into())
}
fn bale_ready() -> bool {
    !bale::token().is_empty() && bale::chat_id() != 0
}
fn paired_keys() -> bool {
    key().is_some() && !secret().is_empty()
}
fn dir() -> PathBuf {
    let base = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(sys::data_dir);
    let d = base.join("Downloads").join("Wink Phone");
    let _ = std::fs::create_dir_all(&d);
    d
}
fn clean_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !c.is_control() && !"\"\\/:*?<>|".contains(*c)).take(120).collect();
    let n = n.trim().trim_matches('.').to_string();
    if n.is_empty() { format!("file_{}", sys::now_ms()) } else { n }
}
fn ext_of(name: &str) -> String {
    Path::new(name).extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase()
}

// ---------------------------------------------------------------- crypto
fn seal(key: &[u8; 32], aad: &[u8], plain: &[u8]) -> Vec<u8> {
    let c = Aes256Gcm::new_from_slice(key).expect("32-byte key");
    let nonce = rand_bytes(12);
    let ct = c.encrypt(Nonce::from_slice(&nonce), Payload { msg: plain, aad }).unwrap_or_default();
    let mut out = nonce;
    out.extend_from_slice(&ct);
    out
}
fn open(key: &[u8; 32], aad: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 28 {
        return None;
    }
    let c = Aes256Gcm::new_from_slice(key).ok()?;
    c.decrypt(Nonce::from_slice(&data[..12]), Payload { msg: &data[12..], aad }).ok()
}
fn chunk_aad(id: &str, i: usize) -> Vec<u8> {
    format!("wink-c:{id}:{i}").into_bytes()
}
const AAD_MANIFEST: &[u8] = b"wink-m";
const AAD_UP: &[u8] = b"wink-p:up"; // phone → PC pointer (bot description)
const AAD_DOWN: &[u8] = b"wink-p:down"; // PC → phone pointer (bot short description)

fn sign(ts: &str, method: &str, target: &str) -> Option<HmacSha256> {
    let mut m = <HmacSha256 as Mac>::new_from_slice(secret().as_bytes()).ok()?;
    m.update(format!("{ts}|{method}|{target}").as_bytes());
    Some(m)
}

// ---------------------------------------------------------------- the chat log
fn chat_file() -> PathBuf {
    sys::data_dir().join("phone_chat.json")
}
fn load() {
    if let Ok(Value::Array(list)) = std::fs::read_to_string(chat_file()).map_err(|_| ()).and_then(|t| serde_json::from_str::<Value>(&t).map_err(|_| ())) {
        let mut g = MSGS.lock().unwrap_or_else(|p| p.into_inner());
        *g = list
            .into_iter()
            .map(|mut v| {
                // anything still moving when the app closed did not finish
                let st = v["st"].as_str().unwrap_or("").to_string();
                if st == "sending" || st == "receiving" {
                    v["st"] = json!("failed");
                    v["why"] = json!("interrupted");
                }
                v
            })
            .collect();
    }
    if let Some(list) = settings::get("phone_seen").as_array() {
        let mut g = SEEN.lock().unwrap_or_else(|p| p.into_inner());
        for v in list {
            if let Some(id) = v.as_str() {
                g.push_back(id.to_string());
            }
        }
    }
}
fn save() {
    let text = {
        let g = MSGS.lock().unwrap_or_else(|p| p.into_inner());
        serde_json::to_string(&*g).unwrap_or_default()
    };
    let _ = std::fs::write(chat_file(), text);
}
fn emit(force: bool) {
    let now = sys::now_ms();
    if force || now.saturating_sub(LAST_EMIT.load(SeqCst)) > 400 {
        LAST_EMIT.store(now, SeqCst);
        sys::emit("phone", json!({ "t": "changed" }));
    }
}
fn push(v: Value) {
    {
        let mut g = MSGS.lock().unwrap_or_else(|p| p.into_inner());
        g.push(v);
        if g.len() > 400 {
            let cut = g.len() - 400;
            g.drain(..cut);
        }
    }
    save();
    emit(true);
}
/// Changes one entry; `done` = a state change worth saving and announcing at once.
fn upd(id: &str, done: bool, f: impl FnOnce(&mut Value)) {
    {
        let mut g = MSGS.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(v) = g.iter_mut().rev().find(|v| v["id"].as_str() == Some(id)) {
            f(v);
        }
    }
    if done {
        save();
    }
    emit(done);
}
fn seen(id: &str) -> bool {
    SEEN.lock().unwrap_or_else(|p| p.into_inner()).iter().any(|x| x == id)
}
fn mark_seen(id: &str) {
    let list = {
        let mut g = SEEN.lock().unwrap_or_else(|p| p.into_inner());
        g.push_back(id.to_string());
        while g.len() > 400 {
            g.pop_front();
        }
        g.iter().cloned().collect::<Vec<_>>()
    };
    settings::put("phone_seen", json!(list));
}

// ---------------------------------------------------------------- Bale plumbing
fn bale(method: &str, body: Value) -> Option<Value> {
    bale::call(method, &body)
}
/// Uploads one blob as a document into the user's chat with the bot → (message_id, file_id).
fn upload_doc(bytes: &[u8], name: &str) -> Result<(i64, String), String> {
    let t = bale::token();
    let cid = bale::chat_id();
    if t.is_empty() || cid == 0 {
        return Err("bale is not set up".into());
    }
    let url = format!("https://tapi.bale.ai/bot{t}/sendDocument");
    let mut last = String::new();
    for attempt in 0..3 {
        let mut c = std::process::Command::new(bale::curl_path());
        c.creation_flags(CREATE_NO_WINDOW)
            .arg("-sS").arg("-m").arg("900").arg("--connect-timeout").arg("15").arg("-H").arg("Expect:").arg("-X").arg("POST")
            .arg("-F").arg(format!("chat_id={cid}"))
            .arg("-F").arg("disable_notification=true")
            .arg("-F").arg(format!("document=@-;filename=\"{name}\";type=application/octet-stream"))
            .arg(&url)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut child = c.spawn().map_err(|e| format!("spawn: {e}"))?;
        if let Some(mut inp) = child.stdin.take() {
            let _ = inp.write_all(bytes);
        }
        let out = child.wait_with_output().map_err(|e| format!("wait: {e}"))?;
        if out.status.success() {
            if let Ok(v) = serde_json::from_str::<Value>(&String::from_utf8_lossy(&out.stdout)) {
                if v["ok"].as_bool() == Some(true) {
                    let mid = v["result"]["message_id"].as_i64().unwrap_or(0);
                    let fid = v["result"]["document"]["file_id"].as_str().unwrap_or_default().to_string();
                    if !fid.is_empty() {
                        return Ok((mid, fid));
                    }
                    last = "no file_id in the answer".into();
                } else {
                    last = v["description"].as_str().unwrap_or("refused").chars().take(80).collect();
                }
            } else {
                last = "bad answer".into();
            }
        } else {
            last = format!("curl {}: {}", out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stderr).chars().take(90).collect::<String>());
        }
        std::thread::sleep(Duration::from_millis(800 * (attempt + 1)));
    }
    Err(last)
}
fn download_fid(fid: &str) -> Result<Vec<u8>, String> {
    let t = bale::token();
    let mut last = String::new();
    for attempt in 0..3 {
        let v = bale("getFile", json!({ "file_id": fid }));
        let Some(v) = v.filter(|v| v["ok"].as_bool() == Some(true)) else {
            last = "getFile refused".into();
            std::thread::sleep(Duration::from_millis(700 * (attempt + 1)));
            continue;
        };
        let fp = v["result"]["file_path"].as_str().unwrap_or(fid).to_string();
        let url = if fp.starts_with("http") { fp } else { format!("https://tapi.bale.ai/file/bot{t}/{fp}") };
        let out = std::process::Command::new(bale::curl_path())
            .creation_flags(CREATE_NO_WINDOW)
            .arg("-sS").arg("-m").arg("900").arg("-L").arg("--fail").arg(&url)
            .output();
        match out {
            Ok(o) if o.status.success() && !o.stdout.is_empty() => return Ok(o.stdout),
            Ok(o) => last = format!("curl {}: {}", o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stderr).chars().take(90).collect::<String>()),
            Err(e) => last = format!("curl: {e}"),
        }
        std::thread::sleep(Duration::from_millis(700 * (attempt + 1)));
    }
    Err(last)
}
fn delete_msgs(mids: Vec<i64>) {
    let cid = bale::chat_id();
    if cid == 0 || mids.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for m in mids {
            let _ = bale("deleteMessage", json!({ "chat_id": cid, "message_id": m }));
        }
    });
}

/// A pointer written into a bot profile text: "W1." + base64(nonce | AES-GCM(json)).
fn make_pointer(aad: &[u8], v: &Value) -> Option<String> {
    let k = key()?;
    Some(format!("W1.{}", sys::b64(&seal(&k, aad, v.to_string().as_bytes()))))
}
fn read_pointer(aad: &[u8], text: &str) -> Option<Value> {
    let k = key()?;
    let raw = sys::unb64(text.trim().strip_prefix("W1.")?)?;
    serde_json::from_slice(&open(&k, aad, &raw)?).ok()
}
/// Writes this PC's pointer: what it sent last (seq + manifest) and what it has taken from the phone.
fn publish() {
    let _g = PUBLISH.lock().unwrap_or_else(|p| p.into_inner());
    let v = json!({ "e": s("phone_out_epoch"), "s": n("phone_out_seq"), "m": s("phone_out_manifest"), "a": n("phone_in_seq") });
    let Some(p) = make_pointer(AAD_DOWN, &v) else { return };
    for _ in 0..3 {
        if bale("setMyShortDescription", json!({ "short_description": p })).map(|r| r["ok"].as_bool() == Some(true)).unwrap_or(false) {
            return;
        }
        std::thread::sleep(Duration::from_millis(900));
    }
    sys::log("phone: could not write the pointer");
}

// ---------------------------------------------------------------- receiving (both roads end here)
fn take_text(id: &str, text: &str, at: u64, via: &str) {
    push(json!({ "id": id, "mine": false, "kind": "text", "text": text, "at": at, "st": "done", "via": via }));
    sys::helper(json!({ "t": "phone", "kind": "text" }));
    notify(text);
}
/// A Windows notification for what the phone sent (Settings: "Notify me about phone messages").
fn notify(text: &str) {
    if settings::get("phoneToast") == Value::Bool(false) {
        return;
    }
    let dev = s("phone_device");
    let title = if dev.is_empty() { "Wink Phone".to_string() } else { format!("Wink Phone · {dev}") };
    toast::show(&title, &text.chars().take(240).collect::<String>());
}
fn notify_file(name: &str) {
    let ext = ext_of(name);
    let what = if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif" | "heic" | "bmp") {
        "🖼 عکس"
    } else if matches!(ext.as_str(), "mp4" | "mkv" | "mov" | "m4v" | "3gp" | "webm" | "avi") {
        "🎬 ویدیو"
    } else {
        "📄 فایل"
    };
    notify(&format!("{what}: {name}"));
}
/// Base64 of a received/sent picture for the inline chat preview (images only, ≤15 MB).
pub fn read_file(path: &str) -> Option<String> {
    let known = MSGS.lock().unwrap_or_else(|p| p.into_inner()).iter().any(|v| v["path"].as_str() == Some(path));
    if !known {
        return None; // only files that belong to this chat are ever handed to the page
    }
    bale::read_file_b64(path)
}
/// Opens a chat file in its default app / shows it in Explorer (only files of this chat).
pub fn open_file(path: &str, reveal: bool) {
    let known = MSGS.lock().unwrap_or_else(|p| p.into_inner()).iter().any(|v| v["path"].as_str() == Some(path));
    if !known || !Path::new(path).exists() {
        return;
    }
    if reveal { sys::reveal_in_folder(path) } else { sys::shell_open(path, None) }
}
fn take_hello(id: &str, device: &str, via: &str) {
    settings::put("phone_paired", json!(true));
    settings::put("phone_device", json!(device.chars().take(60).collect::<String>()));
    push(json!({ "id": id, "mine": false, "kind": "hello", "text": device, "at": sys::now_ms(), "st": "done", "via": via }));
    sys::helper(json!({ "t": "phone", "kind": "hello" }));
}

/// One item from a Bale manifest: chunks downloaded PAR at a time, decrypted, written in place.
fn take_bale_item(m: &Value) -> Result<(), String> {
    let id = m["id"].as_str().unwrap_or_default().to_string();
    if id.is_empty() || seen(&id) {
        return Ok(());
    }
    let at = m["at"].as_u64().unwrap_or_else(sys::now_ms);
    match m["k"].as_str().unwrap_or("") {
        "text" => {
            take_text(&id, m["t"].as_str().unwrap_or(""), at, "bale");
            mark_seen(&id);
            return Ok(());
        }
        "hello" => {
            take_hello(&id, m["t"].as_str().unwrap_or("Android"), "bale");
            mark_seen(&id);
            return Ok(());
        }
        _ => {}
    }
    let k = key().ok_or("no key")?;
    let name = clean_name(m["n"].as_str().unwrap_or("file"));
    let size = m["z"].as_u64().unwrap_or(0);
    let chunks: Vec<String> = m["c"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let want_hash = m["h"].as_str().unwrap_or("").to_string();
    let to = bale::dedupe(&dir(), &name);
    let part = part_of(&to);
    push(json!({ "id": id, "mine": false, "kind": "file", "name": name, "size": size, "path": to.to_string_lossy(), "at": at, "st": "receiving", "via": "bale", "p": 0 }));
    let file = std::fs::File::create(&part).map_err(|e| format!("create: {e}"))?;
    if size > 0 {
        let _ = file.set_len(size);
    }
    let file = Mutex::new(file);
    let next = AtomicUsize::new(0);
    let done_bytes = AtomicU64::new(0);
    let failed: Mutex<Option<String>> = Mutex::new(None);
    std::thread::scope(|sc| {
        for _ in 0..PAR.min(chunks.len().max(1)) {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, SeqCst);
                if i >= chunks.len() || failed.lock().unwrap().is_some() {
                    return;
                }
                let r = download_fid(&chunks[i]).and_then(|enc| open(&k, &chunk_aad(&id, i), &enc).ok_or_else(|| "chunk did not decrypt".to_string()));
                match r {
                    Ok(plain) => {
                        let mut f = file.lock().unwrap();
                        let ok = f.seek(SeekFrom::Start((i * CHUNK) as u64)).and_then(|_| f.write_all(&plain)).is_ok();
                        drop(f);
                        if !ok {
                            *failed.lock().unwrap() = Some("disk write failed".into());
                            return;
                        }
                        let d = done_bytes.fetch_add(plain.len() as u64, SeqCst) + plain.len() as u64;
                        let p = if size > 0 { (d * 100 / size).min(100) } else { 100 };
                        upd(&id, false, |v| v["p"] = json!(p));
                    }
                    Err(e) => {
                        *failed.lock().unwrap() = Some(e);
                        return;
                    }
                }
            });
        }
    });
    drop(file);
    if let Some(e) = failed.into_inner().unwrap() {
        let _ = std::fs::remove_file(&part);
        upd(&id, true, |v| { v["st"] = json!("failed"); v["why"] = json!(e.clone()); });
        return Err(e);
    }
    // the whole file must hash to what the sender promised
    if !want_hash.is_empty() {
        let got = hash_file(&part).unwrap_or_default();
        if got != want_hash {
            let _ = std::fs::remove_file(&part);
            upd(&id, true, |v| { v["st"] = json!("failed"); v["why"] = json!("checksum mismatch"); });
            return Err("checksum mismatch".into());
        }
    }
    std::fs::rename(&part, &to).map_err(|e| format!("rename: {e}"))?;
    mark_seen(&id);
    upd(&id, true, |v| { v["st"] = json!("done"); v["p"] = json!(100); });
    sys::log(&format!("phone: received {} ({size} bytes, bale)", to.display()));
    sys::helper(json!({ "t": "phone", "kind": "file" }));
    notify_file(&name);
    Ok(())
}
fn part_of(to: &Path) -> PathBuf {
    let mut p = to.as_os_str().to_owned();
    p.push(".part");
    PathBuf::from(p)
}
fn hash_file(p: &Path) -> Option<String> {
    let mut f = std::fs::File::open(p).ok()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let r = f.read(&mut buf).ok()?;
        if r == 0 {
            break;
        }
        h.update(&buf[..r]);
    }
    Some(hex(&h.finalize()))
}

/// The phone's pointer changed: take the acks, then walk the manifest chain back to what was seen.
fn on_up_pointer(p: &Value, force: bool) -> bool {
    // a fresh install/pairing on the phone starts its numbering again
    let epoch = p["e"].as_str().unwrap_or("").to_string();
    if epoch != s("phone_in_epoch") {
        settings::put("phone_in_epoch", json!(epoch));
        settings::put("phone_in_seq", json!(0));
    }
    // acks for what this PC sent
    let a = p["a"].as_u64().unwrap_or(0);
    if a > n("phone_out_acked") && a <= n("phone_out_seq") {
        settings::put("phone_out_acked", json!(a));
        let pend = settings::get("phone_out_pending").as_array().cloned().unwrap_or_default();
        let (gone, keep): (Vec<Value>, Vec<Value>) = pend.into_iter().partition(|x| x["s"].as_u64().unwrap_or(0) <= a);
        for g in &gone {
            if let Some(id) = g["id"].as_str() {
                upd(id, true, |v| v["st"] = json!("delivered"));
            }
            delete_msgs(g["mids"].as_array().map(|m| m.iter().filter_map(|x| x.as_i64()).collect()).unwrap_or_default());
        }
        settings::put("phone_out_pending", json!(keep));
    }
    let top = p["s"].as_u64().unwrap_or(0);
    let last = n("phone_in_seq");
    if top <= last {
        return true;
    }
    let Some(k) = key() else { return true };
    let mut complete = true;
    let mut chain: Vec<Value> = Vec::new();
    let mut fid = p["m"].as_str().unwrap_or("").to_string();
    while !fid.is_empty() && chain.len() < 200 {
        let Ok(raw) = download_fid(&fid) else {
            sys::log("phone: a manifest could not be fetched — taking what arrived");
            complete = false;
            break;
        };
        let Some(m) = open(&k, AAD_MANIFEST, &raw).and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else {
            sys::log("phone: a manifest did not decrypt");
            break;
        };
        let ps = m["ps"].as_u64().unwrap_or(0);
        let prev = m["p"].as_str().unwrap_or("").to_string();
        if m["s"].as_u64().unwrap_or(0) > last {
            chain.push(m);
        }
        if ps <= last {
            break;
        }
        fid = prev;
    }
    if !complete && !force {
        return false; // try the whole walk again in a moment rather than skip an older item
    }
    chain.sort_by_key(|m| m["s"].as_u64().unwrap_or(0));
    for m in chain {
        let sq = m["s"].as_u64().unwrap_or(0);
        if let Err(e) = take_bale_item(&m) {
            sys::log(&format!("phone: item {sq} failed: {e}"));
            // a broken item must not block everything behind it: it is shown as failed and skipped
        }
        settings::put("phone_in_seq", json!(sq));
    }
    publish(); // the ack
    complete && n("phone_in_seq") >= top
}

// ---------------------------------------------------------------- sending
pub fn send_text(text: &str) -> Value {
    let t = text.trim();
    if t.is_empty() {
        return json!({ "ok": false });
    }
    let id = new_id();
    push(json!({ "id": id, "mine": true, "kind": "text", "text": t, "at": sys::now_ms(), "st": "sending" }));
    queue(Out { id: id.clone(), text: Some(t.to_string()), path: None });
    json!({ "ok": true, "id": id })
}
pub fn send_files(paths: Vec<String>) -> Value {
    let mut n = 0;
    for p in paths {
        let Ok(meta) = std::fs::metadata(&p) else { continue };
        if !meta.is_file() {
            continue;
        }
        let name = Path::new(&p).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
        let id = new_id();
        push(json!({ "id": id, "mine": true, "kind": "file", "name": name, "size": meta.len(), "path": p, "at": sys::now_ms(), "st": "sending", "p": 0 }));
        queue(Out { id, text: None, path: Some(p) });
        n += 1;
    }
    json!({ "ok": n > 0, "n": n })
}
fn queue(o: Out) {
    if let Some(tx) = OUTBOX.get() {
        let _ = tx.lock().unwrap_or_else(|p| p.into_inner()).send(o);
    }
}
fn lan_alive() -> bool {
    ACTIVE_POLLS.load(SeqCst) > 0 || sys::now_ms().saturating_sub(LAST_POLL.load(SeqCst)) < 6000
}
fn deliver(o: Out) {
    // the LAN first, while the phone is listening on it
    if lan_alive() {
        let (meta, path) = match (&o.text, &o.path) {
            (Some(t), _) => (json!({ "id": o.id, "k": "text", "t": t, "at": sys::now_ms() }), None),
            (None, Some(p)) => {
                let name = Path::new(p).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
                let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                (json!({ "id": o.id, "k": "file", "n": name, "mm": bale::mime_of(&ext_of(&name)), "z": size, "at": sys::now_ms() }), Some(p.clone()))
            }
            _ => return,
        };
        {
            let mut q = LANQ.lock().unwrap_or_else(|p| p.into_inner());
            let seq = q.iter().map(|x| x.seq).max().unwrap_or(0).max(sys::now_ms());
            let seq = if q.iter().any(|x| x.seq == seq) { seq + 1 } else { seq };
            q.push(LanItem { seq, id: o.id.clone(), meta: json!(meta), path, acked: false });
        }
        LANCV.notify_all();
        upd(&o.id, false, |v| v["via"] = json!("lan"));
        // the phone has 15 s to start; a file then gets as long as its download keeps moving
        let started = sys::now_ms();
        loop {
            let acked = {
                let q = LANQ.lock().unwrap_or_else(|p| p.into_inner());
                q.iter().find(|x| x.id == o.id).map(|x| x.acked).unwrap_or(false)
            };
            if acked {
                LANQ.lock().unwrap_or_else(|p| p.into_inner()).retain(|x| x.id != o.id);
                upd(&o.id, true, |v| { v["st"] = json!("delivered"); v["via"] = json!("lan"); v["p"] = json!(100); });
                return;
            }
            let busy = MSGS.lock().unwrap_or_else(|p| p.into_inner()).iter().rev().find(|v| v["id"].as_str() == Some(&o.id)).and_then(|v| v["lanbusy"].as_u64()).unwrap_or(0);
            if sys::now_ms().saturating_sub(started.max(busy)) > 15_000 {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        LANQ.lock().unwrap_or_else(|p| p.into_inner()).retain(|x| x.id != o.id);
    }
    if !bale_ready() || !paired_keys() {
        upd(&o.id, true, |v| { v["st"] = json!("failed"); v["why"] = json!("no-bale"); });
        return;
    }
    upd(&o.id, false, |v| v["via"] = json!("bale"));
    match send_bale(&o) {
        Ok(()) => upd(&o.id, true, |v| { v["st"] = json!("sent"); v["p"] = json!(100); }),
        Err(e) => {
            sys::log(&format!("phone: sending {} failed: {e}", o.id));
            upd(&o.id, true, |v| { v["st"] = json!("failed"); v["why"] = json!(e); });
        }
    }
}
fn send_bale(o: &Out) -> Result<(), String> {
    let k = key().ok_or("not paired")?;
    let at = sys::now_ms();
    let mut mids: Vec<i64> = Vec::new();
    let mut m = json!({ "v": 1, "id": o.id, "at": at });
    if let Some(t) = &o.text {
        m["k"] = json!("text");
        m["t"] = json!(t);
    } else if let Some(p) = &o.path {
        let name = Path::new(p).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
        let size = std::fs::metadata(p).map_err(|e| format!("read: {e}"))?.len();
        let hash = hash_file(Path::new(p)).ok_or("unreadable")?;
        let count = ((size as usize) + CHUNK - 1) / CHUNK;
        let count = count.max(1);
        let fids: Mutex<Vec<Option<(i64, String)>>> = Mutex::new(vec![None; count]);
        let next = AtomicUsize::new(0);
        let sent = AtomicU64::new(0);
        let failed: Mutex<Option<String>> = Mutex::new(None);
        std::thread::scope(|sc| {
            for _ in 0..PAR.min(count) {
                sc.spawn(|| {
                    let Ok(mut f) = std::fs::File::open(p) else {
                        *failed.lock().unwrap() = Some("unreadable".into());
                        return;
                    };
                    loop {
                        let i = next.fetch_add(1, SeqCst);
                        if i >= count || failed.lock().unwrap().is_some() {
                            return;
                        }
                        let off = (i * CHUNK) as u64;
                        let len = (size.saturating_sub(off)).min(CHUNK as u64) as usize;
                        let mut buf = vec![0u8; len];
                        if f.seek(SeekFrom::Start(off)).and_then(|_| f.read_exact(&mut buf)).is_err() {
                            *failed.lock().unwrap() = Some("read failed".into());
                            return;
                        }
                        let enc = seal(&k, &chunk_aad(&o.id, i), &buf);
                        drop(buf);
                        match upload_doc(&enc, &format!("{}.wnk", new_id())) {
                            Ok(r) => {
                                fids.lock().unwrap()[i] = Some(r);
                                let d = sent.fetch_add(len as u64, SeqCst) + len as u64;
                                let pc = if size > 0 { (d * 100 / size).min(99) } else { 99 };
                                upd(&o.id, false, |v| v["p"] = json!(pc));
                            }
                            Err(e) => {
                                *failed.lock().unwrap() = Some(e);
                                return;
                            }
                        }
                    }
                });
            }
        });
        let got = fids.into_inner().unwrap();
        for (mid, _) in got.iter().flatten() {
            mids.push(*mid);
        }
        if let Some(e) = failed.into_inner().unwrap() {
            delete_msgs(mids);
            return Err(e);
        }
        m["k"] = json!("file");
        m["n"] = json!(name);
        m["mm"] = json!(bale::mime_of(&ext_of(&name)));
        m["z"] = json!(size);
        m["h"] = json!(hash);
        m["c"] = json!(got.into_iter().map(|x| x.map(|(_, f)| f).unwrap_or_default()).collect::<Vec<_>>());
    } else {
        return Err("empty".into());
    }
    // the manifest seals the item into the chain
    let _g = PUBLISH.lock().unwrap_or_else(|p| p.into_inner());
    let seq = n("phone_out_seq") + 1;
    m["s"] = json!(seq);
    m["ps"] = json!(seq - 1);
    m["p"] = json!(s("phone_out_manifest"));
    let enc = seal(&k, AAD_MANIFEST, m.to_string().as_bytes());
    let (mmid, mfid) = upload_doc(&enc, &format!("{}.wnk", new_id())).map_err(|e| {
        delete_msgs(mids.clone());
        e
    })?;
    mids.push(mmid);
    settings::put("phone_out_seq", json!(seq));
    settings::put("phone_out_manifest", json!(mfid));
    let mut pend = settings::get("phone_out_pending").as_array().cloned().unwrap_or_default();
    pend.push(json!({ "s": seq, "id": o.id, "mids": mids }));
    if pend.len() > 200 {
        let cut = pend.len() - 200;
        pend.drain(..cut);
    }
    settings::put("phone_out_pending", json!(pend));
    drop(_g);
    publish();
    Ok(())
}

// ---------------------------------------------------------------- the LAN server
fn qparam(target: &str, name: &str) -> Option<String> {
    let q = target.split_once('?')?.1;
    for kv in q.split('&') {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        if k == name {
            return Some(pct_decode(v));
        }
    }
    None
}
fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let hx = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hx(b[i + 1]), hx(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
fn reply(s: &mut TcpStream, code: u16, body: &Value) {
    let text = body.to_string();
    let reason = match code { 200 => "OK", 401 => "Unauthorized", 404 => "Not Found", _ => "Error" };
    let _ = write!(s, "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
    let _ = s.flush();
}

fn serve() {
    std::thread::spawn(|| {
        let mut bound_port = 0u16;
        loop {
            let p = port();
            if p != bound_port {
                match TcpListener::bind(("0.0.0.0", p)) {
                    Ok(l) => {
                        bound_port = p;
                        LAN_UP.store(true, SeqCst);
                        sys::log(&format!("phone: LAN server on port {p}"));
                        for c in l.incoming() {
                            if let Ok(c) = c {
                                std::thread::spawn(move || handle(c));
                            }
                        }
                    }
                    Err(e) => {
                        LAN_UP.store(false, SeqCst);
                        sys::log(&format!("phone: port {p} unavailable: {e}"));
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(30));
        }
    });
    // UDP discovery: the phone shouts "WINK?" on the broadcast address, the paired PC answers
    std::thread::spawn(|| {
        let Ok(u) = UdpSocket::bind(("0.0.0.0", DISCO_PORT)) else {
            sys::log("phone: discovery port busy");
            return;
        };
        let mut buf = [0u8; 256];
        loop {
            let Ok((len, from)) = u.recv_from(&mut buf) else { continue };
            let msg = String::from_utf8_lossy(&buf[..len]).to_string();
            if let Some(pid) = msg.strip_prefix("WINK?") {
                if paired_keys() && (pid.is_empty() || pid.trim() == pair_id()) {
                    let ans = json!({ "wink": 1, "port": port(), "pid": pair_id(), "n": computer() }).to_string();
                    let _ = u.send_to(ans.as_bytes(), from);
                }
            }
        }
    });
}

fn check_auth(auth: &str, method: &str, target: &str) -> bool {
    if !paired_keys() {
        return false;
    }
    let Some((ts, mac)) = auth.split_once('.') else { return false };
    let Ok(t) = ts.parse::<u64>() else { return false };
    if sys::now_ms().abs_diff(t) > 5 * 60_000 || mac.len() != 64 {
        return false;
    }
    let Some(want) = (0..32).map(|i| u8::from_str_radix(mac.get(i * 2..i * 2 + 2)?, 16).ok()).collect::<Option<Vec<u8>>>() else { return false };
    sign(ts, method, target).map(|m| m.verify_slice(&want).is_ok()).unwrap_or(false)
}

fn handle(mut c: TcpStream) {
    let _ = c.set_read_timeout(Some(Duration::from_secs(60)));
    let Ok(rd) = c.try_clone() else { return };
    let mut rd = BufReader::with_capacity(256 * 1024, rd);
    let mut line = String::new();
    if rd.read_line(&mut line).is_err() || line.len() > 4096 {
        return;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let target = parts.next().unwrap_or("").to_string();
    let mut len: u64 = 0;
    let mut auth = String::new();
    for _ in 0..64 {
        let mut h = String::new();
        if rd.read_line(&mut h).is_err() {
            return;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            let k = k.trim().to_ascii_lowercase();
            if k == "content-length" {
                len = v.trim().parse().unwrap_or(0);
            } else if k == "x-wink-auth" {
                auth = v.trim().to_string();
            }
        }
    }
    let path = target.split('?').next().unwrap_or("").to_string();
    // every request carries "<unix ms>.<hmac>" over the time, method and full target
    if !check_auth(&auth, &method, &target) {
        reply(&mut c, 401, &json!({ "ok": false, "why": "auth" }));
        return;
    }
    LAST_POLL.store(sys::now_ms(), SeqCst);
    match (method.as_str(), path.as_str()) {
        ("GET", "/w/ping") => reply(&mut c, 200, &json!({ "ok": true, "n": computer(), "v": env!("CARGO_PKG_VERSION") })),
        ("POST", "/w/item") => lan_item(&mut c, &mut rd, &target, len),
        ("GET", "/w/poll") => {
            let after: u64 = qparam(&target, "after").and_then(|v| v.parse().ok()).unwrap_or(0);
            ACTIVE_POLLS.fetch_add(1, SeqCst);
            let deadline = sys::now_ms() + 20_000;
            let mut q = LANQ.lock().unwrap_or_else(|p| p.into_inner());
            loop {
                let items: Vec<Value> = q.iter().filter(|x| x.seq > after && !x.acked).map(|x| { let mut m = x.meta.clone(); m["seq"] = json!(x.seq); m }).collect();
                let now = sys::now_ms();
                if !items.is_empty() || now >= deadline {
                    drop(q);
                    ACTIVE_POLLS.fetch_sub(1, SeqCst);
                    LAST_POLL.store(sys::now_ms(), SeqCst);
                    reply(&mut c, 200, &json!({ "ok": true, "items": items }));
                    return;
                }
                q = LANCV.wait_timeout(q, Duration::from_millis(deadline - now)).map(|r| r.0).unwrap_or_else(|p| p.into_inner().0);
            }
        }
        ("GET", "/w/file") => {
            let id = qparam(&target, "id").unwrap_or_default();
            let path = LANQ.lock().unwrap_or_else(|p| p.into_inner()).iter().find(|x| x.id == id).and_then(|x| x.path.clone());
            let Some(p) = path else { return reply(&mut c, 404, &json!({ "ok": false })) };
            let Ok(mut f) = std::fs::File::open(&p) else { return reply(&mut c, 404, &json!({ "ok": false })) };
            let size = f.metadata().map(|m| m.len()).unwrap_or(0);
            if write!(c, "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n").is_err() {
                return;
            }
            let mut buf = vec![0u8; 256 * 1024];
            let mut sent = 0u64;
            loop {
                let Ok(r) = f.read(&mut buf) else { break };
                if r == 0 {
                    break;
                }
                if c.write_all(&buf[..r]).is_err() {
                    break;
                }
                sent += r as u64;
                let pc = if size > 0 { sent * 100 / size } else { 100 };
                upd(&id, false, |v| { v["p"] = json!(pc.min(99)); v["lanbusy"] = json!(sys::now_ms()); });
            }
            let _ = c.flush();
        }
        ("POST", "/w/ack") => {
            let id = qparam(&target, "id").unwrap_or_default();
            if let Some(x) = LANQ.lock().unwrap_or_else(|p| p.into_inner()).iter_mut().find(|x| x.id == id) {
                x.acked = true;
            }
            LANCV.notify_all();
            reply(&mut c, 200, &json!({ "ok": true }));
        }
        _ => reply(&mut c, 404, &json!({ "ok": false })),
    }
}

/// POST /w/item?id=&k=text|file|hello&n=&z=&at= — the body is the text or the file's bytes.
fn lan_item(c: &mut TcpStream, rd: &mut BufReader<TcpStream>, target: &str, len: u64) {
    let id: String = qparam(target, "id").unwrap_or_default().chars().filter(|c| c.is_ascii_alphanumeric()).take(40).collect();
    let kind = qparam(target, "k").unwrap_or_default();
    let at: u64 = qparam(target, "at").and_then(|v| v.parse().ok()).unwrap_or_else(sys::now_ms);
    if id.is_empty() {
        return reply(c, 404, &json!({ "ok": false }));
    }
    let dup = seen(&id);
    if kind == "text" || kind == "hello" {
        if len > 4 * 1024 * 1024 {
            return reply(c, 404, &json!({ "ok": false }));
        }
        let mut body = vec![0u8; len as usize];
        if rd.read_exact(&mut body).is_err() {
            return;
        }
        if !dup {
            let t = String::from_utf8_lossy(&body).to_string();
            if kind == "text" { take_text(&id, &t, at, "lan") } else { take_hello(&id, &t, "lan") }
            mark_seen(&id);
        }
        return reply(c, 200, &json!({ "ok": true }));
    }
    if dup {
        // already arrived by the other road: swallow the body, say yes
        let _ = std::io::copy(&mut rd.take(len), &mut std::io::sink());
        return reply(c, 200, &json!({ "ok": true, "dup": true }));
    }
    let name = clean_name(&qparam(target, "n").unwrap_or_else(|| "file".into()));
    let to = bale::dedupe(&dir(), &name);
    let part = part_of(&to);
    push(json!({ "id": id, "mine": false, "kind": "file", "name": name, "size": len, "path": to.to_string_lossy(), "at": at, "st": "receiving", "via": "lan", "p": 0 }));
    let Ok(mut f) = std::fs::File::create(&part) else {
        upd(&id, true, |v| { v["st"] = json!("failed"); v["why"] = json!("cannot write"); });
        return reply(c, 404, &json!({ "ok": false }));
    };
    let mut buf = vec![0u8; 512 * 1024];
    let mut got = 0u64;
    while got < len {
        let want = ((len - got) as usize).min(buf.len());
        let r = match rd.read(&mut buf[..want]) { Ok(0) | Err(_) => break, Ok(r) => r };
        if f.write_all(&buf[..r]).is_err() {
            break;
        }
        got += r as u64;
        let pc = if len > 0 { got * 100 / len } else { 100 };
        upd(&id, false, |v| v["p"] = json!(pc));
    }
    drop(f);
    if got != len {
        // the phone falls back to Bale with the same id; this half-entry goes away
        let _ = std::fs::remove_file(&part);
        MSGS.lock().unwrap_or_else(|p| p.into_inner()).retain(|v| v["id"].as_str() != Some(&id));
        save();
        emit(true);
        return;
    }
    if std::fs::rename(&part, &to).is_err() {
        upd(&id, true, |v| { v["st"] = json!("failed"); v["why"] = json!("rename failed"); });
        return reply(c, 404, &json!({ "ok": false }));
    }
    mark_seen(&id);
    upd(&id, true, |v| { v["st"] = json!("done"); v["p"] = json!(100); });
    sys::log(&format!("phone: received {} ({len} bytes, lan)", to.display()));
    sys::helper(json!({ "t": "phone", "kind": "file" }));
    notify_file(&to.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
    reply(c, 200, &json!({ "ok": true }));
}

// ---------------------------------------------------------------- pairing
fn local_ips() -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    let private = |ip: &std::net::Ipv4Addr| ip.is_private() && !ip.is_loopback();
    if let Ok(u) = UdpSocket::bind("0.0.0.0:0") {
        if u.connect("8.8.8.8:80").is_ok() {
            if let Ok(IpAddr::V4(ip)) = u.local_addr().map(|a| a.ip()) {
                if private(&ip) {
                    v.push(ip.to_string());
                }
            }
        }
    }
    if let Ok(it) = (computer().as_str(), 0).to_socket_addrs() {
        for a in it {
            if let IpAddr::V4(ip) = a.ip() {
                if private(&ip) && !v.contains(&ip.to_string()) {
                    v.push(ip.to_string());
                }
            }
        }
    }
    v.truncate(4);
    v
}
fn qr_svg(data: &str) -> Option<String> {
    let code = qrcode::QrCode::with_error_correction_level(data.as_bytes(), qrcode::EcLevel::L).ok()?;
    let w = code.width();
    let colors = code.to_colors();
    let q = 3;
    let size = w + 2 * q;
    let mut path = String::new();
    for y in 0..w {
        for x in 0..w {
            if colors[y * w + x] == qrcode::Color::Dark {
                path.push_str(&format!("M{} {}h1v1h-1z", x + q, y + q));
            }
        }
    }
    Some(format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {size} {size}" shape-rendering="crispEdges"><rect width="{size}" height="{size}" fill="#fff"/><path d="{path}" fill="#000"/></svg>"##))
}
fn new_keys() {
    settings::put("phone_key", json!(sys::b64(&rand_bytes(32))));
    settings::put("phone_secret", json!(hex(&rand_bytes(16))));
    settings::put("phone_out_epoch", json!(hex(&rand_bytes(4))));
    settings::put("phone_out_seq", json!(0));
    settings::put("phone_out_acked", json!(0));
    settings::put("phone_out_manifest", json!(""));
    settings::put("phone_out_pending", json!([]));
    settings::put("phone_in_seq", json!(0));
    settings::put("phone_in_epoch", json!(""));
    settings::put("phone_paired", json!(false));
    settings::put("phone_device", json!(""));
}
/// The pairing QR: everything the phone needs, so nothing is ever typed.
pub fn qr(fresh: bool) -> Value {
    if bale::token().is_empty() {
        return json!({ "ok": false, "state": "no-token" });
    }
    if bale::chat_id() == 0 {
        return json!({ "ok": false, "state": "no-chat" });
    }
    if fresh || !paired_keys() {
        new_keys();
        std::thread::spawn(publish); // the phone's first look at the short description finds a valid pointer
    }
    let data = json!({
        "w": 1,
        "t": bale::token(),
        "c": bale::chat_id(),
        "k": s("phone_key"),
        "s": secret(),
        "i": local_ips(),
        "p": port(),
        "n": computer(),
    })
    .to_string();
    match qr_svg(&data) {
        Some(svg) => json!({ "ok": true, "svg": svg }),
        None => json!({ "ok": false, "state": "qr" }),
    }
}
pub fn app_qr() -> Value {
    json!({ "ok": true, "svg": qr_svg(APK_URL).unwrap_or_default(), "url": APK_URL })
}
pub fn unpair() -> Value {
    new_keys();
    settings::put("phone_key", json!(""));
    settings::put("phone_secret", json!(""));
    let _ = bale("setMyShortDescription", json!({ "short_description": "" }));
    json!({ "ok": true })
}

// ---------------------------------------------------------------- page-facing
pub fn list() -> Value {
    let g = MSGS.lock().unwrap_or_else(|p| p.into_inner());
    Value::Array(g.clone())
}
pub fn status() -> Value {
    if !bale::token().is_empty() && bale::chat_id() == 0 {
        bale::discover_chat();
    }
    json!({
        "token": !bale::token().is_empty(),
        "chat": bale::chat_id() != 0,
        "user": bale::user(),
        "keys": paired_keys(),
        "paired": settings::flag("phone_paired"),
        "device": s("phone_device"),
        "port": port(),
        "lanUp": LAN_UP.load(SeqCst),
        "lan": lan_alive(),
        "ips": local_ips(),
    })
}
pub fn del(id: &str) -> bool {
    let mut g = MSGS.lock().unwrap_or_else(|p| p.into_inner());
    let Some(pos) = g.iter().position(|v| v["id"].as_str() == Some(id)) else { return false };
    let m = g.remove(pos);
    drop(g);
    if m["mine"] == json!(false) {
        if let Some(p) = m["path"].as_str() {
            let _ = std::fs::remove_file(p); // only files that arrived here; a sent file stays where it was
        }
    }
    save();
    true
}
pub fn clear() -> bool {
    MSGS.lock().unwrap_or_else(|p| p.into_inner()).clear();
    save();
    true
}
pub fn open_dir() -> bool {
    std::process::Command::new("explorer").arg(dir()).spawn().is_ok()
}
pub fn retry(id: &str) -> bool {
    let m = MSGS.lock().unwrap_or_else(|p| p.into_inner()).iter().find(|v| v["id"].as_str() == Some(id)).cloned();
    let Some(m) = m.filter(|m| m["mine"] == json!(true) && m["st"] == json!("failed")) else { return false };
    upd(id, true, |v| { v["st"] = json!("sending"); v["p"] = json!(0); v["why"] = Value::Null; });
    queue(Out { id: id.to_string(), text: m["text"].as_str().map(String::from).filter(|_| m["kind"] == json!("text")), path: m["path"].as_str().map(String::from).filter(|_| m["kind"] == json!("file")) });
    true
}

pub fn start() {
    load();
    let (tx, rx) = channel::<Out>();
    let _ = OUTBOX.set(Mutex::new(tx));
    // the outbox: one item after another (each file's chunks still travel in parallel)
    std::thread::spawn(move || {
        for o in rx {
            deliver(o);
        }
    });
    serve();
    // watch the phone's pointer in the bot description
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(4));
        let mut last_seen = String::new();
        let mut fails = 0u32;
        let mut retries = 0u32;
        loop {
            let wait = if fails > 3 { 6000 } else { 1500 };
            std::thread::sleep(Duration::from_millis(wait));
            if !bale_ready() || !paired_keys() {
                continue;
            }
            let Some(v) = bale("getMyDescription", json!({})) else {
                fails += 1;
                continue;
            };
            fails = 0;
            let d = v["result"]["description"].as_str().unwrap_or("").to_string();
            if d == last_seen {
                continue;
            }
            let complete = match read_pointer(AAD_UP, &d) {
                Some(p) => on_up_pointer(&p, retries >= 4),
                None => true, // not ours (an old pairing, or the user's own description)
            };
            if complete || retries >= 5 {
                last_seen = d;
                retries = 0;
            } else {
                retries += 1;
            }
        }
    });
}
