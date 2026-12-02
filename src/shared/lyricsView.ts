// Two-line KTV lyric display. Line i lives in slot i % 2 (top left / bottom right);
// each slot shows the first line of its parity that has not finished yet.

import { Lrc, LrcLine, wordProgress } from "./lrc";

export class LyricsView {
  private slots: HTMLElement[];
  private shown: (LrcLine | null)[] = [null, null];
  private spans: HTMLElement[][] = [[], []];
  private lrc: Lrc | null = null;

  constructor(root: HTMLElement) {
    root.classList.add("lyrics");
    root.innerHTML = '<div class="lyr-line top"></div><div class="lyr-line bottom"></div>';
    this.slots = [...root.querySelectorAll<HTMLElement>(".lyr-line")];
  }

  setLyrics(lrc: Lrc | null) {
    this.lrc = lrc;
    this.shown = [null, null];
    this.slots.forEach((s) => (s.innerHTML = ""));
  }

  get firstLineAt(): number | null {
    return this.lrc?.lines[0]?.t ?? null;
  }

  update(t: number) {
    const lines = this.lrc?.lines ?? [];
    // Show lyrics from 3 s before the first line.
    const first = lines[0];
    const active = first && t > first.t - 3;
    for (let s = 0; s < 2; s++) {
      let line: LrcLine | null = null;
      if (active) {
        for (let i = s; i < lines.length; i += 2) {
          // keep a finished line up a little while the other slot is singing
          if (lines[i].end + 0.25 > t) {
            line = lines[i];
            break;
          }
        }
      }
      if (line !== this.shown[s]) this.render(s, line);
      const spans = this.spans[s];
      if (line) {
        line.words.forEach((w, j) => {
          const p = Math.round(wordProgress(w, t) * 1000) / 10;
          const el = spans[j];
          if (el && el.dataset.p !== String(p)) {
            el.dataset.p = String(p);
            el.style.setProperty("--p", p + "%");
          }
        });
      }
    }
  }

  private render(s: number, line: LrcLine | null) {
    this.shown[s] = line;
    const slot = this.slots[s];
    slot.innerHTML = "";
    this.spans[s] = [];
    if (!line) return;
    for (const w of line.words) {
      const span = document.createElement("span");
      span.className = "w";
      span.textContent = w.text;
      span.style.setProperty("--p", "0%");
      slot.appendChild(span);
      this.spans[s].push(span);
    }
  }
}
