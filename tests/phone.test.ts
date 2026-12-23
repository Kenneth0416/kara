import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";

const html = readFileSync(new URL("../src-tauri/src/phone.html", import.meta.url), "utf8");
const script = html.split("<script>").at(-1)!.split("</script>")[0];

// Run the embedded phone page without connecting to a live room.
function phone(storage = new Map<string, string>()) {
  const main = {scrollTop:0, addEventListener() {}};
  const elements = Object.fromEntries([...html.matchAll(/ id="([^"]+)"/g)].map(([,id]) =>
    [id, { value: "", blur(){}, children: [], style: {}, classList: {toggle(){},contains(){return false},add(){},remove(){}},
      closest: () => main, querySelectorAll: () => [], getAttribute(k){return this[k]}, dataset: {}, setAttribute(k,v) { this[k] = v; }, showModal() {}, close() {}, addEventListener(event, handler) { this[event] = handler; } }]));
  let sent, socket;
  runInNewContext(script, {
    window: {addEventListener(){}}, history: {replaceState(){},pushState(){},back(){}},
    MutationObserver: class {observe(){}}, matchMedia: () => ({matches:false,addEventListener(){}}),
    document: { body: {classList:{toggle(){}}}, addEventListener(){}, querySelectorAll: () => [], getElementById: id => elements[id], querySelector: s => s==="main"?main:null,
      documentElement: {dataset: {}, style: {setProperty() {}, removeProperty() {}}} },
    getComputedStyle: () => ({getPropertyValue: () => ""}),
    location: { search: "?k=test", host: "localhost" }, URLSearchParams, crypto,
    localStorage: { getItem: k => storage.get(k), setItem: (k,v) => storage.set(k,v) },
    WebSocket: class { constructor() { socket = this; } readyState = 1; send(data) { sent = JSON.parse(data); } },
    fetch: () => new Promise(() => {}), requestAnimationFrame() {}, setInterval() {}, setTimeout() {}, clearTimeout() {},
  });
  function add(dataset = { add: "demo-0" }) {
    elements.songs.click({target:{closest: () => ({dataset})}});
    return sent;
  }
  function receive(state) {
    socket.onmessage({data: JSON.stringify({type:"state", queue:[], ...state})});
  }
  receive({now:null,dual:false});
  return {elements, add, receive, lastCommand: () => sent};
}

test("phone defaults, saved identity, cancellation and explicit queue insertion", () => {
  const storage = new Map<string,string>();
  const { elements, add } = phone(storage);
  const first = add();
  assert.match(first.singer, /^來賓[0-9]{4}$/);
  assert.equal(first.guest.avatar, elements.face.textContent);
  assert.match(first.guest.id, /^[a-f0-9]{16}$/);
  assert.equal(first.front, false);
  elements.profile.onclick();
  elements.name.value = " 家人 ";
  elements.faces.onclick({target:{tagName:"BUTTON",textContent:"🐳"}});
  elements["profile-form"].onsubmit({preventDefault(){}});
  const next = add({front: "demo-1"});
  assert.equal(next.front, true);
  assert.equal(next.singer, "家人");
  assert.deepEqual(next.guest, {id:first.guest.id, avatar:"🐳"});
  elements.profile.onclick();
  elements.name.value = "未保存";
  elements.cancel.onclick();
  assert.equal(add({add:"demo-2"}).singer, "家人");
  assert.deepEqual(phone(storage).add({add:"demo-3"}), add({add:"demo-3"}));
  assert.notEqual(phone().add().guest.id, first.guest.id);
});

test("no manual track remapping controls on phone, console or TV", () => {
  for (const path of ["src-tauri/src/phone.html", "console.html", "src/console/main.ts", "tv.html", "src/tv/main.ts"]) {
    const source = readFileSync(new URL("../" + path, import.meta.url), "utf8");
    assert.doesNotMatch(source, /reverse_tracks|btn-reverse|修正音軌|對調音軌|音軌對調/, path);
  }
});

test("phone toggles vocals both ways for current queue item only", () => {
  const {elements, receive, lastCommand} = phone();
  const now = {qid: 42, song: {id:"test", title:"試唱"}};
  for (const original of [false, true]) {
    receive({now, dual:true, original});
    assert.equal(elements.vocal.hidden, false);
    assert.equal(elements.vocal.textContent, original ? "原唱" : "伴奏");
    elements.vocal.onclick();
    assert.deepEqual(lastCommand(), {cmd:"vocal", qid:42, original:!original});
  }
  const last = lastCommand();
  receive({now, dual:false});
  assert.equal(elements.vocal.hidden, true);
  elements.vocal.onclick();
  assert.equal(lastCommand(), last);
});

test("Bilibili selection appends once with the same guest and title", () => {
  const {elements, add, lastCommand}=phone();
  const guest=add().guest;
  elements.q.value="【晴天】 https://b23.tv/example";
  elements.bili.onclick();
  elements["bili-add"].onclick();
  const msg=lastCommand();
  assert.equal(msg.cmd,"add_bili");
  assert.equal(msg.front,false);
  assert.equal(msg.title,"晴天");
  assert.deepEqual(msg.guest,guest);
});

test("Bilibili keyword preference persists without editing local input or duplicating KTV",()=>{
  const storage=new Map();
  let {elements:e}=phone(storage);
  e.q.value="周杰伦"; e.online.hidden=true;
  e.bili.onclick();
  assert.equal(e["bili-query"].textContent,"正在搜尋「周杰伦 KTV」…");
  assert.equal(e.q.value,"周杰伦");
  e["bili-ktv"].checked=false;
  e["bili-ktv"].onchange();
  assert.equal(e["bili-query"].textContent,"正在搜尋「周杰伦」…");
  e=phone(storage).elements;
  assert.equal(e["bili-ktv"].checked,false);
  e.bili.onclick();
  e.q.value="稻香 ktv";
  e["bili-ktv"].checked=true;
  e["bili-ktv"].onchange();
  assert.equal(e["bili-query"].textContent,"正在搜尋「稻香 ktv」…");
});
