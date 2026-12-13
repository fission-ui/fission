// Enhance the static Compose tree in place. All navigation, copy and the
// calculator's initial state are already in the document. The other four
// previews use browser-native output, pre, select and dialog controls.
import { downloadZip, targetFiles } from './download.js';
import { $, all, ui, project, variants, platforms, lessons, setupCommand, fill, encode } from './data.js';
import { guideContent, packaging, manifest } from './guide.js';

const stepNames = ['try', 'build', 'test', 'package', 'distribute'];
for (const id of ['invitation', 'buildWhy', 'targetCopy', 'packCopy', 'shipText']) {
  document.getElementById(id).classList.add('copy');
}
for (const lead of all('.fission-site-tour-lead')) {
  const name = lead.dataset.fissionSemantics.split(':')[1];
  lead.dataset.copy = stepNames.indexOf(name);
}
for (const button of all('[data-fission-client-action]')) {
  const [action, value, delta] = button.dataset.fissionClientAction.split(':');
  if (value) button.dataset[action] = value;
  else button.id = action;
  if (delta) button.dataset.delta = delta;
}
$('.fission-site-tour-quote').dataset.panel = 'quote';
$('#caption').before($('#lesson-previews').content);
$('#checkCommand').replaceChildren(
  Object.assign(document.createElement('div'), {
    className: 'codeTitle',
    textContent: $('#checkCommand').textContent,
  }),
  document.createElement('pre'),
);
$('#total').setAttribute('role', 'status');
$('#hint').setAttribute('role', 'status');

// Source, incremental exercises and the editable build preview.
let part = 0,
  practice = { pages: 4, screens: 3 },
  count = 0;
function paintPractice() {
  $('#bp').value = practice.pages;
  $('#bs').value = practice.screens;
  $('.buildTotal').value = money(total(practice));
  all('[data-edit]').forEach((button) => {
    const value = practice[button.dataset.edit] + Number(button.dataset.delta);
    button.disabled = value < 1 || value > 99;
  });
  const start = practice.pages === 4 && practice.screens === 3;
  $('#checkpoint').textContent = start
    ? lessons[part].tip
    : '£600 + ' + practice.pages + ' × £45 + ' + practice.screens + ' × £80 = ' + money(total(practice));
}
function lessonView(index) {
  part = index;
  const item = lessons[part];
  all('[data-build]').forEach((el, i) => el.setAttribute('aria-pressed', String(i === part)));
  $('#buildHeading').textContent = item.title;
  $('#buildWhy').innerHTML = item.why;
  $('#buildTask').innerHTML = fill(item.task, { setupCommand });
  $('#lessonCode').textContent = item.button;
  $('#nextBuild').textContent = item.next;
  $('#previewName').textContent = item.preview;
  $('#counterView').hidden = part !== 0;
  $('#quoteView').hidden = part === 0;
  $('#pageButtons').hidden = part !== 3;
  $('#screenButtons').hidden = part < 2;
  $('#screenButtons [data-delta="-1"]').hidden = part !== 3;
  $('#buildReset').hidden = part !== 3;
  practice = initial();
  paintPractice();
  $('#caption').innerHTML =
    encode(ui.buildPreview) +
    ' · <button class="link" data-guide="download">' +
    encode(ui.downloadProject) +
    '</button>';
}
$('#increment').onclick = () => {
  $('#countLabel').value = ui.count + ' ' + ++count;
};
all('[data-edit]').forEach(
  (el) =>
    (el.onclick = () => {
      practice[el.dataset.edit] += Number(el.dataset.delta);
      paintPractice();
    }),
);
$('#buildReset').onclick = () => {
  practice = initial();
  paintPractice();
};
$('#lessonCode').onclick = () => reader(buildKeys[part]);
$('#nextBuild').onclick = () => navigate(part === 3 ? 2 : 1, part + 1);
all('[data-build]').forEach((el) => (el.onclick = () => navigate(1, Number(el.dataset.build))));

// Target-specific entry points share the calculator's model.
$('#downloadProject').onclick = () => downloadZip(project);
let platform = platforms[0];
let command = 'run';
function renderCommands() {
  const p = platform;
  all('[data-cmd]').forEach((x) => x.setAttribute('aria-pressed', String(x.dataset.cmd === command)));
  $('#cmd').textContent = command === 'run' ? p.run : packaging(p);
}
all('[data-cmd]').forEach(
  (b) =>
    (b.onclick = () => {
      command = b.dataset.cmd;
      renderCommands();
    }),
);
function selectPlatform(p) {
  platform = p;
  $('#targetPick').value = p.id;
  all('.outputs button').forEach((el) => el.setAttribute('aria-pressed', el.dataset.id === p.id));
  renderCommands();
  $('#packageTitle').textContent = p.question;
  $('#targetCopy').textContent = p.copy;
  $('#packCopy').textContent = p.pack;
  $('#openKit').textContent = p.extra ? ui.getCode : ui.setup;
  $('[data-copy="3"] [data-guide="package"]').textContent = p.extra ? ui.projectSetup : ui.setupCommands;
  $('.fission-site-tour-cta [data-go="4"]').textContent = ui.distribute + ' ' + p.label + ' →';
  $('#shipTitle').textContent = p.title;
  $('#shipText').textContent = p.ship;
  $('#targetTitle').textContent = p.label + ' → ' + p.via;
  $('#artifact').textContent = p.name;
  $('#what').textContent = p.verify;
  $('#destination').textContent = p.via;
  $('#deliver').textContent = p.last;
  $('#checkCommand .codeTitle').textContent = ui.builtAt;
  $('#checkCommand pre').textContent = manifest(p);
}
for (const p of platforms) {
  const button = document.createElement('button'),
    type = document.createElement('span');
  button.textContent = p.label;
  button.dataset.id = p.id;
  type.textContent = p.ext;
  button.append(type);
  button.onclick = () => selectPlatform(p);
  $('#targetGrid').append(button);
  $('#targetPick').add(new Option(p.label, p.id));
}
$('#targetPick').onchange = (e) => selectPlatform(platforms.find((p) => p.id === e.target.value));
selectPlatform(platform);

// Try the quote, then run the same assertion against both button behaviours.
const money = (n) => '£' + n.toLocaleString('en-GB');
const total = (q) => 600 + q.pages * 45 + q.screens * 80;
const initial = () => ({ pages: 4, screens: 3 });
const originalInvitation = $('#invitation').innerHTML;
const originalHint = $('#hint').textContent;
function paintQuote() {
  $('#pages').textContent = quote.pages;
  $('#screens').textContent = quote.screens;
  $('#total').textContent = money(total(quote));
  all('[data-count]').forEach((el) => {
    const next = quote[el.dataset.count] + Number(el.dataset.delta);
    el.disabled = next < 1 || next > 99;
  });
  const first = quote.pages === 4 && quote.screens === 3;
  $('#reset').disabled = first;
  $('#hint').textContent = first
    ? originalHint
    : '£600 + ' + quote.pages + ' × £45 + ' + quote.screens + ' × £80';
  if (first) $('#invitation').innerHTML = originalInvitation;
  else
    $('#invitation').textContent =
      quote.pages === 4 && quote.screens === 4
        ? ui.inviteScreen
        : fill(ui.inviteQuote, { total: money(total(quote)) });
}
let quote = initial();
all('[data-count]').forEach(
  (el) =>
    (el.onclick = () => {
      quote[el.dataset.count] += Number(el.dataset.delta);
      paintQuote();
    }),
);
$('#reset').onclick = () => {
  quote = initial();
  paintQuote();
};
let rule = 'screen';
function demonstrate(run) {
  const right = rule === 'screen';
  const after = initial();
  if (run) after[right ? 'screens' : 'pages']++;
  const row = $('#observed');
  row.className = run ? (right ? 'pass' : 'fail') : '';
  $('#observed b').textContent = run ? fill(ui.counts, after) : ui.notRun;
  $('#observed strong').textContent = run ? money(total(after)) : '—';
  $('#verdict').textContent = !run ? ui.beforeTest : right ? ui.correctResult : ui.wrongResult;
  $('#tryTest').textContent = run ? ui.restart : ui.simulate;
  $('#tryTest').onclick = () => demonstrate(!run);
  all('[data-rule]').forEach((el) => el.setAttribute('aria-pressed', String(el.dataset.rule === rule)));
}
all('[data-rule]').forEach(
  (el) =>
    (el.onclick = () => {
      rule = el.dataset.rule;
      demonstrate(false);
    }),
);

// The step-by-step guide, source browser, test captures and package instructions.
const guide = $('#guide'),
  lesson = $('#lesson');
const buildKeys = ['start', 'price', 'button', 'finish'];
const chapters = [...buildKeys, 'test', 'package', 'release'];
async function copySource(button) {
  const pre = button.closest('.listing').querySelector('pre');
  try {
    await navigator.clipboard.writeText(pre.textContent);
    button.textContent = ui.copied;
  } catch {
    const sel = window.getSelection();
    const range = document.createRange();
    range.selectNodeContents(pre);
    sel.removeAllRanges();
    sel.addRange(range);
    button.textContent = ui.manualCopy;
  }
  setTimeout(() => (button.textContent = ui.copy), 2600);
}
function capture(which) {
  const before = which === 'before';
  $('#capture').src = new URL('estimate-' + which + '.png', import.meta.url).href;
  $('#capture').alt = before ? ui.altBefore : ui.altAfter;
  $('#fileCaption').textContent = 'estimate-' + which + '.png · ' + (before ? ui.beforeImage : ui.afterImage);
  all('[data-shot]').forEach((x) => x.setAttribute('aria-pressed', String(x.dataset.shot === which)));
}
let chapter = 'start',
  lastBuild = 'start',
  returnToLesson = null;
function rememberLesson() {
  const which = buildKeys.indexOf(chapter);
  const title = which < 0 ? ui[chapter] : ui.step + ' ' + (which + 1);
  return {
    key: chapter,
    title,
    top: $('.guideBody').scrollTop,
    open: all('#lesson details').map((d) => d.open),
    shot: lesson.querySelector('[data-shot][aria-pressed="true"]')?.dataset.shot,
  };
}
function returnFromSource() {
  const bookmark = returnToLesson;
  if (!bookmark) return reader('test');
  reader(bookmark.key);
  all('#lesson details').forEach((d, i) => (d.open = bookmark.open[i]));
  if (bookmark.shot) capture(bookmark.shot);
  $('.guideBody').scrollTop = bookmark.top;
  $('.guideBody').focus({ preventScroll: true });
}
function reader(key, path = 'src/app.rs', scroll = '', retainFocus = false) {
  if (!guide.open) {
    returnToLesson = null;
    lastBuild = step === 1 ? buildKeys[part] : 'start';
  }
  if (key === 'files' && chapter !== 'files' && guide.open) returnToLesson = rememberLesson();
  if (key !== 'files') returnToLesson = null;
  if (buildKeys.includes(key)) lastBuild = key;
  chapter = key;
  const p = platform;
  $('#guideTitle').textContent = ui.headings[key];
  lesson.innerHTML = guideContent(key, path, p);
  const which = buildKeys.indexOf(key);
  $('#guidePart').textContent = which < 0 ? ui.project : fill(ui.projectPart, { index: which + 1 });
  all('[data-chapter]').forEach((x) =>
    x.setAttribute(
      'aria-pressed',
      String(x.dataset.chapter === (which >= 0 ? 'start' : key === 'download' ? 'files' : key)),
    ),
  );
  $('#guideNext').textContent = returnToLesson
    ? ui.resume + ' ' + returnToLesson.title
    : ui.nextLabels[chapters.indexOf(key)] || (key === 'download' ? ui.seeSource : ui.nextLabels[3]);
  $('#guideBack').hidden = chapters.indexOf(key) < 1;
  $('#guideBack').textContent = ui.back;
  $('#downloadProject').hidden = key !== 'download' && key !== 'files';
  if (key === 'test') capture('before');
  if (!guide.open) guide.showModal();
  $('.guideBody').scrollTop = 0;
  if (scroll) {
    const block = document.getElementById(scroll);
    block.tabIndex = -1;
    block.focus({ preventScroll: true });
    block.scrollIntoView({ block: 'start' });
  } else if (retainFocus) {
    const el = lesson.querySelector('select');
    if (el) el.focus({ preventScroll: true });
  } else $('#guideTitle').focus({ preventScroll: true });
}
document.addEventListener('click', (e) => {
  const b = e.target.closest('button');
  if (!b) return;
  if (b.dataset.kit) downloadZip(targetFiles(b.dataset.kit, variants), 'estimate-' + b.dataset.kit);
  if (b.dataset.guide) reader(b.dataset.guide, b.dataset.file, b.dataset.scroll);
  if (b.dataset.chapter) {
    const key = b.dataset.chapter === 'start' ? lastBuild : b.dataset.chapter;
    if (key === returnToLesson?.key) returnFromSource();
    else if (key !== chapter) reader(key);
  }
  if (b.classList.contains('copySource')) copySource(b);
  if (b.classList.contains('jump')) {
    const block = b.closest('.listing');
    const target = block.querySelector('.added');
    if (target) {
      block.querySelector('pre').focus({ preventScroll: true });
      target.scrollIntoView({ block: 'start', inline: 'nearest', behavior: 'instant' });
    }
  }
  if (b.dataset.shot) capture(b.dataset.shot);
});
lesson.addEventListener('change', (e) => {
  if (e.target.id === 'guidePick') {
    selectPlatform(platforms.find((p) => p.id === e.target.value));
    reader(chapter, undefined, '', true);
  }
  if (e.target.id === 'filePick') reader('files', e.target.value, '', true);
});
$('#guideNext').onclick = () => {
  if (chapter === 'download') return reader('files');
  if (chapter === 'files') return returnFromSource();
  const next = chapters.indexOf(chapter) + 1;
  if (next && next < chapters.length) reader(chapters[next]);
  else closeGuide();
};
$('#guideBack').onclick = () => reader(chapters[chapters.indexOf(chapter) - 1]);
// A dialog's native close event is queued. Return to the lesson immediately
// so a subsequent navigation click cannot be undone by a stale event.
function closeGuide() {
  if (!guide.open) return;
  guide.close();
  const index = chapters.indexOf(returnToLesson?.key || chapter);
  if (index < 0) return;
  const lessonStep = index < 4 ? 1 : index - 2;
  if (lessonStep !== step || (lessonStep === 1 && index !== part))
    navigate(lessonStep, index < 4 ? index : 0);
}
guide.addEventListener('cancel', (event) => {
  event.preventDefault();
  closeGuide();
});
$('.dismiss').onclick = closeGuide;
guide.addEventListener('click', (e) => {
  if (e.target !== guide) return;
  const r = guide.getBoundingClientRect();
  if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom) closeGuide();
});

// The horizontal step controls and the sticky desktop tour have one state.
let step = -1,
  sticky = false,
  distance = 0,
  frame = null;
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
const story = $('#start');
const sequence = [0, 1, 1, 1, 1, 2, 3, 4];
function positionOf(index, unit = 0) {
  return sequence.indexOf(index) + (index === 1 ? unit : 0);
}
function render(index, unit = 0) {
  if (index === step && (index !== 1 || unit === part)) return;
  step = index;
  all('[data-copy]').forEach((x) => (x.hidden = Number(x.dataset.copy) !== step));
  const panel = ['quote', 'build', 'test', 'package', 'distribute'][index];
  all('[data-panel]').forEach((x) => (x.hidden = x.dataset.panel !== panel));
  all('.fission-site-tour-routebar nav button').forEach((el, i) => {
    el.classList.toggle('active', i === step);
    if (i === step) el.setAttribute('aria-current', 'step');
    else el.removeAttribute('aria-current');
  });
  $('#caption').hidden = step >= 3;
  if (step === 0)
    $('#caption').innerHTML =
      encode(ui.caption) + ' <a href="https://jam-data-solutions.com/">JAM Data Solutions ↗</a>';
  if (step === 1) lessonView(unit);
  if (step === 2) {
    rule = 'screen';
    demonstrate(false);
    $('#caption').innerHTML =
      '<button class="link" data-guide="test" data-scroll="captures">' + encode(ui.captures) + '</button>';
  }
  $('#scrollLabel').textContent = step === 4 ? ui.toCases : ui.skip;
}
function syncScroll() {
  frame = null;
  if (!sticky || guide.open) return;
  const n = Math.max(
    0,
    Math.min(sequence.length - 1, Math.floor((-story.getBoundingClientRect().top + 1) / distance + 0.35)),
  );
  render(sequence[n], n - 1);
}
function measure() {
  const retained = positionOf(step, part);
  const wasPinned = sticky && story.getBoundingClientRect().bottom >= innerHeight - 2;
  const wasSticky = sticky;
  sticky = innerWidth > 920 && innerHeight >= (innerWidth <= 1040 ? 800 : 740) && !reduced.matches;
  distance = Math.round(innerHeight * 0.79);
  document.documentElement.style.setProperty('--run', Math.round(distance * (sequence.length - 0.55)) + 'px');
  document.documentElement.classList.toggle('is-sticky', sticky);
  if (sticky && (wasPinned || (!wasSticky && scrollY < 2 && retained > 0))) {
    window.scrollTo(0, retained * distance);
  }
  syncScroll();
}
function navigate(index, unit = 0) {
  if (sticky)
    window.scrollTo({ top: story.offsetTop + positionOf(index, unit) * distance, behavior: 'instant' });
  else window.scrollTo(0, 0);
  render(index, unit);
  const title = $('.fission-site-tour-lead:not([hidden]) :is(h1,h2)');
  title.tabIndex = -1;
  title.focus({ preventScroll: true });
}
all('[data-go]').forEach((el) => (el.onclick = () => navigate(Number(el.dataset.go))));
all('a[href="#start"]').forEach((el) =>
  el.addEventListener('click', () => {
    render(0);
    window.scrollTo(0, 0);
  }),
);
window.addEventListener(
  'scroll',
  () => {
    if (sticky && frame === null) frame = requestAnimationFrame(syncScroll);
  },
  { passive: true },
);
window.addEventListener('resize', measure);
reduced.addEventListener('change', measure);
render(0);
paintQuote();
measure();
