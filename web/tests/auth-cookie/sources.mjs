import assert from 'node:assert/strict';
import {policyOf} from '../route-loading/publication-host.mjs';

const source = `type Account = { state: string, subject: string, error: string }
type Outcome = { ok: bool, code: string, message: string, retryable: bool }
type Greeting = { words: string }
component App:
  resource account = exactAccount() as shape Account
  resource hello = greet(account.subject) as shape string else empty()
  resource recent = last(account.state) as shape string else empty()
  resource files = historyOf(account.subject) as shape string else empty()
  mutation change as shape Outcome
  mutation saved as shape Greeting
  action leave:
    send change = exactSignOut()
  action enter:
    send change = exactSignIn()
  action save:
    send saved = store("draft")
  view:
    column:
      text account.state testId="state"
      text account.subject testId="subject"
      text hello testId="hello"
      text recent testId="recent"
      text files testId="files"
      text (match saved { case some(n) => n.words, case none => "empty" }) testId="saved"
      text pending(saved).toString() testId="pending"
      button "Sign out" press=leave testId="sign-out"
      button "Sign in" press=enter testId="sign-in"
      button "Save" press=save testId="save"
`;

const app = `let seen = ""
export async function greet(subject: string) {
  if (subject) seen += subject + ";"
  return "Hello " + subject
}
export async function last(state: string) {
  return "seen: " + seen
}
export async function historyOf(subject: string) {
  const { fs } = import.meta.storage
  // Keep a handle so the test can call it after its original login ends.
  Object.assign(window, {currentFiles: fs})
  if (!subject) return "public"
  const path = fs.directories.data + "/seen"
  await fs.appendFile(path, new TextEncoder().encode(subject))
  return "files: " + new TextDecoder().decode(await fs.readFile(path))
}
export async function store(words: string) {
  const r = await fetch("/whoami")
  return {words: words + " of " + await r.text()}
}`;

const graphSource = `type Account = { state: string, subject: string, error: string }
type Outcome = { ok: bool, code: string, message: string, retryable: bool }
component App:
  resource account = exactAccount() as shape Account
  resource names = remember(account.subject) as shape string
  mutation change as shape Outcome
  action enter:
    send change = exactSignIn()
  view:
    column:
      text account.subject testId="subject"
      text names testId="history"
      button "Sign in" press=enter testId="sign-in"
`;
const drafts = `type Outcome = { ok: bool, code: string, message: string, retryable: bool }
type Account = { state: string, subject: string, error: string }
component App:
  resource account = exactAccount() as shape Account
  state draft = "" persist
  resource copy = remember(draft) as shape string
  mutation change as shape Outcome
  action leave:
    send change = exactSignOut()
  action save:
    draft = account.subject
  view:
    column:
      text account.subject testId="subject"
      text copy testId="draft"
      text account.state testId="state"
      button "Sign out" press=leave testId="sign-out"
      button "Save" press=save testId="save"
`;
const standalone = `type Account = { state: string, subject: string, error: string }
type Outcome = { ok: bool, code: string, message: string, retryable: bool }
component App:
  resource account = exactAccount() as shape Account
  state draft = "blank" persist
  state other = "initial" persist
  mutation change as shape Outcome
  action save:
    draft = "note of " + account.subject
    other = "tab of " + account.subject
  action leave:
    send change = exactSignOut()
  action enter:
    send change = exactSignIn()
  view:
    column:
      text account.state testId="state"
      text account.subject testId="subject"
      text draft testId="draft"
      text other testId="other"
      button "Save" press=save testId="save"
      button "Sign out" press=leave testId="sign-out"
      button "Sign in" press=enter testId="sign-in"
`;
const graphs = {
  pure: {
    'app.ts': `import { add } from './names'
export function remember(subject: string) { return add(subject) }`,
    'names.ts': `export function add(subject: string): string {
  const keep = add as any
  keep.seen = (keep.seen || "") + subject
  return keep.seen
}`,
  },
  lazy: {
    'app.ts': `export async function remember(subject: string) {
  const { add } = await import('./names.ts')
  return add(subject)
}`,
    'names.ts': `let seen = ""
export function add(subject: string) { return seen += subject }`,
  },
  explicit: {
    'modules/web/index.mjs': `import { add } from './names.mjs'
export function implementation() { return {remember: add} }`,
    'modules/web/names.mjs': `let seen = ""
export function add(subject) { return seen += subject }`,
  },
};

export function sourceCases({site, channel, backend, install, openTab, pressed, text, until, held}) {
  const cases = {};
  for (const mode of ['release', 'development']) {
    const sites = new Map();
    const open = async (context, violations, before = () => {}, name = 'trusted', contract = source, files = app) => {
      backend.next = 'B';
      await install(context, 'A');
      if (!sites.has(name)) sites.set(name, site(mode, name, contract, files));
      const publication = sites.get(name);
      const html = (await publication('/')).found.body.toString();
      return openTab(context, violations, '/trusted', async page => {
        await page.route('**/trusted', route => route.fulfill({
          headers: {'Content-Type': 'text/html', 'Content-Security-Policy': policyOf(html)}, body: html,
        }));
        await page.route('**/*.mjs', async route => {
          const {found} = await publication(new URL(route.request().url()).pathname);
          await route.fulfill({contentType: 'text/javascript', body: found.body});
        });
        await before(page);
      });
    };

    cases[`${mode} partitions drafts without TypeScript and closes storage at sign-out`] = async (context, violations) => {
      const tab = await open(context, violations, page => page.addInitScript(() => {
        sessionStorage.setItem('old-draft', JSON.stringify('unowned'));
      }), 'standalone', standalone, {});
      await until(tab, 'A', 'subject');
      assert.equal(await text(tab, 'other'), 'initial');
      await pressed(tab, 'save');
      await until(tab, 'note of A', 'draft');
      await install(context, 'B');
      await tab.reload();
      await until(tab, 'B', 'subject');
      assert.equal(await text(tab, 'draft'), 'blank');
      assert.equal(await text(tab, 'other'), 'initial');
      await pressed(tab, 'save');
      await until(tab, 'note of B', 'draft');
      // The fence also paints signed-out. Wait for the committed session notice.
      await tab.evaluate(name => {
        const peer = new BroadcastChannel(name);
        peer.onmessage = ({data}) => {
          if (data.sure && data.subject === '') {
            window.visitor = true;
            peer.close();
          }
        };
      }, channel);
      await pressed(tab, 'sign-out');
      await tab.waitForFunction(() => window.visitor);
      await until(tab, 'signed-out');
      await pressed(tab, 'save');
      await until(tab, 'note of ', 'draft');
      await pressed(tab, 'sign-in');
      await until(tab, 'B', 'subject');
      assert.equal(await text(tab, 'draft'), 'note of B');
      assert.equal(await text(tab, 'other'), 'tab of B');
      await install(context, 'A');
      await tab.reload();
      await until(tab, 'A', 'subject');
      assert.equal(await text(tab, 'draft'), 'note of A');
      assert.equal(await text(tab, 'other'), 'tab of A');
    };

    cases[`${mode} partitions persisted TypeScript arguments`] = async (context, violations) => {
      const tab = await open(context, violations, undefined, 'drafts', drafts,
        'export function remember(value: string) { return "draft: " + value }');
      await until(tab, 'A', 'subject');
      await pressed(tab, 'save');
      await until(tab, 'draft: A', 'draft');
      await install(context, 'B');
      await tab.reload();
      await until(tab, 'B', 'subject');
      await tab.waitForFunction(() => document.querySelector('[data-testid=draft]').textContent);
      assert.equal(await text(tab, 'draft'), 'draft: ');
      await pressed(tab, 'save');
      await until(tab, 'draft: B', 'draft');
      await pressed(tab, 'sign-out');
      await until(tab, 'signed-out');
      await until(tab, 'draft: ', 'draft');
      await install(context, 'B');
      await tab.reload();
      await until(tab, 'B', 'subject');
      await tab.waitForFunction(() => document.querySelector('[data-testid=draft]').textContent);
      assert.equal(await text(tab, 'draft'), 'draft: B');
      await install(context, 'A');
      await tab.reload();
      await until(tab, 'draft: A', 'draft');
    };

    for (const [name, files] of Object.entries(graphs)) {
      cases[`${mode} renews TypeScript helpers in the ${name} module graph`] = async (context, violations) => {
        const tab = await open(context, violations, undefined, name, graphSource, files);
        await until(tab, 'A', 'history');
        await pressed(tab, 'sign-in');
        await until(tab, 'B', 'subject');
        await tab.waitForFunction(() => document.querySelector('[data-testid=history]').textContent.endsWith('B'));
        assert.equal(await text(tab, 'history'), 'B');
      };
    }

    cases[`${mode} renews TypeScript module state at each fence`] = async (context, violations) => {
      const tab = await open(context, violations);
      await until(tab, 'seen: A;', 'recent');
      await pressed(tab, 'sign-out');
      await until(tab, 'public', 'files');
      const visitor = await text(tab, 'recent');
      await pressed(tab, 'sign-in');
      await until(tab, 'Hello B', 'hello');
      assert.deepEqual([visitor, await text(tab, 'recent')], ['seen: ', 'seen: B;']);
    };

    cases[`${mode} revokes TypeScript file handles and denies signed-out access`] = async (context, violations) => {
      const tab = await open(context, violations);
      await until(tab, 'files: A', 'files');
      const files = () => tab.evaluateHandle(() => window.currentFiles);
      const old = await files();
      await pressed(tab, 'sign-out');
      await until(tab, 'public', 'files');
      const denied = handle => handle.evaluate(async fs => {
        const dir = fs.directories.data;
        const operations = [fs.readdir(dir), fs.readFile(dir + '/seen'), fs.appendFile(dir + '/seen', new Uint8Array([88]))];
        return (await Promise.allSettled(operations)).map(r => r.status);
      });
      const visitor = await denied(await files());
      await pressed(tab, 'sign-in');
      await until(tab, 'Hello B', 'hello');
      const retired = await denied(old);
      assert.deepEqual([...visitor, ...retired], Array(6).fill('rejected'));
      await until(tab, 'files: B', 'files');
    };

    cases[`${mode} partitions TypeScript files across reloads`] = async (context, violations) => {
      const tab = await open(context, violations);
      await until(tab, 'files: A', 'files');
      await install(context, 'B');
      await tab.reload();
      await until(tab, 'Hello B', 'hello');
      await tab.waitForFunction(() => document.querySelector('[data-testid=files]').textContent);
      assert.equal(await text(tab, 'files'), 'files: B');
      await tab.reload();
      await until(tab, 'files: BB', 'files');
      await install(context, 'A');
      await tab.reload();
      await until(tab, 'files: AA', 'files');
    };

    cases[`${mode} never calls a TypeScript send named destroy on sign-out`] = async (context, violations) => {
      const tab = await open(context, violations, undefined, 'named', source.replace('store(', 'destroy('),
        app.replace('store(', 'destroy('));
      await until(tab, 'Hello A', 'hello');
      await pressed(tab, 'save');
      await until(tab, 'draft of A', 'saved');
      await pressed(tab, 'sign-out');
      await until(tab, 'public', 'files');
      assert.equal(backend.askedSince(0, '/whoami').length, 1);
    };

    for (const first of [false, true]) {
      const step = first ? 'before confirmation' : 'during sign-in';
      cases[`${mode} refuses TypeScript sends ${step}`] = async (context, violations) => {
        const hold = held(), started = held();
        const tab = await open(context, violations, page =>
          page.route(first ? '**/auth/session' : '**/auth/sign-in', async route => {
            started.release();
            await hold.promise;
            await route.continue();
          }));
        if (!first) {
          await until(tab, 'Hello A', 'hello');
          await pressed(tab, 'sign-in');
        }
        await started.promise;
        await pressed(tab, 'save');
        await until(tab, 'false', 'pending');
        const during = await text(tab, 'saved');
        hold.release();
        const subject = first ? 'A' : 'B';
        await until(tab, 'Hello ' + subject, 'hello');
        const requests = backend.askedSince(0, '/whoami').map(r => r.subject);
        assert.deepEqual([requests, during, await text(tab, 'saved')], [[], 'empty', 'empty']);
        await pressed(tab, 'save');
        await until(tab, 'draft of ' + subject, 'saved');
        await pressed(tab, 'sign-out');
        await until(tab, 'public', 'files');
        assert.equal(await text(tab, 'saved'), 'empty');
      };
    }
  }
  return cases;
}
