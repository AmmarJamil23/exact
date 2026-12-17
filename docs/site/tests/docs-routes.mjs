import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { ogSiteName, site } from '../constants/site.ts';

export function registerDocsRouteTests({ visit, withPage, visitWithTools, headingInView, headTags, headBecomes, getOrigin }) {
  async function openLandingDocs(page) {
    const link = page.getByTestId('landing-docs-link');
    expect(await link.getAttribute('href')).toBe('https://exact.expo.dev/docs');
    await page.route('https://exact.expo.dev/docs', route => route.fulfill({
      status: 302,
      headers: { location: getOrigin() + '/docs' },
    }));
    await link.click();
  }

  test('known moved paths redirect to /docs/... with their redirect banner', () => withPage({}, async page => {
    for (const [from, to] of [
      ['/start-here', '/docs/start'],
      ['/start', '/docs/start'],
      ['/recipes/website', '/docs/start-site'],
    ]) {
      await visit(page, from);
      await page.getByTestId('redirected').waitFor();
      expect([from, new URL(page.url()).pathname]).toEqual([from, to]);
      expect(await page.getByTestId('redirected').innerText()).toContain(from);
    }
  }));

  test('WebMCP pageAt resolves old root paths via redirects and serves /docs as a home page', () => withPage({}, async page => {
    const call = await visitWithTools(page);
    const origin = getOrigin();
    expect((await call('get_page_markdown', { path: '/recipes/website', section: 'routes with parameters' })).value).toStartWith('# Build a website\n## Routes with parameters');
    expect((await call('get_page_markdown', { path: `${site.origin || origin}/recipes/website.md`, section: 'routes with parameters' })).value).toStartWith('# Build a website\n## Routes with parameters');
    expect((await call('get_page_markdown', { path: '/docs', section: '' })).value).toStartWith('# Exact Documentation');
    expect(JSON.parse((await call('get_page_info', { path: '/recipes/website' })).value)).toMatchObject({
      path: '/docs/start-site',
      title: 'Build a website',
    });
    expect(JSON.parse((await call('get_page_info', { path: '/docs/' })).value)).toMatchObject({
      path: '/docs',
      title: 'Exact Documentation',
    });
    for (const [given, value, location] of [
      ['/docs', 'Opened /docs.', '/docs'],
      ['/start', 'Opened /docs/start.', '/docs/start'],
      ['/recipes/website#routes-with-parameters', 'Opened /docs/start-site.', '/docs/start-site#routes-with-parameters'],
      [`${site.origin || origin}/recipes/website.md#routes-with-parameters`, 'Opened /docs/start-site.', '/docs/start-site#routes-with-parameters'],
    ]) {
      expect([given, await call('navigate_page', { path: given })]).toMatchObject([given, { outcome: 'ok', value }]);
      await page.waitForURL(origin + location);
      await page.waitForSelector('html[data-boot-ms]');
      await page.waitForFunction(() => window.offered.length === 6);
    }
    await headingInView(page);
  }));

  test('landing links to the docs and preserves head tags through navigation and Back', () => withPage({}, async page => {
    const readHead = () => page.evaluate(() => {
      const canonical = document.querySelector('link[rel="canonical"]')?.getAttribute('href') ?? null;
      const markdown = document.querySelector('link[rel="alternate"][type="text/markdown"]')?.getAttribute('href') ?? null;
      const siteName = document.querySelector('meta[property="og:site_name"]')?.getAttribute('content') ?? null;
      const raw = document.querySelector('script[type="application/ld+json"]')?.textContent ?? '';
      const graph = raw ? JSON.parse(raw)['@graph'] ?? [] : [];
      const types = graph.map(node => node['@type']);
      const article = graph.find(node => node['@type'] === 'TechArticle');
      const breadcrumbs = graph.find(node => node['@type'] === 'BreadcrumbList')?.itemListElement?.map(item => item.item) ?? [];
      return { canonical, markdown, siteName, types, articleUrl: article?.url ?? null, breadcrumbs };
    });

    await visit(page, '/');
    await page.getByTestId('landing-page').waitFor();
    expect(await page.getByRole('heading', { level: 1, name: 'Exact', exact: true }).count()).toBe(1);
    expect(await page.getByTestId('sidebar-shown').count()).toBe(0);
    expect(await page.evaluate(() => {
      const note = document.querySelector('[data-testid="agent-note"]');
      const box = note?.getBoundingClientRect();
      return {
        ignored: note?.getAttribute('data-markdown-ignore'),
        href: note?.querySelector('a')?.getAttribute('href'),
        hidden: Boolean(box && box.width <= 2 && box.height <= 2),
        overflows: document.documentElement.scrollWidth > window.innerWidth,
      };
    })).toEqual({
      ignored: 'true',
      href: 'https://exact.expo.dev/llms.txt',
      hidden: true,
      overflows: false,
    });
    expect(await readHead()).toEqual({
      canonical: `${site.origin}/`,
      markdown: `${site.origin}/index.md`,
      siteName: ogSiteName('/'),
      types: ['WebSite', 'Organization'],
      articleUrl: null,
      breadcrumbs: [],
    });

    await openLandingDocs(page);
    await page.waitForURL(url => new URL(url).pathname === '/docs');
    await page.getByTestId('home-page').waitFor();
    await page.waitForFunction(expected => document.querySelector('link[rel="alternate"][type="text/markdown"]')?.getAttribute('href') === expected, `${site.origin}/docs.md`);
    expect(await readHead()).toEqual({
      canonical: `${site.origin}/docs`,
      markdown: `${site.origin}/docs.md`,
      siteName: ogSiteName('/docs'),
      types: ['WebSite', 'Organization'],
      articleUrl: null,
      breadcrumbs: [],
    });

    await page.getByTestId('home-card-startHere').click();
    await page.waitForURL('**/docs/start');
    await page.waitForFunction(expected => document.querySelector('link[rel="alternate"][type="text/markdown"]')?.getAttribute('href') === expected, `${site.origin}/docs/start.md`);
    expect(await readHead()).toEqual({
      canonical: `${site.origin}/docs/start`,
      markdown: `${site.origin}/docs/start.md`,
      siteName: ogSiteName('/docs/start'),
      types: ['TechArticle', 'BreadcrumbList', 'WebSite', 'Organization'],
      articleUrl: `${site.origin}/docs/start`,
      breadcrumbs: [`${site.origin}/docs`, `${site.origin}/docs/start`],
    });

    await page.goBack();
    await page.waitForURL(url => new URL(url).pathname === '/docs');
    await page.waitForFunction(expected => document.querySelector('link[rel="alternate"][type="text/markdown"]')?.getAttribute('href') === expected, `${site.origin}/docs.md`);
    expect(await readHead()).toEqual({
      canonical: `${site.origin}/docs`,
      markdown: `${site.origin}/docs.md`,
      siteName: ogSiteName('/docs'),
      types: ['WebSite', 'Organization'],
      articleUrl: null,
      breadcrumbs: [],
    });

    await page.goBack();
    await page.waitForURL(url => new URL(url).pathname === '/');
    await page.waitForFunction(expected => document.querySelector('link[rel="alternate"][type="text/markdown"]')?.getAttribute('href') === expected, `${site.origin}/index.md`);
    expect(await readHead()).toEqual({
      canonical: `${site.origin}/`,
      markdown: `${site.origin}/index.md`,
      siteName: ogSiteName('/'),
      types: ['WebSite', 'Organization'],
      articleUrl: null,
      breadcrumbs: [],
    });
  }));

  test('navigating between / and /docs matches direct-load head tags', () => withPage({}, async page => {
    await visit(page, '/docs');
    const docsHead = await headTags(page);
    await visit(page, '/');
    const rootHead = await headTags(page);
    await openLandingDocs(page);
    await page.waitForURL(url => new URL(url).pathname === '/docs');
    expect(await headBecomes(page, docsHead)).toEqual(docsHead);
    await page.goBack();
    await page.waitForURL(url => new URL(url).pathname === '/');
    expect(await headBecomes(page, rootHead)).toEqual(rootHead);
  }));

  const records = Bun.TOML.parse(readFileSync(new URL('../../../apps/web-fixture/bar-readings.toml', import.meta.url), 'utf8'));
  const lab = Object.values(records.lab).sort((a, b) => Date.parse(b.record.date) - Date.parse(a.record.date))[0];
  const desktop = lab.reading.filter(row => row.profile !== 'mobile_lab');
  const tableValues = page => page.locator('#results tr').evaluateAll(rows => Object.fromEntries(rows.map(row => [
    row.dataset.route, row.querySelector('.median').textContent.trim(),
  ])));
  const expectedValues = (readings, field, digits, unit) => Object.fromEntries(readings.map(row => [
    row.route, row[field] ? row[field].median.toFixed(digits) + unit : '—',
  ]));

  test('landing keeps recorded benchmark values and the docs link without JavaScript', () => withPage({ javaScriptEnabled: false }, async page => {
    await visit(page, '/', false);
    expect(await tableValues(page)).toEqual(expectedValues(desktop, 'lcp', 0, ' ms'));
    expect(await page.getByTestId('landing-page').innerText()).toContain(lab.record.date.slice(0, 10));
    await openLandingDocs(page);
    await page.getByTestId('home-page').waitFor();
  }));

  test('landing chart keyboard controls, theme and mobile layout keep the recorded results accessible', () => withPage({
    viewport: { width: 320, height: 800 }, colorScheme: 'dark', reducedMotion: 'reduce',
  }, async page => {
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await visit(page, '/');
    expect(await tableValues(page)).toEqual(expectedValues(desktop, 'lcp', 0, ' ms'));
    const metrics = page.getByRole('tablist', { name: 'Benchmark metrics' });
    await metrics.getByRole('tab', { selected: true }).focus();
    await page.keyboard.press('ArrowRight');
    expect(await metrics.getByRole('tab', { selected: true }).getAttribute('data-metric')).toBe('lcp-mobile');
    expect(await tableValues(page)).toEqual(expectedValues(lab.reading.filter(row => row.profile === 'mobile_lab'), 'lcp', 0, ' ms'));
    expect(await metrics.getByRole('tab', { selected: true }).evaluate(node => node === document.activeElement)).toBe(true);

    const categories = page.getByRole('tablist', { name: 'Benchmark categories' });
    await categories.getByRole('tab', { name: 'Interaction', exact: true }).click();
    expect(await tableValues(page)).toEqual(expectedValues(desktop, 'pointer-cold', 3, ' ms'));
    await categories.getByRole('tab', { name: 'Weight', exact: true }).click();
    const bar = Bun.TOML.parse(readFileSync(new URL('../../../apps/web-fixture/bar.toml', import.meta.url), 'utf8'));
    expect(await tableValues(page)).toEqual(Object.fromEntries(bar.route.map(route => [
      route.name, lab.byte_reading.documents.find(row => row.document === route.ratchet_document).brotli + ' B',
    ])));
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    expect(await page.evaluate(() => document.getAnimations().filter(animation => animation.playState === 'running').length)).toBe(0);

    const theme = page.getByRole('switch', { name: 'Dark mode' });
    expect(await theme.getAttribute('aria-checked')).toBe('true');
    await theme.click();
    expect(await theme.getAttribute('aria-checked')).toBe('false');
    await page.reload();
    await page.waitForSelector('html[data-landing-ready]');
    expect(await theme.getAttribute('aria-checked')).toBe('false');
    expect(errors).toEqual([]);
  }));
}
