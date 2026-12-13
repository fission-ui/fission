// The instructional copy is authored once per locale. Every listing on
// screen, including the project ZIP, uses the same complete source files.
import {
  ui,
  project,
  stages,
  variants,
  platforms,
  chapters,
  instructions,
  encode,
  fill,
  setupCommand,
} from './data.js';
import { targetFiles } from './download.js';

const appSource = project['src/app.rs'];
const tests = project['tests/quote.rs'];
const sourceNotes = ui.notes;
// Follow the lesson, not the alphabetic order of the JSON serializer.
const fileOrder = [
  'src/app.rs',
  'src/labels.rs',
  'src/lib.rs',
  'src/main.rs',
  'tests/quote.rs',
  'tests/controls.rs',
  'tests/window.rs',
  'Cargo.toml',
  'fission.toml',
  'README.md',
];
const instruction = (key, values) => fill(instructions[key], values);
const prose = (key, values) => fill(chapters[key], values);
const command = (text) => codeBox(text, ui.fromEstimate);
const terminal = (text) => codeBox(text, 'Terminal');
const [install, ...create] = setupCommand.split('\n');

function syntax(src) {
  return src
    .split('\n')
    .map((line) =>
      encode(line).replace(
        /(\/\/.*|#[[][^]*?\]|"[^"]*"|\b(?:pub|use|fn|let|mut|if|else|struct|Self|impl|reduce|for|in|return|mod|while|as|move|true|false)\b|\b\d[\d_.]*)/g,
        (t) => {
          const tag = t.startsWith('//')
            ? 'span class="muted"'
            : t.startsWith('"') || /^\d/.test(t)
              ? 'b'
              : 'i';
          return '<' + tag + '>' + t + '</' + tag.split(' ')[0] + '>';
        },
      ),
    )
    .join('\n');
}
function codeBox(src, label, language = 'sh', mark = '') {
  const annotated = language === 'rust' && mark;
  const lines = src.trimEnd().split('\n');
  const contents =
    language !== 'rust'
      ? encode(src.trimEnd())
      : lines
          .map((line, i) => {
            const changed = annotated && mark(i, lines);
            const spaces = line.length - line.trimStart().length;
            const tag = changed ? 'mark' : 'span';
            const pad = spaces ? '<span class="pad">' + line.slice(0, spaces) + '</span>' : '';
            return (
              '<' +
              tag +
              ' class="sourceLine' +
              (changed ? ' added' : '') +
              '" style="--level:' +
              Math.min(7, spaces / 4) +
              '">' +
              pad +
              syntax(line.slice(spaces)) +
              '</' +
              tag +
              '>'
            );
          })
          .join('\n');
  return (
    '<div class="code listing ' +
    language +
    '"><div class="listingTitle"><span>' +
    encode(label) +
    '</span>' +
    (annotated ? '<button class="jump" type="button">' + ui.changes + '</button>' : '') +
    '<button class="copySource" type="button">' +
    ui.copy +
    '</button></div><pre tabindex="0">' +
    contents +
    '</pre></div>'
  );
}
function options(values, id) {
  return values
    .map(
      ([value, name]) =>
        '<option value="' +
        value +
        '"' +
        (id === value ? ' selected' : '') +
        '>' +
        encode(name) +
        '</option>',
    )
    .join('');
}
function fileSelect(path) {
  return (
    '<label class="picker">' +
    ui.projectFile +
    ' <select id="filePick">' +
    options(
      fileOrder.map((x) => [x, x]),
      path,
    ) +
    '</select></label>' +
    '<p>' +
    sourceNotes[path] +
    '</p>' +
    codeBox(project[path], path, path.endsWith('.rs') ? 'rust' : 'plain')
  );
}
function targetSelect(platform) {
  return (
    '<label class="picker">' +
    ui.target +
    ' <select id="guidePick">' +
    options(
      platforms.map((p) => [p.id, p.label]),
      platform.id,
    ) +
    '</select></label>'
  );
}
function readFile(path, label) {
  return '<button class="link" data-guide="files" data-file="' + path + '">' + (label || path) + '</button>';
}
function completeFile(path, source = project[path], expanded = false) {
  let mark;
  if (path === 'src/app.rs' && source === stages.button) {
    const first = source.split('\n').findIndex((line) => line.trim() === 'Button(');
    const last = source.split('\n').findIndex((line) => line.includes('.semantics_identifier("add-screen")'));
    mark = (i) => i >= first && i <= last;
  }
  if (path === 'src/app.rs' && source === appSource) {
    const lines = source.split('\n');
    const first = lines.findIndex((line) => line.trim().startsWith('Row('));
    const last = lines.findIndex((line) => line.includes('.semantics_identifier("reset")'));
    mark = (i) =>
      i >= first && i <= last && !lines[i].includes('Text(pounds(') && !lines[i].includes('quote.screens');
  }
  return (
    '<details class="fileFold"' +
    (expanded ? ' open' : '') +
    '><summary>' +
    ui.fullFile +
    ' ' +
    encode(path) +
    '</summary>' +
    codeBox(source, path, 'rust', mark) +
    '</details>'
  );
}
function desktopTools() {
  return prose('desktopTools', {
    macCommand: codeBox('xcode-select --install', 'macOS'),
    linuxCommand: codeBox(
      'sudo apt install build-essential pkg-config libwayland-dev libxkbcommon-dev libvulkan-dev',
      ui.debian,
    ),
  });
}
function setupGuide() {
  return prose('setup', {
    versionCommands: terminal('rustc --version\ncargo --version'),
    desktopTools: desktopTools(),
    installCommand: terminal(install),
    projectCommands: terminal(create.join('\n')),
    counterSource: completeFile('src/app.rs', stages.counter, true),
    runCommand: command('cargo run'),
  });
}
function downloadGuide() {
  return prose('download', {
    desktopTools: desktopTools(),
    downloadCommands: terminal('cd estimate\ncargo run'),
  });
}
function firstQuoteGuide() {
  return prose('price', {
    priceSource: completeFile('src/app.rs', stages.price, true),
    labelsSource: completeFile('src/labels.rs'),
    libSource: completeFile('src/lib.rs'),
    runCommand: command('cargo run'),
  });
}
function buttonGuide() {
  return prose('button', {
    buttonSource: completeFile('src/app.rs', stages.button, true),
    runCommand: command('cargo run'),
  });
}
function finishGuide() {
  return prose('finish', {
    finishedSource: completeFile('src/app.rs', appSource, true),
    runCommand: command('cargo run'),
  });
}
function testGuide() {
  return prose('test', {
    addTestCommand: command('cargo add --dev fission-test@0.16.0'),
    testSource: codeBox(tests, 'tests/quote.rs', 'rust'),
    testCommand: command('cargo test --test quote'),
    controlsSource: codeBox(project['tests/controls.rs'], 'tests/controls.rs', 'rust'),
    windowSource: codeBox(project['tests/window.rs'], 'tests/window.rs', 'rust'),
    windowCommands: command(
      'cargo add --dev fission-test-driver@0.16.0\ncargo test --test window -- --ignored',
    ),
  });
}
export function manifest(p) {
  return 'target/fission/release/' + p.id + '/' + p.format + '/artifact-manifest.json';
}
export function packaging(p) {
  return 'fission package --target ' + p.id + ' --format ' + p.format + ' --release';
}
function runCode(target) {
  return codeBox(target.run, instruction('code.run', { targetLabel: target.label }));
}
function targetKit(p) {
  const files = targetFiles(p.id, variants);
  return instruction('targetKit', {
    explanation: instruction('targetExplanation.' + p.id),
    targetId: p.id,
    folder: 'estimate-' + p.id,
    targetLabel: encode(p.label),
    fileListings: Object.entries(files)
      .map(([name, value]) => codeBox(value, name, name.endsWith('.rs') ? 'rust' : 'plain'))
      .join(''),
    installCommand: install,
    setup: encode(p.setup),
    runCode: runCode(p),
    detail: p.detail
      ? instruction('targetDetail', { detailUrl: p.detail, targetLabel: encode(p.label) })
      : '',
    verify: encode(p.verify),
    stop: instruction(p.id === 'terminal' ? 'stopTerminal' : 'stopServer'),
  });
}
function desktopKit(p) {
  const help = 'firstRun.' + p.id;
  return instruction('desktopKit', {
    setupCode: codeBox(install + '\nfission init .', instruction('code.downloadedZip')),
    launcherFile: readFile('src/lib.rs'),
    configFile: readFile('fission.toml'),
    setup: encode(p.setup),
    firstRunHelp: instructions[help] ? instruction(help) : desktopTools(),
    runCode: runCode(p),
    stop: instruction(p.id === 'web' ? 'stopWeb' : 'closeApp'),
  });
}
function packageGuide(p) {
  const guideUrl = 'https://fission.rs/docs/build-and-package/' + (p.guide || p.id) + '-packages/';
  const check = 'fission readiness package --target ' + p.id + ' --format ' + p.format;
  return (
    targetSelect(p) +
    (p.extra ? targetKit(p) : desktopKit(p)) +
    instruction('packageGuide', {
      targetName: encode(p.name),
      prepare: encode(p.prepare),
      guideUrl,
      targetLabel: encode(p.label),
      checkCode: codeBox(check, instruction('code.checkPrerequisites')),
      packageCode: codeBox(packaging(p), instruction('code.createPackage')),
      manifest: manifest(p),
    })
  );
}
function releaseGuide(p) {
  const github = p.provider === 'github-releases';
  const url = 'https://fission.rs/docs/release-and-distribute/' + p.url + '/';
  let destinationCheck = instruction('releaseWeb');
  if (p.provider) {
    const suffix = p.track ? '--track ' + p.track : github ? '--deploy v0.1.0' : '--site production';
    const args = ' --provider ' + p.provider + ' \\\n  --artifact ' + manifest(p) + ' \\\n  ' + suffix;
    destinationCheck = instruction('releaseProvider', {
      readinessCode: codeBox('fission readiness distribute' + args, instruction('code.readiness')),
      publishCode: codeBox('fission publish' + args, instruction('code.publish', { via: p.via })),
    });
  }
  return (
    targetSelect(p) +
    instruction('releaseGuide', {
      targetLabel: encode(p.label),
      manifest: manifest(p),
      via: encode(p.via),
      config: encode(p.config),
      githubHelp: github ? instruction('releaseGithub') : '',
      releaseUrl: url,
      destinationCheck,
      last: encode(p.last),
      verify: encode(p.verify),
    })
  );
}

export function guideContent(key, path, target) {
  const renderers = {
    start: setupGuide,
    price: firstQuoteGuide,
    button: buttonGuide,
    finish: finishGuide,
    download: downloadGuide,
    files: () => fileSelect(path),
    test: testGuide,
    package: () => packageGuide(target),
    release: () => releaseGuide(target),
  };
  return renderers[key]();
}
