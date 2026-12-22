import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { runInNewContext } from "node:vm";

const script=readFileSync(new URL("../src-tauri/src/bili-results.js",import.meta.url),"utf8");
test("Bilibili desktop search keeps one row per BV with cover, uploader and duration",()=>{
  let poll;
  const card={
    querySelector(s){
      if(s.startsWith("picture")) return {getAttribute:()=>"//i2.hdslb.com/bfs/archive/abc.jpg@small"};
      if(s.startsWith("h3")) return {textContent:"稻香 KTV"};
      if(s.endsWith("duration"))return {innerText:"07:28"};
      if(s.endsWith("author"))return {innerText:" test "};
    }
  };
  const a={pathname:"/zh-Hans/video/BV1DM4y1e7SW/",closest:()=>card};
  const document={title:"",querySelectorAll:()=>[a,a,{...a,pathname:"/video/invalid"}]};
  const window={};
  runInNewContext(script,{window,top:window,location:new URL("https://search.bilibili.com/video"),document,
    setInterval:fn=>{poll=fn},clearInterval(){},URL,performance});
  poll();
  assert.deepEqual(JSON.parse(document.title.slice("kara-results:".length)),[
    ["BV1DM4y1e7SW","稻香 KTV","https://i2.hdslb.com/bfs/archive/abc.jpg@480w_270h_1c.webp","07:28","test"]
  ]);
});
