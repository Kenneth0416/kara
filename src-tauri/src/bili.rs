use tauri::{AppHandle, Url, WebviewUrl, WebviewWindowBuilder};
use crate::{AppState,library::SongPub};

pub fn valid(id:&str)->bool {
    id.len()==12 && id.starts_with("BV") && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

pub fn song(id:&str,title:&str,fav:bool)->SongPub {
    SongPub{artist_names:Vec::new(),rank:String::new(),rank_info:String::new(),language:"",id:id.into(),title:title.into(),artist:"哔哩哔哩".into(),
        format:"bilibili",demo:false,video:true,lyrics:false,cover:false,instrumental:false,pitch:false,fav,live:false}
}

pub fn parse(input:&str)->Result<(String,u32),String>{
    let input=input.trim();
    if valid(input) {return Ok((input.into(),1))}
    let err="請貼上 BV 號或 bilibili.com/video/ 完整連結";
    let url=Url::parse(input).map_err(|_|err)?;
    if url.scheme()!="https" || !matches!(url.host_str(),Some("www.bilibili.com"|"m.bilibili.com"|"bilibili.com")) {return Err(err.into())}
    let path=["/zh-Hans","/zh-Hant","/en"].iter().find_map(|prefix|url.path().strip_prefix(prefix)).unwrap_or(url.path());
    let id=path.strip_prefix("/video/").unwrap_or("").trim_end_matches('/');
    if !valid(id){return Err(err.into())}
    let part=url.query_pairs().find(|(k,_)|k=="p").map(|(_,v)|v.parse::<u32>().unwrap_or(0)).unwrap_or(1);
    if !(1..=10000).contains(&part){return Err("分集編號無效".into())}
    Ok((id.into(),part))
}

// Only resolve the first hop of a public Bilibili share URL. Never fetch the target.
pub async fn resolve(text:String)->Result<String,String>{
    let input=text.split_whitespace().find(|s|s.starts_with("https://")).unwrap_or(text.trim());
    if parse(input).is_ok(){return Ok(input.into())}
    let code=input.strip_prefix("https://b23.tv/").unwrap_or("").split('?').next().unwrap_or("");
    if !(4..=24).contains(&code.len()) || !code.bytes().all(|b|b.is_ascii_alphanumeric()){
        return Err("請貼上 B 站分享連結或 BV 號".into())
    }
    let url=format!("https://b23.tv/{code}");
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(windows)]
        let mut c=std::process::Command::new("curl.exe");
        #[cfg(not(windows))]
        let mut c=std::process::Command::new("curl");
        #[cfg(windows)] {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x08000000);
        }
        let err="短連結無法解析，請改貼完整影片網址或 BV 號";
        let out=c.args(["-q","-s","--max-time","6","-I","-o",if cfg!(windows){"NUL"}else{"/dev/null"},"-w","%{redirect_url}",&url]).output().map_err(|_|err)?;
        let link=String::from_utf8_lossy(&out.stdout).trim().to_owned();
        parse(&link).map_err(|_|err)?;
        Ok::<_,String>(link)
    }).await.map_err(|e|e.to_string())?
}

// BV number, title, thumbnail, duration and uploader. The first two fields
// also form the original phone search contract.
pub type ResultRow = (String, String, String, String, String);

#[tauri::command]
pub async fn bili_search(app: AppHandle, query: String) -> Result<Vec<ResultRow>, String> {
    results(&app, &query).await
}

#[tauri::command]
pub fn bili_report(window:tauri::WebviewWindow,st:tauri::State<AppState>,qid:u64,seq:u64,pos:f64,duration:f64,event:String){
    if window.label()=="tv"{
        st.core.lock().unwrap().bili_report(qid,seq,pos,duration,&event);
    }
}

// The public search page stays hidden. Both clients render native result lists.
pub async fn results(app:&AppHandle,q:&str)->Result<Vec<ResultRow>,String>{
    static SLOTS:tokio::sync::Semaphore=tokio::sync::Semaphore::const_new(2);
    let _permit=SLOTS.try_acquire().map_err(|_|"搜尋忙碌，請稍後再試")?;
    let mut url=Url::parse("https://search.bilibili.com/video").unwrap();
    url.query_pairs_mut().append_pair("keyword",&q.chars().take(100).collect::<String>());
    let (tx,mut rx)=tokio::sync::mpsc::channel(1);
    let w=WebviewWindowBuilder::new(app,format!("bili-results-{}",rand::random::<u64>()),WebviewUrl::External(url))
        .visible(false).focused(false).skip_taskbar(true).inner_size(1280.,900.).initialization_script(include_str!("bili-results.js"))
        .on_new_window(|_,_|tauri::webview::NewWindowResponse::Deny)
        .on_navigation(|u|u.scheme()=="https" && u.host_str()==Some("search.bilibili.com"))
        .on_document_title_changed(move |_,t|{
            if let Some(data)=t.strip_prefix("kara-results:") {
                if let Ok(rows)=serde_json::from_str::<Vec<ResultRow>>(data){
                    let rows = rows.into_iter().filter(|(id,t,_,d,a)| {
                        valid(id) && !t.trim().is_empty() && t.chars().count()<=100
                            && d.len()<=10 && a.chars().count()<=48
                    }).take(16).map(|(id,t,cover,d,a)| {
                        let cover=Url::parse(&cover).ok().filter(|u| {
                            u.scheme()=="https" && u.host_str().is_some_and(|h|h.ends_with(".hdslb.com"))
                            && u.username().is_empty() && u.password().is_none() && u.port().is_none()
                            && u.path().starts_with("/bfs/") && u.as_str().len()<300
                        }).map(|u|u.to_string()).unwrap_or_default();
                        (id,t,cover,d,a)
                    }).collect();
                    let _=tx.try_send(rows);
                }
            }
        }).build().map_err(|e|e.to_string())?;
    struct Close(tauri::WebviewWindow);
    impl Drop for Close {fn drop(&mut self){let _=self.0.destroy();}}
    let _window=Close(w);
    tokio::time::timeout(std::time::Duration::from_secs(14),rx.recv()).await.ok().flatten().ok_or("未取得搜尋結果，可貼上 B 站連結".into())
}
