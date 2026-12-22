// Preloaded movies use the native range player. On a cold start, feed it the first
// fMP4 fragments immediately while FFmpeg continues in the background.
const mime = 'video/mp4; codecs="avc1.42C01E"';
const pause = (ms: number) => new Promise<void>(resolve => setTimeout(resolve, ms));

export async function playKtv(video: HTMLVideoElement, url: string, signal: AbortSignal) {
  async function inspect() {
    const res = await fetch(url, { method: "HEAD", signal });
    if (!res.ok) throw Error("Video unavailable");
    const state = res.headers.get("X-Kara-Video");
    if (state === "failed") throw Error("Video encoder failed");
    return { done: state !== "encoding", size: Number(res.headers.get("Content-Length")) };
  }

  try {
    let file = await inspect();
    if (signal.aborted) return;
    if (file.done) { video.src = url; return; }
    if (!window.MediaSource?.isTypeSupported(mime)) throw Error("Native playback only");
    const source = new MediaSource();
    const blob = URL.createObjectURL(source);
    signal.addEventListener("abort", () => URL.revokeObjectURL(blob), { once: true });
    video.src = blob;
    const start = performance.now();
    while (source.readyState !== "open") {
      if (signal.aborted) return;
      if (video.error || performance.now() - start > 1500) throw Error("MediaSource unavailable");
      await pause(10);
    }
    const buffer = source.addSourceBuffer(mime);
    let offset = 0;
    while (!signal.aborted) {
      if (video.error || source.readyState !== "open") throw Error("Decoder error");
      if (buffer.updating) { await pause(10); continue; }
      const ranges = buffer.buffered;
      if (ranges.length) {
        // On seeks outside the sliding window hand control to native range playback.
        const pos = video.currentTime;
        const ahead = ranges.end(ranges.length - 1) - pos;
        if (pos + 0.3 < ranges.start(0) || ahead < -0.3) throw Error("Range seek");
        if (pos - ranges.start(0) > 15) { buffer.remove(0, pos - 5); continue; }
        if (ahead > 20) { await pause(150); continue; }
      }
      if (offset === file.size) {
        if (file.done) {
          source.endOfStream();
          // A late replay can seek behind our evicted fragments.
          video.addEventListener("seeking", () => {
            const t = video.currentTime;
            if (!signal.aborted && video.src === blob && video.buffered.length && t < video.buffered.start(0)) {
              video.src = url;
            }
          }, { signal });
          return;
        }
        await pause(60);
        file = await inspect();
        continue;
      }
      const end = Math.min(offset + 2 * 1024 * 1024, file.size);
      const res = await fetch(url, { headers: { Range: "bytes=" + offset + "-" + (end - 1) }, signal });
      if (res.status !== 206) throw Error("Range unavailable");
      const bytes = await res.arrayBuffer();
      if (signal.aborted) return;
      if (bytes.byteLength !== end - offset) throw Error("Incomplete range");
      buffer.appendBuffer(bytes);
      offset = end;
    }
  } catch {
    // Older webviews and unsupported codec profiles can still play the complete file.
    try {
      while (!signal.aborted && !(await inspect()).done) await pause(120);
      if (!signal.aborted) video.src = url;
    } catch {
      if (!signal.aborted) video.hidden = true;
    }
  }
}
