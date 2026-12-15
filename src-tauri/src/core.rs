//! Shared app state: library, queue, now playing, playback clock, favourites.
//! The console (Tauri) and phones (LAN server) both go through `Core::apply`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::engine::ffi::{self, EngineStatus};
use crate::library::{self, Song, SongPub};
use crate::separate::{Job, JobStatus};

pub type Shared = Arc<Mutex<Core>>;

#[derive(Clone, Debug)]
pub struct QueueItem {
    pub qid: u64,
    pub song_id: String,
    pub singer: String,
    pub from: String,
    /// Display title for a live item (empty = use what the source reports).
    pub title: String,
}

/// Queue ids for "temporary songs" that play a live source instead of a file.
pub const LIVE_AIRPLAY: &str = "live:airplay";
pub const LIVE_DEVICE: &str = "live:device";
/// A phone streaming to the laptop over Bluetooth (Windows), recorded from VB-Cable.
pub const LIVE_BLUETOOTH: &str = "live:bluetooth";

pub fn is_live(song_id: &str) -> bool {
    song_id == LIVE_AIRPLAY || song_id == LIVE_DEVICE || song_id == LIVE_BLUETOOTH
}

/// Bluetooth receive (Windows) as seen by the UI.
#[derive(Default, Clone, Serialize)]
pub struct BluetoothInfo {
    pub supported: bool,
    pub enabled: bool,
    pub error: String,
    /// Paired phones that can stream to this PC.
    pub phones: Vec<String>,
    /// The phone streaming right now.
    pub connected: Option<String>,
    /// A phone is connected but a normal song is playing.
    pub waiting: bool,
    /// VB-Cable capture endpoint Kara records from ("" = VB-Cable not installed).
    pub cable: String,
    /// Windows default output (should be "CABLE Input").
    pub default_out: String,
    /// The default output is VB-Cable, so the phone's sound reaches Kara.
    pub route_ok: bool,
    /// Result of the last connect attempt, when it failed.
    pub notice: String,
}

/// AirPlay receiver (shairport-sync) as seen by the UI.
#[derive(Default, Clone, Serialize)]
pub struct AirplayInfo {
    pub enabled: bool,
    pub running: bool,
    pub error: String,
    pub name: String,
    pub title: String,
    pub artist: String,
    /// A phone is sending audio but a normal song is playing.
    pub waiting: bool,
    #[serde(skip)]
    pub last_audio: Option<Instant>,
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
    /// Queue a "temporary song": a live source (`airplay` or `device`) instead of a file.
    AddLive {
        source: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        singer: String,
        #[serde(default)]
        front: bool,
    },
    /// Make a backing track with AI vocal removal (HTDemucs) for a library song.
    Separate { song_id: String },
    /// Turn the built-in AirPlay receiver on or off.
    Airplay { on: bool },
    /// Allow AI vocal removal to start while a song is playing.
    SepWhileSinging { on: bool },
    /// Turn Bluetooth receive (Windows) on or off.
    Bluetooth { on: bool },
    /// Pull a paired phone's audio to the PC over Bluetooth (empty name = disconnect).
    BtConnect {
        #[serde(default)]
        name: String,
    },
    /// Which audio input to use for the "external source" (Bluetooth / line-in / loopback).
    LiveDevice {
        name: String,
        #[serde(default)]
        channel: u32,
    },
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
    #[serde(default)]
    airplay: bool,
    #[serde(default)]
    live_device: Option<String>,
    #[serde(default)]
    live_channel: u32,
    #[serde(default)]
    bluetooth: bool,
    /// Let AI vocal removal run while someone is singing (off: jobs wait for a pause).
    #[serde(default)]
    sep_while_singing: bool,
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
    /// Live source currently routed into the engine ("airplay" / "device").
    pub live_source: Option<&'static str>,
    pub airplay: AirplayInfo,
    pub bluetooth: BluetoothInfo,
    /// Pending connect / disconnect for the Bluetooth thread.
    pub bluetooth_request: Option<crate::bluetooth::BtRequest>,
    pub live_device: Option<String>,
    pub live_channel: u32,
    pub jobs: Vec<Job>,
    next_job: u64,
    /// Path of the demucs command, if one was found.
    pub demucs: Option<PathBuf>,
    /// CUDA GPU demucs runs on (None = CPU).
    pub demucs_gpu: Option<String>,
    /// Start vocal-removal jobs even while a song plays (default off: they wait).
    pub sep_while_singing: bool,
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
            live_source: None,
            airplay: AirplayInfo { enabled: user.airplay, name: crate::airplay::NAME.into(), ..Default::default() },
            bluetooth: BluetoothInfo {
                supported: crate::bluetooth::SUPPORTED,
                enabled: user.bluetooth && crate::bluetooth::SUPPORTED,
                ..Default::default()
            },
            bluetooth_request: None,
            live_device: user.live_device,
            live_channel: user.live_channel,
            jobs: Vec::new(),
            next_job: 1,
            demucs: None,
            demucs_gpu: None,
            sep_while_singing: user.sep_while_singing,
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
            airplay: self.airplay.enabled,
            live_device: self.live_device.clone(),
            live_channel: self.live_channel,
            bluetooth: self.bluetooth.enabled,
            sep_while_singing: self.sep_while_singing,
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
                self.enqueue(song_id, String::new(), &singer, from, front);
            }
            Cmd::AddLive { source, title, singer, front } => {
                let id = match source.as_str() {
                    "airplay" => {
                        if !self.airplay.enabled {
                            return Err("AirPlay 接收還沒開，請在點歌台「聲音設定 → 歌庫沒有的歌」打開".into());
                        }
                        LIVE_AIRPLAY
                    }
                    "bluetooth" => {
                        if !self.bluetooth.enabled {
                            return Err("藍牙接收還沒開，請在點歌台「聲音設定 → 歌庫沒有的歌」打開".into());
                        }
                        LIVE_BLUETOOTH
                    }
                    "device" => {
                        if self.live_device.is_none() {
                            return Err("還沒選外部音源裝置，請在點歌台「聲音設定 → 歌庫沒有的歌」選一個".into());
                        }
                        LIVE_DEVICE
                    }
                    _ => return Err("沒有這種外部音源".into()),
                };
                let title = title.trim().chars().take(40).collect::<String>();
                self.enqueue(id.to_string(), title, &singer, from, front);
            }
            Cmd::Separate { song_id } => self.queue_separation(&song_id)?,
            Cmd::Airplay { on } => {
                self.airplay.enabled = on;
                if !on {
                    self.airplay.waiting = false;
                    if self.live_source == Some("airplay") {
                        self.advance();
                    }
                }
                self.save_user();
            }
            Cmd::SepWhileSinging { on } => {
                self.sep_while_singing = on;
                self.save_user();
                self.touch();
            }
            Cmd::Bluetooth { on } => {
                if on && !self.bluetooth.supported {
                    return Err("只有 Windows 能當藍牙喇叭；Mac 請用 AirPlay".into());
                }
                self.bluetooth.enabled = on;
                if on {
                    self.refresh_cable();
                }
                if !on {
                    self.bt_update(Vec::new(), None, String::new());
                }
                self.save_user();
            }
            Cmd::BtConnect { name } => {
                if !self.bluetooth.enabled {
                    return Err("藍牙接收還沒開，請在點歌台「聲音設定 → 歌庫沒有的歌」打開".into());
                }
                let name = name.trim().to_string();
                self.bluetooth.notice.clear();
                self.bluetooth_request = Some(if name.is_empty() {
                    crate::bluetooth::BtRequest::Disconnect
                } else {
                    if !self.bluetooth.phones.contains(&name) {
                        return Err("找不到這支手機，請先在 Windows 配對".into());
                    }
                    crate::bluetooth::BtRequest::Connect(name)
                });
                self.touch();
            }
            Cmd::LiveDevice { name, channel } => {
                let name = name.trim().to_string();
                self.live_device = (!name.is_empty()).then_some(name);
                self.live_channel = channel;
                self.save_user();
                // Re-open right away if a device song is playing.
                if self.live_source == Some("device") {
                    self.start_live("device");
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
                if self.now.is_some() && !self.loading && self.live_source.is_none() {
                    self.seek(0.0);
                    self.set_playing(true);
                }
            }
            Cmd::Gain { value } => {
                self.gain = value.clamp(0.0, 1.0);
                self.engine.pin_mut().set_music_gain(self.gain);
            }
            Cmd::Seek { seconds } => {
                if !self.loading && self.live_source.is_none() {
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

    fn enqueue(&mut self, song_id: String, title: String, singer: &str, from: &str, front: bool) {
        let singer = singer.trim().chars().take(16).collect::<String>();
        let item = QueueItem {
            qid: self.next_qid,
            song_id,
            singer: if singer.is_empty() { "無名歌手".into() } else { singer },
            from: from.to_string(),
            title,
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

    // ---------- live sources ----------

    fn start_live(&mut self, source: &'static str) {
        self.engine.pin_mut().close_live_device();
        self.engine.pin_mut().set_live(true);
        self.live_source = Some(source);
        if source == "device" || source == "bluetooth" {
            let name = if source == "bluetooth" {
                self.refresh_cable();
                self.bluetooth.cable.clone()
            } else {
                self.live_device.clone().unwrap_or_default()
            };
            if name.is_empty() {
                self.load_error = "藍牙的聲音要經過 VB-Cable 才能進 Kara，請先安裝 VB-Cable（見 README）".into();
                return;
            }
            // External sources always use the system API (WASAPI on Windows), even when the
            // main stream runs on ASIO.
            let api = self.engine.pin_mut().system_api().to_string();
            let dev = self.engine.pin_mut().list_devices(&api).into_iter().find(|d| d.name == name);
            let err = match dev {
                Some(d) => {
                    let ch = if source == "device" { self.live_channel } else { 0 };
                    self.engine.pin_mut().open_live_device(d.id, ch).to_string()
                }
                None => format!("找不到外部音源裝置「{name}」，請確認已接上"),
            };
            if !err.is_empty() {
                self.load_error = err;
            }
        }
    }

    fn stop_live(&mut self) {
        if self.live_source.take().is_some() {
            self.engine.pin_mut().close_live_device();
            self.engine.pin_mut().set_live(false);
        }
    }

    /// Finds VB-Cable and the Windows default output (system API device list).
    fn refresh_cable(&mut self) {
        let api = self.engine.pin_mut().system_api().to_string();
        let devs = self.engine.pin_mut().list_devices(&api);
        let cable = devs
            .iter()
            .find(|d| d.inputs > 0 && crate::bluetooth::is_cable_capture(&d.name))
            .map(|d| d.name.clone())
            .unwrap_or_default();
        let def = devs.iter().find(|d| d.default_out).map(|d| d.name.clone()).unwrap_or_default();
        if cable != self.bluetooth.cable || def != self.bluetooth.default_out {
            self.bluetooth.cable = cable;
            self.bluetooth.route_ok = crate::bluetooth::is_cable_render(&def);
            self.bluetooth.default_out = def;
            self.touch();
        }
    }

    pub fn bt_notice(&mut self, notice: String) {
        self.bluetooth.notice = notice;
        self.touch();
    }

    /// Paired phones and the one streaming now, from the Bluetooth thread.
    pub fn bt_update(&mut self, phones: Vec<String>, connected: Option<String>, error: String) {
        let was = self.bluetooth.connected.clone();
        let changed = self.bluetooth.phones != phones || self.bluetooth.connected != connected || self.bluetooth.error != error;
        self.bluetooth.phones = phones;
        self.bluetooth.connected = connected.clone();
        self.bluetooth.error = error;
        if was.is_none() && connected.is_some() {
            self.bluetooth.notice.clear();
            self.refresh_cable();
            // Nothing going on: a phone that connects just plays, like AirPlay.
            if self.now.is_none() && self.queue.is_empty() {
                self.enqueue(LIVE_BLUETOOTH.into(), String::new(), "藍牙", "bluetooth", false);
            }
        }
        if was.is_some() && connected.is_none() {
            // The phone left: end its temporary song and drop waiting ones (they would be silent).
            self.queue.retain(|q| q.song_id != LIVE_BLUETOOTH);
            if self.live_source == Some("bluetooth") {
                self.advance();
            }
        }
        let waiting = connected.is_some() && self.live_source != Some("bluetooth")
            && !self.queue.iter().any(|q| q.song_id == LIVE_BLUETOOTH);
        if changed || waiting != self.bluetooth.waiting {
            self.bluetooth.waiting = waiting;
            self.touch();
        }
    }

    /// PCM from the AirPlay receiver (interleaved stereo at `rate`).
    pub fn airplay_audio(&mut self, pcm: &[f32], rate: u32) {
        self.airplay.last_audio = Some(Instant::now());
        if self.live_source == Some("airplay") {
            self.engine.pin_mut().push_live(pcm, 2, rate);
            return;
        }
        // Nothing going on: a phone that starts AirPlay just plays.
        if self.now.is_none() && self.queue.is_empty() && self.airplay.enabled {
            self.enqueue(LIVE_AIRPLAY.into(), String::new(), "AirPlay", "airplay", false);
            self.touch();
        }
    }

    pub fn airplay_meta(&mut self, title: Option<String>, artist: Option<String>) {
        if let Some(t) = title {
            self.airplay.title = t;
        }
        if let Some(a) = artist {
            self.airplay.artist = a;
        }
        self.touch();
    }

    /// The phone stopped AirPlay: end the temporary song.
    pub fn airplay_ended(&mut self) {
        self.airplay.title.clear();
        self.airplay.artist.clear();
        self.airplay.last_audio = None;
        // Waiting AirPlay items would play silence and never end by themselves.
        self.queue.retain(|q| q.song_id != LIVE_AIRPLAY);
        if self.live_source == Some("airplay") {
            self.advance();
        }
        self.touch();
    }

    pub fn set_airplay_running(&mut self, running: bool, error: String) {
        if self.airplay.running != running || self.airplay.error != error {
            self.airplay.running = running;
            self.airplay.error = error;
            self.touch();
        }
    }

    // ---------- vocal removal jobs ----------

    fn queue_separation(&mut self, song_id: &str) -> Result<(), String> {
        let song = self.song(song_id).ok_or("找不到這首歌")?;
        if song.demo.is_some() || song.audio.is_none() {
            return Err("示範歌曲不用去人聲".into());
        }
        if song.instrumental {
            return Err("這首已經是伴奏了".into());
        }
        if self.jobs.iter().any(|j| j.song_id == song_id && matches!(j.status, JobStatus::Queued | JobStatus::Running)) {
            return Err("這首正在去人聲".into());
        }
        let job = Job {
            id: self.next_job,
            song_id: song_id.to_string(),
            title: song.title.clone(),
            audio: song.audio.clone().unwrap_or_default(),
            status: JobStatus::Queued,
            progress: 0.0,
            error: String::new(),
        };
        self.next_job += 1;
        self.jobs.push(job);
        // Keep the list short: finished jobs older than the last 10 go away.
        while self.jobs.len() > 10 {
            match self.jobs.iter().position(|j| matches!(j.status, JobStatus::Done | JobStatus::Failed)) {
                Some(i) => {
                    self.jobs.remove(i);
                }
                None => break,
            }
        }
        Ok(())
    }

    /// Next queued job, marked as running.
    /// A song (or temporary song) is playing right now.
    pub fn singing(&self) -> bool {
        self.now.is_some() && self.playing
    }

    /// Next queued job. On a laptop without a GPU separation takes minutes of CPU, so by
    /// default a new job only starts between songs; one that is already running continues
    /// at low priority.
    pub fn take_job(&mut self) -> Option<Job> {
        if !self.sep_while_singing && self.singing() {
            return None;
        }
        let j = self.jobs.iter_mut().find(|j| j.status == JobStatus::Queued)?;
        j.status = JobStatus::Running;
        let j = j.clone();
        self.touch();
        Some(j)
    }

    pub fn job_progress(&mut self, id: u64, progress: f32) {
        if let Some(j) = self.jobs.iter_mut().find(|j| j.id == id) {
            if (j.progress - progress).abs() >= 0.01 {
                j.progress = progress;
                self.touch();
            }
        }
    }

    pub fn job_done(&mut self, id: u64, result: Result<(), String>) {
        if let Some(j) = self.jobs.iter_mut().find(|j| j.id == id) {
            match result {
                Ok(()) => {
                    j.status = JobStatus::Done;
                    j.progress = 1.0;
                }
                Err(e) => {
                    j.status = JobStatus::Failed;
                    j.error = e;
                }
            }
        }
        self.rescan();
    }

    /// Scan the music folder again (after an upload or a new backing track).
    pub fn rescan(&mut self) {
        let dir = self.music_dir.clone();
        let _ = self.set_music_dir(dir);
    }

    /// Start the next queued song, or stop if the queue is empty.
    pub fn advance(&mut self) {
        self.set_playing(false);
        self.stop_live();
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
        let live = match item.song_id.as_str() {
            LIVE_AIRPLAY => Some("airplay"),
            LIVE_DEVICE => Some("device"),
            LIVE_BLUETOOTH => Some("bluetooth"),
            _ => None,
        };
        self.now = Some(item);
        if let Some(src) = live {
            self.start_live(src);
            self.seek(0.0);
            self.set_playing(true);
            self.touch();
            return;
        }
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
        let waiting = self.airplay.enabled
            && self.live_source != Some("airplay")
            && self.airplay.last_audio.map(|t| t.elapsed() < Duration::from_secs(2)).unwrap_or(false);
        if waiting != self.airplay.waiting {
            self.airplay.waiting = waiting;
            self.touch();
        }
        if self.loading || self.now.is_none() {
            st.position = 0.0;
            st.duration = 0.0;
        } else if self.live_source.is_some() {
            // A live source has no length: show how long it has been on.
            st.position = self.vpos();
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
            let song = if is_live(&q.song_id) {
                Some(self.live_public(q))
            } else {
                self.song(&q.song_id).map(|s| self.public(s))
            };
            json!({
                "qid": q.qid,
                "singer": q.singer,
                "from": q.from,
                "song": song,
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
            "live": self.live_source,
            "airplay": self.airplay,
            "bluetooth": self.bluetooth,
            "live_device": self.live_device,
            "live_channel": self.live_channel,
            "jobs": self.jobs,
            "separator": self.demucs.as_ref().map(|p| p.display().to_string()),
            "separator_gpu": self.demucs_gpu,
            "separator_threads": crate::separate::cpu_threads(),
            "sep_while_singing": self.sep_while_singing,
            "sep_waiting": !self.sep_while_singing && self.singing()
                && self.jobs.iter().any(|j| j.status == JobStatus::Queued),
            "upload_ok": self.music_dir.as_ref().map(|d| d.is_dir()).unwrap_or(false),
        })
    }

    /// What the UI shows for a temporary song.
    fn live_public(&self, q: &QueueItem) -> SongPub {
        let airplay = q.song_id == LIVE_AIRPLAY;
        let bt = q.song_id == LIVE_BLUETOOTH;
        let playing_now = self.now.as_ref().map(|n| n.qid) == Some(q.qid);
        let (title, artist) = if !q.title.is_empty() {
            (q.title.clone(), if airplay { "AirPlay".to_string() } else if bt { "藍牙".to_string() } else { "外部音源".to_string() })
        } else if airplay && playing_now && !self.airplay.title.is_empty() {
            (self.airplay.title.clone(), self.airplay.artist.clone())
        } else if airplay {
            ("AirPlay 手機播放".into(), "臨時歌曲".into())
        } else if bt {
            let phone = self.bluetooth.connected.clone().unwrap_or_else(|| "手機".into());
            (format!("{phone} 藍牙播放"), "臨時歌曲".into())
        } else {
            ("外部音源".into(), "藍牙／線路輸入".into())
        };
        SongPub {
            id: q.song_id.clone(),
            title,
            artist,
            demo: false,
            lyrics: false,
            format: "live",
            cover: false,
            video: false,
            instrumental: false,
            pitch: false,
            fav: false,
            live: true,
        }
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

    fn sine(frames: usize, rate: f32) -> Vec<f32> {
        (0..frames).flat_map(|i| {
            let v = (i as f32 * 440.0 * std::f32::consts::TAU / rate).sin() * 0.5;
            [v, v]
        }).collect()
    }

    #[test]
    fn airplay_starts_a_temporary_song_when_idle() {
        let mut c = core();
        c.airplay.enabled = true;
        c.airplay_audio(&sine(352, 44100.0), 44100);
        assert_eq!(c.now.as_ref().unwrap().song_id, LIVE_AIRPLAY);
        assert_eq!(c.live_source, Some("airplay"));
        let st = c.state_json();
        assert_eq!(st["now"]["song"]["live"], true);
        assert_eq!(st["now"]["song"]["title"], "AirPlay 手機播放");
        // 0.2 s of audio at 44.1 kHz comes out of the engine at 48 kHz with the music gain.
        c.airplay_audio(&sine(8820, 44100.0), 44100);
        let out = c.engine.pin_mut().render_offline(1024);
        let peak = out.iter().fold(0f32, |m, v| m.max(v.abs()));
        assert!((peak - 0.4).abs() < 0.03, "peak {peak}");
        // No length: never auto-advances.
        let t = c.tick();
        assert_eq!(t.duration, 0.0);
        assert!(t.live);
        assert!(c.now.is_some());
        c.airplay_meta(Some("夜車".into()), Some("某歌手".into()));
        assert_eq!(c.state_json()["now"]["song"]["title"], "夜車");
        // Seek / restart do nothing on a live source.
        c.apply(Cmd::Seek { seconds: 10.0 }, "console").unwrap();
        c.airplay_ended();
        assert!(c.now.is_none());
        assert_eq!(c.live_source, None);
        assert!(!c.engine.status().live);
    }

    #[test]
    fn bluetooth_phone_plays_when_idle_and_waits_otherwise() {
        let mut c = core();
        c.bluetooth.enabled = true;
        // Connects while idle: plays right away as a temporary song.
        c.bt_update(vec!["Kn 的 iPhone".into()], Some("Kn 的 iPhone".into()), String::new());
        assert_eq!(c.live_source, Some("bluetooth"));
        assert_eq!(c.state_json()["now"]["song"]["title"], "Kn 的 iPhone 藍牙播放");
        assert!(c.engine.status().live);
        // Disconnects: the temporary song ends.
        c.bt_update(vec!["Kn 的 iPhone".into()], None, String::new());
        assert_eq!(c.live_source, None);
        assert!(c.now.is_none());
        // Connects while a song plays: waits, can be queued, and leaves with the phone.
        c.apply(Cmd::Add { song_id: "demo-0".into(), singer: "A".into(), front: false }, "c").unwrap();
        c.bt_update(vec!["P".into()], Some("P".into()), String::new());
        assert!(c.bluetooth.waiting);
        c.apply(Cmd::AddLive { source: "bluetooth".into(), title: "".into(), singer: "B".into(), front: true }, "phone").unwrap();
        c.bt_update(vec!["P".into()], Some("P".into()), String::new());
        assert!(!c.bluetooth.waiting);
        c.bt_update(vec!["P".into()], None, String::new());
        assert!(c.queue.is_empty());
        assert_eq!(c.now.as_ref().unwrap().song_id, "demo-0");
        // Connect requests go to the Bluetooth thread; unknown phones are refused.
        c.bt_update(vec!["P".into()], None, String::new());
        c.apply(Cmd::BtConnect { name: "P".into() }, "phone").unwrap();
        assert_eq!(c.bluetooth_request, Some(crate::bluetooth::BtRequest::Connect("P".into())));
        assert!(c.apply(Cmd::BtConnect { name: "Q".into() }, "phone").is_err());
        c.apply(Cmd::BtConnect { name: "".into() }, "phone").unwrap();
        assert_eq!(c.bluetooth_request, Some(crate::bluetooth::BtRequest::Disconnect));
        // Turned off: queuing a Bluetooth song is refused.
        c.apply(Cmd::Bluetooth { on: false }, "c").unwrap();
        assert!(c.apply(Cmd::AddLive { source: "bluetooth".into(), title: "".into(), singer: "".into(), front: false }, "c").is_err());
    }

    #[test]
    fn vocal_removal_waits_while_singing() {
        let mut c = core();
        c.jobs.push(Job {
            id: 7, song_id: "s".into(), title: "T".into(), audio: PathBuf::from("/x.mp3"),
            status: JobStatus::Queued, progress: 0.0, error: String::new(),
        });
        c.apply(Cmd::Add { song_id: "demo-0".into(), singer: "A".into(), front: false }, "c").unwrap();
        assert!(c.singing());
        assert!(c.take_job().is_none());
        assert_eq!(c.state_json()["sep_waiting"], true);
        // Paused counts as a break.
        c.apply(Cmd::Toggle, "c").unwrap();
        assert!(!c.singing());
        assert_eq!(c.take_job().map(|j| j.id), Some(7));
        // Or allowed explicitly.
        c.jobs[0].status = JobStatus::Queued;
        c.apply(Cmd::Toggle, "c").unwrap();
        c.apply(Cmd::SepWhileSinging { on: true }, "c").unwrap();
        assert_eq!(c.take_job().map(|j| j.id), Some(7));
    }

    #[test]
    fn airplay_waits_while_a_song_plays() {
        let mut c = core();
        c.airplay.enabled = true;
        c.apply(Cmd::Add { song_id: "demo-0".into(), singer: "A".into(), front: false }, "c").unwrap();
        c.airplay_audio(&sine(352, 44100.0), 44100);
        c.tick();
        assert!(c.airplay.waiting);
        assert_eq!(c.now.as_ref().unwrap().song_id, "demo-0");
        assert_eq!(c.state_json()["airplay"]["waiting"], true);
        // Queue it in front, skip: the temporary song plays and the demo stops.
        c.apply(Cmd::AddLive { source: "airplay".into(), title: "".into(), singer: "B".into(), front: true }, "phone").unwrap();
        c.apply(Cmd::Skip, "phone").unwrap();
        assert_eq!(c.live_source, Some("airplay"));
        c.tick();
        assert!(!c.airplay.waiting);
        c.apply(Cmd::Skip, "phone").unwrap();
        assert_eq!(c.live_source, None);
        // Queued behind a song, then the phone stops: the waiting item goes away.
        c.apply(Cmd::Add { song_id: "demo-0".into(), singer: "A".into(), front: false }, "c").unwrap();
        c.apply(Cmd::AddLive { source: "airplay".into(), title: "".into(), singer: "B".into(), front: false }, "phone").unwrap();
        assert_eq!(c.queue.len(), 1);
        c.airplay_ended();
        assert!(c.queue.is_empty());
        assert_eq!(c.now.as_ref().unwrap().song_id, "demo-0");
    }

    #[test]
    fn live_needs_a_source() {
        let mut c = core();
        assert!(c.apply(Cmd::AddLive { source: "airplay".into(), title: "".into(), singer: "".into(), front: false }, "p").is_err());
        assert!(c.apply(Cmd::AddLive { source: "device".into(), title: "".into(), singer: "".into(), front: false }, "p").is_err());
        assert!(c.apply(Cmd::AddLive { source: "x".into(), title: "".into(), singer: "".into(), front: false }, "p").is_err());
        // A device that is not there: the item still plays (silent) and says why.
        c.apply(Cmd::LiveDevice { name: "不存在的裝置".into(), channel: 0 }, "console").unwrap();
        c.apply(Cmd::AddLive { source: "device".into(), title: "手機藍牙".into(), singer: "".into(), front: false }, "p").unwrap();
        assert_eq!(c.live_source, Some("device"));
        assert!(c.load_error.contains("不存在的裝置"), "{}", c.load_error);
        assert_eq!(c.state_json()["now"]["song"]["title"], "手機藍牙");
    }

    #[test]
    fn live_buffer_tracks_a_slightly_fast_sender() {
        let mut c = core();
        c.airplay.enabled = true;
        c.apply(Cmd::Airplay { on: true }, "console").unwrap();
        c.apply(Cmd::AddLive { source: "airplay".into(), title: "".into(), singer: "".into(), front: false }, "p").unwrap();
        // Sender clock 0.3 % fast: 442.3 frames per 10 ms instead of 441.
        let chunk = sine(442, 44100.0);
        for i in 0..1000 {
            c.airplay_audio(&chunk, 44100);
            c.engine.pin_mut().render_offline(480);
            if i > 300 {
                let st = c.engine.status();
                assert!(st.live_fill_ms < 200.0, "fill {} at {i}", st.live_fill_ms);
            }
        }
        assert!(c.engine.status().live_underruns <= 1);
    }

    #[test]
    fn separation_rules() {
        let mut c = core();
        assert!(c.apply(Cmd::Separate { song_id: "demo-0".into() }, "p").is_err());
        c.library.push(library::Song {
            id: "f".into(), title: "f".into(), artist: String::new(), audio: Some("/x.mp3".into()), demo: None,
            lyrics: library::Lyrics::None, cover: None, video: None, video_gap: 0.0, instrumental: false, pitch: false, added: 0,
        });
        c.apply(Cmd::Separate { song_id: "f".into() }, "p").unwrap();
        assert!(c.apply(Cmd::Separate { song_id: "f".into() }, "p").is_err());
        let j = c.take_job().unwrap();
        assert_eq!(c.state_json()["jobs"][0]["status"], "running");
        c.job_done(j.id, Err("x".into()));
        assert_eq!(c.jobs[0].status, JobStatus::Failed);
        assert!(c.take_job().is_none());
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
