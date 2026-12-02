//! LAN server for phone song requests. Phones on the same Wi-Fi scan the QR code
//! on the console, open http://<mac-ip>:<port>/?k=<room key>, and send the same
//! commands the console uses over a WebSocket.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::body::Body;
use axum::extract::{Path, Query, Request, State};
use axum::http::{header, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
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
