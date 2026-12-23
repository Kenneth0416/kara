import {networkInterfaces} from "node:os";
export function address(list,original){
 const rows=Object.entries(list).flatMap(([name,all])=>all.filter(x=>x.family==="IPv4"&&!x.internal&&!x.address.startsWith("169.254.")&&!/Virtual|VMware|Loopback|vEthernet|VPN|Tailscale|Bluetooth/i.test(name)).map(x=>({ip:x.address,wifi:/WLAN|Wi-Fi|wireless|无线/i.test(name)})));
 return rows.find(r=>r.wifi&&r.ip===original)?.ip||rows.find(r=>r.wifi)?.ip||rows.find(r=>r.ip===original)?.ip||rows[0]?.ip;
}

import {installGuard} from './guard.mjs';
import http from 'node:http';
import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import qr from './mobile-qr.mjs';
const read = name=>readFileSync(new URL(name,import.meta.url),'utf8');
function page(){
 const shared = name=>read('src/shared/'+name);
 return read('src-tauri/src/phone.html')
 .replace('/*KARA_TYPE_CSS*/',()=>shared('typography.css'))
 .replace('/*KARA_TYPE_JS*/',()=>shared('typography.js'))
 .replace('/*KARA_PICKER*/',()=>shared('picker.css')+shared('records.css'))
 .replace('/*KARA_OPTIONS*/',()=>shared('picker.js'));
}
function upstream(req,port){
 return {host:'127.0.0.1',port,path:req.url,method:req.method,headers:{...req.headers,host:'127.0.0.1:'+port}};
}
export function mobile(port=8765){
 let cached;
 const server=http.createServer(async(req,res)=>{
  const path=req.url.split('?')[0];
  if(path==='/health' && req.socket.remoteAddress==='127.0.0.1')return res.end('kara-ready');
  if(path==='/invite' && req.socket.remoteAddress==='127.0.0.1'){
   try{
    const u=new URL(JSON.parse(readFileSync(join(process.env.APPDATA,'app.kara.ktv','session.json'),'utf8')).phone_url);
    if(!/^http:$/.test(u.protocol)||Number(u.port)!==port) throw Error();
    res.setHeader('Access-Control-Allow-Origin','http://localhost:1420');
    const ip=address(networkInterfaces(),u.hostname); if(!ip)throw Error();
    u.hostname=ip;u.port='8876';
    res.setHeader('Content-Type','application/json');res.setHeader('Cache-Control','no-store');
    if(cached?.url===u.href&&Date.now()-cached.time<4000)return res.end(cached.json);
    const probe=await fetch('http://127.0.0.1:'+port+'/api/state'+u.search,{signal:AbortSignal.timeout(1700),redirect:'error'});
    if(!probe.ok||!Array.isArray((await probe.json()).queue))throw Error();
    if(cached?.url===u.href){cached.time=Date.now();return res.end(cached.json)}
    const code=qr(0,'M');code.addData(u.href);code.make();
    res.writeHead(200,{'Content-Type':'application/json','Access-Control-Allow-Origin':'http://localhost:1420','Cache-Control':'no-store'});
    cached={url:u.href,time:Date.now(),json:JSON.stringify({url:u.href,qr_svg:code.createSvgTag({cellSize:8,margin:32,scalable:true})})};return res.end(cached.json);
   }catch{res.writeHead(503);return res.end()}
  }
  if(path==='/' && req.method==='GET'){
   try{const html=page();res.writeHead(200,{'Content-Type':'text/html; charset=utf-8','Cache-Control':'no-store'});return res.end(html)}catch{res.writeHead(503);return res.end()}
  }
  if(!/^\/(api|media|type-v1)\//.test(path)){res.writeHead(404);return res.end()}
  const up=http.request(upstream(req,port),r=>{
   res.writeHead(r.statusCode,r.headers); r.pipe(res);res.on('close',()=>r.destroy());
  });
  up.on('error',()=>{if(!res.headersSent)res.writeHead(502);res.end()});
  req.on('aborted',()=>up.destroy());req.pipe(up);
 });
 installGuard(server,port);
 server.on('error',err=>console.warn('Mobile view unavailable:',err.code));
 server.listen(8876,'0.0.0.0');
 return server;
}
if(process.argv[2]==='--attach'){
 mobile(Number(process.argv[4]));
 setInterval(()=>{try{process.kill(Number(process.argv[3]),0)}catch{process.exit()}},2000);
}

