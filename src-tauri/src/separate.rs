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

/// Keeps a console window from popping up (on the TV too) for each child process on Windows.
pub fn no_window(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// CPU threads demucs may use. Half the logical cores (a 4-core / 8-thread 10th-gen i5 gets 4),
/// so the audio callback, the UI and the phone server always have cores left.
pub fn cpu_threads() -> usize {
    if let Some(n) = std::env::var("KARA_DEMUCS_THREADS").ok().and_then(|v| v.parse::<usize>().ok()) {
        return n.max(1);
    }
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    (n / 2).max(1)
}

/// Runs a heavy child process below normal priority, so it only gets the CPU the
/// realtime audio and the UI leave over.
fn low_priority(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
        cmd.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
    }
    cmd
}

/// The Python next to the demucs command (same venv), used to ask PyTorch about the GPU.
fn venv_python(demucs: &Path) -> Option<PathBuf> {
    let dir = demucs.parent()?;
    ["python.exe", "python3", "python"].iter().map(|n| dir.join(n)).find(|p| p.is_file())
}

/// Name of the CUDA GPU PyTorch can use (e.g. "NVIDIA GeForce RTX 4060 Laptop GPU"), if any.
/// Takes a few seconds (imports torch), so it only runs when demucs is (re)found.
pub fn probe_gpu(demucs: &Path) -> Option<String> {
    if let Ok(v) = std::env::var("KARA_DEMUCS_DEVICE") {
        if v == "cpu" {
            return None;
        }
    }
    let py = venv_python(demucs)?;
    let out = no_window(Command::new(py).args([
        "-c",
        "import torch\nprint(torch.cuda.get_device_name(0) if torch.cuda.is_available() else '')",
    ]))
    .env("PATH", child_path())
    .stderr(Stdio::null())
    .output()
    .ok()?;
    let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !name.is_empty()).then_some(name)
}

/// Model and device for a run. Without a GPU (the usual case: a laptop with integrated
/// graphics) the single HTDemucs model; it runs in about 1–2 GB of RAM with 7 s segments.
/// On a CUDA GPU the fine-tuned HTDemucs (a bag of 4 models, cleaner, about 4x the work).
pub fn model_for(gpu: bool) -> (String, usize) {
    if let Ok(m) = std::env::var("KARA_DEMUCS_MODEL") {
        let bars = if m.ends_with("_ft") { 4 } else { 1 };
        return (m, bars);
    }
    if gpu {
        ("htdemucs_ft".into(), 4)
    } else {
        ("htdemucs".into(), 1)
    }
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
                let changed = core.lock().unwrap().demucs != found;
                if changed {
                    let gpu = found.as_deref().and_then(probe_gpu);
                    let mut c = core.lock().unwrap();
                    c.demucs = found;
                    c.demucs_gpu = gpu;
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
            let gpu = core.lock().unwrap().demucs_gpu.is_some();
            let result = match find_demucs() {
                Some(d) => run(&job, &d, gpu, &move |p| core2.lock().unwrap().job_progress(id, p)),
                None => Err("沒找到 demucs。請照 README「AI 去人聲」一節安裝（約 10 分鐘），裝好後再按一次去人聲。".into()),
            };
            if let Err(e) = &result {
                eprintln!("[kara] 去人聲失敗（{}）：{e}", job.title);
            }
            core.lock().unwrap().job_done(job.id, result);
        }
    });
}

fn run(job: &Job, demucs: &Path, gpu: bool, progress: &dyn Fn(f32)) -> Result<(), String> {
    let (model, bars) = model_for(gpu);
    let work = std::env::temp_dir().join(format!("kara-demucs-{}-{}", std::process::id(), job.id));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| format!("建立暫存資料夾失敗：{e}"))?;
    let result = (|| {
        let pcm = crate::media::decode(&job.audio, &|| false)?;
        let input = work.join("song.wav");
        write_wav16(&input, &pcm.data, pcm.channels, pcm.rate).map_err(|e| format!("寫暫存檔失敗：{e}"))?;
        progress(0.02);
        let mut cmd = Command::new(demucs);
        cmd.args(["-n", &model, "--two-stems", "vocals", "--shifts", "0", "--segment", "7"]);
        if gpu {
            cmd.args(["-d", "cuda"]);
        }
        if !gpu {
            // PyTorch / MKL read these at start-up.
            let t = cpu_threads().to_string();
            for v in ["OMP_NUM_THREADS", "MKL_NUM_THREADS", "OPENBLAS_NUM_THREADS"] {
                cmd.env(v, &t);
            }
        }
        let mut child = low_priority(cmd.arg("-o").arg(&work))
            .arg(&input)
            .env("PATH", child_path())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("無法執行 demucs（{}）：{e}", demucs.display()))?;
        // demucs prints a tqdm bar on stderr: "...  42%|████      | ...", separated by \r.
        // A bag of models (htdemucs_ft) prints one bar per model.
        let mut tail = String::new();
        let mut bar = Bars::new(bars);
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
                            progress(0.02 + 0.96 * bar.update(p));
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
        let out = work.join(&model).join("song").join("no_vocals.wav");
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

/// Overall progress over several tqdm bars that each go 0 → 100 %.
pub struct Bars {
    total: usize,
    done: usize,
    last: f32,
}

impl Bars {
    pub fn new(total: usize) -> Self {
        Bars { total: total.max(1), done: 0, last: 0.0 }
    }
    pub fn update(&mut self, p: f32) -> f32 {
        if p + 0.2 < self.last && self.done + 1 < self.total {
            self.done += 1;
        }
        self.last = p;
        ((self.done as f32 + p) / self.total as f32).min(1.0)
    }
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
        run(&job, &fake, false, &|p| seen.lock().unwrap().push(p)).unwrap();
        assert!(dir.join("A - B (伴奏).wav").is_file());
        let seen = seen.into_inner().unwrap();
        assert!(seen.iter().any(|p| (*p - 0.5).abs() < 0.03), "{seen:?}");
        // A failing demucs reports its last message.
        std::fs::write(&fake, "#!/bin/sh
echo 'RuntimeError: out of memory' >&2
exit 1
").unwrap();
        let e = run(&job, &fake, false, &|_| {}).unwrap_err();
        assert!(e.contains("out of memory"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn progress_over_four_models() {
        let mut b = Bars::new(4);
        assert_eq!(b.update(0.5), 0.125);
        assert_eq!(b.update(1.0), 0.25);
        assert_eq!(b.update(0.0), 0.25);
        assert_eq!(b.update(1.0), 0.5);
        b.update(0.1);
        b.update(1.0);
        b.update(0.2);
        assert_eq!(b.update(1.0), 1.0);
        // Never runs past the last model.
        b.update(0.0);
        assert_eq!(b.update(0.5), 0.875);
    }

    #[test]
    fn backing_name() {
        assert_eq!(backing_path(Path::new("/m/A - B.mp3")), PathBuf::from("/m/A - B (伴奏).wav"));
    }
}
