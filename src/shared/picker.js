// Shared by WebView and phone. Native fields hold data, never open the system menu.
(() => {
  const pickers = new WeakMap();
  let open = null;
  function close(focus = false) {
    if (!open) return;
    const { panel, button } = open;
    open = null;
    panel.remove();
    button.setAttribute("aria-expanded", "false");
    if (focus) button.focus({preventScroll:true});
  }

  function show(field, button) {
    if (open?.button === button) return close(true);
    close();
    const panel = document.createElement("div");
    panel.className = "kara-menu";
    panel.id = "kara-choices";
    panel.role = "listbox";
    panel.setAttribute("aria-label", button.title);
    const options = Array.from(field.options);
    const wide = options.length > 6 && !!field.closest(".group-tools,#group-tools");
    panel.classList.toggle("two", wide);
    const items = options.map((option, index) => {
      const item = document.createElement("button");
      item.type = "button";
      item.role = "option";
      item.tabIndex = -1;
      item.disabled = option.disabled;
      item.textContent = option.text;
      item.setAttribute("aria-selected", String(option.selected));
      item.onclick = () => {
        close(true);
        if (index === field.selectedIndex) return;
        field.selectedIndex = index;
        field.dispatchEvent(new Event("change", {bubbles:true}));
        const key = field.dataset.group;
        if (key) queueMicrotask(()=>document.querySelector('[data-group="'+key+'"] + .kara-pick')?.focus({preventScroll:true}));
      };
      panel.append(item);
      return item;
    });
    document.body.append(panel);
    button.setAttribute("aria-expanded","true");
    open = { panel, button };
    const rect = button.getBoundingClientRect();
    panel.style.width = Math.min(innerWidth - 24, Math.max(rect.width, wide ? 310 : field.id.includes("device") ? 360 : 184))+"px";
    const below = innerHeight - rect.bottom - 18, above = rect.top - 18;
    const up = below < panel.offsetHeight && above > below;
    panel.style.maxHeight = Math.max(40,up ? above : below)+"px";
    panel.style.left = Math.max(12,Math.min(rect.left,innerWidth-panel.offsetWidth-12))+"px";
    panel.style.top = (up ? rect.top - panel.offsetHeight - 6 : rect.bottom + 6)+"px";
    const move = i => {
      if (!items[i] || items[i].disabled) return;
      items[i].focus({preventScroll:true});
      items[i].scrollIntoView({block:"nearest"});
    };
    panel.onkeydown = e => {
      e.stopPropagation();
      if (e.key === "Escape" || e.key === "Tab") { close(true); return; }
      const i = items.indexOf(document.activeElement);
      const step = wide ? 2 : 1;
      const to = {ArrowRight:i+1,ArrowLeft:i-1,ArrowUp:i-step,ArrowDown:i+step,Home:0,End:items.length-1}[e.key];
      if (to !== undefined) { e.preventDefault(); move(to); }
    };
    move(Math.max(0,field.selectedIndex));
  }

  function mount(field) {
    if (pickers.has(field)) return;
    const button = document.createElement("button");
    button.type = "button";
    button.className = "kara-pick";
    button.innerHTML = '<span></span><svg viewBox="0 0 16 16" aria-hidden="true"><path d="m3 6 5 5 5-5"/></svg>';
    button.setAttribute("aria-haspopup","listbox");
    button.setAttribute("aria-expanded","false");
    const name = field.getAttribute("aria-label") || field.title || (field.id==="device"?"音訊裝置":"輸入裝置");
    function sync() {
      const text = field.selectedOptions[0]?.text || name;
      button.firstChild.textContent = text;
      button.title = name;
      button.setAttribute("aria-label",name===text ? name : name+" · "+text);
      button.disabled = field.disabled || !field.options.length;
      button.classList.toggle("chosen", !!field.value && !field.closest(".drawer"));
      if (button.disabled && open?.button === button) close();
    }
    button.onclick = () => show(field,button);
    button.onkeydown = e => {
      if (e.key === " ") e.stopPropagation();
      if (["ArrowDown","ArrowUp"].includes(e.key)) { e.preventDefault(); show(field,button); }
    };
    field.hidden = true;
    field.after(button);
    field.addEventListener("change",sync);
    new MutationObserver(sync).observe(field,{childList:true,attributes:true,subtree:true});
    pickers.set(field,sync);
    sync();
  }
  function update() {
    if (open && !open.button.getClientRects().length) close();
    document.querySelectorAll("select").forEach(f => pickers.has(f) ? pickers.get(f)() : mount(f));
  }
  document.addEventListener("pointerdown",e=>{
    if (open && !open.panel.contains(e.target) && !open.button.contains(e.target)) close();
  },true);
  window.addEventListener("resize",()=>close());
  document.addEventListener("scroll",e=>{if(open && e.target!==open.panel) close();},true);
  document.addEventListener("kara-sync",update);
  document.addEventListener("focusin",e=>{
    if(open && !open.panel.contains(e.target) && e.target!==open.button) close();
  });
  update();
  const host = document.getElementById("content");
  if (host) new MutationObserver(update).observe(host,{childList:true});
})();
