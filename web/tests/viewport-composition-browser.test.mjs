import {expect, test} from 'bun:test';
import {mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {suiteBrowser} from '../../tools/browser/launch.mjs';
import {webPublisher} from './support/browser.mjs';
import {once, rejectionMessage} from './support/differential.mjs';

const root = resolve(import.meta.dir, '../..');
const fixture = name => readFileSync(resolve(import.meta.dir, 'fixtures/viewport', name + '.contract'), 'utf8');

async function publications(source, manifest, run) {
  const app = mkdtempSync(resolve(tmpdir(), 'exact-viewport-'));
  let site, browser, server;
  try {
    writeFileSync(resolve(app, 'app.contract'), source);
    writeFileSync(resolve(app, 'app.json'), JSON.stringify({name:'Viewport', app:{id:'dev.exact.viewport',name:'Viewport'}, ...manifest}));
    server = Bun.serve({hostname:'127.0.0.1', port:0, fetch(request) {
      const path = new URL(request.url).pathname;
      return new Response(Bun.file(resolve(site, path === '/' ? 'index.html' : path.slice(1))));
    }});
    browser = await suiteBrowser();
    for (const development of [false, true]) {
      site = resolve(app, development ? 'development' : 'release');
      const p = Bun.spawnSync([webPublisher(process.env.EXACT_BIN), '--static-web', 'build', app,
        '--out', site, ...(development ? ['--dev'] : [])], {cwd:root});
      expect(p.exitCode, p.stdout.toString()+p.stderr.toString()).toBe(0);
      const page = await browser.newPage({reducedMotion:'no-preference'});
      try { await run(page, server.url.href, site, development); } finally { await page.close(); }
    }
  } finally { await browser?.close(); server?.stop(true); rmSync(app,{recursive:true,force:true}); }
}

test('world and platform observations stay mounted alongside a declared fetch', async () => {
  await publications(fixture('world'), {worlds:{world:'exact-game-vector-swarm'}}, async (page, url) => {
    const requests = [];
    await page.route('https://viewport.example/**', route => {
      requests.push(route.request().url());
      return route.fulfill({json:'ready'});
    });
    await page.addInitScript(() => {
      globalThis.mounts = [];
      globalThis.exact = {gpu:{
        surface: (id, name) => mounts.push([id,name]), destroy: id => mounts.push(['destroy',id]),
      }};
    });
    await page.goto(url);
    await page.waitForFunction(() => document.querySelector('[data-testid=reply]')?.textContent === 'ready' && mounts.length === 1);
    const original = await page.evaluate(() => [...mounts]);
    expect(original[0][1]).toBe('world');
    await page.evaluate(() => exact.surfaceRecord('world', '{"time":23}'));
    expect(await page.getByTestId('hud').textContent()).toBe('23');
    await page.emulateMedia({reducedMotion:'reduce'});
    await page.waitForFunction(() => getComputedStyle(document.querySelector('[data-testid=card]')).transitionDuration === '0s');
    await page.emulateMedia({reducedMotion:'no-preference'});
    await page.waitForFunction(() => getComputedStyle(document.querySelector('[data-testid=card]')).transitionDuration === '0.11s');
    expect(await page.evaluate(() => mounts)).toEqual(original);
    expect(requests).toEqual(['https://viewport.example/label']);
  });
}, 30000);

test('both scope retirement paths release the removed row’s nested viewport cache', async () => {
  for (const labels of [0, 44]) {
    // This page selects fast cleanup in release with local state and at least 48 nodes.
    const source = fixture('keyed-motion') + '      text "x"\n'.repeat(labels);
    await publications(source, {}, async (page, url, site, development) => {
      const file = resolve(site, 'index.html');
      const html = readFileSync(file, 'utf8');
      expect(html.includes('function scopeRetire(old,next){if(!old)')).toBe(labels === 44 && !development);
      const mark = 'const viewportRegions=new Map(),viewportJournals=[];';
      expect(html.split(mark).length).toBe(2);
      writeFileSync(file, html.replace(mark, mark+'globalThis.liveRegions=()=>[...viewportRegions.keys()].sort();'));
      await page.goto(url);
      const select = name => page.getByRole('button',{name,exact:true}).click();
      const keys = () => page.evaluate(() => liveRegions());
      await select('a');
      expect(await page.getByTestId('selected').textContent()).toBe('a');
      const before = await keys();
      expect(before.length).toBe(3);
      await page.emulateMedia({reducedMotion:'reduce'});
      await page.waitForFunction(() => getComputedStyle([...document.querySelectorAll('button')].find(b => b.textContent === 'b')).transitionDuration === '0s');
      await select('b');
      expect(await page.getByTestId('selected').textContent()).toBe('b');
      await select('Count b 0');
      await select('Remove');
      expect(await page.getByRole('button',{name:'Count b 1',exact:true}).count()).toBe(1);
      expect(await page.getByRole('button',{name:'a',exact:true}).count()).toBe(0);
      const after = await keys();
      expect(after.length).toBe(before.length - 1);
      expect(after.every(key => before.includes(key))).toBe(true);
    });
  }
}, 30000);

test('a recycled shelf keeps the books from a component shared with the header', async () => {
  await publications(fixture('shared-shelves'), {}, async (page, url) => {
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(url);
    const list = page.getByTestId('shelves');
    const row = shelf => list.locator(`[aria-posinset="${shelf + 1}"]`);
    const pick = async shelf => {
      const kept = await row(shelf).getByRole('button', {name:`Book ${shelf}.2`}).evaluate(button => {
        button.click();
        return button.isConnected;
      });
      expect(await page.getByTestId('picked').textContent()).toBe(`${shelf}.2`);
      expect(kept).toBe(true);
      expect(await row(shelf).getByText(`Book ${shelf}.4`).count()).toBe(0);
    };
    await pick(0);
    const slots = await list.evaluateHandle(node => new Set(node.querySelectorAll('[role=listitem]')));
    expect(await row(13).count()).toBe(0);
    for (const shelf of [13, 0]) {
      await list.evaluate((node, y) => new Promise(resolve => {
        node.addEventListener('scroll', () => requestAnimationFrame(resolve), {once:true});
        requestAnimationFrame(() => { node.scrollTop = y; });
      }), shelf * 100);
      expect(errors).toEqual([]);
      const books = row(shelf).locator('[data-testid=books] > *');
      expect(await books.allTextContents()).toEqual([1,2,3,4].map(book => `Book ${shelf}.${book}`));
      expect(await row(shelf).evaluate((node, slots) => slots.has(node), slots)).toBe(true);
      expect(await row(shelf).evaluate(node => node.firstElementChild.offsetHeight)).toBe(100);
      await pick(shelf);
    }
  });
}, 30000);

test('a page without a canvas observes fractional display density independently of its width', async () => {
  const source = fixture('pixel-ratio');
  await publications(source, {}, async (page, url) => {
    await page.addInitScript(() => {
      const match = window.matchMedia.bind(window), listeners = new Map();
      window.matchMedia = query => {
        const media = match(query);
        if (!query.startsWith('(resolution:')) return media;
        const callbacks = new Set();
        listeners.set(media, callbacks);
        const add = media.addEventListener.bind(media), remove = media.removeEventListener.bind(media);
        media.addEventListener = (kind, callback, options) => {
          if (kind === 'change') callbacks.add(callback);
          return add(kind, callback, options);
        };
        media.removeEventListener = (kind, callback, options) => {
          if (kind === 'change') callbacks.delete(callback);
          return remove(kind, callback, options);
        };
        return media;
      };
      globalThis.resolutionListeners = () => [...listeners.values()].reduce((n, set) => n + set.size, 0);
    });
    const cdp = await page.context().newCDPSession(page);
    const density = async deviceScaleFactor => {
      await cdp.send('Emulation.setDeviceMetricsOverride', {
        width:700, height:420, deviceScaleFactor, mobile:false,
      });
      // Headless metrics update the window value before Chromium reevaluates media queries.
      await cdp.send('Emulation.setEmulatedMedia', {features:[{name:'resolution', value:deviceScaleFactor+'dppx'}]});
    };
    await density(1.5);
    await page.goto(url);
    for (const ratio of [1.5, 2.25, 1.75]) {
      await density(ratio);
      await page.waitForFunction(ratio => document.querySelector('[data-testid=ratio]')?.textContent === String(ratio), ratio, {timeout:5000});
      expect(await page.getByTestId('width').textContent()).toBe('700');
      expect(await page.getByTestId('optional').textContent()).toBe(String(ratio));
      expect(await page.evaluate(() => resolutionListeners())).toBe(1);
    }
    await page.evaluate(() => dispatchEvent(new PageTransitionEvent('pagehide')));
    expect(await page.evaluate(() => resolutionListeners())).toBe(0);
    await density(3);
    expect(await page.getByTestId('ratio').textContent()).toBe('1.75');
  });
  const widthOnly = source.split('\n').filter(line => !line.includes('testId="ratio"') && !line.includes('testId="optional"')).join('\n');
  await publications(widthOnly, {}, async (page, url, site) => {
    const html = readFileSync(resolve(site, 'index.html'), 'utf8');
    expect(html).not.toContain('watchViewportResolution');
    await page.goto(url);
    await page.waitForFunction(() => Number(document.querySelector('[data-testid=width]').textContent) === window.innerWidth);
  });
}, 30000);

const publication = site => readFileSync(resolve(site, 'index.html'), 'utf8');
const online = fixture('adoption');
const header = online.slice(0, online.indexOf('  state count'));
const branch = online.slice(online.indexOf('      if page'), online.indexOf('      for i'));
const repeat = '      for i in [1, 2] key=i:\n';
const indent = body => body.replace(/^ +/gm, '  $&');
const row = online.replace(branch + repeat, repeat + indent(branch.replace('page.onLine', 'page.onLine && i == 1')));
const persisted = row.replace(header, `component App:
  state ready = false persist
`).replace('page.onLine', 'ready');
const current = online.replace(header, `type Window = { width: number }
component App:
  resource vp = exactViewport() as shape Window
`).replace('page.onLine', 'current(vp)');
const nested = online.replace(branch, '      if count == 0:\n' + indent(branch.replace(
  '        text "Offline"', '        text "Waiting"\n        text "Offline"')));

const saved = {web_settings:{version:1, slots:{ready:{}}}};
const cases = {
  online, row, persisted, current, nested,
  focus: online.replaceAll('onLine', 'hasFocus'),
  pending: row.replace('page.onLine', '!pending(page)'),
  sameTag: online.replace('button "Add" press=add', 'text "Online"'),
  plain: online.replace(/      for i.+\n        input.+\n/, ''),
};

// Run after the parser has made the controls and before the inline client starts.
function editBeforeActivation() {
  window.notes = [...document.querySelectorAll('input')];
  window.counter = document.querySelector('[data-testid=count]');
  window.first = (notes[0] ?? counter).previousElementSibling;
  window.second = notes[1]?.previousElementSibling;
  notes[1]?.focus();
  for (const node of notes) {
    node.value = node.ariaLabel;
    node.setSelectionRange(1, 4, 'backward');
  }
  window.detached = 0;
  new MutationObserver(records => {
    for (const record of records) for (const n of record.removedNodes) {
      if (n.localName === 'input') detached++;
    }
  }).observe(document.body, {subtree:true, childList:true});
}

async function checkAdoption(page, url, html, name, count) {
  if (name === 'persisted') await page.addInitScript(() =>
    localStorage.setItem('exact:settings:dev.exact.viewport:1:ready', 'true'));
  await beforeClient(page, url, html, editBeforeActivation);
  const observed = await page.evaluate(() => ({
    old: first.textContent,
    kept: first.isConnected,
    second: second?.textContent === 'Offline' && second.isConnected,
    focused: notes.length === 0 || document.activeElement === notes[1],
    counter: counter === document.querySelector('[data-testid=count]'),
    detached,
    rows: [...document.querySelectorAll('input')].map((n,i) =>
      [n === notes[i], n.value, n.selectionStart, n.selectionEnd, n.selectionDirection]),
  }));
  expect(observed, 'adopted sites and drafts').toEqual({
    old: name === 'current' ? 'Add' : 'Offline', kept: name === 'current',
    second: ['row','persisted','pending'].includes(name), focused: true, counter: true, detached: 0,
    rows: Array.from({length:count}, (_,i) => [true, 'Note ' + (i+1), 1, 4, 'backward']),
  });
  if (name === 'sameTag') {
    expect(await page.getByText('Online').count()).toBe(1);
  } else {
    const add = page.getByRole('button', {name:'Add'});
    expect(await add.count()).toBe(1);
    await add.click();
    expect(await page.getByTestId('count').textContent()).toBe('1');
  }
}

for (const [name, source] of Object.entries(cases)) {
  test(`adoption preserves authored sites with ${name}`, async () => {
    const manifest = name === 'persisted' ? saved : {};
    await publications(source, manifest, async (page, url, site) => {
      const html = publication(site);
      await checkAdoption(page, url, html, name, name === 'plain' ? 0 : 2);
    });
  }, 30000);
}

test('adoption moves zero inputs and rejects a full instance key as a site', async () => {
  for (const count of [8, 64]) {
    const source = online.replace('[1, 2]', JSON.stringify(Array.from({length:count}, (_,i) => i+1)));
    await publications(source, {}, async (page, url, site) => {
      const html = publication(site);
      await checkAdoption(page, url, html, 'online', count);
      const wrong = once(html, 'sites[site]?.pop()', 'sites[row.key]?.pop()');
      const failure = await rejectionMessage(checkAdoption(page, url, wrong, 'online', count));
      expect(failure).toContain('adopted sites and drafts');
    });
  }
}, 30000);

const badge = `
component Badge:
  props:
    ready: bool
  state initial = ready
  view:
    text (initial ? "Yes" : "No")
`;
const app = header + '  view:\n    column:\n';

async function beforeClient(page, url, html, setup, observe) {
  const at = html.lastIndexOf('<script>');
  expect(at).toBeGreaterThan(0);
  const script = observe ? observe(html.slice(at)) : html.slice(at);
  const body = html.slice(0, at) + `<script>document.currentScript.remove();(${setup})();</script>` + script;
  await page.route(url, route => route.fulfill({contentType:'text/html', body}));
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.goto(url);
  expect(errors).toEqual([]);
}

function observeInitializers(script) {
  return once(script, 'init?init():read()[slot]', 'init?record(init()):read()[slot]');
}

function recordState() {
  window.calls = [];
  window.record = value => { calls.push(value); return value; };
}

test('adoption initializes a child from the live loop item', async () => {
  const source = app + `      for flag in [page.onLine] key=1:
        Badge(ready=flag)
` + badge;
  await publications(source, {}, async (page, url, site) => {
    await beforeClient(page, url, publication(site), recordState, observeInitializers);
    expect(await page.evaluate(() => [document.body.innerText, calls])).toEqual(['Yes', [true]]);
  });
}, 30000);

test('adoption keeps restored component state in the retained list', async () => {
  const source = header + `  state ready = false persist
  view:
    column:
      if ready:
        text "Restored"
      else:
        text "Default"
      for i in [1, 2] key=i:
        Badge(ready=ready)
        input aria-label=\`Note \${i}\`
      text (page.onLine ? "Online" : "Offline")
` + badge;
  await publications(source, saved, async (page, url, site) => {
    await page.addInitScript(() => localStorage.setItem('exact:settings:dev.exact.viewport:1:ready', 'true'));
    await beforeClient(page, url, publication(site), recordState, observeInitializers);
    expect(await page.evaluate(() => [document.body.innerText.trim().split(/\s+/), calls]))
      .toEqual([['Restored','Yes','Yes','Online'], [true,true]]);
  });
}, 30000);

const reversed = app + `      for i in (page.onLine ? [2, 1] : [1, 2]) key=i:
        input aria-label=\`Note \${i}\`
      input aria-label="Tail"
`;

test('adoption bounds a reversed keyed range before the focused tail', async () => {
  await publications(reversed, {}, async (page, url, site) => {
    await beforeClient(page, url, publication(site), () => {
      window.inputs = [...document.querySelectorAll('input')];
      for (const node of inputs) node.value = node.ariaLabel;
      inputs[2].focus();
      inputs[2].setSelectionRange(1, 3, 'backward');
      window.blurs = 0;
      inputs[2].onblur = () => blurs++;
    });
    expect(await page.evaluate(() => {
      const tail = inputs[2];
      return {
        order: [...document.querySelectorAll('input')].map(n => [inputs.indexOf(n), n.value, n.ariaLabel]),
        tail: [blurs, document.activeElement === tail, tail.selectionStart, tail.selectionEnd, tail.selectionDirection],
      };
    })).toEqual({
      order: [[1,'Note 2','Note 2'], [0,'Note 1','Note 1'], [2,'Tail','Tail']],
      tail: [0, true, 1, 3, 'backward'],
    });
  });
}, 30000);

test('adoption keeps focused Markdown descendants of keyed rows', async () => {
  const source = app + branch.replace('button "Add" press=add', 'text "Online"') + repeat +
    '        text "[Guide](https://example.org)" markup="markdown"\n';
  await publications(source, {}, async (page, url, site) => {
    await beforeClient(page, url, publication(site), () => {
      window.guides = [...document.links];
      guides[1].focus();
    });
    expect(await page.evaluate(() => [
      document.links.length, ...guides.map((node, i) => node === document.links[i]),
      document.activeElement === guides[1],
    ])).toEqual([2,true,true,true]);
  });
}, 30000);

const scalarState = online.replace('onLine: bool', 'navigationType: string')
    .replace(branch, '').replace('        input aria-label=', '        Badge(ready=page.navigationType != "")\n        input aria-label=') +
    badge.replace('"Yes" : "No"', '"Online" : "Offline"');

test('adoption adds no bytes for scalar component state', async () => {
  const {brotliCompressSync, constants} = await import('node:zlib');
  const params = {[constants.BROTLI_PARAM_QUALITY]:11, [constants.BROTLI_PARAM_LGWIN]:22};
  const bytes = text => brotliCompressSync(text, {params}).length;
  await publications(scalarState, {}, async (_, url, site, development) => {
    if (development) return;
    const html = publication(site);
    const client = html.slice(html.lastIndexOf('<script>') + 8, html.lastIndexOf('</script>'));
    expect(bytes(html)).toBeLessThanOrEqual(5821);
    expect(bytes(client)).toBeLessThanOrEqual(5692);
  });
}, 30000);

test('adoption initializes row state once from the live page', async () => {
  await publications(scalarState, {}, async (page, url, site) => {
    await beforeClient(page, url, publication(site), recordState, observeInitializers);
    expect(await page.getByText('Online').count()).toBe(2);
    expect(await page.evaluate(() => calls)).toEqual([true, true]);
  });
}, 30000);

test('adoption follows equal keys by occurrence when reordered rows initialize state', async () => {
  const source = reversed.replace('[2, 1] : [1, 2]', '[2, 1, 1] : [1, 1, 2]')
    .replace('        input', '        Badge(ready=page.onLine)\n        input') + badge;
  await publications(source, {}, async (page, url, site) => {
    await beforeClient(page, url, publication(site), () => {
      window.calls = [];
      window.record = value => { calls.push(value); return value; };
      window.inputs = [...document.querySelectorAll('input')];
      inputs[3].focus();
    }, observeInitializers);
    expect(await page.evaluate(() => [
      calls, document.activeElement === inputs[3],
      [...document.querySelectorAll('input')].map(n => inputs.indexOf(n)),
    ])).toEqual([[true,true,true], true, [2,0,1,3]]);
  });
}, 30000);
