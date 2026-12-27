import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { setImmediate } from "node:timers/promises";
import vm from "node:vm";

const proxy = await readFile(new URL("../../assets/web/sqlite3-opfs-async-proxy.js", import.meta.url), "utf8");

for (const wake of ["notify", "watchdog"]) {
  test("OPFS proxy consumes one queued command after " + wake, async () => {
    // Drive the actual proxy loop with SQLite's debug shutdown command. No
    // file or browser is needed, and a lost waitAsync wake is deterministic.
    const slots = new Int32Array(new SharedArrayBuffer(12));
    const opIds = Object.fromEntries([
      "whichOp", "rc", "opfs-async-shutdown", "mkdir", "xAccess", "xClose",
      "xDelete", "xDeleteNoWait", "xFileSize", "xOpen", "xRead", "xSync",
      "xTruncate", "xWrite", "xLock", "xUnlock",
    ].map((name, i) => [name, i]));
    let notify, watchdog, delay;
    const replies = [];
    const context = vm.createContext({
      URL, TextEncoder, TextDecoder, console, performance,
      location: { href: "https://example.test/worker.js?vfs=opfs-wl" },
      FileSystemHandle: class {},
      FileSystemDirectoryHandle: class {},
      FileSystemFileHandle: class { createSyncAccessHandle() {} },
      navigator: { storage: { async getDirectory() { return {}; } } },
      postMessage() {},
      setTimeout(fn, ms) { delay = ms; return watchdog = fn; },
      clearTimeout(id) { if (id === watchdog) watchdog = undefined; },
      Atomics: {
        load: Atomics.load, store: Atomics.store,
        waitAsync() { return { async: true, value: new Promise(resolve => { notify = resolve; }) }; },
        notify(view, index) { replies.push([index, Atomics.load(view, index)]); },
      },
    });
    vm.runInContext(proxy, context);
    await setImmediate();
    context.onmessage({ data: { type: "opfs-async-init", args: {
      sabOP: slots.buffer, sabIO: new SharedArrayBuffer(32), opIds,
      asyncIdleWaitTime: 150, verbose: 1,
    } } });
    assert.ok(delay >= 150 && delay <= 300);
    Atomics.store(slots, opIds.rc, -1);
    Atomics.store(slots, opIds.whichOp, opIds["opfs-async-shutdown"]);
    if (wake === "watchdog") watchdog();
    else notify("ok");
    await setImmediate();
    assert.equal(watchdog, undefined);
    assert.equal(Atomics.load(slots, opIds.whichOp), 0);
    notify("timed-out"); // A late resolution must not run a second command.
    await setImmediate();
    assert.deepEqual(replies, [[opIds.rc, 0]]);
  });
}
