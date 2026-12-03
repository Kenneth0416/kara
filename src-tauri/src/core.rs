//! Shared app state: library, queue, now playing, playback clock, favourites.
//! The console (Tauri) and phones (LAN server) both go through `Core::apply`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::engine::ffi::{self, EngineStatus};
use crate::library::{self, Song, SongPub};

pub type Shared = Arc<Mutex<Core>>;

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
    Clear,
    Skip,
    Toggle,
    Restart,
    Gain { value: f32 },
    Seek { seconds: f64 },
    Favorite { song_id: String },
    /// Switch the look of the console, TV and phones together.
    Theme { name: String },
}

/// Visual themes the console, TV and phone pages know how to draw.
pub const THEMES: &[&str] = &["lounge", "neon", "bauhaus", "brutal", "ink", "hifi", "citypop", "riso", "glass"];

#[derive(Deserialize, Default, Debug)]
pub struct Browse {
    #[serde(default)]
    pub q: String,
    /// all | fav | recent | new | artist
    #[serde(default)]
    pub view: String,
    #[serde(default)]
    pub artist: String,
}

#[derive(Serialize, Deserialize, Default)]
struct UserData {
    favorites: Vec<String>,
    recent: Vec<String>,
    music_dir: Option<PathBuf>,
    #[serde(default)]
    theme: String,
}

/// A song whose audio still has to be decoded off the lock.
pub struct PendingLoad {
    pub qid: u64,
    pub path: PathBuf,
    /// Shared load counter; when it no longer equals `qid` the decode is stale.
    pub current: Arc<AtomicU64>,
}

impl PendingLoad {
    pub fn is_stale(&self) -> bool {
        self.current.load(Ordering::Relaxed) != self.qid
    }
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
    pub loading: bool,
    pub load_error: String,
    pub gain: f32,
    pub phones: usize,
    favorites: Vec<String>,
    recent: Vec<String>,
    pub theme: String,
    data_file: Option<PathBuf>,
    pending: Option<PendingLoad>,
    /// qid of the song whose audio is wanted right now (0 = none); decoders poll it.
    loading_qid: Arc<AtomicU64>,
    // Software clock, used when no audio device is open so the TV and phones still work.
    vbase: f64,
    vstart: Option<Instant>,
}

impl Core {
    pub fn new(data_dir: Option<PathBuf>) -> Self {
        let mut engine = ffi::new_engine();
        engine.pin_mut().set_music_gain(0.8);
        let data_file = data_dir.map(|d| {
            let _ = std::fs::create_dir_all(&d);
            d.join("kara-user.json")
        });
        let user: UserData = data_file
            .as_ref()
            .and_then(|f| std::fs::read(f).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let mut c = Core {
            engine,
            library: Vec::new(),
            music_dir: None,
            queue: Vec::new(),
            now: None,
            next_qid: 1,
            version: 1,
            playing: false,
            loading: false,
            load_error: String::new(),
            gain: 0.8,
            phones: 0,
            favorites: user.favorites,
            recent: user.recent,
            theme: if THEMES.contains(&user.theme.as_str()) { user.theme } else { THEMES[0].to_string() },
            data_file,
            pending: None,
            loading_qid: Arc::new(AtomicU64::new(0)),
            vbase: 0.0,
            vstart: None,
        };
        let dir = std::env::var_os("KARA_MUSIC_DIR")
            .map(PathBuf::from)
            .or(user.music_dir)
            .or_else(|| home_dir().map(|h| h.join("Music").join("Kara")));
        let _ = c.set_music_dir(dir);
        c
    }

    pub fn touch(&mut self) {
        self.version += 1;
    }

    fn save_user(&self) {
        let Some(f) = &self.data_file else { return };
        let u = UserData {
            favorites: self.favorites.clone(),
            recent: self.recent.clone(),
            music_dir: self.music_dir.clone(),
            theme: self.theme.clone(),
        };
        if let Ok(b) = serde_json::to_vec_pretty(&u) {
            let _ = std::fs::write(f, b);
        }
    }

    // ---------- library ----------

    pub fn set_music_dir(&mut self, dir: Option<PathBuf>) -> Result<usize, String> {
        let mut lib = library::demo_songs();
        let mut result = Ok(0);
        if let Some(d) = &dir {
            if d.is_dir() {
                let found = library::scan(d);
                result = Ok(found.len());
                lib.extend(found);
            } else {
                result = Err(format!("找不到資料夾：{}", d.display()));
            }
        }
        self.library = lib;
        self.music_dir = dir;
        self.save_user();
        self.touch();
        result
    }

    pub fn song(&self, id: &str) -> Option<&Song> {
        self.library.iter().find(|s| s.id == id)
    }

    pub fn public(&self, s: &Song) -> SongPub {
        s.public(self.favorites.iter().any(|f| f == &s.id))
    }

    pub fn browse(&self, b: &Browse) -> Vec<SongPub> {
        let q = b.q.trim().to_lowercase();
        let matches = |s: &&Song| {
            q.is_empty() || s.title.to_lowercase().contains(&q) || s.artist.to_lowercase().contains(&q)
        };
        let list: Vec<&Song> = match b.view.as_str() {
            "fav" => self.favorites.iter().filter_map(|id| self.song(id)).collect(),
            "recent" => self.recent.iter().filter_map(|id| self.song(id)).collect(),
            "new" => {
                let mut v: Vec<&Song> = self.library.iter().filter(|s| s.demo.is_none()).collect();
                v.sort_by(|a, b| b.added.cmp(&a.added));
                v
            }
            "artist" => self.library.iter().filter(|s| s.artist == b.artist).collect(),
            _ => self.library.iter().collect(),
        };
        list.into_iter().filter(matches).map(|s| self.public(s)).collect()
    }

    pub fn artists(&self) -> Vec<Value> {
        let mut m: BTreeMap<&str, (usize, Option<&str>)> = BTreeMap::new();
        for s in &self.library {
            if s.artist.is_empty() {
                continue;
            }
            let e = m.entry(&s.artist).or_insert((0, None));
            e.0 += 1;
            if e.1.is_none() && s.cover.is_some() {
                e.1 = Some(&s.id);
            }
        }
        let mut v: Vec<_> = m.into_iter().collect();
        v.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(a.0.cmp(b.0)));
        v.into_iter()
            .map(|(name, (count, cover))| json!({"name": name, "count": count, "cover": cover}))
            .collect()
    }

    pub fn lyrics(&self, id: &str) -> String {
        self.song(id).map(|s| s.lyrics_lrc()).unwrap_or_default()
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
            Cmd::Clear => self.queue.clear(),
            Cmd::Skip => self.advance(),
            Cmd::Toggle => {
                if self.now.is_none() {
                    self.advance();
                } else if !self.loading {
                    self.set_playing(!self.playing);
                }
            }
            Cmd::Restart => {
                if self.now.is_some() && !self.loading {
                    self.seek(0.0);
                    self.set_playing(true);
                }
            }
            Cmd::Gain { value } => {
                self.gain = value.clamp(0.0, 1.0);
                self.engine.pin_mut().set_music_gain(self.gain);
            }
            Cmd::Seek { seconds } => {
                if !self.loading {
                    self.seek(seconds)
                }
            }
            Cmd::Favorite { song_id } => {
                if self.song(&song_id).is_none() {
                    return Err("找不到這首歌".into());
                }
                if let Some(i) = self.favorites.iter().position(|f| f == &song_id) {
                    self.favorites.remove(i);
                } else {
                    self.favorites.insert(0, song_id);
                }
                self.save_user();
            }
            Cmd::Theme { name } => {
                if !THEMES.contains(&name.as_str()) {
                    return Err("沒有這個介面風格".into());
                }
                self.theme = name;
                self.save_user();
            }
        }
        self.touch();
        Ok(())
    }

    /// Start the next queued song, or stop if the queue is empty.
    pub fn advance(&mut self) {
        self.set_playing(false);
        self.pending = None;
        self.loading_qid.store(0, Ordering::Relaxed);
        self.loading = false;
        self.load_error.clear();
        self.vbase = 0.0;
        if self.queue.is_empty() {
            self.now = None;
            self.touch();
            return;
        }
        let item = self.queue.remove(0);
        let song = self.song(&item.song_id).cloned();
        let qid = item.qid;
        self.now = Some(item);
        if let Some(song) = song {
            self.recent.retain(|r| r != &song.id);
            self.recent.insert(0, song.id.clone());
            self.recent.truncate(50);
            self.save_user();
            if let Some(v) = song.demo {
                self.engine.pin_mut().load_demo(v);
                self.seek(0.0);
                self.set_playing(true);
            } else if let Some(p) = song.audio {
                // Decoding can take a second: done on another thread, see `finish_load`.
                self.loading = true;
                self.loading_qid.store(qid, Ordering::Relaxed);
                self.pending = Some(PendingLoad { qid, path: p, current: self.loading_qid.clone() });
            }
        }
        self.touch();
    }

    pub fn take_pending(&mut self) -> Option<PendingLoad> {
        self.pending.take()
    }

    pub fn finish_load(&mut self, qid: u64, pcm: Result<crate::media::Pcm, String>) {
        if self.now.as_ref().map(|n| n.qid) != Some(qid) {
            return; // skipped meanwhile
        }
        self.loading = false;
        self.loading_qid.store(0, Ordering::Relaxed);
        match pcm {
            Ok(p) => {
                let err = self.engine.pin_mut().load_pcm(&p.data, p.channels, p.rate);
                if err.is_empty() {
                    self.seek(0.0);
                    self.set_playing(true);
                } else {
                    self.load_error = err.to_string();
                }
            }
            Err(e) => {
                eprintln!("[kara] {e}");
                // Do not get stuck on a broken file; keep the message for the console.
                self.advance();
                self.load_error = e;
                self.touch();
                return;
            }
        }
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
        if self.loading || self.now.is_none() {
            st.position = 0.0;
            st.duration = 0.0;
        } else if !st.open {
            st.position = self.vpos().min(st.duration);
        }
        st.playing = self.playing;
        if self.playing && !self.loading && self.now.is_some() && st.duration > 0.0 && st.position >= st.duration - 0.02 {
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
            let song = self.song(&q.song_id);
            json!({
                "qid": q.qid,
                "singer": q.singer,
                "from": q.from,
                "song": song.map(|s| self.public(s)),
            })
        };
        let now_song = self.now.as_ref().and_then(|n| self.song(&n.song_id));
        json!({
            "type": "state",
            "version": self.version,
            "now": self.now.as_ref().map(item),
            "video_gap": now_song.map(|s| s.video_gap).unwrap_or(0.0),
            "queue": self.queue.iter().map(item).collect::<Vec<_>>(),
            "playing": self.playing,
            "loading": self.loading,
            "load_error": self.load_error,
            "gain": self.gain,
            "phones": self.phones,
            "library_size": self.library.len(),
            "favorites": self.favorites.len(),
            "music_dir": self.music_dir.as_ref().map(|d| d.display().to_string()),
            "audio_open": self.engine.status().open,
            "theme": self.theme,
        })
    }
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn core() -> Core {
        std::env::set_var("KARA_MUSIC_DIR", "/nonexistent-kara-test");
        Core::new(None)
    }

    #[test]
    fn queue_flow() {
        let mut c = core();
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
        c.apply(Cmd::Clear, "console").unwrap();
        assert!(c.queue.is_empty());
    }

    #[test]
    fn decode_error_is_kept_and_skips_on() {
        let mut c = core();
        c.library.push(library::Song {
            id: "bad".into(),
            title: "壞檔".into(),
            artist: String::new(),
            audio: Some("/nonexistent/bad.mp3".into()),
            demo: None,
            lyrics: library::Lyrics::None,
            cover: None,
            video: None,
            video_gap: 0.0,
            instrumental: false,
            pitch: false,
            added: 0,
        });
        c.apply(Cmd::Add { song_id: "bad".into(), singer: "".into(), front: false }, "c").unwrap();
        c.apply(Cmd::Add { song_id: "demo-0".into(), singer: "".into(), front: false }, "c").unwrap();
        let p = c.take_pending().unwrap();
        assert!(!p.is_stale());
        let qid = p.qid;
        let r = crate::media::decode(&p.path, &|| p.is_stale());
        c.finish_load(qid, r);
        assert!(!c.load_error.is_empty());
        assert_eq!(c.now.as_ref().unwrap().song_id, "demo-0");
    }

    #[test]
    fn skipping_marks_pending_decode_stale() {
        let mut c = core();
        c.library.push(library::Song {
            id: "f".into(), title: "f".into(), artist: String::new(), audio: Some("/x.mp3".into()), demo: None,
            lyrics: library::Lyrics::None, cover: None, video: None, video_gap: 0.0, instrumental: false, pitch: false, added: 0,
        });
        c.apply(Cmd::Add { song_id: "f".into(), singer: "".into(), front: false }, "c").unwrap();
        let p = c.take_pending().unwrap();
        c.apply(Cmd::Skip, "c").unwrap();
        assert!(p.is_stale());
    }

    #[test]
    fn theme_switch() {
        let mut c = core();
        assert_eq!(c.state_json()["theme"], "lounge");
        c.apply(Cmd::Theme { name: "neon".into() }, "console").unwrap();
        assert_eq!(c.state_json()["theme"], "neon");
        assert!(c.apply(Cmd::Theme { name: "nope".into() }, "phone").is_err());
        assert_eq!(c.theme, "neon");
    }

    #[test]
    fn favorites_and_recent() {
        let mut c = core();
        c.apply(Cmd::Favorite { song_id: "demo-1".into() }, "phone").unwrap();
        assert_eq!(c.browse(&Browse { view: "fav".into(), ..Default::default() }).len(), 1);
        c.apply(Cmd::Favorite { song_id: "demo-1".into() }, "phone").unwrap();
        assert!(c.browse(&Browse { view: "fav".into(), ..Default::default() }).is_empty());
        c.apply(Cmd::Add { song_id: "demo-0".into(), singer: "".into(), front: false }, "c").unwrap();
        let r = c.browse(&Browse { view: "recent".into(), ..Default::default() });
        assert_eq!(r[0].id, "demo-0");
        assert_eq!(c.artists()[0]["name"], "Kara 示範");
    }
}
