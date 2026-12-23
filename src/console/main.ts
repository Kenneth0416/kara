import { rememberVocals } from "./vocalPreference";
import { upgradeInvite } from "../shared/mobileInvite";
// Console (Mac screen): KTV jukebox. Home board → second-level pages, queue on the right,
// fixed player bar. Everything fits one screen; long lists page instead of scrolling.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "./console.css";
import type { Device } from "./audio";
import { AudioHealth } from "./audioHealth";
import { recoverAudio } from "./audioRecovery";
import "./themes.css";
import "../shared/picker.js";
import "../shared/picker.css";
import "../shared/records.css";
import { artHtml, artSlot } from "../shared/art";
import { THEMES, applyTheme, applyCachedTheme, setAmbient } from "../shared/theme";

applyCachedTheme();

interface SongPub {
  rank?:string; rank_info?:string;
  id: string; title: string; artist: string; artist_names?: string[]; demo: boolean; lyrics: boolean; format: string;
  language: string; cover: boolean; video: boolean; instrumental: boolean; pitch: boolean; fav: boolean; live?: boolean;
}
interface Airplay { enabled: boolean; running: boolean; error: string; name: string; title: string; artist: string; waiting: boolean }
interface Bluetooth {
  supported: boolean; enabled: boolean; error: string; phones: string[]; connected: string | null;
  waiting: boolean; cable: string; default_out: string; route_ok: boolean; notice: string;
}
interface Job { id: number; song_id: string; title: string; status: "queued" | "running" | "done" | "failed"; progress: number; error: string }
interface Item { qid: number; singer: string; avatar: string; from: string; song: SongPub | null }
interface State {
  stream?: unknown;
  now: Item | null; queue: Item[]; playing: boolean; loading: boolean; dual: boolean; original: boolean; load_error: string; gain: number;
  phones: number; art_revision?: number; library_size: number; favorites: number; music_dir: string | null; audio_open: boolean;
  theme: string; live: string | null; airplay: Airplay; bluetooth: Bluetooth; live_device: string | null; live_channel: number;
  jobs: Job[]; separator: string | null; separator_gpu: string | null; separator_threads: number;
  sep_while_singing: boolean; sep_waiting: boolean; upload_ok: boolean;
}
interface Status {
  open: boolean; playing: boolean; position: number; duration: number; sample_rate: number;
  buffer_frames: number; stream_latency: number; in_channels: number; level1: number; level2: number;
  latency_state: number; latency_ms: number; xruns: number;
  live: boolean; live_fill_ms: number; live_level: number; live_underruns: number; live_device: boolean;
  api: string; input_name: string;
}
interface PhoneInfo { ok: boolean; url: string; qr_svg: string; error: string; local_base: string; key: string }
interface TvStatus { mode: "fullscreen" | "preview" | "none"; monitor?: string; monitors: number }
interface Artist { name: string; count: number; cover: string | null }

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const esc = (s: string) => String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);
const fmt = (t: number) => `${Math.floor(t / 60)}:${String(Math.floor(t % 60)).padStart(2, "0")}`;
const store = {
  get(k: string) { try { return localStorage.getItem(k); } catch { return null; } },
  set(k: string, v: string) { try { localStorage.setItem(k, v); } catch { /* ignore */ } },
};

const ICON = {
  play: '<svg viewBox="0 0 24 24"><path class="fill" d="M7 4.5v15l12-7.5z"/></svg>',
  pause: '<svg viewBox="0 0 24 24"><path class="fill" d="M6 4h4v16H6zM14 4h4v16h-4z"/></svg>',
  plus: '<svg viewBox="0 0 24 24"><path d="M12 5v14M5 12h14"/></svg>',
  check: '<svg viewBox="0 0 24 24"><path d="M5 12.5l4.5 4.5L19 7.5"/></svg>',
  heart: '<svg viewBox="0 0 24 24"><path d="M12 20s-7-4.4-7-10a4 4 0 0 1 7-2.6A4 4 0 0 1 19 10c0 5.6-7 10-7 10z"/></svg>',
  arrow: '<svg viewBox="0 0 24 24"><path d="M7 17L17 7M9 7h8v8"/></svg>',
  mic: '<svg viewBox="0 0 24 24"><rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5 11a7 7 0 0 0 14 0M12 18v3"/></svg>',
  people: '<svg viewBox="0 0 24 24"><circle cx="9" cy="8" r="3.5"/><path d="M2.5 20a6.5 6.5 0 0 1 13 0"/><circle cx="17" cy="9" r="2.5"/><path d="M17 14.5a5 5 0 0 1 4.5 5"/></svg>',
  clock: '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/></svg>',
  notes: '<svg viewBox="0 0 24 24"><path d="M9 18V6l11-2v12"/><circle cx="6.5" cy="18" r="2.5"/><circle cx="17.5" cy="16" r="2.5"/></svg>',
  list: '<svg viewBox="0 0 24 24"><path d="M4 6h11M4 12h11M4 18h7M18 14v6M15 17h6"/></svg>',
};

// ---------- app state ----------

let state: State | null = null;
let phone: PhoneInfo | null = null;
let mediaBase = "";
let key = "";
let page = "all";
let pageIndex = 0;
let artistFilter = "";
let duration = 0;

const art = (s: { id: string; title: string; cover?: boolean } | null | undefined, cls = "") => artHtml(s, mediaBase, key, cls);

function send(cmd: Record<string, unknown>) {
  return invoke("command", { cmd }).catch((e) => toast(String(e)));
}

let toastTimer = 0;
function toast(msg: string) {
  const t = $("toast");
  t.textContent = msg;
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => (t.hidden = true), 1800);
}

function singer() {
  return $<HTMLInputElement>("singer").value.trim();
}

function addSong(id: string, title: string) {
  send({ cmd: "add", song_id: id, singer: singer(), front: false });
  toast(`已點：${title}`);
}

function queued(id: string) {
  return !!state && (state.now?.song?.id === id || state.queue.some((q) => q.song?.id === id));
}

// ---------- pages ----------

const PAGES: Record<string, { title: string; sub: string; view: string }> = {
  all: { title: "全部歌曲", sub: "點封面開唱，＋ 加入已點歌曲", view: "all" },
  recent: { title: "最近唱過", sub: "接著上一首的心情", view: "recent" },
  fav: { title: "我的收藏", sub: "每次都想唱的歌", view: "fav" },
  new: { title: "新加入", sub: "按加入歌庫的時間排列", view: "new" },
  search: { title: "搜尋結果", sub: "", view: "all" },
  artist: { title: "", sub: "歌手專場", view: "artist" },
};

function go(p: string, opts: { artist?: string; keepSearch?: boolean } = {}) {
  clearTimeout(searchTimer);
  page = p;
  if(p==="all"||p==="artists"){artistFilter="";artistQuery="";artistIndex=0;}
  $<HTMLInputElement>("search").placeholder="搜歌名或歌手";
  pageIndex = 0;
  if (opts.artist !== undefined) artistFilter = opts.artist;
  if (!opts.keepSearch && p !== "search") {
    $<HTMLInputElement>("search").value = "";
    $("search-clear").hidden = true;
  }
  document.querySelectorAll<HTMLButtonElement>("#nav button").forEach((b) => {
    const target = p === "artist" ? "artists" : p === "search" ? "" : p;
    b.classList.toggle("on", b.dataset.page === target);
  });
  render();
}

const facets:Record<string,string> = {
  lang:"全部語言|zh:國語|yue:粵語",
  kind:"歌手分組|male:男歌手|female:女歌手|band:樂團組合|duet:合作歌手|other:未分類",
  style:"全部風格|love:情歌選唱|duo:合唱對唱|rock:搖滾選唱|rnb:R&B 選唱|dance:舞曲選唱|folk:民謠選唱|chinese:中國風|rap:說唱|film:影視歌曲|live:現場版|pop:其他流行",
  era:"全部年代|pre80:1980 前|1980:80 年代|1990:90 年代|2000:00 年代|2010:10 年代|2020:20 年代|undated:年代待考",
  hot:"熱門優先|ktv:KTV 點播榜|charts:有榜單紀錄|unranked:暫無排名"
};
const chosen:Record<string,string>={};
const groupFilter=()=>Object.values(chosen).filter(Boolean).join("|");
function groupBar() {
  const tools=document.createElement("div");
  tools.className="group-tools";
  for(const [key,choices] of Object.entries(facets)){
    const [intro,...values]=choices.split("|");
    const select=document.createElement("select");
    select.setAttribute("aria-label",intro);
    select.dataset.group=key;
    select.add(new Option(intro,""));
    for(const value of values){
      const [id,name]=value.split(":");
      select.add(new Option(name,id));
    }
    select.value=chosen[key]||"";
    select.classList.toggle("active",!!select.value);
    select.onchange=()=>{chosen[key]=select.value; pageIndex=0;void render();};
    tools.append(select);
  }
  const reset=document.createElement("button");
  reset.textContent="重設";
  reset.onclick=()=>{for(const k of Object.keys(chosen))delete chosen[k];pageIndex=0;void render();};
  tools.append(reset);
  $("grid").before(tools);
  document.dispatchEvent(new Event("kara-sync"));
}
interface Results<T> { total: number; items: T[] }
async function fetchSongs(view: string, q = "", artist = "", offset = 0, limit = 24, filters="") {
  const read = (offset:number,limit:number) => invoke<Results<SongPub>>("library",{q,view,artist,offset,limit,filters});
  if(view==="new") return read(offset,limit);
  // Sorted catalogs put demo tracks last (tier 9). History uses play order.
  if(view==="recent" || view==="fav"){
    const rows:SongPub[]=[];
    for(let i=0;;i+=256){
      const chunk=await read(i,256);
      rows.push(...chunk.items.filter(s=>!s.demo));
      if(i+256>=chunk.total) break;
    }
    return {total:rows.length,items:rows.slice(offset,offset+limit)};
  }
  const data=await read(offset,limit);
  const tail=offset+data.items.length===data.total && data.items.length>=2 ? data : await read(Math.max(0,data.total-2),2);
  return {total:data.total-tail.items.filter(s=>s.demo).length,items:data.items.filter(s=>!s.demo)};
}
function fetchArtists(offset = 0, limit = 0, filters="") {
  return invoke<Results<Artist>>("artists", { offset, limit, filters });
}

function songCard(s: SongPub): string {
  const badges = [
    s.format === "ultrastar" ? '<span class="badge-s lime">歌譜</span>' : s.lyrics ? '<span class="badge-s">歌詞</span>' : "",
    s.format==="bilibili" ? '<span class="badge-s">B 站</span>' : s.id.startsWith("k") ? '<span class="badge-s lime">KTV</span>' : s.video ? '<span class="badge-s">MV</span>' : "",
    s.demo ? '<span class="badge-s">示範</span>' : "",
    s.language ? '<span class="badge-s">' + esc(s.language) + '</span>' : "",
    s.instrumental && !s.demo ? '<span class="badge-s">伴奏</span>' : "",
  ].join("");
  const job = state?.jobs.find((j) => j.song_id === s.id && (j.status === "queued" || j.status === "running"));
  const sep = s.format==="bilibili" || s.demo || s.instrumental || s.id.startsWith("k") ? "" : job
    ? `<span class="sep-btn busy">去人聲 ${job.status === "running" ? Math.round(job.progress * 100) + "%" : "排隊中"}</span>`
    : `<button class="sep-btn" data-sep="${s.id}" title="用 AI 去掉原唱人聲，做成伴奏">去人聲</button>`;
  return `
  <div class="card record">
    <div class="cover" title="加入已點" data-add="${s.id}" data-title="${esc(s.title)}">
      ${art(s)}
      ${s.rank?'<span class="chart-label" title="'+esc(s.rank_info||s.rank)+'">'+esc(s.rank)+'</span>':""}
      <div class="badges">${badges}</div>
      <button class="heart ${s.fav ? "on" : ""}" data-fav="${s.id}" title="收藏">${ICON.heart}</button>

      ${sep}
    </div>
    <div class="body" data-add="${s.id}" data-title="${esc(s.title)}">
      <div class="meta"><div class="t">${esc(s.title)}</div><div class="a">${esc(s.artist || "未知歌手")}</div></div>
      <button class="add ${queued(s.id) ? "done" : ""}" data-add="${s.id}" data-title="${esc(s.title)}" title="加入已點">${queued(s.id) ? ICON.check : ICON.plus}</button>
    </div>
  </div>`;
}

/** How many cards of a given aspect fit the box without scrolling. */
function squareGrid(grid:HTMLElement) {
  const w = grid.clientWidth - 12, h = grid.clientHeight - 12;
  const cols = Math.max(1,Math.floor((w+16)/Math.min(186,Math.max(155,h+16))));
  const size = (w+16)/cols-16;
  const rows = Math.max(1,Math.floor((h+16)/Math.min(size+16,174)));
  const side = Math.floor(Math.min(size, (h+16)/rows-16));
  grid.style.setProperty("--side",Math.max(110,side)+"px");
  grid.classList.add("squares");
  return {cols,per:cols*rows};
}

function fit(box: HTMLElement, minW: number, aspect: number, extraH: number, gap = 16) {
  const w = box.clientWidth, h = box.clientHeight;
  const cols = Math.max(1, Math.floor((w + gap) / (minW + gap)));
  const cw = (w - gap * (cols - 1)) / cols;
  const ch = cw / aspect + extraH;
  const rows = Math.max(1, Math.floor((h + gap) / (ch + gap)));
  return { cols, rows, per: cols * rows };
}

/* Two independently browsable panes. Artist lookup is cached because the
   desktop artist command accepts offsets and facets, but no search string. */
const splitPage=()=>["all","artists","artist"].includes(page);
let artistIndex=0, artistQuery="", artistStamp="", trackStamp="", artistRun=0;
let directory:{key:string;rows:Promise<Artist[]>}|undefined;
function artistDirectory(){
  const key=JSON.stringify([state?.music_dir,state?.library_size,state?.art_revision]);
  if(directory?.key===key)return directory.rows;
  const rows=(async()=>{
    const list:Artist[]=[];
    for(;;){
      const chunk=await fetchArtists(list.length,256);
      list.push(...chunk.items);
      if(!chunk.items.length||list.length>=chunk.total)break;
    }
    return list.filter(a=>a.name!=="Kara 示範");
  })();
  directory={key,rows};
  return rows;
}
function selectArtist(name:string){
  artistFilter=name;
  page=name?"artist":"all";
  pageIndex=0;
  clearTimeout(searchTimer);
  $<HTMLInputElement>("search").value="";
  $("search-clear").hidden=true;
  document.querySelectorAll<HTMLButtonElement>("#nav button").forEach(b=>b.classList.toggle("on",b.dataset.page===(name?"artists":"all")));
  void render();
}
async function paintDirectory(){
  const run=++artistRun, box=$("artist-rows"), per=36;
  const norm=(v:string)=>v.normalize("NFKC").toLowerCase().replace(/\s+/g,"");
  const q=norm(artistQuery);
  let artists:Artist[];
  try{artists=await artistDirectory()}catch{
    if(box.isConnected&&run===artistRun){directory=undefined;box.textContent="歌手載入失敗，請重新搜尋"}
    return;
  }
  if(!box.isConnected||run!==artistRun)return;
  const found=q?artists.filter(a=>norm(a.name).includes(q)):artists;
  const pages=Math.max(1,Math.ceil(found.length/per));
  artistIndex=Math.max(0,Math.min(artistIndex,pages-1));
  const stamp=JSON.stringify([directory?.key,artistIndex,q]);
  $("artist-every").classList.toggle("selected",!artistFilter);
  if(stamp!==artistStamp){
    artistStamp=stamp;
    box.innerHTML=found.slice(artistIndex*per,(artistIndex+1)*per).map(a=>
      `<button class="desk-artist" data-desk-artist="${esc(a.name)}" title="${esc(a.name)}">${art(a.cover?{id:a.cover,title:a.name,cover:true}:{id:"artist:"+a.name,title:a.name})}<b>${esc(a.name)}</b><small>${a.count} 首</small></button>`
    ).join("")||'<p class="desk-empty">沒有符合的歌手</p>';
    box.scrollTop=0;
    $("artist-pager").innerHTML=`<button aria-label="上一頁歌手" ${artistIndex?"":"disabled"}>‹</button><span>${artistIndex+1} / ${pages}</span><button aria-label="下一頁歌手" ${artistIndex+1<pages?"":"disabled"}>›</button>`;
    const [prev,next]=$("artist-pager").querySelectorAll("button");
    prev.onclick=()=>{artistIndex--;void paintDirectory()};
    next.onclick=()=>{artistIndex++;void paintDirectory()};
  }
  box.querySelectorAll<HTMLButtonElement>("button").forEach(b=>b.classList.toggle("selected",b.dataset.deskArtist===artistFilter));
}
function deskRow(s:SongPub,index:number){
  const id=esc(s.id),title=esc(s.title),inQueue=queued(s.id),active=state?.now?.song?.id===s.id;
  const attrs=`data-add="${id}" data-title="${title}"`;
  const sep=!s.id.startsWith("k")&&!s.instrumental&&s.format!=="bilibili"?`<button data-sep="${id}">去人聲</button>`:"";
  return `<div class="desk-row">
    <span class="desk-no">${index+1}</span>
    <button class="desk-title" ${attrs} title="${title} · ${esc(s.artist)}" ${inQueue?"disabled":""}><b>${title}</b><small>${esc(s.artist||"未知歌手")}</small></button>
    <span class="desk-rank" title="${esc(s.rank_info||"")}">${esc(s.rank||"")}</span>
    <small class="desk-lang">${esc(s.language||"")}</small>${sep}
    <button class="desk-love ${s.fav?"selected":""}" data-fav="${id}" aria-pressed="${s.fav}" aria-label="收藏 ${title}" title="收藏">${ICON.heart}</button>
    <button class="desk-next" data-desk-next="${id}" data-title="${title}" ${active?"disabled":""}>插隊</button>
    <button class="desk-add" ${attrs} ${inQueue?"disabled":""}>${active?"播放中":inQueue?"已點":"＋ 點歌"}</button>
  </div>`;
}
async function renderDesk(c:HTMLElement,seq:number){
  if(!$("desk-split")){
    artistStamp=trackStamp="";
    c.innerHTML=`<div id="desk-split"><section class="desk-left">
      <input type="search" id="artist-query" aria-label="搜尋歌手" placeholder="搜尋歌手" autocomplete="off">
      <button id="artist-every">全部歌曲 <span>›</span></button>
      <div id="artist-rows"></div><div id="artist-pager" class="pager"></div>
    </section><section class="desk-right">
      <div class="desk-head"><h2 id="desk-name"></h2><small id="desk-total"></small><div class="pager" id="pager"></div></div>
      <div id="grid" class="desk-tracks"></div>
    </section></div>`;
    const input=$<HTMLInputElement>("artist-query");
    input.value=artistQuery;
    input.oninput=()=>{artistQuery=input.value;artistIndex=0;void paintDirectory()};
    $("artist-every").onclick=()=>{artistIndex=0;input.value=artistQuery="";selectArtist("")};
    $("artist-rows").onclick=e=>{
      const row=(e.target as HTMLElement).closest<HTMLButtonElement>("[data-desk-artist]");
      if(row)selectArtist(row.dataset.deskArtist!);
    };
    groupBar();
  }
  void paintDirectory();
  const search=$<HTMLInputElement>("search"),q=search.value.trim(),per=40;
  search.placeholder=artistFilter?"在此歌手中搜尋歌曲":"搜歌名或歌手";
  $("desk-name").textContent=artistFilter||"全部歌曲";
  $("desk-name").title=artistFilter;
  const grid=$("grid"),filter=groupFilter();
  const stamp=JSON.stringify([artistFilter,q,filter,pageIndex]);
  if(trackStamp!==stamp){grid.scrollTop=0;grid.replaceChildren();$("desk-total").textContent="載入中…";$("pager").replaceChildren()}
  const result=await fetchSongs(artistFilter?"artist":"all",q,artistFilter,pageIndex*per,per,filter);
  if(seq!==renderSeq||!grid.isConnected)return;
  if(pageIndex&&pageIndex*per>=result.total){pageIndex=0;return void render()}
  const top=grid.scrollTop;
  trackStamp=stamp;
  $("desk-total").textContent=result.total.toLocaleString()+" 首";
  grid.innerHTML=result.items.map((s,i)=>deskRow(s,i+pageIndex*per)).join("")||
    '<div class="desk-empty">沒有符合的歌曲，請調整搜尋或分類條件。</div>';
  grid.scrollTop=top;
  renderPager(Math.ceil(result.total/per));
}

let renderSeq = 0;
async function render(): Promise<void> {
  const seq = ++renderSeq;
  const c = $("content");
  if (page === "bili") return renderBili(c);
  if (page === "home") return renderHome(c, seq);
  if(splitPage()){
    document.querySelectorAll<HTMLButtonElement>("#nav button").forEach(b=>b.classList.toggle("on",b.dataset.page===(page==="all"?"all":"artists")));
    try{await renderDesk(c,seq)}catch(e){if(seq===renderSeq)toast(String(e))}
    return;
  }

  const meta = PAGES[page] ?? PAGES.all;
  const q = page === "search" ? $<HTMLInputElement>("search").value : "";
  const title = page === "artist" ? `${artistFilter} 專場` : page === "search" ? `搜尋「${q}」` : meta.title;
  const sub = page === "search" ? `搜尋中…` : meta.sub;
  c.innerHTML = `
    <div class="section-h">
      <div><h2>${esc(title)}</h2><div class="sub">${esc(sub)}</div></div>
      <div class="pager" id="pager"></div>
    </div>
    <div class="grid" id="grid"></div>`;
  if (page === "search") {
    const b=document.createElement("button");
    b.className="pill bili";
    b.textContent="去 B 站搜";
    b.onclick=openBili;
    c.querySelector(".section-h")!.insertBefore(b,$("pager"));
  }
  const grouped=page==="all" || page==="artist";
  if (grouped) groupBar();
  if (page==="artist"){
    const back=document.createElement("button");
    back.className="pill";back.textContent="‹ 返回歌手";
    back.onclick=()=>go("artists");
    c.querySelector(".section-h")!.prepend(back);
  }
  const grid = $("grid");
  const { cols, per } = squareGrid(grid);
  const { items: songs, total } = await fetchSongs(meta.view, q, artistFilter, pageIndex * per, per,grouped?groupFilter():"");
  if (seq !== renderSeq) return;
  if (total && !songs.length) { pageIndex = 0; await render(); return; }
  if (grouped) c.querySelector(".sub")!.textContent=total+" 首 · 點播榜優先，年代參考專輯與榜年，曲風含歌手選集";
  if (page === "search") c.querySelector(".sub")!.textContent = "找到 " + total + " 首";
  if (!songs.length) {
    grid.outerHTML = `<div class="empty"><b>這裡還沒有歌曲</b><span>${
      grouped && groupFilter() ? "沒有符合條件的歌曲，請重設或放寬篩選" : page === "search" ? "本機沒有找到，按上方「去 B 站搜」選擇影片即可排隊" : page === "fav" ? "在歌曲封面右上角點愛心收藏" : page === "recent" ? "唱過的歌會出現在這裡" : "到「聲音設定 → 歌庫」選擇歌庫資料夾"
    }</span></div>`;
    return;
  }
  grid.style.gridTemplateColumns = `repeat(${cols}, minmax(0, 1fr))`;
  const pages = Math.ceil(total / per);
  pageIndex = Math.min(pageIndex, pages - 1);
  grid.innerHTML = songs.map(songCard).join("");
  renderPager(pages);
}

function renderPager(pages: number) {
  const p = $("pager");
  if (pages <= 1) { p.innerHTML = ""; return; }
  p.innerHTML = `<button id="pg-prev" ${pageIndex === 0 ? "disabled" : ""}>‹</button><span>${pageIndex + 1} / ${pages}</span><button id="pg-next" ${pageIndex >= pages - 1 ? "disabled" : ""}>›</button>`;
  $("pg-prev").onclick = () => { pageIndex--; render(); };
  $("pg-next").onclick = () => { pageIndex++; render(); };
}

async function renderHome(c: HTMLElement, seq: number) {
  const [catalog, history, artists] = await Promise.all([fetchSongs("all"), fetchSongs("recent"), fetchArtists()]);
  const all = catalog.items, recent = history.items;
  if (seq !== renderSeq) return;
  const featured = state?.now?.song ?? recent[0] ?? all.find((s) => !s.demo) ?? all[0];
  const same = all.filter((s) => featured && s.artist === featured.artist && s.id !== featured.id).slice(0, 3).map((s) => s.title);
  c.innerHTML = `
    <div class="board">
      <div class="hero" data-hero="${featured?.id ?? ""}">
        ${art(featured)}
        <span class="tag">${state?.now ? "正在演唱" : "今晚，唱個盡興。"}</span>
        <h1>${esc(featured?.title ?? "歡迎來到 Kara")}</h1>
        <div class="sub">${esc(featured ? featured.artist + (same.length ? " · " + same.join(" · ") : "") : "先到聲音設定選擇歌庫資料夾")}</div>
        ${featured ? `<div class="acts"><button class="btn-lime" data-add="${featured.id}" data-title="${esc(featured.title)}">點這首</button>${
          (featured.artist_names ?? []).map(name => `<button class="btn-soft" data-artist="${esc(name)}">${esc(name)} 專場</button>`).join("")}</div>` : ""}
      </div>
      <div class="col">
        <button class="tile teal" data-go="artists"><div class="ti">${ICON.people}${ICON.arrow}</div><h3>歌手選歌</h3><p>${artists.total} 位歌手</p></button>
        <button class="tile qr" data-open="phone"><div class="qr">${phone?.qr_svg ?? ""}</div><div><h3>掃碼點歌</h3><p>手機連同一個 Wi-Fi<br/>就能點歌和控制</p></div></button>
      </div>
      <div class="col">
        <button class="tile lime" data-go="all"><div class="ti">${ICON.notes}${ICON.arrow}</div><h3>分類點歌</h3><p>${catalog.total} 首可唱</p></button>
        <div class="row2">
          <button class="tile indigo small" data-go="recent"><div class="ti">${ICON.clock}</div><h3>最近唱過</h3><p>${history.total} 首</p></button>
          <button class="tile rose small" data-go="fav"><div class="ti">${ICON.heart}</div><h3>我的收藏</h3><p>${state?.favorites ?? 0} 首</p></button>
        </div>
      </div>
    </div>
    <div class="section-h"><div><h2>開口就會唱</h2><div class="sub">${recent.length ? "最近唱過和榜單熱門歌曲" : "從這裡挑一首開始"}</div></div>
      <button class="more" data-go="all">全部歌曲 →</button></div>
    <div class="grid one-row" id="grid"></div>`;
  const grid = $("grid");
  const cols = Math.max(1, Math.ceil((grid.clientWidth + 16) / Math.min(240,Math.max(152,innerHeight-528))));
  const per = cols;
  grid.style.gridTemplateColumns = `repeat(${cols}, minmax(0, 1fr))`;
  const pick: SongPub[] = [];
  for (const s of [...recent, ...all.filter(s => !s.demo), ...all.filter(s => s.demo)]) if (!pick.some((p) => p.id === s.id)) pick.push(s);
  grid.innerHTML = pick.slice(0, per).map(songCard).join("");
}

async function renderArtists(c: HTMLElement, seq: number) {
  c.innerHTML = `
    <div class="section-h"><div><h2>按歌手點歌</h2><div class="sub">點進專場，挑一首最想唱的</div></div><div class="pager" id="pager"></div></div>
    <div class="grid" id="grid"></div>`;
  groupBar();
  const grid = $("grid");
  const { cols, per } = squareGrid(grid);
  const { items: artists, total } = await fetchArtists(pageIndex * per, per,groupFilter());
  if (seq !== renderSeq) return;
  c.querySelector(".sub")!.textContent=total+" 位 · 按符合條件的熱門曲目排序";
  if (total && !artists.length) { pageIndex = 0; await render(); return; }
  if (!artists.length) {
    grid.outerHTML = '<div class="empty"><b>沒有符合條件的歌手</b><span>請重設或放寬篩選</span></div>';
    return;
  }
  grid.style.gridTemplateColumns = `repeat(${cols}, minmax(0, 1fr))`;
  const pages = Math.ceil(total / per);
  pageIndex = Math.min(pageIndex, pages - 1);
  grid.innerHTML = artists.map((a) => `
    <button class="card artist-card portrait" data-artist="${esc(a.name)}"><div class="cover">
      ${art(a.cover ? { id: a.cover, title: a.name, cover: true } : { id: "artist:" + a.name, title: a.name })}
      <div class="name"><b>${esc(a.name)}</b><span>${a.count} 首</span></div>
    </div></button>`).join("");
  renderPager(pages);
}

// ---------- clicks ----------

$("content").addEventListener("click", (e) => {
  const el = e.target as HTMLElement;
  const online = el.closest<HTMLButtonElement>("[data-bv]");
  if (online) {
    const search=currentSearch;
    if (page!=="bili" || !search || search.sending) return;
    const id=online.dataset.bv!;
    if (search.multi) {
      if (!search.selected.delete(id)) search.selected.set(id,online.title);
      renderBili($("content"));
    } else void requestBili(id,online.title);
    return;
  }
  const front=el.closest<HTMLElement>("[data-desk-next]");
  if(front){
    const id=front.dataset.deskNext!,entry=state?.queue.find(x=>x.song?.id===id);
    const cmd=entry?{cmd:"move",qid:entry.qid,delta:-1000}:{cmd:"add",song_id:id,front:true,singer:singer()};
    void invoke("command",{cmd}).then(()=>toast("已插隊 · "+front.dataset.title),e=>toast(String(e)));
    return;
  }
  const sepBtn = el.closest<HTMLElement>("[data-sep]");
  if (sepBtn) { send({ cmd: "separate", song_id: sepBtn.dataset.sep }).then(() => toast("開始去人聲，完成後自動換成伴奏")); return; }
  const fav = el.closest<HTMLElement>("[data-fav]");
  if (fav) { send({ cmd: "favorite", song_id: fav.dataset.fav }).then(() => render()); return; }
  const add = el.closest<HTMLElement>("[data-add]");
  if (add) { addSong(add.dataset.add!, add.dataset.title ?? ""); return; }
  const ar = el.closest<HTMLElement>("[data-artist]");
  if (ar) { if(page!=="artists")for(const k of Object.keys(chosen))delete chosen[k]; go("artist", { artist: ar.dataset.artist! }); return; }
  const g = el.closest<HTMLElement>("[data-go]");
  if (g) { go(g.dataset.go!); return; }
  if (el.closest("[data-open=phone]")) openDrawer("phone");
});

$("nav").addEventListener("click", (e) => {
  const b = (e.target as HTMLElement).closest<HTMLButtonElement>("button");
  if (b?.dataset.page) go(b.dataset.page);
});

async function requestBili(link:string,title=""){
  try {
    await invoke("command",{cmd:{cmd:"add_bili",link,title,singer:singer(),front:false}});
    toast("已點 · "+(title || "B 站影片"));
  } catch(e){toast(String(e));}
}
type VideoRow = [id:string, title:string, cover:string, duration:string, author:string];
type BiliSearch = {
  query:string; rows?:VideoRow[]; error?:string;
  multi:boolean; selected:Map<string,string>; sending?:boolean;
};
let autoKtv=store.get("kara.bili.ktv")!=="0";
async function queueSelection(search:BiliSearch) {
  if (search.sending || !search.selected.size) return;
  search.sending=true;
  const items=[...search.selected];
  try {
    await invoke("command",{cmd:{cmd:"add_bili_batch",items,singer:singer()}});
    search.selected.clear();
    search.multi=false;
    toast("已按順序點播 "+items.length+" 首");
  } catch(e) { toast(String(e)); }
  finally {
    search.sending=false;
    if (page==="bili" && currentSearch===search) renderBili($("content"));
  }
}
let currentSearch:BiliSearch | undefined;

async function openBili(){
  const q=$<HTMLInputElement>("search").value.trim();
  if (/^(BV[a-zA-Z0-9]{10}$|https:\/\/)/.test(q)) {void requestBili(q);return;}
  const raw=q || "伴奏";
  const query=autoKtv && !/ktv/i.test(raw.normalize("NFKC")) ? raw+" KTV" : raw;
  if (currentSearch?.query===query && !currentSearch.error && !currentSearch.rows) {
    go("bili",{keepSearch:true});
    return;
  }
  const search:BiliSearch={query,multi:false,selected:new Map()};
  currentSearch=search;
  go("bili",{keepSearch:true});
  try {
    search.rows=await invoke<VideoRow[]>("bili_search",{query});
  } catch (e) {search.error=String(e);}
  if (page==="bili" && currentSearch===search) void render();
}

function renderBili(c:HTMLElement){
  const search=currentSearch!;
  const {rows,query,error}=search;
  const count=search.selected.size;
  const hint=search.multi ? "按選取順序加入隊尾 · 可跨頁選擇" : error ? "搜尋暫時不可用" : rows ? "B 站 · "+rows.length+" 個影片　點選影片加入已點歌曲" : "正在搜尋 B 站…";
  c.innerHTML=`<div class="section-h online-head">
    <div><h2>搜尋「${esc(query)}」</h2><div class="sub">${hint}</div></div>
    <button id="auto-ktv" class="pill bili" role="switch" aria-checked="${autoKtv}" title="只影響 B 站搜尋">自動加 KTV</button>
    ${rows?.length?'<button id="pick-many" class="pill">'+(search.multi?'取消':'多選')+'</button>':''}
    ${search.multi?'<button id="add-many" class="pill" '+(!count||search.sending?'disabled':'')+'>點播 '+count+' 首</button>':''}
    <button id="local-results" class="pill bili">返回本機</button>
    <div class="pager" id="pager"></div>
    </div><div class="grid" id="grid"></div>`;
  $("auto-ktv").onclick=()=>{
    autoKtv=!autoKtv;
    store.set("kara.bili.ktv",autoKtv?"1":"0");
    void openBili();
  };
  if (rows?.length) $("pick-many").onclick=()=>{
    if(search.sending)return;
    search.multi=!search.multi;
    search.selected.clear();
    renderBili(c);
  };
  if(search.multi) $("add-many").onclick=()=>void queueSelection(search);
  $("local-results").onclick=()=>go($<HTMLInputElement>("search").value?"search":"home",{keepSearch:true});
  const grid=$("grid");
  if (!rows?.length) {
    const pending=!error && !rows;
    grid.className="empty";
    grid.innerHTML=pending ? '<b>正在搜尋 B 站…</b><span>可以繼續操作右側歌單</span>' :
      `<b>${error?"暫時無法取得影片":"沒有符合的影片"}</b><span>${esc(error || "試試歌名加「伴奏」或「KTV」")}</span><button class="pill bili" id="retry-bili">重新搜尋</button>`;
    if (!pending) $("retry-bili").onclick=openBili;
    return;
  }
  const {cols,per}=fit(grid,190,16/9,84);
  const pages=Math.ceil(rows.length/per);
  pageIndex=Math.min(pageIndex,pages-1);
  grid.style.gridTemplateColumns=`repeat(${cols},minmax(0,1fr))`;
  grid.innerHTML=rows.slice(pageIndex*per,(pageIndex+1)*per).map(([id,title,cover,time,author])=>{
    const rank=[...search.selected.keys()].indexOf(id)+1;
    const done=search.multi ? rank>0 : queued("bili:"+id+":1");
    const poster=cover ? `<img src="${esc(cover)}" alt="" referrerpolicy="no-referrer" />` : "";
    return `<button class="card online-card" ${search.multi?'aria-pressed="'+done+'"':""} data-bv="${esc(id)}" title="${esc(title)}">
      <span class="cover">${art({id,title})}${poster}
        ${time?`<span class="online-time">${esc(time)}</span>`:""}
      </span>
      <span class="body"><span class="meta"><span class="t">${esc(title)}</span>
      <span class="a">${esc(author||"哔哩哔哩")}</span></span>
      <span class="add ${done?"done":""}">${search.multi ? rank || "＋" : done?ICON.check:ICON.plus}</span></span>
    </button>`;
  }).join("");
  grid.querySelectorAll("img").forEach(img=>{
    img.addEventListener("error",()=>img.remove());
    if(img.complete&&!img.naturalWidth)img.remove();
  });
  renderPager(pages);
}
$("bili").onclick=openBili;
$("bili").title="輸入歌名搜尋 B 站，也可貼上影片連結或 BV 號";
let searchTimer = 0;
$("search").addEventListener("input", () => {
  const v = $<HTMLInputElement>("search").value;
  $("search-clear").hidden = !v;
  clearTimeout(searchTimer);
  if(splitPage()){pageIndex=0;searchTimer=window.setTimeout(()=>void render(),110);return;}
  searchTimer = window.setTimeout(() => (v ? go("search", { keepSearch: true }) : go("home")), 85);
});
$("search-clear").onclick = () => {
  if(!splitPage())return go("home");
  clearTimeout(searchTimer);
  $<HTMLInputElement>("search").value="";
  $("search-clear").hidden=true;
  pageIndex=0;void render();
};

let resizeTimer = 0;
window.addEventListener("resize", () => {
  clearTimeout(resizeTimer);
  resizeTimer = window.setTimeout(render, 120);
});

// ---------- queue ----------

function renderQueue(s: State) {
  const q = s.queue;
  $("queue-count").textContent = String(q.length);
  $("btn-clear").hidden = !q.length;
  $("queue").innerHTML = q.length
    ? q.map((it, i) => `
      <li>
        <span class="n">${String(i + 1).padStart(2, "0")}</span>
        ${art(it.song)}
        <div class="meta"><div class="t">${esc(it.song?.title ?? "?")}</div>
          <div class="s">${esc(it.avatar)} ${esc(it.singer)} · 點歌</div></div>
        <div class="acts">
          <button data-top="${it.qid}" title="插隊到下一首" aria-label="插隊到下一首" ${i === 0 ? "hidden" : ""}>⤒</button>
          <button data-down="${it.qid}" title="往後" ${i === q.length - 1 ? "hidden" : ""}>↓</button>
          <button data-del="${it.qid}" title="刪除">✕</button>
        </div>
      </li>`).join("")
    : `<li class="queue-empty">${ICON.list}<b>點幾首喜歡的歌</b><span>點歌曲旁的 ＋ 加入這裡</span></li>`;
  $("btn-next").textContent = s.now ? (q.length ? "切到下一首" : "結束這首") : q.length ? "開始歡唱" : "先點一首歌";
}

$("queue").addEventListener("click", (e) => {
  const b = (e.target as HTMLElement).closest("button");
  if (!b) return;
  const d = b.dataset;
  if (d.top) send({ cmd: "move", qid: +d.top, delta: -1000 });
  if (d.down) send({ cmd: "move", qid: +d.down, delta: 1 });
  if (d.del) send({ cmd: "remove", qid: +d.del });
});
$("btn-clear").onclick = () => send({ cmd: "clear" });
$("btn-next").onclick = () => send({ cmd: state?.now ? "skip" : "toggle" });
$<HTMLInputElement>("singer").value = store.get("kara.singer") ?? "";
$("singer").addEventListener("change", () => store.set("kara.singer", singer()));

// ---------- state / player ----------

const syncVocals = rememberVocals(store, (qid,original) => {
  void send({cmd:"vocal",qid,original});
});

function renderState(s: State) {
  syncVocals(s);
  const prev = state;
  state = s;
  const themeChanged = applyTheme(s.theme) !== prev?.theme;
  if (themeChanged) renderThemes();
  setAmbient(s.now?.song ? artSlot(s.now.song.id) : null);
  renderQueue(s);
  const now = s.now;
  $("np-art").outerHTML = art(now?.song, "np-art").replace('class="art np-art"', 'class="art np-art" id="np-art"');
  $("np-title").textContent = now?.song?.title ?? "點一首，開始今天的演唱";
  $("np-sub").textContent = now?.song
    ? s.loading ? (now.song.id.startsWith("k") ? "準備影片與音軌中…" : "準備音訊中…") : now.song.live ? `臨時歌曲 · ${now.song.artist} · 按切歌結束` : `${now.song.artist || "未知歌手"} · ${now.avatar} ${now.singer} 點歌`
    : "你的私人 KTV";
  renderLive(s, prev);
  $("vocal-controls").hidden = !s.dual;
  $("btn-vocal").textContent = s.original ? "原唱" : "伴奏";
  $("btn-vocal").setAttribute("aria-pressed", String(s.original));
  $("btn-toggle").innerHTML = s.playing ? ICON.pause : ICON.play;
  const g = $<HTMLInputElement>("gain");
  if (document.activeElement !== g) g.value = String(Math.round(s.gain * 100));
  $("phone-label").textContent = s.phones ? `手機 ${s.phones} 支` : "手機點歌";
  $("phone-count").textContent = s.phones ? `目前 ${s.phones} 支手機連線中` : "還沒有手機連線";
  const md = $<HTMLInputElement>("music-dir");
  if (document.activeElement !== md && s.music_dir) md.value = s.music_dir;
  if (s.load_error && s.load_error !== prev?.load_error) toast(s.load_error);
  // Re-render pages whose content depends on the queue / library.
  const changed = !prev || prev.art_revision !== s.art_revision || prev.library_size !== s.library_size || prev.music_dir !== s.music_dir || prev.favorites !== s.favorites ||
    prev.now?.qid !== s.now?.qid || prev.queue.length !== s.queue.length;
  // Theme changes alter paddings and borders, so card counts per page can change too.
  const jobsKey = (x: State | null) => x?.jobs.map((j) => `${j.id}:${j.status}:${Math.round(j.progress * 20)}`).join() ?? "";
  if (changed || themeChanged || jobsKey(prev) !== jobsKey(s)) render();
}

// ---------- songs not in the library ----------

const JOB_TEXT = { queued: "排隊中", running: "處理中", done: "完成，已換成伴奏", failed: "失敗" };
function renderBluetooth(s: State, prev: State | null) {
  const bt = s.bluetooth;
  $("bt-box").hidden = !bt.supported;
  $("btn-live-bt").hidden = !bt.supported;
  // On Windows there is no shairport-sync: hide AirPlay unless someone turned it on anyway.
  $("airplay-box").hidden = bt.supported && !s.airplay.enabled;
  $("btn-live-airplay").hidden = bt.supported && !s.airplay.enabled;
  if (!bt.supported) return;
  const on = $<HTMLInputElement>("bt-on");
  if (document.activeElement !== on) on.checked = bt.enabled;
  $("btn-live-bt").toggleAttribute("disabled", !bt.enabled);
  const info = $("bt-info");
  let warn = false;
  let text: string;
  if (!bt.enabled) text = "手機在 Windows 配對過這台電腦後，就能把它當藍牙喇叭播歌，聲音進 Kara。需要免費的 VB-Cable（見 README）。";
  else if (!bt.cable) { text = "還沒裝 VB-Cable：藍牙的聲音進不了 Kara。到 vb-audio.com/Cable 下載安裝後重開 Kara。"; warn = true; }
  else if (!bt.route_ok) { text = `Windows 的預設輸出現在是「${bt.default_out || "未知"}」，請改成「CABLE Input」（Windows 設定 → 系統 → 音效 → 輸出），否則手機的歌會直接從那裡出聲。`; warn = true; }
  else if (bt.notice) { text = bt.notice; warn = true; }
  else if (bt.connected) text = `已連線：${bt.connected}。手機播什麼，這裡就收什麼。`;
  else if (bt.error) { text = bt.error; warn = !bt.error.startsWith("還沒有配對"); }
  else text = "按手機的名字連線（連線後手機的聲音會改從這台電腦出來）：";
  // One button per paired phone: connecting pulls that phone's audio here.
  $("bt-phones").innerHTML = !bt.enabled ? "" : bt.phones.map((p) => p === bt.connected
    ? `<button data-bt="">中斷「${esc(p)}」</button>`
    : `<button data-bt="${esc(p)}">連線「${esc(p)}」</button>`).join("");
  info.textContent = text;
  info.classList.toggle("error", warn);
  if (bt.waiting && !prev?.bluetooth.waiting) toast(`${bt.connected ?? "手機"} 用藍牙連上了，按上方按鈕插播`);
}

function renderLive(s: State, prev: State | null) {
  renderBluetooth(s, prev);
  const ap = s.airplay;
  const on = $<HTMLInputElement>("airplay-on");
  if (document.activeElement !== on) on.checked = ap.enabled;
  $("airplay-info").textContent = !ap.enabled ? "iPhone 的歌可以直接傳到這台電腦。需要先裝 shairport-sync（見 README）。"
    : ap.running ? `「${ap.name}」已就緒${ap.title ? `，正在收：${ap.title}` : ""}` : ap.error || "啟動中…";
  $("airplay-info").classList.toggle("error", ap.enabled && !ap.running && !!ap.error);
  $("btn-live-airplay").toggleAttribute("disabled", !ap.enabled);
  $("btn-live-device").toggleAttribute("disabled", !s.live_device);
  const wait = $("btn-airplay-wait");
  const btWait = s.bluetooth.waiting && s.live !== "bluetooth";
  wait.hidden = !btWait && (!ap.waiting || s.live === "airplay");
  wait.dataset.source = btWait ? "bluetooth" : "airplay";
  $("airplay-wait-text").textContent = btWait ? `藍牙來歌：${s.bluetooth.connected ?? "手機"} · 插播`
    : `AirPlay 來歌${ap.title ? `：${ap.title}` : ""} · 插播`;
  if (ap.waiting && !prev?.airplay.waiting && s.live !== "airplay") toast("有手機在 AirPlay 播歌，按上方按鈕插播");
  const sepSinging = $<HTMLInputElement>("sep-singing");
  if (document.activeElement !== sepSinging) sepSinging.checked = s.sep_while_singing;
  $("sep-info").textContent = s.sep_waiting ? "正在唱歌，去人聲等這首唱完或暫停時再開始，避免搶走音訊需要的 CPU。"
    : s.separator ? `已找到 demucs，${s.separator_gpu ? `用顯示卡 ${s.separator_gpu}（高品質模型 htdemucs_ft）`
      : `用 CPU 的 ${s.separator_threads} 個執行緒、低優先權（一首 4 分鐘的歌估計要幾分鐘）`}。歌曲封面上按「去人聲」，或從手機上傳。`
    : "還沒裝 demucs，去人聲會失敗。安裝方法見 README「AI 去人聲」。";
  $("jobs").innerHTML = s.jobs.slice().reverse().map((j) => `
    <li><b>${esc(j.title)}</b><span class="${j.status === "failed" ? "warn" : "muted"}">${JOB_TEXT[j.status]}${
      j.status === "running" ? ` ${Math.round(j.progress * 100)}%` : ""}${j.error ? `：${esc(j.error)}` : ""}</span>${
      j.status === "running" ? `<div class="prog"><i style="width:${Math.round(j.progress * 100)}%"></i></div>` : ""}</li>`).join("");
  for (const j of s.jobs) {
    const before = prev?.jobs.find((p) => p.id === j.id);
    if (before && before.status !== j.status && j.status === "done") toast(`「${j.title}」伴奏做好了`);
    if (before && before.status !== j.status && j.status === "failed") toast(`「${j.title}」去人聲失敗`);
  }
  if (s.live_device !== prev?.live_device || s.live_channel !== prev?.live_channel) loadLiveDevices();
}

let liveDevices: Device[] = [];
async function loadLiveDevices() {
  liveDevices = await invoke<Device[]>("list_devices");
  const sel = $<HTMLSelectElement>("live-device");
  const cur = state?.live_device ?? "";
  // Windows lists output devices too: capturing one records what Windows plays there.
  const usable = liveDevices.filter((d) => d.inputs > 0 || (navigator.userAgent.includes("Windows") && d.outputs >= 2));
  sel.innerHTML = `<option value="">（不使用）</option>` + usable.map((d) =>
    `<option value="${esc(d.name)}">${esc(d.name)}${d.inputs ? `（入 ${d.inputs}）` : "（錄它的輸出）"}</option>`).join("") +
    (cur && !usable.some((d) => d.name === cur) ? `<option value="${esc(cur)}">${esc(cur)}（目前沒接上）</option>` : "");
  sel.value = cur;
  renderChannels();
}
function renderChannels() {
  const name = $<HTMLSelectElement>("live-device").value;
  const d = liveDevices.find((x) => x.name === name);
  const n = d ? Math.max(d.inputs, d.inputs ? 0 : d.outputs) : 0;
  const ch = $<HTMLSelectElement>("live-channel");
  const opts = [];
  for (let i = 0; i < Math.max(1, n); i += 2) opts.push(`<option value="${i}">${n > 1 ? `輸入 ${i + 1}–${Math.min(i + 2, n)}` : "輸入 1"}</option>`);
  ch.innerHTML = opts.join("");
  ch.value = String(state?.live_device === name ? state.live_channel : 0);
  ch.hidden = n <= 2;
}
$("live-device").addEventListener("change", () => {
  renderChannels();
  send({ cmd: "live_device", name: $<HTMLSelectElement>("live-device").value, channel: 0 });
});
$("live-channel").addEventListener("change", () =>
  send({ cmd: "live_device", name: $<HTMLSelectElement>("live-device").value, channel: +$<HTMLSelectElement>("live-channel").value }));
$("airplay-on").addEventListener("change", (e) => send({ cmd: "airplay", on: (e.target as HTMLInputElement).checked }));
function addLive(source: "airplay" | "device" | "bluetooth") {
  send({ cmd: "add_live", source, singer: singer(), front: true }).then(() =>
    toast(source === "airplay" ? "已插播 AirPlay" : source === "bluetooth" ? "已插播藍牙" : "已插播外部音源"));
}
$("sep-singing").addEventListener("change", (e) => send({ cmd: "sep_while_singing", on: (e.target as HTMLInputElement).checked }));
$("bt-on").addEventListener("change", (e) => send({ cmd: "bluetooth", on: (e.target as HTMLInputElement).checked }));
$("btn-live-bt").onclick = () => addLive("bluetooth");
$("bt-phones").addEventListener("click", (e) => {
  const b = (e.target as HTMLElement).closest<HTMLElement>("[data-bt]");
  if (b) send({ cmd: "bt_connect", name: b.dataset.bt ?? "" }).then(() => toast(b.dataset.bt ? "連線中…" : "已中斷藍牙"));
});
$("btn-live-airplay").onclick = () => addLive("airplay");
$("btn-live-device").onclick = () => addLive("device");
$("btn-airplay-wait").onclick = () => addLive($("btn-airplay-wait").dataset.source === "bluetooth" ? "bluetooth" : "airplay");

$("btn-vocal").onclick = () => {
  if (state?.dual && state.now) send({ cmd: "vocal", qid: state.now.qid, original: !state.original });
};
$("btn-toggle").onclick = () => send({ cmd: "toggle" });
$("btn-skip").onclick = () => send({ cmd: "skip" });
$("btn-restart").onclick = () => send({ cmd: "restart" });
$("gain").addEventListener("input", (e) => send({ cmd: "gain", value: +(e.target as HTMLInputElement).value / 100 }));
$("seek").addEventListener("click", (e) => {
  if (!duration) return;
  const r = $("seek").getBoundingClientRect();
  send({ cmd: "seek", seconds: ((e.clientX - r.left) / r.width) * duration });
});

const LAT = ["", "量測中…", "量測中…", "", "量測失敗：先開啟裝置，麥克風靠近喇叭再試"];
const meter = (v: number) => `${Math.max(0, Math.min(100, ((20 * Math.log10(Math.max(v, 1e-5)) + 60) / 60) * 100))}%`;

function renderStatus(st: Status) {
  watchAudio(st);
  duration = st.duration;
  $("t-pos").textContent = fmt(st.position);
  $("t-dur").textContent = st.live ? "直播" : fmt(st.duration);
  $("seek-fill").style.width = st.duration ? `${(st.position / st.duration) * 100}%` : "0";
  for (const [id, v] of [["m1", st.level1], ["m2", st.level2], ["dm1", st.level1], ["dm2", st.level2]] as const)
    $(id).style.width = meter(v);
  $("audio-dot").classList.toggle("on", st.open);
  $("btn-asio-panel").hidden = !(st.open && st.api === "asio");
  if (st.open) {
    const ms = ((st.buffer_frames / st.sample_rate) * 1000).toFixed(1);
    $("audio-label").textContent = `${st.sample_rate / 1000} kHz · ${st.buffer_frames}`;
    // The driver's own figure (input + output, including converters and USB) when it reports one.
    const drv = st.stream_latency ? ` · 驅動回報 ${((st.stream_latency / st.sample_rate) * 1000).toFixed(1)} ms` : "";
    $("audio-info").textContent = `${(API_NAME[st.api] ?? st.api).replace(" · 建議", "")} · ${ms} ms${drv} · ${st.in_channels} 路輸入${
      st.input_name ? `（${st.input_name}）` : ""} · xrun ${st.xruns}`;
  } else {
    $("audio-label").textContent = "聲音設定";
    $("audio-info").textContent = "未開啟（無聲模式）";
  }
  $("live-info").textContent = st.live ? `外部音源緩衝 ${Math.round(st.live_fill_ms)} ms · 斷音 ${st.live_underruns} 次` : "";
  $("latency").textContent =
    st.latency_state === 3 ? `來回延遲 ${st.latency_ms.toFixed(1)} ms` : LAT[st.latency_state] || "把麥克風靠近喇叭再按";
}

// ---------- drawers ----------

const DRAWERS = ["settings", "phone", "theme"] as const;
function openDrawer(which: (typeof DRAWERS)[number]) {
  $("scrim").hidden = false;
  for (const d of DRAWERS) $(`drawer-${d}`).hidden = d !== which;
}
function closeDrawers() {
  $("scrim").hidden = true;
  for (const d of DRAWERS) $(`drawer-${d}`).hidden = true;
}
$("btn-settings").onclick = () => openDrawer("settings");
$("btn-theme").onclick = () => openDrawer("theme");
$("btn-phone").onclick = () => openDrawer("phone");
$("scrim").onclick = closeDrawers;
document.querySelectorAll<HTMLElement>("[data-close]").forEach((b) => (b.onclick = closeDrawers));
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape") closeDrawers();
  if (e.key === " " && !(e.target instanceof HTMLInputElement || e.target instanceof HTMLButtonElement)) { e.preventDefault(); send({ cmd: "toggle" }); }
});

// ---------- theme ----------

function renderThemes() {
  const cur = document.documentElement.dataset.theme;
  $("themes").innerHTML = THEMES.map((t) => `
    <button class="theme-card ${t.id === cur ? "on" : ""}" data-theme-id="${t.id}">
      <span class="sw">${t.sw.map((c) => `<i style="background:${c}"></i>`).join("")}</span>
      <span class="nm"><b>${t.name}</b><span>${t.en}</span></span>
    </button>`).join("");
  $("lite-row").hidden = cur !== "glass";
}
$("themes").addEventListener("click", (e) => {
  const b = (e.target as HTMLElement).closest<HTMLElement>("[data-theme-id]");
  if (!b) return;
  // Apply here at once; the core then tells the TV and phones.
  applyTheme(b.dataset.themeId);
  renderThemes();
  render();
  send({ cmd: "theme", name: b.dataset.themeId });
});
const lite = store.get("kara.lite") === "1";
document.documentElement.toggleAttribute("data-lite", lite);
$<HTMLInputElement>("theme-lite").checked = lite;
$("theme-lite").addEventListener("change", (e) => {
  const on = (e.target as HTMLInputElement).checked;
  document.documentElement.toggleAttribute("data-lite", on);
  store.set("kara.lite", on ? "1" : "0");
});
renderThemes();

// ---------- audio device ----------

let bufferFrames = +(store.get("kara.buffer") ?? 256);
function renderBuffer() {
  document.querySelectorAll<HTMLButtonElement>("#buffer button").forEach((b) => b.classList.toggle("on", +b.dataset.v! === bufferFrames));
}
$("buffer").addEventListener("click", (e) => {
  const b = (e.target as HTMLElement).closest<HTMLButtonElement>("button");
  if (!b) return;
  bufferFrames = +b.dataset.v!;
  renderBuffer();
});

// ASIO goes straight to the Yamaha driver (lowest latency); WASAPI is the Windows fallback.
const API_NAME: Record<string, string> = { asio: "ASIO · 建議", wasapi: "WASAPI", core: "Core Audio", alsa: "ALSA", pulse: "PulseAudio", jack: "JACK" };
let apis: string[] = [];
let api = "";
function renderApis() {
  $("api-field").hidden = apis.length < 2;
  $("api").innerHTML = apis.map((a) => `<button data-api="${a}" class="${a === api ? "on" : ""}">${API_NAME[a] ?? a}</button>`).join("");
  $("api-hint").textContent = api === "asio"
    ? "ASIO 直接走 Yamaha 驅動，延遲最低。緩衝大小在驅動自己的設定裡改（開啟後按「ASIO 設定」）。"
    : api === "wasapi" ? "預設使用 Windows 喇叭播放。按「開啟裝置」會記住選擇，並嘗試連接同一裝置的麥克風。" : "";
  document.querySelectorAll<HTMLElement>("#buffer button").forEach((b) => (b.title = api === "asio" ? "ASIO 會用驅動設定的緩衝，這裡只是建議值" : ""));
}
$("api").addEventListener("click", (e) => {
  const b = (e.target as HTMLElement).closest<HTMLButtonElement>("button");
  if (!b) return;
  api = b.dataset.api!;
  renderApis();
  loadDevices().catch(audioError);
});

function audioError(e: unknown) {
  $("audio-error").textContent = String(e);
  $("audio-error").hidden = false;
}

async function loadDevices(target = api) {
  const list = await invoke<Device[]>("list_devices", { api: target });
  if (target === api) showDevices(list);
  return list;
}
function showDevices(list:Device[]) {
  const sel = $<HTMLSelectElement>("device");
  const saved = store.get("kara.api") === api ? store.get("kara.device") : null;
  sel.innerHTML = list.length
    ? list.map((d) => `<option value="${d.id}" data-name="${esc(d.name)}">${esc(d.name)}（入 ${d.inputs} / 出 ${d.outputs}）</option>`).join("")
    : `<option value=''>${api === "asio" ? "找不到 ASIO 驅動，請裝 Yamaha Steinberg USB Driver" : "找不到音訊裝置"}</option>`;
  const yamaha = list.find((d) => /URX|UR22|Steinberg|Yamaha/i.test(d.name) && d.outputs >= 2);
  const pick = list.find((d) => d.name === saved) ?? yamaha ?? list.find((d) => d.default_out);
  if (pick) sel.value = String(pick.id);
  }

const health = new AudioHealth();
let ready = false, busy = false, manuallyClosed = false;
let systemApi = "", fallback = false, probeAt = 0, observedApi = "";
let verifyPosition: number | null = null;
const audioControls = ["api","device","btn-open","btn-close","btn-refresh","buffer","btn-asio-panel"];
function lockAudio(lock: boolean) {
  busy = lock;
  for (const id of audioControls) $(id).inert = lock;
}
function preference() {
  const savedApi = store.get("kara.api");
  const yamaha = !savedApi && apis.includes("asio") && apis.includes("wasapi");
  return {
    savedApi: yamaha ? "asio" : savedApi,
    savedName: yamaha ? "Yamaha Steinberg USB ASIO" : store.get("kara.device"),
  };
}
async function reconnect(reason: "startup"|"closed"|"stalled"|"probe", attempt = 1) {
  if (busy || manuallyClosed) return;
  lockAudio(true);
  const pref = preference();
  const probe = reason === "probe";
  let attemptedOpen = false;
  const lists = new Map<string,Device[]>();
  const opts = {
    ...pref, apis, system: systemApi, frames: +(store.get("kara.buffer") || 256),
    list: async (target:string) => {
      const devices = await invoke<Device[]>("list_devices", {api:target});
      lists.set(target,devices);
      return devices;
    },
    open: async (target:string, device:Device, outputOnly:boolean, frames:number) => {
      attemptedOpen = true;
      await invoke("open_device", {api:target,deviceId:device.id,bufferFrames:frames,outputOnly});
    }
  };
  try {
    if (!apis.length) {
      const r = await invoke<{apis:string[],system:string}>("audio_apis");
      apis = r.apis; systemApi = r.system;
      Object.assign(opts, preference(), {apis, system:systemApi});
    }
    const result = await recoverAudio({...opts, preferredOnly:probe,
      skipPreferred:reason==="stalled" && attempt===2 && observedApi==="asio"
    }).catch(async err => {
      if (!probe || !attemptedOpen) throw err;
      return recoverAudio({...opts,skipPreferred:true});
    });
    if (!result) return;
    api = result.api;
    fallback = opts.savedApi==="asio" && api!=="asio";
    bufferFrames = result.frames;
    renderApis(); renderBuffer();
    showDevices(lists.get(api) ?? []);
    $<HTMLSelectElement>("device").value = String(result.device.id);
    document.dispatchEvent(new Event("kara-sync"));
    $("audio-error").hidden = true;
    if (fallback && !probe) toast(result.outputOnly ? "暫用系統播放，聲卡接回後會自動連線" : "已切換至相容模式");
    if (probe && !fallback) toast("聲卡已重新連線");
  } catch (err) {
    if (!probe || attemptedOpen) {
      $("audio-error").textContent = "正在等待音訊裝置，接上後會自動重試";
      $("audio-error").hidden = false;
      console.warn("Audio retry", reason, err);
    }
  } finally {
    probeAt = performance.now() + (probe ? 30000 : 10000);
    lockAudio(false);
  }
}
function watchAudio(st:Status) {
  observedApi = st.api;
  if (!ready || manuallyClosed || busy) return;
  const now = performance.now();
  const disabled = st.live || !!state?.live || !!state?.stream || st.latency_state===1 || st.latency_state===2;
  const action = health.check({open:st.open,playing:st.playing,position:st.position,
    duration:st.duration,track:state?.now?.qid,loading:state?.loading,disabled},now);
  if (disabled || state?.loading) return;
  if (action) {
    verifyPosition = action.reason==="stalled" ? st.position : null;
    void reconnect(action.reason,action.attempt);
  } else if (st.open && fallback && now>=probeAt && (!st.playing || st.in_channels===0 || st.position<1)) {
    void reconnect("probe");
  } else if (verifyPosition!==null && st.playing && st.position>verifyPosition+0.2) {
    verifyPosition=null;
    toast("已恢復播放");
  }
}
navigator.mediaDevices?.addEventListener("devicechange", () => {
  if (fallback) probeAt = Math.min(probeAt,performance.now()+1800);
});
async function initAudio() {
  try {
    if (!state?.audio_open) {
      await reconnect("startup");
    } else {
      const r = await invoke<{apis:string[],system:string}>("audio_apis");
      apis=r.apis; systemApi=r.system;
      api=observedApi || preference().savedApi || systemApi;
      fallback=preference().savedApi==="asio" && api!=="asio";
      probeAt=performance.now()+10000;
      renderApis(); await loadDevices();
    }
  } catch(e) { audioError(e); }
  finally { ready=true; }
}

async function openDevice() {
  const sel = $<HTMLSelectElement>("device");
  if (!sel.value || busy) return;
  lockAudio(true);
  const name = sel.selectedOptions[0]?.dataset.name ?? "";
  try {
    await invoke("open_device", { api, deviceId: +sel.value, bufferFrames, outputOnly: false });
    manuallyClosed = fallback = false;
    health.reset();
    store.set("kara.api", api);
    store.set("kara.device", name);
    store.set("kara.buffer", String(bufferFrames));
    $("audio-error").hidden = true;
  } catch (e) {
    audioError(e);
  } finally { lockAudio(false); }
}

$("btn-open").onclick = openDevice;
$("btn-close").onclick = async () => {
  if (busy) return;
  manuallyClosed = true;
  health.reset();
  lockAudio(true);
  try { await invoke("close_device"); }
  catch (e) { manuallyClosed=false; audioError(e); }
  finally { lockAudio(false); }
};
$("btn-asio-panel").onclick = () =>
  invoke("asio_panel").then(() => toast("改完緩衝後，按「開啟裝置」重新開啟才會生效"), (e) => toast(String(e)));
$("btn-refresh").onclick = () => loadDevices().catch(audioError);
$("btn-latency").onclick = () => invoke("latency_test");
$("btn-scan").onclick = async () => {
  try {
    const n = await invoke<number>("set_music_dir", { path: $<HTMLInputElement>("music-dir").value });
    toast(`歌庫找到 ${n} 首歌`);
    pageIndex = 0;
    render();
  } catch (e) {
    toast(String(e));
  }
};

// ---------- TV ----------

function renderTv(tv: TvStatus) {
  const l = $("tv-label");
  l.classList.toggle("on", tv.mode !== "none");
  l.textContent = tv.mode === "fullscreen" ? `電視：${tv.monitor}` : tv.mode === "preview" ? "電視：視窗預覽" : "電視：未偵測";
  $("tv-info").textContent =
    tv.mode === "fullscreen" ? `已在「${tv.monitor}」全螢幕。共偵測到 ${tv.monitors} 個螢幕。` : `偵測到 ${tv.monitors} 個螢幕。接上 HDMI（延伸桌面）會自動全螢幕。`;
  if (tv.mode === "preview") $<HTMLInputElement>("tv-preview").checked = true;
}
$("tv-preview").addEventListener("change", (e) => invoke("set_tv_preview", { on: (e.target as HTMLInputElement).checked }));

// ---------- boot ----------

async function boot() {
  phone = await invoke<PhoneInfo>("phone_info");
  if (phone.ok) {
    mediaBase = phone.local_base;
    key = phone.key;
    $("qr-big").innerHTML = phone.qr_svg;
    $("phone-url").textContent = phone.url;
    const invite=phone;
    void upgradeInvite(invite,()=>{
      $("qr-big").innerHTML=invite.qr_svg;
      $("phone-url").textContent=invite.url;
      const tile=document.querySelector(".tile.qr .qr");
      if(tile) tile.innerHTML=invite.qr_svg;
    });
  } else {
    $("phone-url").textContent = phone.error;
  }
  invoke<string>("data_dir").then((d) => ($("snapshot-path").textContent = d ? `${d}/session.json` : "（不可用）"));
  renderBuffer();

  listen<State>("state", (e) => renderState(e.payload));
  listen<{ status: Status }>("playback", (e) => renderStatus(e.payload.status));
  listen<TvStatus>("tv-status", (e) => renderTv(e.payload));
  renderState(await invoke<State>("get_state"));
  if (!state?.audio_open && (state?.gain ?? 0) > 0.2) await send({cmd:"gain",value:0.2});
  void initAudio();
  renderTv(await invoke<TvStatus>("tv_status"));
}
boot();
