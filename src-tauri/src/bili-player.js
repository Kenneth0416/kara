// WebView2 installs this bridge at document creation in the official player frame only.
(() => {
  if (location.origin !== "https://player.bilibili.com" || location.pathname !== "/player.html" || parent === window) return;
  let control, origin, video, lastPos = -1, seekSeq = -1, lastPlay = 0;
  function report(event) {
    parent.postMessage({ kara:"status", event, seq:control.seq,
      pos:video.currentTime, duration:Number.isFinite(video.duration) ? video.duration : 0 }, origin);
  }
  function update() {
    if (!control) return;
    const v = document.querySelector("video");
    if (!v) return;
    if (video !== v) { video=v; seekSeq=-1; lastPos=-1; }
    if (Math.abs(v.volume-control.gain)>.001) v.volume=control.gain;
    if (v.muted && control.gain>0) v.muted=false;
    if (v.readyState>=1 && seekSeq!==control.seq) {
      if (control.target>0 || control.seq>0) v.currentTime=control.target;
      seekSeq=control.seq;
    }
    if (v.ended && !v.seeking && seekSeq===control.seq && control.playing) {
      report("ended"); return;
    }
    if (!control.playing && !v.paused) v.pause();
    if (control.playing && v.paused && performance.now()-lastPlay>800) {
      lastPlay=performance.now();
      v.play().catch(()=>{});
    }
    if (v.readyState>=2 && !v.seeking && (v.currentTime!==lastPos || !control.playing)) {
      report("progress"); lastPos=v.currentTime;
    }
  }
  addEventListener("message",e=>{
    if (e.source!==parent || e.data?.kara!=="control" ||
        !["http://tauri.localhost","https://tauri.localhost","tauri://localhost","http://localhost:1420"].includes(e.origin)) return;
    control=e.data; origin=e.origin; update();
  });
  setInterval(update,200);
})();
