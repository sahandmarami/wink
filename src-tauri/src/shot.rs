// Screenshots that land in a folder.
//
// 2.8.3: the camera button opens Windows' snipping bar again (region / window / full screen), the way it worked
// before 2.8.2, but by pressing Win+Shift+S for the user (SendInput) — exactly what the keyboard shortcut does.
// The old way (ms-screenclip: through ShellExecute, up to 2.8.1) launched the bar as a program, which took the
// foreground, so a fullscreen game, video or F11 browser minimized and the snip showed the desktop. The URI is
// only the fallback now, when the synthesized shortcut did not bring the bar up (an elevated program in front
// blocks injected keys). The bar puts the snip on the clipboard; Wink watches the clipboard for the next picture
// (up to two minutes), saves it in Downloads\Wink Screenshots and the pill says where it went.
//
// Right-click on the camera = the 2.8.2 instant capture: Wink copies the screen that holds the window in front
// itself (DWM-composed picture), keeps its own pill out of it (WDA_EXCLUDEFROMCAPTURE, or a brief hide) and saves
// a PNG in the same folder. Nothing in this file activates a window.
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::time::Duration;

use serde_json::json;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::{clip, sys};

static RUN: AtomicU64 = AtomicU64::new(0); // the newest snip request wins; older watchers stop
static BUSY: AtomicBool = AtomicBool::new(false); // one instant capture at a time

pub fn dir() -> PathBuf {
    let base = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(sys::data_dir);
    let d = base.join("Downloads").join("Wink Screenshots");
    let _ = std::fs::create_dir_all(&d);
    d
}
pub fn open_dir() {
    let _ = std::process::Command::new("explorer").arg(dir()).spawn();
}
fn stamp() -> String {
    let t = unsafe { GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}.{:02}.{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

fn save(png: &[u8], black: bool) {
    let to = crate::bale::dedupe(&dir(), &format!("Screenshot {}.png", stamp()));
    match std::fs::write(&to, png) {
        Ok(_) => {
            sys::log(&format!("screenshot saved: {}{}", to.display(), if black { " (all black: the program in front blocks capture)" } else { "" }));
            sys::helper(json!({
                "t": "shot", "path": to.to_string_lossy(), "black": black,
                "name": to.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            }));
        }
        Err(e) => sys::log(&format!("screenshot: could not save ({e})")),
    }
}

/// The camera button: the whole screen the user is looking at, right now, with the focus left where it is.
pub fn start() {
    if BUSY.swap(true, SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        let shot = unsafe { grab() };
        BUSY.store(false, SeqCst);
        let Some((px, w, h)) = shot else {
            sys::log("screenshot: the screen could not be copied");
            sys::helper(json!({ "t": "shot-failed" }));
            return;
        };
        let black = px.chunks_exact(3).all(|p| p[0] < 4 && p[1] < 4 && p[2] < 4);
        match encode(&px, w, h) {
            Some(png) => save(&png, black),
            None => {
                sys::log("screenshot: PNG encoding failed");
                sys::helper(json!({ "t": "shot-failed" }));
            }
        }
    });
}

fn encode(rgb: &[u8], w: u32, h: u32) -> Option<Vec<u8>> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    use image::{ExtendedColorType, ImageEncoder};
    let mut out = Vec::with_capacity(rgb.len() / 4);
    PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Adaptive)
        .write_image(rgb, w, h, ExtendedColorType::Rgb8)
        .ok()?;
    Some(out)
}

/// The monitor of the window in front (the one the user is looking at); the cursor's monitor when the island or
/// nothing is in front. Physical pixels (the process is per-monitor DPI aware).
unsafe fn target_monitor() -> Option<RECT> {
    let me = sys::hwnd();
    let fg = GetForegroundWindow();
    let mon = if !fg.0.is_null() && sys::root_of(fg) != me {
        MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST)
    } else {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
    };
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !GetMonitorInfoW(mon, &mut mi).as_bool() {
        return None;
    }
    let r = mi.rcMonitor;
    (r.right > r.left && r.bottom > r.top).then_some(r)
}

/// Copies the monitor as RGB bytes with Wink's own window left out of the picture.
unsafe fn grab() -> Option<(Vec<u8>, u32, u32)> {
    let r = target_monitor()?;
    let me = sys::hwnd();
    // Keep the pill out: excluded from capture (Windows 10 2004+). Where that is refused the window is hidden for
    // a moment instead; a hide never moves the focus (and the island never has it here: it is WS_EX_NOACTIVATE).
    let mut hidden = false;
    let mut excluded = false;
    if !me.0.is_null() {
        excluded = SetWindowDisplayAffinity(me, WDA_EXCLUDEFROMCAPTURE).is_ok();
        if !excluded && IsWindowVisible(me).as_bool() {
            let _ = ShowWindow(me, SW_HIDE);
            hidden = true;
        }
        // the compositor has to draw one frame without it before the copy
        std::thread::sleep(Duration::from_millis(if excluded { 90 } else { 140 }));
    }
    let shot = copy_rect(r);
    if excluded {
        let _ = SetWindowDisplayAffinity(me, WDA_NONE);
    }
    if hidden {
        let _ = ShowWindow(me, SW_SHOWNOACTIVATE);
        let _ = SetWindowPos(me, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    shot
}

unsafe fn copy_rect(r: RECT) -> Option<(Vec<u8>, u32, u32)> {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let screen = GetDC(None);
    if screen.0.is_null() {
        return None;
    }
    let mem = CreateCompatibleDC(Some(screen));
    let mut bi = BITMAPINFO::default();
    bi.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
    let mut bits: *mut c_void = std::ptr::null_mut();
    let Ok(bmp) = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0) else {
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        return None;
    };
    let old = SelectObject(mem, HGDIOBJ(bmp.0));
    let ok = BitBlt(mem, 0, 0, w, h, Some(screen), r.left, r.top, SRCCOPY | CAPTUREBLT).is_ok();
    let mut rgb = Vec::new();
    if ok && !bits.is_null() {
        let bgra = std::slice::from_raw_parts(bits as *const u8, (w * h * 4) as usize);
        rgb.reserve_exact((w * h * 3) as usize);
        for p in bgra.chunks_exact(4) {
            rgb.extend_from_slice(&[p[2], p[1], p[0]]);
        }
    }
    SelectObject(mem, old);
    let _ = DeleteObject(HGDIOBJ(bmp.0));
    let _ = DeleteDC(mem);
    ReleaseDC(None, screen);
    ok.then_some((rgb, w as u32, h as u32))
}

/// Presses Win+Shift+S for the user. true = the whole chord went in.
unsafe fn press_win_shift_s() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let key = |vk: VIRTUAL_KEY, up: bool, ext: bool| {
        let mut flags = KEYBD_EVENT_FLAGS(0);
        if up {
            flags |= KEYEVENTF_KEYUP;
        }
        if ext {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) as u16, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
    };
    let chord = [
        key(VK_LWIN, false, true),
        key(VK_LSHIFT, false, false),
        key(VIRTUAL_KEY(b'S' as u16), false, false),
        key(VIRTUAL_KEY(b'S' as u16), true, false),
        key(VK_LSHIFT, true, false),
        key(VK_LWIN, true, true),
    ];
    SendInput(&chord, std::mem::size_of::<INPUT>() as i32) as usize == chord.len()
}
/// Is Windows' snipping overlay in front? (ScreenClippingHost.exe on Windows 10 and early 11, SnippingTool.exe
/// on current Windows 11.)
fn snip_bar_up() -> bool {
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() {
        return false;
    }
    let exe = sys::exe_of_pid(sys::pid_of(fg)).unwrap_or_default().to_lowercase();
    exe.ends_with("screenclippinghost.exe") || exe.ends_with("snippingtool.exe")
}

/// The camera button: Windows' own snipping bar, opened by the keyboard shortcut (no program launch, so the
/// window in front keeps the foreground until the bar itself draws over it, like a real Win+Shift+S).
pub fn snip() {
    let me = RUN.fetch_add(1, SeqCst) + 1;
    let before = clip::sequence();
    let pressed = unsafe { press_win_shift_s() };
    std::thread::spawn(move || {
        // give the bar up to 2.5 s to show; if it never did, fall back to the URI
        let mut up = false;
        if pressed {
            for _ in 0..25 {
                std::thread::sleep(Duration::from_millis(100));
                if snip_bar_up() || clip::sequence() != before {
                    up = true;
                    break;
                }
            }
        }
        if !up && RUN.load(SeqCst) == me {
            sys::log(&format!("screenshot: Win+Shift+S {} — opening ms-screenclip: instead", if pressed { "did not bring the snipping bar up" } else { "could not be sent" }));
            sys::shell_open("ms-screenclip:", None);
        }
    });
    std::thread::spawn(move || {
        for _ in 0..240 {
            std::thread::sleep(Duration::from_millis(500));
            if RUN.load(SeqCst) != me {
                return;
            }
            if clip::sequence() == before {
                continue;
            }
            // the snip tool writes the picture a moment after the sequence moves
            let mut png = None;
            for _ in 0..6 {
                png = clip::current_png();
                if png.is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            let Some(png) = png else { return }; // something else (text) was copied: not ours
            save(&png, false);
            return;
        }
    });
}
