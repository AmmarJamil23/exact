import { readFileSync } from 'node:fs';

const report = '/assets/landing/conduit-current.md';
const reportLabel = 'View the Conduit report';

// The generator also builds guide fixtures that have no landing page.
function measurements() {
  const source = new URL('./assets/conduit-current.json', import.meta.url);
  const run: typeof import('./assets/conduit-current.json') = JSON.parse(readFileSync(source, 'utf8'));
  const { config, environment, provenance, summary } = run;
  const pages = [
    { label: 'Home', ...summary.lcpHomeMs },
    { label: 'Article', ...summary.lcpArticleMs },
  ];
  const bytes = summary.pageBrotliBytes;
  const validLoads = pages.every(({ samples, min, median, max }) =>
    samples === config.samples && [min, median, max].every(Number.isFinite) && 0 <= min && min <= median && median <= max,
  );
  if (run.status !== 'complete' || run.failures.length || !config.headless ||
      !/^[a-f0-9]{40}$/.test(provenance.compilerRevision) || !Number.isInteger(config.samples) || config.samples < 1 ||
      !Number.isFinite(provenance.fixture.delayMs) ||
      !validLoads ||
      bytes.samples !== 1 || !Number.isSafeInteger(bytes.median) || bytes.median <= 0) {
    throw new Error('Expected a complete Conduit run with cold loads and one response size capture');
  }
  const date = new Date(run.startedAt).toLocaleDateString('en-US', { dateStyle: 'long', timeZone: 'America/Los_Angeles' });
  const browser = environment.browser.split('.')[0];
  return {
    pages,
    run: `Exact ${provenance.compilerRevision.slice(0, 7)} · ${date}`,
    conditions: `Largest Contentful Paint (LCP) across ${config.samples} cold loads per page in headless Chrome ${browser} on an ${environment.cpu}. The local API delayed responses by ${provenance.fixture.delayMs} ms.`,
    size: `Computed Brotli size for one cold home page load was ${bytes.median.toLocaleString('en-US')} bytes.`,
  };
}

export function renderLanding(template: string): string {
  const { pages, run, conditions, size } = measurements();
  const scale = Math.max(1, ...pages.map(page => page.max));
  const rows = pages.map(({ label, median, min, max }) => `
    <tr data-median="${median}" data-min="${min}" data-max="${max}">
      <th scope="row">${label}</th>
      <td aria-hidden="true"><div class="track"><div class="bar" style="--time:${median}"></div></div></td>
      <td>${median} ms</td>
    </tr>`).join('');
  const replacements = {
    BENCHMARK_RUN: run,
    BENCHMARK_SUMMARY: Bun.escapeHTML(conditions),
    BENCHMARK_ROWS: rows,
    BENCHMARK_SCALE: String(scale),
    BENCHMARK_NOTE: `${size} <a href="${report}">${reportLabel}</a>.`,
  };
  for (const [name, value] of Object.entries(replacements)) {
    const marker = `{{${name}}}`;
    if (!template.includes(marker)) throw new Error(`Missing landing template marker ${marker}`);
    template = template.replaceAll(marker, value);
  }
  return template;
}

export function benchmarkMarkdown(): string {
  const { pages, run, conditions, size } = measurements();
  return [
    '## Conduit lab results',
    run,
    conditions,
    [
      '| Page | Median LCP | Minimum LCP | Maximum LCP |',
      '| --- | ---: | ---: | ---: |',
      ...pages.map(p => `| ${p.label} | ${p.median} ms | ${p.min} ms | ${p.max} ms |`),
    ].join('\n'),
    `${size} [${reportLabel}](${report}).`,
  ].join('\n\n');
}
