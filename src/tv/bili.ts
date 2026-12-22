import { invoke } from "@tauri-apps/api/core";
const origin = "https://player.bilibili.com";
type Stream = {seq:number; target:number; pos:number};
let active: {qid:number; frame:HTMLIFrameElement; control:Record<string,unknown>} | undefined;
function sync(){
  if (active) active.frame.contentWindow?.postMessage(active.control,origin);
}
export function online(id:string, qid:number, stream:Stream|null, playing:boolean, gain:number){
  if (active && (active.qid!==qid || !stream)) {
    active.frame.remove();
    active=undefined;
  }
  if (!stream || !/^bili:BV[a-zA-Z0-9]{10}:\d+$/.test(id)) return;
  const control={kara:"control",playing,gain,seq:stream.seq,target:stream.target};
  if (!active) {
    const [,bvid,p]=id.split(":");
    const frame=document.createElement("iframe");
    frame.id="bili-player";
    frame.title="哔哩哔哩";
    frame.allow="autoplay; fullscreen";
    frame.sandbox.add("allow-scripts","allow-same-origin");
    frame.referrerPolicy="no-referrer";
    frame.src=origin+"/player.html?"+new URLSearchParams({bvid,p,autoplay:"1",muted:"1",danmaku:"0"});
    frame.onload=sync;
    control.target=stream.pos;
    active={qid,frame,control};
    document.getElementById("shade")!.before(frame);
  } else {
    if (active.control.seq===control.seq) control.target=Number(active.control.target);
    active.control=control;
  }
  sync();
}
setInterval(sync,750);
window.addEventListener("message",e=>{
  if (!active || e.origin!==origin || e.source!==active.frame.contentWindow ||
      e.data?.kara!=="status" || e.data.seq!==active.control.seq) return;
  const {event,seq,pos,duration}=e.data;
  if (!["progress","ended"].includes(event) || !Number.isFinite(pos) || !Number.isFinite(duration)) return;
  void invoke("bili_report",{qid:active.qid,seq,pos,duration,event});
});
