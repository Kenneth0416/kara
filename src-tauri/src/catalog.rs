//! In-memory per-scan indexes. No file access or metadata parsing during search.
use crate::library::Song;
use std::collections::HashMap;
use serde_json::{json, Value};

#[derive(Default)]
pub struct Index {
    pub groups: Vec<Group>,
    pub ids: HashMap<String, usize>,
    pub by_artist: HashMap<String, Vec<usize>>,
    pub credits: Vec<Vec<String>>,
    pub all: Vec<usize>,
    pub newest: Vec<usize>,
    pub keys: Vec<String>,
    pub artists: Vec<Value>,
    pub art: crate::artwork::Artwork,
    pub art_revision: u64,
}
#[derive(serde::Deserialize,Default)]
pub struct Group {
    pub tier:u8,
    pub pos:u16,
    pub label:String,
    pub info:String,
    pub tags:Vec<String>,
}

impl Group {
    fn missing(s:&Song)->Self {
        let mut tags=vec!["unranked".into(),"undated".into(),"other".into()];
        match s.language() {
            "國語"=>tags.push("zh".into()),
            "粵語"=>tags.push("yue".into()),
            _=>()
        }
        Self{tier:if s.demo.is_some(){9}else{7},tags,..Default::default()}
    }
    pub fn matches(&self,filters:&str)->bool {
        filters.split('|').filter(|t|!t.is_empty()).all(|t|self.tags.iter().any(|v|v==t))
    }
}
impl Index {
    pub fn load_groups(&mut self,lib:&[Song],dir:&std::path::Path) {
        let Ok(bytes)=std::fs::read(dir.join("Kara-groups.json")) else{return};
        let Ok(mut rows)=serde_json::from_slice::<HashMap<String,Group>>(&bytes) else{return};
        for (i,s) in lib.iter().enumerate() {
            let Some(name)=s.audio.as_ref().and_then(|p|p.file_name()).and_then(|n|n.to_str()) else{continue};
            if let Some(g)=rows.remove(name) {self.groups[i]=g;}
        }
        let groups=&self.groups;
        let key=|&i:&usize| (groups[i].tier,groups[i].pos,&lib[i].title,&lib[i].artist,&lib[i].id);
        self.all.sort_by_key(key);
        for tracks in self.by_artist.values_mut(){tracks.sort_by_key(key);}
        let map=&self.by_artist;
        self.artists.sort_by_key(|a|{
            let i=map[a["name"].as_str().unwrap()][0];
            (groups[i].tier,groups[i].pos)
        });
    }
    pub fn artist_page(&self,filters:&str,offset:usize,limit:usize)->Page<Value> {
        if filters.is_empty(){return page(&self.artists,offset,limit,Clone::clone)}
        let mut rows=Vec::new();
        for a in &self.artists {
            let mut tracks=self.by_artist[a["name"].as_str().unwrap()].iter()
                .copied().filter(|&i|self.groups[i].matches(filters));
            if let Some(first)=tracks.next(){
                let g=&self.groups[first];
                rows.push((g.tier,g.pos,a,tracks.count()+1));
            }
        }
        rows.sort_by_key(|r|(r.0,r.1));
        page(&rows,offset,limit,|r| {
            let mut v=r.2.clone();
            v["count"]=json!(r.3);
            v
        })
    }

    pub fn new(lib: &[Song]) -> Self {
        let mut idx = Self::default();
        // Prefer the most common solo spelling, even if the duet appears first.
        let mut counts = HashMap::new();
        let mut preferred = HashMap::new();
        for song in lib {
            let names = credit_names(&song.artist);
            if let [name] = names.as_slice() {
                let count = counts.entry(name.to_owned()).or_insert(0usize);
                *count += 1;
                let best = preferred.entry(artist_key(name)).or_insert((0, name.clone()));
                if *count > best.0 { *best = (*count, name.clone()); }
            }
            idx.credits.push(names);
        }
        for (i, song) in lib.iter().enumerate() {
            idx.groups.push(Group::missing(song));
            idx.ids.insert(song.id.clone(), i);
            let mut unique = Vec::new();
            for name in idx.credits[i].drain(..) {
                let best = preferred.entry(artist_key(&name)).or_insert((0, name));
                if !unique.contains(&best.1) {
                    unique.push(best.1.clone());
                    idx.by_artist.entry(best.1.clone()).or_default().push(i);
                }
            }
            idx.keys.push(normalize(&format!("{} {} {} {}", song.artist, song.title, song.language(), unique.join(" "))));
            idx.credits[i] = unique;
            idx.all.push(i);
            if song.demo.is_none() { idx.newest.push(i); }
        }
        idx.newest.sort_by_key(|&i| std::cmp::Reverse(lib[i].added));
        let mut rows: Vec<_> = idx.by_artist.iter().map(|(n,v)|(n,v.len())).collect();
        rows.sort_by(|a,b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        idx.artists = rows.into_iter().map(|(name,count)|json!({"name":name,"count":count,"cover":null})).collect();
        idx
    }
}

fn artist_key(name: &str) -> String {
    normalize(name).replace([' ', '.'], "")
}

fn credit_names(raw: &str) -> Vec<String> {
    let mut names = Vec::new();
    for part in raw.split(['、','_','&','＆','+','＋','^',',','，',';','；','／','/']) {
        let part = part.trim();
        if part.is_empty() {continue}
        let lower = part.to_ascii_lowercase();
        if let Some(pair) = match lower.as_str() {
            "5566 k one" => Some(["5566", "K ONE"]),
            "twins boy'z" | "twins boy`z" => Some(["Twins", "Boy'z"]),
            _ => None,
        } {
            names.extend(pair.map(String::from));
            continue;
        }
        if lower == "twins boy z isabella" {
            names.extend(["Twins", "Boy'z", "Isabella"].map(String::from));
            continue;
        }
        if matches!(lower.as_str(), "kara 示範" | "mc hotdog 热狗") {
            names.push(part.to_owned());
            continue;
        }
        let mut prior_latin = false;
        let mut words = part.split_whitespace().peekable();
        while let Some(word) = words.next() {
            if words.peek().is_some() && matches!(word.to_ascii_lowercase().as_str(), "feat"|"feat."|"ft."|"featuring"|"×") {
                prior_latin = false;
                continue;
            }
            // Adjacent Latin words form one name (Dear Jane, MC HotDog).
            let latin = word.is_ascii();
            if prior_latin && latin {
                let last = names.last_mut().unwrap();
                last.push(' ');
                last.push_str(word);
            } else {
                names.push(word.to_owned());
            }
            prior_latin = latin;
        }
    }
    names
}

pub fn normalize(s: &str) -> String {
    let lower = s.to_lowercase();
    #[cfg(windows)]
    if !lower.is_ascii() {
        // Windows NLS maps the same way for indexed titles and keyboard input.
        #[link(name="kernel32")]
        extern "system" {
            fn LCMapStringW(locale:u32, flags:u32, src:*const u16, len:i32, dst:*mut u16, cap:i32) -> i32;
        }
        let src: Vec<u16> = lower.encode_utf16().collect();
        let mut out = vec![0u16; src.len()*2];
        // SAFETY: both buffers are disjoint, sized in UTF-16 units, live for this call.
        let n = unsafe { LCMapStringW(0x0804, 0x02000000, src.as_ptr(), src.len() as i32, out.as_mut_ptr(), out.len() as i32) };
        if n > 0 { return String::from_utf16_lossy(&out[..n as usize]); }
    }
    lower.replace("粤语","粵語").replace("国语","國語")
}

#[derive(serde::Serialize)]
pub struct Page<T> {
    pub total: usize,
    pub items: Vec<T>,
}
pub fn page<T,U>(rows:&[T],offset:usize,limit:usize,convert: impl Fn(&T)->U) -> Page<U> {
    Page { total: rows.len(), items: rows.iter().skip(offset).take(limit).map(convert).collect() }
}
