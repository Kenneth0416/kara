//! AirPlay receiver: runs shairport-sync (MIT, installed separately with Homebrew) as a
//! child process with its `stdout` back end, so the Mac shows up as "Kara KTV" in the
//! phone's AirPlay menu and the audio comes straight into the engine as PCM. No loopback
//! driver is needed, and it works on Macs that are too old for Apple's own AirPlay
//! Receiver (which needs a 2018 or newer Mac).
//!
//! Song title and artist come from shairport-sync's metadata over a local UDP socket.

use std::io::Read;
use std::net::UdpSocket;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::core::Shared;
use crate::separate::{child_path, find_command};

/// Name shown in the phone's AirPlay list.
pub const NAME: &str = "Kara KTV";
/// shairport-sync output: 16-bit little-endian stereo at this rate.
pub const RATE: u32 = 44100;

static CHILD: Mutex<Option<Child>> = Mutex::new(None);

/// Stops the receiver when the app quits, so the port is free next time.
pub fn shutdown() {
    if let Some(mut c) = CHILD.lock().unwrap().take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

fn find_shairport() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("KARA_SHAIRPORT").map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    find_command("shairport-sync")
}

fn config(meta_port: u16) -> String {
    // Apple's own AirPlay Receiver (macOS 12+) holds ports 5000/7000, so use another one.
    let port: u16 = std::env::var("KARA_AIRPLAY_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(5100);
    format!(
        r#"general = {{
  name = "{NAME}";
  output_backend = "stdout";
  port = {port};
}};
stdout = {{
  output_rate = {RATE};
  output_format = "S16_LE";
}};
metadata = {{
  enabled = "yes";
  include_cover_art = "no";
  socket_address = "127.0.0.1";
  socket_port = {meta_port};
  socket_msglength = 65000;
}};
"#
    )
}

/// Supervises the receiver: starts it when AirPlay is switched on, stops it when off,
/// restarts it (with a pause) if it dies.
pub fn spawn(core: Shared) {
    std::thread::spawn(move || {
        let mut stop: Option<Arc<AtomicBool>> = None;
        let mut retry_at = Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let enabled = core.lock().unwrap().airplay.enabled;
            let alive = {
                let mut g = CHILD.lock().unwrap();
                match g.as_mut().map(|c| c.try_wait()) {
                    Some(Ok(None)) => true,
                    Some(_) => {
                        *g = None;
                        false
                    }
                    None => false,
                }
            };
            if !enabled {
                if alive || stop.is_some() {
                    shutdown();
                    if let Some(s) = stop.take() {
                        s.store(true, Ordering::Relaxed);
                    }
                }
                core.lock().unwrap().set_airplay_running(false, String::new());
                continue;
            }
            if alive {
                continue;
            }
            if let Some(s) = stop.take() {
                // It was running and stopped by itself.
                s.store(true, Ordering::Relaxed);
                retry_at = Instant::now() + Duration::from_secs(10);
                let mut c = core.lock().unwrap();
                if c.airplay.error.is_empty() {
                    c.set_airplay_running(false, "AirPlay 接收程式停止了，10 秒後重試".into());
                }
                continue;
            }
            if Instant::now() < retry_at {
                continue;
            }
            match start(&core) {
                Ok(s) => {
                    stop = Some(s);
                    core.lock().unwrap().set_airplay_running(true, String::new());
                }
                Err(e) => {
                    retry_at = Instant::now() + Duration::from_secs(10);
                    core.lock().unwrap().set_airplay_running(false, e);
                }
            }
        }
    });
}

fn start(core: &Shared) -> Result<Arc<AtomicBool>, String> {
    if cfg!(windows) {
        return Err("Windows 沒有 AirPlay 接收，請改用藍牙（見 README「歌庫沒有的歌」）".into());
    }
    let bin = find_shairport().ok_or("沒找到 shairport-sync。請先在終端機執行：brew install shairport-sync")?;
    let sock = UdpSocket::bind("127.0.0.1:0").map_err(|e| format!("AirPlay 資訊通道開不起來：{e}"))?;
    let meta_port = sock.local_addr().map_err(|e| e.to_string())?.port();
    let cfg = std::env::temp_dir().join(format!("kara-shairport-{}.conf", std::process::id()));
    std::fs::write(&cfg, config(meta_port)).map_err(|e| format!("寫 AirPlay 設定失敗：{e}"))?;
    let mut child = Command::new(&bin)
        .arg("-c")
        .arg(&cfg)
        .arg("--use-stderr")
        .env("PATH", child_path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("無法啟動 shairport-sync（{}）：{e}", bin.display()))?;
    let stop = Arc::new(AtomicBool::new(false));

    // Audio
    let mut out = child.stdout.take().ok_or("沒有 stdout")?;
    let c = core.clone();
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 352 * 4 * 4];
        let mut carry: Vec<u8> = Vec::new();
        let mut pcm: Vec<f32> = Vec::new();
        loop {
            let n = match out.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            carry.extend_from_slice(&buf[..n]);
            let whole = carry.len() / 4 * 4; // full stereo frames only
            pcm.clear();
            pcm.extend(carry[..whole].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0));
            carry.drain(..whole);
            if !pcm.is_empty() {
                c.lock().unwrap().airplay_audio(&pcm, RATE);
            }
        }
    });

    // Log: keep the last line so a failure can be shown in the console.
    if let Some(mut err) = child.stderr.take() {
        let c = core.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 2048];
            let mut last = String::new();
            while let Ok(n) = err.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let text = String::from_utf8_lossy(&buf[..n]).to_string();
                eprint!("[shairport-sync] {text}");
                if let Some(l) = text.lines().rev().find(|l| !l.trim().is_empty()) {
                    last = l.trim().to_string();
                }
            }
            let mut g = c.lock().unwrap();
            if !last.is_empty() && g.airplay.enabled {
                g.set_airplay_running(false, format!("AirPlay 接收程式停止：{last}"));
            }
        });
    }

    // Metadata
    let c = core.clone();
    let s2 = stop.clone();
    std::thread::spawn(move || {
        let _ = sock.set_read_timeout(Some(Duration::from_millis(500)));
        let mut buf = vec![0u8; 65536];
        while !s2.load(Ordering::Relaxed) {
            let Ok(n) = sock.recv(&mut buf) else { continue };
            match parse_meta(&buf[..n]) {
                Some(Meta::Title(t)) => c.lock().unwrap().airplay_meta(Some(t), None),
                Some(Meta::Artist(a)) => c.lock().unwrap().airplay_meta(None, Some(a)),
                Some(Meta::End) => c.lock().unwrap().airplay_ended(),
                None => {}
            }
        }
    });

    *CHILD.lock().unwrap() = Some(child);
    Ok(stop)
}

#[derive(Debug, PartialEq)]
pub enum Meta {
    Title(String),
    Artist(String),
    /// The sender stopped playing (phone left AirPlay).
    End,
}

/// One UDP packet: 4-byte type, 4-byte code, then the item's data.
pub fn parse_meta(p: &[u8]) -> Option<Meta> {
    if p.len() < 8 {
        return None;
    }
    let text = || String::from_utf8_lossy(&p[8..]).trim().to_string();
    match (&p[..4], &p[4..8]) {
        (b"core", b"minm") => Some(Meta::Title(text())),
        (b"core", b"asar") => Some(Meta::Artist(text())),
        (b"ssnc", b"pend") => Some(Meta::End),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meta_packets() {
        assert_eq!(parse_meta("coreminm夜車".as_bytes()), Some(Meta::Title("夜車".into())));
        assert_eq!(parse_meta(b"coreasarSomeone"), Some(Meta::Artist("Someone".into())));
        assert_eq!(parse_meta(b"ssncpend"), Some(Meta::End));
        assert_eq!(parse_meta(b"ssncpbeg"), None);
        assert_eq!(parse_meta(b"abc"), None);
    }

    #[test]
    fn config_has_port_and_name() {
        let c = config(40000);
        assert!(c.contains("socket_port = 40000;"));
        assert!(c.contains("name = \"Kara KTV\";"));
        assert!(c.contains("output_backend = \"stdout\";"));
    }
}
