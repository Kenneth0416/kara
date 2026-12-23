import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import {execFile} from "node:child_process";
const dir=path.join(process.env.APPDATA,"app.kara.ktv"), logs=path.join(dir,"diagnostics");
function write(data){
 try{
 fs.mkdirSync(logs,{recursive:true});
 const day=new Date().toISOString().slice(0,10);
 fs.appendFileSync(path.join(logs,day+".jsonl"),JSON.stringify({time:new Date(),...data})+"\n");
 }catch(e){console.warn(e.message)}
}
function cpu(){
 let idle=0,total=0;
 for(const {times} of os.cpus()){idle+=times.idle;total+=Object.values(times).reduce((a,b)=>a+b,0)}
 return {idle,total}
}
// Compare only fresh snapshots of the same playing track. A stalled
// playhead is a symptom, not proof of an audio dropout or USB failure.
export function tracker(){
 let stale=false,device,track,pos,since,stalled=false;
 return ({engine:e,device:d,state},age,now)=>{
  const flags=[];
  if(age>=3500){
   if(!stale)flags.push("snapshot_stale");
   stale=true;
   track=undefined;
   stalled=false;
   return flags;
  }
  if(stale)flags.push("snapshot_recovered");
  stale=false;
  const config=JSON.stringify([d?.id,e.api,e.open,e.buffer_frames,e.sample_rate,e.in_channels,e.input_name,d?.error]);
  if(device!==undefined&&config!==device){
   flags.push("device_changed");
   track=undefined;
   stalled=false;
  }
  device=config;
  const id=state.now?.qid??state.now?.song?.id??state.now?.song?.title;
  if(!e.open||!e.playing||state.loading||e.live||id==null||!Number.isFinite(e.position)){
   track=undefined;
   stalled=false;
  }else if(track!==id||pos!==e.position){
   if(stalled&&track===id&&e.position>pos)flags.push("progress_recovered");
   track=id;
   pos=e.position;
   since=now;
   stalled=false;
  }else if(!stalled&&now-since>=3000){
   flags.push("progress_stalled");
   stalled=true;
  }
  return flags;
 };
}
export function monitor(pid){
 const observe=tracker();
 let readError,queryError,seen=new Set();
 let prev=cpu(),last,scan=0,busy=false;
 const timer=setInterval(()=>{
 try{process.kill(pid,0)}catch{clearInterval(timer);return}
 try{
 const f=path.join(dir,"session.json"),age=Math.round(Date.now()-fs.statSync(f).mtimeMs);
 const snapshot=JSON.parse(fs.readFileSync(f,"utf8")),c=cpu();
 const {engine:e,state,device}=snapshot;
 const flags=observe(snapshot,age,performance.now());
 if(readError)flags.push("snapshot_read_recovered");
 readError=undefined;
 write({flags:flags.length?flags:undefined,deviceId:device?.id,deviceError:device?.error||undefined,api:e.api,frames:e.buffer_frames,hz:e.sample_rate,open:e.open,playing:e.playing,song:state.now?.song?.title,pos:e.position,xruns:e.xruns,delta:last==null||last>e.xruns?null:e.xruns-last,latencyFrames:e.stream_latency,ageMs:age,cpuPct:Math.round(100*(1-(c.idle-prev.idle)/(c.total-prev.total))),freeMB:Math.round(os.freemem()/1048576)});
 prev=c;last=e.xruns;
 }catch(e){const error=e.code||"snapshot unavailable";if(error!==readError)write({error});readError=error}
 if(!busy&&Date.now()-scan>=30000){
 busy=true;scan=Date.now();
 execFile("wevtutil.exe",["qe","System","/q:*[System[TimeCreated[timediff(@SystemTime) <= 31000] and (Level=1 or Level=2 or Level=3)]]","/f:xml"],{windowsHide:true,timeout:10000},(err,out)=>{
 busy=false;if(err){const code=err.code||"query failed";if(queryError!==code)write({eventError:code});queryError=code;return}
 queryError=undefined;const recent=new Set();
 for(const xml of out.match(/<Event[ >][\s\S]*?<\/Event>/g)||[])if(/usb|steinberg|yamaha|kernel-pnp|audio/i.test(xml)){
 const record=xml.match(/<EventRecordID>(\d+)/)?.[1];
 if(record){recent.add(record);if(seen.has(record))continue}
 write({provider:xml.match(/Provider Name=['"]([^'"]+)/)?.[1],event:xml.match(/<EventID[^>]*>(\d+)/)?.[1],record,at:xml.match(/SystemTime=['"]([^'"]+)/)?.[1]})
 }
 seen=recent;
 });
 }
 },1000)
}
