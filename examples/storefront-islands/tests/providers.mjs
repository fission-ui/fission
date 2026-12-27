// End to end: the SSR host, artifact builder, Wasm reducers and providers are real.
// See README for the separate test-only feature and browser prerequisites.
import assert from "node:assert/strict";
import { createServer, request } from "node:http";
import { once } from "node:events";
import { mediaResponse } from "./media.mjs";

const engines = await import(process.env.PLAYWRIGHT_CORE || "playwright-core");
const origin = new URL(process.env.STOREFRONT_URL ?? "http://127.0.0.1:44187");
assert.equal(origin.hostname, "127.0.0.1", "Run against a loopback test server only");

// As on a production host, the whole page and its workers need isolation for
// SQLite OPFS. Do not enable these headers by default on unrelated SSR pages.
const clip = mediaResponse();
const proxy = createServer((req, res) => {
  if (req.url === "/clip.webm") return clip(req, res);
  if (process.env.VERBOSE && req.url.includes("sqlite")) console.log("SQLite request", req.url);
  const upstream = request({
    hostname: origin.hostname, port: origin.port, path: req.url, method: req.method,
    headers: req.headers,
  }, reply => {
    res.writeHead(reply.statusCode, {
      ...reply.headers,
      "Cross-Origin-Opener-Policy": "same-origin",
      "Cross-Origin-Embedder-Policy": "require-corp",
    });
    reply.pipe(res);
  });
  upstream.on("error", err => res.writeHead(502).end(err.message));
  req.pipe(upstream);
});
proxy.listen(0, "127.0.0.1");
await once(proxy, "listening");
const url = "http://127.0.0.1:" + proxy.address().port + "/checks";
const selector = id => '[data-fission-semantics="' + id + '"]';
const item = (page, id) => page.locator(selector(id));
const click = (page, id) => item(page, id).click();
const text = (page, id) => item(page, id).textContent().then(s => s.trim());

async function expectText(page, id, expected, options) {
  const match = typeof expected === "string" ? new RegExp("^" + expected.replace(/[.*+?^${}()|[\]\\]/g, "\\$&") + "$") : expected;
  await page.waitForFunction(([selector, pattern, flags]) => {
    const value = document.querySelector(selector)?.textContent.trim();
    return value !== undefined && (value.startsWith("error:") || new RegExp(pattern, flags).test(value));
  }, [selector(id), match.source, match.flags], options).catch(async error => {
    throw new Error(id + ": got " + await text(page, id) + ", expected " + expected, { cause: error });
  });
  assert.match(await text(page, id), match);
}

async function checkPage(page) {
  await expectText(page, "ready", "mounted");
  // No click, scroll, timer or refresh between dependent JobResources.
  await expectText(page, "photo-pages", "6");
  const starts = await page.evaluate(() => performance.getEntriesByType("resource")
    .map(entry => new URL(entry.name))
    .filter(url => url.pathname === "/checks/photos")
    .map(url => url.searchParams.get("start")));
  assert.deepEqual(starts, ["0", "3"]);
  assert.equal(await page.evaluate(() => crossOriginIsolated), true);
  await expectText(page, "visible", "true");
  await expectText(page, "width", /^\d+/);
  const oldWidth = await text(page, "width");
  const viewport = page.viewportSize();
  await page.setViewportSize({ ...viewport, width: viewport.width - 40 });
  const resized = await item(page, "drop").evaluate(el => el.getBoundingClientRect().width);
  assert.notEqual(Number(oldWidth), resized);
  await expectText(page, "width", String(resized));
  await page.setViewportSize(viewport);
  await expectText(page, "width", oldWidth);
  await expectText(page, "connection", "true");
  await click(page, "level");
  await expectText(page, "status", "37");
  await page.evaluate(() => window.testDocument = 42);
  await click(page, "next");
  await expectText(page, "route", "/checks/next?tab=2#detail");
  await page.goBack();
  await expectText(page, "route", "/checks");
  await page.goForward();
  await expectText(page, "route", "/checks/next?tab=2#detail");
  assert.equal(await page.evaluate(() => window.testDocument), 42);

  await click(page, "publish");
  await expectText(page, "below-fold", "waiting");
  await item(page, "below-fold").scrollIntoViewIfNeeded();
  await expectText(page, "below-fold", "18446744073709551615");
  await expectText(page, "visible", "false");
  await click(page, "clear");
  await expectText(page, "below-fold", "cleared");
  await expectText(page, "visible", "true");
}

async function checkVideo(page) {
  await item(page, "media-player").scrollIntoViewIfNeeded();
  const video = page.locator("video[data-fission-video]");
  await video.evaluate(el => window.player = el);
  await click(page, "play");
  await expectText(page, "playback", /^Playing:[1-9]\d*:true$/);
  await click(page, "pause");
  await expectText(page, "playback", /^Paused:/);
  assert.equal(await video.evaluate(el => el.paused), true);
  await click(page, "seek");
  await expectText(page, "playback", /^Paused:2000:true$/);
  await page.waitForFunction(() => !player.seeking && Math.abs(player.currentTime - 2) < 0.02);
  await click(page, "stop");
  await expectText(page, "playback", "Stopped:0:true");
  assert.equal(await video.evaluate(el => el === window.player), true);
  await video.evaluate(el => el.play());
  await expectText(page, "playback", /^Playing:/);
  await item(page, "media-player").evaluate(el => el.replaceWith(el.cloneNode(false)));
  await page.waitForFunction(() => !player.isConnected && player.paused);
  await item(page, "media-player").scrollIntoViewIfNeeded();
  assert.equal(await video.evaluate(el => el !== window.player && el.paused), true);
}

async function checkFiles(page) {
  const [dialog] = await Promise.all([page.waitForEvent("filechooser"), click(page, "pick")]);
  await dialog.setFiles({ name: "note.txt", mimeType: "text/plain", buffer: Buffer.from("abc🚲xyz") });
  await expectText(page, "status", "note.txt:abc🚲xyz");
  const [cancel] = await Promise.all([page.waitForEvent("filechooser"), click(page, "pick")]);
  await cancel.setFiles([]);
  await expectText(page, "status", "cancelled");
  const accepted = await item(page, "drop").evaluate(el => {
    const dataTransfer = new DataTransfer();
    dataTransfer.items.add(new File(["drop contents"], "drop.txt", { type: "text/plain" }));
    const event = new DragEvent("drop", { bubbles: true, cancelable: true, dataTransfer });
    return !el.dispatchEvent(event);
  });
  assert.equal(accepted, true);
  await expectText(page, "status", "drop.txt:drop contents");
}

async function checkPrint(page, name) {
  // Keep the PDF Blob, iframe and popup real. Intercept only the OS dialog.
  await page.evaluate(() => {
    const open = window.open;
    window.open = (...args) => {
      const popup = open.apply(window, args);
      popup.print = () => {
        window.printCheck = {
          title: popup.document.title,
          src: popup.document.querySelector("iframe")?.src,
        };
      };
      return popup;
    };
  });
  // WebKitGTK can advertise a PDF viewer but interrupt Blob frame loads.
  // Only accept that limitation if the browser confirms an interrupted PDF
  // request, no print call was made and the provider cleaned up the popup.
  let interrupted = false;
  const record = req => {
    if (req.url().startsWith("blob:") && req.failure()?.errorText === "Frame load interrupted") {
      interrupted = true;
    }
  };
  page.context().on("requestfailed", record);
  const [popup] = await Promise.all([page.waitForEvent("popup"), click(page, "print")]);
  try {
    await page.waitForFunction(sel => /^(Presented|error:)/.test(document.querySelector(sel)?.textContent.trim()),
      selector("status"), { timeout: 35000 });
    const result = await page.evaluate(() => window.printCheck);
    if (name === "webkit" && interrupted && !result) {
      await expectText(page, "status", /^error:print_load_(timeout|failed)$/);
      if (!popup.isClosed()) await popup.waitForEvent("close");
      console.warn(name, "PDF viewer interrupted the Blob; verified error and cleanup, not presentation");
    } else {
      await expectText(page, "status", "Presented");
      assert.equal(result.title, "Browser check");
      assert.match(result.src, /^blob:/);
      console.log(name, "PDF reached print handoff (system dialog intercepted)");
    }
  } finally {
    page.context().off("requestfailed", record);
    if (!popup.isClosed()) await popup.close();
  }
  await page.evaluate(() => window.open = () => null);
  await click(page, "print");
  await expectText(page, "status", "error:popup_blocked");
}

async function checkCamera(page, name) {
  // Retain the MediaDevices wrapper while its getUserMedia method is
  // instrumented. WebKit may otherwise recreate the wrapper between turns.
  await page.evaluate(() => { window.mediaProbe = navigator.mediaDevices; });
  if (name === "webkit") {
    // MiniBrowser has no capture device: supply a real MediaStream from a canvas.
    await page.evaluate(() => {
      const canvas = document.createElement("canvas");
      canvas.width = 320;
      canvas.height = 240;
      const paint = canvas.getContext("2d");
      paint.fillStyle = "#00795d";
      window.mediaProbe.getUserMedia = async () => {
        const stream = canvas.captureStream(12);
        const draw = () => {
          if (!stream.active) return;
          paint.fillRect(0, 0, canvas.width, canvas.height);
          requestAnimationFrame(draw);
        };
        draw();
        return stream;
      };
    });
  }
  await page.evaluate(() => {
    const media = window.mediaProbe;
    const get = media.getUserMedia.bind(media);
    media.getUserMedia = async constraints => {
      const stream = await get(constraints);
      window.captureTracks = stream.getTracks();
      return stream;
    };
  });
  await click(page, "photo");
  await expectText(page, "status", /^jpeg:[1-9]\d{2,}$/);
  assert.equal(await page.evaluate(() => window.captureTracks.every(t => t.readyState === "ended")), true);
}

async function replaceController(page) {
  await item(page, "checks").evaluate(el => {
    const fresh = el.cloneNode(true);
    fresh.removeAttribute("data-fission-island-loaded");
    fresh.querySelector('[data-fission-semantics="ready"]').textContent = "waiting";
    fresh.querySelector('[data-fission-semantics="status"]').textContent = "fresh";
    el.replaceWith(fresh);
  });
  await expectText(page, "ready", "mounted");
}

async function checkUnmount(page) {
  // Hold a camera grant until after its owner has gone. This is separate
  // from the capture test, which verifies actual frame acquisition.
  await page.evaluate(() => {
    const media = window.mediaProbe = navigator.mediaDevices;
    const get = media.getUserMedia;
    media.getUserMedia = () => new Promise(resolve => {
      media.getUserMedia = get;
      window.grantCamera = () => {
        const stream = document.createElement("canvas").captureStream(1);
        window.lateTrack = stream.getTracks()[0];
        resolve(stream);
      };
    });
  });
  await click(page, "photo");
  await page.waitForFunction(() => typeof window.grantCamera === "function");
  const [dialog] = await Promise.all([page.waitForEvent("filechooser"), click(page, "pick")]);
  assert.equal(await dialog.element().evaluate(el => el.isConnected), true);
  await replaceController(page);
  assert.equal(await dialog.element().evaluate(el => el.isConnected), false);
  await page.evaluate(() => window.grantCamera());
  await page.waitForFunction(() => window.lateTrack.readyState === "ended");
  assert.equal(await text(page, "status"), "fresh");
  await click(page, "level");
  await expectText(page, "status", "37");
}

async function checkNotification(page) {
  // Only the OS endpoint is simulated. The request, delivery receipt, click
  // callback, async host wake and notification reducer all run through Wasm.
  await page.evaluate(() => {
    window.previousNotification = Object.getOwnPropertyDescriptor(window, "Notification");
    Object.defineProperty(window, "Notification", { configurable: true, value: class {
      static permission = "granted";
      constructor(title) { this.title = title; window.notice = this; }
      close() { this.closed = true; }
    } });
  });
  try {
    await click(page, "notify");
    await expectText(page, "status", "delivered");
    assert.equal(await page.evaluate(() => window.notice.title), "Packed");
    await page.evaluate(() => window.notice.onclick());
    await expectText(page, "status", "order:/orders/42");
    assert.equal(await page.evaluate(() => window.notice.closed), true);
  } finally {
    await page.evaluate(() => {
      if (window.previousNotification) Object.defineProperty(window, "Notification", window.previousNotification);
      else delete window.Notification;
    });
  }
}

// A fresh Firefox profile can spend most of the UI deadline just obtaining
// its OPFS directory. Allow the worker its own bounded startup retries too.
// Explicit errors still fail immediately; ordinary controls keep the UI limit.
const storageWait = { timeout: 75_000 };

async function checkQueuedWrite(page) {
  // Withhold the open acknowledgement, not the database request: the real
  // page-side bridge must keep the write queued until the owner disappears.
  await page.evaluate(() => {
    window.originalWorker = window.Worker;
    window.sentToDatabase = [];
    window.Worker = class extends Worker {
      postMessage(message, ...rest) {
        if (message.type === "open-database") {
          window.allowOpen = () => super.postMessage(message, ...rest);
          return;
        }
        if (message.request) window.sentToDatabase.push(message.request.operation);
        super.postMessage(message, ...rest);
      }
    };
  });
  try {
    await click(page, "save");
    await page.waitForFunction(status =>
      typeof window.allowOpen === "function" || document.querySelector(status)?.textContent.trim().startsWith("error:"),
      selector("status"), storageWait);
    assert.equal(await text(page, "status"), "pending");
    assert.deepEqual(await page.evaluate(() => window.sentToDatabase), []);
    await replaceController(page);
    await page.evaluate(() => window.allowOpen());
    await click(page, "save");
    await expectText(page, "status", "committed", storageWait);
    assert.deepEqual(await page.evaluate(() => window.sentToDatabase), ["sql_transaction"]);
  } finally {
    await page.evaluate(() => {
      window.Worker = window.originalWorker;
      delete window.allowOpen;
    });
  }
}

async function checkStorage(page) {
  await click(page, "save");
  await expectText(page, "status", "committed", storageWait);
  await page.reload();
  await expectText(page, "ready", "mounted");
  await click(page, "load");
  await expectText(page, "status", "persisted", storageWait);
  await page.goto(new URL("/checks", origin).href);
  await expectText(page, "ready", "mounted");
  assert.equal(await page.evaluate(() => crossOriginIsolated), false);
  await click(page, "save");
  await expectText(page, "status", /^error:.*cross-origin isolation/i);
  await click(page, "next");
  await expectText(page, "route", "/checks/next?tab=2#detail");
}

const settings = {
  chromium: {
    executablePath: process.env.CHROMIUM || undefined,
    args: ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream"],
  },
  firefox: { firefoxUserPrefs: {
    "pdfjs.disabled": false,
    "media.navigator.streams.fake": true,
    "media.navigator.permission.disabled": true,
  } },
  webkit: {},
};

async function run(name) {
  const narrow = process.env.NARROW === "1";
  // Use a clean, disk-backed temporary profile. Private browsing mode can
  // reject OPFS directory access even when the API is present.
  const context = await engines[name].launchPersistentContext("", {
    headless: true,
    viewport: narrow ? { width: 390, height: 844 } : { width: 900, height: 800 },
    hasTouch: narrow,
    isMobile: narrow && name !== "firefox",
    ...settings[name],
  });
  try {
    console.log(name, context.browser()?.version());
    const page = context.pages()[0] || await context.newPage();
    page.setDefaultTimeout(25000);
    const errors = [];
    const bundles = [];
    page.on("pageerror", error => errors.push(error.message));
    page.on("response", res => {
      if (res.status() >= 400 && !res.url().endsWith("/favicon.ico")) {
        errors.push(res.status() + " " + res.url());
      }
    });
    page.on("request", req => {
      if (/qualification.*wasm/.test(req.url())) bundles.push(req.url());
    });
    page.on("console", msg => {
      if (msg.type() === "error" || process.env.VERBOSE) console.log(name, msg.type(), msg.text().slice(0, 360));
    });
    await page.goto(url);
    try {
      await checkPage(page);
      assert.equal(bundles.length, 1, JSON.stringify(bundles));
      console.log(name, "PASS chained resources/controller/observer/history/lazy state/module reuse");
      for (const test of [checkVideo, checkFiles, checkCamera, checkNotification, checkPrint, checkUnmount, checkQueuedWrite, checkStorage]) {
        if (process.env.CHECK && !process.env.CHECK.includes(test.name)) continue;
        try {
          await test(page, name);
          console.log(name, "PASS", test.name);
        } catch (error) {
          console.error(name, "FAIL", test.name, error.message.slice(0, 900));
          process.exitCode = 1;
        }
      }
    } finally {
      if (errors.length) console.error(name, errors);
    }
    assert.deepEqual(errors, []);
  } finally {
    await context.close();
  }
}

try {
  for (const name of (process.env.BROWSERS ?? "chromium,firefox,webkit").split(",")) {
    await run(name).catch(error => {
      console.error(name, error);
      process.exitCode = 1;
    });
  }
} finally {
  proxy.close();
  proxy.closeAllConnections();
}
