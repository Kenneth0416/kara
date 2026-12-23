import test from "node:test";
import assert from "node:assert/strict";
import { recoverAudio, type AudioRecoveryOptions } from "../src/console/audioRecovery.ts";

const asio = {id: 77, name: "Yamaha Steinberg USB ASIO", inputs: 4, outputs: 2, default_out: false};
const daw = {...asio, name: "DAW (2- Steinberg UR22C)", inputs: 0, id: 12};
const speakers = {...daw, name: "Speakers", id: 1, default_out: true};
function setup(fail: number[] = []) {
  const calls: unknown[] = [];
  const opts: AudioRecoveryOptions = {
    apis: ["wasapi", "asio"], system: "wasapi", savedApi: "asio", savedName: asio.name,
    list: async api => api === "asio" ? [asio] : [speakers, daw],
    open: async (api, d, only, frames) => {
      calls.push([api, d.id, only, frames]);
      if (fail.includes(d.id)) throw Error("busy");
    },
  };
  return {calls, opts};
}
test("reopen the selected ASIO device by name with its current ID", async () => {
  const {opts,calls} = setup();
  await recoverAudio(opts);
  assert.deepEqual(calls, [["asio",77,false,256]]);
});
test("unavailable capture falls back to playback without recording", async () => {
  const {opts,calls} = setup([77,12]);
  await recoverAudio(opts);
  assert.deepEqual(calls, [["asio",77,false,256],["wasapi",12,false,256],["wasapi",1,true,256]]);
});
test("skip a stalled ASIO stream and restore UR22C DAW", async () => {
  const {opts,calls} = setup();
  await recoverAudio({...opts,skipPreferred:true});
  assert.deepEqual(calls, [["wasapi",12,false,256]]);
});
test("a ghost ASIO registration cannot displace working playback", async () => {
  const {opts,calls} = setup();
  assert.equal(await recoverAudio({...opts,preferredOnly:true,list:async a => a==="asio"?[asio]:[speakers]}), null);
  assert.deepEqual(calls, []);
});
test("preferred restore reports open failure so fallback can be reopened", async () => {
  const {opts} = setup([77]);
  await assert.rejects(recoverAudio({...opts,preferredOnly:true}), /busy/);
});
test("no prior selection never enables capture", async () => {
  const {opts,calls} = setup();
  await recoverAudio({...opts,savedApi:null,savedName:null});
  assert.deepEqual(calls, [["wasapi",1,true,256]]);
});
