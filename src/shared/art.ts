// Artwork: the song's cover if it has one, otherwise a generated gradient with its first character.

export interface ArtSong { id: string; title: string; cover?: boolean }

const PALETTES = [
  ["#3da394", "#1d4f48"], ["#fa9159", "#a8433a"], ["#525c8f", "#272b4a"], ["#d9667f", "#6d2a3f"],
  ["#8f7ad9", "#3b2f6e"], ["#5aa6d9", "#1f4a6e"], ["#c9a23f", "#6b4b19"], ["#6fb36a", "#2d5a2a"],
];

function hash(s: string): number {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
  return h >>> 0;
}

export function artStyle(song: ArtSong | null | undefined, mediaBase: string, key: string): { style: string; glyph: string } {
  if (!song) return { style: "background:#272c2a", glyph: "♪" };
  if (song.cover && mediaBase)
    return { style: `background-image:url('${mediaBase}/media/${encodeURIComponent(song.id)}/cover?k=${key}')`, glyph: "" };
  const [a, b] = PALETTES[hash(song.id) % PALETTES.length];
  const glyph = [...song.title.trim()][0] ?? "♪";
  return { style: `background:linear-gradient(135deg, ${a}, ${b})`, glyph };
}

export function artHtml(song: ArtSong | null | undefined, mediaBase: string, key: string, cls = ""): string {
  const { style, glyph } = artStyle(song, mediaBase, key);
  const g = glyph.replace(/[&<>"]/g, "");
  return `<div class="art ${cls}" style="${style}">${g ? `<span class="glyph">${g}</span>` : ""}</div>`;
}
