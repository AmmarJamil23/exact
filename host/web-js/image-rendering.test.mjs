import { expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { engineTests } from '../../scripts/coverage.mjs';
import { encodePng, decodePng } from '../../scripts/png.mjs';
import { withLook } from '../web/look.mjs';
import { glueDeclarations, glueNode } from '../web/tests/glue-fixture.mjs';

const root = resolve(import.meta.dir, '../..');
const target = resolve(process.env.CARGO_TARGET_DIR ?? resolve(root, 'target'));
// Each test's scratch directory is under the checkout's `target`, wherever Cargo builds.
mkdirSync(resolve(root, 'target'), { recursive: true });
const exe = process.platform === 'win32' ? '.exe' : '';
const compiler = resolve(target, 'debug', `exact-web-js${exe}`);
const renderBin = resolve(target, 'host-dev', `caltrain-render${exe}`);
const engineTest = await engineTests(['chromium', 'webkit']), test = engineTest.chromium;
const sprite = encodePng({ width: 3, height: 2, data: Uint8Array.from([
  255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255,
  0, 0, 0, 255, 255, 255, 255, 128, 255, 255, 255, 255,
]) });

test('template icons are in their own ink in ordinary colours, and in their controls\' ink in forced colours, under a look and on a page that runs no script', async () => {
  const dir = mkdtempSync(resolve(root, 'target/forced-symbols-'));
  let browser, server;
  try {
    const template = 'symbol:icon||0 0 24 24|evenodd:M4 4H20V20H4Z M9 9H15V15H9Z|';
    const svg = id => `<svg width="24" height="24" viewBox="0 0 24 24" data-testid="ref-${id}"><path d="M4 4H20V20H4Z M9 9H15V15H9Z" fill="currentColor" fill-rule="evenodd"/></svg>`;
    const icon = id => `image "${template}" testId="${id}"`;
    const tab = (selected, sidebar = false) => `button type="button" data-native data-button-style="plain" role="tab" aria-selected="${selected}"${sidebar ? ' aria-controls="panel"' : ''}`;
    const authored = '#008000';
    const accent = 'var(--exact-accent, AccentColor)';
    const looks = [
      ['hover-ink', 'hover', 'color'], ['hover-ground', 'hover', 'background-color'],
      ['focus-ink', 'focus-visible', 'color'], ['focus-ground', 'focus-visible', 'background-color'],
    ];
    const presses = [['press-ink', 'color'], ['press-ground', 'background-color'], ['press-raster', 'color']];
    const linkCases = [...looks, ...presses].map(([id]) => id);
    const raster = new Uint8Array(24 * 24 * 4);
    for (let y = 4; y < 20; y++) for (let x = 4; x < 20; x++) {
      if (x < 9 || x >= 15 || y < 9 || y >= 15) raster.set([208, 32, 128, 255], (y * 24 + x) * 4);
    }
    mkdirSync(resolve(dir, 'assets'));
    writeFileSync(resolve(dir, 'assets/mark.png'), encodePng({ width: 24, height: 24, data: raster }));
    writeFileSync(resolve(dir, 'assets/color.svg'), '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><rect x="4" y="4" width="16" height="16" fill="#d02080"/></svg>');
    writeFileSync(resolve(dir, 'app.contract'), `component App
  state pressed = false
  action change
    pressed = not pressed
  view
    row
      ${icon('plain')}
      link href="/unvisited"
        ${icon('unvisited')}
      link href="/visited"
        ${icon('visited')}
      button appearance="auto" disabled=true aria-label="Disabled"
        ${icon('disabled')}
      row role="tablist"
        button appearance="auto" buttonStyle="plain" role="tab" aria-selected=true aria-label="Selected"
          ${icon('selected')}
        button appearance="auto" buttonStyle="plain" role="tab" aria-selected=true disabled=true aria-label="Disabled selected tab"
          ${icon('disabled-selected')}
      ${icon('authored')} color="${authored}"
      link href="/unvisited"
        image "symbol:icon||0 0 24 24||color.svg" testId="full-colour"
      button appearance="none" background-color="AccentColor" aria-label="Accent"
        ${icon('accent')} color="light-dark(#ffffff, #000000)"
      button appearance="auto" buttonStyle="filled" aria-label="Tinted"
        ${icon('tinted')} -exact-tint-color="${authored}"
      image "assets/mark.png" testId="full-raster"
      row role="tablist" testId="sidebar"
        button appearance="auto" buttonStyle="plain" role="tab" aria-controls="panel" aria-selected=true aria-label="Selected sidebar tab"
          ${icon('sidebar-selected')}
        button appearance="auto" buttonStyle="plain" role="tab" aria-controls="panel" aria-selected=false aria-label="Sidebar tab"
          ${icon('sidebar-unselected')}
        button appearance="auto" buttonStyle="plain" role="tab" aria-controls="panel" aria-selected=true disabled=true aria-label="Disabled sidebar tab"
          ${icon('sidebar-disabled')}
      button appearance="auto" buttonStyle="filled"
        ${icon('labelled')}
        text "Labelled" color="light-dark(#ffffff, #000000)"
${looks.map(([id, state, property]) => `      link href="/unvisited"
        ${icon(id)}
          :${state}
            ${property}="#d02080"`).join('\n')}
${presses.map(([id, property]) => `      link href="/unvisited"
        ${id === 'press-raster' ? `image "assets/mark.png" testId="${id}" -exact-tint-color="${authored}"` : icon(id)} press=change
          :active
            ${property}="#d02080"`).join('\n')}
`);
    const built = spawnSync(compiler, ['js', resolve(dir, 'app.contract'), '-o', dir], { encoding: 'utf8' });
    expect(built.status, `build the compiler first: cargo build -p exact-web-js\n${built.stderr || built.error || ''}`).toBe(0);
    const rendered = spawnSync(renderBin, ['--plan', resolve(dir, 'app.plan'), '/'], { encoding: 'utf8' });
    expect(rendered.status, `build the renderer first: cargo build --profile host-dev -p caltrain-web --bin caltrain-render\n${rendered.stderr || rendered.error || ''}`).toBe(0);
    const wasm = JSON.parse(rendered.stdout);
    expect(wasm.error).toBeUndefined();
    const wasmGlue = readFileSync(resolve(root, 'host/web/glue.js'), 'utf8');
    const wasmPaletteListener = glueNode(wasmGlue, node => node.type === 'ExpressionStatement'
      && node.expression.callee?.object?.arguments?.[0]?.value === '(forced-colors: active)' && node);
    const wasmPainter = glueDeclarations(readFileSync(resolve(root, 'host/web/wasm/views.js'), 'utf8'), ['refreshSymbols']);
    const shell = withLook(readFileSync(resolve(root, 'host/web/index.html'), 'utf8'));
    const style = shell.match(/<style>([\s\S]*?)<\/style>/)[1];
    // Chromium's emulated palettes give VisitedText and LinkText the same value.
    // Give :visited a distinct system colour so a mask stuck on LinkText fails.
    const references = `<div style="display:flex">
          ${svg('plain')}
          <a data-view href="/unvisited">${svg('unvisited')}</a>
          <a data-view href="/visited">${svg('visited')}</a>
          <button type="button" data-native data-button-style="bordered" disabled>${svg('disabled')}</button>
          <div role="tablist">
            <${tab(true)}>${svg('selected')}</button>
            <${tab(true)} disabled>${svg('disabled-selected')}</button>
          </div>
          ${svg('authored')}
          <a data-view href="/unvisited"><img src="/assets/color.svg" data-testid="ref-full-colour" alt=""></a>
          <button type="button" style="background-color:${accent}">${svg('accent')}</button>
          <button type="button" data-native data-button-style="filled">${svg('tinted')}</button>
          <img src="/assets/mark.png" data-testid="ref-full-raster" alt="">
          <div role="tablist" data-exact-sidebar-tabs>
            <${tab(true, true)}>${svg('sidebar-selected')}</button>
            <${tab(false, true)}>${svg('sidebar-unselected')}</button>
            <${tab(true, true)} disabled>${svg('sidebar-disabled')}</button>
          </div>
          <button type="button" data-native data-button-style="filled">${svg('labelled')}</button>
          ${linkCases.map(id => `<a data-view href="/unvisited">${svg(id)}</a>`).join('\n')}
        </div>`;
    // `served` is the Rust renderer's document as a page that runs no script shows it, so what the other pages'
    // script adds is in its markup: the sidebar's mark and the references.
    expect(wasm.root.split(' data-testid="sidebar"')).toHaveLength(2);
    const served = wasm.root.replace(' data-testid="sidebar"', ' data-testid="sidebar" data-exact-sidebar-tabs') + references;
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname.slice(1);
      if (['js', 'wasm', 'served'].includes(path)) return new Response(`<!doctype html><style>${style}
        body{margin:0;background:Canvas}
        :is(img,svg)[data-testid]{display:block!important;width:24px!important;height:24px!important}
        #fixture #exact-root a:visited{color:GrayText!important}
        #fixture button > svg{color:inherit;background:transparent;margin:0;padding:0}
        @media not (forced-colors: active) {
          /* A plain tab's ink is the accent. Another ink on the sidebar's tabs leaves the accent of their icons to the shell's rule. */
          #fixture #exact-root [data-exact-sidebar-tabs] > button{color:CanvasText}
          #fixture a[data-view]:has(> svg){color:${accent}}
          #fixture #exact-root :is([data-testid="ref-authored"], [data-testid="ref-tinted"], [data-testid="ref-press-raster"]){color:${authored}}
          #fixture #exact-root :is([data-testid="ref-accent"], [data-testid="ref-labelled"]){color:light-dark(#ffffff, #000000)}
          #fixture #exact-root :is([data-testid="ref-sidebar-selected"], [data-testid="ref-sidebar-unselected"]){color:${accent}}
        }</style>
        ${path === 'js' ? '<link rel="stylesheet" href="/app.css">' : ''}
        <div id="fixture" style="width:max-content"><div id="exact-root">${path === 'js' ? '' : path === 'wasm' ? wasm.root : served}</div></div>
        <template id="reference">${references}</template>
        <script type="module">
          const root = document.getElementById('exact-root');
          ${path === 'js' ? 'const {default: app} = await import("/app.js"); app();' : ''}
          ${path === 'wasm' ? `
            const views = new Map([...root.querySelectorAll('img')].entries()), host = {}, log = () => {};
            ${wasmPainter}
            ${wasmPaletteListener}
            addEventListener('resize', refreshSymbols);
            refreshSymbols();
          ` : ''}
          root.querySelector('[data-testid="sidebar"]').setAttribute('data-exact-sidebar-tabs', '');
          root.append(document.getElementById('reference').content);
          window.ready = true;
        </script>`, { headers: { 'content-type': 'text/html' } });
      const bases = path.startsWith('web/') ? [resolve(root, 'host')] : [dir, import.meta.dir, resolve(root, 'host/web')];
      const file = bases.map(base => resolve(base, path)).find(existsSync);
      return file ? new Response(Bun.file(file)) : new Response('Missing', { status: 404 });
    } });
    browser = await suiteBrowser('chromium');
    const cases = ['plain', 'unvisited', 'visited', 'disabled', 'selected', 'disabled-selected', 'authored', 'full-colour',
      'accent', 'tinted', 'full-raster', 'sidebar-selected', 'sidebar-unselected', 'sidebar-disabled', 'labelled', ...linkCases];
    const mismatches = [];
    // The served page is sampled in forced colours (capture.test.mjs holds what such a page draws in ordinary ones).
    for (const renderer of ['js', 'wasm', 'served']) for (const colorScheme of ['light', 'dark']) {
      const page = await browser.newPage({ colorScheme, contrast: 'no-preference', javaScriptEnabled: renderer !== 'served' });
      try {
        await page.goto(new URL(renderer, server.url).href);
        // The input glue marks the page's pointer as it starts: a press before that paints nothing.
        await page.waitForFunction(renderer => [...document.images].every(i => i.complete && i.naturalWidth)
          && (renderer === 'served' || window.ready && document.querySelector('[data-testid="labelled"]').style.color)
          && (renderer !== 'js' || document.documentElement.hasAttribute('data-exact-input')), renderer);
        const labelled = page.getByTestId('labelled');
        const normalColor = renderer === 'served' ? null : await labelled.evaluate(el => el.style.color);
        const cdp = await page.context().newCDPSession(page);
        await cdp.send('DOM.enable');
        await cdp.send('CSS.enable');
        const { root: { nodeId } } = await cdp.send('DOM.getDocument');
        const force = async (selector, state, count) => {
          const { nodeIds } = await cdp.send('DOM.querySelectorAll', { nodeId, selector });
          expect(nodeIds, selector).toHaveLength(count);
          for (const nodeId of nodeIds) await cdp.send('CSS.forcePseudoState', { nodeId, forcedPseudoClasses: [state] });
        };
        await force('a[href="/visited"]', 'visited', 2);
        const fixture = page.locator('#fixture');
        const compare = async (phase, ids = cases) => {
          const boxes = await fixture.locator(':is(img,svg)[data-testid]').evaluateAll(elements => Object.fromEntries(elements.map(el => {
            const { x, y } = el.getBoundingClientRect();
            return [el.dataset.testid, [Math.ceil(x), Math.ceil(y)]];
          })));
          const { width, data } = decodePng(await fixture.screenshot());
          const pixel = (id, offset) => {
            const [x, y] = boxes[id];
            const at = ((y + offset) * width + x + offset) * 4;
            return [...data.subarray(at, at + 4)].join(',');
          };
          const context = `${renderer} ${colorScheme} ${phase}`;
          if (phase === 'ordinary colours') expect(pixel('ref-sidebar-selected', 6), `${context}: the accent is not a sidebar tab's ink`).not.toBe(pixel('ref-plain', 6));
          if (phase === 'forced colours') {
            const canvas = colorScheme === 'light' ? '255,255,255,255' : '0,0,0,255';
            expect(pixel('ref-plain', 1), context).toBe(canvas);
            expect(pixel('ref-visited', 6), context).not.toBe(pixel('ref-unvisited', 6));
            expect(pixel('ref-disabled', 6), context).not.toBe(pixel('ref-plain', 6));
            // A disabled selected tab is Canvas ink on a GrayText chip, the colour of a disabled button's ink.
            expect(pixel('ref-disabled-selected', 1), context).toBe(pixel('ref-disabled', 6));
            expect(pixel('ref-disabled-selected', 6), context).toBe(canvas);
            if (colorScheme === 'dark') expect(pixel('ref-selected', 6), context).not.toBe(pixel('ref-plain', 6));
            expect(pixel('ref-full-colour', 6), context).toBe('208,32,128,255');
            expect(pixel('ref-full-raster', 6), context).toBe('208,32,128,255');
          }
          for (const id of ids) {
            expect(pixel(`ref-${id}`, 6), `${context} ${id} reference`).not.toBe(pixel(`ref-${id}`, 1));
            for (const offset of id === 'full-colour' ? [6, 1] : [6, 1, 12]) {
              const actual = pixel(id, offset), expected = pixel(`ref-${id}`, offset);
              if (actual !== expected) mismatches.push(`${context} ${id} at ${offset} painted ${actual}, expected ${expected}`);
            }
          }
        };
        if (renderer !== 'served') await compare('ordinary colours');
        await page.emulateMedia({ forcedColors: 'active' });
        expect(await page.evaluate(() => matchMedia('(forced-colors: active)').matches)).toBe(true);
        // A look has a rule for its pseudo-class and one for its held mark (host/web/src/host/looks.rs): both hold here.
        // Only the JS page has the rules: the wasm host writes its own as it runs.
        if (renderer === 'js') for (const [id, state] of looks) {
          await force(`img[data-testid="${id}"]`, state, 1);
          await page.getByTestId(id).evaluate((el, state) => el.setAttribute('data-exact-held', state), state);
        }
        await compare('forced colours');
        if (renderer === 'js') for (const [id, property] of presses) {
          const { x, y, width, height } = await page.getByTestId(id).boundingBox();
          await page.mouse.move(x + width / 2, y + height / 2);
          await page.mouse.down();
          const progress = property === 'color' ? '--exact-press-color-progress' : '--exact-press-background-progress';
          await page.waitForFunction(({ id, progress }) => {
            const el = document.querySelector(`[data-testid="${id}"]`);
            return el.hasAttribute('data-exact-painting') && getComputedStyle(el).getPropertyValue(progress) === '1';
          }, { id, progress });
          await compare('forced colours with pointer down', [id]);
          await page.mouse.move(0, page.viewportSize().height - 1);
          await page.mouse.up();
        }
        if (renderer === 'served') continue;
        // A refresh during forced colours can stamp the forced RGB onto the
        // icon. When forced colours ends, the runtime reads its ordinary title.
        await page.evaluate(() => dispatchEvent(new Event('resize')));
        await page.waitForFunction(color => document.querySelector('[data-testid="labelled"]').style.color !== color, normalColor);
        await page.evaluate(() => {
          window.paletteChanged = new Promise(resolve => matchMedia('(forced-colors: active)').addEventListener('change', resolve, { once: true }));
        });
        await page.emulateMedia({ forcedColors: 'none' });
        await page.evaluate(async () => { await window.paletteChanged; });
        const restored = await labelled.evaluate(el => el.style.color);
        if (restored !== normalColor) mismatches.push(`${renderer} ${colorScheme} labelled after forced colours used ${restored}, expected ${normalColor}`);
      } finally { await page.close(); }
    }
    expect(mismatches).toEqual([]);
  } finally { await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 20000);

test('image rendering inherits and changes live, matching browser sprites at integer and fractional scales', async () => {
  const dir = mkdtempSync(resolve(root, 'target/image-rendering-web-'));
  let browser, server;
  try {
    mkdirSync(resolve(dir, 'assets'));
    writeFileSync(resolve(dir, 'assets/sprite.png'), sprite);
    writeFileSync(resolve(dir, 'app.contract'), `component App
  state mode = "auto"
  action change
    mode = (mode == "auto" ? "crisp-edges" : mode == "crisp-edges" ? "pixelated" : "auto")
  view
    column image-rendering=mode
      button "Change" press=change testId="change"
      image "assets/sprite.png" width=6 height=4 testId="integer"
      image "assets/sprite.png" width=7 height=5 testId="fractional"
      image "assets/sprite.png" width=8 height=3 testId="stretched"
      image "assets/sprite.png" width=7 height=5 image-rendering="auto" testId="own"
`);
    const built = spawnSync(compiler, ['js', resolve(dir, 'app.contract'), '-o', dir], { encoding: 'utf8' });
    expect(built.status, built.stderr).toBe(0);
    const shell = withLook(readFileSync(resolve(root, 'host/web/index.html'), 'utf8'));
    const style = shell.match(/<style>([\s\S]*?)<\/style>/)[1];
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname.slice(1);
      if (!path) return new Response(`<style>${style} body{background:white}</style><link rel="stylesheet" href="/app.css">
        <div id="exact-root"></div><img id="oracle" src="assets/sprite.png" style="display:block;object-fit:fill">
        <script type="module">import app from '/app.js';app();window.ready=true;</script>`, { headers: { 'content-type': 'text/html' } });
      const bases = path.startsWith('web/') ? [resolve(root, 'host')] : [dir, import.meta.dir, resolve(root, 'host/web')];
      const file = bases.map(base => resolve(base, path)).find(existsSync);
      return file ? new Response(Bun.file(file)) : new Response('Missing', { status: 404 });
    } });
    browser = await suiteBrowser();
    for (const dpr of [1, 2]) {
      const page = await browser.newPage({ deviceScaleFactor: dpr });
      try {
        await page.goto(server.url.href);
        await page.waitForFunction(() => window.ready && [...document.images].every(i => i.complete && i.naturalWidth));
        const modes = ['auto', 'crisp-edges', 'pixelated', 'auto'];
        for (const mode of modes) {
          await page.waitForFunction(mode => getComputedStyle(document.querySelector('[data-testid="fractional"]')).imageRendering === mode, mode);
          for (const [id, width, height] of [['integer', 6, 4], ['fractional', 7, 5], ['stretched', 8, 3], ['own', 7, 5]]) {
            const expectedMode = id === 'own' ? 'auto' : mode;
            await page.evaluate(({ width, height, mode }) => Object.assign(document.getElementById('oracle').style, { width: `${width}px`, height: `${height}px`, imageRendering: mode }), { width, height, mode: expectedMode });
            const actual = decodePng(await page.locator(`[data-testid="${id}"]`).screenshot());
            const expected = decodePng(await page.locator('#oracle').screenshot());
            expect([...actual.data], `${id} ${mode} @${dpr}`).toEqual([...expected.data]);
          }
          await page.locator('[data-testid="change"]').click();
        }
      } finally { await page.close(); }
    }
  } finally { await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 60000);

test('tinted rasters fit and position like images through static and bound sources and style updates', async () => {
  const dir = mkdtempSync(resolve(root, 'target/image-position-web-'));
  let browser, server;
  try {
    mkdirSync(resolve(dir, 'assets'));
    const data = new Uint8Array(40 * 40 * 4);
    for (let i = 0; i < data.length; i += 4) { data[i] = 255; data[i + 3] = 255; }
    writeFileSync(resolve(dir, 'assets/bar.png'), encodePng({ width: 40, height: 10, data: data.subarray(0, 40 * 10 * 4) }));
    writeFileSync(resolve(dir, 'assets/square.png'), encodePng({ width: 40, height: 40, data }));
    const squareSymbol = 'symbol:icon||0 0 24 24|M0 0H24V24H0Z|';
    writeFileSync(resolve(dir, 'app.contract'), `component App
  state changed = false
  state invalid = "env(missing) 75%"
  state invalidFallback = "env(missing, bogus) 75%"
  state region = "env(safe-area-inset-left, 90px) top"
  state mixedCaseFit = "CoNtAiN"
  state fallbackFit = "env(missing, none)"
  action change
    changed = not changed
  view
    column
      button "Change" press=change testId="change"
      image "assets/bar.png" width=160 height=80 object-fit="none" object-position=invalid -exact-tint-color="#ff0000" testId="invalid"
      image "assets/bar.png" width=160 height=80 object-fit="none" object-position=(changed ? "7px 11px" : invalidFallback) -exact-tint-color="#ff0000" testId="invalid-fallback"
      image "assets/bar.png" width=160 height=80 object-fit="none" object-position="env(safe-area-inset-left, 90px) top" -exact-tint-color="#ff0000" testId="static"
      image "assets/bar.png" width=160 height=80 object-fit="none" object-position="env(safe-area-inset-left, 90px) top" testId="untinted-region"
      image "assets/bar.png" width=160 height=80 object-fit="none" object-position=region -exact-tint-color="#ff0000" testId="bound-region"
      image (changed ? "assets/bar.png#changed" : "assets/bar.png") width=160 height=80 object-fit=(changed ? mixedCaseFit : "none") object-position=(changed ? "right bottom" : "7px 11px") -exact-tint-color="#ff0000" testId="bound"
      image "assets/bar.png" width=160 height=80 object-fit=(changed ? fallbackFit : "scale-down") object-position=(changed ? "1em 0" : "7px 11px") -exact-tint-color="#ff0000" testId="style" font-size=20
      row width=70 align-items="center"
        image "${squareSymbol}" font-size=(changed ? 40 : 20) flex-shrink=0 testId="sizing-symbol"
        image "assets/square.png" flex=1 min-width=0 height=80 object-fit="scale-down" -exact-tint-color="#ff0000" testId="flex-raster"
      column object-fit="contain" object-position=(changed ? "left top" : "37px 23px") testId="parent"
        image (changed ? "assets/bar.png#changed" : "assets/bar.png") width=160 height=80 -exact-tint-color="#ff0000" testId="bound-default"
        image "assets/bar.png" width=160 height=80 object-fit="none" -exact-tint-color="#ff0000" testId="static-default-position"
        image "assets/bar.png" width=160 height=80 object-fit="none" testId="untinted-default"
        image "${squareSymbol}" width=160 height=80 object-fit="none" testId="symbol-default"
        input placeholder="Name" testId="placeholder"
`);
    const built = spawnSync(compiler, ['js', resolve(dir, 'app.contract'), '-o', dir], { encoding: 'utf8' });
    expect(built.status, built.stderr).toBe(0);
    const shell = withLook(readFileSync(resolve(root, 'host/web/index.html'), 'utf8'));
    const style = shell.match(/<style>([\s\S]*?)<\/style>/)[1];
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname.slice(1);
      if (!path) return new Response(`<style>${style} body{background:white} img{background-color:white}</style><link rel="stylesheet" href="/app.css">
        <div id="exact-root"></div><img id="oracle" src="assets/bar.png" style="display:block;width:160px;height:80px;font-size:20px">
        <script type="module">import app from '/app.js';app();window.ready=true;</script>`, { headers: { 'content-type': 'text/html' } });
      const bases = path.startsWith('web/') ? [resolve(root, 'host')] : [dir, import.meta.dir, resolve(root, 'host/web')];
      const file = bases.map(base => resolve(base, path)).find(existsSync);
      return file ? new Response(Bun.file(file)) : new Response('Missing', { status: 404 });
    } });
    browser = await suiteBrowser();
    const page = await browser.newPage({ deviceScaleFactor: 1, viewport: { width: 840, height: 1400 } });
    await page.goto(server.url.href);
    await page.waitForFunction(() => window.ready && [...document.images].every(i => i.complete && i.naturalWidth));
    await page.locator('[data-testid="parent"]').evaluate(el => el.style.setProperty('--exact-placeholder-color', 'red'));
    const flexSizes = [];
    for (const changed of [false, true, false]) {
      const position = await page.locator('[data-testid="untinted-default"]').evaluate(el => getComputedStyle(el).objectPosition);
      expect(position).toBe('50% 50%');
      const symbolPosition = await page.locator('[data-testid="symbol-default"]').evaluate(el => getComputedStyle(el).maskPosition);
      expect(symbolPosition).toBe('50% 50%');
      await page.waitForFunction(size => {
        const symbol = document.querySelector('[data-testid="sizing-symbol"]');
        return symbol.complete && symbol.naturalWidth === size;
      }, changed ? 40 : 20);
      const raster = decodePng(await page.locator('[data-testid="flex-raster"]').screenshot());
      const redAt = (x, y) => {
        const pixel = (y * raster.width + x) * 4;
        return raster.data[pixel] === 255 && raster.data[pixel + 1] === 0 && raster.data[pixel + 2] === 0;
      };
      let inkWidth = 0, inkHeight = 0;
      for (let x = 0; x < raster.width; x++) if (redAt(x, Math.floor(raster.height / 2))) inkWidth++;
      for (let y = 0; y < raster.height; y++) if (redAt(Math.floor(raster.width / 2), y)) inkHeight++;
      flexSizes.push([raster.width, inkWidth, inkHeight]);
      const cases = [
        ['bound-default', 'fill', '50% 50%'],
        ['static-default-position', 'none', '50% 50%'],
        ['untinted-default', 'none', '50% 50%'],
        ['untinted-region', 'none', 'env(safe-area-inset-left, 90px) top'],
        ['bound-region', 'none', 'env(safe-area-inset-left, 90px) top'],
        ['invalid', 'none', 'env(missing) 75%'],
        ['invalid-fallback', 'none', changed ? '7px 11px' : 'env(missing, bogus) 75%'],
        ['static', 'none', 'env(safe-area-inset-left, 90px) top'],
        ['bound', changed ? 'contain' : 'none', changed ? 'right bottom' : '7px 11px'],
        ['style', changed ? 'none' : 'scale-down', changed ? '1em 0' : '7px 11px'],
      ];
      for (const [id, fit, position] of cases) {
        await page.evaluate(([fit, position]) => Object.assign(document.getElementById('oracle').style, { objectFit: fit, objectPosition: position }), [fit, position]);
        const actual = decodePng(await page.locator(`[data-testid="${id}"]`).screenshot()), expected = decodePng(await page.locator('#oracle').screenshot());
        expect(Buffer.from(actual.data).equals(Buffer.from(expected.data)), `${id}, changed=${changed}`).toBe(true);
      }
      if (flexSizes.length < 3) {
        await page.locator('[data-testid="sizing-symbol"]').evaluate(el => {
          window.symbolLoad = new Promise(resolve => el.addEventListener('load', () => resolve(), { once: true }));
        });
        await page.locator('[data-testid="change"]').click();
        await page.evaluate(async () => {
          await window.symbolLoad;
          await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
        });
        await page.waitForFunction(() => [...document.images].every(i => i.complete && i.naturalWidth));
      }
    }
    expect(flexSizes).toEqual([[50, 40, 40], [30, 30, 30], [50, 40, 40]]);
    expect(await page.locator('[data-testid="placeholder"]').evaluate(el => {
      const oracle = document.createElement('input'); oracle.placeholder = 'Name';
      document.getElementById('exact-root').append(oracle);
      const same = getComputedStyle(el, '::placeholder').color === getComputedStyle(oracle, '::placeholder').color;
      oracle.remove(); return same;
    })).toBe(true);
  } finally { await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 60000);


// #2647: the fit of each tinted picture a commit templates is read once the commit's tree is whole (image-pass.js
// `flush`), not picture by picture between its writes, each of which would bring style up to date. #3006: a picture
// whose fit the build's CSS gives (`fill` and `cover` here) is not read at all; one that fits by its box (`down`) or
// by a value only computed style has (`var`) is, in the frame after a press in every engine on a page that draws no
// symbol, and in its own task for a commit that no reader's input started (`framed`).
for (const engine of ['chromium', 'webkit']) engineTest[engine](`a press that templates tinted pictures reads their fit after its last write, in the frame (${engine})`, async () => {
  const dir = mkdtempSync(resolve(root, 'target/tint-reads-web-'));
  let browser, server;
  try {
    mkdirSync(resolve(dir, 'assets'));
    const data = new Uint8Array(40 * 10 * 4).fill(255);
    writeFileSync(resolve(dir, 'assets/bar.png'), encodePng({ width: 40, height: 10, data }));
    // `down` keeps its source, so that no load of it asks for a pass of its own.
    const picture = (id, rest, source = 'changed ? "assets/bar.png#changed" : "assets/bar.png"') => `      image (${source}) ${rest} -exact-tint-color="#ff0000" testId="${id}"`;
    writeFileSync(resolve(dir, 'app.contract'), `component App
  state changed = false
  state fit = "var(--fit)"
  state armed = false
  state narrow = false
  action change
    changed = not changed
  action contain
    fit = "contain"
  action arm
    armed = true
  action shrink
    narrow = true
  task later when armed
    after(30, shrink)
  view
    column
      button "Change" press=change testId="change"
      button "Contain" press=contain testId="contain"
      button "Arm" press=arm testId="arm"
      view press=change testId="keyed"
        text "Change"
${picture('fill', 'width=40 height=10')}
${picture('cover', 'width=40 height=40 object-fit="cover" object-position="left top"')}
${picture('var', 'width=40 height=40 object-fit=fit')}
${picture('down', 'width=(narrow ? 20 : 80) height=40 object-fit="scale-down"', 'fit == "" ? "assets/bar.png#none" : "assets/bar.png"')}
`);
    const built = spawnSync(compiler, ['js', resolve(dir, 'app.contract'), '-o', dir], { encoding: 'utf8' });
    expect(built.status, built.stderr).toBe(0);
    const style = withLook(readFileSync(resolve(root, 'host/web/index.html'), 'utf8')).match(/<style>([\s\S]*?)<\/style>/)[1];
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname.slice(1);
      if (!path) return new Response(`<style>${style} #exact-root { --fit: cover; }</style><link rel="stylesheet" href="/app.css"><div id="exact-root"></div>
        <script type="module">import app from '/app.js';app();window.ready=true;</script>`, { headers: { 'content-type': 'text/html' } });
      const bases = path.startsWith('web/') ? [resolve(root, 'host')] : [dir, import.meta.dir, resolve(root, 'host/web')];
      const file = bases.map(base => resolve(base, path)).find(existsSync);
      return file ? new Response(Bun.file(file)) : new Response('Missing', { status: 404 });
    } });
    browser = await suiteBrowser(engine);
    const page = await browser.newPage();
    await page.goto(server.url.href);
    // The input piece arrives after the first render, and its sheet asks for a pass over every picture.
    await page.waitForFunction(() => window.ready && document.documentElement.hasAttribute('data-exact-input') && document.images.length === 4 && [...document.images].every(i => i.complete && i.naturalWidth));
    // Each read of a picture's computed style, by its name's first letter, and each write of a mask (`w`), in order,
    // and where the frame after the press calls its callbacks (asked for before the press's commit, so before any the
    // commit asks for).
    await page.evaluate(() => {
      globalThis.order = '';
      const read = window.getComputedStyle, write = CSSStyleDeclaration.prototype.setProperty;
      window.getComputedStyle = function (el, ...rest) { if (el?.localName === 'img') order += el.dataset.testid[0]; return read.call(this, el, ...rest); };
      CSSStyleDeclaration.prototype.setProperty = function (name, ...rest) { if (name === 'mask-image') order += 'w'; return write.call(this, name, ...rest); };
      addEventListener('click', () => requestAnimationFrame(() => { order += '|'; }), true);
    });
    const press = async (changed, click = () => page.click('[data-testid="change"]')) => {
      await click();
      await page.waitForFunction(changed => [...document.images].every(i => i.dataset.testid === 'down' || i.getAttribute('src').endsWith('#changed') === changed && i.complete), changed);
      await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
      return page.evaluate(() => {
        const seen = [order, Object.fromEntries([...document.images].map(i => { const style = getComputedStyle(i); return [i.dataset.testid, [i.style.maskImage, style.maskSize, style.maskPosition].join(' / ')]; }))];
        order = '';
        return seen;
      });
    };
    // `down`'s 40 by 10 file is no larger than its box, so it keeps its own size.
    const fits = changed => {
      const file = `url("assets/bar.png${changed ? '#changed' : ''}")`;
      return { fill: `${file} / 100% 100% / 50% 50%`, cover: `${file} / cover / 0% 0%`, var: `${file} / cover / 50% 50%`, down: 'url("assets/bar.png") / auto / 50% 50%' };
    };
    expect(await press(true)).toEqual(['www|vd', fits(true)]);
    // Enter on a pressable view: the input piece clicks it for the key (input-glue.js).
    expect(await press(false, async () => { await page.focus('[data-testid="keyed"]'); await page.keyboard.press('Enter'); })).toEqual(['www|vd', fits(false)]);
    expect(await press(true, () => page.evaluate(() => document.querySelector('[data-testid="change"]').click()))).toEqual(['wwwvd|', fits(true)]);
    // A fit a pass wrote stays the pass's to write when the picture's own becomes one the build's CSS gives.
    expect(await press(true, () => page.click('[data-testid="contain"]'))).toEqual(['|dv', { ...fits(true), var: 'url("assets/bar.png#changed") / contain / 50% 50%' }]);
    // A script's click in a frame callback, once a timer a press armed is due: the click's handler fires the timer
    // first (events.js), under the press's cause. The frame has called its callbacks, so the pass reads in its own task,
    // before the paint: the timer narrows `down` below its file's width, which changes its fit. The frame after the
    // press's own, whose pass a commit would join. The page's timeouts are held from the press to the click, so the
    // browser cannot fire the timer first, and the callback waits past its 30 ms on the clock the handler samples.
    await page.evaluate(() => {
      globalThis.late = new Promise(done => addEventListener('click', event => {
        if (!event.isTrusted || !event.target.closest('[data-testid="arm"]')) return;
        const timeout = window.setTimeout, held = [];
        window.setTimeout = (...call) => (held.push(call), 0);
        requestAnimationFrame(() => requestAnimationFrame(() => {
          const until = performance.now() + 60, down = document.querySelector('[data-testid="down"]'), read = () => down.getBoundingClientRect().width;
          while (performance.now() < until);
          const before = read();
          order = '';
          document.querySelector('[data-testid="contain"]').click();
          window.setTimeout = timeout;
          for (const call of held) timeout(...call);
          queueMicrotask(() => done([before, read(), order, getComputedStyle(down).maskSize]));
        }));
      }, true));
    });
    await page.click('[data-testid="arm"]');
    expect(await page.evaluate(() => late)).toEqual([80, 20, 'd', 'contain']);
  } finally { await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 60000);

// A fit a breakpoint gives is in a rule no class names (`[data-exact-media]`, media.rs), on its own node or through a
// `style`. The pass reads a picture such a rule can make `scale-down` at every width, so the picture is fitted when
// the window crosses the breakpoint: a 40 by 10 file in an 80 by 40 box keeps its own size (`auto`), where the
// rule's fallback alone (`contain`) would scale it up.
for (const engine of ['chromium', 'webkit']) engineTest[engine](`a tinted picture a breakpoint makes scale-down is fitted on each side of it (${engine})`, async () => {
  const dir = mkdtempSync(resolve(root, 'target/tint-media-web-'));
  let browser, server;
  try {
    mkdirSync(resolve(dir, 'assets'));
    writeFileSync(resolve(dir, 'assets/bar.png'), encodePng({ width: 40, height: 10, data: new Uint8Array(40 * 10 * 4).fill(255) }));
    const picture = (id, rest = '') => `      image (changed ? "assets/bar.png#changed" : "assets/bar.png") ${rest}width=80 height=40 -exact-tint-color="#ff0000" testId="${id}"`;
    const at = query => `\n        @media (${query})\n          object-fit="scale-down"`;
    writeFileSync(resolve(dir, 'app.contract'), `style wide
  @media (min-width: 600px)
    object-fit="scale-down"
component App
  state changed = false
  action change
    changed = not changed
  view
    column
      button "Change" press=change testId="change"
${picture('own')}${at('min-width: 600px')}
${picture('classed', 'class=wide ')}
${picture('below')}${at('max-width: 599px')}
${picture('fixed', 'object-fit="cover" ')}
`);
    const built = spawnSync(compiler, ['js', resolve(dir, 'app.contract'), '-o', dir], { encoding: 'utf8' });
    expect(built.status, built.stderr).toBe(0);
    const style = withLook(readFileSync(resolve(root, 'host/web/index.html'), 'utf8')).match(/<style>([\s\S]*?)<\/style>/)[1];
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname.slice(1);
      if (!path) return new Response(`<style>${style}</style><link rel="stylesheet" href="/app.css"><div id="exact-root"></div>
        <script type="module">import app from '/app.js';app();window.ready=true;</script>`, { headers: { 'content-type': 'text/html' } });
      const bases = path.startsWith('web/') ? [resolve(root, 'host')] : [dir, import.meta.dir, resolve(root, 'host/web')];
      const file = bases.map(base => resolve(base, path)).find(existsSync);
      return file ? new Response(Bun.file(file)) : new Response('Missing', { status: 404 });
    } });
    browser = await suiteBrowser(engine);
    const page = await browser.newPage({ viewport: { width: 800, height: 600 } });
    await page.goto(server.url.href);
    await page.waitForFunction(() => window.ready && document.documentElement.hasAttribute('data-exact-input') && document.images.length === 4 && [...document.images].every(i => i.complete && i.naturalWidth));
    // Each picture's computed mask size, two frames on: a resize's pass has run by then.
    const sizes = () => page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() =>
      done(Object.fromEntries([...document.images].map(i => [i.dataset.testid, getComputedStyle(i).maskSize])))))));
    const wide = { own: 'auto', classed: 'auto', below: '100% 100%', fixed: 'cover' };
    expect(await sizes()).toEqual(wide);
    await page.setViewportSize({ width: 500, height: 600 });
    expect(await sizes()).toEqual({ own: '100% 100%', classed: '100% 100%', below: 'auto', fixed: 'cover' });
    await page.setViewportSize({ width: 800, height: 600 });
    expect(await sizes()).toEqual(wide);
    // A press that changes every source reads the three a breakpoint can fit by their box, and not the fourth.
    await page.evaluate(() => {
      globalThis.reads = '';
      const computed = window.getComputedStyle;
      window.getComputedStyle = function (el, ...rest) { if (el?.localName === 'img') reads += el.dataset.testid[0]; return computed.call(this, el, ...rest); };
    });
    await page.click('[data-testid="change"]');
    await page.waitForFunction(() => [...document.images].every(i => i.getAttribute('src').endsWith('#changed') && i.complete));
    const seen = await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done(reads)))));
    expect([...new Set(seen)].sort().join('')).toBe('bco');
    expect(await page.evaluate(() => Object.fromEntries([...document.images].map(i => [i.dataset.testid, `${i.style.maskImage} ${getComputedStyle(i).maskSize}`]))))
      .toEqual(Object.fromEntries(Object.entries(wide).map(([id, size]) => [id, `url("assets/bar.png#changed") ${size}`])));
  } finally { await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 60000);

// A symbol with no size of its own takes its box from its placeholder, a `data:` picture WebKit loads in a later task:
// one written in a frame's callback is laid out in that frame without it (image-pass.js `framed`).
for (const engine of ['chromium', 'webkit']) engineTest[engine](`a press that changes a tinted picture and shows the page's first symbol lays the symbol out with its placeholder (${engine})`, async () => {
  const dir = mkdtempSync(resolve(root, 'target/first-symbol-web-'));
  let browser, server;
  try {
    mkdirSync(resolve(dir, 'assets'));
    writeFileSync(resolve(dir, 'assets/bar.png'), encodePng({ width: 40, height: 10, data: new Uint8Array(40 * 10 * 4).fill(255) }));
    writeFileSync(resolve(dir, 'app.contract'), `component App
  state changed = false
  action change
    changed = not changed
  view
    column
      button "Change" press=change testId="change"
      image (changed ? "assets/bar.png#changed" : "assets/bar.png") width=40 height=10 -exact-tint-color="#ff0000" testId="tinted"
      image (changed ? "symbol:icon||0 0 48 24|evenodd:M4 4H44V20H4Z|" : "assets/bar.png") testId="symbol"
`);
    const built = spawnSync(compiler, ['js', resolve(dir, 'app.contract'), '-o', dir], { encoding: 'utf8' });
    expect(built.status, built.stderr).toBe(0);
    const style = withLook(readFileSync(resolve(root, 'host/web/index.html'), 'utf8')).match(/<style>([\s\S]*?)<\/style>/)[1];
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname.slice(1);
      if (!path) return new Response(`<style>${style}</style><link rel="stylesheet" href="/app.css"><div id="exact-root"></div>
        <script type="module">import app from '/app.js';app();window.ready=true;</script>`, { headers: { 'content-type': 'text/html' } });
      const bases = path.startsWith('web/') ? [resolve(root, 'host')] : [dir, import.meta.dir, resolve(root, 'host/web')];
      const file = bases.map(base => resolve(base, path)).find(existsSync);
      return file ? new Response(Bun.file(file)) : new Response('Missing', { status: 404 });
    } });
    browser = await suiteBrowser(engine);
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForFunction(() => window.ready && document.documentElement.hasAttribute('data-exact-input') && document.images.length === 2 && [...document.images].every(i => i.complete && i.naturalWidth));
    // With symbols.js already fetched, it arrives in the press's task, before the frame the tinted picture's pass waits for.
    await page.evaluate(() => import('/symbols.js'));
    // After each frame callback and its microtasks: whether the callback gave the picture its placeholder, and the size
    // of the picture it shows where that is the placeholder. Until a new source loads, an image shows the one before
    // it and has its size (HTML, "update the image data": the pending request). A placeholder written in the press's
    // task may load before the frame or after it, which is the browser's to order and is not judged.
    await page.evaluate(() => {
      globalThis.shown = [];
      const symbol = document.querySelector('[data-testid="symbol"]'), frame = window.requestAnimationFrame.bind(window);
      const placeholder = () => symbol.getAttribute('src')?.startsWith('data:') ?? false;
      globalThis.sized = () => symbol.currentSrc.startsWith('data:') && `${symbol.naturalWidth}x${symbol.naturalHeight}`;
      window.requestAnimationFrame = callback => frame(time => {
        const was = placeholder();
        callback(time);
        queueMicrotask(() => shown.push([!was && placeholder(), sized()]));
      });
    });
    await page.click('[data-testid="change"]');
    await page.waitForFunction(() => document.querySelector('[data-testid="symbol"]').complete && sized());
    await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
    const [shown, size] = await page.evaluate(() => [shown, sized()]);
    expect(size).not.toBe('40x10');
    expect(shown.filter(([written, sized]) => written && sized !== size)).toEqual([]);
    // The pass that draws the symbol fits the tinted picture the frame's would have.
    expect(await page.evaluate(() => { const tinted = document.querySelector('[data-testid="tinted"]'); return [tinted.style.maskImage, getComputedStyle(tinted).maskSize]; }))
      .toEqual(['url("assets/bar.png#changed")', '100% 100%']);
  } finally { await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 60000);

test('videos share the UA fit default and authored clears through static and bound rows', async () => {
  const dir = mkdtempSync(resolve(root, 'target/video-fit-web-'));
  let browser, server;
  try {
    writeFileSync(resolve(dir, 'app.contract'), `component App
  state fit = "cover"
  action change
    fit = (fit == "cover" ? "unset" : fit == "unset" ? "" : "cover")
  view
    column
      button "Change" press=change testId="change"
      video preload="none" width=160 height=80 testId="absent"
      video preload="none" width=160 height=80 object-fit="unset" testId="unset"
      video preload="none" width=160 height=80 object-fit="" testId="empty"
      video preload="none" width=160 height=80 object-fit=fit testId="bound"
`);
    const built = spawnSync(compiler, ['js', resolve(dir, 'app.contract'), '-o', dir], { encoding: 'utf8' });
    expect(built.status, built.stderr).toBe(0);
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname.slice(1);
      if (!path) return new Response(`<link rel="stylesheet" href="/app.css"><div id="exact-root"></div>
        <video id="oracle"></video><script type="module">import app from '/app.js';app();window.ready=true;</script>`, { headers: { 'content-type': 'text/html' } });
      const bases = path.startsWith('web/') ? [resolve(root, 'host')] : [dir, import.meta.dir, resolve(root, 'host/web')];
      const file = bases.map(base => resolve(base, path)).find(existsSync);
      return file ? new Response(Bun.file(file)) : new Response('Missing', { status: 404 });
    } });
    browser = await suiteBrowser('chromium');
    const page = await browser.newPage();
    await page.goto(server.url.href);
    await page.waitForFunction(() => window.ready);
    for (const fit of ['cover', 'unset', '', 'cover']) {
      await page.waitForFunction(fit => getComputedStyle(document.querySelector('[data-testid="bound"]')).objectFit === fit, fit === 'cover' ? 'cover' : 'fill');
      const result = await page.evaluate(fit => {
        const oracle = document.getElementById('oracle');
        const reference = value => { oracle.style.objectFit = value; return getComputedStyle(oracle).objectFit; };
        return ['absent', 'unset', 'empty', 'bound'].map((id, i) => [
          getComputedStyle(document.querySelector(`[data-testid="${id}"]`)).objectFit,
          reference(['', 'unset', 'unset', fit || 'unset'][i]),
        ]);
      }, fit);
      expect(result.every(([actual, expected]) => actual === expected), JSON.stringify(result)).toBe(true);
      await page.locator('[data-testid="change"]').click();
    }
  } finally { await browser?.close(); server?.stop(true); rmSync(dir, { recursive: true, force: true }); }
}, 60000);
