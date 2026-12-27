import assert from "node:assert/strict";
import test from "node:test";
import {
  fissionCapturePhoto, fissionCaptureAudio, fissionSetCameraTorch, fissionBarcodeScan,
  fissionRequestPositionPermission, fissionCurrentPosition, fissionNfcScan, fissionPasskeyAuthenticate,
  fissionBluetoothScan, fissionBluetoothConnect, fissionBluetoothRead, fissionBluetoothWrite,
  fissionShowNotification, fissionScheduleNotification, fissionCancelNotification, fissionCancelAllNotifications,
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

test("notification clicks, replacement and cancellation are isolated by host", async t => {
  const delivered = [];
  fake(t, "Notification", class {
    static permission = "granted";
    constructor() { delivered.push(this); }
    close() { this.closed = true; }
  });
  const a = new AbortController(), b = new AbortController();
  const first = await fissionShowNotification("item", "A", "", true, a.signal);
  const other = await fissionShowNotification("item", "B", "", true, b.signal);
  const stale = delivered[0].onclick;
  const replacement = await fissionShowNotification("item", "A2", "", true, a.signal);
  stale();
  assert.equal(await first.clicked, false);
  assert.equal(delivered[0].closed, true);
  assert.equal(delivered[1].closed, undefined);
  delivered[1].onclick();
  assert.equal(await other.clicked, true);
  assert.equal(delivered[1].onclick, null);
  await fissionCancelNotification("item", a.signal);
  assert.equal(await replacement.clicked, false);
  const last = await fissionShowNotification("last", "A3", "", true, a.signal);
  a.abort();
  assert.equal(await last.clicked, false);
  assert.equal(delivered[3].onclick, null);
});

test("notification timers are scoped even when hosts use the same id", async t => {
  const delivered = [];
  fake(t, "Notification", class {
    static permission = "granted";
    constructor(name) { delivered.push(name); }
  });
  const a = new AbortController(), b = new AbortController();
  await fissionScheduleNotification("update","A","",true,1,a.signal);
  await fissionScheduleNotification("update","B","",true,1,b.signal);
  await fissionCancelAllNotifications(a.signal);
  await fissionScheduleNotification("again","A again","",true,1,a.signal);
  a.abort();
  await new Promise(done => setTimeout(done,5));
  assert.deepEqual(delivered,["B"]);
  b.abort();
});

test("Bluetooth grants and connection teardown are scoped to the selecting host", async t => {
  const writes = [];
  const server = {
    connected: false,
    disconnect() { this.connected = false; },
    async connect() { this.connected = true; return this; },
    async getPrimaryService() { return this; },
    async getCharacteristic() { return this; },
    async readValue() { return new DataView(new Uint8Array([0,5,6,0]).buffer,1,2); },
    async writeValueWithoutResponse(value) { writes.push(value); },
  };
  fake(t,"navigator",{ bluetooth:{ requestDevice: async () => ({id:"meter",gatt:server}) } });
  const a = new AbortController(), b = new AbortController();
  await fissionBluetoothScan([],a.signal);
  const connection = await fissionBluetoothConnect("meter",[],a.signal);
  await assert.rejects(fissionBluetoothConnect("meter",[],b.signal), /scan first/);
  await fissionBluetoothScan([],b.signal);
  await fissionBluetoothConnect("meter",[],b.signal);
  a.abort();
  assert.ok(server.connected);
  const id = connection.connectionId;
  assert.deepEqual([...await fissionBluetoothRead(id,"a","b",b.signal)],[5,6]);
  const pending = fissionBluetoothWrite(id,"a","b",[1],false,b.signal);
  b.abort();
  await assert.rejects(pending, {name:"AbortError"});
  assert.deepEqual(writes,[]);
  assert.equal(server.connected,false);
  const late = new AbortController();
  await fissionBluetoothScan([],late.signal);
  const delayed = fissionBluetoothConnect("meter",[],late.signal);
  late.abort();
  await assert.rejects(delayed,{name:"AbortError"});
  assert.equal(server.connected,false);
});

test("location requests clear the native watch on success, denial and disposal", async t => {
  const cleared = [];
  let count = 0;
  fake(t, "navigator", { geolocation: {
    watchPosition(success, failure, options) {
      count++;
      if (count === 1) {
        assert.equal(options.enableHighAccuracy, true);
        success({coords:{latitude:0,longitude:0},timestamp:1});
      }
      if (count === 2) failure({code:1,message:"denied"});
      return count;
    },
    clearWatch(id) { cleared.push(id); },
  } });
  const controller = new AbortController();
  assert.equal(await fissionRequestPositionPermission(true, true, controller.signal), "unsupported");
  assert.equal(await fissionRequestPositionPermission(true, false, controller.signal), "granted");
  assert.equal(await fissionRequestPositionPermission(false, false, controller.signal), "denied");
  const pending = fissionCurrentPosition(false, 0, 0, controller.signal);
  controller.abort();
  await assert.rejects(pending, {name:"AbortError"});
  assert.deepEqual(cleared, [1,2,3]);
});

test("NFC stops a single scan after a read, timeout or cancellation", async t => {
  const readers = [];
  fake(t, "NDEFReader", class {
    async scan({ signal }) { this.signal = signal; readers.push(this); }
  });
  const a = new AbortController(), b = new AbortController();
  const cancelled = fissionNfcScan(5000, a.signal);
  const pending = fissionNfcScan(5000, b.signal);
  a.abort();
  await assert.rejects(cancelled, {name:"AbortError"});
  assert.ok(readers[0].signal.aborted);
  assert.equal(readers[0].onreading, null);
  assert.equal(readers[1].signal.aborted, false);
  const data = new DataView(new Uint8Array([0,2,3,4]).buffer, 1, 2);
  readers[1].onreading({message: {records: [{data}]}});
  assert.deepEqual([...(await pending).records[0].data],[2,3]);
  assert.ok(readers[1].signal.aborted);
  await assert.rejects(fissionNfcScan(1, b.signal), {name:"timeout"});
  assert.ok(readers[2].signal.aborted);
});

test("passkey cancellation reaches the browser operation", async t => {
  const controller = new AbortController();
  fake(t, "PublicKeyCredential", class {});
  fake(t, "navigator", {credentials: { async get({signal}) {
    assert.equal(signal,controller.signal);
    controller.abort();
    signal.throwIfAborted();
  } }});
  await assert.rejects(fissionPasskeyAuthenticate("{}",controller.signal), {name:"AbortError"});
});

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
