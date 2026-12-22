//! On-demand karaoke playback. No library-wide conversion or edits to the originals.
use std::path::Path;
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use crate::media::Pcm;

pub const EXT: &[&str] = &["mkv", "mpg", "mpeg"];

pub fn tags(stem: &str) -> (String, String) {
    let Some((artist, rest)) = stem.split_once('-') else {
        return (String::new(), stem.to_owned());
    };
    let mut title = rest.trim();
    for marker in ["-国语", "-粤语", "-國語", "-粵語", "-英语", "-台语", "-闽南"] {
        if let Some((name, _)) = title.rsplit_once(marker) {
            title = name.trim();
            break;
        }
    }
    let title = title.trim_end_matches("(MTV)").trim_end_matches("（MTV）").trim();
    if title.is_empty() { return (String::new(), stem.to_owned()); }
    (artist.trim().replace('_', "、"), title.to_string())
}

fn command() -> Command {
    let mut cmd = Command::new(std::env::var_os("KARA_FFMPEG").unwrap_or_else(|| "ffmpeg".into()));
    #[cfg(windows)] {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::null())
       .args(["-nostdin", "-hide_banner", "-protocol_whitelist", "file", "-probesize", "8000000"]);
    cmd
}

fn run(mut cmd: Command, log: &Path, cancelled: &dyn Fn() -> bool) -> Result<bool,String> {
    if cancelled() { return Err(String::new()); }
    let stderr = std::fs::File::create(log).map_err(|e| e.to_string())?;
    let mut child = cmd.stderr(stderr).spawn()
        .map_err(|e| format!("無法啟動 FFmpeg，請設定 KARA_FFMPEG：{e}"))?;
    let start = Instant::now();
    loop {
        if cancelled() || start.elapsed() > Duration::from_secs(180) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("已取消或影片轉檔逾時".into());
        }
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return Ok(status.success());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn samples(path: &Path) -> Result<Vec<f32>,String> {
    // Bound memory for unusually long files. Scratch PCM is signed stereo at 48 kHz.
    let bytes = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if bytes == 0 || bytes % 4 != 0 || bytes > 48000 * 4 * 60 * 15 {
        return Err("音軌不完整或超過單曲 15 分鐘上限".into());
    }
    let raw = std::fs::read(path).map_err(|e|e.to_string())?;
    let _ = std::fs::remove_file(path);
    Ok(raw.chunks_exact(2).map(|x|i16::from_le_bytes([x[0],x[1]]) as f32 / 32768.0).collect())
}

// Keep the directory alive until the encoder exits even on skip or preload eviction.
pub struct Video {
    dir: Arc<tempfile::TempDir>,
    cancel: Arc<AtomicBool>,
    complete: Arc<AtomicBool>,
}

impl Drop for Video {
    fn drop(&mut self) { self.cancel.store(true, Ordering::Release); }
}

impl Video {
    pub fn path(&self) -> &Path { self.dir.path() }

    pub fn complete(&self) -> bool { self.complete.load(Ordering::Acquire) }

    fn start(dir: tempfile::TempDir, path: &Path) -> Result<Self, String> {
        let video = Self { dir: Arc::new(dir), cancel: Arc::new(AtomicBool::new(false)), complete: Arc::new(AtomicBool::new(false)) };
        let dir = video.dir.clone();
        let cancel = video.cancel.clone();
        let complete = video.complete.clone();
        let mut cmd = command();
        cmd.args(["-loglevel","error","-threads","4","-i"]).arg(path);
        cmd.args(["-map","0:V:0","-an","-sn","-vf",
            "fps=30:start_time=0,scale=w='min(1920,iw)':h=-2:flags=bicubic,pad=ceil(iw/2)*2:ceil(ih/2)*2",
            "-c:v","libx264","-pix_fmt","yuv420p","-preset","ultrafast","-threads","4",
            "-crf","19","-g","30","-movflags","+frag_keyframe+empty_moov+default_base_moof","-flush_packets","1","-t","901"])
            .arg(dir.path().join("tv.mp4"));

        std::thread::Builder::new().name("kara-video".into()).spawn(move || {
            let ok = run(cmd, &dir.path().join("video.log"), &|| cancel.load(Ordering::Acquire));
            let marker = if matches!(ok, Ok(true)) { "done" } else { "failed" };
            if std::fs::write(dir.path().join(marker), []).is_ok() && marker == "done" {
                complete.store(true, Ordering::Release);
            }
        }).map_err(|e|e.to_string())?;
        Ok(video)
    }

    fn wait_ready(&self, cancelled: &dyn Fn() -> bool, full: bool) -> Result<(),String> {
        let dir = self.path();
        let start = Instant::now();
        loop {
            if cancelled() { return Err(String::new()); }
            if dir.join("failed").exists() || start.elapsed() > Duration::from_secs(181) {
                let reason = std::fs::read_to_string(dir.join("video.log")).unwrap_or_default();
                return Err(format!("影片轉檔失敗：{}", reason.lines().last().unwrap_or("需要支援 libx264 的 FFmpeg")));
            }
            if dir.join("done").exists() { return Ok(()); }
            // Skip the initialization header. Wait for at least one fragment.
            if !full && std::fs::metadata(dir.join("tv.mp4")).is_ok_and(|v|v.len()>4096) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

pub fn decode(path: &Path, cancelled: &dyn Fn() -> bool) -> Result<Pcm,String> {
    let dir = tempfile::Builder::new().prefix("kara-mv-").tempdir().map_err(|e|e.to_string())?;
    let log = dir.path().join("info");
    let mut probe = command();
    probe.arg("-i").arg(path);
    // FFmpeg exits nonzero with no output. Inspect just its stream inventory.
    run(probe, &log, cancelled)?;
    let info = std::fs::read(&log).map_err(|e|e.to_string())?;
    let info = String::from_utf8_lossy(&info);
    let count = info.lines().filter(|l|l.trim_start().starts_with("Stream #0:") && l.contains("Audio:")).count();
    if count == 0 { return Err(format!("找不到影片音軌：{}",path.display())); }
    let video = Video::start(dir,path)?;
    let dir = &video;
    let mut cmd = command();
    cmd.args(["-loglevel","error","-threads","4","-i"]).arg(path);
    // Align stream start offsets at zero, keeping both channels of each audio stream.
    for i in 0..count.min(2) {
        cmd.arg("-map").arg(format!("0:a:{i}"))
            .args(["-af","aresample=48000:async=1:first_pts=0","-ac","2","-f","s16le","-t","901"])
            .arg(dir.path().join(format!("{i}.pcm")));
    }
    if !run(cmd,&log,cancelled)? {
        let reason=std::fs::read_to_string(&log).unwrap_or_default();
        return Err(format!("無法解碼 {}：{}",path.display(),reason.lines().last().unwrap_or("需要支援 libx264 的 FFmpeg")));
    }
    let data = samples(&dir.path().join("0.pcm"))?;
    let alternate = if count > 1 { samples(&dir.path().join("1.pcm"))? } else { vec![] };
    video.wait_ready(cancelled, false)?;
    Ok(Pcm { data, alternate, video:Some(video), channels:2, rate:48000 })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn library_finds_karaoke_and_ignores_partial_files() {
        let d=tempfile::tempdir().unwrap();
        for file in ["陳_張-歌-名(MTV)-粤语-合唱.MKV","歌手 - 舊歌.mpg","測試.mkv","測試.mkv.BaiduPCS-Go-downloading"] {
            std::fs::write(d.path().join(file),b"x").unwrap();
        }
        let lib=crate::library::scan(d.path());
        assert_eq!(lib.len(),2);
        assert!(lib.iter().any(|s| s.artist=="陳、張" && s.title=="歌-名" && s.video==s.audio && s.public(false).language=="粵語"));
        assert!(lib.iter().any(|s| s.title=="舊歌"));
    }
    #[test]
    #[ignore = "needs KARA_FIXTURE and FFmpeg"]
    fn real_file() {
        let path=std::path::PathBuf::from(std::env::var_os("KARA_FIXTURE").unwrap());
        let start=Instant::now();
        let p=decode(&path,&|| false).unwrap();
        assert!(!p.data.is_empty());
        assert_eq!(!p.alternate.is_empty(),std::env::var_os("KARA_SINGLE").is_none());
        println!("Playback ready in {:?}",start.elapsed());
        let mut first_frame=command();
        first_frame.args(["-v","quiet","-i"]).arg(p.video.as_ref().unwrap().path().join("tv.mp4"))
            .args(["-frames:v","1","-f","framemd5","-"]).stdout(Stdio::piped());
        let out = first_frame.output().unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).lines().any(|s|s.starts_with("0,")));
        p.video.as_ref().unwrap().wait_ready(&||false, true).unwrap();
        let v=p.video.as_ref().unwrap().path().join("tv.mp4");
        let mut verify=command();
        verify.args(["-v","error","-xerror","-i"]).arg(&v).args(["-f","null","-"]);
        assert!(verify.status().unwrap().success());
        println!("OK {:?} {:.2}s {:.2}s in {:?}", path, p.data.len() as f64/96000.,p.alternate.len() as f64/96000.,start.elapsed());
        drop(p);
        assert!(!v.exists());
    }
}
