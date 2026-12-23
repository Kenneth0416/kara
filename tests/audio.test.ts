import test from "node:test";
import assert from "node:assert/strict";
import { startAudio } from "../src/console/audio.ts";

const devices = [
  { id: 1, name: "Mic", inputs: 1, outputs: 0, default_out: false },
  { id: 2, name: "Yamaha", inputs: 2, outputs: 2, default_out: false },
  { id: 3, name: "Speakers", inputs: 2, outputs: 2, default_out: true },
];

async function launch(name: string | null, busy = false) {
  const calls: unknown[] = [];
  await startAudio(["asio","wasapi"], "wasapi", name && "asio", name, async () => devices,
    async (api, device, outputOnly) => {
      calls.push([api, device.id, outputOnly]);
      if (busy && api === "asio") throw Error("busy");
    });
  return calls;
}

test("first launch and missing outputs use the Windows default without capture", async () => {
  for (const saved of [null, "Removed", "Mic"]) {
    assert.deepEqual(await launch(saved), [["wasapi", 3, true]]);
  }
});
test("restore explicit device, fall back to output only on driver failure", async () => {
  assert.deepEqual(await launch("Yamaha"), [["asio", 2, false]]);
  assert.deepEqual(await launch("Yamaha", true), [["asio", 2, false], ["wasapi", 3, true]]);
});
test("saved Yamaha ASIO wins over UR22C DAW on startup", async () => {
  const name = "Yamaha Steinberg USB ASIO";
  const calls: string[] = [];
  await startAudio(["asio","wasapi"], "wasapi", "asio", name,
    async api => [{...devices[1], name: api === "asio" ? name : "DAW (2- Steinberg UR22C)"}],
    async api => { calls.push(api); });
  assert.deepEqual(calls, ["asio"]);
});
