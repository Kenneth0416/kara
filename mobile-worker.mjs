import {mobile} from './mobile.mjs';
import {readFileSync} from 'node:fs';
import {join} from 'node:path';
const parent=process.ppid;
const file=join(process.env.APPDATA,'app.kara.ktv','session.json');
let serving=0,busy=false,listener;
async function refresh(){
 if(process.ppid!==parent || !process.connected)process.exit();
 if(busy)return;
 busy=true;
 try{
  const url=new URL(JSON.parse(readFileSync(file,'utf8')).phone_url);
  const port=Number(url.port);
  if(port<8765||port>8774||url.searchParams.get('k')!==process.env.KARA_ROOM_KEY)return;
  if(serving===port && listener?.listening)return;
  const res=await fetch('http://127.0.0.1:'+port+'/api/state'+url.search,{signal:AbortSignal.timeout(2000),redirect:'error'});
  if(!res.ok||!Array.isArray((await res.json()).queue))return;
  if(serving&&serving!==port)process.exit(2);
  serving=port;
  listener=mobile(port);
  listener.once('listening',()=>process.send?.('ready'));
 }catch{}finally{busy=false}
}
process.on('disconnect',()=>process.exit());
refresh();setInterval(refresh,1500);

