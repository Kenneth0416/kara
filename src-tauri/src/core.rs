//! Shared app state: library, queue, now playing, playback clock.
//! The console (Tauri) and phones (LAN server) both go through `Core::apply`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::engine::ffi::{self, EngineStatus};

pub type Shared = Arc<Mutex<Core>>;

#[derive(Clone, Debug)]
pub enum Source {
    Demo(u32),
    Wav(PathBuf),
}

#[derive(Clone, Debug)]
pub struct Song {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub source: Source,
    pub lrc: Option<PathBuf>,
    pub demo_lrc: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct SongPub {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub demo: bool,
    pub lyrics: bool,
}

impl Song {
    pub fn public(&self) -> SongPub {
        SongPub {
            id: self.id.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            demo: matches!(self.source, Source::Demo(_)),
            lyrics: self.lrc.is_some() || self.demo_lrc.is_some(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct QueueItem {
    pub qid: u64,
    pub song_id: String,
    pub singer: String,
    pub from: String,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Cmd {
    Add {
        song_id: String,
        #[serde(default)]
        singer: String,
        #[serde(default)]
        front: bool,
    },
    Remove { qid: u64 },
    Move { qid: u64, delta: i32 },
    Skip,
    Toggle,
    Restart,
    Gain { value: f32 },
    Seek { seconds: f64 },
}

pub struct Core {
    pub engine: cxx::UniquePtr<ffi::Engine>,
    pub library: Vec<Song>,
    pub music_dir: Option<PathBuf>,
    pub queue: Vec<QueueItem>,
    pub now: Option<QueueItem>,
    next_qid: u64,
    pub version: u64,
    pub playing: bool,
    pub gain: f32,
    pub phones: usize,
    // Software clock, used when no audio device is open so the TV and phones still work.
    vbase: f64,
    vstart: Option<Instant>,
}

impl Core {
    pub fn new() -> Self {
        let mut engine = ffi::new_engine();
        engine.pin_mut().set_music_gain(0.8);
        let mut c = Core {
            engine,
            library: Vec::new(),
            music_dir: None,
            queue: Vec::new(),
            now: None,
            next_qid: 1,
            version: 1,
            playing: false,
            gain: 0.8,
            phones: 0,
            vbase: 0.0,
            vstart: None,
        };
        let dir = std::env::var_os("KARA_MUSIC_DIR")
            .map(PathBuf::from)
            .or_else(|| home_dir().map(|h| h.join("Music").join("Kara")));
        let _ = c.set_music_dir(dir);
        c
    }

    pub fn touch(&mut self) {
        self.version += 1;
    }

    // ---------- library ----------

    pub fn set_music_dir(&mut self, dir: Option<PathBuf>) -> Result<usize, String> {
        let mut lib = demo_songs();
        if let Some(d) = &dir {
            if !d.is_dir() {
                self.library = lib;
                self.music_dir = dir.clone();
                self.touch();
                return Err(format!("找不到資料夾：{}", d.display()));
            }
            let mut files = Vec::new();
            walk(d, 0, &mut files);
            files.sort();
            for f in files {
                lib.push(song_from_file(&f));
            }
        }
        let n = lib.len() - 2;
        self.library = lib;
        self.music_dir = dir;
        self.touch();
        Ok(n)
    }

    pub fn search(&self, q: &str) -> Vec<SongPub> {
        let q = q.trim().to_lowercase();
        self.library
            .iter()
            .filter(|s| {
                q.is_empty()
                    || s.title.to_lowercase().contains(&q)
                    || s.artist.to_lowercase().contains(&q)
            })
            .map(Song::public)
            .collect()
    }

    pub fn song(&self, id: &str) -> Option<&Song> {
        self.library.iter().find(|s| s.id == id)
    }

    pub fn lyrics(&self, id: &str) -> String {
        match self.song(id) {
            Some(s) => {
                if let Some(t) = &s.demo_lrc {
                    t.clone()
                } else if let Some(p) = &s.lrc {
                    read_text(p).unwrap_or_default()
                } else {
                    String::new()
                }
            }
            None => String::new(),
        }
    }

    // ---------- commands ----------

    pub fn apply(&mut self, cmd: Cmd, from: &str) -> Result<(), String> {
        match cmd {
            Cmd::Add { song_id, singer, front } => {
                if self.song(&song_id).is_none() {
                    return Err("找不到這首歌".into());
                }
                let singer = singer.trim().chars().take(16).collect::<String>();
                let item = QueueItem {
                    qid: self.next_qid,
                    song_id,
                    singer: if singer.is_empty() { "無名歌手".into() } else { singer },
                    from: from.to_string(),
                };
                self.next_qid += 1;
                if front {
                    self.queue.insert(0, item);
                } else {
                    self.queue.push(item);
                }
                // Nothing playing yet: start right away.
                if self.now.is_none() {
                    self.advance();
                }
            }
            Cmd::Remove { qid } => self.queue.retain(|q| q.qid != qid),
            Cmd::Move { qid, delta } => {
                if let Some(i) = self.queue.iter().position(|q| q.qid == qid) {
                    let j = if delta <= -1000 {
                        0
                    } else {
                        (i as i64 + delta as i64).clamp(0, self.queue.len() as i64 - 1) as usize
                    };
                    let item = self.queue.remove(i);
                    self.queue.insert(j, item);
                }
            }
            Cmd::Skip => self.advance(),
            Cmd::Toggle => {
                if self.now.is_none() {
                    self.advance();
                } else {
                    self.set_playing(!self.playing);
                }
            }
            Cmd::Restart => {
                if self.now.is_some() {
                    self.seek(0.0);
                    self.set_playing(true);
                }
            }
            Cmd::Gain { value } => {
                self.gain = value.clamp(0.0, 1.0);
                self.engine.pin_mut().set_music_gain(self.gain);
            }
            Cmd::Seek { seconds } => self.seek(seconds),
        }
        self.touch();
        Ok(())
    }

    /// Start the next queued song, or stop if the queue is empty.
    pub fn advance(&mut self) {
        self.set_playing(false);
        if self.queue.is_empty() {
            self.now = None;
            self.vbase = 0.0;
            self.touch();
            return;
        }
        let item = self.queue.remove(0);
        let song = self.song(&item.song_id).cloned();
        self.now = Some(item);
        if let Some(song) = song {
            match &song.source {
                Source::Demo(v) => self.engine.pin_mut().load_demo(*v),
                Source::Wav(p) => {
                    let err = self.engine.pin_mut().load_wav(&p.to_string_lossy());
                    if !err.is_empty() {
                        eprintln!("[kara] {err}");
                    }
                }
            }
        }
        self.seek(0.0);
        self.set_playing(true);
        self.touch();
    }

    fn set_playing(&mut self, on: bool) {
        if on == self.playing {
            return;
        }
        if on {
            self.engine.pin_mut().play();
            self.vstart = Some(Instant::now());
        } else {
            self.engine.pin_mut().pause();
            self.vbase = self.vpos();
            self.vstart = None;
        }
        self.playing = on;
    }

    fn seek(&mut self, seconds: f64) {
        self.engine.pin_mut().seek(seconds);
        self.vbase = seconds.max(0.0);
        if self.vstart.is_some() {
            self.vstart = Some(Instant::now());
        }
    }

    fn vpos(&self) -> f64 {
        self.vbase + self.vstart.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0)
    }

    /// Called ~30 times a second. Returns the engine status with the effective position.
    pub fn tick(&mut self) -> EngineStatus {
        let mut st = self.engine.status();
        if !st.open {
            st.position = self.vpos().min(st.duration);
        }
        st.playing = self.playing;
        if self.playing && self.now.is_some() && st.duration > 0.0 && st.position >= st.duration - 0.02 {
            self.advance();
        }
        st
    }

    /// Called after an audio device was opened: keep the song where the software clock was.
    pub fn resync_engine(&mut self) {
        let p = self.vpos();
        self.engine.pin_mut().seek(p);
        if self.playing {
            self.engine.pin_mut().play();
        }
    }

    /// Called before the device closes: carry the engine position into the software clock.
    pub fn carry_clock(&mut self) {
        let st = self.engine.status();
        if st.open {
            self.vbase = st.position;
            if self.vstart.is_some() {
                self.vstart = Some(Instant::now());
            }
        }
    }

    pub fn state_json(&self) -> Value {
        let item = |q: &QueueItem| {
            json!({
                "qid": q.qid,
                "singer": q.singer,
                "from": q.from,
                "song": self.song(&q.song_id).map(Song::public),
            })
        };
        json!({
            "type": "state",
            "version": self.version,
            "now": self.now.as_ref().map(item),
            "queue": self.queue.iter().map(item).collect::<Vec<_>>(),
            "playing": self.playing,
            "gain": self.gain,
            "phones": self.phones,
            "library_size": self.library.len(),
            "music_dir": self.music_dir.as_ref().map(|d| d.display().to_string()),
            "audio_open": self.engine.status().open,
        })
    }
}

// ---------- helpers ----------

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 3 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, depth + 1, out);
        } else if p
            .extension()
            .map(|x| x.eq_ignore_ascii_case("wav"))
            .unwrap_or(false)
        {
            out.push(p);
        }
    }
}

fn read_text(p: &Path) -> Option<String> {
    let bytes = std::fs::read(p).ok()?;
    let s = String::from_utf8_lossy(&bytes);
    Some(s.trim_start_matches('\u{feff}').to_string())
}

fn lrc_tag(text: &str, tag: &str) -> Option<String> {
    let key = format!("[{tag}:");
    text.lines().find_map(|l| {
        let l = l.trim();
        l.strip_prefix(&key)
            .and_then(|r| r.strip_suffix(']'))
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    })
}

fn song_from_file(p: &Path) -> Song {
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let lrc_path = p.with_extension("lrc");
    let lrc = lrc_path.is_file().then_some(lrc_path);
    // "歌手 - 歌名" file names
    let (mut artist, mut title) = match stem.split_once(" - ") {
        Some((a, t)) => (a.trim().to_string(), t.trim().to_string()),
        None => (String::new(), stem.clone()),
    };
    if let Some(text) = lrc.as_ref().and_then(|l| read_text(l)) {
        if let Some(t) = lrc_tag(&text, "ti") {
            title = t;
        }
        if let Some(a) = lrc_tag(&text, "ar") {
            artist = a;
        }
    }
    Song {
        id: format!("f{:016x}", fnv(&p.to_string_lossy())),
        title,
        artist,
        source: Source::Wav(p.to_path_buf()),
        lrc,
        demo_lrc: None,
    }
}

fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn ts(t: f64) -> String {
    let m = (t / 60.0).floor() as u32;
    let s = t - m as f64 * 60.0;
    format!("{m:02}:{s:05.2}")
}

/// Builds an enhanced (word-level) LRC for the synthesised demo songs.
fn demo_lrc(title: &str, artist: &str, starts: &[f64], sing: f64, lines: &[&str]) -> String {
    let mut out = format!("[ti:{title}]\n[ar:{artist}]\n");
    for (line, &start) in lines.iter().zip(starts) {
        let chars: Vec<char> = line.chars().collect();
        let step = sing / chars.len() as f64;
        out.push_str(&format!("[{}]", ts(start)));
        for (i, ch) in chars.iter().enumerate() {
            out.push_str(&format!("<{}>{ch}", ts(start + i as f64 * step)));
        }
        out.push_str(&format!("<{}>\n", ts(start + sing)));
    }
    out
}

fn demo_songs() -> Vec<Song> {
    let a = demo_lrc(
        "夜車",
        "Kara 示範",
        &[4.0, 9.5, 15.0, 20.5, 26.0, 31.5],
        4.2,
        &[
            "窗外的燈一盞一盞往後退",
            "我把城市的名字輕輕念一遍",
            "你說明天會比今天更遠",
            "可我只想停在這個站前",
            "夜車穿過沒有名字的山",
            "把思念唱成最長的一段",
        ],
    );
    let b = demo_lrc(
        "晴天備忘錄",
        "Kara 示範",
        &[3.0, 8.0, 13.0, 18.0, 23.0, 28.0],
        3.8,
        &[
            "把雨傘留在昨天的門口",
            "今天的風剛好吹向你左手",
            "咖啡涼了也沒有關係",
            "我們慢慢說完這個週末",
            "陽光爬上書架第三層",
            "像一封不用回的信",
        ],
    );
    vec![
        Song {
            id: "demo-0".into(),
            title: "夜車".into(),
            artist: "Kara 示範".into(),
            source: Source::Demo(0),
            lrc: None,
            demo_lrc: Some(a),
        },
        Song {
            id: "demo-1".into(),
            title: "晴天備忘錄".into(),
            artist: "Kara 示範".into(),
            source: Source::Demo(1),
            lrc: None,
            demo_lrc: Some(b),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_flow() {
        let mut c = Core::new();
        c.apply(Cmd::Add { song_id: "demo-0".into(), singer: "A".into(), front: false }, "console").unwrap();
        assert_eq!(c.now.as_ref().unwrap().singer, "A");
        assert!(c.playing);
        c.apply(Cmd::Add { song_id: "demo-1".into(), singer: "B".into(), front: false }, "phone").unwrap();
        c.apply(Cmd::Add { song_id: "demo-0".into(), singer: "C".into(), front: true }, "phone").unwrap();
        assert_eq!(c.queue[0].singer, "C");
        let q = c.queue[1].qid;
        c.apply(Cmd::Move { qid: q, delta: -1 }, "phone").unwrap();
        assert_eq!(c.queue[0].singer, "B");
        c.apply(Cmd::Skip, "phone").unwrap();
        assert_eq!(c.now.as_ref().unwrap().singer, "B");
        assert!(c.apply(Cmd::Add { song_id: "nope".into(), singer: "".into(), front: false }, "x").is_err());
        let st = c.tick();
        assert!((st.duration - 34.0).abs() < 0.01);
    }

    #[test]
    fn demo_lrc_has_word_tags() {
        let s = &demo_songs()[0];
        let l = s.demo_lrc.as_ref().unwrap();
        assert!(l.contains("[00:04.00]<00:04.00>窗"));
    }
}
