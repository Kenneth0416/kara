// TV window: the song's video muted (or a moving background), big lyrics, and short OSD.
// No controls: everything is driven from the console and phones.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { parseLrc } from "../shared/lrc";
import { LyricsView } from "../shared/lyricsView";
import { artSlot } from "../shared/art";
import { applyTheme, applyCachedTheme, setAmbient } from "../shared/theme";
import "./tv.css";
import "./themes.css";

applyCachedTheme();

// "關閉玻璃模糊" is set on the console; both windows share localStorage, so follow it here too.
function syncLite() {
  let on = false;
  try { on = localStorage.getItem("kara.lite") === "1"; } catch { /* ignore */ }
  document.documentElement.toggleAttribute("data-lite", on);
}
syncLite();
addEventListener("storage", (e) => { if (e.key === "kara.lite") syncLite(); });

interface SongPub { id: string; title: string; artist: string; video: boolean; live?: boolean }
interface Item { qid: number; singer: string; song: SongPub | null }
interface State { now: Item | null; queue: Item[]; playing: boolean; loading: boolean; video_gap: number; theme?: string }
interface Playback { status: { position: number; duration: number; playing: boolean } }
interface PhoneInfo { ok: boolean; local_base: string; key: string }

const $ = (id: string) => document.getElementById(id)!;
const view = new LyricsView($("lyrics"));
const video = $("video") as HTMLVideoElement;

let state: State = { now: null, queue: [], playing: false, loading: false, video_gap: 0 };
let currentQid: number | null = null;
let clock = { pos: 0, at: performance.now(), playing: false, duration: 0 };
let shownPos = 0;
let media = { base: "", key: "" };

async function onSongChange() {
  const now = state.now;
  currentQid = now?.qid ?? null;
  view.setLyrics(null);
  video.pause();
  video.hidden = true;
  video.removeAttribute("src");
  if (!now?.song) return;
  const qid = now.qid;
  $("osd-title").querySelector(".t")!.textContent = now.song.title;
  $("osd-title").querySelector(".a")!.textContent = now.song.artist;
  $("osd-title").querySelector(".s")!.textContent = `演唱：${now.singer}`;
  if (now.song.video && media.base) {
    // Shown only once a frame is decodable; a file the system can't play keeps the background.
    video.src = `${media.base}/media/${encodeURIComponent(now.song.id)}/video?k=${media.key}`;
  }
  const text = await invoke<string>("lyrics", { songId: now.song.id });
  if (currentQid !== qid) return;
  view.setLyrics(text ? parseLrc(text) : null);
}

function look() {
  const now = state.now;
  if (now?.song && now.qid === currentQid) {
    // A temporary song (AirPlay) learns its title after it starts.
    $("osd-title").querySelector(".t")!.textContent = now.song.title;
    $("osd-title").querySelector(".a")!.textContent = now.song.artist;
  }
  applyTheme(state.theme);
  setAmbient(state.now?.song ? artSlot(state.now.song.id) : null);
}

listen<State>("state", (e) => {
  state = e.payload;
  look();
  if ((state.now?.qid ?? null) !== currentQid) onSongChange();
});

listen<Playback>("playback", (e) => {
  const s = e.payload.status;
  clock = { pos: s.position, at: performance.now(), playing: s.playing, duration: s.duration };
});

video.addEventListener("loadeddata", () => { if (video.src) video.hidden = false; });
video.addEventListener("error", () => { video.hidden = true; });

// Keep the muted video on the audio clock; only seek when it drifts noticeably.
let lastSync = 0;
function syncVideo(t: number) {
  if (!video.src) return;
  const target = t - (state.video_gap || 0);
  const now = performance.now();
  if (clock.playing && target >= 0) {
    if (video.paused) video.play().catch(() => {});
    if (now - lastSync > 1000 && video.readyState >= 2) {
      lastSync = now;
      if (Math.abs(video.currentTime - target) > 0.2) video.currentTime = target;
    }
  } else {
    if (!video.paused) video.pause();
    if (target >= 0 && Math.abs(video.currentTime - target) > 0.2 && video.readyState >= 1) video.currentTime = target;
  }
}

function frame() {
  // Interpolate between 30 Hz clock updates; never step backwards by small amounts.
  let t = clock.playing ? clock.pos + (performance.now() - clock.at) / 1000 : clock.pos;
  if (clock.duration) t = Math.min(t, clock.duration);
  if (t < shownPos && shownPos - t < 0.06) t = shownPos;
  shownPos = t;

  const has = !!state.now && !state.loading;
  view.update(has ? t : -100);
  syncVideo(t);

  const first = view.firstLineAt;
  // A temporary song has no lyrics: keep its title up for a while, longer than a normal intro.
  const live = !!state.now?.song?.live;
  $("osd-title").hidden = !(has && t < (live ? 12 : Math.min(first != null ? first - 1.5 : 6, 8)));
  const intro = $("intro");
  const toFirst = first != null ? first - t : -1;
  if (has && toFirst > 0.3) {
    intro.hidden = false;
    intro.textContent = `前奏 · 還有 ${Math.max(1, Math.ceil(toFirst))} 秒`;
  } else intro.hidden = true;

  const next = state.queue[0];
  const remain = clock.duration - t;
  const nextEl = $("osd-next");
  if (has && next?.song && remain <= 10 && remain > 0) {
    nextEl.hidden = false;
    const text = `${next.song.title}（${next.singer}）`;
    if (nextEl.dataset.text !== text) {
      nextEl.dataset.text = text;
      nextEl.innerHTML = "<b>下一首</b>";
      nextEl.append(text);
    }
  } else nextEl.hidden = true;

  requestAnimationFrame(frame);
}

(async () => {
  const p = await invoke<PhoneInfo>("phone_info");
  if (p.ok) media = { base: p.local_base, key: p.key };
  state = await invoke<State>("get_state");
  look();
  onSongChange();
  requestAnimationFrame(frame);
})();
