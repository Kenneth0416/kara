//! Offline artwork. Parsing and directory access stay outside the playback lock.
use crate::{core::Shared, library::Song};
use serde::Deserialize;
use std::{collections::{HashMap,HashSet},path::{Path,PathBuf},time::Duration};

#[derive(Default,Deserialize)]
struct Manifest {
    songs: HashMap<String,String>,
    artists: HashMap<String,String>,
}

#[derive(Default)]
pub struct Artwork {
    songs: HashMap<String,PathBuf>,
    portraits: HashMap<String,String>,
    files: HashMap<String,PathBuf>,
}

impl Artwork {
    pub fn read(dir:&Path)->Option<Self> {
        let dir=dir.join(".kara-art");
        let manifest:Manifest=serde_json::from_slice(&std::fs::read(dir.join("index.json")).ok()?).ok()?;
        let names:HashSet<_>=std::fs::read_dir(&dir).ok()?.flatten()
            .filter(|e|e.file_type().is_ok_and(|t|t.is_file()))
            .filter_map(|e|e.file_name().into_string().ok()).collect();
        let resolve=|id:&str|{
            let hex=id; // Only plain content IDs. Never accept legacy MV frame IDs.
            if hex.len()!=32 || !hex.bytes().all(|c|c.is_ascii_hexdigit()){return None}
            ["jpg","png","webp"].into_iter().find_map(|ext|{
                let file=format!("{id}.{ext}");
                names.contains(&file).then(||dir.join(file))
            })
        };
        let mut art=Self::default();
        for (name,id) in manifest.songs {
            if let Some(path)=resolve(&id){art.songs.insert(name,path);}
        }
        for (name,id) in manifest.artists {
            if id.starts_with("mv-"){continue}
            if let Some(path)=resolve(&id) {
                let key=format!("portrait-{id}");
                art.portraits.insert(name,key.clone());
                art.files.insert(key,path);
            }
        }
        Some(art)
    }
    pub fn song<'a>(&'a self,s:&'a Song)->Option<&'a PathBuf>{
        s.cover.as_ref().or_else(||self.songs.get(s.audio.as_ref()?.file_name()?.to_str()?))
    }
    pub fn portrait(&self,key:&str)->Option<PathBuf>{
        self.files.get(key).cloned()
    }
    pub fn attach(&self,artists:&mut [serde_json::Value]){
        for a in artists {
            let key=a["name"].as_str().and_then(|n|self.portraits.get(n));
            a["cover"]=serde_json::json!(key);
        }
    }
}

pub fn watch(core:&Shared) {
    let weak=std::sync::Arc::downgrade(core);
    std::thread::spawn(move ||{
        let mut last=None;
        loop {
            std::thread::sleep(Duration::from_secs(20));
            let Some(core)=weak.upgrade() else {return};
            let Some(root)=core.lock().unwrap().music_dir.clone() else {continue};
            let path=root.join(".kara-art/index.json");
            let Ok(stamp)=path.metadata().and_then(|m|m.modified()) else {continue};
            if last.as_ref()==Some(&(path.clone(),stamp)){continue}
            let Some(art)=Artwork::read(&root) else {continue};
            let mut c=core.lock().unwrap();
            if c.music_dir.as_ref()==Some(&root) {
                let old=c.replace_art(art);
                drop(c);
                drop(old);
                last=Some((path,stamp));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn song_and_portrait_are_independent() {
        let tmp=tempfile::tempdir().unwrap();
        let root=tmp.path();
        let cache=root.join(".kara-art");
        std::fs::create_dir(&cache).unwrap();
        let name="歌手-歌曲-国语.mkv";
        std::fs::write(root.join(name),b"song").unwrap();
        let album="a".repeat(32);
        let face="b".repeat(32);
        std::fs::write(cache.join(format!("{album}.jpg")),b"image").unwrap();
        std::fs::write(cache.join(format!("{face}.png")),b"image").unwrap();
        let meta=serde_json::json!({"songs":{(name):album},"artists":{"歌手":face,"其他":"../outside"}});
        std::fs::write(cache.join("index.json"),meta.to_string()).unwrap();
        let mut c=crate::core::Core::new(None);
        c.set_music_dir(Some(root.into())).unwrap();
        let song=c.library.iter().find(|s|s.artist=="歌手").unwrap();
        assert!(c.public(song).cover);
        assert_eq!(c.cover(&song.id),Some(cache.join(format!("{album}.jpg"))));
        let artist=c.artists().iter().find(|a|a["name"]=="歌手").unwrap();
        assert_eq!(c.cover(artist["cover"].as_str().unwrap()),Some(cache.join(format!("{face}.png"))));
        assert!(c.cover("portrait-../outside").is_none());
        let frame=format!("mv-{album}");
        std::fs::write(cache.join(format!("{frame}.jpg")),b"frame").unwrap();
        let mut changed=meta;
        changed["songs"][name]=serde_json::json!(frame);
        std::fs::write(cache.join("index.json"),changed.to_string()).unwrap();
        assert!(Artwork::read(root).unwrap().song(song).is_none());
        std::fs::remove_file(cache.join(format!("{face}.png"))).unwrap();
        c.replace_art(Artwork::read(root).unwrap());
        assert!(c.artists().iter().find(|a|a["name"]=="歌手").unwrap()["cover"].is_null());
    }

    #[test]
    #[ignore = "KARA_ART_ROOT points at a populated local artwork cache"]
    fn actual_catalog() {
        let root=PathBuf::from(std::env::var_os("KARA_ART_ROOT").unwrap());
        let mut c=crate::core::Core::new(None);
        c.set_music_dir(Some(root)).unwrap();
        let mut covers=0;
        for song in &c.library {
            if !c.public(song).cover {continue}
            let file=c.cover(&song.id).unwrap();
            assert!(file.is_file());
            covers+=1;
        }
        let mut photos=0;
        for artist in c.artists() {
            if let Some(key)=artist["cover"].as_str() {
                assert!(key.starts_with("portrait-"));
                assert!(c.cover(key).unwrap().is_file());
                photos+=1;
            }
        }
        println!("{} loaded songs, {covers} covers, {photos} portraits",c.library.len());
        assert!(photos>0 && covers>0);
    }
}
