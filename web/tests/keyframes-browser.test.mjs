import {expect, test} from 'bun:test';
import {copyFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {suiteBrowser} from '../../tools/browser/launch.mjs';
import {webPublisher} from './support/browser.mjs';

const root = resolve(import.meta.dir, '../..');
const unused = 'keyframes unused:\n  to opacity=0\n';
const still = `keyframes fade:
  from opacity=0
  to opacity=1
component App:
  view:
    text "Static" testId="mark" animation="fade 1s linear both paused"
`;

const exits = `keyframes leave:
  to opacity=0
component App:
  state shown = true
  action toggle:
    shown = !shown
  view:
    column:
      button "Toggle" press=toggle
      if shown:
        column height=48 testId="banner" -exact-exit-animation="leave 1s both":
          text "Update ready"
      text (shown ? "Visible" : "Hidden") testId="next"
`;

async function checkExit(page) {
  for (const reducedMotion of ['no-preference', 'reduce']) {
    await page.emulateMedia({reducedMotion});
    const result = await page.evaluate(async () => {
      const banner = () => document.querySelector('[data-testid="banner"]');
      const next = () => document.querySelector('[data-testid="next"]');
      const original = banner();
      const top = original.getBoundingClientRect().top;
      // Observe the state change in the same patch, without waiting for an exit.
      const toggle = label => new Promise(resolve => {
        const observer = new MutationObserver(() => {
          if (next()?.textContent === label) {
            observer.disconnect();
            resolve();
          }
        });
        observer.observe(document.body, {subtree: true, childList: true, characterData: true});
        document.querySelector('button').click();
      });
      await toggle('Hidden');
      const hidden = [original.isConnected, !!banner(), document.getAnimations().length,
        next().getBoundingClientRect().top - top];
      await toggle('Visible');
      return [hidden, banner() !== original, document.querySelectorAll('[data-testid="banner"]').length];
    });
    expect(result).toEqual([[false, false, 0, 0], true, 1]);
  }
}

const scroll = `keyframes grow:
  from scale=0.5
  to scale=1

component App:
  state on = true
  action toggle:
    on = !on
  view:
    column timeline-scope="--feed":
      button press=toggle testId="toggle":
        text "Toggle"
      scroll height=100 width=100 scroll-timeline-name="--feed" testId="scroller":
        view height=400
      view animation-range="0% 50%" animation-timeline="--feed" animation="grow 1s linear both" width=100 height=10 testId="bar"
      view animation=(on ? "grow 1s linear both" : "none") animation-timeline="--feed" animation-range="0% 50%" width=100 height=10 testId="changing"
`;

const view = `keyframes grow:
  from scale=0.5
  to scale=1

component App:
  view:
    column timeline-scope="--card":
      scroll height=100 width=100 testId="scroller":
        view height=200
        view height=100 view-timeline-name="--card" view-timeline-inset="20px" testId="card"
        view height=200
      view animation="grow 1s linear both" animation-timeline="--card" width=100 height=10 testId="bar"
`;

function barWidths(page, ids) {
  return page.evaluate(async ids => {
    await new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done)));
    return ids.map(id => document.querySelector(`[data-testid="${id}"]`).getBoundingClientRect().width);
  }, ids);
}

async function checkProgress(page, ids, samples) {
  const scroller = page.getByTestId('scroller');
  for (const [top, expected] of samples) {
    await scroller.evaluate((node, y) => { node.scrollTop = y; }, top);
    const widths = await barWidths(page, ids);
    for (const [i, id] of ids.entries()) {
      expect(widths[i], `${id} width at scrollTop ${top}`).toBeCloseTo(expected, 1);
    }
  }
}

async function checkScroll(page) {
  const ids = ['bar', 'changing'];
  // The scroller travels 300px. The range ends halfway, so both bars reach full size at 150px.
  await checkProgress(page, ids, [[0, 50], [75, 75], [150, 100], [300, 100], [30, 60]]);
  const toggle = page.getByTestId('toggle');
  await toggle.click();
  expect(await barWidths(page, ids)).toEqual([60, 100]);
  await toggle.click();
  expect(await barWidths(page, ids)).toEqual([60, 60]);
}

test('the browser runs the document’s selected keyframes and changes animations on a press', async () => {
  const app = mkdtempSync(resolve(tmpdir(), 'exact-keyframes-'));
  let browser, server, site;
  try {
    copyFileSync(resolve(root, 'apps/hello/app.json'), resolve(app, 'app.json'));
    server = Bun.serve({hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname;
      return new Response(Bun.file(resolve(site, path === '/' ? 'index.html' : path.slice(1))));
    }});
    browser = await suiteBrowser();
    const live = readFileSync(resolve(root, 'contract/corpus/keyframes.contract'), 'utf8');
    const cli = webPublisher(process.env.EXACT_BIN);
    for (const [name, source] of [['live', live], ['still', still], ['scroll', scroll], ['view', view], ['exits', exits]]) {
      writeFileSync(resolve(app, 'app.contract'), unused + source);
      for (const dev of [false, true]) {
        site = resolve(app, name + (dev ? '-dev' : '-release'));
        const result = Bun.spawnSync([cli, '--static-web', 'build',
          app, '--out', site, ...(dev ? ['--dev'] : [])], {cwd: root});
        expect(result.exitCode, result.stdout.toString() + result.stderr.toString()).toBe(0);
        const page = await browser.newPage();
        try {
          await page.goto(server.url.href);
          const mark = page.getByTestId('mark');
          const names = await page.evaluate(() => Array.from(document.styleSheets)
            .flatMap(sheet => Array.from(sheet.cssRules))
            .filter(rule => rule instanceof CSSKeyframesRule).map(rule => rule.name));
          if (name === 'view') {
            expect(names).toEqual(['grow']);
            if (!dev) expect(await page.locator('script').count()).toBe(0);
            // With a 20px inset, the card enters at 200 − 80 and leaves at 300 − 20.
            await checkProgress(page, ['bar'], [[0, 50], [120, 50], [200, 75], [280, 100], [400, 100], [160, 62.5]]);
          } else if (name === 'exits') {
            const report = result.stdout.toString();
            expect(report).toContain('app.contract:13:9');
            expect(report).toContain('web.exit-skipped');
            expect(report).toContain('banner');
            expect(names).toEqual([]);
            if (dev) {
              const exit = await page.evaluate(() =>
                document.body.sessionHost.styleTrace('banner', 'exit_animation')[0]);
              expect(exit.value).toBe('none');
              expect(exit.origin).toMatchObject({
                kind: 'authored', range: {file: 'app.contract', line: 13}, playback: 'skipped-on-web',
              });
            }
            await checkExit(page);
          } else if (name === 'scroll') {
            expect(names).toEqual(['grow']);
            await checkScroll(page);
          } else if (name === 'still') {
            expect(names).toEqual(['fade']);
            if (!dev) expect(await page.locator('script').count()).toBe(0);
            const opacity = await mark.evaluate(el => {
              const animation = el.getAnimations()[0];
              animation.currentTime = 500;
              return Number(getComputedStyle(el).opacity);
            });
            expect(opacity).toBeCloseTo(0.5);
          } else {
            expect(names.sort()).toEqual(['appear', 'breathe']);
            const animations = () => mark.evaluate(el => el.getAnimations().map(a => a.animationName));
            expect(await animations()).toEqual(['breathe']);
            await page.getByTestId('toggle').click();
            expect(await animations()).toEqual([]);
            await page.getByTestId('toggle').click();
            expect(await animations()).toEqual(['breathe']);
            expect(await page.getByTestId('added').evaluate(el => getComputedStyle(el).animationName)).toBe('appear');
          }
        } finally { await page.close(); }
      }
    }
  } finally {
    await browser?.close();
    server?.stop(true);
    rmSync(app, {recursive: true, force: true});
  }
}, 30000);
