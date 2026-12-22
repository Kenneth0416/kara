// KTV lyrics on the TV: the line being sung, large and centred, filling word by word,
// with the next line underneath. Font size shrinks so a long line still fits one row.

import { Lrc, LrcLine, wordProgress } from "./lrc";

export class LyricsView {
  private cur: HTMLElement;
  private next: HTMLElement;
  private shownCur: LrcLine | null = null;
  private shownNext: LrcLine | null = null;
  private spans: HTMLElement[] = [];
  private lrc: Lrc | null = null;

  constructor(root: HTMLElement) {
    root.classList.add("lyrics");
    root.innerHTML = '<div class="lyr-cur"></div><div class="lyr-next"></div>';
    this.cur = root.querySelector(".lyr-cur")!;
    this.next = root.querySelector(".lyr-next")!;
    const refit = () => {
      if (!root.isConnected) return;
      this.shrink(this.cur);
      this.shrink(this.next);
    };
    document.fonts.addEventListener("loadingdone", refit);
    new MutationObserver(refit).observe(root, {subtree:true, attributes:true, attributeFilter:["lang"]});
    new MutationObserver(refit).observe(document.documentElement, {attributes:true, attributeFilter:["data-theme"]});
  }

  setLyrics(lrc: Lrc | null) {
    this.lrc = lrc;
    this.shownCur = this.shownNext = null;
    this.cur.innerHTML = this.next.innerHTML = "";
    this.spans = [];
  }

  get firstLineAt(): number | null {
    return this.lrc?.lines[0]?.t ?? null;
  }

  update(t: number) {
    const lines = this.lrc?.lines ?? [];
    let cur: LrcLine | null = null;
    let nxt: LrcLine | null = null;
    if (lines.length && t >= lines[0].t - 6) {
      let i = 0;
      for (let k = 0; k < lines.length; k++) if (lines[k].t <= t + 0.15) i = k;
      cur = lines[i];
      nxt = lines[i + 1] ?? null;
      // Long pause after a finished line: show the coming line already.
      if (cur.end + 0.6 < t && nxt && nxt.t - t < 4) {
        cur = nxt;
        nxt = lines[i + 2] ?? null;
      }
      if (cur.end + 3 < t && !(nxt && nxt.t - t < 4)) cur = nxt = null;
    }
    if (cur !== this.shownCur) this.renderCur(cur);
    if (nxt !== this.shownNext) {
      this.shownNext = nxt;
      this.next.textContent = nxt?.text ?? "";
      this.shrink(this.next);
    }
    if (cur) {
      cur.words.forEach((w, j) => {
        const p = Math.round(wordProgress(w, t) * 1000) / 10;
        const el = this.spans[j];
        if (el && el.dataset.p !== String(p)) {
          el.dataset.p = String(p);
          el.style.setProperty("--p", p + "%");
        }
      });
    }
  }

  private renderCur(line: LrcLine | null) {
    this.shownCur = line;
    this.cur.innerHTML = "";
    this.spans = [];
    if (!line) return;
    for (const w of line.words) {
      const span = document.createElement("span");
      span.className = "w";
      span.dataset.text = w.text;
      span.textContent = w.text;
      span.style.setProperty("--p", "0%");
      this.cur.appendChild(span);
      this.spans.push(span);
    }
    this.shrink(this.cur);
  }

  private shrink(el: HTMLElement) {
    el.style.fontSize = "";
    const max = el.parentElement!.clientWidth;
    const w = el.scrollWidth;
    if (w > max && w > 0) el.style.fontSize = `${(parseFloat(getComputedStyle(el).fontSize) * max * 0.98) / w}px`;
  }
}
