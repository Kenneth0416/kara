// TV window: full-screen background (video later) + two-line lyrics + transient OSD.
// No controls here: everything is driven from the console / phones.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { parseLrc } from "../shared/lrc";
import { LyricsView } from "../shared/lyricsView";

interface SongPub { id: string; title: string; artist: string }
interface Item { qid: number; singer: string; song: SongPub | null }
interface State { now: Item | null; queue: Item[]; playing: boolean }
interface Playback { status: { position: number; duration: number; playing: boolean }; qid: number | null }

const view = new LyricsView(document.getElementById("lyrics")!);
const osdTitle = document.getElementById("osd-title")!;
const osdCount = document.getElementById("osd-count")!;
const osdNext = document.getElementById("osd-next")!;

let state: State = { now: null, queue: [], playing: false };
let currentQid: number | null = null;
let clock = { pos: 0, at: performance.now(), playing: false, duration: 0 };
let shownPos = 0;

async function onSongChange() {
  const now = state.now;
  currentQid = now?.qid ?? null;
  view.setLyrics(null);
  if (!now?.song) return;
  const qid = now.qid;
  const text = await invoke<string>("lyrics", { songId: now.song.id });
  if (currentQid !== qid) return;
  view.setLyrics(text ? parseLrc(text) : null);
  osdTitle.querySelector(".t")!.textContent = now.song.title;
  osdTitle.querySelector(".a")!.textContent = now.song.artist;
  osdTitle.querySelector(".s")!.textContent = `演唱：${now.singer}`;
}

listen<State>("state", (e) => {
  state = e.payload;
  if ((state.now?.qid ?? null) !== currentQid) onSongChange();
});

listen<Playback>("playback", (e) => {
  const s = e.payload.status;
  clock = { pos: s.position, at: performance.now(), playing: s.playing, duration: s.duration };
});

function frame() {
  // Interpolate between 30 Hz clock updates; never step backwards by small amounts.
  let t = clock.playing ? clock.pos + (performance.now() - clock.at) / 1000 : clock.pos;
  if (clock.duration) t = Math.min(t, clock.duration);
  if (t < shownPos && shownPos - t < 0.06) t = shownPos;
  shownPos = t;

  const has = !!state.now;
  view.update(has ? t : -1);

  // OSD: title during the intro, countdown before the first line, next song in the last 10 s.
  const first = view.firstLineAt;
  osdTitle.hidden = !(has && t < Math.min(first != null ? first - 1.2 : 6, 8));
  const toFirst = first != null ? first - t : -1;
  if (has && toFirst > 0 && toFirst <= 3.2) {
    osdCount.hidden = false;
    const n = Math.ceil(toFirst - 0.2);
    osdCount.textContent = "●".repeat(Math.max(0, Math.min(3, n)));
  } else osdCount.hidden = true;
  const next = state.queue[0];
  const remain = clock.duration - t;
  if (has && next?.song && remain <= 10 && remain > 0) {
    osdNext.hidden = false;
    osdNext.textContent = `下一首：${next.song.title}（${next.singer}）`;
  } else osdNext.hidden = true;

  requestAnimationFrame(frame);
}

invoke<State>("get_state").then((s) => {
  state = s;
  onSongChange();
});
requestAnimationFrame(frame);
