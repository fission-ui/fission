import assert from "node:assert/strict";
import test from "node:test";

import {
  fissionPickDirectory, fissionStatEntry, fissionReadFile, fissionOpenFileWriter,
  fissionReleaseDirectory, fissionRemoveEntry,
} from "../src/web_host/web_file_system.js";

function picker(t, select) {
  const descriptor = Object.getOwnPropertyDescriptor(globalThis, "showDirectoryPicker");
  Object.defineProperty(globalThis, "showDirectoryPicker", { configurable: true, value: select });
  t.after(() => {
    if (descriptor) Object.defineProperty(globalThis, "showDirectoryPicker", descriptor);
    else delete globalThis.showDirectoryPicker;
  });
}

test("directory grants belong to one host even when the module and folder are shared", async t => {
  picker(t, async () => ({ name: "notes" }));
  const first = new AbortController();
  const second = new AbortController();
  const a = await fissionPickDirectory("read", "", first.signal);
  const b = await fissionPickDirectory("read", "", second.signal);
  assert.notEqual(a.id, b.id);
  await assert.rejects(fissionStatEntry(a.id, "", second.signal), { name: "invalid_handle" });
  await assert.rejects(fissionReleaseDirectory(b.id, first.signal), { name: "invalid_handle" });
  first.abort();
  await assert.rejects(fissionStatEntry(a.id, "", first.signal), { name: "AbortError" });
  assert.equal((await fissionStatEntry(b.id, "", second.signal)).name, "notes");
  await fissionReleaseDirectory(b.id, second.signal);
  await assert.rejects(fissionStatEntry(b.id, "", second.signal), { name: "invalid_handle" });
});

test("a late directory selection is not persisted or queried by an unmounted island", async t => {
  const host = new AbortController();
  picker(t, async () => {
    host.abort();
    return { queryPermission() { assert.fail("queried after unmount"); } };
  });
  await assert.rejects(fissionPickDirectory("read", "folder", host.signal), { name: "AbortError" });
});

test("unmount cancels readers and aborts uncommitted writes in a selected folder", async t => {
  const log = [];
  const file = {
    getFile: async () => ({
      stream: () => new ReadableStream({ cancel: () => log.push("cancel") }),
    }),
    createWritable: async () => ({
      write: async () => log.push("write"),
      abort: async () => log.push("abort"),
      close: async () => log.push("close"),
    }),
  };
  picker(t, async () => ({ getFileHandle: async () => file }));
  const host = new AbortController();
  const { signal } = host;
  const { id } = await fissionPickDirectory("readwrite", "", signal);
  const { reader } = await fissionReadFile(id, "old.txt", signal);
  const writer = await fissionOpenFileWriter(id, "new.txt", false, true, signal);
  const read = reader.read();
  await writer.write(new Uint8Array([5]));
  host.abort();
  await assert.rejects(read, { name: "AbortError" });
  await assert.rejects(writer.close(), { name: "AbortError" });
  assert.deepEqual(log, ["write", "cancel", "abort"]);
});

test("a removed island cannot initiate another operation after an asynchronous path lookup", async t => {
  const host = new AbortController();
  picker(t, async () => ({
    async getDirectoryHandle() {
      host.abort();
      return { removeEntry: () => assert.fail("removed after unmount") };
    },
  }));
  const { id } = await fissionPickDirectory("readwrite", "", host.signal);
  await assert.rejects(fissionRemoveEntry(id, "folder/note.txt", false, host.signal), { name: "AbortError" });
});
