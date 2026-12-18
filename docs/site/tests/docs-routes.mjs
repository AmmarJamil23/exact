import { expect, test } from 'bun:test';
import { ogSiteName, site } from '../constants/site.ts';

export function registerDocsRouteTests({ visit, withPage, visitWithTools, headingInView, headTags, headBecomes, getOrigin }) {
  test('the home page presents the principles, guide cards and agent resources', () => withPage({}, async page => {
    await visit(page, '/docs');
    const principles = page.getByTestId('principles');
    for (const title of ['Agent native', 'Speed is king', 'Platform native']) {
      expect(await principles.getByText(title, { exact: true }).isVisible()).toBe(true);
    }
    const cards = page.getByTestId('explore-grid').getByRole('link');
    expect(await cards.evaluateAll(links => links.map(a => a.pathname))).toEqual([
      '/docs/start', '/docs/start-site', '/docs/learn/contract-for-humans', '/docs/learn/games', '/docs/modules', '/docs/reference/cli',
    ]);
    expect(await page.getByTestId('for-agents').locator('a[href="/docs/agents#markdown-pages"]').isVisible()).toBe(true);
    await page.getByTestId('all-agent-resources').click();
    await page.waitForURL('**/docs/agents');
    expect(await page.getByTestId('toc').isVisible()).toBe(true);
    await page.getByTestId('page-previous').click();
    await page.waitForURL('**/docs/migrate');
    await page.getByTestId('page-next').click();
    await page.waitForURL('**/docs/agents');
    await page.getByTestId('page-next').click();
    await page.waitForURL('**/docs/agents/contract-card');
    expect(await page.getByTestId('page-next').count()).toBe(0);
    await page.getByTestId('page-previous').click();
    await page.waitForURL('**/docs/agents');
  }));

  test('a chapter opens its guide group and its breadcrumb leads back to the overview', () => withPage({}, async page => {
    await visit(page, '/docs/learn/contract-for-humans/values-and-types#records');
    await headingInView(page, 'h-records');
    expect(await page.getByTestId('crumb-current').innerText()).toBe('Values and types');
    for (const id of ['header-rule', 'updated', 'page-previous', 'page-next', 'edit-page', 'toc-active']) {
      expect(await page.getByTestId(id).isVisible(), id).toBe(true);
    }
    const toggle = page.getByTestId('nav-toggle-contractForHumans');
    const chapter = page.getByTestId('nav-docsLearnContractForHumansValuesAndTypes');
    expect(await chapter.getAttribute('aria-current')).toBe('page');
    await toggle.click();
    expect(await chapter.isVisible()).toBe(false);
    await toggle.click();
    expect(await chapter.isVisible()).toBe(true);
    await page.getByTestId('crumb-Contract: a guide for humans').click();
    await page.waitForURL('**/docs/learn/contract-for-humans');
    expect(await page.getByTestId('nav-contractForHumans').getAttribute('aria-current')).toBe('page');
  }));

  test('phone readers can open search and follow a menu link', () => withPage({ viewport: { width: 390, height: 844 } }, async page => {
    await visit(page, '/docs');
    await page.getByTestId('search-bar').click();
    await page.getByTestId('search-input').waitFor();
    await page.keyboard.press('Escape');
    await page.getByTestId('menu').click();
    expect(await page.getByTestId('menu-tab-reference').isVisible()).toBe(true);
    await page.getByTestId('menu-nav-startHereSite').click();
    await page.waitForURL('**/docs/start-site');
    expect(await page.getByTestId('site-menu').isVisible()).toBe(false);
    expect(await page.getByTestId('page-actions').isVisible()).toBe(true);
  }));

  test('an unknown path suggests related pages', () => withPage({}, async page => {
    await visit(page, '/missing-website');
    await page.getByTestId('not-found').waitFor();
    await page.getByTestId('suggestions').locator('a[href="/docs/start-site"]').waitFor();
  }));

  test('a negative vote offers the page issue link and a positive vote only thanks the reader', () => withPage({}, async page => {
    await visit(page, '/docs/start-site/');
    await page.getByTestId('helpful-yes').click();
    expect(await page.getByTestId('helpful-thanks').innerText()).toBe('Thanks for the feedback.');
    expect(await page.getByTestId('helpful-issue').count()).toBe(0);
    expect(await page.getByTestId('helpful-no').count()).toBe(0);
    await page.reload();
    await page.getByTestId('helpful-no').click();
    const url = new URL(await page.getByTestId('helpful-issue').getAttribute('href'));
    expect(url.searchParams.get('body')).toContain('/docs/start-site');
  }));

  test('the component gallery renders article blocks and opens the linked guide', () => withPage({}, async page => {
    await visit(page, '/dev-components');
    for (const id of ['filetree', 'step-3', 'callout-note', 'callout-tip', 'callout-warning', 'diff-add', 'diff-del', 'image-caption']) {
      expect(await page.getByTestId(id).first().isVisible(), id).toBe(true);
    }
    expect(await page.getByTestId('code-title').allInnerTexts()).toContain('app.json');
    const detail = page.getByText('The plan is baked at build', { exact: false });
    expect(await detail.isVisible()).toBe(false);
    await page.getByTestId('collapsible-details-0').click();
    expect(await detail.isVisible()).toBe(true);
    const tabs = page.getByTestId('terminal');
    expect(await tabs.nth(0).isVisible()).toBe(true);
    expect(await tabs.nth(1).isVisible()).toBe(false);
    await page.getByTestId('tab-tabs-0-1').click();
    expect(await tabs.nth(1).isVisible()).toBe(true);
    expect(await tabs.nth(0).isVisible()).toBe(false);
    await page.getByTestId('image-zoom').click();
    expect(await page.getByTestId('image-dialog').isVisible()).toBe(true);
    await page.getByTestId('image-close').click();
    expect(await page.getByTestId('image-dialog').isVisible()).toBe(false);
    expect(await page.getByTestId('card-Contract for humans').getAttribute('href')).toBe('/docs/learn/contract-for-humans');
    await page.getByTestId('card-Start here').click();
    await page.waitForURL('**/docs/start');
    await page.getByTestId('h-install-exact').waitFor();
  }));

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

  test('reference bookmarks open the entry in its group and keep the query', () => withPage({}, async page => {
    for (const [guide, anchor, group] of [
      ['cli', 'check', '/check-format-and-fix'],
      ['cli', 'studio-edit', '/studio-scenarios'],
      ['diagnostics', 'sessionno-target', '/sessions'],
      ['cli', 'build-for-the-web', ''],
    ]) {
      const path = `/docs/reference/${guide}`;
      const suffix = `?source=bookmark#${anchor}`;
      await visit(page, path + suffix);
      const { pathname, search, hash } = new URL(page.url());
      expect(pathname + search + hash).toBe(path + group + suffix);
      await headingInView(page, `h-${anchor}`);
    }
  }));

  test('the migration guide links directly to the command and its place in the contents', () => withPage({}, async page => {
    await visit(page, '/docs/migrate');
    const link = page.getByTestId('article-body').getByRole('link', { name: 'CLI reference' });
    const href = '/docs/reference/cli/set-up-and-develop#migrate';
    expect(await link.getAttribute('href')).toBe(href);
    await link.click();
    await headingInView(page, 'h-migrate');
    expect(await page.locator('#toc-list a').allTextContents()).toEqual(['setup', 'update', 'dev', 'module', 'migrate']);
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

  test('the landing page respects reduced motion and remembers its theme', () => withPage({ reducedMotion: 'reduce', colorScheme: 'light' }, async page => {
    await visit(page, '/');
    expect(await page.locator('#landing > :last-child').getAttribute('data-testid')).toBe('agent-prompt');
    expect(await page.locator('#landing-wordmark svg, #landing-copy').evaluateAll(elements =>
      elements.map(el => getComputedStyle(el).animationName)
    )).toEqual(['none', 'none']);
    const toggle = page.getByRole('switch', { name: 'Dark mode' });
    expect(await toggle.getAttribute('aria-checked')).toBe('false');
    await toggle.click();
    await visit(page, '/');
    expect(await toggle.getAttribute('aria-checked')).toBe('true');
    expect(await page.locator('html').getAttribute('data-theme')).toBe('dark');
  }));

  test('the Exact landing page copies the app prompt and Start here opens the docs homepage', () => withPage({}, async page => {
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
    await page.getByTestId('root-placeholder').waitFor();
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

    const markdown = await Bun.file(new URL('../pages/root.md', import.meta.url)).text();
    const prompt = markdown.match(/^```prompt [^\n]*\n([\s\S]*?)\n```$/m)[1];
    const card = page.getByTestId('agent-prompt');
    expect(await card.getByRole('heading', { name: 'Try it', exact: true }).count()).toBe(1);
    expect(prompt).not.toContain('\n');
    expect(await card.evaluate(el => el.getBoundingClientRect().width)).toBe(await page.locator('#landing-intro').evaluate(el => el.getBoundingClientRect().width));
    expect(await card.getByTestId('agent-prompt-text').textContent()).toBe(prompt);
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', { value: { writeText: async text => { window.copiedPrompt = text; } } });
    });
    await page.getByRole('button', { name: 'Copy prompt' }).click();
    await page.getByRole('button', { name: 'Copied', exact: true }).waitFor();
    expect(await page.evaluate(() => window.copiedPrompt)).toBe(prompt);

    await page.getByRole('link', { name: 'Start here' }).click();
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
    await page.getByTestId('placeholder-docs-link').click();
    await page.waitForURL(url => new URL(url).pathname === '/docs');
    expect(await headBecomes(page, docsHead)).toEqual(docsHead);
    await page.goBack();
    await page.waitForURL(url => new URL(url).pathname === '/');
    expect(await headBecomes(page, rootHead)).toEqual(rootHead);
  }));
}
