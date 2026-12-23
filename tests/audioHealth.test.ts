import test from "node:test";
import assert from "node:assert/strict";
import { AudioHealth } from "../src/console/audioHealth.ts";

const play = {open:true, playing:true, position:0, duration:200, track:1};

test("zero and mid-song stalls trigger once per retry window", () => {
  for (const position of [0, 70]) {
    const h = new AudioHealth();
    const check = (t:number) => h.check({...play,position},t);
    assert.equal(check(0), null);
    assert.equal(check(2499), null);
    assert.deepEqual(check(2500), {reason:"stalled",attempt:1});
    assert.equal(check(5499), null);
    assert.equal(check(5500)?.attempt, 2);
    assert.equal(check(11499), null);
    assert.equal(check(11500)?.attempt, 3);
  }
});

test("pause, manual close, loading, end and track changes do not trigger recovery", () => {
  const h = new AudioHealth();
  for (const patch of [{playing:false},{open:false,disabled:true},{loading:true},{position:199.9},{duration:0}]) {
    h.reset();
    assert.equal(h.check({...play,...patch},0),null);
    assert.equal(h.check({...play,...patch},6000),null);
    assert.equal(h.check(play,9000),null);
    assert.equal(h.check({...play,track:2},12000),null);
  }
});

test("unexpected closure retries while idle, bounded backoff and recovery", () => {
  const h = new AudioHealth();
  const closed = {...play,open:false,playing:false};
  assert.equal(h.check(closed,0),null);
  let now = 1000;
  for(const gap of [3000,6000,12000,24000,30000,30000]){
    assert.equal(h.check(closed,now)?.reason,"closed");
    now += gap;
    assert.equal(h.check(closed,now-1),null);
  }
  assert.equal(h.check(closed,now)?.attempt,7);
  for(let i=0;i<=5;i++) assert.equal(h.check({...play,position:i},now+i*1000),null);
  assert.equal(h.check({...play,position:5},now+7500)?.attempt,1);
});
