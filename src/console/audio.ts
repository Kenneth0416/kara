export interface Device { id: number; name: string; inputs: number; outputs: number; default_out: boolean }

// Only an explicitly selected device can restore recording. Never persist the fallback.
export async function startAudio(
  apis: string[], system: string, savedApi: string | null, savedName: string | null,
  list: (api: string) => Promise<Device[]>,
  open: (api: string, device: Device, outputOnly: boolean) => Promise<void>,
) {
  const fallback = apis.includes("wasapi") ? "wasapi" : system || apis[0];
  if (!fallback) throw new Error("找不到音訊驅動");
  let devices: Device[] | undefined;
  if (savedApi && savedName && apis.includes(savedApi)) {
    try {
      const savedList = await list(savedApi);
      if (savedApi === fallback) devices = savedList;
      const saved = savedList.find(d => d.outputs >= 2 && d.name === savedName);
      if (saved) {
        await open(savedApi, saved, false);
        return;
      }
    } catch {
      // A missing or busy device must not prevent playback on the system output.
    }
  }
  if (apis.includes("wasapi")) {
    try {
      const ur = (await list("wasapi")).find(d => /UR22C/i.test(d.name) && /DAW/i.test(d.name) && d.outputs >= 2);
      if (ur) { await open("wasapi",ur,false); return; }
    } catch { /* Continue with system playback if the UR22C is busy. */ }
  }
  const outputs = (devices ?? await list(fallback)).filter(d => d.outputs >= 2);
  const device = outputs.find(d => d.default_out) ?? outputs[0];
  if (!device) throw new Error("找不到立體聲輸出，請連接喇叭或耳機後重新整理");
  await open(fallback, device, true);
}
