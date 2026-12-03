//! AI vocal removal with HTDemucs, run as an external command (`demucs`), one song at a time.
//!
//! The song is decoded here (so any format the library plays works) and handed to demucs
//! as a 16-bit WAV. The backing track lands next to the original as `<name> (伴奏).wav`,
//! which the library scanner pairs with the original song.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde::Serialize;

use crate::core::Shared;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Queued,
    Running,
    Done,
    Failed,
}

#[derive(Clone, Debug, Serialize)]
pub struct Job {
    pub id: u64,
    pub song_id: String,
    pub title: String,
    #[serde(skip)]
    pub audio: PathBuf,
    pub status: JobStatus,
    pub progress: f32,
    pub error: String,
}

/// Suffix of a backing track that belongs to the song with the same name.
pub const BACKING_SUFFIX: &str = " (伴奏)";

pub fn backing_path(audio: &Path) -> PathBuf {
    let stem = audio.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    audio.with_file_name(format!("{stem}{BACKING_SUFFIX}.wav"))
}

/// Folders where Homebrew, pip and the suggested venv put commands. A macOS app started
/// from Finder does not get the shell's PATH, so these are searched too.
fn extra_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(h) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from) {
        v.push(h.join("kara-demucs").join("bin"));
        v.push(h.join("kara-demucs").join("Scripts"));
        v.push(h.join(".local").join("bin"));
    }
    v.push("/opt/homebrew/bin".into());
    v.push("/usr/local/bin".into());
    v
}

/// Finds a command in PATH or the usual install folders.
pub fn find_command(name: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .chain(extra_dirs())
        .map(|d| d.join(&exe))
        .find(|p| p.is_file())
}

pub fn find_demucs() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("KARA_DEMUCS").map(PathBuf::from) {
        return p.is_file().then_some(p);
    }
    find_command("demucs")
}

/// PATH for child processes: the app's own PATH plus the usual install folders.
pub fn child_path() -> std::ffi::OsString {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::join_paths(std::env::split_paths(&path).chain(extra_dirs())).unwrap_or(path)
}

/// Background worker: picks queued jobs from the core one by one.
pub fn spawn(core: Shared) {
    std::thread::spawn(move || {
        let mut n = 0u32;
        loop {
            // Look for demucs again now and then, so installing it needs no restart.
            if n % 20 == 0 {
                let found = find_demucs();
                let mut c = core.lock().unwrap();
                if c.demucs != found {
                    c.demucs = found;
                    c.touch();
                }
            }
            n = n.wrapping_add(1);
            let job = core.lock().unwrap().take_job();
            let Some(job) = job else {
                std::thread::sleep(Duration::from_millis(500));
                continue;
            };
            let core2 = core.clone();
            let id = job.id;
            let result = match find_demucs() {
                Some(d) => run(&job, &d, &move |p| core2.lock().unwrap().job_progress(id, p)),
                None => Err("沒找到 demucs。請照 README「AI 去人聲」一節安裝（約 10 分鐘），裝好後再按一次去人聲。".into()),
            };
            if let Err(e) = &result {
                eprintln!("[kara] 去人聲失敗（{}）：{e}", job.title);
            }
            core.lock().unwrap().job_done(job.id, result);
        }
    });
}

fn run(job: &Job, demucs: &Path, progress: &dyn Fn(f32)) -> Result<(), String> {
    let work = std::env::temp_dir().join(format!("kara-demucs-{}-{}", std::process::id(), job.id));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| format!("建立暫存資料夾失敗：{e}"))?;
    let result = (|| {
        let pcm = crate::media::decode(&job.audio, &|| false)?;
        let input = work.join("song.wav");
        write_wav16(&input, &pcm.data, pcm.channels, pcm.rate).map_err(|e| format!("寫暫存檔失敗：{e}"))?;
        progress(0.02);
        let mut child = Command::new(demucs)
            .args(["-n", "htdemucs", "--two-stems", "vocals", "--shifts", "0", "--segment", "7", "-o"])
            .arg(&work)
            .arg(&input)
            .env("PATH", child_path())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("無法執行 demucs（{}）：{e}", demucs.display()))?;
        // demucs prints a tqdm bar on stderr: "...  42%|████      | ...", separated by \r.
        let mut tail = String::new();
        if let Some(mut err) = child.stderr.take() {
            let mut buf = [0u8; 4096];
            let mut line = Vec::new();
            while let Ok(k) = err.read(&mut buf) {
                if k == 0 {
                    break;
                }
                for &b in &buf[..k] {
                    if b == b'\r' || b == b'\n' {
                        let l = String::from_utf8_lossy(&line).to_string();
                        if let Some(p) = parse_percent(&l) {
                            progress(0.02 + 0.96 * p);
                        } else if !l.trim().is_empty() {
                            tail = l;
                        }
                        line.clear();
                    } else {
                        line.push(b);
                    }
                }
            }
        }
        let status = child.wait().map_err(|e| e.to_string())?;
        if !status.success() {
            return Err(format!("demucs 結束時出錯：{}", tail.trim()));
        }
        let out = work.join("htdemucs").join("song").join("no_vocals.wav");
        if !out.is_file() {
            return Err("demucs 沒有產生伴奏檔".into());
        }
        let dest = backing_path(&job.audio);
        std::fs::copy(&out, &dest).map_err(|e| format!("存伴奏失敗（{}）：{e}", dest.display()))?;
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&work);
    result
}

/// "  42%|████" → 0.42
pub fn parse_percent(line: &str) -> Option<f32> {
    let i = line.find("%|")?;
    let digits: String = line[..i].chars().rev().take_while(|c| c.is_ascii_digit()).collect();
    let v: f32 = digits.chars().rev().collect::<String>().parse().ok()?;
    Some((v / 100.0).clamp(0.0, 1.0))
}

pub fn write_wav16(path: &Path, data: &[f32], channels: u32, rate: u32) -> std::io::Result<()> {
    let bytes = (data.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&(channels as u16).to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * channels * 2).to_le_bytes());
    out.extend_from_slice(&((channels * 2) as u16).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&bytes.to_le_bytes());
    for &s in data {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent() {
        assert_eq!(parse_percent(" 42%|████      | 73.7/175.5 [00:10<00:14]"), Some(0.42));
        assert_eq!(parse_percent("100%|██████████|"), Some(1.0));
        assert_eq!(parse_percent("Separating track song.wav"), None);
    }

    #[test]
    fn wav_roundtrip_decodes() {
        let dir = std::env::temp_dir().join(format!("kara-wav-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("t.wav");
        let data: Vec<f32> = (0..4410).flat_map(|i| [(i as f32 / 100.0).sin() * 0.5, 0.0]).collect();
        write_wav16(&p, &data, 2, 44100).unwrap();
        let pcm = crate::media::decode(&p, &|| false).unwrap();
        assert_eq!(pcm.channels, 2);
        assert_eq!(pcm.rate, 44100);
        assert_eq!(pcm.data.len(), data.len());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stand-in for demucs that checks the arguments and writes the stems where demucs would.
    #[cfg(unix)]
    #[test]
    fn runs_demucs_and_stores_backing() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("kara-sep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("demucs");
        let script = [
            "#!/bin/sh",
            "[ \"$1 $2 $3 $4\" = \"-n htdemucs --two-stems vocals\" ] || { echo \"bad args $*\" >&2; exit 2; }",
            "for a; do o=$prev; prev=$a; done",
            "mkdir -p \"$o/htdemucs/song\"",
            "printf ' 50%%|#####     |\\r100%%|##########|\\n' >&2",
            "cp \"$prev\" \"$o/htdemucs/song/no_vocals.wav\"",
        ];
        std::fs::write(&fake, script.join("\n")).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let song = dir.join("A - B.wav");
        write_wav16(&song, &[0.1, 0.1, 0.2, 0.2], 2, 44100).unwrap();
        let job = Job { id: 1, song_id: "x".into(), title: "B".into(), audio: song.clone(), status: JobStatus::Running, progress: 0.0, error: String::new() };
        let seen = std::sync::Mutex::new(Vec::new());
        run(&job, &fake, &|p| seen.lock().unwrap().push(p)).unwrap();
        assert!(dir.join("A - B (伴奏).wav").is_file());
        let seen = seen.into_inner().unwrap();
        assert!(seen.iter().any(|p| (*p - 0.5).abs() < 0.03), "{seen:?}");
        // A failing demucs reports its last message.
        std::fs::write(&fake, "#!/bin/sh
echo 'RuntimeError: out of memory' >&2
exit 1
").unwrap();
        let e = run(&job, &fake, &|_| {}).unwrap_err();
        assert!(e.contains("out of memory"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn backing_name() {
        assert_eq!(backing_path(Path::new("/m/A - B.mp3")), PathBuf::from("/m/A - B (伴奏).wav"));
    }
}
