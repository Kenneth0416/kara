(() => {
  if (location.origin !== 'https://search.bilibili.com' || window !== top) return;
  window.addEventListener('click', e => {
    const a = e.target.closest('a[href]');
    if (!a) return;
    const url = new URL(a.href);
    if (!/^\/(?:zh-Hans\/|zh-Hant\/|en\/)?video\/BV[a-zA-Z0-9]{10}\/?$/.test(url.pathname)) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    const card = a.closest('.bili-video-card,.video-list-item,.video-item');
    const name = card?.querySelector('h3,[class*="card__info--tit"]');
    const title = name?.title || name?.textContent || a.title || a.textContent;
    location.assign('/kara-pick?' + new URLSearchParams({link:url.origin+url.pathname+"?p="+(url.searchParams.get("p") || "1"), title:title.trim().slice(0,100)}));
  },true);
})();
