// Enhance existing semantic elements without taking ownership of their HTML.
// Delegation also covers controls inserted after the controller mounted.
function bindControllerControls(bridge) {
  const root = bridge.mount;
  const bindings = bridge.islandBindings || [];
  function listen(type, event, handle) {
    const active = bindings.filter(binding => binding.event === event);
    if (!active.length) return;
    root.addEventListener(type, original => {
      if (original.defaultPrevented || original.isComposing || bridge.disposed) return;
      const binding = active.find(binding => {
        const element = islandTarget(bridge, binding.target);
        return element && element.contains(original.target);
      });
      if (!binding) return;
      const fields = handle(original, islandTarget(bridge, binding.target));
      if (fields) sendIslandEvent(bridge, { event, target: binding.target, ...fields });
    }, { capture: true, signal: bridge.listeners.signal });
  }
  listen('click', 'activate', event => {
    if (event.button !== 0 || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
    if (event.target.closest('a[download],a[target]:not([target="_self"]),[disabled]')) return;
    event.preventDefault();
    return {};
  });
  function readControl(event, element) {
    const input = event.target;
    if (!('value' in input) || input.type === 'file') return;
    // A semantic wrapper may surround the actual native control. Don't
    // forward unrelated descendant values from a whole panel or form.
    if (element !== input && element.querySelector('input,textarea,select') !== input) return;
    const fields = { value: String(input.value) };
    if (event.type === 'change') {
      fields.checked = ['checkbox', 'radio'].includes(input.type) ? input.checked : null;
    }
    return fields;
  }
  listen('input', 'input', readControl);
  listen('change', 'change', readControl);
  listen('submit', 'submit', event => {
    const form = event.target;
    if (form.tagName !== 'FORM') return;
    const data = new FormData(form, event.submitter ?? undefined);
    const fields = [];
    for (const [name, value] of data) {
      if (typeof value !== 'string') {
        if (value.name) return;
        continue;
      }
      fields.push([name, value]);
    }
    event.preventDefault();
    return { fields };
  });
}
