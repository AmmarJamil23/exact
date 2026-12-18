import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { ogSiteName, site } from '../constants/site.ts';

export function registerDocsRouteTests({ visit, withPage, visitWithTools, headingInView, headTags, headBecomes, getOrigin }) {
  async function openLandingDocs(page, checkVisible = false) {
    const link = page.getByTestId('landing-docs-link');
    expect((await link.innerText()).trim()).toBe('Get started');
    expect(await link.getAttribute('href')).toBe('https://exact.expo.dev/docs');
    await page.route('https://exact.expo.dev/docs', route => route.fulfill({
      status: 302,
      headers: { location: getOrigin() + '/docs' },
    }));
    if (checkVisible) {
      await link.hover();
      await page.mouse.down();
      try {
        const opacity = await link.evaluate(async node => {
          const samples = [];
          for (let frame = 0; frame < 4; frame++) {
            await new Promise(requestAnimationFrame);
            for (const element of [node, ...node.querySelectorAll('span,svg')]) {
              let visible = 1;
              for (let parent = element; parent; parent = parent.parentElement) visible *= Number(getComputedStyle(parent).opacity);
              samples.push(visible);
            }
          }
          return samples;
        });
        expect(opacity.every(value => value === 1)).toBe(true);
      } finally { await page.mouse.up(); }
    } else {
      await link.click();
    }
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

  test('landing links to the docs and preserves head tags through navigation and Back', () => withPage({ viewport: { width: 1440, height: 180 }, reducedMotion: 'no-preference' }, async page => {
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
    const learnMore = page.getByRole('link', { name: 'Learn more', exact: true });
    const labelAndCaretOpacity = node => [...node.children].map(element => {
      let opacity = 1;
      for (let parent = element; parent; parent = parent.parentElement) opacity *= Number(getComputedStyle(parent).opacity);
      return opacity;
    });
    expect(await learnMore.evaluate(labelAndCaretOpacity)).toEqual([0, 0]);
    await learnMore.scrollIntoViewIfNeeded();
    await page.waitForFunction(() => document.querySelector('.learn-more').classList.contains('text-shown'));
    await learnMore.evaluate(node => Promise.all(node.getAnimations().map(animation => animation.finished)));
    expect(await learnMore.evaluate(labelAndCaretOpacity)).toEqual([1, 1]);
    await page.setViewportSize({ width: 1440, height: 900 });
    await learnMore.click();
    await page.waitForURL('**/#principles');
    await page.waitForFunction(() => {
      const heading = document.querySelector(':target h2');
      return heading && heading.getBoundingClientRect().bottom <= innerHeight;
    });
    expect(await page.locator(':target h2, :target p').evaluateAll(nodes =>
      nodes.every(node => [node, ...node.querySelectorAll('*')].every(el => el.checkVisibility({ opacityProperty: true })))
    )).toBe(true);
    for (const name of ['Web', 'iOS', 'Android']) {
      expect(await page.locator('.platforms').getByRole('img', { name, exact: true }).count()).toBe(1);
    }
    expect(await page.getByRole('heading', { level: 1, name: 'Exact', exact: true }).count()).toBe(1);
    expect(await page.getByTestId('sidebar-shown').count()).toBe(0);
    const links = page.locator('.repository, .actions a, footer a');
    const underlined = nodes => nodes.flatMap(link => [link, ...link.querySelectorAll('span')])
      .filter(node => getComputedStyle(node).textDecorationLine.includes('underline'))
      .map(node => node.textContent.trim());
    expect(await links.evaluateAll(underlined)).toEqual([]);
    for (const link of await links.all()) {
      await link.hover();
      expect(await links.evaluateAll(underlined)).toEqual([]);
    }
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

    await openLandingDocs(page, true);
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
    const analytics = tags => tags.find(tag => tag.includes('/assets/analytics.'));
    expect(analytics(docsHead)).toBeDefined();
    expect(analytics(rootHead)).toBe(analytics(docsHead));
    expect(docsHead.some(tag => tag.includes('/assets/landing/'))).toBe(false);
    await openLandingDocs(page);
    await page.waitForURL(url => new URL(url).pathname === '/docs');
    expect(await headBecomes(page, docsHead)).toEqual(docsHead);
    await page.goBack();
    await page.waitForURL(url => new URL(url).pathname === '/');
    expect(await headBecomes(page, rootHead)).toEqual(rootHead);
  }));

  const chart = page => page.locator('#results tr').evaluateAll(rows =>
    rows.map(row => [row.cells[0].textContent.trim(), row.cells[2].textContent.trim()]));
  const medians = [['Home', '76 ms'], ['Article', '168 ms']];
  const reportPath = '/assets/landing/conduit-current.md';
  const runDetails = [
    'December 17, 2026', 'cb6896b', '15 cold loads per page', 'Chrome 159', 'Apple M4 Pro',
    '40 ms', 'Computed Brotli size', '111,983 bytes',
  ];

  test('landing keeps the dated Conduit results and docs link without JavaScript', () => withPage({ javaScriptEnabled: false }, async page => {
    await visit(page, '/', false);
    expect(await page.getByRole('link', { name: 'Learn more', exact: true }).evaluate(node => getComputedStyle(node).opacity)).toBe('1');
    expect(await chart(page)).toEqual(medians);
    expect(await page.getByRole('radio').count()).toBe(0);
    const text = await page.locator('.benchmarks').innerText();
    for (const detail of runDetails) expect(text).toContain(detail);
    expect(await page.getByRole('link', { name: 'View the Conduit report' }).getAttribute('href')).toBe(reportPath);
    const report = await page.request.get(new URL(reportPath, page.url()).href);
    expect(report.ok()).toBe(true);
    expect(await report.text()).toContain('# Exact Conduit measurements');
    expect(await page.getByRole('switch', { name: 'Dark mode' }).count()).toBe(0);
    await openLandingDocs(page);
    await page.getByTestId('home-page').waitFor();
  }));

  test('landing Markdown gives the same LCP measurements, size and report link', () => {
    const markdown = readFileSync(new URL('../dist/index.md', import.meta.url), 'utf8');
    for (const detail of runDetails) expect(markdown).toContain(detail);
    expect(markdown).toContain('| Home | 76 ms | 64 ms | 76 ms |');
    expect(markdown).toContain('| Article | 168 ms | 164 ms | 176 ms |');
    expect(markdown).toContain(`[View the Conduit report](${site.origin}${reportPath})`);
  });

  test('landing chart keyboard controls, theme and mobile layout keep the recorded results accessible', () => withPage({
    viewport: { width: 320, height: 800 }, colorScheme: 'dark', reducedMotion: 'reduce',
  }, async page => {
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await visit(page, '/');
    expect(await page.getByRole('link', { name: 'Learn more', exact: true }).evaluate(node => getComputedStyle(node).opacity)).toBe('1');
    expect(await chart(page)).toEqual(medians);
    const median = page.getByRole('radio', { name: 'Median' });
    expect(await median.isChecked()).toBe(true);
    await median.focus();
    await page.keyboard.press('ArrowRight');
    expect(await page.getByRole('radio', { name: 'Minimum' }).isChecked()).toBe(true);
    expect(await chart(page)).toEqual([['Home', '64 ms'], ['Article', '164 ms']]);
    await page.getByRole('radio', { name: 'Maximum' }).check();
    expect(await chart(page)).toEqual([['Home', '76 ms'], ['Article', '176 ms']]);
    const widths = await page.locator('#results .bar').evaluateAll(bars => bars.map(bar => bar.getBoundingClientRect().width));
    expect(widths[1]).toBeGreaterThan(0);
    expect(widths[0] / widths[1]).toBeCloseTo(76 / 176, 2);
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
