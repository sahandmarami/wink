// Island — a tiny dynamic island for Windows. Rust backend; the pill itself is a transparent WebView2 page.
#![windows_subsystem = "windows"]

mod audio;
mod bt;
mod clip;
mod elevate;
mod hit;
mod media;
mod net;
mod netlock;
mod notif;
mod ocr;
mod phone;
mod poll;
mod relay;
mod settings;
mod shelf;
mod speedo;
mod store;
mod sys;
mod update;
mod wupdate;

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::Ordering::SeqCst;

use serde_json::Value;
use tauri::menu::{CheckMenuItemBuilder, MenuBuilder, MenuItemBuilder};
use tauri::tray::TrayIconBuilder;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOWNOACTIVATE};

use poll::Cmd;

// ---------------------------------------------------------------- commands: mouse and keyboard
#[tauri::command]
fn set_interactive(on: bool) {
    hit::set_interactive(on)
}
#[tauri::command]
fn set_typing(window: tauri::WebviewWindow, on: bool, restore: bool) -> Value {
    let ctx = hit::set_typing(on, restore);
    if on {
        let _ = window.set_focus();
    }
    ctx
}
#[tauri::command]
fn lost_click(info: String) {
    sys::log(&format!("a click reached the island but not the page; performed it anyway ({info})"));
}

// ---------------------------------------------------------------- commands: media, volume, notifications
#[tauri::command]
fn media(cmd: String) {
    match cmd.as_str() {
        "toggle" => poll::send(Cmd::Toggle),
        "next" => poll::send(Cmd::Next),
        "prev" => poll::send(Cmd::Prev),
        _ => {}
    }
}
#[tauri::command]
fn seek(ms: f64) {
    if (0.0..86_400_000.0).contains(&ms) {
        poll::send(Cmd::Seek(ms.round() as i64))
    }
}
#[tauri::command]
fn set_volume(v: f64) {
    poll::send(Cmd::Vol(v.clamp(0.0, 1.0) as f32))
}
#[tauri::command]
fn toggle_mute() {
    poll::send(Cmd::Mute)
}
#[tauri::command]
fn set_viz(on: bool) {
    audio::VIZ.store(on, SeqCst)
}
#[tauri::command]
fn notif_act(id: String, aumid: String) {
    let id: String = id.chars().filter(|c| c.is_ascii_alphanumeric()).take(40).collect();
    let aumid: String = aumid.chars().filter(|c| *c != '\r' && *c != '\n').take(300).collect();
    poll::send(Cmd::Act(id, aumid))
}
#[tauri::command]
fn notif_dismiss(id: String) {
    if let Ok(n) = id.parse::<u32>() {
        poll::send(Cmd::Dismiss(n))
    }
}
#[tauri::command]
fn notif_clear() {
    poll::send(Cmd::ClearAll)
}

// ---------------------------------------------------------------- commands: clipboard
#[tauri::command]
fn clips_get() -> Value {
    clip::list()
}
#[tauri::command(async)]
fn clip_copy(id: u64) -> bool {
    clip::copy(id)
}
#[tauri::command]
fn clip_pin(id: u64) {
    clip::pin(id)
}
#[tauri::command]
fn clip_remove(id: u64) {
    clip::remove(id)
}
#[tauri::command]
fn clips_clear() {
    clip::clear()
}
#[tauri::command]
fn copy_text(text: String) -> bool {
    clip::write_text(&text)
}

// ---------------------------------------------------------------- commands: shelf and downloads
#[tauri::command(async)]
fn shelf_get() -> Value {
    shelf::list()
}
#[tauri::command(async)]
fn shelf_add(paths: Vec<String>) -> Value {
    shelf::add(paths)
}
#[tauri::command]
fn shelf_add_data(request: tauri::ipc::Request<'_>) -> Value {
    let head = |k: &str| request.headers().get(k).and_then(|v| v.to_str().ok()).map(shelf_decode).unwrap_or_default();
    match request.body() {
        tauri::ipc::InvokeBody::Raw(data) => shelf::add_data(&head("x-name"), &head("x-type"), data),
        _ => shelf::list(),
    }
}
fn shelf_decode(s: &str) -> String {
    // header values are percent-encoded by the page (file names may be Persian)
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
#[tauri::command(async)]
fn shelf_add_url(url: String) -> Value {
    shelf::add_url(&url)
}
#[tauri::command]
fn shelf_remove(path: String) {
    shelf::remove(&path)
}
#[tauri::command]
fn shelf_clear() {
    shelf::clear()
}
#[tauri::command]
fn shelf_reveal(path: String) {
    shelf::reveal(&path)
}
#[tauri::command]
fn shelf_drag(paths: Vec<String>) {
    shelf::drag(paths) // on the main thread: this is a real drag-and-drop loop
}
#[tauri::command]
fn open_download(path: String) {
    shelf::open_download(&path)
}

// ---------------------------------------------------------------- commands: settings and small actions
#[tauri::command]
fn settings_get() -> Value {
    settings::payload()
}
#[tauri::command]
fn settings_set(key: String, value: Value) {
    settings::apply(&key, &value)
}
#[tauri::command]
fn bt_list() -> Value {
    serde_json::to_value(bt::list()).unwrap_or(Value::Array(vec![]))
}
#[tauri::command]
fn bt_diag() -> String {
    bt::diag()
}
#[tauri::command]
fn relay_paste() -> String {
    clip::current_text()
}
// relay: the Bale / Telegram bot mailbox between the phone and this PC
#[tauri::command]
fn relay_status() -> Value {
    relay::status()
}
#[tauri::command]
fn relay_list() -> Value {
    relay::list()
}
#[tauri::command]
fn relay_set(tag: String, token: String) -> Value {
    relay::set_token(&tag, &token)
}
#[tauri::command]
fn relay_send_text(tag: String, text: String) -> Value {
    relay::send_text(&tag, &text)
}
// async + spawn_blocking: the file dialog must never sit on the UI thread, or the window can
// freeze while the picker is open and the pick never comes back
#[tauri::command]
async fn relay_send_file(tag: String, path: Option<String>, window: tauri::Window) -> Value {
    tauri::async_runtime::spawn_blocking(move || {
        let picked = match path {
            Some(p) => Some(p),
            None => {
                // the picker needs COM on this thread, and a parent: without one it opened
                // behind the always-on-top island and looked like "nothing happens"
                sys::com_init();
                rfd::FileDialog::new().set_title("Send to the phone").set_parent(&window)
                    .pick_file().map(|p| p.to_string_lossy().to_string())
            }
        };
        let Some(p) = picked else { return serde_json::json!({ "state": "cancelled" }) };
        relay::send_file(&tag, &p)
    })
    .await
    .unwrap_or(serde_json::json!({ "state": "failed", "why": "dialog" }))
}
#[tauri::command]
fn relay_del(tag: String, at: i64) -> bool {
    relay::del(&tag, at)
}
#[tauri::command]
fn relay_reveal(path: String) {
    sys::reveal_in_folder(&path)
}
// inline chat previews: only images, only small ones (the gate lives in relay::read_file_b64)
#[tauri::command]
fn relay_read_file(path: String) -> Option<String> {
    relay::read_file_b64(&path)
}
// a tap on a picture in the chat opens it in the default viewer
#[tauri::command]
fn relay_open_file(path: String) {
    sys::shell_open(&path, None)
}
#[tauri::command]
fn relay_open_dir(tag: String) -> bool {
    relay::open_dir(&tag)
}
// ---------------------------------------------------------------- Wink Phone (the Android companion)
#[tauri::command]
fn phone_status() -> Value {
    phone::status()
}
#[tauri::command]
fn phone_list() -> Value {
    phone::list()
}
#[tauri::command(async)]
fn phone_qr(fresh: bool) -> Value {
    phone::qr(fresh)
}
#[tauri::command]
fn phone_app_qr() -> Value {
    phone::app_qr()
}
#[tauri::command(async)]
fn phone_unpair() -> Value {
    phone::unpair()
}
#[tauri::command]
fn phone_send_text(text: String) -> Value {
    phone::send_text(&text)
}
#[tauri::command]
async fn phone_send_files(paths: Option<Vec<String>>, window: tauri::Window) -> Value {
    tauri::async_runtime::spawn_blocking(move || {
        let picked = match paths {
            Some(p) => p,
            None => {
                sys::com_init();
                rfd::FileDialog::new().set_title("Send to the phone").set_parent(&window)
                    .pick_files().map(|v| v.into_iter().map(|p| p.to_string_lossy().to_string()).collect()).unwrap_or_default()
            }
        };
        if picked.is_empty() {
            return serde_json::json!({ "ok": false, "state": "cancelled" });
        }
        phone::send_files(picked)
    })
    .await
    .unwrap_or(serde_json::json!({ "ok": false, "state": "failed" }))
}
#[tauri::command]
fn phone_del(id: String) -> bool {
    phone::del(&id)
}
#[tauri::command]
fn phone_clear() -> bool {
    phone::clear()
}
#[tauri::command]
fn phone_open_dir() -> bool {
    phone::open_dir()
}
#[tauri::command]
fn phone_retry(id: String) -> bool {
    phone::retry(&id)
}
#[tauri::command]
fn bt_connect(addr: String) -> Value {
    serde_json::json!({ "state": bt::connect(&addr) })
}
#[tauri::command]
fn bt_unpair(id: String) -> Value {
    serde_json::json!({ "state": bt::unpair(&id) })
}
// the file dialog lives here (rfd blocks until the user picks) and the send follows it
#[tauri::command]
fn bt_send(id: String, addr: String, path: Option<String>) -> Value {
    let picked = match path {
        Some(p) => Some(p),
        None => rfd::FileDialog::new().add_filter("Any file", &["*"]).set_title("Send with Bluetooth").pick_file().map(|p| p.to_string_lossy().to_string()),
    };
    match picked {
        Some(p) => match bt::send(&id, &addr, &p) {
            Ok(text) => serde_json::json!({ "ok": true, "text": text }),
            Err(e) => serde_json::json!({ "ok": false, "why": e }),
        },
        None => serde_json::json!({ "ok": false, "why": "cancelled" }),
    }
}
#[tauri::command]
fn action(name: String) {
    match name.as_str() {
        "screenshot" => sys::shell_open("ms-screenclip:", None),
        "dnd" => sys::shell_open("ms-settings:notifications", None),
        "ocr" => ocr::start(),
        _ => {}
    }
}

/// Opens a copied link in the default browser. Web addresses only: nothing else is ever handed to the shell.
#[tauri::command]
fn open_url(url: String) {
    let u = url.trim();
    let web = u.starts_with("https://") || u.starts_with("http://");
    if web && u.len() < 2000 && !u.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"') {
        sys::shell_open(u, None)
    }
}

#[tauri::command(async)]
fn update_check() -> String {
    update::check()
}
#[tauri::command]
fn update_install() -> bool {
    update::install()
}
#[tauri::command(async)]
fn update_downgrade() -> String {
    update::downgrade()
}
#[tauri::command(async)]
fn speedo_cmd(cmd: String, id: Option<String>, on: Option<bool>) -> Value {
    speedo::command(&cmd, id, on)
}
#[tauri::command]
fn ocr_done(text: String, conf: f64) {
    ocr::page_answer(text, conf as i32)
}

// ---------------------------------------------------------------- commands: system guards (admin helpers)
// Windows Update switch and the per-app firewall both run elevated; status reads need no admin.
#[tauri::command]
fn wupdate_status() -> Value {
    wupdate::status()
}
#[tauri::command(async)]
fn wupdate_set(on: bool) -> Value {
    wupdate::set(on);
    Value::Bool(true)
}
#[tauri::command(async)]
fn netlock_list() -> Value {
    netlock::list()
}
#[tauri::command(async)]
fn netlock_set(path: String, on: bool) -> Value {
    netlock::set(&path, on)
}

// ---------------------------------------------------------------- commands: notes and vault
#[tauri::command]
fn notes_get() -> Value {
    store::notes()
}
#[tauri::command]
fn note_save(id: Option<u64>, text: String, remind: Option<f64>) -> Value {
    store::note_save(id, &text, remind.unwrap_or(0.0).max(0.0) as u64)
}
#[tauri::command]
fn note_pin(id: u64) -> Value {
    store::note_pin(id)
}
#[tauri::command]
fn note_fired(id: u64) -> Value {
    store::note_fired(id)
}
#[tauri::command]
fn note_remove(id: u64) -> Value {
    store::note_remove(id)
}
#[tauri::command]
fn vault_list() -> Value {
    store::vault_list()
}
#[tauri::command]
fn vault_generate(len: usize, symbols: bool) -> String {
    store::generate(len, symbols)
}
#[tauri::command]
/// Returns the new entry's id (0 = it could not be written).
fn vault_save(site: String, user: String, pass: String) -> u64 {
    let id = store::vault_save(&site, &user, &pass);
    if id != 0 {
        remember_user(&user);
    }
    id
}
#[tauri::command]
fn vault_edit(id: u64, site: String, user: String) -> bool {
    let ok = store::vault_edit(id, &site, &user);
    if ok {
        remember_user(&user);
    }
    ok
}
fn remember_user(user: &str) {
    if !user.trim().is_empty() {
        settings::put("lastUser", user.trim().into());
        settings::broadcast();
    }
}
#[tauri::command]
fn fg_context() -> Value {
    hit::fg_context()
}
#[tauri::command]
fn vault_copy(id: u64, what: String) -> bool {
    store::vault_copy(id, &what)
}
#[tauri::command]
fn copy_secret(text: String) -> bool {
    store::copy_secret(&text)
}
#[tauri::command]
fn vault_reveal(id: u64) -> Option<String> {
    store::vault_reveal(id)
}
#[tauri::command]
fn vault_remove(id: u64) -> bool {
    store::vault_remove(id)
}

#[tauri::command]
fn debug_out(text: String) {
    if let Some(d) = sys::debug_dir() {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(d.join("out.log")) {
            let _ = writeln!(f, "{text}");
        }
    }
}

// ---------------------------------------------------------------- tray
fn tray_rgba() -> Vec<u8> {
    // the squircle logo itself, baked into the binary from icons/tray.png (64×64 RGBA) — the hand-drawn
    // pill with two dots for eyes never looked like the brand, and now it doesn't have to
    image::load_from_memory(include_bytes!("../icons/tray.png"))
        .expect("tray.png is baked in")
        .to_rgba8()
        .into_raw()
}
fn create_tray(app: &tauri::App) -> tauri::Result<()> {
    let title = MenuItemBuilder::with_id("title", format!("{} {}", sys::APP_NAME, env!("CARGO_PKG_VERSION"))).enabled(false).build(app)?;
    let auto = CheckMenuItemBuilder::with_id("autostart", "Start with Windows").checked(settings::autostart_on()).build(app)?;
    let menu = MenuBuilder::new(app).item(&title).separator().text("settings", "Settings…").item(&auto).text("restart", "Restart").separator().text("quit", "Quit").build()?;
    TrayIconBuilder::with_id("main")
        .icon(tauri::image::Image::new_owned(tray_rgba(), 64, 64))
        .tooltip(sys::APP_NAME)
        .menu(&menu)
        .show_menu_on_left_click(true)
        .on_menu_event(move |app, ev| match ev.id().as_ref() {
            "settings" => sys::emit("open", "settings"),
            "autostart" => {
                let on = auto.is_checked().unwrap_or(false);
                settings::put("autoStart", on.into());
                settings::set_autostart(on);
                settings::broadcast();
            }
            "restart" => app.restart(),
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;
    Ok(())
}

/// Developer aid: ISLAND_DEBUG=<dir> runs <dir>\eval.js inside the page and appends the result to <dir>\out.log.
fn start_debug(win: tauri::WebviewWindow, dir: PathBuf) {
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(400));
        let f = dir.join("eval.js");
        if let Ok(code) = std::fs::read_to_string(&f) {
            let _ = std::fs::remove_file(&f);
            let code = code.trim().trim_end_matches(';');
            let js = format!("(async()=>{{let r;try{{r=await ({code});}}catch(e){{r='ERR '+(e&&e.stack||e);}}let t;try{{t=JSON.stringify(r);}}catch(e){{t=String(r);}}window.__TAURI__.core.invoke('debug_out',{{text:'[eval] '+t}});}})()");
            let _ = win.eval(&js);
        }
    });
}

// ---------------------------------------------------------------- the pill window (rebuilt when killed)
fn spawn_pill(app: &tauri::AppHandle, debug: &Option<PathBuf>) -> tauri::Result<tauri::WebviewWindow> {
    let mut wb = tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("index.html".into()))
        .title(sys::APP_NAME)
        .inner_size(hit::WIN_W, hit::WIN_H)
        .position(0.0, 0.0)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(false)
        .visible(false)
        .disable_drag_drop_handler()
        // the pill animates and keeps time even when Windows thinks nobody is looking at it
        .additional_browser_args("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion --disable-backgrounding-occluded-windows --disable-renderer-backgrounding --autoplay-policy=no-user-gesture-required");
    if let Some(d) = debug {
        wb = wb.data_directory(d.join("webview"));
    }
    let win = wb.build()?;
    sys::set_hwnd(HWND(win.hwnd()?.0));
    hit::set_interactive(false);
    unsafe {
        let _ = ShowWindow(sys::hwnd(), SW_SHOWNOACTIVATE);
    }
    shelf::hook_webview(&win);
    Ok(win)
}

fn main() {
    // a crash must leave a note: with panic = abort the panic hook and the hard-crash filter are the
    // only witnesses, and both run before the process dies
    std::panic::set_hook(Box::new(|info| {
        let loc = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "panic".to_string()
        };
        sys::log(&format!("PANIC: {msg} ({loc})"));
    }));
    sys::arm_crash_logger();
    // a heartbeat for the first minute: if the log stops while nothing above fired, something outside
    // the app (antivirus) ended it
    std::thread::spawn(|| {
        for i in 1..=12 {
            std::thread::sleep(std::time::Duration::from_secs(5));
            sys::log(&format!("alive: {}s", i * 5));
        }
    });
    match std::env::current_exe() {
        Ok(exe) => {
            let size = std::fs::metadata(&exe).map(|m| m.len()).unwrap_or(0);
            sys::log(&format!("starting Wink v{} ({}, {size} bytes)", env!("CARGO_PKG_VERSION"), exe.display()));
        }
        Err(_) => sys::log(&format!("starting Wink v{}", env!("CARGO_PKG_VERSION"))),
    }
    let debug = std::env::var_os("ISLAND_DEBUG").map(PathBuf::from);
    let _ = sys::DEBUG_DIR.set(debug.clone());
    if let Some(y) = std::env::var("ISLAND_Y").ok().and_then(|v| v.parse::<isize>().ok()) {
        hit::OFFSET_Y.store(y, SeqCst);
    }
    settings::load();
    hit::HOTKEY_WANTED.store(settings::flag("noteHotkey") && debug.is_none(), SeqCst);

    let mut builder = tauri::Builder::default();
    let run_dbg = debug.clone(); // the setup closure takes `debug`; the run event handler wants its own
    if debug.is_none() {
        // launching the app again opens its settings
        builder = builder.plugin(tauri_plugin_single_instance::init(|_app, _args, _cwd| sys::emit("open", "settings")));
    }
    let app = builder
        .invoke_handler(tauri::generate_handler![
            set_interactive, set_typing, lost_click, media, seek, set_volume, toggle_mute, set_viz, notif_act, notif_dismiss, notif_clear,
            clips_get, clip_copy, clip_pin, clip_remove, clips_clear, copy_text,
            shelf_get, shelf_add, shelf_add_data, shelf_add_url, shelf_remove, shelf_clear, shelf_reveal, shelf_drag, open_download,
            settings_get, settings_set, action, open_url, ocr_done, speedo_cmd, update_check, update_install, update_downgrade,
            notes_get, note_save, note_pin, note_fired, note_remove,
            vault_list, vault_generate, vault_save, vault_edit, fg_context, vault_copy, copy_secret, vault_reveal, vault_remove, debug_out,
            wupdate_status, wupdate_set, netlock_list, netlock_set,
            bt_list, bt_diag, bt_connect, bt_unpair, bt_send,
            relay_status, relay_list, relay_set, relay_paste, relay_send_text, relay_send_file, relay_del, relay_reveal, relay_open_dir, relay_read_file, relay_open_file,
            phone_status, phone_list, phone_qr, phone_app_qr, phone_unpair, phone_send_text, phone_send_files, phone_del, phone_clear, phone_open_dir, phone_retry
        ])
        .setup(move |app| {
            let _ = sys::APP.set(app.handle().clone());
            let win = spawn_pill(app.handle(), &debug)?;
            sys::log("window up");
            hit::start();
            create_tray(app)?;
            sys::log("tray ready");
            settings::ensure_autostart();
            std::thread::spawn(|| {
                for s in [5, 55] {
                    std::thread::sleep(std::time::Duration::from_secs(s));
                    settings::ensure_autostart();
                }
            });
            let _ = std::fs::remove_dir_all(sys::temp_dir()); // leftovers of the last run
            clip::load();
            poll::start();
            audio::start_viz();
            shelf::start_downloads();
            notif::scan_shortcuts();
            hit::start_hotkey();
            update::start();
            relay::start();
            phone::start();
            // speedo::start();   // parked: Speedo has no control pipe yet, so there is nothing to talk to
            if let Some(d) = debug.clone() {
                start_debug(win, d);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building the island");
    // every exit and every window death gets logged: a silent exit with no HARD CRASH / PANIC line
    // above it means something outside the app ended it
    app.run(move |app, event| match event {
        tauri::RunEvent::ExitRequested { code, api, .. } => {
            sys::log(&format!("exit requested (code {code:?})"));
            if code.is_none() {
                api.prevent_exit(); // a dying pill window must not take the whole island down
            }
        }
        tauri::RunEvent::Exit => sys::log("exit"),
        tauri::RunEvent::WindowEvent { label, event, .. } => {
            if label == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
                sys::log("pill window destroyed — rebuilding");
                match spawn_pill(app, &run_dbg) {
                    Ok(_) => sys::log("pill window rebuilt"),
                    Err(e) => sys::log(&format!("pill window rebuild failed: {e}")),
                }
            }
        }
        _ => {}
    });
}
