// Issue #3610: an unnamed navigation root carries the empty Back name (`navigationBack=""`), and an
// `id` whose value is empty is no id (DOM Standard, "ID"), so the empty name names no control. The
// browser's Back, the app bar's Back and a sheet's Escape then go back as for a route that declares
// none (LLP 1115 D5) and never press a button whose computed `id` is "".
import { beforeAll, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { open } from '../../../scripts/agent.mjs';
import { chromium, webNeeds } from '../../../scripts/agent-launch.mjs';
import { resolveApp } from '../../../scripts/app.mjs';
import { need } from '../../../scripts/coverage.mjs';
import { EXE } from '../../../scripts/paths.mjs';
import { builtContract } from '../../../scripts/tools.mjs';
import { webCompilerFrom } from '../../web-js/module.mjs';
import { serveBuildTree } from '../serve.mjs';

const ROOT = resolve(import.meta.dir, '../../..');
const contractBin = resolve(process.env.CARGO_TARGET_DIR ?? resolve(ROOT, 'target'), 'debug', `contract${EXE}`);

function compilePlan(sourcePath, planPath) {
  const compiler = builtContract(process.env, { debug: contractBin });
  expect(compiler, 'contract binary built in beforeAll').toBeTruthy();
  const built = spawnSync(compiler.cmd, [...compiler.pre, 'build', sourcePath, '-o', planPath], {
    cwd: ROOT,
    env: compiler.env,
    encoding: 'utf8',
  });
  expect(built.status, built.stderr).toBe(0);
}

// The issue's page, with routes that reach every Back path: a pushed route whose header holds the
// button and gets the app bar's Back, a sheet for Escape, and a `closedby="none"` sheet pushed alone
// or over `/middle` in one action. `idProp` is each button's `id`: the issue's, empty while `named`
// is false, or none at all (`NO_ID`). `rootBack` names the root's Back control; `withNavigate` adds
// a root `navigate` handler that follows the URL.
const EMPTY_ID = 'id=(named ? "photo" : "")';
const NO_ID = '';
const pageSource = ({ idProp = EMPTY_ID, rootBack = '', withNavigate = false } = {}) => `routes nav
  home "/"
  next "/next"
  bar "/bar"
  middle "/middle"
  sheet "/sheet"
  locked "/locked"

component EmptyBack
  state named = false
  state locked = false
  state zooms = 0
  action zoom
    zooms = zooms + 1
  action toggleNamed
    named = not named
  action toggleLocked
    locked = not locked
  action openLockedDeep
    nav = push(push(nav, "/middle"), "/locked")
  action goHome
    nav = go(nav, "/")${withNavigate ? `
  action follow(url: string)
    nav = go(nav, url)` : ''}
  view
    main testId="root" navigationKey=\`\${top(nav).id}\`${rootBack ? ` navigationBack="${rootBack}"` : ''}${withNavigate ? ' navigate=follow' : ''} width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\` navigationPresentation=(e.name == "sheet" || e.name == "locked" ? "modal" : "push") closedby=(e.name == "locked" ? "none" : "closerequest") position="absolute" inset=0 padding=16 gap=12
          if e.name == "bar"
            header display="flex" align-items="center"
              text "Detail" role="heading" aria-level=1
              button press=zoom disabled=locked ${idProp} testId="header-photo"
                text "Photo"
          text \`route \${e.name}, zooms \${zooms}\` testId="route"
          if e.name == "home"
            link href="/next" testId="card"
              text "Open the next page"
            link href="/bar" testId="open-bar"
              text "Open the bar page"
            link href="/sheet" testId="open-sheet"
              text "Open the sheet"
            link href="/locked" testId="open-locked"
              text "Open the locked sheet"
            button press=openLockedDeep testId="open-locked-deep"
              text "Open middle and locked sheet"
            button press=toggleNamed testId="toggle-named"
              text "Toggle named"
            button press=toggleLocked testId="toggle-locked"
              text "Toggle locked"
          else
            button press=zoom disabled=locked ${idProp} testId="photo"
              text "Photo (press to zoom)"
            button press=toggleNamed testId="toggle-named-sub"
              text "Toggle named"
            button press=goHome testId="go-home"
              text "Go home"
`;

// A two-tab app whose first tab's `/detail` holds a disabled button with `detailId` as its `id`
// while the second tab is selected: selecting the first again and pressing the browser's Back
// undoes the tab switch, one entry down.
const tabbedSource = ({ detailId, rootBack = '', withNavigate = false }) => `routes nav
  tab home "/"
    detail "/detail"
  tab other "/other"

component Tabbed
  state named = false
  state zooms = 0
  state navigated = 0
  action zoom
    zooms = zooms + 1
  action pick(name: string)
    nav = select(nav, name)${withNavigate ? `
  action follow(url: string)
    navigated = navigated + 1
    nav = go(nav, url)` : ''}
  view
    main testId="root" navigationKey=\`\${top(nav).id}\`${rootBack ? ` navigationBack="${rootBack}"` : ''}${withNavigate ? ' navigate=follow' : ''} width="100%" height="100%" display="flex" flex-direction="column"
      column flex=1 min-height=0 position="relative"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=\`panel-\${t.name}\` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=\`\${e.id}\` position="absolute" inset=0 padding=16 gap=12
                text \`route \${e.name}, zooms \${zooms}, nav \${navigated}\` testId="route"
                if e.name == "home"
                  link href="/detail" testId="open-detail"
                    text "Open detail"
                else if e.name == "detail"
                  button press=zoom disabled=true ${detailId} testId="detail-back"
                    text "Back"
                  button press=pick("other") testId="detail-to-other"
                    text "Go to other tab"
      row role="tablist" aria-label="Tabs"
        button role="tab" aria-controls="panel-home" aria-selected=(nav.tab == "home") press=pick("home") testId="tab-home"
          text "Home"
        button role="tab" aria-controls="panel-other" aria-selected=(nav.tab == "other") press=pick("other") testId="tab-other"
          text "Other"
`;

async function withApp(runtime, webDist, source, run) {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-empty-id-back-'));
  let server;
  try {
    const src = resolve(dir, 'app.contract');
    writeFileSync(src, source);
    let options;
    if (runtime === 'JS') {
      writeFileSync(
        resolve(dir, 'app.json'),
        JSON.stringify({ name: 'Empty Back', app: { id: 'test.empty.back', name: 'Empty Back' }, host: { web: {} } }),
      );
      const out = resolve(dir, 'dist');
      const build = spawnSync(
        process.execPath,
        ['host/web-js/build.mjs', 'empty-back', '--out', out, '--render', 'none'],
        { cwd: ROOT, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8' },
      );
      expect(build.status, build.stderr).toBe(0);
      server = createServer((req, res) => serveBuildTree(out, req, res));
      await new Promise(ok => server.listen(0, '127.0.0.1', ok));
      options = { app: dir, url: `http://127.0.0.1:${server.address().port}/` };
    } else {
      const plan = resolve(dir, 'app.plan');
      compilePlan(src, plan);
      options = { plan, webDist: resolve(webDist) };
    }
    const s = await open({ host: 'web', browser: 'chrome', ...options });
    try {
      await run(s);
    } finally {
      await s.close();
    }
  } finally {
    server?.close();
    rmSync(dir, { recursive: true, force: true });
  }
}

const routeText = s =>
  s.carrier.evaluate(`(() => {
    const nav = document.querySelector('[navigationback]');
    const key = nav?.getAttribute('navigationkey');
    const route = [...document.querySelectorAll('[navigationkey]')].find(el => el !== nav && el.getAttribute('navigationkey') === key);
    return route?.querySelector('[data-testid="route"]')?.textContent ?? '';
  })()`);
const barBack = s =>
  s.carrier.evaluate(`(() => {
    const header = [...document.querySelectorAll('main > [navigationkey]')].at(-1)?.querySelector(':scope > header');
    const back = header?.shadowRoot?.querySelector('button[part="back"]');
    if (!back || back.hidden) return false;
    back.click();
    return true;
  })()`);

// The browser's Back, the app bar's Back and a sheet's Escape, each from the home route, each
// expected to land on home with `zooms` unchanged.
async function backThreeWays(s, zooms) {
  await s.tap('card');
  await s.clock('settle');
  expect(await routeText(s)).toBe(`route next, zooms ${zooms}`);
  await expect(s.tap('route', { history: -1 })).rejects.toThrow('history target is not the navigation root');
  await s.tap('root', { history: -1 });
  await s.clock('settle');
  expect(await routeText(s)).toBe(`route home, zooms ${zooms}`);

  await s.tap('open-bar');
  await s.clock('settle');
  // The header's empty-id button stays an ordinary action beside the app bar's Back.
  await s.tap('header-photo');
  await s.clock('settle');
  expect(await routeText(s)).toBe(`route bar, zooms ${zooms + 1}`);
  expect(await barBack(s)).toBe(true);
  await s.clock('settle');
  expect(await routeText(s)).toBe(`route home, zooms ${zooms + 1}`);

  await s.tap('open-sheet');
  await s.clock('settle');
  expect(await routeText(s)).toBe(`route sheet, zooms ${zooms + 1}`);
  await s.type('root', { key: 'Escape' });
  await s.clock('settle');
  expect(await routeText(s)).toBe(`route home, zooms ${zooms + 1}`);
}

// Each Back the page offers, taken from home in turn, and what it left shown; `toggle-locked` disables
// the buttons for the last three. A Back that keeps its route is followed by the route's way home.
async function backTrace(s) {
  const trace = [];
  const steps = [
    ['card', 'back'], ['open-bar', 'bar'], ['open-sheet', 'back'], ['open-sheet', 'Escape'],
    ['open-locked', 'back'], ['open-locked', 'Escape'], ['open-locked-deep', 'back'],
    ['toggle-locked', null], ['card', 'back'], ['open-bar', 'bar'], ['open-sheet', 'Escape'],
  ];
  for (const [open, way] of steps) {
    await s.tap(open);
    await s.clock('settle');
    if (way === null) continue;
    let pressed = true;
    if (way === 'back') await s.tap('root', { history: -1 });
    else if (way === 'bar') pressed = await barBack(s);
    else await s.type('root', { key: way });
    await s.clock('settle');
    trace.push(`${open} ${pressed ? way : 'no bar Back'}: ${await routeText(s)} at ${await s.carrier.evaluate('location.pathname')}`);
    if (!(await routeText(s)).startsWith('route home,')) {
      await s.tap('go-home');
      await s.clock('settle');
    }
  }
  return trace;
}

const runtimes = [
  ['JS', true],
  ['wasm', process.env.EXACT_WEB_DIST],
].map(([runtime, webDist]) => {
  const missingDist = runtime === 'wasm' && !webDist;
  const why = missingDist
    ? 'no wasm web dist: name one with EXACT_WEB_DIST'
    : chromium({ needs: runtime === 'wasm' ? webNeeds(resolveApp(undefined, { useOutput: false })) : [] }).unavailable;
  return { runtime, webDist, why, check: need(missingDist ? 'fixture' : 'chrome', why) };
});

// Build compiler binaries once outside every browser test's own timeout so a cold `target/` never fails a test.
beforeAll(async () => {
  const pkgs = [];
  if (!runtimes[0].why && !webCompilerFrom()) pkgs.push('-p', 'exact-web-js', '--bin', 'exact-web-js');
  if (!runtimes[1].why && !builtContract(process.env, { debug: contractBin })) pkgs.push('-p', 'contract', '--bin', 'contract');
  if (!pkgs.length) return;
  const built = Bun.spawn(['cargo', 'build', '-q', ...pkgs], { cwd: ROOT, stdout: 'pipe', stderr: 'pipe' });
  const [status, stderr] = await Promise.all([built.exited, new Response(built.stderr).text()]);
  expect(status, stderr).toBe(0);
}, 600000);

for (const { runtime, webDist, check } of runtimes) {
  check(`${runtime}: Back on an unnamed root presses no button whose id is empty`, () =>
    withApp(runtime, webDist, pageSource(), async s => {
      await backThreeWays(s, 0);
      // The same page with the id \`photo\` and still no Back control named.
      await s.tap('toggle-named');
      await s.clock('settle');
      await backThreeWays(s, 1);
    }), 120000);

  check(`${runtime}: every Back goes as it does for the same button with no id at all`, async () => {
    // An empty `id` is no id: with and without the root's `navigate`, the browser's Back, the app bar's
    // Back and Escape, from a pushed route, a sheet and a `closedby="none"` sheet, enabled or disabled,
    // leave what the page with no `id` on the button leaves, and press nothing.
    for (const withNavigate of [false, true]) {
      const traces = [];
      for (const idProp of [EMPTY_ID, NO_ID]) {
        await withApp(runtime, webDist, pageSource({ idProp, withNavigate }), async s => traces.push(await backTrace(s)));
      }
      expect(traces[0]).toEqual(traces[1]);
      expect(traces[0]).toContain('open-locked back: route locked, zooms 0 at /locked');
      expect(traces[0]).toContain('open-locked Escape: route locked, zooms 0 at /locked');
      for (const step of traces[0]) expect(step).toContain('zooms 0');
    }
  }, 240000);

  check(`${runtime}: navigationBack="photo" presses id="photo", pops without it and refuses it disabled`, () =>
    withApp(runtime, webDist, pageSource({ rootBack: 'photo' }), async s => {
      await s.tap('toggle-named');
      await s.clock('settle');
      await s.tap('card');
      await s.clock('settle');
      // Pressing the named control zooms and keeps the route.
      await s.tap('root', { history: -1 });
      await s.clock('settle');
      expect(await routeText(s)).toBe('route next, zooms 1');
      // With its id now "", the route declares no control and Back pops.
      await s.tap('toggle-named-sub');
      await s.clock('settle');
      await s.tap('root', { history: -1 });
      await s.clock('settle');
      expect(await routeText(s)).toBe('route home, zooms 1');
      // A disabled control refuses Back.
      await s.tap('toggle-named');
      await s.tap('toggle-locked');
      await s.clock('settle');
      await s.tap('card');
      await s.clock('settle');
      await s.tap('root', { history: -1 });
      await s.clock('settle');
      expect(await routeText(s)).toBe('route next, zooms 1');
    }), 120000);

  check(`${runtime}: browser Back undoing a tab switch presses a named disabled control, never an empty id`, async () => {
    // Unheard, a Back one entry down presses the root's named control, which refuses when disabled; with
    // `navigate`, or on an unnamed root, it undoes the tab switch, whether the disabled button's `id` is
    // empty or absent.
    for (const [rootBack, detailId, withNavigate, expectedRoute, expectedPath] of [
      ['back', 'id="back"', false, 'route detail, zooms 0, nav 0', '/detail'],
      ['back', 'id="back"', true, 'route other, zooms 0, nav 2', '/other'],
      ['', EMPTY_ID, false, 'route other, zooms 0, nav 0', '/other'],
      ['', NO_ID, false, 'route other, zooms 0, nav 0', '/other'],
    ]) {
      await withApp(runtime, webDist, tabbedSource({ detailId, rootBack, withNavigate }), async s => {
        await s.tap('open-detail');
        await s.clock('settle');
        await s.tap('detail-to-other');
        await s.clock('settle');
        await s.tap('tab-home');
        await s.clock('settle');
        await s.tap('root', { history: -1 });
        await s.clock('settle');
        expect(await routeText(s)).toBe(expectedRoute);
        expect(await s.carrier.evaluate('location.pathname')).toBe(expectedPath);
      });
    }
  }, 240000);
}
