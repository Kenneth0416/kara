import type { Device } from "./audio.ts";

export interface AudioRecoveryOptions {
  apis: string[];
  system: string;
  savedApi: string | null;
  savedName: string | null;
  list: (api: string) => Promise<Device[]>;
  open: (api: string, device: Device, outputOnly: boolean, frames: number) => Promise<void>;
  preferredOnly?: boolean;
  skipPreferred?: boolean;
  frames?: number;
}

export interface RecoveredAudio {
  api: string;
  device: Device;
  outputOnly: boolean;
  frames: number;
}

// Re-enumerate for each attempt: Windows device IDs can change across USB reconnects.
export async function recoverAudio(o: AudioRecoveryOptions): Promise<RecoveredAudio | null> {
  const { apis, savedApi, savedName, frames = 256 } = o;
  const system = apis.includes("wasapi") ? "wasapi" : o.system || apis[0];
  const cache = new Map<string, Device[]>();
  async function outputs(api: string) {
    if (!cache.has(api)) cache.set(api, (await o.list(api)).filter(d => d.outputs >= 2));
    return cache.get(api)!;
  }
  async function connect(api: string, device: Device, outputOnly: boolean) {
    await o.open(api, device, outputOnly, frames);
    return { api, device, outputOnly, frames };
  }

  const ur = (d: Device) => /UR22C/i.test(d.name);
  let tried: Device | undefined;
  if (!o.skipPreferred && savedApi && savedName && apis.includes(savedApi)) {
    // An installed Yamaha ASIO driver can still be listed without the interface.
    // Don't abandon working playback to probe a disconnected interface.
    if (o.preferredOnly && savedApi === "asio" && /Yamaha Steinberg/i.test(savedName)
        && system === "wasapi" && !(await outputs(system).catch(() => [])).some(ur)) return null;
    const preferred = (await outputs(savedApi).catch(() => [])).find(d => d.name === savedName);
    if (preferred) {
      tried = preferred;
      try {
        return await connect(savedApi, preferred, false);
      } catch (error) {
        // Opening a new stream can invalidate the old one. Signal the caller to restore it.
        if (o.preferredOnly) throw error;
      }
    }
  }
  if (o.preferredOnly) return null;
  if (!system) throw new Error("找不到音訊驅動");
  const devices = await outputs(system);
  const daw = devices.find(d => ur(d) && /DAW/i.test(d.name));
  const optedIn = (savedApi === "asio" && /Yamaha Steinberg/i.test(savedName ?? ""))
    || (savedApi === "wasapi" && /UR22C/i.test(savedName ?? ""));
  if (system === "wasapi" && daw && optedIn && daw !== tried
      && !(o.skipPreferred && savedApi === system && savedName === daw.name)) {
    try {
      return await connect(system, daw, false);
    } catch { /* Keep playback possible if capture is unavailable. */ }
  }
  const device = devices.find(d => d.default_out) ?? devices[0];
  if (!device) throw new Error("找不到立體聲輸出");
  return connect(system, device, true);
}
