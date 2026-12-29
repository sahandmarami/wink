// The app firewall: shows the installed programs and lets the user block any one of them from the internet,
// with Windows Firewall rules. The rules cover outgoing and incoming traffic on every profile (domain,
// private, public), so an app stays cut off even though the laptop's WiFi is on — the block is per program,
// not per network. Applying rules needs an Administrator prompt; reading the list does not.
//
// The blocked list mirrors itself in firewall.json next to the other data files, so the switch can show its
// state without reading Windows Firewall back. When a rule could not be written the change is undone here.
use std::ffi::c_void;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use windows::core::HSTRING;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{RegCloseKey, RegEnumKeyExW, RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegOpenKeyExW};

use crate::{elevate, sys};

const RULE_PREFIX: &str = "Wink Guard";
/// The name the rules carried before 2.4 (it is removed alongside the new one, so a renamed rule
/// never leaves an orphan behind).
const OLD_PREFIX: &str = "Peeky Guard";
const MAX_APPS: usize = 200;
const MAX_ICONS: usize = 120;

fn fnv(data: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}
/// One stable rule name per program path (both directions share it).
fn rule_name(path: &str) -> String {
    format!("{RULE_PREFIX} {:08x}", fnv(path.to_lowercase().as_bytes()) as u32)
}

// ---------------------------------------------------------------- the blocked list (our own mirror)
fn blocked_file() -> PathBuf {
    sys::data_dir().join("firewall.json")
}
fn load_blocked() -> Vec<String> {
    std::fs::read_to_string(blocked_file()).ok().and_then(|t| serde_json::from_str::<Vec<String>>(&t).ok()).unwrap_or_default()
}
fn save_blocked(list: &[String]) {
    let _ = std::fs::write(blocked_file(), serde_json::to_string(list).unwrap_or_default());
}

// ---------------------------------------------------------------- installed programs, from the registry
fn reg_string(root: HKEY, path: &str, name: &str) -> String {
    let mut buf = [0u16; 600];
    let mut n = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(root, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut c_void), Some(&mut n))
    };
    if r != ERROR_SUCCESS { return String::new(); }
    sys::from_wide(&buf)
}
fn reg_dword(root: HKEY, path: &str, name: &str) -> u32 {
    let mut v = 0u32;
    let mut n = 4u32;
    let r = unsafe {
        RegGetValueW(root, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut c_void), Some(&mut n))
    };
    if r != ERROR_SUCCESS { 0 } else { v }
}
fn subkeys(root: HKEY, path: &str) -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut k) != ERROR_SUCCESS {
            return out;
        }
        for i in 0..1000u32 {
            let mut name = [0u16; 512];
            let mut n = (name.len() * 2) as u32;
            if RegEnumKeyExW(k, i, Some(windows::core::PWSTR(name.as_mut_ptr())), &mut n, None, None, None, None) != ERROR_SUCCESS {
                break;
            }
            out.push(sys::from_wide(&name));
        }
        let _ = RegCloseKey(k);
    }
    out
}
/// DisplayIcon comes in several shapes: "C:\x\app.exe", "C:\x\app.exe,0", "\"C:\dir with spaces\app.exe\",-1".
/// The program path is pulled out of whatever form it takes.
fn icon_to_exe(icon: &str) -> Option<String> {
    let inner = icon.trim().trim_matches('"');
    let head = inner.split(',').next().unwrap_or("").trim_matches('"').trim();
    if head.to_lowercase().ends_with(".exe") { Some(head.to_string()) } else { None }
}
fn windows_dir() -> String {
    std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()).to_lowercase()
}

/// (name, exe path) pairs of the installed programs. Entries Windows marks as system components, and
/// anything under the Windows folder, are left out; duplicate paths appear once.
fn installed_apps() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let win = windows_dir();
    let me = std::env::current_exe().map(|p| p.to_string_lossy().to_lowercase()).unwrap_or_default();
    let bases: [(HKEY, &str); 3] = [
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
        (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
        (HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Uninstall"),
    ];
    for (root, base) in bases {
        for key in subkeys(root, base) {
            if out.len() >= MAX_APPS * 2 {
                break;
            }
            let path = format!("{base}\\{key}");
            if reg_dword(root, &path, "SystemComponent") == 1 || reg_dword(root, &path, "WindowsInstaller") == 1 {
                continue;
            }
            let name = reg_string(root, &path, "DisplayName").trim().to_string();
            let icon = reg_string(root, &path, "DisplayIcon");
            let Some(exe) = icon_to_exe(&icon) else { continue };
            let low = exe.to_lowercase();
            if !seen.insert(low.clone()) || low.starts_with(&win) || low == me {
                continue;
            }
            if !Path::new(&exe).exists() {
                continue;
            }
            let name = if name.is_empty() {
                Path::new(&exe).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Program".into())
            } else {
                name
            };
            out.push((name, exe));
            if out.len() >= MAX_APPS {
                break;
            }
        }
        if out.len() >= MAX_APPS {
            break;
        }
    }
    out.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    out.dedup_by(|a, b| a.1.eq_ignore_ascii_case(&b.1));
    out
}

// ---------------------------------------------------------------- what Windows Firewall really holds
/// Reads the real "Wink Guard *" rules (no admin needed) and which firewall profiles are switched off.
/// Returns None when PowerShell could not answer — then the mirror file is all there is.
struct Real {
    rules: std::collections::HashMap<String, (bool, bool)>, // rule name → (outbound block, inbound block)
    off: Vec<String>,                                         // firewall profiles that are off
}
fn read_real() -> Option<Real> {
    use std::os::windows::process::CommandExt;
    let script = r#"$ErrorActionPreference='SilentlyContinue'
Get-NetFirewallRule -DisplayName 'Wink Guard *' | Where-Object { $_.Enabled -eq 'True' -and $_.Action -eq 'Block' } | ForEach-Object { 'R|' + $_.DisplayName + '|' + $_.Direction }
Get-NetFirewallProfile | Where-Object { $_.Enabled -eq 'False' } | ForEach-Object { 'P|' + $_.Name }
'END'"#;
    let bytes: Vec<u8> = script.encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
    let out = std::process::Command::new("powershell.exe")
        .creation_flags(0x0800_0000)
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &sys::b64(&bytes)])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    if !text.contains("END") {
        return None;
    }
    let mut real = Real { rules: Default::default(), off: Vec::new() };
    for line in text.lines() {
        let parts: Vec<&str> = line.trim().split('|').collect();
        match parts.as_slice() {
            ["R", name, dir] => {
                let e = real.rules.entry(name.to_string()).or_insert((false, false));
                if dir.eq_ignore_ascii_case("Outbound") { e.0 = true } else { e.1 = true }
            }
            ["P", name] => real.off.push(name.to_string()),
            _ => {}
        }
    }
    Some(real)
}

// ---------------------------------------------------------------- the page's list
pub fn list() -> Value {
    let mirror = load_blocked();
    let real = read_real();
    // a program counts as blocked when its outbound rule really exists in Windows Firewall
    let is_blocked = |path: &str| -> bool {
        match &real {
            Some(r) => r.rules.get(&rule_name(path)).map(|(o, _)| *o).unwrap_or(false),
            None => mirror.iter().any(|p| p.eq_ignore_ascii_case(path)),
        }
    };
    let mut apps = installed_apps();
    // programs picked by hand ("choose a program…") are not in the Uninstall list: keep them in view
    for p in &mirror {
        if !apps.iter().any(|(_, x)| x.eq_ignore_ascii_case(p)) && Path::new(p).exists() {
            let name = Path::new(p).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Program".into());
            apps.insert(0, (name, p.clone()));
        }
    }
    let mut items = Vec::new();
    let mut now_blocked = Vec::new();
    for (i, (name, path)) in apps.into_iter().enumerate() {
        let icon = if i < MAX_ICONS { sys::file_icon_b64(&path) } else { None };
        let b = is_blocked(&path);
        let half = real.as_ref().and_then(|r| r.rules.get(&rule_name(&path))).map(|(o, i)| *o != *i).unwrap_or(false);
        if b {
            now_blocked.push(path.clone());
        }
        items.push(json!({ "name": name, "path": path, "blocked": b, "half": half, "icon": icon }));
    }
    // the mirror follows the truth (a rule removed in Windows' own firewall settings shows as open again),
    // but keeps hand-picked programs whose rules are in place
    if real.is_some() {
        let mut keep = now_blocked;
        for p in &mirror {
            if !keep.iter().any(|x| x.eq_ignore_ascii_case(p)) && is_blocked(p) {
                keep.push(p.clone());
            }
        }
        save_blocked(&keep);
    }
    let off = real.as_ref().map(|r| r.off.clone()).unwrap_or_default();
    json!({ "items": items, "firewallOff": off, "checked": real.is_some() })
}

/// Blocks or unblocks one program. The mirror list is updated at once (the switch must not sit in limbo),
/// and undone again if the elevated run reports failure.
pub fn set(path: &str, on: bool) -> Value {
    let path = path.trim();
    let bad = json!({ "ok": false, "error": "that path cannot be used" });
    if path.is_empty() || path.len() > 500 || path.chars().any(|c| c == '"' || c == '\n' || c == '\r' || c == '%') || !path.to_lowercase().ends_with(".exe") || !Path::new(path).exists() {
        return bad;
    }
    let low = path.to_lowercase();
    let mut blocked = load_blocked();
    if on {
        if !blocked.iter().any(|p| p.to_lowercase() == low) {
            blocked.push(path.to_string());
        }
    } else {
        blocked.retain(|p| p.to_lowercase() != low);
    }
    save_blocked(&blocked);
    sys::helper(json!({ "t": "netlockpending", "path": path, "on": on }));

    let rule = rule_name(path);
    let old_rule = format!("{OLD_PREFIX} {}", &rule[RULE_PREFIX.len() + 1..]); // the 2.3 name for the same program
    let quoted = format!("'{}'", path.replace('\'', "''")); // PowerShell single-quote escaping
    // The Firewall cmdlets (not netsh) do the work: with $ErrorActionPreference = 'Stop' any failure of
    // New-NetFirewallRule lands in the catch and is reported honestly, where netsh only left an exit code.
    let script = if on {
        format!(
            r#"$ErrorActionPreference = 'Stop'
try {{
  $n = '{rule}'
  Get-NetFirewallRule -DisplayName $n -ErrorAction SilentlyContinue | Remove-NetFirewallRule -ErrorAction SilentlyContinue
  Get-NetFirewallRule -DisplayName '{old_rule}' -ErrorAction SilentlyContinue | Remove-NetFirewallRule -ErrorAction SilentlyContinue
  New-NetFirewallRule -DisplayName $n -Direction Outbound -Action Block -Program {quoted} -Profile Any | Out-Null
  New-NetFirewallRule -DisplayName $n -Direction Inbound -Action Block -Program {quoted} -Profile Any | Out-Null
  Set-Content -Path 'RESULT-FILE' -Value 'ok' -Encoding Ascii
}} catch {{ Set-Content -Path 'RESULT-FILE' -Value 'fail' -Encoding Ascii }}
"#
        )
    } else {
        format!(
            r#"$ErrorActionPreference = 'Continue'
try {{ Get-NetFirewallRule -DisplayName '{rule}' -ErrorAction SilentlyContinue | Remove-NetFirewallRule -ErrorAction SilentlyContinue }} catch {{}}
try {{ Get-NetFirewallRule -DisplayName '{old_rule}' -ErrorAction SilentlyContinue | Remove-NetFirewallRule -ErrorAction SilentlyContinue }} catch {{}}
Set-Content -Path 'RESULT-FILE' -Value 'ok' -Encoding Ascii
"#
        )
    };
    let word = if on { "on" } else { "off" };
    let path_owned = path.to_string(); // the watcher thread outlives this call, so it takes its own copy
    elevate::run(&script, &format!("netlock-{}", &rule[RULE_PREFIX.len() + 1..]), move |status| {
        // the switch must say the truth AND say what happened: the page gets an explicit result,
        // success or failure, so a silently bouncing switch is never the only sign
        sys::helper(json!({ "t": "netlockresult", "ok": status == "ok", "on": on }));
        if status != "ok" {
            // the rules were not written: take the change back so the switch does not lie
            let mut l = load_blocked();
            if on {
                l.retain(|p| p.to_lowercase() != low);
            } else if !l.iter().any(|p| p.to_lowercase() == low) {
                l.push(path_owned.clone());
            }
            save_blocked(&l);
        }
        std::thread::spawn(|| sys::emit("netlock", list())); // re-read what Windows really holds now
        sys::log(&format!("app firewall {word} for {path_owned}: {status}"));
    });
    json!({ "ok": true })
}
