// Console (Mac screen): KTV jukebox. Home board → second-level pages, queue on the right,
// fixed player bar. Everything fits one screen; long lists page instead of scrolling.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "./console.css";
import "./themes.css";
import { artHtml, artSlot } from "../shared/art";
import { THEMES, applyTheme, applyCachedTheme, setAmbient } from "../shared/theme";

applyCachedTheme();

interface SongPub {
  id: string; title: string; artist: string; demo: boolean; lyrics: boolean; format: string;
  cover: boolean; video: boolean; instrumental: boolean; pitch: boolean; fav: boolean; live?: boolean;
}
interface Airplay { enabled: boolean; running: boolean; error: string; name: string; title: string; artist: string; waiting: boolean }
interface Bluetooth {
  supported: boolean; enabled: boolean; error: string; phones: string[]; connected: string | null;
  waiting: boolean; cable: string; default_out: string; route_ok: boolean; notice: string;
}
interface Job { id: number; song_id: string; title: string; status: "queued" | "running" | "done" | "failed"; progress: number; error: string }
interface Item { qid: number; singer: string; from: string; song: SongPub | null }
interface State {
  now: Item | null; queue: Item[]; playing: boolean; loading: boolean; load_error: string; gain: number;
  phones: number; library_size: number; favorites: number; music_dir: string | null; audio_open: boolean;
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
interface Device { id: number; name: string; inputs: number; outputs: number; default_out: boolean }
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
let page = "home";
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

function addSong(id: string, title: string, front = false) {
  send({ cmd: "add", song_id: id, singer: singer(), front });
  toast(`${front ? "已插播" : "已點"}：${title}`);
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
  page = p;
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

async function fetchSongs(view: string, q = "", artist = ""): Promise<SongPub[]> {
  return invoke<SongPub[]>("library", { q, view, artist });
}

function songCard(s: SongPub): string {
  const badges = [
    s.format === "ultrastar" ? '<span class="badge-s lime">歌譜</span>' : s.lyrics ? '<span class="badge-s">歌詞</span>' : "",
    s.video ? '<span class="badge-s">MV</span>' : "",
    s.demo ? '<span class="badge-s">示範</span>' : "",
    s.instrumental && !s.demo ? '<span class="badge-s">伴奏</span>' : "",
  ].join("");
  const job = state?.jobs.find((j) => j.song_id === s.id && (j.status === "queued" || j.status === "running"));
  const sep = s.demo || s.instrumental ? "" : job
    ? `<span class="sep-btn busy">去人聲 ${job.status === "running" ? Math.round(job.progress * 100) + "%" : "排隊中"}</span>`
    : `<button class="sep-btn" data-sep="${s.id}" title="用 AI 去掉原唱人聲，做成伴奏">去人聲</button>`;
  return `
  <div class="card">
    <div class="cover" data-play="${s.id}" data-title="${esc(s.title)}">
      ${art(s)}
      <div class="badges">${badges}</div>
      <button class="heart ${s.fav ? "on" : ""}" data-fav="${s.id}" title="收藏">${ICON.heart}</button>
      <span class="play-dot">${ICON.play}</span>
      ${sep}
    </div>
    <div class="body">
      <div class="meta"><div class="t">${esc(s.title)}</div><div class="a">${esc(s.artist || "未知歌手")}</div></div>
      <button class="add ${queued(s.id) ? "done" : ""}" data-add="${s.id}" data-title="${esc(s.title)}" title="加入已點">${queued(s.id) ? ICON.check : ICON.plus}</button>
    </div>
  </div>`;
}

/** How many cards of a given aspect fit the box without scrolling. */
function fit(box: HTMLElement, minW: number, aspect: number, extraH: number, gap = 16) {
  const w = box.clientWidth, h = box.clientHeight;
  const cols = Math.max(1, Math.floor((w + gap) / (minW + gap)));
  const cw = (w - gap * (cols - 1)) / cols;
  const ch = cw / aspect + extraH;
  const rows = Math.max(1, Math.floor((h + gap) / (ch + gap)));
  return { cols, rows, per: cols * rows };
}

let renderSeq = 0;
async function render() {
  const seq = ++renderSeq;
  const c = $("content");
  if (page === "home") return renderHome(c, seq);
  if (page === "artists") return renderArtists(c, seq);

  const meta = PAGES[page] ?? PAGES.all;
  const q = page === "search" ? $<HTMLInputElement>("search").value : "";
  const songs = await fetchSongs(meta.view, q, artistFilter);
  if (seq !== renderSeq) return;
  const title = page === "artist" ? `${artistFilter} 專場` : page === "search" ? `搜尋「${q}」` : meta.title;
  const sub = page === "search" ? `找到 ${songs.length} 首` : meta.sub;
  c.innerHTML = `
    <div class="section-h">
      <div><h2>${esc(title)}</h2><div class="sub">${esc(sub)}</div></div>
      <div class="pager" id="pager"></div>
    </div>
    <div class="grid" id="grid"></div>`;
  const grid = $("grid");
  if (!songs.length) {
    grid.outerHTML = `<div class="empty"><b>這裡還沒有歌曲</b><span>${
      page === "fav" ? "在歌曲封面右上角點愛心收藏" : page === "recent" ? "唱過的歌會出現在這裡" : "到「聲音設定 → 歌庫」選擇歌庫資料夾"
    }</span></div>`;
    return;
  }
  const { cols, per } = fit(grid, 190, 1.5, 58);
  grid.style.gridTemplateColumns = `repeat(${cols}, minmax(0, 1fr))`;
  const pages = Math.ceil(songs.length / per);
  pageIndex = Math.min(pageIndex, pages - 1);
  grid.innerHTML = songs.slice(pageIndex * per, pageIndex * per + per).map(songCard).join("");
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
  const [all, recent, artists] = await Promise.all([fetchSongs("all"), fetchSongs("recent"), invoke<Artist[]>("artists")]);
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
          featured.artist ? `<button class="btn-soft" data-artist="${esc(featured.artist)}">${esc(featured.artist)} 專場</button>` : ""}</div>` : ""}
      </div>
      <div class="col">
        <button class="tile teal" data-go="artists"><div class="ti">${ICON.people}${ICON.arrow}</div><h3>歌手選歌</h3><p>${artists.length} 位歌手</p></button>
        <button class="tile qr" data-open="phone"><div class="qr">${phone?.qr_svg ?? ""}</div><div><h3>掃碼點歌</h3><p>手機連同一個 Wi-Fi<br/>就能點歌和控制</p></div></button>
      </div>
      <div class="col">
        <button class="tile lime" data-go="all"><div class="ti">${ICON.notes}${ICON.arrow}</div><h3>全部歌曲</h3><p>${all.length} 首可唱</p></button>
        <div class="row2">
          <button class="tile indigo small" data-go="recent"><div class="ti">${ICON.clock}</div><h3>最近唱過</h3><p>${recent.length} 首</p></button>
          <button class="tile rose small" data-go="fav"><div class="ti">${ICON.heart}</div><h3>我的收藏</h3><p>${state?.favorites ?? 0} 首</p></button>
        </div>
      </div>
    </div>
    <div class="section-h"><div><h2>開口就會唱</h2><div class="sub">${recent.length ? "最近常唱的和新加入的歌" : "從這裡挑一首開始"}</div></div>
      <button class="more" data-go="all">全部歌曲 →</button></div>
    <div class="grid one-row" id="grid"></div>`;
  const grid = $("grid");
  const cols = Math.max(1, Math.floor((grid.clientWidth + 16) / (190 + 16)));
  const per = cols;
  grid.style.gridTemplateColumns = `repeat(${cols}, minmax(0, 1fr))`;
  const pick: SongPub[] = [];
  for (const s of [...recent, ...all]) if (!pick.some((p) => p.id === s.id)) pick.push(s);
  grid.innerHTML = pick.slice(0, per).map(songCard).join("");
}

async function renderArtists(c: HTMLElement, seq: number) {
  const artists = await invoke<Artist[]>("artists");
  if (seq !== renderSeq) return;
  c.innerHTML = `
    <div class="section-h"><div><h2>按歌手點歌</h2><div class="sub">點進專場，挑一首最想唱的</div></div><div class="pager" id="pager"></div></div>
    <div class="grid" id="grid"></div>`;
  const grid = $("grid");
  if (!artists.length) {
    grid.outerHTML = '<div class="empty"><b>還沒有歌手資料</b><span>歌曲檔名用「歌手 - 歌名」，或用 UltraStar 歌包</span></div>';
    return;
  }
  const { cols, per } = fit(grid, 200, 1.3, 0);
  grid.style.gridTemplateColumns = `repeat(${cols}, minmax(0, 1fr))`;
  const pages = Math.ceil(artists.length / per);
  pageIndex = Math.min(pageIndex, pages - 1);
  grid.innerHTML = artists.slice(pageIndex * per, pageIndex * per + per).map((a) => `
    <div class="card artist-card"><div class="cover" data-artist="${esc(a.name)}">
      ${art(a.cover ? { id: a.cover, title: a.name, cover: true } : { id: "artist:" + a.name, title: a.name })}
      <div class="name"><b>${esc(a.name)}</b><span>${a.count} 首</span></div>
    </div></div>`).join("");
  renderPager(pages);
}

// ---------- clicks ----------

$("content").addEventListener("click", (e) => {
  const el = e.target as HTMLElement;
  const sepBtn = el.closest<HTMLElement>("[data-sep]");
  if (sepBtn) { send({ cmd: "separate", song_id: sepBtn.dataset.sep }).then(() => toast("開始去人聲，完成後自動換成伴奏")); return; }
  const fav = el.closest<HTMLElement>("[data-fav]");
  if (fav) { send({ cmd: "favorite", song_id: fav.dataset.fav }).then(() => render()); return; }
  const add = el.closest<HTMLElement>("[data-add]");
  if (add) { addSong(add.dataset.add!, add.dataset.title ?? ""); return; }
  const play = el.closest<HTMLElement>("[data-play]");
  if (play) { addSong(play.dataset.play!, play.dataset.title ?? "", true); return; }
  const ar = el.closest<HTMLElement>("[data-artist]");
  if (ar) { go("artist", { artist: ar.dataset.artist! }); return; }
  const g = el.closest<HTMLElement>("[data-go]");
  if (g) { go(g.dataset.go!); return; }
  if (el.closest("[data-open=phone]")) openDrawer("phone");
});

$("nav").addEventListener("click", (e) => {
  const b = (e.target as HTMLElement).closest<HTMLButtonElement>("button");
  if (b?.dataset.page) go(b.dataset.page);
});

let searchTimer = 0;
$("search").addEventListener("input", () => {
  const v = $<HTMLInputElement>("search").value;
  $("search-clear").hidden = !v;
  clearTimeout(searchTimer);
  searchTimer = window.setTimeout(() => (v ? go("search", { keepSearch: true }) : go("home")), 180);
});
$("search-clear").onclick = () => go("home");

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
          <div class="s">${it.from === "phone" ? '<span class="phone">手機 · </span>' : ""}${esc(it.singer)}</div></div>
        <div class="acts">
          <button data-top="${it.qid}" title="置頂" ${i === 0 ? "hidden" : ""}>⤒</button>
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

function renderState(s: State) {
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
    ? s.loading ? "準備音訊中…" : now.song.live ? `臨時歌曲 · ${now.song.artist} · 按切歌結束` : `${now.song.artist || "未知歌手"} · 演唱：${now.singer}`
    : "你的私人 KTV";
  renderLive(s, prev);
  $("btn-toggle").innerHTML = s.playing ? ICON.pause : ICON.play;
  const g = $<HTMLInputElement>("gain");
  if (document.activeElement !== g) g.value = String(Math.round(s.gain * 100));
  $("phone-label").textContent = s.phones ? `手機 ${s.phones} 支` : "手機點歌";
  $("phone-count").textContent = s.phones ? `目前 ${s.phones} 支手機連線中` : "還沒有手機連線";
  const md = $<HTMLInputElement>("music-dir");
  if (document.activeElement !== md && s.music_dir) md.value = s.music_dir;
  if (s.load_error && s.load_error !== prev?.load_error) toast(s.load_error);
  // Re-render pages whose content depends on the queue / library.
  const changed = !prev || prev.library_size !== s.library_size || prev.music_dir !== s.music_dir || prev.favorites !== s.favorites ||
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
  if (e.key === " " && !(e.target instanceof HTMLInputElement)) { e.preventDefault(); send({ cmd: "toggle" }); }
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

let bufferFrames = +(store.get("kara.buffer") ?? 128);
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
    : api === "wasapi" ? "WASAPI 經過 Windows 混音器，延遲較高，只在 ASIO 不能用時當備援。" : "";
  document.querySelectorAll<HTMLElement>("#buffer button").forEach((b) => (b.title = api === "asio" ? "ASIO 會用驅動設定的緩衝，這裡只是建議值" : ""));
}
$("api").addEventListener("click", (e) => {
  const b = (e.target as HTMLElement).closest<HTMLButtonElement>("button");
  if (!b) return;
  api = b.dataset.api!;
  renderApis();
  loadDevices();
});

async function loadDevices() {
  if (!apis.length) {
    const r = await invoke<{ apis: string[]; system: string }>("audio_apis");
    apis = r.apis;
    const saved = store.get("kara.api");
    api = saved && apis.includes(saved) ? saved : apis[0] ?? "";
    renderApis();
  }
  const list = await invoke<Device[]>("list_devices", { api });
  const sel = $<HTMLSelectElement>("device");
  const saved = store.get("kara.api") === api ? store.get("kara.device") : null;
  sel.innerHTML = list.length
    ? list.map((d) => `<option value="${d.id}" data-name="${esc(d.name)}">${esc(d.name)}（入 ${d.inputs} / 出 ${d.outputs}）</option>`).join("")
    : `<option value=''>${api === "asio" ? "找不到 ASIO 驅動，請裝 Yamaha Steinberg USB Driver" : "找不到音訊裝置"}</option>`;
  const yamaha = list.find((d) => /URX|UR22|Steinberg|Yamaha/i.test(d.name) && d.outputs >= 2);
  const pick = list.find((d) => d.name === saved) ?? yamaha ?? list.find((d) => d.default_out);
  if (pick) sel.value = String(pick.id);
  // Open at launch when the last device is back, or the first time when the Yamaha driver is there.
  return !!(saved ? list.find((d) => d.name === saved) : yamaha && !store.get("kara.device"));
}

async function openDevice() {
  const sel = $<HTMLSelectElement>("device");
  if (!sel.value) return;
  const name = sel.selectedOptions[0]?.dataset.name ?? "";
  try {
    await invoke("open_device", { api, deviceId: +sel.value, bufferFrames });
    store.set("kara.api", api);
    store.set("kara.device", name);
    store.set("kara.buffer", String(bufferFrames));
    $("audio-error").hidden = true;
  } catch (e) {
    $("audio-error").textContent = String(e);
    $("audio-error").hidden = false;
  }
}

$("btn-open").onclick = openDevice;
$("btn-close").onclick = () => invoke("close_device");
$("btn-asio-panel").onclick = () =>
  invoke("asio_panel").then(() => toast("改完緩衝後，按「開啟裝置」重新開啟才會生效"), (e) => toast(String(e)));
$("btn-refresh").onclick = () => loadDevices();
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
  } else {
    $("phone-url").textContent = phone.error;
  }
  invoke<string>("data_dir").then((d) => ($("snapshot-path").textContent = d ? `${d}/session.json` : "（不可用）"));
  renderBuffer();

  listen<State>("state", (e) => renderState(e.payload));
  listen<{ status: Status }>("playback", (e) => renderStatus(e.payload.status));
  listen<TvStatus>("tv-status", (e) => renderTv(e.payload));
  renderState(await invoke<State>("get_state"));
  renderTv(await invoke<TvStatus>("tv_status"));

  if (await loadDevices()) openDevice();
}
boot();
