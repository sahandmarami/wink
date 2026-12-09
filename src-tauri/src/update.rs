// Updates: now and then the app asks GitHub whether a newer release exists, downloads its installer, checks
// that it was signed with the project's key, and tells the page. With "Update automatically" on (the default)
// it then installs itself at a quiet moment: right after the app has started, or once nobody has touched the
// computer for a few minutes. Otherwise one click installs it. The next start says what happened.
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};
use windows::core::HSTRING;
use windows::Win32::System::Com::Urlmon::URLDownloadToFileW;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

use crate::{settings, sys};

const BASE: &str = "https://github.com/sahandmarami/wink/releases/latest/download";
// jsDelivr serves the dist branch: the same signed files, on a CDN that Iranian networks reach
const MIRROR: &str = "https://cdn.jsdelivr.net/gh/sahandmarami/wink@dist";
/// The public half of the release-signing key (Ed25519). The private half lives in the repository's secrets
/// and in a private gist; both were refreshed with the 2.6.2 chain restart.
// the update signer's public key. The 2.6.2 key is a fresh pair: the 2.5.3 private half was lost with
// another build-box reset, and an Ed25519 public key admits no derivation — so the chain restarts at
// 2.6.2 (installed manually once) and every release after verifies against this one.
const KEY: [u8; 32] = [140, 39, 136, 113, 25, 181, 71, 195, 215, 137, 154, 50, 58, 127, 226, 217, 107, 200, 88, 200, 16, 178, 129, 26, 33, 149, 22, 167, 68, 74, 107, 201];

static READY: Mutex<Option<(String, PathBuf)>> = Mutex::new(None);

fn dir() -> PathBuf {
    let d = std::env::temp_dir().join("WinkUpdate");
    let _ = std::fs::create_dir_all(&d);
    d
}
fn fetch(name: &str) -> Option<PathBuf> {
    fetch_as(name, name)
}

// GitHub first; on failure the jsDelivr mirror under `mirror_name`. The installer and its
// signature travel under a versioned name ("Wink-Setup-2.6.18.exe.bin"): jsDelivr caches branch
// paths for hours, so one shared filename could hand back the previous release's bytes — a
// versioned filename can never go stale, and the Ed25519 check still guards every byte either
// way. latest.json stays on the branch on purpose: a stale copy only delays the *notice* of an
// update by a few hours, it can never install anything wrong.
fn fetch_as(name: &str, mirror_name: &str) -> Option<PathBuf> {
    let to = dir().join(name);
    let _ = std::fs::remove_file(&to);
    let url = format!("{BASE}/{name}?t={}", sys::now_ms()); // the query keeps Windows from serving an old copy
    let got = unsafe { URLDownloadToFileW(None, &HSTRING::from(url), &HSTRING::from(to.to_string_lossy().as_ref()), 0, None).is_ok() } && to.exists();
    if !got {
        // plenty of networks — Iran's among them — cannot reach GitHub at all; the user's own
        // log said so twice ("update check failed: could not reach GitHub"). The same signed
        // files ride jsDelivr from the dist branch, refreshed at every release.
        let murl = format!("{MIRROR}/{mirror_name}?t={}", sys::now_ms());
        unsafe { URLDownloadToFileW(None, &HSTRING::from(murl), &HSTRING::from(to.to_string_lossy().as_ref()), 0, None).ok()? };
    }
    to.exists().then_some(to)
}
fn newer(a: &str, than: &str) -> bool {
    let n = |s: &str| s.trim_start_matches('v').split('.').map(|p| p.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    n(a) > n(than)
}
fn signed(file: &PathBuf, sig_file: &PathBuf) -> bool {
    use base64::Engine;
    let (Ok(data), Ok(sig)) = (std::fs::read(file), std::fs::read_to_string(sig_file)) else { return false };
    let Ok(sig) = base64::engine::general_purpose::STANDARD.decode(sig.trim()) else { return false };
    let (Ok(pk), Ok(sig)) = (ed25519_compact::PublicKey::from_slice(&KEY), ed25519_compact::Signature::from_slice(&sig)) else { return false };
    pk.verify(&data, &sig).is_ok()
}
/// "none" | "ready 2.2.0" | "failed: why"
pub fn check() -> String {
    if let Some((v, _)) = READY.lock().unwrap().as_ref() {
        return format!("ready {v}");
    }
    let Some(info) = fetch("latest.json").and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str::<Value>(&t).ok()) else {
        return "failed: could not reach GitHub".into();
    };
    let version = info["version"].as_str().unwrap_or("").to_string();
    if !newer(&version, env!("CARGO_PKG_VERSION")) {
        return "none".into();
    }
    // the loop guard: 2.6.5 once re-installed itself every minute for 40 minutes because the
    // installer never actually replaced this copy. If we already handed this very version to the
    // installer and the running build is STILL the old one, stop retrying for a day.
    let attempt = settings::get("installAttempt").as_str().unwrap_or("").to_string();
    if let Some((av, at)) = attempt.split_once(' ') {
        if av == version && at.parse::<u64>().map(|t| sys::now_ms().saturating_sub(t) < 24 * 3600_000).unwrap_or(false) {
            sys::log(&format!("update {version}: the installer already ran {} min ago and this copy is still {} — stopping the retry loop", sys::now_ms().saturating_sub(at.parse::<u64>().unwrap_or(0)) / 60_000, env!("CARGO_PKG_VERSION")));
            return "failed: the update did not take over — install it manually".into();
        }
    }
    let (Some(setup), Some(sig)) = (
        fetch_as("Wink-Setup.exe", &format!("Wink-Setup-{version}.exe.bin")),
        fetch_as("Wink-Setup.exe.sig", &format!("Wink-Setup-{version}.exe.sig")),
    ) else {
        return "failed: download did not finish".into();
    };
    if !signed(&setup, &sig) {
        let _ = std::fs::remove_file(&setup);
        sys::log(&format!("update {version}: the installer's signature is wrong, it was thrown away"));
        return "failed: the download is not signed by this project".into();
    }
    *READY.lock().unwrap() = Some((version.clone(), setup));
    sys::helper(json!({ "t": "update", "version": version }));
    format!("ready {version}")
}
/// Runs the downloaded installer quietly over the very same folder and starts the new copy.
/// A tiny batch does the handover — it closes this copy (under its present name or the one it had
/// before the Wink rename), waits a moment for the file handles to release, installs silently with /S,
/// and passes this app's own folder with /D so the installer always lands exactly where Wink runs from
/// (true for the Setup install and the portable zip alike). The first Wink start after an update made
/// through the older Peeky updater lands on the Peeky.exe alias the installer leaves behind, so that
/// name is tried as well. The batch is started through cmd's "start", so it is not this app's child
/// and outlives the app it closes.
/// The shared half of install and rollback: re-sign-check the setup one last time and hand over to a
/// tiny batch that closes this copy, installs silently with /S, and passes this app's own folder with
/// /D so the installer always lands exactly where the app runs from. The batch is started through
/// cmd's "start", so it is not this app's child and outlives the app it closes.
fn launch(setup: &PathBuf) -> bool {
    // The installer is per-user ($LOCALAPPDATA\Programs\Wink) and needs no elevation: raising
    // it with PowerShell -Verb RunAs put a UAC prompt on every silent update, and one declined
    // prompt cancelled the whole update. /D is not passed on purpose — NSIS cannot quote it and
    // a username containing a space would truncate the install path. The default install dir is
    // exactly where this copy runs from, and the installer itself closes the running app,
    // replaces it and starts the new exe.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let started = std::process::Command::new(setup)
        .arg("/S")
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .is_ok();
    if !started {
        let _ = sys::shell_open(&setup.to_string_lossy(), Some("/S"));
    }
    true
}

pub fn install() -> bool {
    let Some((v, setup)) = READY.lock().unwrap().clone() else { return false };
    if !signed(&setup, &dir().join("Wink-Setup.exe.sig")) {
        return false; // the file changed since it was checked
    }
    sys::log(&format!("installing update {v}"));
    settings::put("installAttempt", format!("{v} {}", sys::now_ms()).into());
    // remember where we came from: "roll back to the previous version" points here
    settings::put("prevVersion", env!("CARGO_PKG_VERSION").into());
    launch(&setup)
}

/// Roll back to the version this copy updated from. The user of a new release does not have to keep
/// it: one click fetches the previous release's installer from its own tag, checks it against the
/// same signing key, and hands it to the same silent-install path. prevVersion is flipped first so
/// the older copy can step forward again in turn — trying a version and bouncing back is free.
pub fn downgrade() -> String {
    if let Some((v, _)) = READY.lock().unwrap().as_ref() {
        return format!("ok {v}");
    }
    let target = settings::get("prevVersion").as_str().unwrap_or("").to_string();
    if target.is_empty() || target == env!("CARGO_PKG_VERSION") {
        return "none".into();
    }
    if newer(env!("CARGO_PKG_VERSION"), &target) {
        return "failed: nothing to roll back to".into(); // prevVersion must be older than this build
    }
    let base = format!("https://github.com/sahandmarami/wink/releases/download/v{target}");
    let (setup, sig) = (dir().join("Wink-Setup.exe"), dir().join("Wink-Setup.exe.sig"));
    let mirror = format!("https://cdn.jsdelivr.net/gh/sahandmarami/wink@v{target}");
    for (name, to) in [("Wink-Setup.exe", &setup), ("Wink-Setup.exe.sig", &sig)] {
        let _ = std::fs::remove_file(to);
        let url = format!("{base}/{name}?t={}", sys::now_ms()); // the query keeps Windows from serving an old copy
        let ok = unsafe { URLDownloadToFileW(None, &HSTRING::from(url), &HSTRING::from(to.to_string_lossy().as_ref()), 0, None).is_ok() } && to.exists();
        if !ok {
            // the release tag points at the dist commit, so the very same files also sit on
            // jsDelivr under the tag's own name — reachable where GitHub is not
            let mname = if name == "Wink-Setup.exe" { "Wink-Setup.exe.bin" } else { name };
            let murl = format!("{mirror}/{mname}?t={}", sys::now_ms());
            if unsafe { URLDownloadToFileW(None, &HSTRING::from(murl), &HSTRING::from(to.to_string_lossy().as_ref()), 0, None).is_err() } || !to.exists() {
                return "failed: could not fetch the previous version".into();
            }
        }
    }
    if !signed(&setup, &sig) {
        let _ = std::fs::remove_file(&setup);
        sys::log(&format!("rollback {target}: the installer's signature is wrong, it was thrown away"));
        return "failed: the download is not signed by this project".into();
    }
    settings::put("prevVersion", env!("CARGO_PKG_VERSION").into());
    sys::log(&format!("rolling back to {target}"));
    launch(&setup);
    format!("ok {target}")
}

/// How long nobody has pressed a key or moved the mouse, anywhere (ms).
fn idle_ms() -> u64 {
    unsafe {
        let mut li = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        if !GetLastInputInfo(&mut li).as_bool() {
            return 0;
        }
        GetTickCount().wrapping_sub(li.dwTime) as u64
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

const FRESH: u64 = 3 * 60_000; // the app started this recently: nobody is using it yet
const AWAY: u64 = 3 * 60_000; // nobody has touched the computer for this long
const EVERY: u64 = 6 * 3600_000; // how often GitHub is asked
const RETRY: u64 = 30 * 60_000; // ... and how soon again after it could not be reached

pub fn start() {
    std::thread::spawn(|| {
        let began = sys::now_ms();
        std::thread::sleep(Duration::from_secs(6)); // the page is listening by now
        announce();
        std::thread::sleep(Duration::from_secs(39));
        let mut next_check = 0u64;
        loop {
            let auto = settings::packaged() && settings::get("autoUpdate") != Value::Bool(false);
            let now = sys::now_ms();
            if auto && now >= next_check {
                let r = check();
                next_check = now + if r.starts_with("failed") { RETRY } else { EVERY };
                if r.starts_with("failed") {
                    sys::log(&format!("update check {r}"));
                }
            }
            if auto && READY.lock().unwrap().is_some() {
                let fresh = sys::now_ms().saturating_sub(began) < FRESH;
                if (fresh || idle_ms() >= AWAY) && install() {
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

    /// The installer in dist/ and the signature installer/sign.mjs wrote for it must be accepted; a changed file must not.
    /// (Skipped when no signed installer has been built here.)
    #[test]
    fn signature_made_by_the_release_script_is_accepted() {
        let dist = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("dist");
        let (setup, sig) = (dist.join("Peeky-Setup.exe"), dist.join("Peeky-Setup.exe.sig"));
        if !setup.exists() || !sig.exists() {
            return;
        }
        assert!(signed(&setup, &sig));
        let bad = std::env::temp_dir().join("wink-tampered.exe");
        let mut data = std::fs::read(&setup).unwrap();
        data[1000] ^= 1;
        std::fs::write(&bad, data).unwrap();
        assert!(!signed(&bad, &sig));
        let _ = std::fs::remove_file(bad);
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(newer("2.10.0", "2.9.9"));
        assert!(newer("v2.1.1", "2.1.0"));
        assert!(!newer("2.1.0", "2.1.0"));
        assert!(!newer("", "2.1.0"));
    }
}