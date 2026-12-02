mod core;
mod engine;
mod server;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder};
use tokio::sync::broadcast;

use crate::core::{Cmd, Core, Shared, SongPub};
use crate::engine::ffi::DeviceInfo;
use crate::server::PhoneInfo;

struct AppState {
    core: Shared,
    phone: Mutex<PhoneInfo>,
    tv_preview: AtomicBool,
    tv_status: Mutex<Value>,
    // Monitor position the TV window was last put on, so we only move it when that changes.
    tv_placed: Mutex<Option<(i32, i32)>>,
}

// ---------- commands (console only) ----------

#[tauri::command]
fn list_devices(st: tauri::State<AppState>) -> Vec<DeviceInfo> {
    st.core.lock().unwrap().engine.pin_mut().list_devices()
}

#[tauri::command]
fn open_device(st: tauri::State<AppState>, device_id: u32, buffer_frames: u32) -> Result<(), String> {
    let mut c = st.core.lock().unwrap();
    c.carry_clock();
    let err = c.engine.pin_mut().open(device_id, 48000, buffer_frames);
    c.resync_engine();
    c.touch();
    if err.is_empty() { Ok(()) } else { Err(err) }
}

#[tauri::command]
fn close_device(st: tauri::State<AppState>) {
    let mut c = st.core.lock().unwrap();
    c.carry_clock();
    c.engine.pin_mut().close();
    c.touch();
}

#[tauri::command]
fn command(st: tauri::State<AppState>, cmd: Cmd) -> Result<(), String> {
    st.core.lock().unwrap().apply(cmd, "console")
}

#[tauri::command]
fn get_state(st: tauri::State<AppState>) -> Value {
    st.core.lock().unwrap().state_json()
}

#[tauri::command]
fn library(st: tauri::State<AppState>, q: String) -> Vec<SongPub> {
    st.core.lock().unwrap().search(&q)
}

#[tauri::command]
fn lyrics(st: tauri::State<AppState>, song_id: String) -> String {
    st.core.lock().unwrap().lyrics(&song_id)
}

#[tauri::command]
fn set_music_dir(st: tauri::State<AppState>, path: String) -> Result<usize, String> {
    let p = path.trim();
    st.core
        .lock()
        .unwrap()
        .set_music_dir(if p.is_empty() { None } else { Some(p.into()) })
}

#[tauri::command]
fn latency_test(st: tauri::State<AppState>) {
    st.core.lock().unwrap().engine.pin_mut().start_latency_test();
}

#[tauri::command]
fn phone_info(st: tauri::State<AppState>) -> PhoneInfo {
    st.phone.lock().unwrap().clone()
}

#[tauri::command]
fn tv_status(st: tauri::State<AppState>) -> Value {
    st.tv_status.lock().unwrap().clone()
}

#[tauri::command]
fn set_tv_preview(app: AppHandle, st: tauri::State<AppState>, on: bool) {
    st.tv_preview.store(on, Ordering::Relaxed);
    place_tv(&app);
}

// ---------- TV window ----------

/// Puts the TV window full screen on the monitor the console is not on.
/// With a single monitor it only opens when the preview switch is on.
fn place_tv(app: &AppHandle) {
    let st = app.state::<AppState>();
    let monitors = app.available_monitors().unwrap_or_default();
    let console_mon = app
        .get_webview_window("console")
        .and_then(|w| w.current_monitor().ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());
    let external = monitors.iter().find(|m| match &console_mon {
        Some(c) => m.position() != c.position() || m.name() != c.name(),
        None => false,
    });
    let preview = st.tv_preview.load(Ordering::Relaxed);
    let existing = app.get_webview_window("tv");

    let mode = if let Some(m) = external {
        let name = m.name().cloned().unwrap_or_else(|| "外接螢幕".into());
        let pos = *m.position();
        let size = *m.size();
        let fresh = existing.is_none();
        let w = match existing {
            Some(w) => w,
            None => match WebviewWindowBuilder::new(app, "tv", WebviewUrl::App("tv.html".into()))
                .title("Kara TV")
                .decorations(false)
                .visible(false)
                .build()
            {
                Ok(w) => w,
                Err(e) => {
                    eprintln!("[kara] tv window: {e}");
                    return;
                }
            },
        };
        let mut placed = st.tv_placed.lock().unwrap();
        if fresh || *placed != Some((pos.x, pos.y)) {
            *placed = Some((pos.x, pos.y));
            let _ = w.set_fullscreen(false);
            let _ = w.set_decorations(false);
            let _ = w.set_position(PhysicalPosition::new(pos.x, pos.y));
            let _ = w.set_size(PhysicalSize::new(size.width, size.height));
            let _ = w.show();
            let _ = w.set_fullscreen(true);
        }
        json!({"mode": "fullscreen", "monitor": name, "width": size.width, "height": size.height})
    } else if preview {
        *st.tv_placed.lock().unwrap() = None;
        if existing.is_none() {
            let _ = WebviewWindowBuilder::new(app, "tv", WebviewUrl::App("tv.html".into()))
                .title("Kara TV 預覽")
                .inner_size(960.0, 540.0)
                .build();
        } else if let Some(w) = existing {
            if w.is_fullscreen().unwrap_or(false) {
                let _ = w.set_fullscreen(false);
                let _ = w.set_decorations(true);
                let _ = w.set_size(tauri::LogicalSize::new(960.0, 540.0));
            }
        }
        json!({"mode": "preview"})
    } else {
        *st.tv_placed.lock().unwrap() = None;
        if let Some(w) = existing {
            let _ = w.close();
        }
        json!({"mode": "none"})
    };
    let mut status = mode;
    status["monitors"] = json!(monitors.len());
    let changed = {
        let mut cur = st.tv_status.lock().unwrap();
        let changed = *cur != status;
        *cur = status.clone();
        changed
    };
    if changed {
        let _ = app.emit("tv-status", status);
    }
}

// ---------- background loops ----------

fn start_ticker(app: AppHandle, core: Shared, tx: broadcast::Sender<Arc<str>>) {
    std::thread::spawn(move || {
        let mut last_version = 0u64;
        let mut n: u64 = 0;
        loop {
            std::thread::sleep(Duration::from_millis(33));
            n += 1;
            let (status, now_qid, state) = {
                let mut c = core.lock().unwrap();
                let s = c.tick();
                let qid = c.now.as_ref().map(|q| q.qid);
                let state = (c.version != last_version).then(|| {
                    last_version = c.version;
                    c.state_json()
                });
                (s, qid, state)
            };
            if let Some(state) = state {
                let _ = app.emit("state", &state);
                let _ = tx.send(state.to_string().into());
            }
            let _ = app.emit("playback", json!({"status": status, "qid": now_qid}));
            // Phones get a lighter 5 Hz clock.
            if n % 6 == 0 {
                let t = json!({"type": "tick", "position": status.position, "duration": status.duration,
                               "playing": status.playing, "qid": now_qid});
                let _ = tx.send(t.to_string().into());
            }
        }
    });
}

fn start_monitor_watch(app: AppHandle) {
    // There is no monitor hot-plug event, so poll every 2 s.
    std::thread::spawn(move || loop {
        let a = app.clone();
        let _ = app.run_on_main_thread(move || place_tv(&a));
        std::thread::sleep(Duration::from_secs(2));
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let core: Shared = Arc::new(Mutex::new(Core::new()));
    let (tx, _) = broadcast::channel::<Arc<str>>(256);

    tauri::Builder::default()
        .manage(AppState {
            core: core.clone(),
            phone: Mutex::new(PhoneInfo::default()),
            tv_preview: AtomicBool::new(std::env::var("KARA_TV_PREVIEW").map(|v| v == "1").unwrap_or(false)),
            tv_status: Mutex::new(json!({"mode": "none", "monitors": 0})),
            tv_placed: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            list_devices,
            open_device,
            close_device,
            command,
            get_state,
            library,
            lyrics,
            set_music_dir,
            latency_test,
            phone_info,
            tv_status,
            set_tv_preview
        ])
        .setup(move |app| {
            let key = std::env::var("KARA_ROOM_KEY").unwrap_or_else(|_| server::random_key());
            let info = tauri::async_runtime::block_on(server::start(core.clone(), tx.clone(), key));
            if info.ok {
                println!("[kara] 手機點歌：{}", info.url);
            } else {
                eprintln!("[kara] {}", info.error);
            }
            *app.state::<AppState>().phone.lock().unwrap() = info;
            start_ticker(app.handle().clone(), core.clone(), tx.clone());
            start_monitor_watch(app.handle().clone());
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Kara");
}
