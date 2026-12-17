import assert from 'node:assert/strict';
import { build } from 'esbuild';
import { chromium } from 'playwright-core';
import { testInteractions } from './interactions.browser.mjs';
import { testLayout } from './layout.browser.mjs';
import { testScopeIsolation } from './scope.browser.mjs';

// test the actual wire bytes and player in a page without a server or a live dsn.
const bundle = await build({
  stdin: {
    contents: `
      import { createReporter } from '../modules/reporter/web/index.mjs';
      import { maskedLayout } from '../report.ts';
      import { Replayer } from '@sentry/rrweb';
      Object.assign(window, { createReporter, maskedLayout, Replayer });
    `,
    resolveDir: import.meta.dir,
  },
  write: false, bundle: true, platform: 'browser', minify: true,
});

const browser = await chromium.launch();
try {
  await testScopeIsolation(browser, bundle.outputFiles[0].text);
  await testLayout(browser, bundle.outputFiles[0].text);
  await testInteractions(browser, bundle.outputFiles[0].text);
  for (const session of [false, true]) {
    const page = await browser.newPage();
    const failures = [];
    page.on('pageerror', error => failures.push(error.message));
    await page.route('**/*', route => route.abort());
    await page.setContent(`
      <main><section data-testid="sentry-replay">
        <button>Pay</button><input value="private input">
      </section></main>
      <aside><button style="background:rgb(11,37,95)">Other app</button></aside>
    `);
    await page.addScriptTag({ content: bundle.outputFiles[0].text });
    await page.evaluate(async sampled => {
      window.items = [];
      const mount = document.querySelector('main');
      window.reporter = createReporter(() => ({
        async send([, items]) { window.items.push(...items); return { statusCode: 200 }; },
        async flush() { return true; },
      }), false, { root: mount });
      await reporter.initialize({ deployment: {
        dsn: 'http://public@127.0.0.1:48761/1', tracesSampleRate: 1, nativeProfileSampleRate: 0, release: 'test@1', environment: 'test',
        webReplay: { sessionSampleRate: sampled ? 1 : 0, onErrorSampleRate: 1 },
      } });
    }, session);
    await page.locator('aside button').click();
    await page.locator('section button').click();
    await page.evaluate(async () => reporter.flush({ timeoutMs: 1000 }));
    assert.equal(await page.evaluate(() => items.length), session ? 2 : 0);
    const id = await page.evaluate(async () => {
      const text = document.createElement('p');
      text.textContent = 'private text';
      text.title = 'private attribute';
      document.querySelector('section').appendChild(text);
      const trace = await reporter.beginTrace({ name: 'Test', operation: 'test' });
      const details = { user: { id: 'buyer' }, tags: [], contexts: [], attachments: [], featureFlags: [], fingerprint: [], breadcrumbs: [], trace };
      const id = await reporter.captureException({ name: 'Test', message: 'Test', details, code: 42, frames: [], causes: [] });
      await reporter.finishTrace({ trace, status: 'internal_error', attributes: null });
      await reporter.flush({ timeoutMs: 1000 });
      return id;
    });
    const { metadata, events, tags } = await page.evaluate(() => {
      const events = [], metadata = [];
      for (const [header, data] of items) {
        if (header.type === 'replay_event') metadata.push(data);
        if (header.type === 'replay_recording') {
          if (data.length !== header.length) throw new Error('wrong recording length');
          const [segment, payload] = new TextDecoder().decode(data).split('\n');
          if (JSON.parse(segment).segment_id !== metadata.length - 1) throw new Error('wrong segment');
          events.push(...JSON.parse(payload));
        }
      }
      return { metadata, events, tags: items.find(([h]) => h.type === 'event')[1].tags };
    });
    assert.equal(metadata.length, session ? 2 : 1);
    assert.equal(metadata.at(-1).replay_type, session ? 'session' : 'buffer');
    assert.equal(metadata[0].replay_id, tags.replayId);
    assert.deepEqual(metadata.at(-1).error_ids, [id]);
    assert.equal(metadata.at(-1).trace_ids.length, 1);
    assert.equal(events.filter(item => item.type === 3).length, 1);
    assert.doesNotMatch(JSON.stringify({ metadata, events }), /private|Other app|11, 37, 95|buyer/);
    const boxes = await page.evaluate(async events => {
      const player = new Replayer(events, { root: document.querySelector('aside') });
      const counts = [];
      for (const time of [0, events.at(-1).timestamp - events[0].timestamp + 50]) {
        // rrweb builds its first snapshot on a timer, and can seek synchronously afterwards.
        await new Promise((resolve, reject) => {
          const timeout = setTimeout(() => reject(new Error('Replay snapshot did not load')), 5000);
          function rebuilt() {
            clearTimeout(timeout);
            player.off('fullsnapshot-rebuilded', rebuilt);
            resolve();
          }
          player.on('fullsnapshot-rebuilded', rebuilt);
          player.pause(time);
        });
        const body = document.querySelector('iframe').contentDocument.body;
        if (body.textContent) throw new Error('replay contains text');
        counts.push(body.children.length);
      }
      player.destroy();
      return counts;
    }, events);
    assert.ok(boxes[0] > 0 && boxes[1] > boxes[0]);
    await page.evaluate(async id => {
      const control = action => reporter.controlReplay({ action });
      const check = (value, message) => { if (!value) throw new Error(message); };
      const button = document.querySelector('section button');
      const tap = () => {
        const { x, y } = button.getBoundingClientRect();
        button.dispatchEvent(new MouseEvent('click', { bubbles: true, clientX: x + 2, clientY: y + 2 }));
      };
      const flush = () => reporter.flush({ timeoutMs: 1000 });
      const clicks = () => items.filter(([h]) => h.type === 'replay_recording')
        .flatMap(([, bytes]) => JSON.parse(new TextDecoder().decode(bytes).split('\n')[1]))
        .filter(event => event.type === 3).length;
      check(await reporter.replayId() === id, 'linked id');
      check(!await control('unknown'), 'unknown action');
      await control('pauseTouchTracking');
      await control('stop');
      items.length = 0;
      check(await reporter.replayId() === null, 'id after stop');
      await control('startBuffering');
      tap();
      await flush();
      check(!items.length && await reporter.replayId() === null, 'general flush promoted the buffer');
      await control('flush');
      const nextId = await reporter.replayId();
      check(nextId && nextId !== id && items.length === 2 && !clicks(), 'manual buffer flush');
      await control('pause');
      await control('start');
      tap();
      await flush();
      check(items.length === 2, 'recorded while paused');
      await control('resume');
      tap();
      await flush();
      check(items.length === 4 && !clicks(), 'resuming also resumed touch tracking');
      await control('resumeTouchTracking');
      tap();
      await flush();
      check(clicks() === 1, 'missing click after resuming touch tracking');
      await control('stop');
      await control('start');
      const finalId = await reporter.replayId();
      check(finalId && finalId !== nextId, 'restart reused the previous id');
      items.length = 0;
    }, tags.replayId);
    await page.evaluate(async () => {
      const root = document.querySelector('section');
      root.replaceWith(root.cloneNode(true));
      document.querySelector('section button').click();
      if (await reporter.replayId()) throw new Error('old recording still active');
      if (await reporter.controlReplay({ action: 'start' })) throw new Error('recording a replacement');
      await reporter.destroy();
      if (await reporter.controlReplay({ action: 'start' })) throw new Error('recording after destroy');
    });
    assert.equal(await page.evaluate(() => items.filter(([h]) => h.type === 'replay_event').length), 0);
    assert.deepEqual(failures, []);
    await page.close();
  }
} finally {
  await browser.close();
}
