import {expect, test} from 'bun:test';
import {mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {suiteBrowser} from '../../tools/browser/launch.mjs';
import {webPublisher} from './support/browser.mjs';
import {once, rejectionMessage} from './support/differential.mjs';

const root = resolve(import.meta.dir, '../..');
const fixture = name => readFileSync(resolve(import.meta.dir, 'fixtures/viewport', name + '.contract'), 'utf8');

async function publications(source, manifest, run, baseline) {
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
      const base = baseline && resolve(app,'base-'+development);
      for (const [publisher,out] of [[webPublisher(process.env.EXACT_BIN),site],[baseline,base]]) {
        if (!publisher) continue;
        const p = Bun.spawnSync([publisher, '--static-web', 'build', app,
          '--out', out, ...(development ? ['--dev'] : [])], {cwd:root});
        expect(p.exitCode, p.stdout.toString()+p.stderr.toString()).toBe(0);
      }
      const page = await browser.newPage({reducedMotion:'no-preference'});
      try { await run(page, server.url.href, site, development, base); } finally { await page.close(); }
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

test('adoption moves zero inputs and rejects naming rows from the online sample', async () => {
  for (const count of [8, 64]) {
    const source = online.replace('[1, 2]', JSON.stringify(Array.from({length:count}, (_,i) => i+1)));
    await publications(source, {}, async (page, url, site) => {
      const html = publication(site);
      await checkAdoption(page, url, html, 'online', count);
      const wrong = once(html, 'value:[false],enabled:true', 'value:[true],enabled:true');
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
const nav = header.replace('onLine: bool', 'navigationType: string');
const view = '  view:\n    column:\n';
const note = 'input aria-label=`Note ${i}`';
const scalarState = online.replace(header, nav).replace(branch, '')
  .replace(note, 'Badge(ready=page.navigationType != "")\n        ' + note) +
  badge.replace('"Yes" : "No"', '"Online" : "Offline"');

function* programs() {
  const app = header + view;
  const loop = app + `      for flag in [page.onLine] key=1:
        Badge(ready=flag)
` + badge;
  yield ['loop item', loop, {locals:1}];
  yield ['offline loop item', loop, {locals:1, offline:true}];
  yield ['restored rows', header + '  state ready = false persist\n' + view + `      if ready:
        text "Restored"
      else:
        text "Default"
` + repeat + `        Badge(ready=ready)
        ${note}
      text (page.onLine ? "Online" : "Offline")
` + badge, {restore:true, locals:2}];
  yield ['Markdown', app + branch.replace('button "Add" press=add', 'text "Online"') + repeat +
    '        text "[Guide](https://example.org)" markup="markdown"\n', {link:true}];
  yield ['scalar', scalarState, {locals:2}];
  yield ['independent rows', app + `      for flag in [page.onLine] key=1:
        for inner in [flag] key=1:
          Badge(ready=inner)
      for i in range(512) key=i:
        ${note}
` + badge, {locals:1}];
  yield ['departing', nav + `  state draft = ""
  action edit(v: string):
    draft = v
  state count = 0
  action add:
    count = count + 1
` + view + `      if page.navigationType == "":
        input value=draft input=edit aria-label="Draft"
        button "Add" press=add
      else:
        text "Ready"
      Badge(ready=page.navigationType != "")
      text draft
      text count.toString()
` + badge, {early:true, locals:1}];
  const retry = nav + `  state allowed = false
  derive value = 10 / ((page.navigationType != "" && !allowed) ? 0 : 1)
  action fix:
    allowed = true
` + view + `      button "Accept" press=fix
      text \`\${value}\`
      Badge(ready=page.navigationType != "")
` + badge;
  yield ['retry', retry, {retry:true, locals:1}];
  yield ['retry row', retry.replace('      Badge(', '      for i in [1] key=i:\n        Badge('), {retry:true, locals:1}];
  for (const [kind, from, to] of [
    ['reverse', [1,2], [2,1]], ['insert', ['a','b'], ['c','a','b']],
    ['replace', [30,10,20], [40,20,30,50]], ['equal', [1,1,2], [2,1,1]],
    ['small', [0.0000001,2], [2]],
  ]) {
    for (const shape of ['input','nested','form']) {
      const small = kind === 'small', form = shape === 'form', nested = shape === 'nested';
      const condition = small ? 'page.navigationType == "reload"' : 'page.onLine';
      const local = form || small || kind === 'equal';
      // Mixed paths use both key types without putting different types in a Contract list.
      const inside = kind === 'reverse' ? '[1]' : '["one"]';
      const inner = nested ? '        for j in '+inside+' key=j:\n' : '';
      const rows = '      for i in (' + condition + ' ? ' + JSON.stringify(to) + ' : ' +
        (small ? '[0.0000001,2]' : JSON.stringify(from)) + ') key=i:\n';
      const editor = nested ? note.replace('${i}', '${i}.${j}') : note;
      const fields = (local ? '        Badge(ready=' + condition + ')\n' : '') +
        '        ' + (form ? note.replace('input', 'input submit=save') : editor) + '\n';
      const save = form ? '  state count = 0\n  action save:\n    count = count + 1\n' : '';
      const source = (small ? nav : header) + save + view + rows + inner + (nested ? indent(fields) : fields) +
        (form ? '      text count.toString()\n' : '      input aria-label="Tail"\n') + (local ? badge : '');
      const used = new Set();
      const live = small ? from : to;
      const order = live.map(v => {
        const i = from.findIndex((x,i) => x === v && !used.has(i));
        used.add(i);
        return i;
      });
      if (!form) order.push(from.length);
      yield [kind+' '+shape, source, {order, form, locals:local ? live.length : 0, small, focus:order.find(i => i>=0)}];
      if (kind === 'reverse' && !form) yield ['tail '+shape, source, {order, focus:from.length}];
    }
  }
}

async function beforeClient(page, url, html, setup) {
  const at = html.lastIndexOf('<script>');
  expect(at).toBeGreaterThan(0);
  const body = html.slice(0, at) + `<script>document.currentScript.remove();(${setup})();</script>` + html.slice(at);
  await page.route(url, route => route.fulfill({contentType:'text/html', body}));
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.goto(url);
  expect(errors).toEqual([]);
}

// Pause after the recorder runs so the browser delivers trusted gestures to the baked controls.
async function activate(page, url, html, options) {
  const {early, restore, form, retry, focus=0, link} = options;
  const at = html.lastIndexOf('<script>');
  expect(at).toBeGreaterThan(0);
  const script = html.slice(at+8, html.lastIndexOf('</script>'))
    .replace('init?init():read()[slot]', 'init?record(init(),platformEntry.sequence):read()[slot]')
    .replace('function write(i,v){', 'function write(i,v){writesSeen.push([i,v]);')
    .replace('initialized=true;', 'record(read().at(-1),platformEntry.sequence);initialized=true;');
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));
  await page.route(url, route => route.fulfill({contentType:'text/html', body:html.slice(0,at)}));
  await page.goto(url);
  if (options.offline) await page.context().setOffline(true);
  await page.evaluate(({restore, focus, link}) => {
    window.sites = [...document.querySelectorAll('[data-k]')].map(n=>[n,n.dataset.k]);
    if (restore) localStorage.setItem('exact:settings:dev.exact.viewport:1:ready','true');
    window.writesSeen = [];
    window.calls = [];
    window.record = (value, sequence) => { calls.push([value, sequence > 0]); return value; };
    window.original = [...document.querySelectorAll('input,a')];
    window.forms = [...document.forms];
    window.blurs = 0;
    const selected = original[link ? 1 : focus];
    selected?.focus();
    if (selected) selected.onblur = () => blurs++;
    original.forEach((n,i) => {
      if (n.localName === 'input') {
        n.value = 'draft '+i;
        n.setSelectionRange(1,4,'backward');
      }
    });
  }, {restore, focus, link});
  if (early) {
    await page.getByLabel('Draft').fill('draft');
    await page.getByRole('button').click();
  }
  await page.evaluate(script => {
    const n = document.createElement('script');
    n.textContent = script;
    document.body.append(n);
  }, script);
  const initial = await page.evaluate(() => [document.body.innerText, calls]);
  if (retry) await page.evaluate(() => document.querySelector('button').click());
  const result = await page.evaluate(({focus, link, early, order}) => {
    const nodes = [...document.querySelectorAll('input,a')];
    const indices = order ?? (early ? [] : original.map((_,i)=>i));
    const replaced = indices.filter((i,j) => i>=0 && nodes[j]!==original[i]);
    const selected = original[link ? 1 : focus];
    return {
      reassigned:sites.filter(([n,key])=>n.isConnected &&
        n.dataset.k.match(/^(?:m\d+-\d+|[nbf]\d+)/)?.[0]!==key).length,
      order:nodes.map(n=>original.indexOf(n)),
      recreated:replaced.length,
      forms:[...document.forms].filter((n,i)=>indices[i]>=0 && n!==forms[indices[i]]).length,
      drafts:nodes.filter((n,i)=>!link && indices[i]>=0 && n.value!=='draft '+indices[i]).length,
      selection:nodes.filter((n,i)=>!link && indices[i]>=0 &&
        (n.selectionStart!==1 || n.selectionEnd!==4 || n.selectionDirection!=='backward')).length,
      focus:!early && selected && (document.activeElement!==selected || blurs) ? 1 : 0,
      text:document.body.innerText.trim().split(/\s+/), calls, writesSeen,
    };
  }, options);
  if (form) {
    await page.evaluate(() => document.forms[0]?.requestSubmit());
    result.submitted = await page.evaluate(() => writesSeen.length===1 && document.body.innerText.trim().endsWith('1'));
  }
  return {...result,initial,errors};
}

for (const [name, source, options] of programs()) {
  test('adoption compares '+name, async () => {
    await publications(source, options.restore ? saved : {}, async (page, url, site, development, base) => {
      const html = publication(site);
      const result = await activate(page, url, html, options);
      const {order, locals=0, small, early, retry, form} = options;
      const writes = early ? [[0,'draft'],[1,1]] : retry ? [[0,true]] : [];
      const failures = row => ({
        sites:row.reassigned, nodes:row.recreated, forms:row.forms, drafts:row.drafts,
        selection:row.selection, focus:row.focus, errors:row.errors.length,
        state:Number(!Bun.deepEquals(row.calls, Array(locals).fill([!small && !options.offline,true]))),
        actions:Number(!Bun.deepEquals(row.writesSeen, writes) || Boolean(form && !row.submitted)),
      });
      const after = failures(result);
      if (base) {
        const other = await page.context().browser().newPage();
        try {
          const before = await activate(other, url, publication(base), options);
          const prior = failures(before);
          console.log(name, development ? 'dev' : 'release', JSON.stringify({prior,after}));
          for (const key in after) expect(after[key], key).toBeLessThanOrEqual(prior[key]);
        } finally { await other.close(); }
      }
      expect(result.errors).toEqual([]);
      if (order) expect(result.order).toEqual(order);
      else if (!early) expect(result.order).toEqual(result.order.map((_,i)=>i));
      for (const key in after) expect(after[key], key).toBe(0);
      if (early) expect(result.text).toEqual(['Ready','Yes','draft','1']);
      if (retry) {
        expect(result.initial[1]).toEqual([]);
        expect(result.text).toEqual(['Accept','10','Yes']);
      }
      if (name.endsWith('loop item')) expect(result.text).toEqual([options.offline ? 'No' : 'Yes']);
      if (options.restore) expect(result.text).toEqual(['Restored','Yes','Yes','Online']);
      if (name === 'scalar') expect(result.text).toEqual(['Online','Online','0']);
      if (name === 'independent rows') {
        expect(result.order.length).toBe(512);
        expect(html).not.toContain('const paths=');
        expect(html).not.toContain('function published()');
        if (base && !development) expect(html.length).toBeLessThanOrEqual(publication(base).length);
      }
    }, process.env.EXACT_ADOPTION_BASE);
  }, 30000);
}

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
