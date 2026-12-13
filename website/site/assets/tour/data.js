// The site selects the locale when it renders the route. Only the two home
// routes have this payload or import these modules.
export const $ = (selector) => document.querySelector(selector);
export const all = (selector) => [...document.querySelectorAll(selector)];
export const { ui, platforms, project, stages, variants, lessons, chapters, instructions } = JSON.parse(
  $('#tour-data').textContent,
);

export const setupCommand =
  'cargo install cargo-fission --version 0.16.0 --locked\nfission init estimate\ncd estimate';

export function encode(text) {
  return String(text).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
}

// Placeholders are named, not positional, since word order changes with
// language. Never interpret inserted text or Rust code as more placeholders.
export function fill(template, fields = {}) {
  const text = Array.isArray(template) ? template.join('') : template;
  return text.replace(/\{\{(\w+)\}\}/g, (_, key) => {
    if (!Object.hasOwn(fields, key)) throw new Error('Missing tour field: ' + key);
    return fields[key];
  });
}
