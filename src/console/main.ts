// Console window (Mac screen): song list, queue, transport, audio device, phone QR, TV status.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

interface SongPub { id: string; title: string; artist: string; demo: boolean; lyrics: boolean }
interface Item { qid: number; singer: string; from: string; song: SongPub | null }
interface State {
  now: Item | null; queue: Item[]; playing: boolean; gain: number; phones: number;
  library_size: number; music_dir: string | null; audio_open: boolean;
}
interface Status {
  open: boolean; playing: boolean; position: number; duration: number; sample_rate: number;
  buffer_frames: number; stream_latency: number; in_channels: number; level1: number; level2: number;
  latency_state: number; latency_ms: number; xruns: number;
}
interface Device { id: number; name: string; inputs: number; outputs: number; default_out: boolean }
interface PhoneInfo { ok: boolean; url: string; qr_svg: string; error: string }
interface TvStatus { mode: "fullscreen" | "preview" | "none"; monitor?: string; monitors: number }

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const esc = (s: string) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);
const fmt = (t: number) => `${Math.floor(t / 60)}:${String(Math.floor(t % 60)).padStart(2, "0")}`;
const store = {
  get(k: string) { try { return localStorage.getItem(k); } catch { return null; } },
  set(k: string, v: string) { try { localStorage.setItem(k, v); } catch { /* private mode */ } },
};

let state: State | null = null;
let duration = 0;

function send(cmd: Record<string, unknown>) {
  return invoke("command", { cmd }).catch((e) => alertLine(String(e)));
}

function alertLine(msg: string) {
  const el = $("audio-error");
  el.textContent = msg;
  el.hidden = !msg;
}

// ---------- songs ----------

async function loadSongs() {
  const q = $<HTMLInputElement>("search").value;
  const songs = await invoke<SongPub[]>("library", { q });
  $("lib-count").textContent = `${songs.length} 首`;
  $("songs").innerHTML = songs.length
    ? songs.map((s) => `
      <li>
        <div class="info">
          <div class="title">${esc(s.title)}${s.demo ? '<span class="tag">示範</span>' : ""}${s.lyrics ? "" : '<span class="tag">無歌詞</span>'}</div>
          <div class="sub">${esc(s.artist || "未知歌手")}</div>
        </div>
        <div class="acts">
          <button data-add="${s.id}">點歌</button>
          <button data-front="${s.id}">插播</button>
        </div>
      </li>`).join("")
    : '<li class="empty">找不到歌曲</li>';
}

$("songs").addEventListener("click", (e) => {
  const b = (e.target as HTMLElement).closest("button");
  if (!b) return;
  const singer = $<HTMLInputElement>("singer").value;
  if (b.dataset.add) send({ cmd: "add", song_id: b.dataset.add, singer, front: false });
  if (b.dataset.front) send({ cmd: "add", song_id: b.dataset.front, singer, front: true });
});
$("search").addEventListener("input", () => loadSongs());
$<HTMLInputElement>("singer").value = store.get("kara.singer") ?? "";
$("singer").addEventListener("change", () => store.set("kara.singer", $<HTMLInputElement>("singer").value));

// ---------- queue / state ----------

function renderState(s: State) {
  state = s;
  const q = s.queue;
  $("queue-count").textContent = q.length ? `${q.length} 首等待中` : "";
  $("queue").innerHTML = q.length
    ? q.map((it, i) => `
      <li>
        <span class="num">${i + 1}</span>
        <div class="info">
          <div class="title">${esc(it.song?.title ?? "?")}${it.from === "phone" ? '<span class="tag">手機</span>' : ""}</div>
          <div class="sub">${esc(it.singer)} · ${esc(it.song?.artist ?? "")}</div>
        </div>
        <div class="acts">
          <button data-top="${it.qid}" title="置頂" ${i === 0 ? "disabled" : ""}>置頂</button>
          <button data-up="${it.qid}" title="上移" ${i === 0 ? "disabled" : ""}>↑</button>
          <button data-down="${it.qid}" title="下移" ${i === q.length - 1 ? "disabled" : ""}>↓</button>
          <button data-del="${it.qid}" title="刪除">✕</button>
        </div>
      </li>`).join("")
    : '<li class="empty">還沒有排隊的歌</li>';

  const now = s.now;
  $("now-title").textContent = now?.song ? now.song.title : "尚未點歌";
  $("now-sub").textContent = now?.song
    ? `${now.singer} · ${now.song.artist}${q[0]?.song ? `　下一首：${q[0].song.title}` : ""}`
    : "從左邊點一首，或用手機掃碼點歌";
  $("btn-toggle").textContent = s.playing ? "❚❚" : "▶";
  const g = $<HTMLInputElement>("gain");
  if (document.activeElement !== g) g.value = String(Math.round(s.gain * 100));
  $("phone-count").textContent = `${s.phones} 支連線中`;
  const cp = $("chip-phone");
  cp.textContent = `手機：${s.phones} 支`;
  cp.classList.toggle("on", s.phones > 0);
  const md = $<HTMLInputElement>("music-dir");
  if (document.activeElement !== md && s.music_dir) md.value = s.music_dir;
}

$("queue").addEventListener("click", (e) => {
  const b = (e.target as HTMLElement).closest("button");
  if (!b) return;
  const d = b.dataset;
  if (d.top) send({ cmd: "move", qid: +d.top, delta: -1000 });
  if (d.up) send({ cmd: "move", qid: +d.up, delta: -1 });
  if (d.down) send({ cmd: "move", qid: +d.down, delta: 1 });
  if (d.del) send({ cmd: "remove", qid: +d.del });
});

$("btn-toggle").onclick = () => send({ cmd: "toggle" });
$("btn-skip").onclick = () => send({ cmd: "skip" });
$("btn-restart").onclick = () => send({ cmd: "restart" });
$("gain").addEventListener("input", (e) => send({ cmd: "gain", value: +(e.target as HTMLInputElement).value / 100 }));
$("progress").addEventListener("click", (e) => {
  if (!duration) return;
  const r = $("progress").getBoundingClientRect();
  send({ cmd: "seek", seconds: ((e.clientX - r.left) / r.width) * duration });
});

// ---------- playback / meters ----------

const LAT = ["", "量測中…", "量測中…", "", "量測失敗：請先開啟裝置，麥克風靠近喇叭再試"];

function renderStatus(st: Status) {
  duration = st.duration;
  $("t-pos").textContent = fmt(st.position);
  $("t-dur").textContent = fmt(st.duration);
  $("progress-fill").style.width = st.duration ? `${(st.position / st.duration) * 100}%` : "0";
  const db = (v: number) => Math.max(0, Math.min(100, ((20 * Math.log10(Math.max(v, 1e-5)) + 60) / 60) * 100));
  $("m1").style.width = `${db(st.level1)}%`;
  $("m2").style.width = `${db(st.level2)}%`;
  const ca = $("chip-audio");
  ca.classList.toggle("on", st.open);
  if (st.open) {
    const ms = ((st.buffer_frames / st.sample_rate) * 1000).toFixed(1);
    ca.textContent = `音訊：${st.sample_rate / 1000} kHz · ${st.buffer_frames}（${ms} ms）`;
    $("audio-info").textContent = `${st.in_channels} 路輸入 · xrun ${st.xruns}`;
  } else {
    ca.textContent = "音訊：未連接（無聲模式）";
    $("audio-info").textContent = "";
  }
  $("latency").textContent =
    st.latency_state === 3 ? `來回延遲 ${st.latency_ms.toFixed(1)} ms` : LAT[st.latency_state] || "需要把麥克風靠近喇叭";
}

// ---------- audio device ----------

async function loadDevices() {
  const list = await invoke<Device[]>("list_devices");
  const sel = $<HTMLSelectElement>("device");
  const saved = store.get("kara.device");
  sel.innerHTML = list.length
    ? list.map((d) => `<option value="${d.id}" data-name="${esc(d.name)}">${esc(d.name)}（入 ${d.inputs} / 出 ${d.outputs}）</option>`).join("")
    : "<option value=''>找不到音訊裝置</option>";
  const pick = list.find((d) => d.name === saved) ?? list.find((d) => /URX|UR22|Steinberg|Yamaha/i.test(d.name)) ?? list.find((d) => d.default_out);
  if (pick) sel.value = String(pick.id);
  $<HTMLSelectElement>("buffer").value = store.get("kara.buffer") ?? "128";
  return { list, autoOpen: !!(saved && list.find((d) => d.name === saved)) };
}

async function openDevice() {
  const sel = $<HTMLSelectElement>("device");
  if (!sel.value) return;
  const name = sel.selectedOptions[0]?.dataset.name ?? "";
  const buf = +$<HTMLSelectElement>("buffer").value;
  try {
    await invoke("open_device", { deviceId: +sel.value, bufferFrames: buf });
    store.set("kara.device", name);
    store.set("kara.buffer", String(buf));
    alertLine("");
  } catch (e) {
    alertLine(String(e));
  }
}

$("btn-open").onclick = openDevice;
$("btn-close").onclick = () => invoke("close_device");
$("btn-refresh").onclick = () => loadDevices();
$("btn-latency").onclick = () => invoke("latency_test");

// ---------- music folder ----------

$("btn-scan").onclick = async () => {
  try {
    const n = await invoke<number>("set_music_dir", { path: $<HTMLInputElement>("music-dir").value });
    alertLine("");
    $("lib-count").textContent = `找到 ${n} 首`;
  } catch (e) {
    alertLine(String(e));
  }
  loadSongs();
};

// ---------- TV ----------

function renderTv(tv: TvStatus) {
  const chip = $("chip-tv");
  chip.classList.toggle("on", tv.mode !== "none");
  chip.textContent =
    tv.mode === "fullscreen" ? `電視：${tv.monitor} 全螢幕` : tv.mode === "preview" ? "電視：視窗預覽" : "電視：未偵測";
  $("tv-info").textContent = `${tv.monitors} 個螢幕`;
  $<HTMLInputElement>("tv-preview").checked = tv.mode === "preview" || $<HTMLInputElement>("tv-preview").checked;
}
$("tv-preview").addEventListener("change", (e) =>
  invoke("set_tv_preview", { on: (e.target as HTMLInputElement).checked }),
);

// ---------- boot ----------

async function boot() {
  listen<State>("state", (e) => {
    const prevSize = state?.library_size;
    renderState(e.payload);
    if (prevSize !== e.payload.library_size) loadSongs();
  });
  listen<{ status: Status }>("playback", (e) => renderStatus(e.payload.status));
  listen<TvStatus>("tv-status", (e) => renderTv(e.payload));

  renderState(await invoke<State>("get_state"));
  renderTv(await invoke<TvStatus>("tv_status"));
  loadSongs();

  const phone = await invoke<PhoneInfo>("phone_info");
  if (phone.ok) {
    $("qr").innerHTML = phone.qr_svg;
    $("phone-url").textContent = phone.url;
  } else {
    $("phone-url").textContent = phone.error;
  }

  const { autoOpen } = await loadDevices();
  if (autoOpen) openDevice();
}
boot();
