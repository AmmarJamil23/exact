import { readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

type Framework = { id: string; name: string; icon: string; measured: boolean };
type Metric = {
  id: string;
  group: string;
  label: string;
  description: string;
  unit: string;
  digits: number;
  values: (number | null)[];
};
type Results = {
  schemaVersion: number;
  label: string;
  source: { repository: string; revision: string; path: string; url: string; methodUrl: string };
  samples: number;
  measuredAt: string;
  memoryTrials: number;
  memoryCycles: number;
  frameworks: Framework[];
  metrics: Metric[];
};

const REPO = resolve(import.meta.dir, '../../..');
const SOURCE = 'docs/site/landing/conduit-results.json';
const escapeHtml = (value: string) =>
  value.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;').replaceAll('"', '&quot;');
const icons: Record<string, string> = {
  exact:
    '<svg width="17" height="17" viewBox="0 0 17 17" fill="none"><rect x="0.5" y="0.5" width="16" height="16" stroke="currentColor"/><path d="M8.5.5v16M8.5 8.5h8M12.5.5v8M12.5 4.5h4" stroke="currentColor"/></svg>',
  react: '<img src="/assets/landing/devicon/react.svg" width="20" height="20" alt="">',
  svelte: '<img src="/assets/landing/devicon/svelte.svg" width="20" height="20" alt="">',
  marionette: '<span>M</span>',
  vue: '<span>V</span>',
  angular: '<span>A</span>',
};

export function landingBenchmarks(repo = REPO) {
  const data = JSON.parse(readFileSync(join(repo, SOURCE), 'utf8')) as Results;
  if (data.schemaVersion !== 1 || !/^[a-f0-9]{40}$/.test(data.source?.revision))
    throw new Error('Invalid Conduit source revision');
  for (const url of [data.source.url, data.source.methodUrl]) {
    if (!url.startsWith(`https://github.com/${data.source.repository}/blob/${data.source.revision}/`))
      throw new Error('Conduit sources must link to their recorded revision');
  }
  if (!Number.isFinite(Date.parse(data.measuredAt)) || !data.label) throw new Error('Invalid Conduit measurement date');
  if (!Number.isInteger(data.samples) || data.samples < 1) throw new Error('Invalid Conduit sample count');
  if (!data.frameworks.length || !data.metrics.length) throw new Error('No recorded Conduit measurements');
  if (new Set(data.frameworks.map((row) => row.id)).size !== data.frameworks.length)
    throw new Error('Duplicate Conduit framework');
  for (const row of data.frameworks) {
    if (!/^[a-z0-9-]+$/.test(row.id) || !row.name || !icons[row.icon] || typeof row.measured !== 'boolean')
      throw new Error('Invalid Conduit framework');
  }
  for (const metric of data.metrics) {
    if (
      !/^[a-z0-9-]+$/.test(metric.id) ||
      !metric.description ||
      !Number.isInteger(metric.digits) ||
      metric.digits < 0 ||
      metric.digits > 3
    )
      throw new Error('Invalid Conduit metric');
    if (metric.values.length !== data.frameworks.length) throw new Error(`Incomplete benchmark ${metric.id}`);
    metric.values.forEach((value, index) => {
      if (
        data.frameworks[index].measured
          ? typeof value !== 'number' || !Number.isFinite(value) || value < 0
          : value !== null
      )
        throw new Error(`Missing or invalid benchmark ${metric.id}`);
    });
  }
  const metrics = data.metrics.map((metric) => ({ ...metric, rows: rankedRows(data.frameworks, metric) }));
  const summary = `Published Conduit measurements for ${data.frameworks.filter((row) => row.measured).length} implementations. Lower is better.`;
  const note = 'Published by the Marionette project. Exact has not been measured in this comparison.';
  const details = [
    `${data.samples} timing samples per app and profile, after two warmups. Apple M2 Pro, 16 GiB RAM, macOS ARM64, Chromium 153.0.8010.12. Recorded ${data.measuredAt.slice(0, 10)}.`,
    'Desktop: 1440 × 900, unthrottled. Mobile lab: 390 × 844, 4× CPU slowdown, 80 ms latency, 1.6 Mbps down and 0.75 Mbps up on the same computer. A local API adds 40 ms per GET.',
    'Feed ready means 20 previews, tags and two animation frames; it is not LCP or time to interactive. Article navigation starts after modules settle and excludes physical pointer overhead.',
    `${data.memoryTrials} memory trials of ${data.memoryCycles} navigation cycles, with garbage collection. Heap excludes native DOM and server memory. Initial JavaScript counts requested scripts recompressed with gzip level 9, not the whole page.`,
    'These are selected application implementations. SvelteKit uses SSR; the others are client applications. Presentation parity is incomplete, reference builds were reused, and runs used a fixed order on a shared machine. Small timing differences may be noise.',
  ];
  return {
    rows: data.frameworks,
    metrics,
    summary,
    note,
    label: data.label,
    sourceUrl: data.source.url,
    methodUrl: data.source.methodUrl,
    source: data.source,
    details,
  };
}

function rankedRows(frameworks: Framework[], metric: Metric) {
  const ranked = frameworks
    .map((framework, index) => ({ ...framework, value: metric.values[index] }))
    .sort((a, b) => (a.value ?? Infinity) - (b.value ?? Infinity) || a.name.localeCompare(b.name));
  const valid = ranked.filter((row) => row.value !== null);
  const maximum = Math.max(0, ...valid.map((row) => row.value!));
  return ranked.map((row) => ({
    ...row,
    iconHtml: icons[row.icon],
    rank:
      row.value === null
        ? '—'
        : String(valid.findIndex((item) => item.value === row.value) + 1) +
          (valid.filter((item) => item.value === row.value).length > 1 ? '=' : ''),
    width: row.value === null || maximum === 0 ? 0 : (row.value / maximum) * 100,
    display: row.value === null ? '—' : row.value.toFixed(metric.digits) + (metric.unit ? ` ${metric.unit}` : ''),
  }));
}

export function renderLanding(template: string): string {
  const data = landingBenchmarks();
  const rows = data.metrics[0].rows
    .map(
      (row) =>
        `<tr data-framework="${row.id}"><td>${row.rank}</td><td><span class="framework"><span class="icon ${row.icon}" aria-hidden="true">${row.iconHtml}</span>${escapeHtml(row.name)}</span></td><td class="bar-cell">${row.value === null ? '' : `<div class="track" aria-hidden="true"><div class="bar ${row.icon === 'exact' ? 'best' : ''}" style="width:${row.width}%"></div></div>`}</td><td class="median"${row.value === null ? ' aria-label="Not measured" title="Not measured in this comparison"' : ''}>${row.display}</td></tr>`,
    )
    .join('\n');
  const note = `<div class="benchmark-note"><p>${escapeHtml(data.note)}</p><details><summary>Measurement details</summary>${data.details.map((detail) => `<p>${escapeHtml(detail)}</p>`).join('')}<p><a href="${data.sourceUrl}">Published results</a> · <a href="${data.methodUrl}">Methodology and limitations</a></p></details></div>`;
  const replacements = {
    BENCHMARK_DATA: JSON.stringify(data).replaceAll('<', '\\u003c'),
    BENCHMARK_ROWS: rows,
    BENCHMARK_NOTE: note,
    BENCHMARK_VERSION: data.label,
    BENCHMARK_LABEL: escapeHtml(data.metrics[0].label),
    BENCHMARK_SUMMARY: escapeHtml(data.summary),
    BENCHMARK_DESCRIPTION: escapeHtml(data.metrics[0].description),
  };
  for (const [name, value] of Object.entries(replacements)) {
    const marker = `{{${name}}}`;
    if (!template.includes(marker)) throw new Error(`Missing landing template marker ${marker}`);
    template = template.replaceAll(marker, value);
  }
  return template;
}

export function benchmarkMarkdown(): string {
  const data = landingBenchmarks();
  return [
    '## Conduit lab results',
    data.label,
    data.summary,
    data.note,
    ...data.details,
    `[Published results](${data.sourceUrl}) · [Methodology and limitations](${data.methodUrl})`,
    ...data.metrics.map((metric) =>
      [
        `### ${metric.label}`,
        metric.description,
        '| Framework | Median |\n| --- | ---: |\n' +
          metric.rows.map((row) => `| ${row.name} | ${row.value === null ? 'Not measured' : row.display} |`).join('\n'),
      ].join('\n\n'),
    ),
  ].join('\n\n');
}
