import assert from 'node:assert/strict';
import {mkdirSync, writeFileSync} from 'node:fs';
import {dirname, join} from 'node:path';
import clipboard from '../../../modules/registry/declarations/clipboard.json' with {type: 'json'};
import device from '../../../modules/registry/declarations/device.json' with {type: 'json'};

// These pages share the fixture's account runtime. READING only reads the session.
// LEAVING can sign out without a reader. The harness also serves the fixture under another issuer.
export const READING = `type Account = { state: string, subject: string, error: string }
component Reader:
  resource account = exactAccount() as shape Account
  view:
    column:
      text account.state testId="state"
      text account.subject testId="subject"
`;
// Large enough for lazy activation and the release build's queue-free sends.
// Even a page without a session reader must check before the first press.
export const LEAVING = `routes nav:
  home "/" render=build
  leaving "/leaving" render=build
type AuthOutcome = { ok: bool, code: string, message: string, retryable: bool }
component Leaver:
  mutation signOutAttempt as shape AuthOutcome
  action signOut:
    send signOutAttempt = exactSignOut()
  view:
    column:
      button "Sign out" press=signOut testId="sign-out"
${'      text "Row"\n'.repeat(48)}`;

// Publish the fixture and save its envelope beside the site. Match the declared sources
// to the server origin so the browser sends the session cookie with their requests.
function build({root, work, publisher, origin}, name, source, manifest, development, files = {}) {
  const app = join(work, name + '-app');
  mkdirSync(app);
  if (typeof files === 'string') files = {'app.ts': files};
  for (const [path, contents] of Object.entries(files)) {
    mkdirSync(dirname(join(app, path)), {recursive: true});
    writeFileSync(join(app, path), contents);
  }
  writeFileSync(join(app, 'app.contract'), source.replaceAll('http://127.0.0.1:8787', origin));
  writeFileSync(join(app, 'app.json'), JSON.stringify(manifest));
  const out = join(work, name);
  const args = [publisher, '--static-web', 'build', app, '--out', out, '--json'];
  if (development) args.push('--dev');
  return {run: Bun.spawnSync(args, {cwd: root}), out};
}

export function publishFixture(...args) {
  const {run, out} = build(...args);
  assert.equal(run.exitCode, 0, run.stdout.toString() + run.stderr.toString());
  writeFileSync(out + '.json', run.stdout);
  return out;
}

// A provider, its callbacks and its mounted views have document lifetimes.
export function accountRefusals(test, tools, manifest) {
  const local = {packages: ['local/one']};
  const provider = {
    'modules/one/module.contract': 'module:\n  async read(label: string) -> string\n',
    'modules/one/web/index.mjs': 'let seen = ""; export async function read({label}) { return seen += label }',
  };
  const read = READING.replace('  view:', '  resource hello = greet(account.subject) as shape string\n  view:') +
    '      text hello\n';
  const send = call => READING.replace('  view:', `  mutation got as shape string
  action ask:
    send got = ${call}
  view:`) + '      button "Ask" press=ask\n';
  const view = {
    'modules/web/index.mjs': `let seen = ""
export function implementation() { return {greet(s) { return seen += s }} }
export function create(tag, el) { el.textContent = seen }`,
  };
  const game = `type Label = { text: string }
` + READING.replace('  view:', `  resource hud = exactSurface("world") as shape Label
  action post:
    sendGameMessage("world", "label", account.subject)
  view:`) + `      text hud.text
      canvas surface=world(seed=7) width=180 height=120 aria-label="Preview":
        button "Post" press=post
`;
  const cases = [
    ['promise-send', send('then(account.subject)'), {modules: ['app-sources']},
      {'modules/web/index.mjs': 'export async function then() { return (await fetch("/whoami")).text() }'}, 'then', 'app-sources'],
    ['cleanup-send', send('destroy(account.subject)'),
      {modules: ['app-sources']}, {'modules/web/index.mjs':
        'export function implementation() { return {async destroy() { return (await fetch("/whoami")).text() }} }'}, 'destroy', 'app-sources'],
    ['cleanup-read', read.replace('greet(', 'dispose('), {modules: ['app-sources']},
      {'modules/web/index.mjs': 'export function implementation() { return {dispose(label) { return label }} }'}, 'dispose', 'app-sources'],
    ['game', game, {web_worlds: {world: {dir: 'preview'}}}, {
      'preview/bridge.json': JSON.stringify({files: ['bridge.json', 'embed.mjs'], messagesIn: {label: 'Str'}}),
      'preview/embed.mjs': `export function mount(canvas, options) {
        let n = 0
        return {ready: Promise.resolve(true), send(topic, text) { options.onRecord({text}, ++n) }, close() {}}
      }`,
    }, 'world'],
    ['clipboard', 'app Reader uses [clipboard]\n' +
      READING.replace('  view:', '  action copy:\n    copyText(account.subject)\n  view:') +
      '      button "Copy" press=copy\n', {grants: ['clipboard.write']}, {}, clipboard.name, 'clipboard.write'],
    ['view', read + '      demo-map city=account.subject width=240 height=120\n',
      {modules: ['demo-map', 'app-sources']}, view, 'demo-map'],
    ['static-view', READING + '      demo-map city="sf" width=240 height=120\n',
      {modules: ['demo-map']}, view, 'demo-map'],
    ['local-import', read, local, {...provider,
      'app.ts': 'import {read} from "local/one"\nexport async function greet(label: string) { return await read({label}) }'}, 'local/one'],
    ['local-send', 'use read from "local/one"\n' + send('read(label=account.subject)'), local, provider, 'local/one'],
    ['local-resource', 'use read from "local/one"\n' + read.replace('greet(account.subject)', 'read()'),
      local, {'modules/one/module.contract': 'module:\n  value read: string\n', 'modules/one/web/index.mjs': 'export const read = "value"'}, 'local/one'],
    ['device', `use getInfo, DeviceInfo from "${device.name}"\n` +
      READING.replace('  view:', '  mutation info as shape DeviceInfo\n  action ask:\n    send info = getInfo()\n  view:') +
      '      button "Ask" press=ask\n', {packages: [device.name]}, {}, device.name],
  ];
  for (const [name, source, extra, files, target, declaration = target] of cases) {
    test(`account pages refuse ${name} before loading a provider`, () => {
      for (const dev of [false, true]) {
        const {run} = build(tools(), name + dev, source, {...manifest, ...extra}, dev, files);
        assert.notEqual(run.exitCode, 0, name);
        const [finding] = JSON.parse(run.stdout).findings;
        assert.match(finding.message, /not supported beside account operations/);
        assert.ok(finding.message.includes(target));
        const {file, start, end} = finding.range;
        const input = file.endsWith('app.contract') ? source : JSON.stringify({...manifest, ...extra});
        assert.ok(input.slice(start, end).includes(declaration), JSON.stringify(finding));
      }
    }, 30000);
  }
}
