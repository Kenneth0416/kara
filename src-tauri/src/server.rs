//! LAN server for phone song requests. Phones on the same Wi-Fi scan the QR code
//! on the console, open http://<mac-ip>:<port>/?k=<room key>, and send the same
//! commands the console uses over a WebSocket.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{header, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rand::Rng;
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;
use tower::ServiceExt;
use tower_http::services::ServeFile;

use crate::core::{Browse, Cmd, Shared};

const PHONE_HTML: &str = include_str!("phone.html");

#[derive(Clone)]
struct Ctx {
    core: Shared,
    key: Arc<str>,
    tx: broadcast::Sender<Arc<str>>,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct PhoneInfo {
    pub ok: bool,
    pub url: String,
    pub ip: String,
    pub port: u16,
    pub key: String,
    pub qr_svg: String,
    pub error: String,
    /// For the console / TV windows on this computer (covers, videos).
    pub local_base: String,
}

#[derive(Deserialize)]
struct KeyQ {
    k: Option<String>,
    #[serde(default)]
    q: String,
    #[serde(default)]
    view: String,
    #[serde(default)]
    artist: String,
}

pub fn lan_ip() -> IpAddr {
    local_ip_address::local_ip().unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST))
}

pub fn qr_svg(text: &str) -> String {
    use qrcode::render::svg;
    match qrcode::QrCode::new(text.as_bytes()) {
        Ok(code) => code
            .render::<svg::Color>()
            .min_dimensions(200, 200)
            .quiet_zone(true)
            .dark_color(svg::Color("#000000"))
            .light_color(svg::Color("#ffffff"))
            .build(),
        Err(_) => String::new(),
    }
}

pub fn random_key() -> String {
    const CH: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let mut r = rand::thread_rng();
    (0..6).map(|_| CH[r.gen_range(0..CH.len())] as char).collect()
}

/// Binds the server (port 8765, or the next free one) and runs it on the given runtime.
pub async fn start(core: Shared, tx: broadcast::Sender<Arc<str>>, key: String) -> PhoneInfo {
    let mut listener = None;
    let mut last_err = String::new();
    for port in 8765..8775u16 {
        match tokio::net::TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], port))).await {
            Ok(l) => {
                listener = Some(l);
                break;
            }
            Err(e) => last_err = e.to_string(),
        }
    }
    let Some(listener) = listener else {
        return PhoneInfo { error: format!("手機點歌伺服器開不起來：{last_err}"), ..Default::default() };
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    let ip = lan_ip();
    let url = format!("http://{ip}:{port}/?k={key}");
    let ctx = Ctx { core, key: key.clone().into(), tx };
    let app = Router::new()
        .route("/", get(index))
        .route("/api/library", get(library))
        .route("/api/state", get(state))
        .route("/api/artists", get(artists))
        .route("/media/{id}/{kind}", get(media))
        .route("/ws", get(ws))
        .route("/api/upload", post(upload).layer(DefaultBodyLimit::max(UPLOAD_LIMIT)))
        .with_state(ctx);
    tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, app).await {
            eprintln!("[kara] phone server stopped: {e}");
        }
    });
    PhoneInfo {
        ok: true,
        qr_svg: qr_svg(&url),
        url,
        ip: ip.to_string(),
        port,
        local_base: format!("http://127.0.0.1:{port}"),
        key,
        error: String::new(),
    }
}

/// Largest song file a phone may upload.
const UPLOAD_LIMIT: usize = 300 * 1024 * 1024;
/// Folder inside the music folder where phone uploads go.
pub const UPLOAD_DIR: &str = "手機上傳";

#[derive(Deserialize)]
pub struct UploadQ {
    pub k: Option<String>,
    /// Original file name (for the extension and a default title).
    pub name: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    /// For a .lrc: the stem of the song it belongs to (from the audio upload's reply).
    #[serde(default)]
    pub stem: String,
}

/// Phone upload of a song (raw request body; the phone sends the File as is).
/// Audio goes to `<music>/手機上傳/<歌手 - 歌名>.<ext>`; a .lrc sent afterwards with the
/// returned `stem` is saved next to it. Replies with the new song id.
async fn upload(State(ctx): State<Ctx>, Query(q): Query<UploadQ>, body: Body) -> Response {
    if !authorized(&ctx, &q.k) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let bytes = match axum::body::to_bytes(body, UPLOAD_LIMIT).await {
        Ok(b) => b,
        Err(_) => return upload_err("檔案太大或傳輸中斷（上限 300 MB）"),
    };
    let core = ctx.core.clone();
    let res = tokio::task::spawn_blocking(move || save_upload(&core, &q, &bytes)).await;
    match res {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(e)) => upload_err(&e),
        Err(_) => upload_err("儲存失敗"),
    }
}

fn upload_err(msg: &str) -> Response {
    (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": msg }))).into_response()
}

pub fn save_upload(core: &Shared, q: &UploadQ, bytes: &[u8]) -> Result<serde_json::Value, String> {
    use crate::media::{has_ext, AUDIO_EXT, LIST_EXT};
    let orig = std::path::Path::new(&q.name);
    let ext = orig.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let is_lrc = ext == "lrc";
    // Only formats the library scanner lists as songs (not .aac / audio-only .mp4).
    if !is_lrc && !has_ext(orig, LIST_EXT) {
        return Err("只能上傳音訊檔（MP3、M4A、WAV、FLAC、OGG）或 .lrc 歌詞".into());
    }
    if bytes.is_empty() {
        return Err("檔案是空的".into());
    }
    let music = core.lock().unwrap().music_dir.clone().filter(|d| d.is_dir());
    let Some(music) = music else {
        return Err("點歌台還沒設定歌庫資料夾，請先到「聲音設定 → 歌庫」設定".into());
    };
    let dir = music.join(UPLOAD_DIR);
    std::fs::create_dir_all(&dir).map_err(|e| format!("建立資料夾失敗：{e}"))?;
    if is_lrc {
        let stem = clean_name(&q.stem);
        if stem.is_empty() || !AUDIO_EXT.iter().any(|e| dir.join(format!("{stem}.{e}")).is_file()) {
            return Err("先上傳歌曲，再上傳歌詞".into());
        }
        std::fs::write(dir.join(format!("{stem}.lrc")), bytes).map_err(|e| format!("存歌詞失敗：{e}"))?;
        core.lock().unwrap().rescan();
        return Ok(serde_json::json!({ "ok": true, "stem": stem }));
    }
    let orig_stem = orig.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let title = clean_name(&q.title);
    let artist = clean_name(&q.artist);
    let base = match (artist.is_empty(), title.is_empty()) {
        (_, true) => clean_name(&orig_stem),
        (true, false) => title,
        (false, false) => format!("{artist} - {title}"),
    };
    let base = if base.is_empty() { "上傳的歌".to_string() } else { base };
    // Never overwrite: "名字", "名字 2", "名字 3"…
    // Never overwrite: "名字", "名字 2", "名字 3"… The file is reserved with create_new,
    // so two phones uploading the same song at once still get different names.
    let mut n = 1;
    let (stem, path, mut file) = loop {
        let stem = if n == 1 { base.clone() } else { format!("{base} {n}") };
        n += 1;
        if AUDIO_EXT.iter().any(|e| dir.join(format!("{stem}.{e}")).exists()) {
            continue;
        }
        let path = dir.join(format!("{stem}.{ext}"));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(f) => break (stem, path, f),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("存檔失敗：{e}")),
        }
    };
    if let Err(e) = std::io::Write::write_all(&mut file, bytes) {
        let _ = std::fs::remove_file(&path);
        return Err(format!("存檔失敗：{e}"));
    }
    drop(file);
    // Check that it plays before adding it.
    if let Err(e) = crate::media::decode(&path, &|| false) {
        let _ = std::fs::remove_file(&path);
        return Err(format!("這個檔案播不了：{e}"));
    }
    let mut c = core.lock().unwrap();
    c.rescan();
    let id = c.library.iter().find(|s| s.audio.as_deref() == Some(path.as_path())).map(|s| s.id.clone());
    c.touch();
    Ok(serde_json::json!({ "ok": true, "song_id": id, "stem": stem }))
}

/// File-name safe: no path separators or characters Windows refuses, at most 60 characters.
fn clean_name(s: &str) -> String {
    let s: String = s
        .chars()
        .map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { ' ' } else { c })
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    s.trim_matches('.').trim().chars().take(60).collect()
}

fn authorized(ctx: &Ctx, k: &Option<String>) -> bool {
    k.as_deref() == Some(&*ctx.key)
}

async fn index() -> Response {
    (
        [(header::CACHE_CONTROL, "no-store"), (header::CONTENT_TYPE, "text/html; charset=utf-8")],
        Html(PHONE_HTML),
    )
        .into_response()
}

async fn library(State(ctx): State<Ctx>, Query(q): Query<KeyQ>) -> Response {
    if !authorized(&ctx, &q.k) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let b = Browse { q: q.q, view: q.view, artist: q.artist };
    let songs = ctx.core.lock().unwrap().browse(&b);
    Json(songs).into_response()
}

async fn artists(State(ctx): State<Ctx>, Query(q): Query<KeyQ>) -> Response {
    if !authorized(&ctx, &q.k) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let a = ctx.core.lock().unwrap().artists();
    Json(a).into_response()
}

/// Cover art and music videos (with Range support so the TV can seek in videos).
async fn media(
    State(ctx): State<Ctx>,
    Path((id, kind)): Path<(String, String)>,
    Query(q): Query<KeyQ>,
    req: Request<Body>,
) -> Response {
    if !authorized(&ctx, &q.k) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let path = {
        let c = ctx.core.lock().unwrap();
        c.song(&id).and_then(|s| match kind.as_str() {
            "cover" => s.cover.clone(),
            "video" => s.video.clone(),
            _ => None,
        })
    };
    let Some(path) = path else { return StatusCode::NOT_FOUND.into_response() };
    match ServeFile::new(path).oneshot(req).await {
        Ok(r) => {
            let mut r = r.map(Body::new);
            r.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, header::HeaderValue::from_static("*"));
            r.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static("max-age=3600"));
            r
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn state(State(ctx): State<Ctx>, Query(q): Query<KeyQ>) -> Response {
    if !authorized(&ctx, &q.k) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let s = ctx.core.lock().unwrap().state_json();
    Json(s).into_response()
}

async fn ws(State(ctx): State<Ctx>, Query(q): Query<KeyQ>, up: WebSocketUpgrade) -> Response {
    if !authorized(&ctx, &q.k) {
        return StatusCode::FORBIDDEN.into_response();
    }
    up.on_upgrade(move |socket| phone_session(ctx, socket))
}

async fn phone_session(ctx: Ctx, mut socket: WebSocket) {
    let mut rx = ctx.tx.subscribe();
    let first = {
        let mut c = ctx.core.lock().unwrap();
        c.phones += 1;
        c.touch();
        c.state_json().to_string()
    };
    if socket.send(Message::Text(first.into())).await.is_err() {
        leave(&ctx);
        return;
    }
    loop {
        tokio::select! {
            msg = rx.recv() => match msg {
                Ok(text) => {
                    if socket.send(Message::Text(text.to_string().into())).await.is_err() { break; }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Text(t))) => {
                    let reply = match serde_json::from_str::<Cmd>(&t) {
                        Ok(cmd) => ctx.core.lock().unwrap().apply(cmd, "phone").err(),
                        Err(e) => Some(format!("看不懂的指令：{e}")),
                    };
                    if let Some(err) = reply {
                        let m = serde_json::json!({"type": "error", "message": err}).to_string();
                        if socket.send(Message::Text(m.into())).await.is_err() { break; }
                    }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                _ => {}
            },
        }
    }
    leave(&ctx);
}

fn leave(ctx: &Ctx) {
    let mut c = ctx.core.lock().unwrap();
    c.phones = c.phones.saturating_sub(1);
    c.touch();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn q(name: &str, title: &str, artist: &str, stem: &str) -> UploadQ {
        UploadQ { k: None, name: name.into(), title: title.into(), artist: artist.into(), stem: stem.into() }
    }

    #[test]
    fn upload_saves_into_library() {
        let dir = std::env::temp_dir().join(format!("kara-up-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let core: Shared = Arc::new(Mutex::new(crate::core::Core::new(None)));
        core.lock().unwrap().set_music_dir(Some(dir.clone())).unwrap();
        let wav = dir.join("src.tmp");
        let data: Vec<f32> = (0..8820).map(|i| ((i as f32) / 20.0).sin() * 0.3).collect();
        crate::separate::write_wav16(&wav, &data, 2, 44100).unwrap();
        let bytes = std::fs::read(&wav).unwrap();
        std::fs::remove_file(&wav).unwrap();

        let r = save_upload(&core, &q("rec 01.wav", "夜/車", "某人", ""), &bytes).unwrap();
        assert_eq!(r["stem"], "某人 - 夜 車");
        let id = r["song_id"].as_str().unwrap().to_string();
        assert!(core.lock().unwrap().song(&id).is_some());
        assert!(dir.join(UPLOAD_DIR).join("某人 - 夜 車.wav").is_file());
        // Same name again: never overwrites.
        let r2 = save_upload(&core, &q("x.wav", "夜/車", "某人", ""), &bytes).unwrap();
        assert_eq!(r2["stem"], "某人 - 夜 車 2");
        // Lyrics for it.
        save_upload(&core, &q("a.lrc", "", "", "某人 - 夜 車"), "[ti:夜車]\n[00:01.00]hello\n".as_bytes()).unwrap();
        assert!(core.lock().unwrap().song(&id).unwrap().public(false).lyrics);
        assert!(save_upload(&core, &q("a.lrc", "", "", "沒有這首"), b"x").is_err());
        assert!(save_upload(&core, &q("a.exe", "", "", ""), b"x").is_err());
        assert!(save_upload(&core, &q("a.aac", "", "", ""), b"x").is_err());
        // Not audio at all: rejected and removed.
        assert!(save_upload(&core, &q("bad.mp3", "壞", "", ""), b"not audio").is_err());
        assert!(!dir.join(UPLOAD_DIR).join("壞.mp3").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
