// Updates. Now and then the app reads latest.json from several mirrors (jsDelivr first: Iranian networks
// reach it; GitHub and raw.githubusercontent after), takes the highest version any of them reports,
// downloads that version's installer, checks it was signed with the project's key, and tells the page.
//
// 2.8.0 rewrite, because the old updater could hang forever and lock itself out for a day:
//  - every download goes through Windows' own curl.exe with a connect timeout and a total timeout,
//    straight into memory (no URLDownloadToFile, which had no timeout at all where GitHub stalls);
//  - several mirrors are tried in turn for every file;
//  - the installer is an admin (Program Files) installer, so it is launched with ShellExecuteEx "runas":
//    a declined UAC prompt is detected and simply means "not now" — no 24-hour lock;
//  - with "Update automatically" on it installs by itself only right after the app starts (when the UAC
//    prompt is expected); later it puts a dot on the gear and a line on the pill and waits for a click.
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{GetLastError, ERROR_CANCELLED};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::{settings, sys};

const REPO: &str = "sahandmarami/wink";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The public half of the release-signing key (Ed25519), rotated in 2.8.0: the previous private half had
/// leaked into old build scripts in the public repository. The 2.8.0 installer itself still carries a
/// signature by the old key (so 2.6.x/2.7.0 accept it) and one by this key (".sig2", for rollbacks);
/// every release after 2.8.0 is signed with this key only and published as ".sig2".
const KEY: [u8; 32] = [98, 146, 146, 154, 150, 73, 109, 189, 223, 142, 41, 218, 188, 111, 206, 180, 215, 119, 113, 51, 108, 228, 40, 40, 110, 45, 157, 171, 78, 92, 185, 252];

static READY: Mutex<Option<(String, PathBuf, Vec<u8>)>> = Mutex::new(None); // version, setup path, signature
static BUSY: Mutex<()> = Mutex::new(());

fn dir() -> PathBuf {
    let d = std::env::temp_dir().join("WinkUpdate");
    let _ = std::fs::create_dir_all(&d);
    d
}
fn curl_path() -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    format!("{root}\\System32\\curl.exe")
}
/// One GET into memory. `secs` caps the whole transfer; a dead route gives up after 10 s.
fn get(url: &str, secs: u32) -> Option<Vec<u8>> {
    let out = std::process::Command::new(curl_path())
        .creation_flags(CREATE_NO_WINDOW)
        .args(["-sS", "-L", "--fail", "--connect-timeout", "10", "-m", &secs.to_string(), "-H", "Cache-Control: no-cache", url])
        .output()
        .ok()?;
    if out.status.success() && !out.stdout.is_empty() {
        Some(out.stdout)
    } else {
        sys::log(&format!("update: {} → curl {} {}", url.split('?').next().unwrap_or(url), out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stderr).chars().take(90).collect::<String>()));
        None
    }
}
fn cdns() -> [String; 3] {
    ["cdn", "fastly", "gcore"].map(|h| format!("https://{h}.jsdelivr.net/gh/{REPO}"))
}
/// Every place latest.json lives. jsDelivr ignores the ?t= query, so its @dist copies can lag a release by
/// hours; GitHub and raw.githubusercontent are fresh but often blocked in Iran. That is why all of them are
/// asked at once and the highest answer wins (see latest_version).
fn latest_urls() -> Vec<String> {
    let t = sys::now_ms();
    let mut v: Vec<String> = cdns().iter().map(|c| format!("{c}@dist/latest.json?t={t}")).collect();
    v.push(format!("https://github.com/{REPO}/releases/latest/download/latest.json?t={t}"));
    v.push(format!("https://raw.githubusercontent.com/{REPO}/dist/latest.json?t={t}"));
    v
}
/// The versions that could follow this build (next patch, the one after, next minor, next major). Their
/// jsDelivr tag paths (@v<version>) are never stale, because a tag's files never change: a release that the
/// @dist copies do not show yet is still found there.
fn next_versions() -> Vec<String> {
    let n: Vec<u32> = env!("CARGO_PKG_VERSION").split('.').map(|p| p.parse().unwrap_or(0)).collect();
    let (ma, mi, pa) = (n.first().copied().unwrap_or(0), n.get(1).copied().unwrap_or(0), n.get(2).copied().unwrap_or(0));
    vec![format!("{ma}.{mi}.{}", pa + 1), format!("{ma}.{mi}.{}", pa + 2), format!("{ma}.{}.0", mi + 1), format!("{}.0.0", ma + 1)]
}
/// Every place one version's file lives. Versioned names never go stale on a CDN.
fn file_urls(version: &str, release_name: &str, dist_name: &str) -> Vec<String> {
    let mut v = Vec::new();
    for c in cdns() {
        v.push(format!("{c}@v{version}/{dist_name}")); // the tag points at the dist commit
        v.push(format!("{c}@dist/{dist_name}"));
    }
    v.push(format!("https://github.com/{REPO}/releases/download/v{version}/{release_name}"));
    v.push(format!("https://raw.githubusercontent.com/{REPO}/dist/{dist_name}"));
    v
}
fn newer(a: &str, than: &str) -> bool {
    let n = |s: &str| s.trim().trim_start_matches('v').split('.').map(|p| p.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    n(a) > n(than)
}
fn signed(data: &[u8], sig: &[u8]) -> bool {
    use base64::Engine;
    let Ok(sig) = base64::engine::general_purpose::STANDARD.decode(String::from_utf8_lossy(sig).trim()) else { return false };
    let (Ok(pk), Ok(sig)) = (ed25519_compact::PublicKey::from_slice(&KEY), ed25519_compact::Signature::from_slice(&sig)) else { return false };
    pk.verify(data, &sig).is_ok()
}
/// The highest version any source reports. Every source is asked at the same time and every answer counts:
/// up to 2.8.2 the mirrors were asked one by one and the search stopped as soon as two answers agreed, so two
/// stale jsDelivr edges (cdn + fastly still serving 2.8.1 hours after 2.8.2 was out) hid the new release.
/// Err(n) = no source answered (n = how many were asked).
fn latest_version() -> Result<String, usize> {
    let (tx, rx) = std::sync::mpsc::channel::<(String, Option<String>)>();
    let mut asked = 0;
    let send = |tx: &std::sync::mpsc::Sender<(String, Option<String>)>, url: String, json_version: bool| {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let ver = get(&url, 15).and_then(|b| {
                let v: Value = serde_json::from_slice(&b).ok()?;
                let s = if json_version { v["version"].as_str() } else { v["tag_name"].as_str() };
                s.map(|s| s.trim().trim_start_matches('v').to_string()).filter(|s| !s.is_empty())
            });
            let _ = tx.send((url, ver));
        });
    };
    for u in latest_urls() {
        send(&tx, u, true);
        asked += 1;
    }
    // GitHub's API names the newest release without any CDN in between
    send(&tx, format!("https://api.github.com/repos/{REPO}/releases/latest"), false);
    asked += 1;
    // the cache-proof tag paths of the versions that could come next (two jsDelivr hosts each)
    for v in next_versions() {
        for c in ["https://cdn.jsdelivr.net", "https://gcore.jsdelivr.net"] {
            send(&tx, format!("{c}/gh/{REPO}@v{v}/latest.json"), true);
            asked += 1;
        }
    }
    drop(tx);
    let mut best: Option<String> = None;
    let mut answered = 0;
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    for _ in 0..asked {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        let Ok((url, ver)) = rx.recv_timeout(left) else { break };
        let Some(ver) = ver else { continue };
        answered += 1;
        sys::log(&format!("update: {} says {ver}", url.split('?').next().unwrap_or(&url)));
        if best.as_ref().map(|b| newer(&ver, b)).unwrap_or(true) {
            best = Some(ver);
        }
    }
    if answered == 0 { Err(asked) } else { best.ok_or(asked) }
}
/// Downloads and verifies one version's installer: (setup bytes, signature bytes).
fn fetch_signed(version: &str) -> Result<(Vec<u8>, Vec<u8>), String> {
    let mut sig = None;
    for u in file_urls(version, "Wink-Setup.exe.sig2", &format!("Wink-Setup-{version}.exe.sig2")) {
        if let Some(b) = get(&u, 20).filter(|b| b.len() < 400) {
            sig = Some(b);
            break;
        }
    }
    let sig = sig.ok_or(format!("version {version} was found, but its signature could not be downloaded"))?;
    let mut last = format!("version {version} was found, but its installer could not be downloaded");
    for u in file_urls(version, "Wink-Setup.exe", &format!("Wink-Setup-{version}.exe.bin")) {
        let Some(b) = get(&u, 600) else { continue };
        if signed(&b, &sig) {
            return Ok((b, sig));
        }
        last = "the download is not signed by this project".into();
        sys::log(&format!("update {version}: a copy from {} failed the signature check", u.split('/').nth(2).unwrap_or("?")));
    }
    Err(last)
}

/// "none" | "ready 2.8.1" | "failed: why"
pub fn check() -> String {
    let _g = BUSY.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((v, _, _)) = READY.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        return format!("ready {v}");
    }
    let version = match latest_version() {
        Ok(v) => v,
        Err(_) => return "failed: no update server could be reached (GitHub and jsDelivr) — check the internet or the VPN".into(),
    };
    if !newer(&version, env!("CARGO_PKG_VERSION")) {
        return "none".into();
    }
    // the loop guard: if this very version was handed to the installer within the last hour and this
    // copy is still the old one, the install did not take — wait a while instead of looping
    let attempt = settings::get("installAttempt").as_str().unwrap_or("").to_string();
    if let Some((av, at)) = attempt.split_once(' ') {
        if av == version && at.parse::<u64>().map(|t| sys::now_ms().saturating_sub(t) < 3600_000).unwrap_or(false) {
            return "failed: the update did not take over — try again in a while or run Wink-Setup.exe".into();
        }
    }
    match fetch_signed(&version) {
        Ok((setup, sig)) => {
            let path = dir().join(format!("Wink-Setup-{version}.exe"));
            if std::fs::write(&path, &setup).is_err() {
                return "failed: could not save the installer".into();
            }
            *READY.lock().unwrap_or_else(|p| p.into_inner()) = Some((version.clone(), path, sig));
            sys::helper(json!({ "t": "update", "version": version }));
            format!("ready {version}")
        }
        Err(e) => format!("failed: {e}"),
    }
}

/// Starts the installer elevated. Ok(true) = it runs; Ok(false) = the user said no to the UAC prompt.
fn launch(setup: &PathBuf) -> Result<bool, String> {
    let file = HSTRING::from(setup.to_string_lossy().as_ref());
    let params = HSTRING::from("/S");
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: windows::core::w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    match unsafe { ShellExecuteExW(&mut info) } {
        Ok(()) => Ok(true),
        Err(_) => {
            let e = unsafe { GetLastError() };
            if e == ERROR_CANCELLED {
                Ok(false)
            } else {
                Err(format!("could not start the installer ({})", e.0))
            }
        }
    }
}

/// "ok" | "declined" | "none" | "failed: why"
pub fn install_now() -> String {
    let Some((v, setup, sig)) = READY.lock().unwrap_or_else(|p| p.into_inner()).clone() else { return "none".into() };
    match std::fs::read(&setup) {
        Ok(b) if signed(&b, &sig) => {}
        _ => {
            *READY.lock().unwrap_or_else(|p| p.into_inner()) = None;
            return "failed: the installer changed since it was checked".into();
        }
    }
    sys::log(&format!("installing update {v}"));
    match launch(&setup) {
        Ok(true) => {
            settings::put("installAttempt", format!("{v} {}", sys::now_ms()).into());
            "ok".into()
        }
        Ok(false) => {
            sys::log("update: the admin prompt was declined");
            "declined".into()
        }
        Err(e) => format!("failed: {e}"),
    }
}
/// The first start after an update says so, once.
fn announce() {
    let now = env!("CARGO_PKG_VERSION");
    let before = settings::get("lastVersion").as_str().unwrap_or("").to_string();
    if before != now {
        settings::put("lastVersion", now.into());
        if !before.is_empty() && newer(now, &before) {
            sys::helper(json!({ "t": "updated", "version": now }));
        }
    }
}

const FRESH: u64 = 4 * 60_000; // right after start a UAC prompt is expected: install by itself then
const EVERY: u64 = 4 * 3600_000; // how often the mirrors are asked
const RETRY: u64 = 20 * 60_000; // ... and how soon again after none answered

pub fn start() {
    std::thread::spawn(|| {
        let began = sys::now_ms();
        std::thread::sleep(Duration::from_secs(6)); // the page is listening by now
        announce();
        std::thread::sleep(Duration::from_secs(14));
        let mut next_check = 0u64;
        let mut tried_fresh = false;
        loop {
            let auto = settings::packaged() && settings::get("autoUpdate") != Value::Bool(false);
            let now = sys::now_ms();
            if settings::packaged() && now >= next_check {
                let r = check();
                next_check = now + if r.starts_with("failed") { RETRY } else { EVERY };
                if r.starts_with("failed") {
                    sys::log(&format!("update check {r}"));
                }
            }
            let ready = READY.lock().unwrap_or_else(|p| p.into_inner()).is_some();
            if auto && ready && !tried_fresh && sys::now_ms().saturating_sub(began) < FRESH {
                tried_fresh = true;
                if install_now() == "ok" {
                    return; // the installer closes this copy and starts the new one
                }
            }
            std::thread::sleep(Duration::from_secs(20));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(newer("2.10.0", "2.9.9"));
        assert!(newer("v2.1.1", "2.1.0"));
        assert!(!newer("2.1.0", "2.1.0"));
        assert!(!newer("", "2.1.0"));
        assert!(newer("2.8.3", "2.8.2"));
    }
}
