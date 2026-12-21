import assert from 'node:assert/strict';
import {policyOf} from '../route-loading/publication-host.mjs';

const source = `type Account = { state: string, subject: string, error: string }
type Outcome = { ok: bool, code: string, message: string, retryable: bool }
type Greeting = { words: string }
component App:
  resource account = exactAccount() as shape Account
  resource hello = greet(account.subject + account.error) as shape Greeting
  resource delayed = slow(hello.words) as shape Greeting
  mutation change as shape Outcome
  mutation saved as shape Greeting
  state presses = 0
  action save:
    presses = presses + 1
    send saved = store(account.subject)
  action verify:
    refresh account
  action leave:
    send change = exactSignOut()
  action enter:
    send change = exactSignIn()
  view:
    column:
      text account.state testId="state"
      text account.subject testId="subject"
      text account.error testId="error"
      button "Check" press=verify testId="check"
      text hello.words testId="hello"
      text delayed.words testId="delayed"
      text (match saved { case some(n) => n.words, case none => "" }) testId="saved"
      text presses.toString() testId="presses"
      button "Save" press=save testId="save"
      text failed(hello).toString() testId="failed"
      button "Sign out" press=leave testId="sign-out"
      button "Sign in" press=enter testId="sign-in"
`;
const app = `export async function greet(subject: string) { return {words: "Hello " + subject} }
export async function store(words: string) { return {words} }
export async function slow(words: string) { return {words: "Delayed " + words} }`;

// Hold the exported functions at the module boundary so replies can arrive in either login.
const module = `
export function create() { return {greet, slow, store}; }
export function store(subject) {
  return new Promise(resolve => replies.set('save ' + subject, resolve));
}
export function greet(subject) {
  calls.push(subject);
  if (subject === 'A') return {words: 'Hello A'};
  if (!subject || refuse) throw Error('greeting failed');
  return new Promise(resolve => replies.set(subject, resolve));
}
export function slow(words) {
  return new Promise(resolve => replies.set(words, resolve));
}`;

// Start a call on the loaded module, then roll back the switch in the same task.
// Its first microtask sees the restored request before the queued session check.
async function refusedSwitch(tab, action, reply) {
  const result = await tab.evaluate(async ([action, reply]) => {
    const get = id => document.querySelector('[data-testid=' + id + ']');
    get(action).click();
    let refused = false;
    Object.defineProperty(get('subject'), 'textContent', {
      configurable: true,
      set() {
        delete this.textContent;
        refused = true;
        throw Error('refuse the switch');
      },
    });
    get('sign-in').click();
    await Promise.resolve();
    return {refused, called: replies.has(reply)};
  }, [action, reply]);
  assert.deepEqual(result, {refused: true, called: false});
}

export function typescriptCases({publishPage, backend, install, openTab, pressed, text, until}) {
  const cases = {};
  for (const mode of ['release', 'development']) {
    let publication, listPublication;
    const open = async (context, violations, refuse) => {
      backend.next = 'B';
      await install(context, 'A');
      const html = await (publication ??= publishPage(mode, source, app));
      const tab = await openTab(context, violations, '/greetings', async page => {
        await page.route('**/greetings', route => route.fulfill({
          headers: {'Content-Type': 'text/html', 'Content-Security-Policy': policyOf(html)}, body: html,
        }));
        await page.route('**/assets/app.*.mjs', route => route.fulfill({contentType: 'text/javascript', body: module}));
        await page.addInitScript(fail => {
          window.refuse = fail;
          window.calls = [];
          window.replies = new Map();
        }, refuse);
      });
      await tab.waitForFunction(() => replies.has('Hello A'));
      assert.equal(await text(tab, 'hello'), 'Hello A');
      return tab;
    };

    cases[`${mode} refuses default TypeScript sends before confirmation and during a switch`] = async (context, violations) => {
      const html = await (publication ??= publishPage(mode, source, app));
      await install(context, 'A');
      backend.next = 'B';
      const first = Promise.withResolvers(), change = Promise.withResolvers();
      const tab = await openTab(context, violations, '/save', async page => {
        await page.route('**/save', route => route.fulfill({
          headers: {'Content-Type': 'text/html', 'Content-Security-Policy': policyOf(html)}, body: html,
        }));
        await page.route('**/auth/session', async route => { await first.promise; await route.continue(); });
        await page.route('**/auth/sign-in', async route => { await change.promise; await route.continue(); });
        await page.route('**/assets/app.*.mjs', route => route.fulfill({
          contentType: 'text/javascript', body: `
          export function create() { return {greet, slow, store}; }
          export function greet(words) { return {words}; }
          export function slow(words) { return {words}; }
          export function store(words) { saves.push(words); return {words}; }`,
        }));
        await page.addInitScript(() => { window.saves = []; });
      });
      const check = async (hold, subject) => {
        await pressed(tab, 'save');
        const presses = await text(tab, 'presses');
        hold.resolve();
        assert.equal(presses, '0');
        await until(tab, subject, 'hello');
        await pressed(tab, 'save');
        await until(tab, subject, 'saved');
      };
      await check(first, 'A');
      await pressed(tab, 'sign-in');
      await until(tab, 'signed-out');
      await check(change, 'B');
      assert.deepEqual(await tab.evaluate(() => saves), ['A', 'B']);
    };

    const openLists = async (context, violations) => {
      const lists = `type Account = { state: string, subject: string, error: string }
type Outcome = { ok: bool, code: string, message: string, retryable: bool }
component App:
  resource account = exactAccount() as shape Account
  state ids = ["a", "b"]
  resource answers = read(id) for id in ids as shape string
  resource feed = load(cursor ?? "")
    pages cursor: string
    next page => some(page)
    limit 2
    as shape string
  mutation change as shape Outcome
  action enter:
    send change = exactSignIn()
  action next:
    more feed
  view:
    column:
      text account.subject testId="subject"
      text answers.join(",") testId="answers"
      text feed.join(",") testId="feed"
      button "More" press=next testId="more"
      button "Sign in" press=enter testId="sign-in"
`;
      const functions = `export async function read(id: string) { return id }
export async function load(cursor: string) { return cursor + "1" }`;
      const html = await (listPublication ??= publishPage(mode, lists, functions, 'lists'));
      await install(context, 'A');
      backend.next = 'B';
      const tab = await openTab(context, violations, '/lists', async page => {
        await page.route('**/lists', route => route.fulfill({
          headers: {'Content-Type': 'text/html', 'Content-Security-Policy': policyOf(html)}, body: html,
        }));
        await page.route('**/assets/app.*.mjs', route => route.fulfill({
          contentType: 'text/javascript', body: `
          export function create() { return {read, load}; }
          const who = () => document.querySelector('[data-testid=subject]').textContent;
          function wait(key) { return new Promise(resolve => replies.set(who() + key, resolve)); }
          export function read(id) { return wait(id); }
          export function load(cursor) { return cursor ? wait('tail') : who() + '1'; }`,
        }));
        await page.addInitScript(() => { window.replies = new Map(); });
      });
      await until(tab, 'A1', 'feed');
      return tab;
    };

    cases[`${mode} skips a paginated TypeScript call restored by rollback`] = async (context, violations) => {
      const tab = await openLists(context, violations);
      await refusedSwitch(tab, 'more', 'Atail');
    };

    cases[`${mode} drops late keyed and paginated TypeScript replies`] = async (context, violations) => {
      const tab = await openLists(context, violations);
      await pressed(tab, 'more');
      await tab.waitForFunction(() => replies.has('Atail'));
      await pressed(tab, 'sign-in');
      await until(tab, 'B1', 'feed');
      await pressed(tab, 'more');
      await tab.waitForFunction(() => replies.has('Btail'));
      const answer = subject => tab.evaluate(async s => {
        for (const k of ['a', 'b', 'tail']) replies.get(s + k)(s + k);
        await new Promise(requestAnimationFrame);
      }, subject);
      await answer('A');
      assert.equal(await text(tab, 'feed'), 'B1');
      assert.doesNotMatch(await text(tab, 'answers'), /A/);
      await answer('B');
      await until(tab, 'Ba,Bb', 'answers');
      await until(tab, 'B1,Btail', 'feed');
    };

    cases[`${mode} defers loaded TypeScript calls until confirmation commits`] = async (context, violations) => {
      const tab = await open(context, violations, false);
      // Keep the same session so its module is already loaded. Only the checked arguments change.
      await tab.route('**/auth/session', async route => {
        const response = await route.fetch();
        await route.fulfill({response, json: {...await response.json(), error: '!'}});
      });
      await tab.evaluate(() => {
        Object.defineProperty(document.querySelector('[data-testid=error]'), 'textContent', {
          configurable: true,
          set(value) {
            if (!value) return;
            delete this.textContent;
            window.atRefusal = [...calls];
            throw Error('refuse the confirmation view');
          },
        });
      });
      await pressed(tab, 'check');
      await tab.waitForFunction(() => window.atRefusal && calls.includes('A!'));
      assert.deepEqual(await tab.evaluate(() => [atRefusal, calls]), [['A'], ['A', 'A!']]);
    };

    cases[`${mode} holds TypeScript reads when confirmation fails`] = async (context, violations) => {
      const tab = await open(context, violations, false);
      await tab.route('**/auth/session', route => route.fulfill({json: {state: 'signed-out', subject: '', error: ''}}));
      await pressed(tab, 'sign-out');
      await until(tab, 'error');
      assert.equal(await text(tab, 'hello'), '');
      assert.deepEqual(await tab.evaluate(() => calls), ['A']);
    };

    cases[`${mode} skips a default TypeScript send restored by rollback`] = async (context, violations) => {
      const tab = await open(context, violations, false);
      await refusedSwitch(tab, 'save', 'save A');
    };

    cases[`${mode} rejects TypeScript read and send replies even if rollback restores their requests`] = async (context, violations) => {
      const tab = await open(context, violations, false);
      await pressed(tab, 'save');
      await tab.waitForFunction(() => replies.has('save A'));
      const outcome = await tab.evaluate(async () => {
        const get = id => document.querySelector('[data-testid=' + id + ']');
        const seen = [];
        let refused = false;
        Object.defineProperty(get('subject'), 'textContent', {
          configurable: true,
          set() {
            delete this.textContent;
            refused = true;
            throw Error('refuse the sign-out view');
          },
        });
        for (const id of ['delayed', 'saved']) {
          Object.defineProperty(get(id), 'textContent', {set(value) { seen.push(value); }});
        }
        // Both replies run after rollback and before the queued session check.
        replies.get('save A')({words: 'Saved A'});
        replies.get('Hello A')({words: 'Delayed Hello A'});
        get('sign-out').click();
        await new Promise(requestAnimationFrame);
        return {refused, seen};
      });
      assert.equal(outcome.refused, true);
      assert.deepEqual(outcome.seen.filter(Boolean), []);
    };

    cases[`${mode} clears TypeScript answers when later greetings throw`] = async (context, violations) => {
      const tab = await open(context, violations, true);
      await pressed(tab, 'sign-out');
      await until(tab, 'true', 'failed');
      const signedOut = await text(tab, 'hello');
      await pressed(tab, 'sign-in');
      await until(tab, 'B', 'subject');
      await until(tab, 'true', 'failed');
      assert.deepEqual([signedOut, await text(tab, 'hello')], ['', '']);
      assert.deepEqual(await tab.evaluate(() => calls), ['A', '', 'B']);
    };

    cases[`${mode} drops a late TypeScript reply and accepts the new login's reply`] = async (context, violations) => {
      const tab = await open(context, violations, false);
      await pressed(tab, 'sign-out');
      await until(tab, 'true', 'failed');
      await pressed(tab, 'sign-in');
      await until(tab, 'B', 'subject');
      await tab.waitForFunction(() => replies.has('B'));
      const answer = (key, words) => tab.evaluate(async ([key, words]) => {
        replies.get(key)({words});
        await new Promise(requestAnimationFrame);
      }, [key, words]);
      await answer('Hello A', 'Delayed Hello A');
      assert.equal(await text(tab, 'delayed'), '');
      await answer('B', 'Hello B');
      await answer('Hello B', 'Delayed Hello B');
      await until(tab, 'Delayed Hello B', 'delayed');
      assert.deepEqual(await tab.evaluate(() => calls), ['A', '', 'B']);
    };
  }
  return cases;
}
