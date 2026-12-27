import assert from "node:assert/strict";
import test from "node:test";

import {
  fissionAbortPickedFileWriter,
  fissionClosePickedFileWriter,
  fissionPickOpenFiles,
  fissionTakeDroppedFiles,
  fissionOpenPickedFileReader,
  fissionReadPickedFileChunk,
  fissionReadSavedFile,
  fissionOpenPickedFileWriter,
  fissionPickSaveFile,
  fissionReleasePickedFile,
  fissionReleaseWritableFile,
  fissionWritableFilePermission,
  fissionWritePickedFileChunk,
  storedFileSystemHandle,
} from "../src/web_host/web_file_picker.js";

test("removing a file host during database open or write closes only its transaction", async () => {
  const previous = Object.getOwnPropertyDescriptor(globalThis, "indexedDB");
  const opens = [];
  const writes = [];
  let closed = 0;
  const database = {
    close() { closed++; },
    transaction() {
      return {
        objectStore() { return { put: () => { writes.push(this); return {}; } }; },
        abort() { this.onabort(); },
      };
    },
  };
  Object.defineProperty(globalThis, "indexedDB", { configurable: true, value: {
    open() {
      const request = { result: database };
      opens.push(request);
      return request;
    },
  } });
  try {
    const late = new AbortController();
    const removed = new AbortController();
    const live = new AbortController();
    const pending = [late, removed, live].map(({ signal }, index) =>
      storedFileSystemHandle(String(index), {}, false, signal));
    late.abort();
    for (const request of opens) request.onsuccess();
    await assert.rejects(pending[0], { name: "AbortError" });
    assert.equal(writes.length, 2);
    removed.abort();
    await assert.rejects(pending[1], /transaction was aborted/);
    assert.equal(closed, 2);
    writes[1].oncomplete();
    await pending[2];
    assert.equal(closed, 3);
  } finally {
    if (previous) Object.defineProperty(globalThis, "indexedDB", previous);
    else delete globalThis.indexedDB;
  }
});

test("native drops grant one mount a single set of lazy picker streams", async () => {
  const { document, CSS } = globalThis;
  const key = Symbol.for("fission.island.dropped-files");
  const file = new Blob(["hello"], { type: "text/plain" });
  file.name = "note.txt";
  const root = { [key]: { files: [file] } };
  try {
    globalThis.CSS = { escape: s => s };
    const explicit = { [key]: { files: [file] } };
    globalThis.document = {
      getElementById: id => id === "explicit" ? explicit : null,
      querySelector: s => s === '[data-fission-semantics="upload"]' ? root : null,
    };
    assert.deepEqual(fissionTakeDroppedFiles("other"), []);
    const [byId] = fissionTakeDroppedFiles("explicit");
    assert.equal(byId.name, "note.txt");
    assert.deepEqual(fissionTakeDroppedFiles("explicit"), []);
    fissionReleasePickedFile(byId.fileId);
    const [info] = fissionTakeDroppedFiles("upload");
    assert.deepEqual(fissionTakeDroppedFiles("upload"), []);
    assert.equal(info.name, "note.txt");
    assert.equal(info.byteLen, 5);
    assert.equal(info.contentType, "text/plain");
    const reader = fissionOpenPickedFileReader(info.fileId, 3);
    const next = async () => new TextDecoder().decode((await fissionReadPickedFileChunk(reader)).value);
    assert.equal(await next(), "hel");
    assert.equal(await next(), "lo");
    assert.equal((await fissionReadPickedFileChunk(reader)).done, true);
    assert.throws(() => fissionOpenPickedFileReader(info.fileId, 3), { name: "invalid_handle" });
  } finally {
    if (document === undefined) delete globalThis.document; else globalThis.document = document;
    if (CSS === undefined) delete globalThis.CSS; else globalThis.CSS = CSS;
  }
});

test("pending picks, live grants and writers are cancelled only for their own host", async () => {
  const { document, showSaveFilePicker } = globalThis;
  const first = new AbortController(), second = new AbortController();
  let removed = 0, aborted = 0, finishPick;
  try {
    const input = { style: {}, click() {}, remove() { removed++; } };
    globalThis.document = { createElement: () => input, body: { appendChild() {} } };
    const pending = fissionPickOpenFiles(false, "", "[]", false, first.signal);
    globalThis.showSaveFilePicker = async () => ({
      createWritable: async () => ({ async abort() { aborted++; } }),
      getFile: async () => new Blob(["data"]),
    });
    const one = await fissionPickSaveFile("one", "[]", "", first.signal);
    const two = await fissionPickSaveFile("two", "[]", "", second.signal);
    await assert.rejects(fissionReadSavedFile(one.id, second.signal), { name: "invalid_handle" });
    const writing = await fissionOpenPickedFileWriter(one.id, first.signal);
    const { fileId } = await fissionReadSavedFile(one.id, first.signal);
    const reading = fissionOpenPickedFileReader(fileId, 2);
    globalThis.showSaveFilePicker = () => new Promise(resolve => { finishPick = resolve; });
    const delayed = fissionPickSaveFile("later", "[]", "", first.signal);
    first.abort();
    finishPick({ name: "later" });
    await assert.rejects(delayed, { name: "AbortError" });
    assert.deepEqual(await pending, []);
    assert.equal(input.onchange, null);
    assert.equal(removed, 1);
    assert.equal(aborted, 1);
    await assert.rejects(reading.read(), { name: "AbortError" });
    await assert.rejects(writing.close(), { name: "AbortError" });
    await assert.rejects(fissionReadSavedFile(one.id, first.signal), { name: "invalid_handle" });
    const file = await fissionReadSavedFile(two.id, second.signal);
    assert.equal(file.byteLen, 4);
    second.abort();
    assert.throws(() => fissionOpenPickedFileReader(file.fileId, 0), { name: "invalid_handle" });
  } finally {
    if (document === undefined) delete globalThis.document; else globalThis.document = document;
    if (showSaveFilePicker === undefined) delete globalThis.showSaveFilePicker;
    else globalThis.showSaveFilePicker = showSaveFilePicker;
  }
});

test("reading a saved snapshot does not consume the writable handle", async () => {
  const original = globalThis.showSaveFilePicker;
  try {
    let text = "draft";
    globalThis.showSaveFilePicker = async () => ({ getFile: async () => new Blob([text]) });
    const handle = await fissionPickSaveFile("draft.txt", "[]");
    const first = await fissionReadSavedFile(handle.id);
    text = "approved";
    const second = await fissionReadSavedFile(handle.id);
    assert.equal(first.byteLen, 5);
    assert.equal(second.byteLen, 8);
    fissionReleaseWritableFile(handle.id);
    await assert.rejects(fissionReadSavedFile(handle.id), { name: "invalid_handle" });
    for (const [file, expected] of [[first, "draft"], [second, "approved"]]) {
      const reader = fissionOpenPickedFileReader(file.fileId, 20);
      assert.equal(new TextDecoder().decode((await reader.read()).value), expected);
    }
  } finally {
    if (original === undefined) delete globalThis.showSaveFilePicker;
    else globalThis.showSaveFilePicker = original;
  }
});

test("a browser without a save picker does not claim to return a writable file", async () => {
  const descriptor = Object.getOwnPropertyDescriptor(globalThis, "showSaveFilePicker");
  try {
    delete globalThis.showSaveFilePicker;
    await assert.rejects(fissionPickSaveFile("report.txt", "[]"), { name: "unsupported" });
  } finally {
    if (descriptor) Object.defineProperty(globalThis, "showSaveFilePicker", descriptor);
  }
});

test("a picked Web save destination remains usable after writes and failures", async () => {
  const originalPicker = globalThis.showSaveFilePicker;
  let savedText = "";
  let failNextOpen = false;
  const handle = {
    name: "report.txt",
    async createWritable() {
      if (failNextOpen) {
        failNextOpen = false;
        throw new DOMException("permission denied", "NotAllowedError");
      }

      const chunks = [];
      return {
        async write(bytes) {
          chunks.push(new TextDecoder().decode(bytes));
        },
        async close() {
          savedText = chunks.join("");
        },
        async abort() {
          chunks.length = 0;
        },
      };
    },
  };

  try {
    globalThis.showSaveFilePicker = async () => handle;
    const selected = await fissionPickSaveFile("report.txt", "[]");
    assert.equal(selected.name, "report.txt");

    const firstWriter = await fissionOpenPickedFileWriter(selected.id);
    await fissionWritePickedFileChunk(firstWriter, new TextEncoder().encode("first draft"));
    await fissionClosePickedFileWriter(firstWriter);
    assert.equal(savedText, "first draft");

    const secondWriter = await fissionOpenPickedFileWriter(selected.id);
    await fissionWritePickedFileChunk(secondWriter, new TextEncoder().encode("revised draft"));
    await fissionClosePickedFileWriter(secondWriter);
    assert.equal(savedText, "revised draft");

    const abortedWriter = await fissionOpenPickedFileWriter(selected.id);
    await fissionAbortPickedFileWriter(abortedWriter);
    assert.equal(savedText, "revised draft");

    failNextOpen = true;
    await assert.rejects(fissionOpenPickedFileWriter(selected.id), { name: "NotAllowedError" });
    const recoveredWriter = await fissionOpenPickedFileWriter(selected.id);
    await fissionWritePickedFileChunk(recoveredWriter, new TextEncoder().encode("saved after retry"));
    await fissionClosePickedFileWriter(recoveredWriter);
    assert.equal(savedText, "saved after retry");

    globalThis.showSaveFilePicker = async () => {
      throw new DOMException("user cancelled", "AbortError");
    };
    assert.equal(await fissionPickSaveFile("cancelled.txt", "[]"), null);
    await assert.rejects(fissionOpenPickedFileWriter(selected.id + 100), { name: "invalid_handle" });

    fissionReleaseWritableFile(selected.id);
    fissionReleaseWritableFile(selected.id);
    await assert.rejects(fissionWritableFilePermission(selected.id), { name: "invalid_handle" });
    await assert.rejects(fissionOpenPickedFileWriter(selected.id), { name: "invalid_handle" });
  } finally {
    if (originalPicker === undefined) {
      delete globalThis.showSaveFilePicker;
    } else {
      globalThis.showSaveFilePicker = originalPicker;
    }
  }
});

test("a failed permission check does not retain an unreturned writable handle", async () => {
  const pickerDescriptor = Object.getOwnPropertyDescriptor(globalThis, "showSaveFilePicker");
  let failPermissionCheck = true;
  const handle = {
    name: "report.txt",
    async queryPermission() {
      if (failPermissionCheck) {
        failPermissionCheck = false;
        throw new DOMException("permission lookup failed", "NotAllowedError");
      }
      return "granted";
    },
  };

  try {
    globalThis.showSaveFilePicker = async () => handle;
    const session = await import(`../src/web_host/web_file_picker.js?session=${Date.now()}-permission-failure`);
    await assert.rejects(session.fissionPickSaveFile("report.txt", "[]"), {
      name: "NotAllowedError",
    });
    await assert.rejects(session.fissionWritableFilePermission(1), { name: "invalid_handle" });

    const selected = await session.fissionPickSaveFile("report.txt", "[]");
    assert.equal(selected.id, 1);
  } finally {
    if (pickerDescriptor) Object.defineProperty(globalThis, "showSaveFilePicker", pickerDescriptor);
    else delete globalThis.showSaveFilePicker;
  }
});

test("Web open and save references restore independently with their current permissions", async () => {
  const pickerDescriptor = Object.getOwnPropertyDescriptor(globalThis, "showSaveFilePicker");
  const openPickerDescriptor = Object.getOwnPropertyDescriptor(globalThis, "showOpenFilePicker");
  const indexedDbDescriptor = Object.getOwnPropertyDescriptor(globalThis, "indexedDB");
  const records = new Map();
  const databaseKey = (key) => JSON.stringify(key);
  let permissionState = "prompt";
  let savedText = "";
  const database = {
    objectStoreNames: { contains: () => true },
    createObjectStore() {},
    close() {},
    transaction(_name, mode) {
      const transaction = {};
      const makeRequest = (operation) => {
        const request = {};
        queueMicrotask(() => {
          try {
            request.result = operation();
            request.onsuccess?.();
            queueMicrotask(() => transaction.oncomplete?.());
          } catch (error) {
            request.error = error;
            request.onerror?.();
            transaction.error = error;
            transaction.onerror?.();
          }
        });
        return request;
      };
      const store = {
        get: (key) => makeRequest(() => records.get(databaseKey(key))),
        put: (value, key) => {
          assert.equal(mode, "readwrite");
          return makeRequest(() => records.set(databaseKey(key), value));
        },
        delete: (key) => {
          assert.equal(mode, "readwrite");
          return makeRequest(() => records.delete(databaseKey(key)));
        },
      };
      transaction.objectStore = () => store;
      return transaction;
    },
  };
  const indexedDb = {
    open(name, version) {
      assert.equal(name, "fission-file-system-handles");
      assert.equal(version, 1);
      const request = { result: database };
      queueMicrotask(() => {
        request.onupgradeneeded?.();
        request.onsuccess?.();
      });
      return request;
    },
  };
  records.set(databaseKey("save-file:monthly-report"), "existing-directory-grant");
  const handle = {
    name: "report.txt",
    async queryPermission({ mode }) {
      assert.equal(mode, "readwrite");
      return permissionState;
    },
    async requestPermission({ mode }) {
      assert.equal(mode, "readwrite");
      permissionState = "granted";
      return permissionState;
    },
    async createWritable() {
      const chunks = [];
      return {
        async write(bytes) { chunks.push(new TextDecoder().decode(bytes)); },
        async close() { savedText = chunks.join(""); },
        async abort() { chunks.length = 0; },
      };
    },
  };

  try {
    Object.defineProperty(globalThis, "indexedDB", { configurable: true, value: indexedDb });
    globalThis.showSaveFilePicker = async () => handle;
    const firstSession = await import(`../src/web_host/web_file_picker.js?session=${Date.now()}-pick`);
    const selected = await firstSession.fissionPickSaveFile("report.txt", "[]", "monthly-report");
    assert.equal(selected.permission, "prompt");
    assert.equal(
      records.get(databaseKey(["fission.save-file", "monthly-report"])),
      handle,
    );
    assert.equal(
      records.get(databaseKey("save-file:monthly-report")),
      "existing-directory-grant",
    );

    let openPermission = "granted";
    const openHandle = {
      async queryPermission({ mode }) {
        assert.equal(mode, "read");
        return openPermission;
      },
      async getFile() {
        return new File(["ok"], "selected.txt", { type: "text/plain" });
      },
    };
    globalThis.showOpenFilePicker = async () => [openHandle];
    const [opened] = await firstSession.fissionPickOpenFiles(false, "text/plain", "[]", true);
    assert.equal(opened.persistentReference.status, "available");
    const token = opened.persistentReference.token;
    assert.match(token, /^web-file:v1:[0-9a-f]{32}$/);
    assert.equal(records.get(databaseKey(["fission.open-file", token])), openHandle);
    firstSession.fissionReleasePickedFile(opened.fileId);

    const restoredSession = await import(`../src/web_host/web_file_picker.js?session=${Date.now()}-restore`);
    const reopened = await restoredSession.fissionOpenPersistentFile(token);
    assert.equal(reopened.name, "selected.txt");
    assert.equal(reopened.byteLen, 2);
    restoredSession.fissionReleasePickedFile(reopened.fileId);
    openPermission = "denied";
    await assert.rejects(restoredSession.fissionOpenPersistentFile(token), { name: "permission_denied" });
    await restoredSession.fissionForgetPersistentFile(token);
    await assert.rejects(restoredSession.fissionOpenPersistentFile(token), { name: "stale_reference" });

    const restored = await restoredSession.fissionRestoreSaveFile("monthly-report");
    assert.equal(restored.name, "report.txt");
    assert.equal(restored.permission, "prompt");
    assert.equal(
      await restoredSession.fissionWritableFilePermission(restored.id, false),
      "prompt",
    );
    assert.equal(
      await restoredSession.fissionWritableFilePermission(restored.id, true),
      "granted",
    );

    const writer = await restoredSession.fissionOpenPickedFileWriter(restored.id);
    await restoredSession.fissionWritePickedFileChunk(writer, new TextEncoder().encode("saved"));
    await restoredSession.fissionClosePickedFileWriter(writer);
    assert.equal(savedText, "saved");

    await restoredSession.fissionForgetSaveFile("monthly-report");
    const afterForget = await restoredSession.fissionRestoreSaveFile("monthly-report");
    assert.equal(afterForget, null);
    assert.equal(records.has(databaseKey(["fission.save-file", "monthly-report"])), false);
    assert.equal(
      records.get(databaseKey("save-file:monthly-report")),
      "existing-directory-grant",
    );

    Object.defineProperty(globalThis, "indexedDB", { configurable: true, value: {
      open() {
        const request = {};
        queueMicrotask(() => {
          request.error = new DOMException("database transaction aborted", "AbortError");
          request.onerror?.();
        });
        return request;
      },
    } });
    await assert.rejects(
      restoredSession.fissionPickSaveFile("report.txt", "[]", "abort-key"),
      { name: "AbortError" },
    );
  } finally {
    if (pickerDescriptor) Object.defineProperty(globalThis, "showSaveFilePicker", pickerDescriptor);
    else delete globalThis.showSaveFilePicker;
    if (openPickerDescriptor) Object.defineProperty(globalThis, "showOpenFilePicker", openPickerDescriptor);
    else delete globalThis.showOpenFilePicker;
    if (indexedDbDescriptor) Object.defineProperty(globalThis, "indexedDB", indexedDbDescriptor);
    else delete globalThis.indexedDB;
  }
});

test("session-only and unsupported persistent opens still return readable file selections", async () => {
  const pickerDescriptor = Object.getOwnPropertyDescriptor(globalThis, "showOpenFilePicker");
  const documentDescriptor = Object.getOwnPropertyDescriptor(globalThis, "document");
  try {
    globalThis.showOpenFilePicker = () => { throw new Error("must not be used by the session-only picker"); };
    globalThis.document = {
      body: { appendChild() {} },
      createElement() {
        return {
          style: {},
          files: [new File(["ok"], "selected.txt", { type: "text/plain" })],
          remove() {},
          click() { this.onchange(); },
        };
      },
    };
    const [normal] = await fissionPickOpenFiles(false, "text/plain", "[]", false);
    assert.equal(normal.name, "selected.txt");
    assert.equal(normal.persistentReference.status, "not_requested");
    fissionReleasePickedFile(normal.fileId);

    delete globalThis.showOpenFilePicker;
    const [fallback] = await fissionPickOpenFiles(false, "text/plain", "[]", true);
    assert.equal(fallback.name, "selected.txt");
    assert.equal(fallback.persistentReference.status, "unavailable");
    assert.equal(fallback.persistentReference.code, "unsupported");
    fissionReleasePickedFile(fallback.fileId);
  } finally {
    if (pickerDescriptor) Object.defineProperty(globalThis, "showOpenFilePicker", pickerDescriptor);
    else delete globalThis.showOpenFilePicker;
    if (documentDescriptor) Object.defineProperty(globalThis, "document", documentDescriptor);
    else delete globalThis.document;
  }
});
