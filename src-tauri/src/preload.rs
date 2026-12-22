//! One speculative decode. A queue id identifies an occurrence, not just a file.
//! Promotion transfers the channel itself, so even an unfinished decode is reused.
use crate::{core::Core, media::{self, Pcm}};
use std::{path::{Path, PathBuf}, sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc::{self, Receiver, TryRecvError}}};

struct Job {
    qid: u64,
    path: PathBuf,
    stamp: u64,
    stop: Arc<AtomicBool>,
    rx: Receiver<Result<Pcm, String>>,
    ready: Option<Result<Pcm, String>>,
}
impl Drop for Job {
    fn drop(&mut self) { self.stop.store(true, Ordering::Release); }
}
impl Job {
    fn receive(&mut self) {
        if self.ready.is_some() { return; }
        self.ready = match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("解碼工作中斷".into())),
        };
    }

    fn start(qid: u64, path: &Path, stamp: u64, analyze: Option<String>) -> Self {
        let (tx, rx) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let cancelled = stop.clone();
        let file = path.to_owned();
        std::thread::spawn(move || {
            let result = media::decode(&file, &|| cancelled.load(Ordering::Acquire));
            if !cancelled.load(Ordering::Acquire) {
                if let (Ok(pcm),Some(id))=(&result,analyze) { crate::voice::submit(id,stamp,pcm); }
            }
            let _ = tx.send(result);
        });
        Self { qid, stamp, path: path.to_owned(), stop, rx, ready: None }
    }
}

#[derive(Default)]
pub struct Preload {
    job: Option<Job>,
}
impl Preload {
    fn select(&mut self, target: Option<(u64, &Path, u64)>, analyze: Option<&str>) {
        if self.job.as_ref().map(|j| (j.qid, j.path.as_path(), j.stamp)) != target {
            self.job = None;
            self.job = target.map(|(id, path, stamp)| Job::start(id, path, stamp, analyze.map(str::to_owned)));
        }
    }

    pub fn poll(&mut self, core: &mut Core) {
        if let Some(p) = core.take_pending() {
            let analyze = core.now.as_ref().filter(|n| core.needs_voice(&n.song_id, p.stamp));
            self.select(Some((p.qid, &p.path, p.stamp)), analyze.map(|n| n.song_id.as_str()));
        }
        if core.loading {
            core.set_preload_video(None);
            let Some(job) = &mut self.job else { return };
            job.receive();
            let Some(result) = job.ready.take() else { return };
            core.finish_load(job.qid, result);
            self.job = None;
            if core.loading { return; }
        }
        let next = core.queue.first().and_then(|item| {
            let song = core.song(&item.song_id)?;
            Some((item.qid, song.audio.as_deref()?, song.added))
        });
        let analyze = next.and_then(|(_,_,stamp)| {
            let id = &core.queue.first()?.song_id;
            core.needs_voice(id, stamp).then_some(id.as_str())
        });
        self.select(next, analyze);
        let ready = self.job.as_mut().and_then(|job| {
            job.receive();
            let video = job.ready.as_ref()?.as_ref().ok()?.video.as_ref()?;
            video.complete().then(|| (job.qid, video.path()))
        });
        core.set_preload_video(ready);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn promotion_reuses_job_and_reorder_cancels_it() {
        let mut slot = Preload::default();
        let path = Path::new("missing-for-test.wav");
        slot.select(Some((10, path, 1)), None);
        let flag = slot.job.as_ref().unwrap().stop.clone();
        slot.select(Some((10, path, 1)), None);
        assert!(!flag.load(Ordering::Acquire));
        slot.select(Some((11, path, 1)), None);
        assert!(flag.load(Ordering::Acquire));
        let flag = slot.job.as_ref().unwrap().stop.clone();
        slot.select(Some((11, path, 2)), None);
        assert!(flag.load(Ordering::Acquire));
        let flag = slot.job.as_ref().unwrap().stop.clone();
        slot.select(None, None);
        assert!(flag.load(Ordering::Acquire));
    }

    #[test]
    fn real_queue_insert_then_remove_returns_to_original_target() {
        use crate::core::Cmd;
        let mut c = Core::new(None);
        let add = |id: &str, front| Cmd::Add { song_id: id.into(), singer: String::new(), guest: Default::default(), front };
        c.apply(add("demo-0",false), "console").unwrap();
        for id in ["a","b"] {
            let mut song = c.library[0].clone();
            song.id = id.into();
            song.audio = Some(format!("missing-test-{id}.wav").into());
            song.demo = None;
            c.library.push(song);
        }
        c.apply(add("a",false), "phone").unwrap();
        let mut slot = Preload::default();
        slot.poll(&mut c);
        let first = slot.job.as_ref().unwrap().qid;
        let cancelled = slot.job.as_ref().unwrap().stop.clone();
        c.set_preload_video(Some((first, Path::new("mock-movie"))));
        assert_eq!(c.state_json()["preload_qid"], first);
        assert!(c.tv_video(c.song("a").unwrap(), Some(first)).is_some());
        assert!(c.tv_video(c.song("b").unwrap(), Some(first)).is_none());
        c.apply(add("b",true), "phone").unwrap();
        // A stale WebView request arriving before the next poll must also fail.
        assert!(c.tv_video(c.song("a").unwrap(), Some(first)).is_none());
        assert!(c.state_json()["preload_qid"].is_null());
        slot.poll(&mut c);
        assert!(cancelled.load(Ordering::Acquire));
        assert_eq!(slot.job.as_ref().unwrap().qid, c.queue[0].qid);
        c.queue.remove(0);
        slot.poll(&mut c);
        assert_eq!(slot.job.as_ref().unwrap().qid,first);
        assert_eq!(c.now.as_ref().unwrap().song_id,"demo-0");
    }

    #[test]
    #[ignore = "local KARA_FIXTURE and FFmpeg"]
    fn warm_skip() {
        use std::time::{Duration, Instant};
        let mut c = Core::new(None);
        let mut song = c.library[0].clone();
        song.id = "kfixture".into();
        song.demo = None;
        song.audio = Some(std::env::var_os("KARA_FIXTURE").unwrap().into());
        c.library.push(song);
        for id in ["demo-0", "kfixture"] {
            c.apply(crate::core::Cmd::Add { song_id: id.into(), singer: "Test".into(), guest: Default::default(), front: false }, "console").unwrap();
        }
        let mut slot = Preload::default();
        let t = Instant::now();
        slot.poll(&mut c);
        let qid = c.queue[0].qid;
        while slot.job.as_ref().unwrap().ready.is_none() {
            assert!(t.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(5));
            slot.poll(&mut c);
        }
        println!("prebuffer ready {:?}", t.elapsed());
        while c.state_json()["preload_qid"] != qid {
            assert!(t.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(10));
            slot.poll(&mut c);
        }
        println!("TV preload ready {:?}", t.elapsed());
        let movie = |core:&Core| core.tv_video(core.song("kfixture").unwrap(), Some(qid));
        let path = movie(&c).unwrap();
        assert!(path.exists());
        assert!(c.tv_video(c.song("kfixture").unwrap(), Some(qid + 1)).is_none());
        let t = Instant::now();
        c.advance();
        assert_eq!(movie(&c).as_ref(), Some(&path));
        slot.poll(&mut c);
        assert_eq!(movie(&c).as_ref(), Some(&path));
        assert!(c.state_json()["preload_qid"].is_null());
        println!("warm handoff {:?}", t.elapsed());
        assert!(c.playing && !c.loading && c.load_error.is_empty());
        assert_eq!(c.now.as_ref().unwrap().song_id, "kfixture");
    }
}
