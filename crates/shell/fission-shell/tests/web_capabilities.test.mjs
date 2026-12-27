import assert from "node:assert/strict";
import test from "node:test";
import {
  fissionCapturePhoto, fissionCaptureAudio, fissionSetCameraTorch, fissionBarcodeScan,
} from "../src/web_host/web_capabilities.js";

function fake(t, key, value) {
  const descriptor = Object.getOwnPropertyDescriptor(globalThis, key);
  Object.defineProperty(globalThis, key, { configurable: true, value });
  t.after(() => {
    if (descriptor) Object.defineProperty(globalThis, key, descriptor);
    else delete globalThis[key];
  });
}

function media(t, getUserMedia) {
  fake(t, "navigator", { mediaDevices: { getUserMedia } });
}

function stream() {
  const track = { stops: 0, stop() { this.stops++; } };
  return { track, getTracks: () => [track], getVideoTracks: () => [track] };
}

test("a camera grant arriving after unmount releases the acquired tracks", async t => {
  const source = stream();
  const controller = new AbortController();
  let resolve;
  const promise = new Promise(done => { resolve = done; });
  media(t, () => { controller.abort(); return promise; });
  const result = fissionCapturePhoto("front", 1, 1, "image/png", 100, controller.signal);
  await assert.rejects(result, { name: "AbortError" });
  resolve(source);
  await Promise.resolve();
  assert.equal(source.track.stops, 1);
});

test("cancelling camera startup or barcode detection releases the camera", async t => {
  const first = stream(), second = stream();
  const devices = [first, second];
  media(t, async () => devices.shift());
  const ctrl = new AbortController();
  fake(t, "document", { createElement: () => ({
    play() {
      if (ctrl.signal.aborted) return Promise.resolve();
      ctrl.abort();
      return new Promise(() => {});
    },
  }) });
  await assert.rejects(fissionCapturePhoto("front", 1, 1, "image/png", 100, ctrl.signal), { name: "AbortError" });
  assert.equal(first.track.stops, 1);
  const scan = new AbortController();
  fake(t, "BarcodeDetector", class {
    detect() { scan.abort(); return new Promise(() => {}); }
  });
  await assert.rejects(fissionBarcodeScan([], 1000, false, scan.signal), { name: "AbortError" });
  assert.equal(second.track.stops, 1);
});

test("microphone cancellation stops the recorder and the stream before the timeout", async t => {
  const source = stream();
  const controller = new AbortController();
  media(t, async () => source);
  let stops = 0;
  fake(t, "MediaRecorder", class {
    start() { this.state = "recording"; controller.abort(); }
    stop() { this.state = "inactive"; stops++; }
  });
  await assert.rejects(fissionCaptureAudio(60000, controller.signal), { name: "AbortError" });
  assert.equal(stops, 1);
  assert.equal(source.track.stops, 1);
});

test("torch tracks belong to one controller, including failed setup", async t => {
  const sources = [stream(), stream(), stream()];
  let index = 0;
  media(t, async () => sources[index++]);
  for (const { track } of sources.slice(0, 2)) {
    track.getCapabilities = () => ({torch: true});
    track.applyConstraints = async () => {};
  }
  const first = new AbortController(), second = new AbortController();
  await fissionSetCameraTorch(true, first.signal);
  await fissionSetCameraTorch(true, second.signal);
  first.abort();
  assert.equal(sources[0].track.stops, 1);
  assert.equal(sources[1].track.stops, 0);
  second.abort();
  await assert.rejects(fissionSetCameraTorch(true, new AbortController().signal), { name: "unsupported" });
  assert.deepEqual(sources.map(s => s.track.stops), [1,1,1]);
});
