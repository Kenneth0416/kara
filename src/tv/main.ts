import { upgradeInvite } from "../shared/mobileInvite";
import { online } from "./bili";
import { playKtv } from "./progressive";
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
interface Item { qid: number; singer: string; avatar?: string; song: SongPub | null }
const requester = (item: Item) => item.avatar ? `${item.avatar} ${item.singer}` : item.singer;
interface State { stream?:Parameters<typeof online>[2]; gain?:number; preload_qid?: number | null; now: Item | null; queue: Item[]; playing: boolean; loading: boolean; video_gap: number; theme?: string }
interface Playback {
  qid: number | null; sampled_at: number;
  status: { position: number; duration: number; playing: boolean; open: boolean; api: string };
}
interface PhoneInfo { url:string; ok: boolean; local_base: string; key: string; qr_svg: string }

const $ = (id: string) => document.getElementById(id)!;
const view = new LyricsView($("lyrics"));
let video = $("video") as HTMLVideoElement;
let standby = $("standby") as HTMLVideoElement;
let warmQid: number | null = null;
function movieUrl(id: string, qid: number) {
  return `${media.base}/media/${encodeURIComponent(id)}/video?k=${media.key}&qid=${qid}`;
}
function release(el: HTMLVideoElement) {
  el.pause();
  el.hidden = true;
  el.playbackRate = 1;
  if (el.hasAttribute("src")) {
    el.removeAttribute("src");
    el.load();
  }
}
function warmNext() {
  // Keep the decoded first frame while Rust is promoting this exact occurrence.
  if (state.loading && warmQid !== null && warmQid === currentQid) return;
  const next = state.queue[0];
  const wanted = next?.song?.video && media.base && next.qid === state.preload_qid ? next.qid : null;
  if (wanted === warmQid) return;
  release(standby);
  warmQid = wanted;
  if (wanted !== null && next.song) standby.src = movieUrl(next.song.id, wanted);
}

let state: State = { now: null, queue: [], playing: false, loading: false, video_gap: 0 };
let currentQid: number | null = null;
let clock = { pos: 0, at: performance.now(), playing: false, duration: 0 };
let shownPos = 0;
let media = { base: "", key: "" };

let videoRequest: AbortController | undefined;
async function onSongChange() {
  videoRequest?.abort();
  const now = state.now;
  currentQid = now?.qid ?? null;
  view.setLyrics(null);
  resetSync();
  release(video);
  document.documentElement.classList.toggle("ktv", !!now?.song?.id.startsWith("k"));
  shownPos = 0;
  clock = { pos: 0, at: performance.now(), playing: false, duration: 0 };
  if (!now?.song) return;
  const qid = now.qid;
  $("osd-title").querySelector(".t")!.textContent = now.song.title;
  $("osd-title").querySelector(".a")!.textContent = now.song.artist;
  $("osd-title").querySelector(".s")!.textContent = `點歌者　${requester(now)}`;
  if (state.stream) return;
  if (now.song.video && media.base && !state.loading) {
    // Shown only once a frame is decodable; a file the system can't play keeps the background.
    const url = movieUrl(now.song.id, qid);
    if (qid === warmQid && !standby.error) {
      [video, standby] = [standby, video];
      warmQid = null;
    } else if (now.song.id.startsWith("k")) {
      videoRequest = new AbortController();
      void playKtv(video, url, videoRequest.signal);
    } else video.src = url;
    watchFrames();
  }
  const text = await invoke<string>("lyrics", { songId: now.song.id });
  if (currentQid !== qid) return;
  view.setLyrics(text ? parseLrc(text) : null);
}

function look() {
  online(state.now?.song?.id??"",state.now?.qid??0,state.stream??null,state.playing,state.gain??0.8);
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
  const ready = state.loading && !e.payload.loading;
  state = e.payload;
  look();
  if (ready || (state.now?.qid ?? null) !== currentQid) onSongChange();
  warmNext();
});

// This machine's WASAPI render clock leads measured loopback by about 38 ms.
let audioLead = 0;
function audibleAt(at: number) {
  return clock.playing ? clock.pos + (at - clock.at) / 1000 - audioLead : clock.pos;
}

listen<Playback>("playback", (e) => {
  if (e.payload.qid !== currentQid || state.loading) return;
  const s = e.payload.status;
  audioLead = s.open && s.api === "wasapi" ? .038 : 0;
  const received = performance.now();
  const delay = Date.now() - e.payload.sampled_at;
  const at = received - (delay > 0 && delay < 500 ? delay : 0);
  const predicted = clock.pos + (at - clock.at) / 1000;
  // Smooth small packet timing variations without smoothing over seeks.
  const pos = clock.playing && s.playing && Math.abs(s.position - predicted) < .05
    ? predicted + .25 * (s.position - predicted) : s.position;
  clock = { pos, at, playing: s.playing, duration: s.duration };
  syncVideo(received);
});

for (const el of [video, standby]) {
  el.addEventListener("error", () => { el.hidden = true; });
  for (const event of ["loadeddata", "seeked", "canplay"]) {
    el.addEventListener(event, () => { if (el === video) syncVideo(performance.now()); });
  }
}

let frameHandle: number | undefined;
let lastSeek = -Infinity;
let lastFrame = -Infinity;
let drift = 0;
function resetSync() {
  if (frameHandle !== undefined) video.cancelVideoFrameCallback(frameHandle);
  frameHandle = undefined;
  lastSeek = lastFrame = -Infinity;
  drift = 0;
}

declare global {
  interface Window { karaFrame?: (row: [number | null, number, number, boolean, number, number]) => void }
}

function watchFrames() {
  if (!video.requestVideoFrameCallback) return;
  const active = video;
  frameHandle = active.requestVideoFrameCallback((_, meta) => {
    if (active !== video) return;
    watchFrames();
    window.karaFrame?.([currentQid, Date.now() + meta.expectedDisplayTime - performance.now(),
      meta.mediaTime, video.hidden, meta.presentedFrames, video.videoWidth]);
    if (!clock.playing || video.hidden || video.seeking || video.paused) return;
    // Compare PTS with audio at composition, not currentTime sampled a frame later.
    const error = audibleAt(meta.expectedDisplayTime) - state.video_gap - meta.mediaTime;
    drift = meta.expectedDisplayTime - lastFrame > 200 ? error : .7 * drift + .3 * error;
    lastFrame = meta.expectedDisplayTime;
    steer(drift);
  });
}

function steer(seconds: number) {
  const rate = Math.abs(seconds) < .008 ? 1 : 1 + Math.max(-.08, Math.min(.08, seconds * 2));
  if (Math.abs(video.playbackRate - rate) >= .005) video.playbackRate = rate;
}

function syncVideo(at: number) {
  if (!video.hasAttribute("src") || state.loading || !clock.duration || video.error || video.seeking) return;
  if (video.readyState < 2) return;
  const target = audibleAt(at) - (state.video_gap || 0);
  if (!clock.playing || target < 0) {
    if (!video.paused) video.pause();
    if (!clock.playing && Math.abs(video.currentTime - Math.max(0, target)) > .035)
      video.currentTime = Math.max(0, target);
    if (target >= 0) video.hidden = false;
    return;
  }
  if (video.ended && target >= video.duration - .05) return;
  const error = target - video.currentTime;
  // Catch up before revealing a cold decoder. After that only seek on a
  // discontinuity; a player waiting on the next fragment cannot seek ahead.
  const jump = Math.abs(error) > (video.hidden ? .028 : .25);
  if (jump && at - lastSeek > 450 && (!video.src.startsWith("blob:") ||
      (video.buffered.length && target < video.buffered.end(video.buffered.length - 1)))) {
    lastSeek = at;
    lastFrame = -Infinity;
    video.playbackRate = 1;
    video.currentTime = target + .012;
    return;
  }
  video.hidden = false;
  if (at - lastFrame > 200) steer(error);
  if (video.paused) video.play().catch(() => {});
}

function frame() {
  // Interpolate between 30 Hz clock updates; never step backwards by small amounts.
  const at = performance.now();
  let t = Math.max(0, audibleAt(at));
  if (clock.duration) t = Math.min(t, clock.duration);
  if (t < shownPos && shownPos - t < 0.06) t = shownPos;
  shownPos = t;

  const has = !!state.now && !state.loading;
  view.update(has ? t : -100);
  syncVideo(at);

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
    const text = `${next.song.title}（${requester(next)}）`;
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
  if (p.ok && p.qr_svg) {
    // Use the same server-rendered LAN code as the console. local_base is loopback.
    $("phone-qr").innerHTML = p.qr_svg;
    $("phone-invite").hidden = false;
    void upgradeInvite(p,()=>{ $("phone-qr").innerHTML=p.qr_svg; });
  }
  state = await invoke<State>("get_state");
  look();
  onSongChange();
  warmNext();
  requestAnimationFrame(frame);
})();
