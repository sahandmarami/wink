// Windows toast notifications from Wink itself (a message from Wink Phone). An unpackaged desktop app
// may show toasts under an AppUserModelID registered in HKCU\Software\Classes\AppUserModelId, which
// gives the toast its name and icon. Wink's own notification reader skips this id, so the pill does
// not announce the same message twice (it shows its own HUD for phone messages).
use std::sync::Once;

use windows::core::HSTRING;
use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};

use crate::sys;

pub const AUMID: &str = "SahandMarami.Wink.Desktop";
static REGISTER: Once = Once::new();

fn reg_sz(name: &str, value: &str) {
    let w: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(format!("Software\\Classes\\AppUserModelId\\{AUMID}")),
            &HSTRING::from(name),
            REG_SZ.0,
            Some(w.as_ptr() as *const _),
            (w.len() * 2) as u32,
        );
    }
}
fn register() {
    REGISTER.call_once(|| {
        let icon = sys::data_dir().join("wink-toast.png");
        if !icon.exists() {
            let _ = std::fs::write(&icon, include_bytes!("../icons/tray.png"));
        }
        reg_sz("DisplayName", "Wink");
        reg_sz("IconUri", &icon.to_string_lossy());
        reg_sz("IconBackgroundColor", "FF4C2CBF");
    });
}
fn esc(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() || *c == '\n').collect::<String>()
        .replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Shows one toast. Runs on its own thread: WinRT wants an initialised apartment and the caller may be
/// on a network thread.
pub fn show(title: &str, body: &str) {
    let (title, body) = (esc(title), esc(body));
    std::thread::spawn(move || {
        sys::com_init();
        register();
        let xml = format!(
            "<toast><visual><binding template=\"ToastGeneric\"><text hint-maxLines=\"1\">{title}</text><text>{body}</text></binding></visual><audio src=\"ms-winsoundevent:Notification.IM\"/></toast>"
        );
        let r = (|| -> windows::core::Result<()> {
            let doc = XmlDocument::new()?;
            doc.LoadXml(&HSTRING::from(xml))?;
            let t = ToastNotification::CreateToastNotification(&doc)?;
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?.Show(&t)
        })();
        if let Err(e) = r {
            sys::log(&format!("toast failed: {e}"));
        }
    });
}
