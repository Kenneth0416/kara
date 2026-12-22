(() => {
  if (location.origin !== "https://search.bilibili.com" || window !== top) return;
  let first = 0;
  function thumbnail(card) {
    const img = card?.querySelector("picture img,img");
    const src = img?.getAttribute("data-src") || img?.getAttribute("src") ||
      card?.querySelector("source")?.getAttribute("srcset")?.split(" ")[0];
    if (!src) return "";
    try {
      const u = new URL(src, location.href);
      if (!u.hostname.endsWith(".hdslb.com") || !u.pathname.startsWith("/bfs/")) return "";
      return "https://" + u.hostname + u.pathname.split("@")[0] + "@480w_270h_1c.webp";
    } catch { return ""; }
  }
  const poll = setInterval(() => {
    const rows = new Map();
    for (const a of document.querySelectorAll("a[href*='/video/BV']")) {
      const id = a.pathname.match(/^\/(?:zh-Hans\/|zh-Hant\/|en\/)?video\/(BV[a-zA-Z0-9]{10})\/?$/)?.[1];
      if (!id || rows.has(id)) continue;
      const card = a.closest(".bili-video-card,.video-list-item,.video-item");
      const h = card?.querySelector("h3,[class*='card__info--tit']");
      const title = (h?.textContent || h?.title || a.title || a.textContent).trim();
      if (!title) continue;
      const stats = card?.querySelector(".bili-video-card__stats__duration")?.innerText || card?.innerText || "";
      const duration = stats.match(/(?:^|\s)((?:\d{1,2}:)?\d{1,3}:\d{2})(?:\s|$)/)?.[1] || "";
      const owner = card?.querySelector(".bili-video-card__info--owner, a[href*='space.bilibili.com']");
      const up = card?.querySelector(".bili-video-card__info--author")?.innerText.trim()
        || owner?.innerText.split(/[·\n]/)[0].trim() || "";
      rows.set(id,[id,title.slice(0,90),thumbnail(card),duration,up.slice(0,40)]);
      if (rows.size === 16) break;
    }
    if (!rows.size) {
      if (!document.querySelector(".search-empty,.bili-search-empty,.search-nothing")) return;
    } else {
      first ||= performance.now();
      if (performance.now()-first < 900 && [...rows.values()].some(r=>!r[2] || !r[3] || !r[4])) return;
    }
    clearInterval(poll);
    document.title = "kara-results:" + JSON.stringify([...rows.values()]);
  }, 300);
})();
