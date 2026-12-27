import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { mkdtemp, readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

// This qualifies an already-running test server, never a production site.
// Node 20: node --experimental-websocket tests/browser.mjs
const site = new URL(process.env.STOREFRONT_URL ?? 'http://127.0.0.1:8124');
assert.equal(site.hostname, '127.0.0.1');
const scratch = process.env.STOREFRONT_TEST_DIR;
assert.ok(scratch, 'Set STOREFRONT_TEST_DIR to a project-owned test output directory');
const profile = await mkdtemp(join(scratch, 'chromium-'));
const chrome = spawn(process.env.FISSION_CHROME ?? 'chromium', [
  '--headless', '--disable-gpu', '--no-first-run', '--disable-background-networking',
  '--remote-debugging-port=0', `--user-data-dir=${profile}`, 'about:blank',
], { stdio: 'ignore' });

async function until(read, description) {
  const end = Date.now() + 20_000;
  while (Date.now() < end) {
    const value = await read();
    if (value) return value;
    await sleep(50);
  }
  throw new Error(`Timed out: ${description}`);
}

let socket;
try {
  const port = await until(async () => {
    try { return (await readFile(join(profile, 'DevToolsActivePort'), 'utf8')).split('\n')[0]; }
    catch { return null; }
  }, 'Chromium debugging port');
  const pages = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
  socket = new WebSocket(pages.find(page => page.type === 'page').webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    socket.addEventListener('open', resolve, { once: true });
    socket.addEventListener('error', reject, { once: true });
  });
  let sequence = 0;
  const pending = new Map();
  const exceptions = [];
  socket.addEventListener('message', ({ data }) => {
    const message = JSON.parse(data);
    if (message.method === 'Runtime.exceptionThrown') {
      exceptions.push(message.params.exceptionDetails.exception?.description ?? message.params);
    }
    if (message.method === 'Runtime.consoleAPICalled' && message.params.type === 'error') {
      exceptions.push(message.params.args.map(arg => arg.value ?? arg.description).join(' '));
    }
    const callback = pending.get(message.id);
    if (callback) {
      pending.delete(message.id);
      callback(message);
    }
  });
  function cdp(method, params = {}) {
    const id = ++sequence;
    return new Promise((resolve, reject) => {
      const timeout = setTimeout(() => reject(new Error(`CDP timeout: ${method}`)), 15_000);
      pending.set(id, message => {
        clearTimeout(timeout);
        if (message.error) reject(new Error(`CDP ${method}: ${message.error.message}`));
        else resolve(message.result);
      });
      socket.send(JSON.stringify({ id, method, params }));
    });
  }
  async function evaluate(expression) {
    const result = await cdp('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description);
    return result.result.value;
  }
  // The gallery is a linkable HTML section. The purchase panel uses a
  // semantic mount inside a separate section. Exercise both lookup paths.
  const selector = id => id === 'product-gallery'
    ? 'document.getElementById("product-gallery")'
    : `document.querySelector('[data-fission-semantics="${id}"]')`;
  const click = id => evaluate(`${selector(id)}.click()`);
  const text = id => `${selector(id)}?.textContent`;
  const wait = (script, description) => until(() => evaluate(script), description);

  await cdp('Runtime.enable');
  await cdp('Page.enable');
  await cdp('Browser.grantPermissions', {
    origin: site.origin,
    permissions: ['clipboardReadWrite', 'clipboardSanitizedWrite'],
  });
  await cdp('Page.addScriptToEvaluateOnNewDocument', { source: `
    const originalFetch = window.fetch;
    window.quoteRequests = 0;
    window.holdNextQuote = true;
    window.providerDisposals = 0;
    document.addEventListener('quote:ready', event => {
      const host = event.target;
      const providerOwned = document.createElement('span');
      providerOwned.dataset.providerTest = event.detail.total_minor;
      host.append(providerOwned);
      host.addEventListener('fission:host-dispose', () => window.providerDisposals++, {once:true});
      host.dispatchEvent(new CustomEvent('quote:accepted', { bubbles:true }));
    });
    window.fetch = async (...args) => {
      const url = new URL(args[0].url ?? args[0], location.href);
      if (url.pathname.endsWith('/storefront_bg.wasm') && !location.search && !window.loadingBundle) {
        const signal = window.loadingBundle = args[0].signal;
        await new Promise((_, reject) => signal.addEventListener('abort', () => reject(signal.reason)));
      }
      if (url.pathname === '/demo/quote') {
        window.quoteRequests++;
        if (window.holdNextQuote) {
          window.holdNextQuote = false;
          window.quoteSignal = args[1]?.signal ?? args[0].signal;
          await new Promise(resolve => window.resumeQuote = resolve);
        }
      }
      return originalFetch(...args);
    };
  ` });
  await cdp('Page.navigate', { url: new URL('/products/travel-tripod', site).href });
  await wait('window.loadingBundle', 'shared Wasm download');
  assert.equal(await evaluate(`${selector('gallery-thumb-0')}.getAttribute('aria-current')`), 'true');
  assert.equal(await evaluate(`(() => {
    const form = document.querySelector('#buy-now form');
    return form.querySelector('button').clientWidth >= form.clientWidth - 2;
  })()`), true, 'native submit fills its form before boot');
  // Use what the browser would actually send before either island boots.
  const nativeQuote = await evaluate(`(() => {
    const form = document.querySelector('#buy-now form');
    form.elements.quantity.value = '2';
    form.elements.delivery.checked = true;
    const url = new URL(form.action);
    url.search = new URLSearchParams(new FormData(form));
    form.reset();
    return url.href;
  })()`);
  assert.equal(new URL(nativeQuote).searchParams.get('delivery'), 'courier');
  await evaluate(`(() => {
    window.mounts = [${selector('product-gallery')}, ${selector('product-purchase')}];
    window.slots = mounts.map(() => document.createComment('placeholder'));
    mounts[0].replaceWith(slots[0]);
  })()`);
  assert.equal(await evaluate('window.loadingBundle.aborted'), false);
  await evaluate('mounts[1].replaceWith(slots[1])');
  await wait('window.loadingBundle.aborted', 'last mount cancels the shared download');
  await evaluate('slots.forEach((slot, i) => slot.replaceWith(mounts[i]))');
  await wait(`${selector('product-gallery')}?.dataset.fissionIslandLoaded && ${selector('product-purchase')}?.dataset.fissionIslandLoaded`, 'both Wasm islands');
  assert.equal(await evaluate('document.querySelectorAll("[data-fission-island-loaded]").length'), 2);
  await evaluate('window.pageWitness = 17');
  assert.equal(await evaluate(`performance.getEntriesByType('resource')
    .filter(entry => new URL(entry.name).pathname.endsWith('/storefront_bg.wasm')).length`), 1);
  assert.match(await evaluate(text('gallery-count')), /1 \/ 3/);
  await click('gallery-next');
  assert.match(await evaluate(text('gallery-count')), /2 \/ 3/);
  await evaluate(`window.firstGallery = ${selector('product-gallery')}`);
  for (const width of [895, 896, 1440]) {
    await cdp('Emulation.setDeviceMetricsOverride', {
      width, height: 1000, deviceScaleFactor: 1, mobile: false,
    });
    const layout = await evaluate(`(() => {
      const gallery = firstGallery.getBoundingClientRect();
      const intro = ${selector('site-header')}.getBoundingClientRect();
      const buy = document.querySelector('#buy-now').getBoundingClientRect();
      return {
        stacked: intro.bottom <= gallery.top && gallery.bottom <= buy.top,
        split: gallery.right < intro.left && intro.left === buy.left && intro.top === gallery.top,
        sameMount: firstGallery === ${selector('product-gallery')},
      };
    })()`);
    assert.deepEqual(layout, { stacked: width < 896, split: width >= 896, sameMount: true });
    assert.match(await evaluate(text('gallery-count')), /2 \/ 3/);
  }
  await click('gallery-open');
  await wait(`${selector('gallery-dialog')}?.open`, 'native modal');
  await click('gallery-zoom');
  assert.equal(await evaluate(`${selector('gallery-dialog')}.open`), true);
  const imageWidth = `${selector('gallery-zoom-image')}.querySelector('img').getBoundingClientRect().width`;
  const beforePinch = await evaluate(imageWidth);
  await evaluate(`(() => {
    const pane = ${selector('gallery-zoom-pane')};
    const bounds = pane.getBoundingClientRect();
    const touch = (id, offset) => new Touch({
      identifier:id,target:pane,
      clientX:bounds.left+bounds.width/2+offset,clientY:bounds.top+bounds.height/2
    });
    for (const [type, span] of [['touchstart', 70], ['touchmove', 120]]) {
      pane.dispatchEvent(new TouchEvent(type,{
        bubbles:true,cancelable:true,touches:[touch(1,-span/2),touch(2,span/2)]
      }));
    }
    pane.dispatchEvent(new TouchEvent('touchend',{bubbles:true}));
  })()`);
  try {
    await wait(`${imageWidth} > ${beforePinch}`, 'pinch increases the zoom');
  } catch (error) {
    const zoom = await evaluate(`({
      before:${beforePinch}, after:${imageWidth},
      html:${selector('gallery-zoom-image')}.outerHTML,
      styles: Array.from(document.querySelector('#fission-island-product-gallery').sheet.cssRules)
        .map(rule=>rule.cssText).filter(rule=>rule.includes('width')).slice(-18)
    })`);
    throw new Error(`${error.message}: ${JSON.stringify({ zoom, exceptions })}`);
  }
  const screenshot = await cdp('Page.captureScreenshot', { format: 'png' });
  await writeFile(join(scratch, 'storefront-gallery.png'), Buffer.from(screenshot.data, 'base64'));
  await cdp('Input.dispatchKeyEvent', { type: 'keyDown', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
  await cdp('Input.dispatchKeyEvent', { type: 'keyUp', key: 'Escape', code: 'Escape', windowsVirtualKeyCode: 27 });
  await wait(`!${selector('gallery-dialog')}.open && document.activeElement===${selector('gallery-open')}`, 'Escape and restored focus');
  await click('gallery-more');
  await wait(`${text('gallery-count')}?.includes('/ 6')`, 'async photo completion without another event');
  assert.equal(await evaluate("document.querySelectorAll('[data-fission-semantics^=gallery-thumb-]').length"), 6);
  await evaluate(`(() => {
    const stage = ${selector('gallery-stage')};
    const touch = x => new Touch({identifier:1,target:stage,clientX:x,clientY:120});
    stage.dispatchEvent(new TouchEvent('touchstart',{bubbles:true,touches:[touch(180)]}));
    stage.dispatchEvent(new TouchEvent('touchend',{bubbles:true,cancelable:true,changedTouches:[touch(100)]}));
  })()`);
  await wait(`${text('gallery-count')}?.includes('3 / 6')`, 'swipe selects the next photo');
  assert.equal(await evaluate(`${selector('gallery-thumb-2')}.getAttribute('aria-current')`), 'true');
  await click('gallery-copy-link');
  await wait(`${text('gallery-copy-status')}?.includes('Photo link copied')`, 'clipboard provider completion');
  assert.equal(await evaluate('navigator.clipboard.readText()'),
    new URL('/products/travel-tripod?photo=3#product-gallery', site).href);

  await click('purchase-invoice');
  assert.ok(await evaluate(`Boolean(${selector('purchase-company')})`));
  await click('purchase-review');
  await wait(`window.quoteRequests===1 && ${selector('purchase-cancel')}!==null`, 'first quote in flight');
  await click('purchase-cancel');
  await wait('window.quoteSignal?.aborted', 'Cancel aborts the pending fetch');
  await click('purchase-courier');
  await click('purchase-review');
  await wait(`${text('purchase-quote')}?.includes('105.98 PLN')`, 'second quote committed');
  await wait(`${selector('purchase-provider-ready')} && ${selector('purchase-provider')}?.querySelector('[data-provider-test="10598"]')`, 'provider message and retained DOM');
  assert.equal(await evaluate('location.search.includes("step=review") && window.pageWitness===17'), true);
  await evaluate('window.resumeQuote()');
  assert.match(await evaluate(text('purchase-quote')), /105\.98 PLN/);
  await evaluate('history.back()');
  await wait(`${selector('purchase-review')}!==null && !location.search`, 'Back restores delivery controls');
  assert.equal(await evaluate('window.providerDisposals'), 1);
  await evaluate('history.forward()');
  await wait(`${text('purchase-quote')}?.includes('105.98 PLN')`, 'Forward reloads only the quote');
  assert.equal(await evaluate('window.pageWitness'), 17, 'no document reload');
  await evaluate('history.back()');
  await wait(`${selector('purchase-review')}!==null && !location.search`, 'return to delivery controls');
  await evaluate('window.holdNextQuote = true');
  await click('purchase-review');
  await wait('window.quoteSignal?.aborted===false', 'another fetch in flight');
  await evaluate(`${selector('product-purchase')}.remove()`);
  await wait('window.quoteSignal.aborted', 'unmount aborts the pending fetch');
  await evaluate('window.resumeQuote()');
  await click('gallery-thumb-0');
  await wait(`${text('gallery-count')}?.includes('1 / 6')`, 'sibling island remains interactive');
  await cdp('Page.navigate', { url: nativeQuote });
  await wait(`${text('purchase-quote')}?.includes('195.97 PLN') &&
    ${selector('purchase-provider-ready')} && ${selector('product-purchase')}?.dataset.fissionIslandLoaded`,
    'deep-linked server quote hydrates its provider');
  assert.equal(await evaluate('window.quoteRequests'), 0, 'SSR already supplied the quote');
  await cdp('Emulation.setDeviceMetricsOverride', {
    width: 390, height: 844, deviceScaleFactor: 1, mobile: true,
  });
  await click('gallery-more');
  await wait(`${selector('gallery-thumb-5')}!==null`, 'full mobile gallery');
  assert.ok(await evaluate(`(() => {
    const strip = ${selector('gallery-thumbnails')};
    strip.scrollLeft = strip.scrollWidth;
    return strip.scrollLeft > 0 && ${selector('gallery-thumb-5')}.getBoundingClientRect().right
      <= strip.getBoundingClientRect().right + 1;
  })()`), 'the mobile strip scrolls independently to its last button');
  assert.ok(await evaluate('document.documentElement.scrollWidth <= innerWidth'));
  await click('gallery-open');
  await wait(`${selector('gallery-dialog')}.open`, 'mobile lightbox');
  assert.ok(await evaluate(`${imageWidth} <= ${selector('gallery-zoom-pane')}.clientWidth + 1`),
    'the unzoomed image fits the phone');
  await click('gallery-zoom');
  assert.ok(await evaluate(`(() => {
    const pane = ${selector('gallery-zoom-pane')};
    return pane.scrollWidth > pane.clientWidth && pane.scrollHeight > pane.clientHeight;
  })()`), 'the zoomed image scrolls on both axes at phone width');
  await click('gallery-zoom');
  assert.ok(await evaluate(`${imageWidth} <= ${selector('gallery-zoom-pane')}.clientWidth + 1`));
  await click('gallery-close');
  assert.equal(await evaluate(`(() => {
    const gallery = ${selector('product-gallery')}.getBoundingClientRect();
    const button = ${selector('gallery-copy-link')}.getBoundingClientRect();
    return button.width > 0 && button.left >= gallery.left && button.right <= gallery.right;
  })()`), true, 'copy control stays within the gallery at mobile width');
  assert.deepEqual(exceptions, []);
  console.log('Gallery keyboard/touch, native dialog, paged photos, clipboard provider, quote cancellation, Back/Forward and provider lifecycle passed.');
} finally {
  socket?.close();
  chrome.kill();
}
