//! Song library: UltraStar song packs (preferred, they carry pitch), plain audio files
//! with a same-name .lrc, and two synthesised demo songs.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::separate::BACKING_SUFFIX;
use crate::media::{has_ext, AUDIO_EXT, IMAGE_EXT, LIST_EXT, VIDEO_EXT};

#[derive(Clone, Debug)]
pub enum Lyrics {
    None,
    Lrc(PathBuf),
    UltraStar(PathBuf),
    Text(String),
}

#[derive(Clone, Debug)]
pub struct Song {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub audio: Option<PathBuf>,
    pub demo: Option<u32>,
    pub lyrics: Lyrics,
    pub cover: Option<PathBuf>,
    pub video: Option<PathBuf>,
    pub video_gap: f64,
    /// The audio that plays is a backing track (no lead vocal).
    pub instrumental: bool,
    /// Lyrics carry note pitches (UltraStar), usable for scoring later.
    pub pitch: bool,
    pub added: u64,
}

#[derive(Serialize, Clone, Debug)]
pub struct SongPub {
    pub rank:String,
    pub rank_info:String,
    pub language: &'static str,
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artist_names: Vec<String>,
    pub demo: bool,
    pub lyrics: bool,
    pub format: &'static str,
    pub cover: bool,
    pub video: bool,
    pub instrumental: bool,
    pub pitch: bool,
    pub fav: bool,
    /// A "temporary song" that plays a live source (AirPlay / Bluetooth / line-in).
    pub live: bool,
}

impl Song {
    pub fn language(&self) -> &'static str {
        if !self.id.starts_with('k') { return ""; }
        let Some(name) = self.audio.as_deref().and_then(Path::file_name).and_then(|n| n.to_str()) else { return ""; };
        if name.contains("-粤语") || name.contains("-粵語") { "粵語" }
        else if name.contains("-国语") || name.contains("-國語") { "國語" }
        else { "" }
    }

    pub fn public(&self, fav: bool) -> SongPub {
        SongPub {
            rank:String::new(),rank_info:String::new(),language: self.language(),
            id: self.id.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            artist_names: Vec::new(),
            demo: self.demo.is_some(),
            lyrics: !matches!(self.lyrics, Lyrics::None),
            format: match self.lyrics {
                Lyrics::UltraStar(_) => "ultrastar",
                Lyrics::Lrc(_) => "lrc",
                Lyrics::Text(_) => "lrc",
                Lyrics::None => "none",
            },
            cover: self.cover.is_some(),
            video: self.video.is_some(),
            instrumental: self.instrumental,
            pitch: self.pitch,
            fav,
            live: false,
        }
    }

    /// Lyrics as (enhanced) LRC text, which is what the TV understands.
    pub fn lyrics_lrc(&self) -> String {
        match &self.lyrics {
            Lyrics::None => String::new(),
            Lyrics::Text(t) => t.clone(),
            Lyrics::Lrc(p) => read_text(p).unwrap_or_default(),
            Lyrics::UltraStar(p) => read_text(p).map(|t| ultrastar_to_lrc(&parse_ultrastar(&t))).unwrap_or_default(),
        }
    }
}

// ---------- scanning ----------

pub fn scan(dir: &Path) -> Vec<Song> {
    let mut files = Vec::new();
    let mut videos = HashMap::new();
    walk(dir, 0, &mut files, &mut videos);
    // Optional one-time title corrections, keyed by exact filename. Never rename downloads.
    let corrections = std::fs::read_to_string(dir.join("Kara-titles.tsv")).unwrap_or_default();
    let titles: HashMap<_,_> = corrections.lines().filter_map(|l| l.split_once('\t')).collect();
    files.sort();
    let mut songs = Vec::new();
    let mut used: HashSet<PathBuf> = HashSet::new();

    // 1. UltraStar song packs
    for f in files.iter().filter(|f| has_ext(f, &["txt"])) {
        let Some(text) = read_text(f) else { continue };
        if !text.contains("#TITLE") {
            continue;
        }
        let us = parse_ultrastar(&text);
        let folder = f.parent().unwrap_or(dir);
        let resolve = |name: &Option<String>| {
            name.as_ref().map(|n| folder.join(n)).filter(|p| p.is_file())
        };
        let main = resolve(&us.audio);
        let backing = resolve(&us.instrumental).or_else(|| main.as_deref().and_then(paired_backing));
        let Some(play) = backing.clone().or(main.clone()) else { continue };
        for p in [&main, &backing].into_iter().flatten() {
            used.insert(p.clone());
        }
        let video = resolve(&us.video);
        if let Some(v) = &video {
            used.insert(v.clone());
        }
        let cover = resolve(&us.cover).or_else(|| folder_image(folder, None));
        songs.push(Song {
            id: format!("u{:015x}", fnv(&f.to_string_lossy()) >> 4),
            title: us.title.clone().unwrap_or_else(|| stem(f)),
            artist: us.artist.clone().unwrap_or_default(),
            instrumental: backing.is_some() || looks_instrumental(&play),
            audio: Some(play),
            demo: None,
            lyrics: Lyrics::UltraStar(f.clone()),
            cover,
            video,
            video_gap: us.video_gap,
            pitch: us.lines.iter().any(|l| l.iter().any(|n| n.kind != 'F')),
            added: mtime(f),
        });
    }

    // Standalone karaoke videos have their own audio and normally burnt-in lyrics.
    for f in files.iter().filter(|f| has_ext(f, crate::ktv::EXT)) {
        if used.contains(f) { continue; }
        let Some(&added) = videos.get(f) else { continue };
        let (artist, mut title) = crate::ktv::tags(&stem(f));
        if let Some(name) = f.file_name().and_then(|n| n.to_str()).and_then(|n| titles.get(n)) {
            title = name.to_string();
        }
        songs.push(Song {
            id: format!("k{:015x}", fnv(&f.to_string_lossy()) >> 4),
            title, artist, audio: Some(f.clone()), demo: None, lyrics: Lyrics::None,
            cover: None, video: Some(f.clone()), video_gap: 0.0, instrumental: false,
            pitch: false, added,
        });
    }

    // 2. Plain audio files with an optional same-name .lrc / cover / video
    for f in files.iter().filter(|f| has_ext(f, LIST_EXT)) {
        if used.contains(f) || is_paired_backing(f) {
            continue;
        }
        let backing = paired_backing(f);
        let st = stem(f);
        let folder = f.parent().unwrap_or(dir);
        let lrc = f.with_extension("lrc");
        let lrc = lrc.is_file().then_some(lrc);
        let (mut artist, mut title) = match st.split_once(" - ") {
            Some((a, t)) => (a.trim().to_string(), t.trim().to_string()),
            None => (String::new(), st.clone()),
        };
        if let Some(text) = lrc.as_ref().and_then(|l| read_text(l)) {
            if let Some(t) = lrc_tag(&text, "ti") {
                title = t;
            }
            if let Some(a) = lrc_tag(&text, "ar") {
                artist = a;
            }
        }
        let video = VIDEO_EXT.iter().map(|e| f.with_extension(e)).find(|p| p.is_file());
        songs.push(Song {
            id: format!("f{:015x}", fnv(&f.to_string_lossy()) >> 4),
            title,
            artist,
            instrumental: backing.is_some() || looks_instrumental(f),
            audio: Some(backing.unwrap_or_else(|| f.clone())),
            demo: None,
            lyrics: lrc.map(Lyrics::Lrc).unwrap_or(Lyrics::None),
            cover: folder_image(folder, Some(&st)),
            video,
            video_gap: 0.0,
            pitch: false,
            added: mtime(f),
        });
    }
    songs
}

/// `<name> (伴奏).<ext>` next to `<name>.<ext>`: the AI backing track of that song.
pub fn paired_backing(audio: &Path) -> Option<PathBuf> {
    let st = stem(audio);
    LIST_EXT
        .iter()
        .map(|e| audio.with_file_name(format!("{st}{BACKING_SUFFIX}.{e}")))
        .find(|p| p.is_file())
}

fn is_paired_backing(f: &Path) -> bool {
    let st = stem(f);
    let Some(orig) = st.strip_suffix(BACKING_SUFFIX) else { return false };
    AUDIO_EXT.iter().any(|e| f.with_file_name(format!("{orig}.{e}")).is_file())
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>, videos: &mut HashMap<PathBuf,u64>) {
    if depth > 4 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    // Windows exposes size and timestamps with the directory entry. Snapshot
    // transfer markers in the same pass instead of opening each file 3 times.
    let mut pending = HashSet::new();
    let mut candidates = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') { continue; }
        if let Some(file) = name.strip_suffix(".BaiduPCS-Go-downloading") {
            pending.insert(dir.join(file));
            continue;
        }
        let p = e.path();
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            walk(&p, depth + 1, out, videos);
        } else if has_ext(&p, crate::ktv::EXT) {
            let Ok(m) = e.metadata() else { continue };
            if m.len() == 0 { continue; }
            let added = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs()).unwrap_or(0);
            candidates.push((p, added));
        } else if has_ext(&p, AUDIO_EXT) || has_ext(&p, &["txt"]) {
            out.push(p);
        }
    }
    for (path, added) in candidates {
        if !pending.contains(&path) {
            videos.insert(path.clone(), added);
            out.push(path);
        }
    }
}

fn folder_image(folder: &Path, stem_name: Option<&str>) -> Option<PathBuf> {
    if let Some(s) = stem_name {
        for e in IMAGE_EXT {
            let p = folder.join(format!("{s}.{e}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    for n in ["cover", "folder", "Cover", "Folder"] {
        for e in IMAGE_EXT {
            let p = folder.join(format!("{n}.{e}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn looks_instrumental(p: &Path) -> bool {
    let s = stem(p).to_lowercase();
    ["伴奏", "instrumental", "karaoke", "off vocal", "inst"].iter().any(|k| s.contains(k))
}

fn stem(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

fn mtime(p: &Path) -> u64 {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn read_text(p: &Path) -> Option<String> {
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

pub fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

// ---------- UltraStar ----------

#[derive(Debug, Clone, PartialEq)]
pub struct UsNote {
    pub kind: char, // ':' normal, '*' golden, 'F' freestyle, 'R' rap, 'G' golden rap
    pub t: f64,
    pub end: f64,
    pub pitch: i32, // MIDI - 60
    pub text: String,
}

#[derive(Debug, Default)]
pub struct UltraStar {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub audio: Option<String>,
    pub instrumental: Option<String>,
    pub video: Option<String>,
    pub cover: Option<String>,
    pub video_gap: f64,
    pub lines: Vec<Vec<UsNote>>,
}

fn num(s: &str) -> Option<f64> {
    s.trim().replace(',', ".").parse().ok()
}

/// Parses the public UltraStar TXT format (header tags + note lines).
pub fn parse_ultrastar(text: &str) -> UltraStar {
    let mut us = UltraStar::default();
    let mut bpm = 0.0;
    let mut gap_ms = 0.0;
    let mut relative = false;
    let mut line_base = 0.0; // RELATIVE mode offset in beats
    let mut cur: Vec<UsNote> = Vec::new();
    let mut in_p2 = false;

    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        if let Some(h) = line.strip_prefix('#') {
            let Some((k, v)) = h.split_once(':') else { continue };
            let v = v.trim().to_string();
            match k.trim().to_ascii_uppercase().as_str() {
                "TITLE" => us.title = Some(v),
                "ARTIST" => us.artist = Some(v),
                "MP3" => {
                    if us.audio.is_none() {
                        us.audio = Some(v)
                    }
                }
                "AUDIO" => us.audio = Some(v),
                "INSTRUMENTAL" => us.instrumental = Some(v),
                "VIDEO" => us.video = Some(v),
                "COVER" => us.cover = Some(v),
                "VIDEOGAP" => us.video_gap = num(&v).unwrap_or(0.0),
                "BPM" => bpm = num(&v).unwrap_or(0.0),
                "GAP" => gap_ms = num(&v).unwrap_or(0.0),
                "RELATIVE" => relative = v.eq_ignore_ascii_case("yes"),
                _ => {}
            }
            continue;
        }
        if bpm <= 0.0 {
            continue;
        }
        let beat = 60.0 / bpm / 4.0;
        let to_s = |b: f64| gap_ms / 1000.0 + b * beat;
        let mut chars = line.chars();
        let Some(kind) = chars.next() else { continue };
        let rest = chars.as_str();
        match kind {
            'E' => break,
            'P' => {
                // Duets: keep the first singer only.
                in_p2 = rest.trim() != "1";
            }
            '-' => {
                if in_p2 {
                    continue;
                }
                if !cur.is_empty() {
                    us.lines.push(std::mem::take(&mut cur));
                }
                if relative {
                    let nums: Vec<f64> = rest.split_whitespace().filter_map(num).collect();
                    line_base += nums.get(1).or(nums.first()).copied().unwrap_or(0.0);
                }
            }
            ':' | '*' | 'F' | 'R' | 'G' => {
                if in_p2 {
                    continue;
                }
                // ": start length pitch text" — the text keeps its own spaces.
                let mut it = rest.trim_start().splitn(4, ' ');
                let (Some(a), Some(b), Some(c)) = (it.next(), it.next(), it.next()) else { continue };
                let (Some(start), Some(len), Some(pitch)) = (num(a), num(b), num(c)) else { continue };
                let text = it.next().unwrap_or("").to_string();
                let start = start + line_base;
                cur.push(UsNote {
                    kind,
                    t: to_s(start),
                    end: to_s(start + len.max(0.0)),
                    pitch: pitch as i32,
                    text,
                });
            }
            _ => {}
        }
    }
    if !cur.is_empty() {
        us.lines.push(cur);
    }
    us
}

fn ts(t: f64) -> String {
    let t = t.max(0.0);
    let m = (t / 60.0).floor() as u32;
    let s = t - m as f64 * 60.0;
    format!("{m:02}:{s:05.2}")
}

/// Converts UltraStar notes to word-level LRC. "~" continues the previous syllable.
pub fn ultrastar_to_lrc(us: &UltraStar) -> String {
    let mut out = String::new();
    if let Some(t) = &us.title {
        out.push_str(&format!("[ti:{t}]\n"));
    }
    if let Some(a) = &us.artist {
        out.push_str(&format!("[ar:{a}]\n"));
    }
    for line in &us.lines {
        let Some(first) = line.first() else { continue };
        out.push_str(&format!("[{}]", ts(first.t)));
        let mut last_end = first.t;
        let mut i = 0;
        while i < line.len() {
            let n = &line[i];
            if i > 0 && n.t > last_end + 0.02 {
                // silent gap: an empty segment ends the previous syllable on time
                out.push_str(&format!("<{}>", ts(last_end)));
            }
            let mut end = n.end;
            let mut j = i + 1;
            while j < line.len() && line[j].text.trim() == "~" {
                end = line[j].end;
                j += 1;
            }
            let text = n.text.replace('~', "");
            out.push_str(&format!("<{}>{}", ts(n.t), text));
            last_end = end;
            i = j;
        }
        out.push_str(&format!("<{}>\n", ts(last_end)));
    }
    out
}

// ---------- demo songs ----------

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

pub fn demo_songs() -> Vec<Song> {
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
    let demo = |id: &str, title: &str, v: u32, lrc: String| Song {
        id: id.into(),
        title: title.into(),
        artist: "Kara 示範".into(),
        audio: None,
        demo: Some(v),
        lyrics: Lyrics::Text(lrc),
        cover: None,
        video: None,
        video_gap: 0.0,
        instrumental: true,
        pitch: false,
        added: 0,
    };
    vec![demo("demo-0", "夜車", 0, a), demo("demo-1", "晴天備忘錄", 1, b)]
}

#[cfg(test)]
mod tests {
    use super::*;

    const US: &str = "#TITLE:測試歌\n#ARTIST:某人\n#MP3:song.mp3\n#BPM:300\n#GAP:1000\n\
: 0 4 0 你\n: 4 4 2 好\n: 8 4 2 ~\n- 14\n* 16 4 5 世\nF 20 4 0 界\nE\n";

    #[test]
    fn backing_track_pairs_with_original() {
        let dir = std::env::temp_dir().join(format!("kara-pair-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("歌手 - 歌名.mp3"), b"x").unwrap();
        std::fs::write(dir.join("歌手 - 歌名 (伴奏).wav"), b"x").unwrap();
        std::fs::write(dir.join("另一首.mp3"), b"x").unwrap();
        let songs = scan(&dir);
        assert_eq!(songs.len(), 2, "{songs:?}");
        let s = songs.iter().find(|s| s.title == "歌名").unwrap();
        assert!(s.instrumental);
        assert!(s.audio.as_ref().unwrap().ends_with("歌手 - 歌名 (伴奏).wav"));
        // The id comes from the original file, so it stays the same after vocal removal.
        let before = format!("f{:015x}", fnv(&dir.join("歌手 - 歌名.mp3").to_string_lossy()) >> 4);
        assert_eq!(s.id, before);
        assert!(!songs.iter().find(|s| s.title == "另一首").unwrap().instrumental);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ultrastar_parse() {
        let us = parse_ultrastar(US);
        assert_eq!(us.title.as_deref(), Some("測試歌"));
        assert_eq!(us.audio.as_deref(), Some("song.mp3"));
        assert_eq!(us.lines.len(), 2);
        // 300 BPM -> 0.05 s per beat, GAP 1 s
        assert!((us.lines[0][1].t - 1.2).abs() < 1e-9);
        assert_eq!(us.lines[1][0].kind, '*');
        assert_eq!(us.lines[1][0].pitch, 5);
    }

    #[test]
    fn ultrastar_to_word_lrc() {
        let l = ultrastar_to_lrc(&parse_ultrastar(US));
        assert!(l.contains("[ti:測試歌]"));
        // "好" is held through the "~" note: next tag is the line end at 1.6 s
        assert!(l.contains("[00:01.00]<00:01.00>你<00:01.20>好<00:01.60>\n"), "{l}");
        assert!(l.contains("[00:01.80]<00:01.80>世<00:02.00>界<00:02.20>"), "{l}");
    }

    #[test]
    fn relative_mode() {
        let us = parse_ultrastar("#TITLE:x\n#BPM:300\n#RELATIVE:YES\n: 0 2 0 a\n- 4 4\n: 0 2 0 b\n");
        assert!((us.lines[1][0].t - 0.2).abs() < 1e-9);
    }
}
