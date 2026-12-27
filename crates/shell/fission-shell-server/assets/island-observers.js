// Included in the same private scope as server-runtime.js. Observe the actual
// retained element, not just its name: a conditional branch may replace it.
function refreshIslandObservers(bridge) {
  if (!bridge.islandBindings) return;
  const active = bridge.observedTargets ??= new Map();
  for (const binding of bridge.islandBindings) {
    const { event, target } = binding;
    if (!['resize', 'intersection', 'scroll', 'connectivity'].includes(event)) continue;
    const key = event + ':' + (target || '');
    const element = event === 'connectivity' ? window : islandTarget(bridge, target);
    const previous = active.get(key);
    if (previous?.element === element) continue;
    if (previous) {
      active.delete(key);
      previous.stop();
    }
    if (!element) continue;
    const subscription = { element, stop() {} };
    active.set(key, subscription);
    const emit = fields => {
      if (active.get(key) !== subscription || bridge.disposed || !bridge.mount.isConnected) return;
      sendIslandEvent(bridge, { event, target, ...fields });
    };
    if (event === 'resize' && typeof ResizeObserver === 'function') {
      const observer = new ResizeObserver(entries => {
        const { width, height } = entries[entries.length - 1].contentRect;
        emit({ width, height });
      });
      observer.observe(element);
      subscription.stop = () => observer.disconnect();
    } else if (event === 'intersection' && typeof IntersectionObserver === 'function') {
      const observer = new IntersectionObserver(entries => {
        const last = entries[entries.length - 1];
        emit({ intersecting: last.isIntersecting, ratio: last.intersectionRatio });
      });
      observer.observe(element);
      subscription.stop = () => observer.disconnect();
    } else if (event === 'scroll') {
      let frame = null;
      const scroll = () => {
        if (frame !== null) return;
        frame = requestAnimationFrame(() => {
          frame = null;
          emit({ left: element.scrollLeft, top: element.scrollTop });
        });
      };
      element.addEventListener('scroll', scroll, { passive: true });
      subscription.stop = () => {
        if (frame !== null) cancelAnimationFrame(frame);
        element.removeEventListener('scroll', scroll);
      };
    } else if (event === 'connectivity') {
      const report = () => emit({ online: navigator.onLine });
      window.addEventListener('online', report);
      window.addEventListener('offline', report);
      queueMicrotask(report);
      subscription.stop = () => {
        window.removeEventListener('online', report);
        window.removeEventListener('offline', report);
      };
    }
  }
}

function disposeIslandObservers(bridge) {
  if (!bridge.observedTargets) return;
  for (const subscription of bridge.observedTargets.values()) subscription.stop();
  bridge.observedTargets.clear();
}
