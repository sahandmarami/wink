// ---------------------------------------------------------------- Bluetooth: list, connect, forget, send a file (OBEX OPP over RFCOMM)
// The paired-device list drives the panel; connecting nudges the OS to open the link (the classic
// devices wake when the app asks for their RFCOMM services); sending rides the plain OBEX push
// protocol on the phone-standard OPP channel. Everything is blocking with the media::wait helper —
// the commands run on tauri's worker threads, the UI only sees a spinner.
use crate::media::wait;

// StreamSocket::ConnectAsync returns an IAsyncAction — the operation-free cousin of media::wait
fn wait_action(op: windows::core::Result<windows_future::IAsyncAction>, ms: u64) -> Option<()> {
    let op = op.ok()?;
    let t = std::time::Instant::now();
    loop {
        match op.Status().ok()? {
            windows_future::AsyncStatus::Completed => return Some(()),
            windows_future::AsyncStatus::Started => {}
            _ => return None,
        }
        if t.elapsed() > std::time::Duration::from_millis(ms) {
            let _ = op.Cancel();
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
}
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice};
use windows::Devices::Bluetooth::Rfcomm::{RfcommDeviceService, RfcommServiceId};
use windows::Devices::Enumeration::DeviceInformation;
use windows::Networking::Sockets::StreamSocket;
use windows::Storage::Streams::{ByteOrder, DataReader, DataWriter};

const OPP_GUID: &str = "00001105-0000-1000-8000-00805f9b34fb";

pub fn addr_of(raw: &str) -> Option<u64> {
    let s = raw.trim().trim_start_matches("0x").replace(':', "");
    u64::from_str_radix(&s, 10).or_else(|_| u64::from_str_radix(&s, 16)).ok()
}

// the paired devices Windows keeps in its pairing store — the AEP selector sees every paired
// classic/dual-mode phone even while the radio is off (Windows Settings shows the same store),
// where the classic device-interface selector only answers once the radio is up. Both paths run
// and merge, deduped by address.
const AEP_SELECTOR: &str = r#"(System.Devices.Aep.ProtocolId:"{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}" AND System.Devices.Aep.IsPaired:=System.StructuredQueryType.Boolean#True)"#;

// the store's friendly name, else the device's own, else an address label — a paired device never
// disappears from the panel for lacking a name
fn label(raw: &str, dev_name: &str, addr: u64) -> String {
    let mut name = raw.trim().to_string();
    if name.is_empty() { name = dev_name.trim().to_string(); }
    if name.is_empty() {
        name = format!("Bluetooth {:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
            (addr >> 40) as u8, (addr >> 32) as u8, (addr >> 24) as u8, (addr >> 16) as u8, (addr >> 8) as u8, addr as u8);
    }
    name.chars().take(80).collect()
}

pub fn list() -> Vec<serde_json::Value> {
    let mut out: Vec<serde_json::Value> = Vec::new();
    let mut seen: std::collections::HashSet<u64> = std::collections::HashSet::new();
    // 1) the pairing store: authoritative and radio-independent
    if let Some(list) = wait(DeviceInformation::FindAllAsyncAqsFilter(&windows::core::HSTRING::from(AEP_SELECTOR)), 8000) {
        for i in 0..list.Size().unwrap_or(0) {
            {
                let Ok(info) = list.GetAt(i) else { continue };
                let Ok(id) = info.Id() else { continue };
                if id.is_empty() { continue; }
                let raw = info.Name().map(|n| n.to_string()).unwrap_or_default();
                match wait(BluetoothDevice::FromIdAsync(&id), 2500) {
                    Some(d) => {
                        let Ok(addr) = d.BluetoothAddress() else { continue };
                        if addr == 0 || !seen.insert(addr) { continue; }
                        let on = matches!(d.ConnectionStatus(), Ok(BluetoothConnectionStatus::Connected));
                        let dev_name = d.Name().map(|n| n.to_string()).unwrap_or_default();
                        // the underlying DeviceInformation's id is the canonical one for RFCOMM dialing
                        let dev_id = d.DeviceInformation().and_then(|di| di.Id()).map(|s| s.to_string()).unwrap_or_else(|_| id.to_string());
                        out.push(serde_json::json!({ "id": dev_id, "addr": addr.to_string(), "name": label(&raw, &dev_name, addr), "on": on }));
                    }
                    None => {
                        // radio asleep or driver not up yet: the row still renders from the store
                        let name = if raw.trim().is_empty() { "Bluetooth device".to_string() } else { raw.trim().chars().take(80).collect() };
                        out.push(serde_json::json!({ "id": id.to_string(), "addr": "0", "name": name, "on": false }));
                    }
                }
            }
        }
    }
    // 2) the classic selector: covers radios where the store is late; deduped by address
    if let Ok(selector) = BluetoothDevice::GetDeviceSelector() {
        if let Some(list) = wait(DeviceInformation::FindAllAsyncAqsFilter(&selector), 8000) {
            for i in 0..list.Size().unwrap_or(0) {
                {
                    let Ok(info) = list.GetAt(i) else { continue };
                    let Ok(id) = info.Id() else { continue };
                    if id.is_empty() { continue; }
                    let Ok(pairing) = info.Pairing() else { continue };
                    match pairing.IsPaired() { Ok(true) => {}, _ => continue }   // unpaired neighbours out, cheap and dial-free
                    let (addr, on, dev_name) = match wait(BluetoothDevice::FromIdAsync(&id), 2500) {
                        Some(d) => match (d.BluetoothAddress(), d.ConnectionStatus(), d.Name()) {
                            (Ok(a), Ok(st), Ok(n)) => (a, st == BluetoothConnectionStatus::Connected, n.to_string()),
                            _ => continue,
                        },
                        None => continue, // classic-only interface refused it: a pure LE gadget we cannot push to anyway
                    };
                    if addr == 0 || !seen.insert(addr) { continue; }
                    let raw = info.Name().map(|n| n.to_string()).unwrap_or_default();
                    out.push(serde_json::json!({ "id": id.to_string(), "addr": addr.to_string(), "name": label(&raw, &dev_name, addr), "on": on }));
                }
            }
        }
    }
    out.sort_by(|a, b| b["on"].as_bool().unwrap_or(false).cmp(&a["on"].as_bool().unwrap_or(false)).then_with(|| a["name"].as_str().cmp(&b["name"].as_str())));
    out
}

// why the panel is empty: the radio state is the one thing Settings shows that the selectors hide
pub fn diag() -> String {
    use windows::Devices::Radios::{Radio, RadioKind, RadioState};
    let Some(list) = wait(Radio::GetRadiosAsync(), 4000) else { return "ok".into() };
    for i in 0..list.Size().unwrap_or(0) {
        if let Ok(r) = list.GetAt(i) {
            if matches!(r.Kind(), Ok(RadioKind::Bluetooth)) {
                return match r.State() {
                    Ok(RadioState::Off) => "radio-off".into(),
                    Ok(RadioState::Disabled) => "radio-disabled".into(),
                    _ => "ok".into(),
                };
            }
        }
    }
    "no-radio".into()
}

// nudge the OS to open the link: asking for the (uncached) RFCOMM services makes Windows dial the device
pub fn connect(raw: &str) -> String {
    let Some(addr) = addr_of(raw) else { return "bad-address".into() };
    // a dial against a dead radio burns 17 seconds before saying "refused" — say the truth instead
    let radio = diag();
    if radio == "radio-off" || radio == "radio-disabled" { return radio; }
    let Some(dev) = wait(BluetoothDevice::FromBluetoothAddressAsync(addr), 5000) else { return "not-found".into() };
    if matches!(dev.ConnectionStatus(), Ok(BluetoothConnectionStatus::Connected)) { return "connected".into(); }
    let _ = wait(dev.GetRfcommServicesAsync(), 12000);
    // the dial takes a beat; give the link a moment to come up before answering
    let mut ms = 0u64;
    while ms < 4000 {
        std::thread::sleep(std::time::Duration::from_millis(400));
        ms += 400;
        if matches!(dev.ConnectionStatus(), Ok(BluetoothConnectionStatus::Connected)) { return "connected".into(); }
    }
    if matches!(dev.ConnectionStatus(), Ok(BluetoothConnectionStatus::Connected)) { "connected".into() } else { "refused".into() }
}

pub fn unpair(id: &str) -> String {
    let Some(info) = wait(DeviceInformation::CreateFromIdAsync(&windows::core::HSTRING::from(id)), 4000) else { return "not-found".into() };
    let Ok(pairing) = info.Pairing() else { return "no-pairing".into() };
    if matches!(pairing.IsPaired(), Ok(false)) { return "gone".into(); }
    match wait(pairing.UnpairAsync(), 8000) { Some(_) => "gone".into(), None => "failed".into() }
}

// one OBEX packet read: opcode byte + 2-byte big-endian length, then the body is skipped
fn resp(reader: &DataReader) -> Option<u8> {
    reader.SetByteOrder(ByteOrder::BigEndian).ok()?;
    let n = wait(reader.LoadAsync(3), 15000)?;
    if n < 3 { return None; }
    let mut head = [0u8; 3];
    reader.ReadBytes(&mut head).ok()?;
    let len = ((head[1] as u32) << 8) | head[2] as u32;
    if len > 3 {
        let rest = wait(reader.LoadAsync(len - 3), 15000)?;
        let mut skip = vec![0u8; rest as usize];
        reader.ReadBytes(&mut skip).ok()?;
    }
    Some(head[0])
}

fn packet(writer: &DataWriter, bytes: &[u8]) -> bool {
    writer.WriteBytes(bytes);
    match wait(writer.StoreAsync(), 20000) { Some(n) => n > 0, None => false }
}

// send one file through the phone-standard Object Push channel; progress ticks through the helper events
pub fn send(dev_id_str: &str, raw: &str, path: &str) -> Result<String, String> {
    use std::path::Path;
    let Some(addr) = addr_of(raw) else { return Err("bad-address".into()) };
    let bytes = std::fs::read(path).map_err(|e| format!("read:{}", e.kind().to_string().to_lowercase()))?;
    let total = bytes.len();
    if total == 0 { return Err("empty".into()); }
    if total > 900_000_000 { return Err("too-big".into()); }
    let name = Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or("file").chars().take(200).collect::<String>();

    let Some(dev) = wait(BluetoothDevice::FromBluetoothAddressAsync(addr), 5000) else { return Err("not-found".into()) };
    if !matches!(dev.ConnectionStatus(), Ok(BluetoothConnectionStatus::Connected)) {
        let _ = wait(dev.GetRfcommServicesAsync(), 12000);
        std::thread::sleep(std::time::Duration::from_millis(600));
    }
    let svc_id = windows::core::HSTRING::from(format!("{}\\RFCOMM\\{}", dev_id_str, OPP_GUID));
    let Some(svc) = wait(RfcommDeviceService::FromIdAsync(&svc_id), 6000) else { return Err("no-opp".into()) };
    let Ok(host) = svc.ConnectionHostName() else { return Err("no-host".into()) };
    let Ok(port) = svc.ConnectionServiceName() else { return Err("no-port".into()) };

    let socket = StreamSocket::new().map_err(|_| "socket")?;
    wait_action(StreamSocket::ConnectAsync(&socket, &host, &port), 20000).ok_or("no-link")?;
    let out = socket.OutputStream().map_err(|_| "no-out")?;
    let inp = socket.InputStream().map_err(|_| "no-in")?;
    let writer = DataWriter::CreateDataWriter(&out).map_err(|_| "writer")?;
    let reader = DataReader::CreateDataReader(&inp).map_err(|_| "reader")?;
    let _ = writer.SetByteOrder(ByteOrder::BigEndian);

    let say = |p: usize| crate::sys::helper(serde_json::json!({ "t": "btsend", "addr": raw, "name": name, "p": p }));

    // connect: opcode 0x10 + target header carrying the OPP uuid
    let uuid: [u8; 16] = [0x00, 0x00, 0x11, 0x05, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0x80, 0x5f, 0x9b, 0x34, 0xfb];
    let mut con: Vec<u8> = vec![0x10, 0x00, 0x00, 0x00, 0x10, 0x00, 0x10, 0x00, 0x01, 0x00, 0x46, 0x11];
    con.extend_from_slice(&uuid);
    let l = con.len() as u16;
    con[2] = (l >> 8) as u8; con[3] = l as u8;
    if !packet(&writer, &con) || resp(&reader) != Some(0xa0) { return Err("obex-connect".into()); }

    // the file name in UTF-16BE, null-terminated, as the OBEX name header
    let mut u16name: Vec<u8> = name.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
    u16name.extend_from_slice(&[0, 0]);

    let chunk = 4000usize; // conservative MTU: phones take 4k happily
    let mut sent = 0usize;
    while sent < total {
        let end = (sent + chunk).min(total);
        let part = &bytes[sent..end];
        let last = end == total;
        // put: 0x82 final / 0x02 continued, name header (first packet only), length header (first packet only), body 0x48 / end-of-body 0x49
        let mut pkt: Vec<u8> = vec![if last { 0x82 } else { 0x02 }, 0x00, 0x00];
        if sent == 0 {
            pkt.push(0x01); pkt.push((u16name.len() as u16 >> 8) as u8); pkt.push(u16name.len() as u8);
            pkt.extend_from_slice(&u16name);
            pkt.push(0xc3); pkt.extend_from_slice(&(total as u32).to_be_bytes());
        }
        pkt.push(if last { 0x49 } else { 0x48 }); pkt.push((part.len() as u16 >> 8) as u8); pkt.push(part.len() as u8);
        pkt.extend_from_slice(part);
        let l = pkt.len() as u16;
        pkt[1] = (l >> 8) as u8; pkt[2] = l as u8;
        if !packet(&writer, &pkt) { return Err("obex-put".into()); }
        if resp(&reader) != Some(0xa0) { return Err("obex-refused".into()); }
        sent = end;
        let p = sent * 100 / total;
        if p % 10 == 0 { say(p); }
    }
    let _ = packet(&writer, &[0x81, 0x00, 0x03]); // disconnect, best effort
    let _ = socket.Close();
    say(100);
    Ok(format!("{} · {}", name, nice_bytes(total)))
}

fn nice_bytes(n: usize) -> String {
    if n >= 1_048_576 { format!("{:.1} MB", n as f64 / 1_048_576.0) } else if n >= 1024 { format!("{:.0} KB", n as f64 / 1024.0) } else { format!("{} B", n) }
}

// ---------------------------------------------------------------- 2.8.0: scan, pair, real connect / disconnect
// Scan: a DeviceWatcher over the association endpoints Windows sees nearby (classic and BLE) that are
// NOT paired yet. Every device found is announced to the page at once ("btscan" events) and the whole
// list comes back when the scan ends (about 12 s). Nameless BLE beacons are skipped: nobody can tell
// what they are, and there are dozens of them in any flat.
const PROTO_CLASSIC: &str = "{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}";
const PROTO_LE: &str = "{bb7bb05e-5972-42b5-94fc-76eaa7084d49}";
static SCANNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn prop_str(map: &windows_collections::IMapView<windows::core::HSTRING, windows::core::IInspectable>, key: &str) -> Option<String> {
    let v = map.Lookup(&windows::core::HSTRING::from(key)).ok()?;
    use windows::core::Interface;
    let pv: windows::Foundation::IPropertyValue = v.cast().ok()?;
    pv.GetString().ok().map(|s| s.to_string())
}
fn prop_bool(map: &windows_collections::IMapView<windows::core::HSTRING, windows::core::IInspectable>, key: &str) -> Option<bool> {
    let v = map.Lookup(&windows::core::HSTRING::from(key)).ok()?;
    use windows::core::Interface;
    let pv: windows::Foundation::IPropertyValue = v.cast().ok()?;
    pv.GetBoolean().ok()
}
fn prop_i32(map: &windows_collections::IMapView<windows::core::HSTRING, windows::core::IInspectable>, key: &str) -> Option<i32> {
    let v = map.Lookup(&windows::core::HSTRING::from(key)).ok()?;
    use windows::core::Interface;
    let pv: windows::Foundation::IPropertyValue = v.cast().ok()?;
    pv.GetInt32().ok()
}

pub fn scan() -> serde_json::Value {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use windows::Devices::Enumeration::{DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher};
    use windows::Foundation::TypedEventHandler;
    if SCANNING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return serde_json::json!({ "ok": false, "state": "busy" });
    }
    let radio = diag();
    if radio != "ok" {
        SCANNING.store(false, std::sync::atomic::Ordering::SeqCst);
        return serde_json::json!({ "ok": false, "state": radio });
    }
    let aqs = format!(
        r#"(System.Devices.Aep.ProtocolId:="{PROTO_CLASSIC}" OR System.Devices.Aep.ProtocolId:="{PROTO_LE}") AND System.Devices.Aep.IsPaired:=System.StructuredQueryType.Boolean#False"#
    );
    let props: Vec<windows::core::HSTRING> = ["System.Devices.Aep.DeviceAddress", "System.Devices.Aep.IsConnected", "System.Devices.Aep.SignalStrength", "System.Devices.Aep.IsPresent", "System.Devices.Aep.ProtocolId"]
        .iter().map(|s| windows::core::HSTRING::from(*s)).collect();
    let props = windows_collections::IIterable::<windows::core::HSTRING>::from(props);
    let found: Arc<Mutex<HashMap<String, serde_json::Value>>> = Arc::new(Mutex::new(HashMap::new()));
    let r = (|| -> windows::core::Result<DeviceWatcher> {
        let w = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(&windows::core::HSTRING::from(aqs), &props, DeviceInformationKind::AssociationEndpoint)?;
        let f1 = found.clone();
        w.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(move |_, info| {
            if let Some(info) = info.as_ref() {
                let id = info.Id().map(|s| s.to_string()).unwrap_or_default();
                let name = info.Name().map(|s| s.to_string()).unwrap_or_default().trim().to_string();
                let p = info.Properties()?;
                let addr = prop_str(&p, "System.Devices.Aep.DeviceAddress").unwrap_or_default();
                let le = prop_str(&p, "System.Devices.Aep.ProtocolId").map(|s| s.to_lowercase().contains("bb7bb05e")).unwrap_or(false);
                let rssi = prop_i32(&p, "System.Devices.Aep.SignalStrength");
                if id.is_empty() || name.is_empty() || name.starts_with("Bluetooth ") && name.contains(':') {
                    return Ok(()); // nameless beacon
                }
                let v = serde_json::json!({ "id": id, "name": name.chars().take(80).collect::<String>(), "addr": addr, "le": le, "rssi": rssi });
                let mut g = f1.lock().unwrap_or_else(|e| e.into_inner());
                // one row per address: BLE and classic sightings of the same phone merge (classic wins)
                let dup = g.iter().find(|(_, x)| !addr.is_empty() && x["addr"].as_str() == Some(addr.as_str())).map(|(k, x)| (k.clone(), x["le"].as_bool().unwrap_or(false)));
                match dup {
                    Some((k, old_le)) => { if old_le && !le { g.remove(&k); g.insert(id.clone(), v.clone()); } }
                    None => { g.insert(id.clone(), v.clone()); }
                }
                drop(g);
                crate::sys::emit("btscan", serde_json::json!({ "t": "found", "dev": v }));
            }
            Ok(())
        }))?;
        let f2 = found.clone();
        w.Updated(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, up| {
            if let Some(up) = up.as_ref() {
                let id = up.Id().map(|s| s.to_string()).unwrap_or_default();
                if let Ok(p) = up.Properties() {
                    let mut g = f2.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(v) = g.get_mut(&id) {
                        if let Some(r) = prop_i32(&p, "System.Devices.Aep.SignalStrength") { v["rssi"] = serde_json::json!(r); }
                        if let Some(false) = prop_bool(&p, "System.Devices.Aep.IsPresent") { v["gone"] = serde_json::json!(true); }
                    }
                }
            }
            Ok(())
        }))?;
        w.Start()?;
        Ok(w)
    })();
    let out = match r {
        Ok(w) => {
            std::thread::sleep(std::time::Duration::from_secs(12));
            let _ = w.Stop();
            let g = found.lock().unwrap_or_else(|e| e.into_inner());
            let mut list: Vec<serde_json::Value> = g.values().filter(|v| v["gone"] != serde_json::json!(true)).cloned().collect();
            list.sort_by(|a, b| b["rssi"].as_i64().unwrap_or(-200).cmp(&a["rssi"].as_i64().unwrap_or(-200)));
            serde_json::json!({ "ok": true, "items": list })
        }
        Err(e) => serde_json::json!({ "ok": false, "state": format!("watcher: {e}") }),
    };
    SCANNING.store(false, std::sync::atomic::Ordering::SeqCst);
    crate::sys::emit("btscan", serde_json::json!({ "t": "done" }));
    out
}

/// Pairs with a device found by scan(). Custom pairing answers whatever the device asks: a plain
/// confirm, a PIN to show (the HUD shows it, and it is accepted — the user compares it on the other
/// screen), a PIN match, or a PIN to type (legacy headsets: "0000").
pub fn pair(id: &str) -> serde_json::Value {
    use windows::Devices::Enumeration::{DeviceInformationCustomPairing, DevicePairingKinds, DevicePairingProtectionLevel, DevicePairingRequestedEventArgs, DevicePairingResultStatus};
    use windows::Foundation::TypedEventHandler;
    let Some(info) = wait(DeviceInformation::CreateFromIdAsync(&windows::core::HSTRING::from(id)), 6000) else { return serde_json::json!({ "ok": false, "state": "not-found" }) };
    let Ok(pairing) = info.Pairing() else { return serde_json::json!({ "ok": false, "state": "no-pairing" }) };
    if matches!(pairing.IsPaired(), Ok(true)) {
        return serde_json::json!({ "ok": true, "state": "paired" });
    }
    if !matches!(pairing.CanPair(), Ok(true)) {
        return serde_json::json!({ "ok": false, "state": "cannot-pair" });
    }
    let Ok(custom) = pairing.Custom() else { return serde_json::json!({ "ok": false, "state": "no-custom" }) };
    let token = custom.PairingRequested(&TypedEventHandler::<DeviceInformationCustomPairing, DevicePairingRequestedEventArgs>::new(|_, args| {
        if let Some(a) = args.as_ref() {
            let kind = a.PairingKind()?;
            if kind == DevicePairingKinds::ProvidePin {
                a.AcceptWithPin(&windows::core::HSTRING::from("0000"))?;
            } else {
                if kind == DevicePairingKinds::DisplayPin || kind == DevicePairingKinds::ConfirmPinMatch {
                    let pin = a.Pin().map(|s| s.to_string()).unwrap_or_default();
                    crate::sys::helper(serde_json::json!({ "t": "btpin", "pin": pin }));
                }
                a.Accept()?;
            }
        }
        Ok(())
    }));
    let kinds = DevicePairingKinds(DevicePairingKinds::ConfirmOnly.0 | DevicePairingKinds::DisplayPin.0 | DevicePairingKinds::ProvidePin.0 | DevicePairingKinds::ConfirmPinMatch.0);
    let res = wait(custom.PairWithProtectionLevelAsync(kinds, DevicePairingProtectionLevel::Default), 60000);
    if let Ok(t) = token {
        let _ = custom.RemovePairingRequested(t);
    }
    match res.and_then(|r| r.Status().ok()) {
        Some(DevicePairingResultStatus::Paired) | Some(DevicePairingResultStatus::AlreadyPaired) => serde_json::json!({ "ok": true, "state": "paired" }),
        Some(s) => serde_json::json!({ "ok": false, "state": format!("status-{}", s.0) }),
        None => serde_json::json!({ "ok": false, "state": "timeout" }),
    }
}

// audio devices (headphones, speakers, car kits) connect and disconnect through their profiles:
// switching A2DP sink / Handsfree / Headset off and on again is what Windows' own "Connect" does
const SVC_A2DP: windows::core::GUID = windows::core::GUID::from_u128(0x0000110b_0000_1000_8000_00805f9b34fb);
const SVC_HFP: windows::core::GUID = windows::core::GUID::from_u128(0x0000111e_0000_1000_8000_00805f9b34fb);
const SVC_HSP: windows::core::GUID = windows::core::GUID::from_u128(0x00001108_0000_1000_8000_00805f9b34fb);
const SVC_AVRCP: windows::core::GUID = windows::core::GUID::from_u128(0x0000110e_0000_1000_8000_00805f9b34fb);

fn is_audio(addr: u64) -> bool {
    // Class of Device: major class 0x04 = Audio/Video
    let info = device_info(addr);
    info.map(|i| ((i.ulClassofDevice >> 8) & 0x1f) == 0x04).unwrap_or(false)
}
fn device_info(addr: u64) -> Option<windows::Win32::Devices::Bluetooth::BLUETOOTH_DEVICE_INFO> {
    use windows::Win32::Devices::Bluetooth::*;
    let mut di = BLUETOOTH_DEVICE_INFO { dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32, ..Default::default() };
    di.Address.Anonymous.ullLong = addr;
    let r = unsafe { BluetoothGetDeviceInfo(None, &mut di) };
    (r == 0).then_some(di)
}
/// Turns a device's audio profiles off (and on again for connect). Returns how many services answered.
fn audio_services(addr: u64, enable: bool) -> usize {
    use windows::Win32::Devices::Bluetooth::*;
    let Some(di) = device_info(addr) else { return 0 };
    let mut ok = 0;
    for g in [SVC_A2DP, SVC_HFP, SVC_HSP, SVC_AVRCP] {
        let r = unsafe { BluetoothSetServiceState(None, &di, &g, if enable { BLUETOOTH_SERVICE_ENABLE } else { BLUETOOTH_SERVICE_DISABLE }) };
        if r == 0 {
            ok += 1;
        }
    }
    ok
}
fn wait_status(dev: &BluetoothDevice, want: bool, ms: u64) -> bool {
    let mut t = 0;
    while t < ms {
        if matches!(dev.ConnectionStatus(), Ok(BluetoothConnectionStatus::Connected)) == want {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(400));
        t += 400;
    }
    false
}
/// Connect: audio devices get their profiles cycled (the real connect); others get the RFCOMM nudge.
pub fn connect2(raw: &str) -> String {
    let Some(addr) = addr_of(raw) else { return "bad-address".into() };
    let radio = diag();
    if radio == "radio-off" || radio == "radio-disabled" { return radio; }
    if is_audio(addr) {
        audio_services(addr, false);
        std::thread::sleep(std::time::Duration::from_millis(700));
        if audio_services(addr, true) > 0 {
            if let Some(dev) = wait(BluetoothDevice::FromBluetoothAddressAsync(addr), 5000) {
                if wait_status(&dev, true, 9000) { return "connected".into(); }
            }
        }
    }
    connect(raw)
}
/// Disconnect: audio profiles off (Windows drops the link); the services come back on at the next
/// connect. Non-audio links close by themselves once nothing uses them, so they are only reported.
pub fn disconnect(raw: &str) -> String {
    let Some(addr) = addr_of(raw) else { return "bad-address".into() };
    let Some(dev) = wait(BluetoothDevice::FromBluetoothAddressAsync(addr), 5000) else { return "not-found".into() };
    if !matches!(dev.ConnectionStatus(), Ok(BluetoothConnectionStatus::Connected)) { return "disconnected".into(); }
    if audio_services(addr, false) > 0 {
        let ok = wait_status(&dev, false, 8000);
        // the profiles stay off until the next "connect" here switches them on again (switching
        // them on is itself a connect, so doing it now would undo the disconnect)
        if ok { return "disconnected".into(); }
    }
    drop(dev);
    "not-audio".into()
}
