mod airplay;
mod artwork;
mod bili;
mod bluetooth;
mod core;
mod catalog;
mod engine;
mod library;
mod ktv;
mod media;
mod voice;
mod preload;
mod separate;
mod server;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder};
use tokio::sync::broadcast;

use crate::core::{Browse, Cmd, Core, Shared};
use crate::library::SongPub;
use crate::engine::ffi::DeviceInfo;
use crate::server::PhoneInfo;

struct AppState {
    core: Shared,
    data_dir: Option<std::path::PathBuf>,
    device: Mutex<Value>,
    phone: Mutex<PhoneInfo>,
    tv_preview: AtomicBool,
    tv_status: Mutex<Value>,
    // Monitor position the TV window was last put on, so we only move it when that changes.
    tv_placed: Mutex<Option<(i32, i32)>>,
}

// ---------- commands (console only) ----------

// These commands are synchronous on purpose: Tauri runs them on the main thread, which
// is a COM single-threaded apartment. ASIO drivers are COM objects that must be loaded there.

/// Audio APIs this build can use, best first, and the one for external sources.
#[tauri::command]
fn audio_apis(st: tauri::State<AppState>) -> Value {
    let mut c = st.core.lock().unwrap();
    let apis: Vec<String> = c.engine.pin_mut().apis().into_iter().map(|s| s.to_string()).collect();
    let system = c.engine.pin_mut().system_api().to_string();
    json!({"apis": apis, "system": system})
}

/// Devices of one audio API (`None` = the system API, which external sources use).
#[tauri::command]
fn list_devices(st: tauri::State<AppState>, api: Option<String>) -> Vec<DeviceInfo> {
    let mut c = st.core.lock().unwrap();
    let api = match api {
        Some(a) => a,
        None => c.engine.pin_mut().system_api().to_string(),
    };
    c.engine.pin_mut().list_devices(&api)
}

#[tauri::command]
fn open_device(st: tauri::State<AppState>, api: Option<String>, device_id: u32, buffer_frames: u32, output_only: Option<bool>) -> Result<(), String> {
    let mut c = st.core.lock().unwrap();
    let api = api.unwrap_or_default();
    c.carry_clock();
    let err = c.engine.pin_mut().open(&api, device_id, 48000, buffer_frames, output_only.unwrap_or(false));
    c.resync_engine();
    c.touch();
    *st.device.lock().unwrap() = json!({"api": api, "id": device_id, "buffer": buffer_frames, "output_only": output_only.unwrap_or(false), "error": err.to_string()});
    if err.is_empty() { Ok(()) } else { Err(err) }
}

/// Opens the ASIO driver's own settings window (Yamaha: buffer size).
#[tauri::command]
fn asio_panel(st: tauri::State<AppState>) -> Result<(), String> {
    let err = st.core.lock().unwrap().engine.pin_mut().control_panel().to_string();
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
async fn command(st: tauri::State<'_,AppState>, mut cmd: Cmd) -> Result<(), String> {
    if let Cmd::AddBili{link,..}=&mut cmd{*link=bili::resolve(link.clone()).await?;}
    st.core.lock().unwrap().apply(cmd, "console")
}

#[tauri::command]
fn get_state(st: tauri::State<AppState>) -> Value {
    st.core.lock().unwrap().state_json()
}

#[tauri::command]
fn library(st: tauri::State<AppState>, q: String, view: Option<String>, artist: Option<String>, filters:Option<String>, offset: usize, limit: usize) -> catalog::Page<SongPub> {
    let b = Browse { filters:filters.unwrap_or_default(),q, view: view.unwrap_or_default(), artist: artist.unwrap_or_default() };
    st.core.lock().unwrap().page(&b, offset, limit.min(256))
}

#[tauri::command]
fn artists(st: tauri::State<AppState>, filters:Option<String>,offset: usize, limit: usize) -> catalog::Page<Value> {
    st.core.lock().unwrap().artist_page(filters.as_deref().unwrap_or(""),offset,limit.min(256))
}

#[tauri::command]
fn lyrics(st: tauri::State<AppState>, song_id: String) -> String {
    st.core.lock().unwrap().lyrics(&song_id)
}

#[tauri::command]
async fn set_music_dir(st: tauri::State<'_, AppState>, path: String) -> Result<usize, String> {
    let core = st.core.clone();
    let dir = (!path.trim().is_empty()).then(|| std::path::PathBuf::from(path.trim()));
    let ready = tauri::async_runtime::spawn_blocking(move || Core::prepare_library(dir))
        .await.map_err(|e| e.to_string())?;
    let result = core.lock().unwrap().install_library(ready);
    result
}

#[tauri::command]
fn data_dir(st: tauri::State<AppState>) -> String {
    st.data_dir.as_ref().map(|d| d.display().to_string()).unwrap_or_default()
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
    let preview = st.tv_preview.load(Ordering::Relaxed) || st.core.lock().unwrap().streaming();
    let existing = app.get_webview_window("tv");

    let mode = if let Some(m) = external {
        let name = m.name().cloned().unwrap_or_else(|| "外接螢幕".into());
        let pos = *m.position();
        let size = *m.size();
        let fresh = existing.is_none();
        let w = match existing {
            Some(w) => w,
            None => match WebviewWindowBuilder::new(app, "tv", WebviewUrl::App("tv.html".into()))
                .initialization_script_for_all_frames(include_str!("bili-player.js"))
                .on_new_window(|_,_|tauri::webview::NewWindowResponse::Deny)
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
                .initialization_script_for_all_frames(include_str!("bili-player.js"))
                .on_new_window(|_,_|tauri::webview::NewWindowResponse::Deny)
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
        let mut preload = preload::Preload::default();
        use std::time::{Instant, SystemTime, UNIX_EPOCH};
        let mut next_clock = Instant::now();
        let mut next_phone = next_clock;
        let mut next_snapshot = next_clock;
        let mut sleep_ms = 6;
        loop {
            std::thread::sleep(Duration::from_millis(sleep_ms));
            let (status, now_qid, sampled_at, state) = {
                let mut c = core.lock().unwrap();
                preload.poll(&mut c);
                sleep_ms = if c.now.is_some() { 6 } else { 24 };
                if c.version == last_version && Instant::now() < next_clock { continue; }
                next_clock = Instant::now() + Duration::from_millis(30);
                let mut s = c.tick();
                // An automatic end-of-song advance changes the queue inside tick.
                if c.loading {
                    preload.poll(&mut c);
                    s = c.tick();
                }
                let sampled_at = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
                let qid = c.now.as_ref().map(|q| q.qid);
                let state = (c.version != last_version).then(|| {
                    last_version = c.version;
                    c.state_json()
                });
                (s, qid, sampled_at, state)
            };
            if let Some(state) = state {
                let _ = app.emit("state", &state);
                let _ = tx.send(state.to_string().into());
            }
            let _ = app.emit("playback", json!({"status": status, "qid": now_qid, "sampled_at": sampled_at}));
            if Instant::now() >= next_snapshot {
                next_snapshot = Instant::now() + Duration::from_secs(1);
                write_snapshot(&app, &status);
            }
            // Phones get a lighter 5 Hz clock.
            if Instant::now() >= next_phone {
                next_phone = Instant::now() + Duration::from_millis(200);
                let t = json!({"type": "tick", "position": status.position, "duration": status.duration,
                               "playing": status.playing, "qid": now_qid});
                let _ = tx.send(t.to_string().into());
            }
        }
    });
}

/// Writes session.json once a second so a Mac test run can be debugged from a pasted file.
fn write_snapshot(app: &AppHandle, status: &crate::engine::ffi::EngineStatus) {
    let st = app.state::<AppState>();
    let Some(dir) = &st.data_dir else { return };
    let (state, music_dir) = {
        let c = st.core.lock().unwrap();
        (c.state_json(), c.music_dir.clone())
    };
    let snap = json!({
        "time": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "engine": status,
        "device": *st.device.lock().unwrap(),
        "tv": *st.tv_status.lock().unwrap(),
        "phone_url": st.phone.lock().unwrap().url,
        "music_dir": music_dir,
        "state": state,
    });
    let _ = std::fs::write(dir.join("session.json"), serde_json::to_vec_pretty(&snap).unwrap_or_default());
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
    tauri::Builder::default()
        .invoke_handler(move |invoke| {
            if !matches!(invoke.message.webview().label(),"console"|"tv"){return false}
            let handler:fn(tauri::ipc::Invoke<tauri::Wry>)->bool=tauri::generate_handler![
            bili::bili_search,
            bili::bili_report,
            audio_apis,
            list_devices,
            open_device,
            asio_panel,
            close_device,
            command,
            get_state,
            library,
            artists,
            lyrics,
            set_music_dir,
            latency_test,
            phone_info,
            tv_status,
            set_tv_preview,
            data_dir
            ];
            handler(invoke)
        })
        .setup(move |app| {
            let data_dir = app.path().app_data_dir().ok();
            let core: Shared = Arc::new(Mutex::new(Core::new(data_dir.clone())));
            artwork::watch(&core);
            voice::start(&core, data_dir.as_deref());
            let (tx, _) = broadcast::channel::<Arc<str>>(256);
            let key = std::env::var("KARA_ROOM_KEY").unwrap_or_else(|_| server::random_key());
            let info = tauri::async_runtime::block_on(server::start(app.handle().clone(),core.clone(), tx.clone(), key));
            if info.ok {
                println!("[kara] 手機點歌：{}", info.url);
            } else {
                eprintln!("[kara] {}", info.error);
            }
            app.manage(AppState {
                core: core.clone(),
                data_dir,
                device: Mutex::new(json!(null)),
                phone: Mutex::new(info),
                tv_preview: AtomicBool::new(std::env::var("KARA_TV_PREVIEW").map(|v| v == "1").unwrap_or(false)),
                tv_status: Mutex::new(json!({"mode": "none", "monitors": 0})),
                tv_placed: Mutex::new(None),
            });
            airplay::spawn(core.clone());
            bluetooth::spawn(core.clone());
            separate::spawn(core.clone());
            start_ticker(app.handle().clone(), core, tx);
            start_monitor_watch(app.handle().clone());
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while running Kara")
        .run(|_, event| {
            if let tauri::RunEvent::Exit = event {
                airplay::shutdown();
            }
        });
}
