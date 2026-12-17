import { readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

type Framework = { id: string; name: string; icon: string };
type Metric = {
  id: string;
  group: string;
  label: string;
  description: string;
  unit: string;
  digits: number;
  values: (number | null)[];
  missing?: string[];
};
type Results = {
  schemaVersion: number;
  label: string;
  source: { kind: string; archive: string; path: string; sha256: string };
  frameworks: Framework[];
  metrics: Metric[];
};

const REPO = resolve(import.meta.dir, '../../..');
const SOURCE = 'docs/site/landing/conduit-results.json';
const escapeHtml = (value: string) =>
  value.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;').replaceAll('"', '&quot;');
const image = (name: string) => `<img src="/assets/landing/devicon/${name}.svg" width="20" height="20" alt="">`;
const icons: Record<string, string> = {
  exact:
    '<svg width="17" height="17" viewBox="0 0 17 17" fill="none"><rect x="0.5" y="0.5" width="16" height="16" stroke="currentColor"/><path d="M8.5.5v16M8.5 8.5h8M12.5.5v8M12.5 4.5h4" stroke="currentColor"/></svg>',
  rocket: '🚀',
  expo: image('expo'),
  js: image('javascript'),
  solid: image('solidjs'),
  svelte: image('svelte'),
  sveltekit: image('svelte'),
  qwik: image('qwik'),
  next: image('nextjs'),
  react: image('react'),
};

export function landingBenchmarks(repo = REPO) {
  const data = JSON.parse(readFileSync(join(repo, SOURCE), 'utf8')) as Results;
  if (data.schemaVersion !== 1 || data.source?.kind !== 'prototype' || !/^[a-f0-9]{64}$/.test(data.source.sha256))
    throw new Error('Invalid prototype benchmark provenance');
  if (!data.source.archive || !data.source.path || data.label !== 'Preliminary results')
    throw new Error('Prototype benchmarks must retain their source and preliminary label');
  if (!data.frameworks.length || !data.metrics.length) throw new Error('No prototype Conduit measurements');
  const ids = new Set(data.frameworks.map((row) => row.id));
  if (ids.size !== data.frameworks.length) throw new Error('Duplicate Conduit framework');
  for (const row of data.frameworks) {
    if (!/^[a-z0-9-]+$/.test(row.id) || !row.name || !icons[row.icon]) throw new Error('Invalid Conduit framework');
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
    if (metric.missing?.some((id) => !ids.has(id))) throw new Error(`Unknown missing benchmark ${metric.id}`);
    metric.values.forEach((value, index) => {
      if (
        metric.missing?.includes(data.frameworks[index].id)
          ? value !== null
          : typeof value !== 'number' || !Number.isFinite(value) || value < 0
      )
        throw new Error(`Missing or invalid benchmark ${metric.id}`);
    });
  }
  const metrics = data.metrics.map((metric) => ({ ...metric, rows: rankedRows(data.frameworks, metric) }));
  const summary = 'Median of initial Conduit lab runs for each framework. Lower is better.';
  const note = 'Initial Conduit benchmark supplied with the prototype. Not yet reproduced against the current repo.';
  const details = [
    `Values are transcribed from ${data.source.path} in ${data.source.archive}.`,
    'The test date, environment, sample counts, framework versions and Exact revision were not included. Treat these as preliminary results from the initial benchmark.',
    'Metric definitions, units and precision follow the supplied table. A dash means no result was provided. The table does not specify the compression used for JavaScript bytes or the method used to count requests.',
  ];
  return { rows: data.frameworks, metrics, summary, note, label: data.label, source: data.source, details };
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
        `<tr data-framework="${row.id}"><td>${row.rank}</td><td><span class="framework"><span class="icon ${row.icon}" aria-hidden="true">${row.iconHtml}</span>${escapeHtml(row.name)}</span></td><td class="bar-cell">${row.value === null ? '' : `<div class="track" aria-hidden="true"><div class="bar ${row.icon === 'exact' ? 'best' : ''}" style="width:${row.width}%"></div></div>`}</td><td class="median"${row.value === null ? ' aria-label="Not provided" title="No result provided in the initial benchmark"' : ''}>${row.display}</td></tr>`,
    )
    .join('\n');
  const note = `<div class="benchmark-note"><p>${escapeHtml(data.note)}</p><details><summary>About these results</summary>${data.details.map((detail) => `<p>${escapeHtml(detail)}</p>`).join('')}</details></div>`;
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
    ...data.metrics.map((metric) =>
      [
        `### ${metric.label}`,
        metric.description,
        '| Framework | Median |\n| --- | ---: |\n' +
          metric.rows.map((row) => `| ${row.name} | ${row.value === null ? 'Not provided' : row.display} |`).join('\n'),
      ].join('\n\n'),
    ),
  ].join('\n\n');
}
