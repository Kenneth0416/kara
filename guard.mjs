import {WebSocket, WebSocketServer} from 'ws';
import {execFile} from 'node:child_process';
import {promisify} from 'node:util';
const run=promisify(execFile);
const bv=/^BV[a-zA-Z0-9]{10}$/;
const idOf=(id,p=1)=>'bili:'+id+':'+p;
function parseLink(link){
  if(bv.test(link)) return idOf(link);
  let u;
  try {u=new URL(link)}catch{return null}
  if(u.protocol!=='https:'||!['www.bilibili.com','bilibili.com','m.bilibili.com'].includes(u.hostname))return null;
  const id=u.pathname.match(/^\/(?:(?:zh-Hans|zh-Hant|en)\/)?video\/(BV[a-zA-Z0-9]{10})\/*$/)?.[1];
  const part=u.searchParams.get('p')??'1';
  return id&&/^\+?\d+$/.test(part)&&Number(part)>=1&&Number(part)<=10000?idOf(id,Number(part)):null;
}
async function video(cmd){
  let link=cmd.link.trim().split(/\s+/).find(s=>s.startsWith('https://'))||cmd.link.trim();
  const short=link.match(/^https:\/\/b23\.tv\/([a-zA-Z0-9]{4,24})(?:\?.*)?$/);
  if(short){
    // Mirror the Rust resolver. Only inspect the first redirect, never follow it.
    const {stdout}=await run(process.platform==='win32'?'curl.exe':'curl',
      ['-q','-s','--max-time','6','-I','-o',process.platform==='win32'?'NUL':'/dev/null','-w','%{redirect_url}','https://b23.tv/'+short[1]],
      {windowsHide:true,timeout:7000});
    link=stdout.trim();
    if(!parseLink(link))throw Error('short link');
    cmd.link=link;
  }
  return parseLink(link);
}
const send=(ws,msg)=>{if(ws.readyState===1)ws.send(JSON.stringify(msg))};
export function installGuard(server,port){
  const wss=new WebSocketServer({noServer:true,maxPayload:1024*1024,perMessageDeflate:false});
  const pending=new Map();
  let state=null,authCount=0;
  function update(s,up){
    if(s.type!=='state'||!Array.isArray(s.queue))return;
    if(state&&s.version<state.version)return;
    state=s;
    for(const row of [s.now,...s.queue]){
      const id=row?.song?.id, item=pending.get(id);
      if(!item)continue;
      pending.delete(id);
      if(item.promote&&row!==s.now&&s.queue[0]!==row)send(up,{cmd:'move',qid:row.qid,delta:-1000});
    }
  }
  function reserve(id,front,client,up){
    const now=state.now?.song?.id===id;
    const row=now?state.now:state.queue.find(x=>x.song?.id===id);
    const held=pending.get(id);
    if(row||held){
      const moved=!!(front&&row&&!now&&state.queue[0]!==row);
      if(moved)send(up,{cmd:'move',qid:row.qid,delta:-1000});
      if(front&&held)held.promote=true;
      const message=now?'這首正在播放':!row?(front?'已送出，確認後會移到最前面':'這首已送出，等待確認'):
        moved?'已送出移到最前面的請求':state.queue[0]===row?'這首已是下一首':'這首已在待唱清單';
      send(client,{type:'duplicate',message,song_id:id,qid:row?.qid??null,moved});
      return false;
    }
    const item={promote:false};
    pending.set(id,item);
    setTimeout(()=>{if(pending.get(id)===item)pending.delete(id)},5000).unref();
    return true;
  }
  async function route(cmd,client,up){
    if(up.readyState!==1||!state)return;
    if(cmd?.cmd==='add_bili_batch'&&Array.isArray(cmd.items)&&cmd.items.length<=16&&
       cmd.items.every(r=>Array.isArray(r)&&r.length===2&&typeof r[0]==='string'&&bv.test(r[0])&&typeof r[1]==='string')){
      cmd.items=cmd.items.filter(([id])=>reserve(idOf(id),false,client,up));
      if(!cmd.items.length)return;
    }else{
      let id;
      if(cmd?.cmd==='add'&&typeof cmd.song_id==='string')id=cmd.song_id;
      if(cmd?.cmd==='add_bili'&&typeof cmd.link==='string'){
        const link=cmd.link;
        id=await video(cmd);
        if(id && link!==cmd.link)send(client,{type:'resolved',link,song_id:id});
      }
      if(up.readyState!==1||!state)return;
      if(id&&!reserve(id,cmd.front===true,client,up))return;
    }
    send(up,cmd);
  }
  server.on('upgrade',(req,socket,head)=>{
    if(req.url.split('?')[0]!=='/ws')return socket.destroy();
    wss.handleUpgrade(req,socket,head,client=>{
      const up=new WebSocket('ws://127.0.0.1:'+port+req.url,{perMessageDeflate:false,handshakeTimeout:8000});
      let ready=false,waiting=[],chain=Promise.resolve();
      function receive(data){
        let cmd;
        try{cmd=JSON.parse(data)}catch{return send(client,{type:'error',message:'指令格式錯誤'})}
        if(!ready){if(waiting.length>=32)return client.close(1008);waiting.push(data);return}
        chain=chain.then(()=>route(cmd,client,up)).catch(()=>send(client,{type:'error',message:'短連結無法解析，請改貼完整影片網址或 BV 號'}));
      }
      client.on('message',(data,binary)=>{if(!binary)receive(data)});
      up.on('message',(data,binary)=>{
        if(!binary){
          let msg;
          try{msg=JSON.parse(data)}catch{}
          if(msg?.type==='state'&&Array.isArray(msg.queue)){
            if(!ready){ready=true;authCount++}
            update(msg,up);
          }
        }
        if(client.readyState===1)client.send(data,{binary});
        if(ready&&waiting.length){const q=waiting;waiting=[];q.forEach(receive)}
      });
      client.on('error',()=>up.terminate());
      up.on('error',()=>client.close(1011));
      client.on('close',()=>up.terminate());
      up.on('close',()=>{
        if(ready&&!--authCount){state=null;pending.clear()}
        client.close();
      });
    });
  });
  return wss;
}

