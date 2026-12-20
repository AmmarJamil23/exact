import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { suiteBrowser } from '../../tools/browser/launch.mjs';
import { tool } from '../../tools/browser/paths.mjs';

const root = resolve(import.meta.dir, '../..');
const cli = process.env.EXACT_LIST_MAXIMUM_CLI ?? tool(root, 'exact', ['-p', 'exact-cli', '--bin', 'exact']);
const units = ['px', '%', 'em', 'rem', 'vw', 'vh', 'vmin', 'vmax', 'svw', 'svh', 'lvw', 'lvh', 'dvw', 'dvh'];

let browser, work;
beforeAll(async () => {
  browser = await suiteBrowser('chromium');
  work = mkdtempSync(join(tmpdir(), 'exact-numeric-units-'));
});
afterAll(async () => {
  await browser?.close();
  if (work) rmSync(work, { recursive: true, force: true });
});

function source() {
  const boxes = units.map((unit, i) => `      view width=\`\${size}${unit}\` height=4 font-size=8 testId="slot-${i}"\n` +
    `      view width=(size == 25 ? "25${unit}" : "10${unit}") height=4 font-size=8 testId="literal-${i}"`).join('\n');
  return `component App:
  state size = 10
  action grow:
    size = 25
  action invalid:
    size = -1
  action overflow:
    size = size / 0
  view:
    column width=400:
      button "Grow" press=grow
      button "Invalid" press=invalid
      button "Overflow" press=overflow
${boxes}
`;
}

for (const dev of [false, true]) {
  test(`a numeric slot in each length unit matches its literal in Chrome (dev=${dev})`, async () => {
    const app = join(work, `units-${dev}`), out = join(app, 'out');
    mkdirSync(app);
    writeFileSync(join(app, 'app.json'), '{"name":"Units","app":{"id":"dev.exact.units","name":"Units"}}');
    writeFileSync(join(app, 'app.contract'), source());
    const result = Bun.spawnSync([cli, '--static-web', 'build', app, '--out', out, '--json', ...(dev ? ['--dev'] : [])], { cwd: root });
    expect(result.exitCode, result.stdout.toString() + result.stderr.toString()).toBe(0);
    const html = readFileSync(join(out, 'index.html'), 'utf8');
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: () => new Response(html, { headers: { 'content-type': 'text/html' } }) });
    let page;
    try {
      page = await browser.newPage({ viewport: { width: 800, height: 600 } });
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      await page.goto(server.url.href);
      const widths = kind => page.locator(`[data-testid^="${kind}-"]`).evaluateAll(nodes => nodes.map(n => n.getBoundingClientRect().width));
      const initial = await widths('literal');
      expect(initial).toHaveLength(units.length);
      expect(await widths('slot')).toEqual(initial);
      await page.getByText('Grow').click();
      const grown = await widths('literal');
      expect(grown).toHaveLength(units.length);
      expect(grown.every((width, i) => width > initial[i])).toBe(true);
      expect(await widths('slot')).toEqual(grown);
      for (const action of ['Invalid', 'Overflow']) {
        await page.getByText(action).click();
        expect(await widths('slot'), action).toEqual(grown);
      }
      expect(errors).toEqual([]);
      console.info(JSON.stringify({ dev, units, initial, grown }));
    } finally {
      server.stop(true);
      await page?.context().close();
    }
  });
}
