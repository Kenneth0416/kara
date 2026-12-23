type Invite = { ok:boolean; key:string; url:string; qr_svg:string };
export async function upgradeInvite(p:Invite, update:()=>void) {
  if (!p.ok) return;
  let last="",miss=0;
  const status=(text:string)=>{
    document.querySelectorAll<HTMLElement>("[data-mobile-status]").forEach(el=>{el.innerText=text});
  };
  async function check(){
    let delay=4000;
    try {
      const res=await fetch("http://127.0.0.1:8876/invite",{cache:"no-store",signal:AbortSignal.timeout(2500)});
      if(!res.ok)throw Error();
      const data=await res.json();
      const expected=new URL(data.url);
      if(expected.protocol!=="http:"||expected.port!=="8876"||expected.searchParams.get("k")!==p.key||!/^\d+\.\d+\.\d+\.\d+$/.test(expected.hostname))throw Error();
      if(last!==expected.href){
        const doc=new DOMParser().parseFromString(data.qr_svg,"image/svg+xml");
        const path=doc.querySelector("path")?.getAttribute("d") || "";
        const box=doc.documentElement.getAttribute("viewBox") || "";
        if(!/^[MmLlZz0-9., -]+$/.test(path)||!/^0 0 \d+ \d+$/.test(box))throw Error();
        p.url=expected.href;
        p.qr_svg='<svg xmlns="http://www.w3.org/2000/svg" viewBox="'+box+'"><rect width="100%" height="100%" fill="white"/><path d="'+path+'" fill="black" stroke="none"/></svg>';
        update();last=p.url;
      }
      miss=0;status("用相機掃碼點歌");
      const help=document.getElementById("phone-help");
      if(help)help.textContent="手機連上與電腦相同的 Wi-Fi，再用相機掃碼。若掃碼沒反應，請在瀏覽器輸入 http://"+expected.host+"，再填入房間碼 "+p.key+"。";
    } catch {
      delay=1600;
      if(++miss>=3)status("正在重連，請稍候");
    }
    window.setTimeout(check,delay);
  }
  void check();
}

