// Screenshots that land in a folder: the camera button opens Windows' own snipping bar (ms-screenclip:),
// which only puts the snip on the clipboard. Wink watches the clipboard for the next picture (up to two
// minutes) and saves it as a PNG in Downloads\Wink Screenshots, then the pill says where it went; a click
// on that line shows the file in Explorer.
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::time::Duration;

use serde_json::json;
use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::{clip, sys};

static RUN: AtomicU64 = AtomicU64::new(0); // the newest request wins; older watchers stop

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

pub fn start() {
    let me = RUN.fetch_add(1, SeqCst) + 1;
    let before = clip::sequence();
    sys::shell_open("ms-screenclip:", None);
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
            let to = crate::bale::dedupe(&dir(), &format!("Screenshot {}.png", stamp()));
            match std::fs::write(&to, &png) {
                Ok(_) => {
                    sys::log(&format!("screenshot saved: {}", to.display()));
                    sys::helper(json!({ "t": "shot", "path": to.to_string_lossy(), "name": to.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default() }));
                }
                Err(e) => sys::log(&format!("screenshot: could not save ({e})")),
            }
            return;
        }
    });
}
