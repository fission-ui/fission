import assert from "node:assert/strict";
import test from "node:test";

import { fissionOpenPrintWindow, fissionShowPdfPrintWindow } from "../src/web_host/web_print.js";

test("aborting before PDF preparation or frame load closes only the owned print popup", async () => {
  const saved = globalThis.open;
  let prints = 0;
  globalThis.open = () => Object.assign(new EventTarget(), {
    closed: false,
    close() { this.closed = true; this.dispatchEvent(new Event("unload")); },
    focus() {},
    print() { prints++; },
    document: {
      open() {}, write() {}, close() {},
      createElement: () => new EventTarget(),
      body: { append(node) { this.frame = node; } },
    },
  });
  try {
    const early = new AbortController();
    const before = fissionOpenPrintWindow(early.signal);
    early.abort();
    assert.equal(before.popup.closed, true);

    const a = new AbortController(), b = new AbortController();
    const one = fissionOpenPrintWindow(a.signal), two = fissionOpenPrintWindow(b.signal);
    const first = fissionShowPdfPrintWindow(one, new Uint8Array(), "One");
    const second = fissionShowPdfPrintWindow(two, new Uint8Array(), "Two");
    a.abort();
    assert.equal(await first, "Cancelled");
    assert.equal(one.popup.closed, true);
    assert.equal(two.popup.closed, false);
    one.popup.document.body.frame.dispatchEvent(new Event("load"));
    assert.equal(prints, 0);
    two.popup.document.body.frame.dispatchEvent(new Event("load"));
    assert.equal(await second, "Presented");
    assert.equal(prints, 1);
    two.popup.close();
  } finally {
    if (saved === undefined) delete globalThis.open; else globalThis.open = saved;
  }
});
