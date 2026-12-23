import {createServer} from "vite";
import {spawn,fork} from "node:child_process";
import {readFileSync,writeFileSync,mkdirSync} from 'node:fs';
import {join,resolve} from 'node:path';
import {randomBytes} from 'node:crypto';
const server=await createServer({server:{host:"localhost",port:1420,strictPort:true}});
await server.listen();
const dir=join(process.env.APPDATA,'app.kara.ktv');
mkdirSync(dir,{recursive:true});
const keyfile=join(dir,'mobile-room.txt');
let key=process.env.KARA_ROOM_KEY;
try{key ||= readFileSync(keyfile,'utf8').trim()}catch{}
if(!key || !/^[a-zA-Z0-9_-]{6,80}$/.test(key)){
 key=randomBytes(12).toString('base64url');
 writeFileSync(keyfile,key,{mode:0o600});
}
process.env.KARA_ROOM_KEY=key;
const bin=resolve(process.env.KARA_BIN);
const app=spawn(join(bin,"kara-duet.exe"),[],{cwd:bin});
let worker,done=false,checking=false,failed=0,started=0;
function start(){
 if(done)return;
 started=Date.now();failed=0;
 worker=fork(new URL('./mobile-worker.mjs',import.meta.url),[],{windowsHide:true});
 worker.on('error',e=>console.warn('Phone service:',e.code));
 worker.once('exit',()=>{worker=null;if(!done)setTimeout(start,1800)});
}
start();
setInterval(async()=>{
 if(!worker||checking||Date.now()-started<25000)return;
 checking=true;
 const child=worker;
 try{
  const r=await fetch('http://127.0.0.1:8876/health',{signal:AbortSignal.timeout(2200),redirect:'error'});
  if(!r.ok||(await r.text())!=='kara-ready')throw Error();
  failed=0;
 }catch{if(child===worker&&++failed>=3)child.kill()}
 finally{checking=false}
},6000);
async function finish(){if(done)return;done=true;worker?.kill();await server.close();process.exit()}
app.on("exit",finish);app.on("error",finish);
import("./kara-diagnostics.mjs").then(m=>m.monitor(app.pid)).catch(console.warn);

