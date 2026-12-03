// Visual themes shared by the console and the TV. The choice lives in the core (kara-user.json)
// and arrives with every state update, so the console, TV and phones always match.
// Keep the id list in sync with THEMES in src-tauri/src/core.rs and the phone page.

export interface ThemeInfo {
  id: string;
  name: string;
  en: string;
  /** Swatch colours for the picker: background first, then accents. */
  sw: string[];
}

export const THEMES: ThemeInfo[] = [
  { id: "lounge", name: "輕唱", en: "Lounge", sw: ["#101312", "#d4f257", "#3da394", "#fa9159"] },
  { id: "neon", name: "霓虹招牌", en: "Neon Signage", sw: ["#0b0a14", "#ff3e9a", "#34f5ff", "#ffb43a"] },
  { id: "bauhaus", name: "包浩斯", en: "Bauhaus", sw: ["#efeee9", "#d7301f", "#f3bd17", "#1c4b9c"] },
  { id: "brutal", name: "新粗野主義", en: "Neo-Brutalism", sw: ["#f3f3ee", "#ff6b6b", "#ffd23f", "#3ddc97"] },
  { id: "ink", name: "水墨宣紙", en: "Ink & Paper", sw: ["#e8e7e1", "#1c1c1a", "#6f706b", "#b8352a"] },
  { id: "hifi", name: "卡帶音響", en: "Hi-Fi Hardware", sw: ["#cfcec8", "#20201d", "#ff5a1f", "#ffb02e"] },
  { id: "citypop", name: "城市流行", en: "City Pop", sw: ["#8fd9ec", "#ff9ec4", "#ffcf5c", "#1d2b55"] },
  { id: "riso", name: "孔版印刷", en: "Risograph", sw: ["#f5f3ee", "#0078bf", "#ff48b0", "#ffe800"] },
  { id: "glass", name: "空間玻璃", en: "Spatial Glass", sw: ["#10161a", "#d0612e", "#1f7a80", "#5a2a55"] },
];

// Web fonts per theme. Without internet the system fallbacks in the CSS take over
// (PingFang / Songti / Kaiti on Mac, Microsoft JhengHei / PMingLiU / DFKai-SB on Windows).
const FONTS: Record<string, string[]> = {
  neon: ["Chiron+Sung+HK:wght@400;700;900", "Chiron+Hei+HK:wght@400;500;700", "Tilt+Neon"],
  bauhaus: ["Jost:wght@400;600;800", "Noto+Sans+TC:wght@400;500;700;900"],
  brutal: ["Archivo+Black", "JetBrains+Mono:wght@500;700", "Noto+Sans+TC:wght@400;500;700;900"],
  ink: ["LXGW+WenKai+TC:wght@400;700", "Noto+Serif+TC:wght@400;700", "Cormorant+Garamond:ital,wght@1,500"],
  hifi: ["Michroma", "Share+Tech+Mono", "Noto+Sans+TC:wght@400;500;700"],
  citypop: ["Kanit:ital,wght@1,700;1,800", "Yellowtail", "Noto+Sans+TC:wght@400;500;700;900"],
  riso: ["Noto+Serif+TC:wght@700;900", "Rubik+Mono+One", "Noto+Sans+TC:wght@400;500;700"],
  glass: ["Manrope:wght@500;700;800", "Noto+Sans+TC:wght@400;500;700;800"],
};

const loaded = new Set<string>();

function loadFonts(id: string) {
  for (const fam of FONTS[id] ?? []) {
    if (loaded.has(fam)) continue;
    loaded.add(fam);
    // One link per family so a single unavailable family can't block the others.
    const l = document.createElement("link");
    l.rel = "stylesheet";
    l.href = `https://fonts.googleapis.com/css2?family=${fam}&display=swap`;
    document.head.appendChild(l);
  }
}

export function normalizeTheme(id: string | null | undefined): string {
  return THEMES.some((t) => t.id === id) ? id! : "lounge";
}

/** Apply a theme to this window. Returns the id actually applied. */
export function applyTheme(id: string | null | undefined): string {
  const t = normalizeTheme(id);
  const root = document.documentElement;
  if (root.dataset.theme !== t) {
    root.dataset.theme = t;
    loadFonts(t);
    try { localStorage.setItem("kara.theme", t); } catch { /* ignore */ }
  }
  return t;
}

/** Paint the last used theme before the first state arrives, so the window doesn't flash. */
export function applyCachedTheme() {
  let t: string | null = null;
  try { t = localStorage.getItem("kara.theme"); } catch { /* ignore */ }
  applyTheme(t);
}

// Ambient colours per artwork slot (see art.ts). The glass theme tints its background
// with the slot of the song being sung, so every song gets its own mood.
const AMBIENT: [string, string, string][] = [
  ["#1f7a80", "#3da394", "#14323a"], ["#d0612e", "#fa9159", "#5a2a35"], ["#3b4a9c", "#525c8f", "#1b1f3a"],
  ["#b8456a", "#d9667f", "#3a1a2c"], ["#6a4fc9", "#8f7ad9", "#241b48"], ["#2f7fb8", "#5aa6d9", "#13304a"],
  ["#b88a2a", "#c9a23f", "#3a2a10"], ["#3f9a4a", "#6fb36a", "#16361a"],
];

export function setAmbient(slot: number | null) {
  const s = document.documentElement.style;
  if (slot == null) {
    s.removeProperty("--amb-a"); s.removeProperty("--amb-b"); s.removeProperty("--amb-c");
    return;
  }
  const [a, b, c] = AMBIENT[slot % AMBIENT.length];
  s.setProperty("--amb-a", a); s.setProperty("--amb-b", b); s.setProperty("--amb-c", c);
}
