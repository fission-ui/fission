// Multiple island registries can share one Wasm module. Timers and device
// identifiers are meaningful only to the registry which acquired them.
const browserSessions = new WeakMap();
const gattOwners = new WeakMap();

function session(signal) {
  signal.throwIfAborted();
  let state = browserSessions.get(signal);
  if (!state) {
    state = { devices: new Map(), connections: new Map(), notifications: new Map() };
    browserSessions.set(signal, state);
    signal.addEventListener("abort", () => {
      for (const entry of state.notifications.values()) entry.cancel();
      for (const entry of state.connections.values()) disconnectGatt(entry.server, signal);
      state.devices.clear();
      state.connections.clear();
      browserSessions.delete(signal);
    }, { once: true });
  }
  return state;
}

function disconnectGatt(server, signal) {
  const owners = gattOwners.get(server);
  owners?.delete(signal);
  if (!owners?.size && server.connected) server.disconnect();
}

function unsupported(message) {
  const error = new Error(message);
  error.name = "unsupported";
  return error;
}

function timeout(message) {
  const error = new Error(message);
  error.name = "timeout";
  return error;
}

function stopStream(stream) {
  if (stream && stream.getTracks) {
    for (const track of stream.getTracks()) track.stop();
  }
}

function dataUrlToBytes(dataUrl) {
  const comma = dataUrl.indexOf(",");
  const meta = dataUrl.slice(0, comma);
  const binary = atob(dataUrl.slice(comma + 1));
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
  const contentType = (meta.match(/^data:([^;]+)/) || [])[1] || "image/png";
  return { bytes, contentType };
}

function normalizeBarcodeFormat(format) {
  switch (format) {
    case "QrCode": return "qr_code";
    case "DataMatrix": return "data_matrix";
    case "Ean13": return "ean_13";
    case "Ean8": return "ean_8";
    case "Code128": return "code_128";
    case "Code39": return "code_39";
    case "Code93": return "code_93";
    case "UpcA": return "upc_a";
    case "UpcE": return "upc_e";
    case "Aztec": return "aztec";
    case "Codabar": return "codabar";
    case "Itf": return "itf";
    case "Pdf417": return "pdf417";
    default: return String(format || "").toInternalLowerCase();
  }
}

function denormalizeBarcodeFormat(format) {
  switch (format) {
    case "qr_code": return "QrCode";
    case "data_matrix": return "DataMatrix";
    case "ean_13": return "Ean13";
    case "ean_8": return "Ean8";
    case "code_128": return "Code128";
    case "code_39": return "Code39";
    case "code_93": return "Code93";
    case "upc_a": return "UpcA";
    case "upc_e": return "UpcE";
    case "aztec": return "Aztec";
    case "codabar": return "Codabar";
    case "itf": return "Itf";
    case "pdf417": return "Pdf417";
    default: return String(format || "unknown");
  }
}

function barcodeDetector(formats) {
  if (!("BarcodeDetector" in globalThis)) throw unsupported("BarcodeDetector is not available in this browser");
  const normalized = (formats || []).map(normalizeBarcodeFormat).filter(Boolean);
  try {
    return normalized.length > 0 ? new BarcodeDetector({ formats: normalized }) : new BarcodeDetector();
  } catch (_) {
    return new BarcodeDetector();
  }
}

function mapBarcodeResults(results) {
  const encoder = new TextEncoder();
  return Array.from(results || []).map((item) => ({
    value: item.rawValue || "",
    format: denormalizeBarcodeFormat(item.format),
    rawBytes: encoder.encode(item.rawValue || ""),
    bounds: Array.from(item.cornerPoints || []).map((point) => ({
      x: Math.round(point.x || 0),
      y: Math.round(point.y || 0),
    })),
    symbologyIdentifier: null,
  }));
}

async function mediaDevices() {
  if (!navigator.mediaDevices) throw unsupported("mediaDevices is not available in this browser");
  return navigator.mediaDevices;
}

async function enumerateMedia(kind) {
  const devices = await (await mediaDevices()).enumerateDevices();
  return devices
    .filter((device) => device.kind === kind)
    .map((device, index) => ({
      id: device.deviceId || `${kind}-${index}`,
      label: device.label || null,
      kind: device.kind,
      facing: device.label && /front|user/i.test(device.label) ? "front" : (device.label && /back|rear|environment/i.test(device.label) ? "back" : "unspecified"),
    }));
}

function videoConstraints(facing, width, height) {
  const video = {};
  if (facing === "front") video.facingMode = { ideal: "user" };
  if (facing === "back") video.facingMode = { ideal: "environment" };
  if (width > 0) video.width = { ideal: width };
  if (height > 0) video.height = { ideal: height };
  return { video: Object.keys(video).length ? video : true };
}

// Some browser APIs cannot dismiss an open permission sheet. Settle the
// operation now and release any resource the API supplies after cancellation.
function untilAborted(promise, signal, discard) {
  return new Promise((resolve, reject) => {
    const abort = () => reject(new DOMException("Operation cancelled", "AbortError"));
    if (signal.aborted) abort();
    else signal.addEventListener("abort", abort, { once: true });
    Promise.resolve(promise).then(value => {
      signal.removeEventListener("abort", abort);
      if (signal.aborted) discard?.(value);
      else resolve(value);
    }, error => {
      signal.removeEventListener("abort", abort);
      reject(error);
    });
  });
}

async function acquireMedia(constraints, signal) {
  const devices = await mediaDevices();
  signal.throwIfAborted();
  return untilAborted(devices.getUserMedia(constraints), signal, stopStream);
}

async function withVideo(constraints, signal, use) {
  const stream = await acquireMedia(constraints, signal);
  let video;
  try {
    signal.throwIfAborted();
    video = document.createElement("video");
    video.muted = true;
    video.playsInline = true;
    video.srcObject = stream;
    // Metadata alone is too early to draw a frame on several engines.
    await untilAborted(video.play(), signal);
    signal.throwIfAborted();
    return await use(video, stream);
  } finally {
    if (video) video.srcObject = null;
    stopStream(stream);
  }
}

function passkeyBytes(value) {
  return new Uint8Array(value || []);
}

function coseAlgorithm(name) {
  switch (name) {
    case "ES256": return -7;
    case "RS256": return -257;
    case "EdDSA": return -8;
    default:
      if (name && typeof name === "object" && typeof name.Other === "number") return name.Other;
      return -7;
  }
}

function pubKeyCredentialParameters(algorithms) {
  const ids = [];
  const pushUnique = (id) => {
    if (!ids.includes(id)) ids.push(id);
  };
  for (const algorithm of Array.isArray(algorithms) ? algorithms : []) {
    pushUnique(coseAlgorithm(algorithm));
  }
  pushUnique(-7);
  pushUnique(-257);
  return ids.map((alg) => ({ type: "public-key", alg }));
}

function webauthnRelyingParty(request) {
  const rp = { name: request.relying_party.name };
  if (request.relying_party.id) rp.id = request.relying_party.id;
  return rp;
}

function webauthnRpId(request) {
  return request.relying_party_id || undefined;
}

function userVerification(value) {
  switch (value) {
    case "Required": return "required";
    case "Discouraged": return "discouraged";
    case "Preferred": return "preferred";
    default: return "preferred";
  }
}

function mediation(value) {
  switch (value) {
    case "Silent": return "silent";
    case "Optional": return "optional";
    case "Conditional": return "conditional";
    case "Required": return "required";
    default: return undefined;
  }
}

function attestation(value) {
  switch (value) {
    case "Indirect": return "indirect";
    case "Direct": return "direct";
    case "Enterprise": return "enterprise";
    default: return "none";
  }
}

function attachment(value) {
  switch (value) {
    case "Platform": return "platform";
    case "CrossPlatform": return "cross-platform";
    default: return undefined;
  }
}

function transport(value) {
  switch (value) {
    case "Usb": return "usb";
    case "Nfc": return "nfc";
    case "Ble": return "ble";
    case "Internal": return "internal";
    case "Hybrid": return "hybrid";
    default: return undefined;
  }
}

function credentialDescriptor(item) {
  return {
    type: "public-key",
    id: passkeyBytes(item.id),
    transports: (item.transports || []).map(transport).filter(Boolean),
  };
}

async function publicKeyCredential() {
  if (!navigator.credentials || !("PublicKeyCredential" in globalThis)) {
    throw unsupported("WebAuthn is not available in this browser");
  }
  return globalThis.PublicKeyCredential;
}

export function fissionNotificationPermission() {
  return "Notification" in globalThis ? Notification.permission : "unsupported";
}

export function fissionRequestNotificationPermission() {
  if (!("Notification" in globalThis)) return Promise.resolve("unsupported");
  return Notification.requestPermission();
}

async function ensureNotificationPermission() {
  if (!("Notification" in globalThis)) throw unsupported("Notification is not available in this browser");
  if (Notification.permission === "granted") return;
  if (Notification.permission === "default") await Notification.requestPermission();
  if (Notification.permission !== "granted") {
    throw Object.assign(new Error("notification permission is not granted"), { name: "permission_denied" });
  }
}

function notify(session, id, title, body, silent, delay) {
  const { notifications } = session;
  notifications.get(id)?.cancel();
  let resolve;
  const clicked = new Promise(done => { resolve = done; });
  let timer, notification;
  const finish = (activated, close) => {
    if (notifications.get(id) !== entry) return;
    notifications.delete(id);
    clearTimeout(timer);
    if (notification) {
      notification.onclick = notification.onclose = notification.onerror = null;
      if (close) notification.close?.();
    }
    resolve(activated);
  };
  const entry = { cancel: () => finish(false, true) };
  notifications.set(id, entry);
  const show = () => {
    try {
      notification = new Notification(title, { body, silent });
      notification.onclick = () => finish(true, true);
      notification.onclose = notification.onerror = () => finish(false, false);
    } catch (error) {
      finish(false, false);
      if (!delay) throw error;
    }
  };
  if (delay) timer = setTimeout(show, delay);
  else show();
  return { id, delivered: !delay, scheduled: Boolean(delay), clicked };
}

export async function fissionShowNotification(id, title, body, silent, signal) {
  await ensureNotificationPermission();
  return notify(session(signal), id, title, body, silent, 0);
}

export async function fissionScheduleNotification(id, title, body, silent, delayMs, signal) {
  await ensureNotificationPermission();
  return notify(session(signal), id, title, body, silent, Math.max(0, Number(delayMs || 0)));
}

export async function fissionCancelNotification(id, signal) {
  session(signal).notifications.get(id)?.cancel();
}

export async function fissionCancelAllNotifications(signal) {
  for (const entry of session(signal).notifications.values()) entry.cancel();
}

export function fissionSetAppBadge(count) {
  if (count == null && navigator.clearAppBadge) return navigator.clearAppBadge();
  if (navigator.setAppBadge) return navigator.setAppBadge(count || 0);
  return Promise.reject(unsupported("app badge is not available in this browser"));
}

export function fissionClipboardReadText() {
  if (!navigator.clipboard || !navigator.clipboard.readText) return Promise.reject(unsupported("clipboard readText is not available"));
  return navigator.clipboard.readText();
}

export function fissionClipboardWriteText(text) {
  if (!navigator.clipboard || !navigator.clipboard.writeText) return Promise.reject(unsupported("clipboard writeText is not available"));
  return navigator.clipboard.writeText(text);
}

export function fissionClipboardReadContent() {
  if (!navigator.clipboard) return Promise.reject(unsupported("clipboard is not available"));
  if (typeof navigator.clipboard.read !== "function") {
    if (typeof navigator.clipboard.readText !== "function") {
      return Promise.reject(unsupported("clipboard content read is not available"));
    }
    return navigator.clipboard.readText().then((text) => {
      if (text.length === 0) return [];
      return [{ contentType: "text/plain", bytes: new TextEncoder().encode(text) }];
    });
  }

  return navigator.clipboard.read().then(async (clipboardItems) => {
    const content = [];
    for (const clipboardItem of clipboardItems) {
      for (const type of ["text/html", "text/plain"]) {
        if (!clipboardItem.types.includes(type)) continue;
        const blob = await clipboardItem.getType(type);
        content.push({
          contentType: type,
          bytes: new Uint8Array(await blob.arrayBuffer()),
        });
      }
    }
    if (clipboardItems.length > 0 && content.length === 0) {
      throw unsupported("clipboard MIME types are not supported");
    }
    return content;
  });
}

export function fissionClipboardWriteContent(items) {
  if (!navigator.clipboard) return Promise.reject(unsupported("clipboard is not available"));
  if (items.length === 0) return Promise.reject(unsupported("clipboard content is empty"));

  const content = {};
  for (const item of items) {
    if (item.contentType !== "text/plain" && item.contentType !== "text/html") {
      return Promise.reject(unsupported(`clipboard MIME type ${item.contentType} is not supported`));
    }
    if (Object.prototype.hasOwnProperty.call(content, item.contentType)) {
      return Promise.reject(unsupported(`duplicate clipboard MIME type ${item.contentType}`));
    }
    content[item.contentType] = item;
  }

  const hasHtml = Object.prototype.hasOwnProperty.call(content, "text/html");
  const hasPlain = Object.prototype.hasOwnProperty.call(content, "text/plain");
  if (!hasHtml && hasPlain && typeof navigator.clipboard.writeText === "function") {
    const text = new TextDecoder("utf-8", { fatal: true }).decode(content["text/plain"].bytes);
    return navigator.clipboard.writeText(text);
  }
  if (typeof navigator.clipboard.write !== "function" || typeof ClipboardItem !== "function" || typeof Blob !== "function") {
    return Promise.reject(unsupported(hasHtml ? "text/html clipboard write is not available" : "text/plain clipboard write is not available"));
  }

  for (const type of Object.keys(content)) {
    if (typeof ClipboardItem.supports === "function" && !ClipboardItem.supports(type)) {
      return Promise.reject(unsupported(`clipboard MIME type ${type} is not supported`));
    }
  }

  const blobs = {};
  for (const type of Object.keys(content)) {
    blobs[type] = new Blob([content[type].bytes], { type });
  }
  const unsupportedType = hasHtml ? "text/html" : "text/plain";
  let write;
  try {
    write = navigator.clipboard.write([new ClipboardItem(blobs)]);
  } catch (error) {
    if (error && error.name === "NotSupportedError") {
      return Promise.reject(unsupported(`clipboard MIME type ${unsupportedType} is not supported`));
    }
    return Promise.reject(error);
  }
  return write.catch((error) => {
    if (error && error.name === "NotSupportedError") {
      throw unsupported(`clipboard MIME type ${unsupportedType} is not supported`);
    }
    throw error;
  });
}

export function fissionGeolocationPermission() {
  if (!navigator.geolocation) return Promise.resolve("unsupported");
  if (!navigator.permissions || !navigator.permissions.query) return Promise.resolve("unknown");
  return navigator.permissions.query({ name: "geolocation" }).then((result) => result.state).catch(() => "unknown");
}

export async function fissionRequestPositionPermission(precise, background, signal) {
  if (background || !navigator.geolocation) return "unsupported";
  const current = await fissionGeolocationPermission();
  if (current === "denied" || current === "granted") return current;
  try {
    await fissionCurrentPosition(precise, 10000, 0, signal);
    return "granted";
  } catch (error) {
    if (error.name === "permission_denied") return "denied";
    throw error;
  }
}

export function fissionCurrentPosition(highAccuracy, timeoutMs, maximumAgeMs, signal) {
  if (!navigator.geolocation) return Promise.reject(unsupported("geolocation is not available"));
  signal.throwIfAborted();
  let watch;
  // watchPosition can be cancelled; clear it after the first result.
  const pending = new Promise((resolve, reject) => {
    watch = navigator.geolocation.watchPosition(
      (position) => resolve({
        latitude: position.coords.latitude,
        longitude: position.coords.longitude,
        altitude: position.coords.altitude,
        accuracy: position.coords.accuracy,
        altitudeAccuracy: position.coords.altitudeAccuracy,
        heading: position.coords.heading,
        speed: position.coords.speed,
        timestamp: position.timestamp,
      }),
      (error) => reject(Object.assign(new Error(error.message), { name: error.code === 1 ? "permission_denied" : (error.code === 3 ? "timeout" : "position_unavailable") })),
      {
        enableHighAccuracy: highAccuracy,
        timeout: timeoutMs > 0 ? timeoutMs : Infinity,
        maximumAge: maximumAgeMs >= 0 ? maximumAgeMs : 0,
      },
    );
  });
  return untilAborted(pending, signal).finally(() => {
    if (watch !== undefined) navigator.geolocation.clearWatch(watch);
  });
}

export function fissionVibrate(pattern) {
  if (!navigator.vibrate) return Promise.reject(unsupported("vibration haptics are not available"));
  const ok = navigator.vibrate(pattern);
  return ok ? Promise.resolve(true) : Promise.reject(unsupported("vibration haptics were rejected"));
}

export function fissionMediaAvailability(kind) {
  return enumerateMedia(kind).then((devices) => ({ permission: devices.some((device) => !!device.label) ? "granted" : "unknown", devices }));
}

export async function fissionRequestMedia(kind, signal) {
  const stream = await acquireMedia(kind === "audioinput" ? { audio: true } : { video: true }, signal);
  stopStream(stream);
  signal.throwIfAborted();
  return "granted";
}

export function fissionCapturePhoto(facing, width, height, mimeType, quality, signal) {
  return withVideo(videoConstraints(facing, width, height), signal, (video, stream) => {
    const canvas = document.createElement("canvas");
    canvas.width = width > 0 ? width : (video.videoWidth || 640);
    canvas.height = height > 0 ? height : (video.videoHeight || 480);
    const context = canvas.getContext("2d");
    context.drawImage(video, 0, 0, canvas.width, canvas.height);
    const url = canvas.toDataURL(mimeType || "image/png", quality > 0 ? quality / 100 : undefined);
    const payload = dataUrlToBytes(url);
    return {
      bytes: payload.bytes, contentType: payload.contentType, width: canvas.width, height: canvas.height,
      deviceId: stream.getVideoTracks()[0]?.getSettings?.().deviceId || null,
    };
  });
}

// The host rotates this signal when the torch is switched off or replaced.
export async function fissionSetCameraTorch(enabled, signal) {
  if (!enabled) return true;
  const stream = await acquireMedia({ video: { facingMode: { ideal: "environment" } } }, signal);
  try {
    signal.throwIfAborted();
    const track = stream.getVideoTracks()[0];
    if (!track?.getCapabilities?.().torch || !track.applyConstraints) {
      throw unsupported("camera torch is not available in this browser/device");
    }
    await untilAborted(track.applyConstraints({ advanced: [{ torch: true }] }), signal);
    signal.throwIfAborted();
    signal.addEventListener("abort", () => stopStream(stream), { once: true });
    return true;
  } catch (error) {
    stopStream(stream);
    throw error;
  }
}

export async function fissionCaptureAudio(durationMs, signal) {
  if (!("MediaRecorder" in globalThis)) throw unsupported("MediaRecorder is not available in this browser");
  const stream = await acquireMedia({ audio: true }, signal);
  let recorder, timer;
  try {
    signal.throwIfAborted();
    recorder = new MediaRecorder(stream);
    const chunks = [];
    const recording = new Promise((resolve, reject) => {
      recorder.ondataavailable = event => { if (event.data?.size) chunks.push(event.data); };
      recorder.onerror = event => reject(event.error || new Error("media recorder failed"));
      recorder.onstop = resolve;
      recorder.start();
      timer = setTimeout(() => recorder.state !== "inactive" && recorder.stop(), Math.max(1, durationMs || 1000));
    });
    await untilAborted(recording, signal);
    const blob = new Blob(chunks, { type: recorder.mimeType || "audio/webm" });
    const bytes = new Uint8Array(await untilAborted(blob.arrayBuffer(), signal));
    return { bytes, contentType: blob.type || "audio/webm", durationMs: durationMs || 1000 };
  } finally {
    clearTimeout(timer);
    if (recorder) {
      recorder.ondataavailable = recorder.onerror = recorder.onstop = null;
      if (recorder.state !== "inactive") recorder.stop();
    }
    stopStream(stream);
  }
}

export function fissionBarcodeAvailable() {
  return "BarcodeDetector" in globalThis;
}

export function fissionBarcodeDecode(bytes, contentType, formats) {
  return (async () => {
    const detector = barcodeDetector(formats);
    const bitmap = await createImageBitmap(new Blob([bytes], { type: contentType || "image/png" }));
    try { return mapBarcodeResults(await detector.detect(bitmap)); }
    finally { bitmap.close?.(); }
  })();
}

export function fissionBarcodeScan(formats, timeoutMs, allowMultiple, signal) {
  const detector = barcodeDetector(formats);
  return withVideo({ video: { facingMode: { ideal: "environment" } } }, signal, async video => {
    const deadline = Date.now() + (timeoutMs > 0 ? timeoutMs : 15000);
    while (Date.now() < deadline) {
      const results = await untilAborted(detector.detect(video), signal);
      if (results?.length) return mapBarcodeResults(allowMultiple ? results : results.slice(0, 1));
      await untilAborted(new Promise(resolve => requestAnimationFrame(resolve)), signal);
    }
    throw timeout("barcode scan timed out");
  });
}

export function fissionNfcAvailability() {
  const supported = "NDEFReader" in globalThis;
  return { supported, enabled: supported, read: supported, write: supported, cardEmulation: false };
}

export async function fissionNfcScan(timeoutMs, signal) {
  if (!("NDEFReader" in globalThis)) throw unsupported("Web NFC is not available in this browser");
  signal.throwIfAborted();
  const reader = new NDEFReader();
  const scan = new AbortController();
  let timer;
  try {
    const result = new Promise((resolve, reject) => {
      timer = setTimeout(() => reject(timeout("NFC scan timed out")), timeoutMs > 0 ? timeoutMs : 30000);
      reader.onreading = resolve;
      reader.onreadingerror = () => reject(new Error("failed to read NFC tag"));
      reader.scan({ signal: scan.signal }).catch(reject);
    });
    const event = await untilAborted(result, signal);
    const records = Array.from(event.message.records || []).map(record => ({
      recordType: record.recordType || "",
      mediaType: record.mediaType || "",
      id: new TextEncoder().encode(record.id || ""),
      data: record.data ? new Uint8Array(record.data.buffer, record.data.byteOffset, record.data.byteLength) : new Uint8Array(),
    }));
    return { serialNumber: event.serialNumber || null, records };
  } finally {
    clearTimeout(timer);
    reader.onreading = reader.onreadingerror = null;
    scan.abort();
  }
}

export function fissionNfcWrite(recordsJson, signal) {
  if (!("NDEFReader" in globalThis)) return Promise.reject(unsupported("Web NFC is not available in this browser"));
  return (async () => {
    const reader = new NDEFReader();
    const records = JSON.parse(recordsJson).map((record) => ({ recordType: "mime", mediaType: "application/octet-stream", data: new Uint8Array(record.payload || []) }));
    await reader.write({ records }, { signal });
    return { sessionId: null, completed: true };
  })();
}

export function fissionBluetoothAvailability() {
  if (!navigator.bluetooth) return Promise.resolve({ supported: false, enabled: false });
  if (navigator.bluetooth.getAvailability) {
    return navigator.bluetooth.getAvailability().then((enabled) => ({ supported: true, enabled }));
  }
  return Promise.resolve({ supported: true, enabled: true });
}

export function fissionBluetoothScan(services, signal) {
  if (!navigator.bluetooth || !navigator.bluetooth.requestDevice) return Promise.reject(unsupported("Web Bluetooth is not available"));
  const serviceList = Array.from(services || []);
  const options = serviceList.length
    ? { filters: serviceList.map((service) => ({ services: [service] })), optionalServices: serviceList }
    : { acceptAllDevices: true, optionalServices: [] };
  return navigator.bluetooth.requestDevice(options).then((device) => {
    session(signal).devices.set(device.id, device);
    return [{ id: device.id, name: device.name || null, address: null, rssi: null, paired: false, modes: ["LowEnergy"] }];
  });
}

export async function fissionBluetoothConnect(deviceId, services, signal) {
  const state = session(signal);
  const device = state.devices.get(deviceId);
  if (!device) throw new Error("Bluetooth device is not known; scan first");
  if (!device.gatt) throw unsupported("Bluetooth GATT is not available for this device");
  const server = await device.gatt.connect();
  if (signal.aborted) {
    disconnectGatt(server, signal);
    signal.throwIfAborted();
  }
  const connectionId = "web:" + device.id;
  const previous = state.connections.get(connectionId);
  if (previous && previous.server !== server) disconnectGatt(previous.server, signal);
  if (!gattOwners.has(server)) gattOwners.set(server, new Set());
  gattOwners.get(server).add(signal);
  state.connections.set(connectionId, { device, server });
  return { connectionId, device: { id: device.id, name: device.name || null, address: null, rssi: null, paired: false, modes: ["LowEnergy"] } };
}

export async function fissionBluetoothDisconnect(connectionId, signal) {
  const { connections } = session(signal);
  const entry = connections.get(connectionId);
  if (entry) disconnectGatt(entry.server, signal);
  connections.delete(connectionId);
  return true;
}

async function bluetoothCharacteristic(connectionId, serviceUuid, characteristicUuid, signal) {
  const { connections } = session(signal);
  const entry = connections.get(connectionId);
  if (!entry) throw new Error("Bluetooth connection is not known");
  const service = await entry.server.getPrimaryService(serviceUuid);
  signal.throwIfAborted();
  const characteristic = await service.getCharacteristic(characteristicUuid);
  signal.throwIfAborted();
  if (connections.get(connectionId) !== entry) throw new Error("Bluetooth connection has changed");
  return characteristic;
}

export async function fissionBluetoothRead(connectionId, serviceUuid, characteristicUuid, signal) {
  const characteristic = await bluetoothCharacteristic(connectionId, serviceUuid, characteristicUuid, signal);
  const value = await characteristic.readValue();
  return new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
}

export async function fissionBluetoothWrite(connectionId, serviceUuid, characteristicUuid, value, withResponse, signal) {
  const characteristic = await bluetoothCharacteristic(connectionId, serviceUuid, characteristicUuid, signal);
  signal.throwIfAborted();
  if (withResponse && characteristic.writeValueWithResponse) return characteristic.writeValueWithResponse(value);
  if (!withResponse && characteristic.writeValueWithoutResponse) return characteristic.writeValueWithoutResponse(value);
  return characteristic.writeValue(value);
}

export function fissionPasskeyAvailability() {
  if (!navigator.credentials || !("PublicKeyCredential" in globalThis)) {
    return Promise.resolve({ supported: false, secureContext: !!globalThis.isSecureContext, platform: false, conditional: false, crossPlatform: false, reason: "WebAuthn is not available in this browser" });
  }
  return Promise.all([
    PublicKeyCredential.isUserVerifyingPlatformAuthenticatorAvailable ? PublicKeyCredential.isUserVerifyingPlatformAuthenticatorAvailable().catch(() => false) : Promise.resolve(false),
    PublicKeyCredential.isConditionalMediationAvailable ? PublicKeyCredential.isConditionalMediationAvailable().catch(() => false) : Promise.resolve(false),
  ]).then(([platform, conditional]) => ({ supported: !!globalThis.isSecureContext, secureContext: !!globalThis.isSecureContext, platform, conditional, crossPlatform: true, reason: globalThis.isSecureContext ? null : "passkeys require a secure browser context" }));
}

export function fissionPasskeyRegister(requestJson, signal) {
  return (async () => {
    await publicKeyCredential();
    const request = JSON.parse(requestJson);
    const publicKey = {
      rp: webauthnRelyingParty(request),
      user: { id: passkeyBytes(request.user.id), name: request.user.name, displayName: request.user.display_name },
      challenge: passkeyBytes(request.challenge),
      pubKeyCredParams: pubKeyCredentialParameters(request.pub_key_algorithms),
      timeout: request.timeout_ms || undefined,
      attestation: attestation(request.attestation),
      excludeCredentials: (request.exclude_credentials || []).map(credentialDescriptor),
    };
    if (request.authenticator_selection) {
      publicKey.authenticatorSelection = {
        authenticatorAttachment: attachment(request.authenticator_selection.attachment),
        residentKey: request.authenticator_selection.resident_key === "Required" ? "required" : (request.authenticator_selection.resident_key === "Discouraged" ? "discouraged" : "preferred"),
        userVerification: userVerification(request.authenticator_selection.user_verification),
      };
    }
    const credential = await navigator.credentials.create({ publicKey, signal });
    return {
      credentialId: new Uint8Array(credential.rawId),
      rawId: new Uint8Array(credential.rawId),
      clientDataJSON: new Uint8Array(credential.response.clientDataJSON),
      attestationObject: new Uint8Array(credential.response.attestationObject),
      authenticatorAttachment: credential.authenticatorAttachment || null,
      transports: credential.response.getTransports ? credential.response.getTransports() : [],
    };
  })();
}

export function fissionPasskeyAuthenticate(requestJson, signal) {
  return (async () => {
    await publicKeyCredential();
    const request = JSON.parse(requestJson);
    const options = {
      challenge: passkeyBytes(request.challenge),
      rpId: webauthnRpId(request),
      allowCredentials: (request.allow_credentials || []).map(credentialDescriptor),
      userVerification: userVerification(request.user_verification),
      timeout: request.timeout_ms || undefined,
    };
    const credential = await navigator.credentials.get({ signal, publicKey: options, mediation: mediation(request.mediation) });
    return {
      credentialId: new Uint8Array(credential.rawId),
      rawId: new Uint8Array(credential.rawId),
      userHandle: credential.response.userHandle ? new Uint8Array(credential.response.userHandle) : null,
      clientDataJSON: new Uint8Array(credential.response.clientDataJSON),
      authenticatorData: new Uint8Array(credential.response.authenticatorData),
      signature: new Uint8Array(credential.response.signature),
    };
  })();
}
