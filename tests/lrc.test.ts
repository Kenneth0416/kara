import { test } from "node:test";
import assert from "node:assert/strict";
import { parseLrc, wordProgress } from "../src/shared/lrc.ts";

test("enhanced word tags", () => {
  const l = parseLrc("[ti:夜車]\n[ar:Kara]\n[00:04.00]<00:04.00>窗<00:04.50>外<00:05.00>\n[00:06.00]下一句");
  assert.equal(l.title, "夜車");
  assert.equal(l.artist, "Kara");
  assert.equal(l.lines.length, 2);
  assert.deepEqual(l.lines[0].words.map((w) => w.text), ["窗", "外"]);
  assert.equal(l.lines[0].words[1].t, 4.5);
  assert.equal(l.lines[0].end, 5);
  assert.equal(wordProgress(l.lines[0].words[0], 4.25), 0.5);
});

test("plain lines spread characters evenly and keep latin words whole", () => {
  const l = parseLrc("[00:01.00]hello world\n[00:03.00]你好");
  assert.deepEqual(l.lines[0].words.map((w) => w.text), ["hello ", "world"]);
  assert.ok(l.lines[0].end <= 3);
  assert.equal(l.lines[1].words.length, 2);
});

test("repeated time tags and offset", () => {
  const l = parseLrc("[offset:500]\n[00:10.00][00:20.00]副歌");
  assert.equal(l.lines.length, 2);
  assert.equal(l.lines[0].t, 9.5);
  assert.equal(l.lines[1].t, 19.5);
});
