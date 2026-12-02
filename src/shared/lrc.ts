// LRC parser: standard line tags [mm:ss.xx] plus enhanced word tags <mm:ss.xx>.
// Lines without word tags get their characters spread evenly over the line.

export interface LrcWord {
  t: number;
  end: number;
  text: string;
}

export interface LrcLine {
  t: number;
  end: number;
  text: string;
  words: LrcWord[];
}

export interface Lrc {
  title?: string;
  artist?: string;
  offset: number;
  lines: LrcLine[];
}

const LINE_TAG = /^\[(\d{1,3}):(\d{1,2}(?:[.:]\d{1,3})?)\]/;
const META_TAG = /^\[([a-zA-Z#]+):(.*)\]\s*$/;
const WORD_TAG = /<(\d{1,3}):(\d{1,2}(?:[.:]\d{1,3})?)>/g;

function secs(m: string, s: string): number {
  return parseInt(m, 10) * 60 + parseFloat(s.replace(":", "."));
}

function splitChars(text: string): string[] {
  // CJK one character per unit; latin words stay whole (with their trailing space).
  const out: string[] = [];
  const re = /[A-Za-z0-9'’]+\s*|\s+|./gu;
  let m: RegExpExecArray | null;
  while ((m = re.exec(text))) {
    if (/^\s+$/.test(m[0]) && out.length) out[out.length - 1] += m[0];
    else out.push(m[0]);
  }
  return out;
}

export function parseLrc(src: string): Lrc {
  const lrc: Lrc = { offset: 0, lines: [] };
  type Raw = { t: number; body: string };
  const raws: Raw[] = [];

  for (const rawLine of src.replace(/^﻿/, "").split(/\r?\n/)) {
    let line = rawLine.trim();
    if (!line) continue;
    const times: number[] = [];
    let m: RegExpExecArray | null;
    while ((m = LINE_TAG.exec(line))) {
      times.push(secs(m[1], m[2]));
      line = line.slice(m[0].length);
    }
    if (!times.length) {
      const meta = META_TAG.exec(line);
      if (meta) {
        const k = meta[1].toLowerCase();
        const v = meta[2].trim();
        if (k === "ti") lrc.title = v;
        else if (k === "ar") lrc.artist = v;
        else if (k === "offset") lrc.offset = (parseInt(v, 10) || 0) / 1000;
      }
      continue;
    }
    for (const t of times) raws.push({ t, body: line });
  }
  raws.sort((a, b) => a.t - b.t);

  // LRC offset: positive means lyrics appear earlier.
  const off = lrc.offset;
  for (let i = 0; i < raws.length; i++) {
    const { t, body } = raws[i];
    const nextT = i + 1 < raws.length ? raws[i + 1].t : t + 8;
    const words: LrcWord[] = [];
    const tags = [...body.matchAll(WORD_TAG)];
    if (tags.length) {
      const head = body.slice(0, tags[0].index).trim();
      if (head) words.push({ t, end: secs(tags[0][1], tags[0][2]), text: head });
      tags.forEach((tag, j) => {
        const start = secs(tag[1], tag[2]);
        const textEnd = j + 1 < tags.length ? tags[j + 1].index! : body.length;
        const text = body.slice(tag.index! + tag[0].length, textEnd);
        const end = j + 1 < tags.length ? secs(tags[j + 1][1], tags[j + 1][2]) : Math.min(nextT, start + 1);
        if (text) words.push({ t: start, end, text });
      });
    } else {
      const parts = splitChars(body);
      const dur = Math.min(nextT - t, Math.max(1.2, parts.length * 0.35)) * 0.95;
      parts.forEach((text, j) => {
        words.push({ t: t + (dur * j) / parts.length, end: t + (dur * (j + 1)) / parts.length, text });
      });
    }
    const text = words.map((w) => w.text).join("");
    if (!text.trim()) continue;
    const end = words.length ? words[words.length - 1].end : nextT;
    lrc.lines.push({
      t: t - off,
      end: end - off,
      text,
      words: words.map((w) => ({ ...w, t: w.t - off, end: w.end - off })),
    });
  }
  return lrc;
}

/** 0..1 progress of a word at time t. */
export function wordProgress(w: LrcWord, t: number): number {
  if (t <= w.t) return 0;
  if (t >= w.end) return 1;
  return (t - w.t) / Math.max(0.001, w.end - w.t);
}
