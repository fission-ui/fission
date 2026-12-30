import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';

class MockControl {
  constructor(node, value = '') {
    this.attributes = new Map([
      ['data-fission-node', node],
      ['data-fission-action-target', node],
      ['data-fission-browser-text-action', 'true'],
    ]);
    this.value = value;
    this.selectionStart = value.length;
    this.selectionEnd = value.length;
    this.selectionDirection = 'none';
    this.listeners = new Map();
    this.focused = false;
    this.selectionSet = null;
  }

  addEventListener(kind, listener) {
    const listeners = this.listeners.get(kind) || [];
    listeners.push(listener);
    this.listeners.set(kind, listeners);
  }

  emit(kind, event = {}) {
    for (const listener of this.listeners.get(kind) || []) {
      listener({ type: kind, isComposing: false, preventDefault() {}, ...event });
    }
  }

  getAttribute(name) {
    return this.attributes.get(name) ?? null;
  }

  matches(selector) {
    if (selector === 'input[type="checkbox"],input[type="radio"]') {
      const type = this.getAttribute('type');
      return type === 'checkbox' || type === 'radio';
    }
    return selector.includes('input[data-fission-node]');
  }

  focus() {
    this.focused = true;
    globalThis.document.activeElement = this;
  }

  setSelectionRange(start, end, direction) {
    this.selectionStart = start;
    this.selectionEnd = end;
    this.selectionDirection = direction;
    this.selectionSet = [start, end, direction];
  }
}

class MockRoot {
  constructor(controls) {
    this.controls = controls;
    this.innerHTML = '';
  }

  querySelectorAll(selector) {
    if (selector === '[data-fission-browser-text-action="true"]') {
      return this.controls.filter((control) => control.getAttribute('data-fission-browser-text-action') === 'true');
    }
    if (selector === '[data-fission-browser-range-action="true"]') {
      return this.controls.filter((control) => control.getAttribute('data-fission-browser-range-action') === 'true');
    }
    if (selector === '[data-fission-browser-action="true"]') {
      return this.controls.filter((control) => control.getAttribute('data-fission-browser-action') === 'true');
    }
    if (selector === '[data-fission-node]') return this.controls;
    if (selector.includes('input[data-fission-node]')) return this.controls;
    return [];
  }

  contains(element) {
    return this.controls.includes(element);
  }
}

class MockMenuNode {
  constructor(attributes = {}) {
    this.attributes = new Map(Object.entries(attributes));
    this.listeners = new Map();
    this.children = [];
    this.parent = null;
    this.disabled = false;
    this.clicks = 0;
    this.id = attributes.id || '';
  }

  addEventListener(kind, listener) {
    const listeners = this.listeners.get(kind) || [];
    listeners.push(listener);
    this.listeners.set(kind, listeners);
  }

  emit(kind, event = {}) {
    for (const listener of this.listeners.get(kind) || []) {
      listener({ key: '', shiftKey: false, preventDefault() {}, ...event });
    }
  }

  getAttribute(name) { return this.attributes.get(name) ?? null; }
  matches(selector) {
    return selector === '[aria-haspopup="menu"][aria-controls]'
      ? this.getAttribute('aria-haspopup') === 'menu' && this.getAttribute('aria-controls') !== null
      : selector === '[role="menuitem"]' && this.getAttribute('role') === 'menuitem';
  }
  closest(selector) {
    return selector === '[role="menu"]' && this.parent?.getAttribute('role') === 'menu'
      ? this.parent
      : null;
  }
  querySelectorAll(selector) {
    return selector === '[role="menuitem"]'
      ? this.children.filter((child) => child.getAttribute('role') === 'menuitem')
      : [];
  }
  focus() { document.activeElement = this; }
  click() { this.clicks += 1; this.emit('click'); }
}

const roots = new Map();
globalThis.document = {
  activeElement: null,
  body: {},
  documentElement: { getAttribute() { return null; }, lang: 'en' },
  addEventListener() {},
  getElementById(id) { return roots.get(id) ?? null; },
  querySelector(selector) {
    const match = selector.match(/^\[data-fission-semantics="(.+)"\]$/);
    return match ? roots.get(match[1]) ?? null : null;
  },
  querySelectorAll() { return []; },
};
globalThis.window = {
  CSS: { escape(value) { return String(value); } },
  history: { pushState() {}, replaceState() {} },
  location: { href: 'https://example.test/', pathname: '/' },
  innerWidth: 1200,
  innerHeight: 800,
  addEventListener() {},
};
globalThis.__FISSION_SERVER_RUNTIME_TEST_HOOK__ = true;

const runtimeSource = '(function(){\n' + ['island-observers.js', 'island-controller.js', 'island-video.js', 'island-module.js', 'server-runtime.js']
  .map(file => readFileSync(new URL(file, import.meta.url), 'utf8')).join('\n') + '\n}());';
vm.runInThisContext(runtimeSource, { filename: 'server-runtime.js' });
const hooks = globalThis.__FISSION_SERVER_RUNTIME_TEST_HOOK__;

test('native player reports progress without replaying seeks and ignores detached play results', async () => {
  const target = '0123456789abcdef0123456789abcdef';
  let rejectPlay;
  const events = [];
  const video = Object.assign(new EventTarget(), {
    muted: false, volume: 1, duration: 10, playbackRate: 1, currentTime: 0,
    paused: true, readyState: 4, getAttribute: () => 'clip.webm',
    play() { this.paused = false; return new Promise((_, reject) => { rejectPlay = reject; }); },
    pause() { this.paused = true; },
  });
  const bridge = {
    sequence: 0, mount: { querySelector: () => video },
    worker: { postMessage({payload}) { events.push(payload); } },
  };
  const command = {
    target, reset: true, revision: 1, status: 'Playing', seek_ms: 500,
    rate: 1.25, volume: 0.3, muted: true, playback_changed: true,
  };
  hooks.updateIslandVideo(bridge, command);
  assert.equal(video.paused, false);
  assert.equal(video.currentTime, 0.5);
  video.currentTime = 2.5;
  video.dispatchEvent(new Event('timeupdate'));
  hooks.refreshIslandVideos(bridge);
  assert.equal(video.currentTime, 2.5);
  assert.equal(events[0].position_ms, 2500);
  assert.equal(events[0].duration_ms, 10000);
  assert.equal(events[0].status, 'Playing');
  assert.equal(events[0].rate, 1.25);
  assert.equal(events[0].volume, 0.3);
  assert.equal(events[0].muted, true);
  rejectPlay(new Error('play requires interaction'));
  await Promise.resolve();
  assert.equal(events[1].status, 'Error');
  assert.match(events[1].error, /interaction/);
  video.paused = true;
  hooks.updateIslandVideo(bridge, { ...command, status: 'Playing', reset: false, revision: 2 });
  hooks.disposeIslandVideos(bridge);
  assert.equal(video.paused, true);
  rejectPlay(new Error('discard after disposal'));
  video.dispatchEvent(new Event('playing'));
  await Promise.resolve();
  assert.equal(events.length, 2);
});

test('scoped routes update participating mounts and preserve document navigation elsewhere', async () => {
  const { location, history } = window;
  const actions = [];
  window.location = new URL('https://example.test/shop');
  window.history = {
    pushState(_, __, href) { actions.push('push'); window.location = new URL(href); },
    replaceState(_, __, href) { actions.push('replace'); window.location = new URL(href); },
  };
  const messages = [];
  const bridge = {
    mount: new MockControl('route'), sequence: 0,
    worker: { postMessage({payload}) { messages.push(payload); } },
  };
  hooks.bridgeInstances.push(bridge);
  try {
    hooks.bindIslandRoute(bridge, '/shop/');
    assert.equal(hooks.navigateInScope(bridge, '/shopping', false), false);
    assert.equal(hooks.navigateInScope(bridge, 'https://other.test/shop/1', false), false);
    assert.equal(hooks.navigateInScope(bridge, '/shop/../orders', false), false);
    assert.equal(hooks.navigateInScope(bridge, '/shop/42?tab=reviews#top', false), true);
    await Promise.resolve();
    assert.equal(messages[0].location.pathname, '/shop/42');
    assert.equal(messages[0].location.search, '?tab=reviews');
    assert.equal(messages[0].location.hash, '#top');
    hooks.navigateInScope(bridge, '/shop/42?tab=photos', true);
    await Promise.resolve();
    assert.deepEqual(actions, ['push', 'replace']);
    window.location = new URL('https://example.test/shop');
    hooks.notifyIslandRoutes();
    hooks.notifyIslandRoutes();
    await Promise.resolve();
    assert.equal(messages.length, 3);
    assert.equal(messages[2].location.pathname, '/shop');
  } finally {
    hooks.bridgeInstances.pop();
    Object.assign(window, { location, history });
  }
});

test('typed page state coalesces, replays, clears and respects unmount', async () => {
  const key = 'cart.last.v1';
  const messages = [];
  const mount = name => {
    const bridge = {
      sequence: 0, worker: { postMessage({payload}) { messages.push([name, payload.value]); } },
    };
    hooks.bridgeInstances.push(bridge);
    hooks.subscribeState(bridge, [key]);
    return bridge;
  };
  const length = hooks.bridgeInstances.length;
  try {
    const first = mount('first');
    const send = value => hooks.applyIslandDomCommand(first, { op: 'shared_state', key, value });
    hooks.applyIslandDomCommand(first, { op: 'shared_state', key: 'cart.other', value: '1' });
    send('1');
    send('18446744073709551615');
    assert.deepEqual(messages, []);
    await Promise.resolve();
    assert.deepEqual(messages, [['first', '18446744073709551615']]);
    mount('second');
    hooks.subscribeState(first, [key]);
    send('18446744073709551615');
    await Promise.resolve();
    assert.deepEqual(messages.slice(1), [['second', '18446744073709551615']]);
    send(null);
    first.disposed = true;
    await Promise.resolve();
    mount('late');
    await Promise.resolve();
    assert.deepEqual(messages.slice(2), [['second', null], ['late', null]]);
  } finally {
    hooks.bridgeInstances.splice(length);
  }
});

test('a shared module aborts only after the last pending mount leaves and can then retry', async () => {
  const requests = [];
  const exports = {};
  const url = 'https://example.test/one.mjs';
  const load = hooks.islandModuleLoader(async () => ({
    fissionIslandWasmUrl: 'https://example.test/one_bg.wasm',
    default({ module_or_path: request }) {
      requests.push(request);
      if (requests.length > 1) return exports;
      return new Promise((_, reject) => {
        request.signal.addEventListener('abort', () => reject(request.signal.reason));
      });
    },
  }));
  const first = new AbortController();
  const second = new AbortController();
  const pending = load(url, first.signal);
  assert.equal(load(url, second.signal), pending);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(requests.length, 1);
  assert.equal(requests[0].url, 'https://example.test/one_bg.wasm');
  first.abort();
  assert.equal(requests[0].signal.aborted, false);
  second.abort();
  assert.equal(requests[0].signal.aborted, true);
  const replacement = load(url, new AbortController().signal);
  await assert.rejects(pending, { name: 'AbortError' });
  assert.equal(await replacement, exports);
  assert.equal(await load(url, new AbortController().signal), exports);
  assert.equal(requests.length, 2);
  assert.equal(requests[1].signal.aborted, false);
});

test('late module imports skip removed mounts and custom modules keep their initializer', async () => {
  let init = 0;
  const owner = new AbortController();
  const load = hooks.islandModuleLoader(async () => {
    owner.abort();
    return { default(...args) { assert.deepEqual(args, []); return ++init; } };
  });
  assert.equal(await load('custom', owner.signal), null);
  assert.equal(init, 0);
  assert.equal(await load('custom', new AbortController().signal), 1);
  assert.equal(await load('custom', new AbortController().signal), 1);
});

test('visible hydration starts once, skips detached mounts and cancels pending work', () => {
  const saved = globalThis.IntersectionObserver;
  const observers = [];
  globalThis.IntersectionObserver = class {
    constructor(callback, options) { Object.assign(this, {callback, options}); observers.push(this); }
    observe(target) { this.target = target; }
    disconnect() { this.stopped = true; }
  };
  try {
    const root = { isConnected: true };
    const starts = [];
    const start = (mount, signal) => starts.push({mount, signal});
    const cancel = hooks.scheduleHydration(root, 160, start);
    const [observer] = observers;
    assert.equal(observer.options.rootMargin, '160px');
    assert.equal(observer.target, root);
    observer.callback([{isIntersecting: false}]);
    assert.equal(starts.length, 0);
    observer.callback([{isIntersecting: true}]);
    observer.callback([{isIntersecting: true}]);
    assert.equal(observer.stopped, true);
    assert.equal(starts.length, 1);
    cancel();
    assert.equal(starts[0].signal.aborted, true);
    const skip = hooks.scheduleHydration(root, 0, start);
    skip();
    observers[1].callback([{isIntersecting: true}]);
    assert.equal(starts.length, 1);
    hooks.scheduleHydration({isConnected: false}, undefined, start);
    assert.equal(starts.length, 1);
    hooks.scheduleHydration(root, undefined, start);
    assert.equal(starts.length, 2);
    delete globalThis.IntersectionObserver;
    hooks.scheduleHydration(root, 0, start);
    assert.equal(starts.length, 3);
  } finally {
    globalThis.IntersectionObserver = saved;
  }
});

test('subscriptions retain their observer until the element changes and ignore stale events', () => {
  const saved = [globalThis.ResizeObserver, globalThis.IntersectionObserver];
  const observers = [];
  globalThis.ResizeObserver = globalThis.IntersectionObserver = class {
    constructor(callback) { this.callback = callback; observers.push(this); }
    observe(target) { this.target = target; }
    disconnect() { this.stopped = true; }
  };
  try {
    let panel = {};
    const received = [];
    const bridge = {
      sequence: 0,
      worker: { postMessage({payload}) { received.push(payload.event); } },
      mount: { isConnected: true, getAttribute() {}, querySelector: () => panel },
      islandBindings: [{event: 'resize', target: 'panel'}, {event: 'intersection', target: 'panel'}],
    };
    hooks.refreshIslandObservers(bridge);
    hooks.refreshIslandObservers(bridge);
    assert.equal(observers.length, 2);
    const size = [{contentRect: {width: 302, height: 190}}];
    observers[0].callback(size);
    observers[1].callback([{isIntersecting: true, intersectionRatio: 0.6}]);
    assert.deepEqual(received, [
      {event: 'resize', target: 'panel', width: 302, height: 190},
      {event: 'intersection', target: 'panel', intersecting: true, ratio: 0.6},
    ]);
    panel = {};
    hooks.refreshIslandObservers(bridge);
    assert.equal(observers.length, 4);
    assert.equal(observers[0].stopped, true);
    observers[0].callback(size);
    hooks.disposeIslandObservers(bridge);
    observers[2].callback(size);
    assert.equal(received.length, 2);
    assert.ok(observers.every(observer => observer.stopped));
  } finally {
    [globalThis.ResizeObserver, globalThis.IntersectionObserver] = saved;
  }
});

test('a mount resolved by HTML id owns its own patches even with a matching descendant', () => {
  const mount = {
    id: 'photos',
    getAttribute: () => 'site-section:photos',
    querySelector: () => ({ setAttribute: () => assert.fail('patched the descendant') }),
    setAttribute(name, value) { this[name] = value; },
  };
  hooks.applyDomOp({ kind: 'island', mount }, {
    op: 'set_attr_by_semantics', semantics: 'photos', name: 'data-fission-island-loaded', value: 'true'
  });
  assert.equal(mount['data-fission-island-loaded'], 'true');
});

test('a leaf patch touches only the text run and waits behind a deferred replacement', () => {
  const run = { textContent: 'before' };
  const span = { matches: () => true, querySelector: () => run };
  const mount = { getAttribute: () => 'root', querySelector: () => span };
  const bridge = { kind: 'island', mount };
  const op = {op: 'set_island_text', semantics: 'root', node: '10', text: '<em>literal</em>'};
  hooks.applyDomOp(bridge, op);
  assert.equal(run.textContent, op.text);
  bridge.deferredDomReplacements = { root: {html: ''} };
  hooks.applyDomOp(bridge, {...op, text: 'after'});
  assert.equal(run.textContent, op.text);
  assert.equal(bridge.deferredDomReplacements.root.text.get('10').text, 'after');
});

test('a disposed control neither consumes clicks nor prevents rebinding on the same DOM node', () => {
  const control = Object.assign(new EventTarget(), {
    getAttribute: () => '1', matches: () => false,
  });
  const root = {
    removeAttribute() {},
    querySelectorAll: selector => selector === '[data-fission-browser-action="true"]' ? [control] : [],
  };
  const messages = [];
  function bind(id) {
    const bridge = {
      id, kind: 'island', sequence: 0, mount: root, listeners: new AbortController(),
      worker: { postMessage({payload}) { messages.push([id, payload.type]); } },
    };
    hooks.bindFissionBrowserActions(bridge);
    hooks.bindFissionBrowserActions(bridge);
    return bridge;
  }
  const click = () => control.dispatchEvent(new Event('click', {cancelable: true}));
  const first = bind('first');
  assert.equal(click(), false);
  hooks.disposeIsland(first);
  hooks.disposeIsland(first);
  assert.equal(click(), true);
  const second = bind('second');
  assert.equal(click(), false);
  assert.deepEqual(messages, [['first','event'], ['first','dispose'], ['second','event']]);
  hooks.disposeIsland(second);
});

test('a controller can enable its SSR button after startup and disable it while busy', () => {
  const root = new MockControl('shell');
  const button = {
    disabled: true, aria: 'true',
    hasAttribute(name) { return name === 'aria-disabled'; },
    setAttribute(name, value) { assert.equal(name, 'aria-disabled'); this.aria = value; },
  };
  root.querySelector = () => button;
  const set = disabled => hooks.applyIslandDomCommand({mount: root}, {
    op: 'set_disabled', target: 'submit', disabled,
  });
  set(false);
  assert.equal(button.disabled, false);
  assert.equal(button.aria, 'false');
  set(true);
  assert.equal(button.disabled, true);
  assert.equal(button.aria, 'true');
  root.querySelector = () => ({});
  assert.throws(() => set(false), /control/);
});

test('controller activation delegates through descendants and leaves other clicks alone', () => {
  const root = new MockControl('shell');
  const child = { closest: () => null };
  root.querySelector = () => ({contains: target => target === child});
  const messages = [];
  const bridge = {
    sequence: 0, mount: root, listeners: new AbortController(),
    islandBindings: [{event: 'activate', target: 'add'}],
    worker: { postMessage({payload}) { messages.push(payload.event); } },
  };
  hooks.bindControllerControls(bridge);
  let prevented = 0;
  const click = {button: 0, target: child, preventDefault() { prevented++; }};
  root.emit('click', {...click, ctrlKey: true});
  root.emit('click', {...click, target: {}});
  root.emit('click', click);
  assert.equal(prevented, 1);
  assert.deepEqual(messages, [{event: 'activate', target: 'add'}]);
});

function boundBridge(root, control) {
  roots.set('mount', root);
  const posted = [];
  const bridge = {
    id: 'test-island',
    kind: 'island',
    config: { mount_id: 'mount' },
    worker: { postMessage(message) { posted.push(message); } },
    sequence: 0,
    boundEvents: Object.create(null),
  };
  hooks.bindFissionBrowserActions(bridge);
  return { bridge, control, posted };
}

function postedPayload(posted, index = 0) {
  assert.equal(posted[index]?.kind, 'event');
  return posted[index].payload;
}

test('text input sends value and UTF-8 selection without action metadata', () => {
  const control = new MockControl('901', 'café');
  control.selectionStart = 3;
  control.selectionEnd = 4;
  control.selectionDirection = 'backward';
  const { posted } = boundBridge(new MockRoot([control]), control);

  control.emit('beforeinput', {
    inputType: 'insertReplacementText',
    data: 'é',
    cancelable: false,
  });
  control.emit('input');

  const payload = postedPayload(posted);
  assert.equal(payload.value, 'café');
  assert.equal(payload.caret, 3);
  assert.equal(payload.anchor, 5);
  assert.equal(payload.input_type, 'insertReplacementText');
  assert.equal(payload.input_data, 'é');
  assert.equal(payload.input_cancelable, false);
  assert.deepEqual(payload.binding.message, {
    fission_browser_text_action: true,
    target_node: '901',
  });
  assert.equal(payload.binding.message.action_id, undefined);
  assert.equal(payload.binding.message.payload_hex, undefined);
});

test('number input falls back to the UTF-8 end when selection APIs are unavailable', () => {
  const control = new MockControl('902', '2525');
  control.selectionStart = null;
  control.selectionEnd = null;
  const { posted } = boundBridge(new MockRoot([control]), control);

  control.emit('input');

  const payload = postedPayload(posted);
  assert.equal(payload.value, '2525');
  assert.equal(payload.caret, 4);
  assert.equal(payload.anchor, 4);
});

test('native range input sends its live numeric value through the range action', () => {
  const control = new MockControl('910', '10');
  control.attributes.delete('data-fission-browser-text-action');
  control.attributes.set('data-fission-browser-range-action', 'true');
  const { posted } = boundBridge(new MockRoot([control]), control);

  control.value = '11';
  control.emit('input');

  const payload = postedPayload(posted);
  assert.equal(payload.value, '11');
  assert.equal(payload.binding.event, 'input');
  assert.deepEqual(payload.binding.message, {
    fission_browser_range_action: true,
    target_node: '910',
  });
  assert.equal(posted.length, 1);
});

test('native range replacement waits until a drag commits', async () => {
  const control = new MockControl('912', '10');
  control.attributes.delete('data-fission-browser-text-action');
  control.attributes.set('data-fission-browser-range-action', 'true');
  const root = new MockRoot([control]);
  const { bridge } = boundBridge(root, control);

  control.value = '11';
  control.emit('input');
  hooks.applyDomOp(bridge, {
    op: 'replace_children_html_by_semantics',
    semantics: 'mount',
    html: '<p>11</p>',
  });
  hooks.applyDomOp(bridge, {
    op: 'replace_children_html_by_semantics',
    semantics: 'mount',
    html: '<p>12</p>',
  });

  assert.equal(root.innerHTML, '', 'an active range must remain in the live DOM');
  control.emit('change');
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.equal(root.innerHTML, '<p>12</p>', 'only the latest deferred render is committed');
});

test('number input replacement waits until editing commits', async () => {
  const control = new MockControl('913', '370');
  control.selectionStart = null;
  control.selectionEnd = null;
  const root = new MockRoot([control]);
  const { bridge } = boundBridge(root, control);

  control.value = '3700';
  control.emit('input');
  hooks.applyDomOp(bridge, {
    op: 'replace_children_html_by_semantics',
    semantics: 'mount',
    html: '<input type="number" value="3700">',
  });

  assert.equal(root.innerHTML, '', 'a number input without selection APIs must not be rebuilt mid-edit');
  control.emit('blur');
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.equal(root.innerHTML, '<input type="number" value="3700">');
});

// Exercise the real keyed reconciler with a parsed template, including the
// renderer's label and input that intentionally share a data-fission-node.
function quotePanel(type, value, total, showHint = false) {
  function element(nodeName, attrs, ...childNodes) {
    const node = {
      nodeType: 1, nodeName, childNodes,
      get firstChild() { return this.childNodes[0] ?? null; },
      get nextSibling() {
        const siblings = this.parentNode.childNodes;
        return siblings[siblings.indexOf(this) + 1] ?? null;
      },
      get attributes() { return Object.entries(attrs).map(([name, value]) => ({ name, value })); },
      getAttribute(name) { return attrs[name] ?? null; },
      setAttribute(name, value) { attrs[name] = value; },
      hasAttribute(name) { return Object.hasOwn(attrs, name); },
      removeAttribute(name) { delete attrs[name]; },
      matches(selector) {
        return selector === '[data-fission-browser-text-action="true"]' && attrs['data-fission-browser-text-action'] === 'true';
      },
      remove() {
        const siblings = this.parentNode.childNodes;
        siblings.splice(siblings.indexOf(this), 1);
        this.parentNode = null;
      },
      insertBefore() { assert.fail('the retained input and its ancestors must not be detached'); },
    };
    for (const child of childNodes) child.parentNode = node;
    return node;
  }
  const key = { 'data-fission-node': '913' };
  const action = type === 'range' ? 'data-fission-browser-range-action' : 'data-fission-browser-text-action';
  const input = Object.assign(element('INPUT', {
    ...key, type, value, [action]: 'true', 'aria-valuenow': value,
  }), {
    type, value, selectionStart: null, selectionEnd: null, listeners: new Map(),
    addEventListener: MockControl.prototype.addEventListener, emit: MockControl.prototype.emit,
    closest: () => null,
    matches(selector) {
      return selector.includes('input[data-fission-node]') || selector === '[' + action + '="true"]';
    },
    focus() { assert.fail('an active native control should not require refocusing'); },
  });
  const label = element('LABEL', key, input);
  label.focus = () => assert.fail('focus should not be transferred to the label');
  const price = { nodeType: 3, nodeName: '#text', nodeValue: total };
  const output = element('SPAN', { 'data-fission-node': 'total' }, price);
  const hint = element('P', { 'data-fission-node': 'hint' });
  const panel = element('SECTION', { 'data-fission-node': 'panel' }, ...(showHint ? [hint] : []), label, output);
  const root = element('DIV', {}, panel);
  root.controls = [input];
  root.contains = MockRoot.prototype.contains;
  root.querySelectorAll = MockRoot.prototype.querySelectorAll;
  root.querySelector = selector => selector === '[data-fission-node="913"]' ? label : null;
  return { root, input, price };
}

for (const type of ['number', 'range']) {
  test(type + ' edit keeps the native value while reconciling its siblings', async t => {
    const {root, input, price} = quotePanel(type, '3', '€300', true);
    const {bridge} = boundBridge(root, input);
    const focused = document.activeElement;
    document.activeElement = input;
    t.after(() => { document.activeElement = focused; });
    input.value = '10';
    input.emit('input');
    const previous = document.createElement;
    t.after(() => { document.createElement = previous; });
    document.createElement = tag => {
      assert.equal(tag, 'template');
      return {
        set innerHTML(html) {
          this.content = quotePanel(html === 'incompatible' ? 'text' : type, '9', '€900').root;
        },
      };
    };
    const render = html => hooks.applyDomOp(bridge, {
      op: 'replace_children_html_by_semantics', semantics: 'mount', html,
    });
    render('incompatible');
    assert.equal(price.nodeValue, '€300', 'a real input type change must wait');
    assert.equal(bridge.deferredDomReplacements.mount.html, 'incompatible');
    render('compatible');
    assert.equal(price.nodeValue, '€900', 'the total updates before change or blur');
    assert.equal(root.firstChild.firstChild.firstChild, input);
    assert.equal(document.activeElement, input);
    assert.equal(input.value, '10', 'an older response must not overwrite live input');
    assert.equal(input.getAttribute('value'), '3');
    assert.equal(input.getAttribute('aria-valuenow'), '9');
    assert.equal(bridge.deferredDomReplacements.mount, undefined);
    input.emit('change');
    await new Promise(resolve => setTimeout(resolve, 0));
    assert.equal(price.nodeValue, '€900', 'the stale deferred render was discarded');
  });
}

test('native radio dispatches once after the browser updates its checked state', () => {
  const control = new MockControl('911');
  control.attributes.delete('data-fission-browser-text-action');
  control.attributes.set('data-fission-browser-action', 'true');
  control.attributes.set('data-fission-action-id', '73');
  control.attributes.set('data-fission-action-payload', 'dead');
  control.attributes.set('type', 'radio');
  const { posted } = boundBridge(new MockRoot([control]), control);

  let prevented = false;
  control.emit('change', { preventDefault() { prevented = true; } });

  const payload = postedPayload(posted);
  assert.equal(prevented, false);
  assert.equal(payload.binding.event, 'change');
  assert.deepEqual(payload.binding.message, {
    fission_browser_action: true,
    action_id: '73',
    target_node: '911',
    payload_hex: 'dead',
  });
  assert.equal(posted.length, 1);
});

test('IME commit dispatches once and does not swallow the next real edit', () => {
  const control = new MockControl('903');
  const { posted } = boundBridge(new MockRoot([control]), control);

  control.emit('compositionstart');
  control.value = 'に';
  control.selectionStart = 1;
  control.selectionEnd = 1;
  control.emit('input', { isComposing: true });
  assert.equal(posted.length, 0);

  control.emit('compositionend');
  assert.equal(posted.length, 1);
  assert.equal(postedPayload(posted).value, 'に');

  control.emit('input');
  assert.equal(posted.length, 1, 'duplicate post-composition input must be ignored');

  control.value = '日本';
  control.selectionStart = 2;
  control.selectionEnd = 2;
  control.emit('input');
  assert.equal(posted.length, 2, 'next distinct edit must not be swallowed');
  assert.equal(postedPayload(posted, 1).value, '日本');
  assert.equal(postedPayload(posted, 1).caret, 6);
});

test('renderer replacement restores focused text selection by retained node', () => {
  const original = new MockControl('904', 'abcdef');
  original.selectionStart = 2;
  original.selectionEnd = 5;
  original.selectionDirection = 'backward';
  const root = new MockRoot([original]);
  document.activeElement = original;

  const focused = hooks.captureFocusedTextControl(root);
  const replacement = new MockControl('904', 'abcdef');
  root.controls = [replacement];
  hooks.restoreFocusedTextControl(root, focused);

  assert.equal(replacement.focused, true);
  assert.deepEqual(replacement.selectionSet, [2, 5, 'backward']);
});

test('UTF-16 DOM offsets convert to UTF-8 byte offsets', () => {
  assert.equal(hooks.utf8Offset('a😀b', 0), 0);
  assert.equal(hooks.utf8Offset('a😀b', 1), 1);
  assert.equal(hooks.utf8Offset('a😀b', 2), 1);
  assert.equal(hooks.utf8Offset('a😀b', 3), 5);
  assert.equal(hooks.utf8Offset('a😀b', 4), 6);
});

test('clipboard bridge requests complete through the worker event channel', async () => {
  let written = null;
  Object.defineProperty(globalThis, 'navigator', {
    configurable: true,
    value: {
      clipboard: {
        async writeText(value) { written = value; },
        async readText() { return 'copied value'; },
      },
    },
  });
  const posted = [];
  const bridge = {
    kind: 'island',
    id: 'clipboard',
    worker: { postMessage(message) { posted.push(message); } },
  };

  hooks.handleBridgeRequest(bridge, {
    type: 'request',
    request_id: 7,
    kind: 'clipboard_write_text',
    payload: { text: 'new value' },
  });
  await Promise.resolve();
  hooks.handleBridgeRequest(bridge, {
    type: 'request',
    request_id: 8,
    kind: 'clipboard_read_text',
    payload: null,
  });
  await Promise.resolve();

  assert.equal(written, 'new value');
  assert.deepEqual(posted[0], {
    kind: 'event',
    payload: {
      type: 'response',
      request_id: 7,
      ok: true,
      payload: {},
      error: null,
    },
  });
  assert.deepEqual(posted[1].payload, {
    type: 'response',
    request_id: 8,
    ok: true,
    payload: { text: 'copied value' },
    error: null,
  });
});

test('menu keyboard navigation enters, wraps and dismisses the menu', () => {
  const trigger = new MockMenuNode({
    'aria-haspopup': 'menu',
    'aria-controls': 'account-menu',
    'aria-expanded': 'true',
  });
  const menu = new MockMenuNode({ id: 'account-menu', role: 'menu' });
  const first = new MockMenuNode({ role: 'menuitem' });
  const disabled = new MockMenuNode({ role: 'menuitem', 'aria-disabled': 'true' });
  const last = new MockMenuNode({ role: 'menuitem' });
  for (const item of [first, disabled, last]) item.parent = menu;
  menu.children = [first, disabled, last];
  roots.set('account-menu', menu);
  const root = {
    contains(element) { return [trigger, menu, first, disabled, last].includes(element); },
    querySelectorAll(selector) {
      if (selector === '[aria-haspopup="menu"][aria-controls]') return [trigger];
      if (selector === '[role="menu"]') return [menu];
      return [];
    },
  };
  const bridge = {};
  hooks.bindMenuKeyboard(bridge, root);

  trigger.emit('keydown', { key: 'ArrowDown' });
  assert.equal(document.activeElement, first);
  menu.emit('keydown', { key: 'ArrowUp' });
  assert.equal(document.activeElement, last);
  menu.emit('keydown', { key: 'Home' });
  assert.equal(document.activeElement, first);
  menu.emit('keydown', { key: 'Escape' });
  assert.equal(trigger.clicks, 1);
  assert.deepEqual(bridge.pendingMenuFocus, {
    controls: 'account-menu',
    edge: 'first',
    returnToTrigger: true,
  });
});

test('flyout placement follows its anchor and avoids the viewport edge', () => {
  const anchor = {
    getBoundingClientRect() {
      return { left: 900, right: 1000, top: 730, bottom: 770, width: 100, height: 40 };
    },
  };
  const content = {
    getBoundingClientRect() {
      return { left: 0, right: 180, top: 0, bottom: 120, width: 180, height: 120 };
    },
  };
  const attributes = new Map([
    ['data-fission-flyout-anchor', 'anchor'],
    ['data-fission-flyout-content', 'content'],
    ['data-fission-flyout-alignment', 'End'],
    ['data-fission-flyout-placement', 'Auto'],
    ['data-fission-flyout-width', 'Content'],
    ['data-fission-flyout-gap', '4'],
  ]);
  const flyout = {
    style: {},
    getAttribute(name) { return attributes.get(name) ?? ''; },
    getBoundingClientRect: content.getBoundingClientRect,
    querySelector(selector) { return selector.includes('content') ? content : null; },
  };
  const root = {
    querySelector(selector) { return selector.includes('anchor') ? anchor : null; },
  };
  document.documentElement.clientWidth = 1024;
  document.documentElement.clientHeight = 800;

  hooks.positionFlyout(flyout, root);

  assert.equal(flyout.style.position, 'fixed');
  assert.equal(flyout.style.left, '820px');
  assert.equal(flyout.style.top, '606px');
});
