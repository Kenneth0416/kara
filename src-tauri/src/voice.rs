//! Infer the lead-vocal track without blocking playback or writing audio samples to disk.
use crate::{core::Shared, media::Pcm};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{Arc, OnceLock, mpsc::{self,SyncSender}};
use std::collections::HashMap;

pub type Cache = HashMap<String, (u64,bool)>;
struct Service { tx: SyncSender<(String,u64,Vec<u8>)> }
static SERVICE: OnceLock<Service> = OnceLock::new();
const N: usize = 20;
const WINDOW: usize = 30720;

fn samples(a:&[f32], b:&[f32]) -> Option<Vec<u8>> {
    let available = (a.len().min(b.len())/2).checked_sub(WINDOW*3)?;
    if available < 48000*10 { return None; }
    let mut buf = Vec::with_capacity(2*N*WINDOW*4);
    for track in [a,b] {
        for i in 0..N {
            let start = available*(12+4*i)/100*2;
            // Mix stereo to mono and decimate from 48 kHz to YAMNet's 16 kHz.
            for block in track[start..start+WINDOW*6].chunks_exact(6) {
                buf.extend_from_slice(&(block.iter().sum::<f32>()/6.).to_le_bytes());
            }
        }
    }
    Some(buf)
}

struct Model { process: Child, output: BufReader<ChildStdout> }
impl Model {
    fn start(model:&Path) -> io::Result<Self> {
        let mut cmd=Command::new(std::env::var_os("KARA_PYTHON").unwrap_or_else(||"python".into()));
        #[cfg(windows)] {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut process=cmd.args(["-I","-c",include_str!("voice.py")]).arg(model)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
        let output=BufReader::new(process.stdout.take().unwrap());
        Ok(Self{process,output})
    }
    fn classify(&mut self, buf:&[u8]) -> io::Result<Option<bool>> {
        self.process.stdin.as_mut().unwrap().write_all(buf)?;
        let mut s=String::new();
        self.output.read_line(&mut s)?;
        match s.trim() {
            "first"=>Ok(Some(false)), "second"=>Ok(Some(true)), "unknown"=>Ok(None),
            _=>Err(io::Error::new(io::ErrorKind::InvalidData,"voice model unavailable")),
        }
    }
}
impl Drop for Model {
    fn drop(&mut self) {
        let _=self.process.kill();
        let _=self.process.wait();
    }
}

pub fn load(dir:Option<&Path>) -> Cache {
    let file=dir.map(|d|d.join("voice-v1.jsonl"));
    let mut cache=Cache::new();
    if let Some(rows)=file.as_ref().and_then(|p|std::fs::read_to_string(p).ok()) {
        for row in rows.lines() {
            if let Ok((id,mtime,swap))=serde_json::from_str::<(String,u64,bool)>(row) {
                cache.insert(id,(mtime,swap));
            }
        }
    }
    cache
}

pub fn store(dir: Option<&Path>,id:&str,mtime:u64,swap:bool) {
    if let Some(mut f)=dir.and_then(|p|std::fs::OpenOptions::new().create(true).append(true).open(p.join("voice-v1.jsonl")).ok()) {
        let _=writeln!(f,"{}",serde_json::json!([id,mtime,swap]));
    }
}

pub fn start(core:&Shared, dir:Option<&Path>) {
    let dir=dir.map(Path::to_owned);
    let Some(path)=std::env::var_os("KARA_YAMNET").map(PathBuf::from)
        .or_else(||std::env::current_exe().ok().map(|p|p.with_file_name("yamnet.onnx")))
        .filter(|p|p.is_file()) else { return };
    let (tx,rx)=mpsc::sync_channel(2);
    let weak=Arc::downgrade(core);
    if SERVICE.set(Service{tx}).is_err() { return; }
    std::thread::spawn(move || {
        let Ok(mut model)=Model::start(&path) else { return };
        for (id,mtime,buf) in rx {
            let swap=match model.classify(&buf) {
                Ok(Some(value))=>value,
                Ok(None)=>continue, // ambiguous: preserve the file's default order
                Err(_)=>break,
            };
            let Some(core)=weak.upgrade() else { break };
            if !core.lock().unwrap().accept_voice(&id,mtime,swap) { continue; }
            store(dir.as_deref(),&id,mtime,swap);
        }
    });
}

pub fn submit(id:String,stamp:u64,pcm:&Pcm) {
    if pcm.alternate.is_empty() || pcm.rate!=48000 || pcm.channels!=2 { return; }
    let Some(service)=SERVICE.get() else {return};
    if let Some(buf)=samples(&pcm.data,&pcm.alternate) {
        let _=service.tx.try_send((id,stamp,buf));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore="needs KARA_YAMNET and KARA_FIXTURE"]
    fn background_cache_roundtrip() {
        use std::{sync::Mutex,time::{Duration,Instant}};
        let path=PathBuf::from(std::env::var_os("KARA_FIXTURE").unwrap());
        let dir=tempfile::tempdir().unwrap();
        let mut core=crate::core::Core::new(Some(dir.path().to_owned()));
        core.set_music_dir(Some(path.parent().unwrap().to_owned())).unwrap();
        let id=core.library.iter().find(|s|s.audio.as_ref()==Some(&path)).unwrap().id.clone();
        let stamp=core.song(&id).unwrap().added;
        let shared=Arc::new(Mutex::new(core));
        start(&shared,Some(dir.path()));
        let mut slot=crate::preload::Preload::default();
        shared.lock().unwrap().apply(crate::core::Cmd::Add {
            song_id:id.clone(), singer:String::new(), guest:Default::default(), front:false
        },"console").unwrap();
        let t=Instant::now();
        loop {
            slot.poll(&mut shared.lock().unwrap());
            if load(Some(dir.path())).get(&id)==Some(&(stamp,false)) {break}
            assert!(t.elapsed()<Duration::from_secs(20),"no decision saved");
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut c=shared.lock().unwrap();
        assert!(!c.needs_voice(&id,stamp));
        assert!(c.needs_voice(&id,stamp+1));
        assert!(!c.accept_voice(&id,stamp+1,true));
        assert!(!crate::core::Core::new(Some(dir.path().to_owned())).needs_voice(&id,stamp));
    }
    #[test]
    #[ignore="needs KARA_YAMNET and KARA_FIXTURE"]
    fn swapped_fixture() {
        let path=PathBuf::from(std::env::var_os("KARA_FIXTURE").unwrap());
        let mut model=Model::start(Path::new(&std::env::var_os("KARA_YAMNET").unwrap())).unwrap();
        let p=crate::media::decode(&path,&||false).unwrap();
        let a=samples(&p.data,&p.alternate).unwrap();
        let b=samples(&p.alternate,&p.data).unwrap();
        assert_eq!(model.classify(&a).unwrap(),Some(false));
        assert_eq!(model.classify(&b).unwrap(),Some(true));
        let same=samples(&p.data,&p.data).unwrap();
        assert_eq!(model.classify(&same).unwrap(),None);
    }
}
