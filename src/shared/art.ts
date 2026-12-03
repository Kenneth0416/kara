// Artwork: the song's cover if it has one, otherwise a generated tile with its first character.
// Generated tiles only carry a palette slot (data-pal 0–7); the colours come from the theme CSS.

export interface ArtSong { id: string; title: string; cover?: boolean }

const SLOTS = 8;

function hash(s: string): number {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
  return h >>> 0;
}

/** Palette slot of a song or artist id (0–7). */
export function artSlot(id: string): number {
  return hash(id) % SLOTS;
}

export function artStyle(song: ArtSong | null | undefined, mediaBase: string, key: string): { attrs: string; glyph: string } {
  if (!song) return { attrs: "", glyph: "♪" };
  if (song.cover && mediaBase)
    return { attrs: `style="background-image:url('${mediaBase}/media/${encodeURIComponent(song.id)}/cover?k=${key}')"`, glyph: "" };
  const glyph = [...song.title.trim()][0] ?? "♪";
  return { attrs: `data-pal="${hash(song.id) % SLOTS}"`, glyph };
}

export function artHtml(song: ArtSong | null | undefined, mediaBase: string, key: string, cls = ""): string {
  const { attrs, glyph } = artStyle(song, mediaBase, key);
  const g = glyph.replace(/[&<>"]/g, "");
  return `<div class="art ${cls}" ${attrs}>${g ? `<span class="glyph">${g}</span>` : ""}</div>`;
}
