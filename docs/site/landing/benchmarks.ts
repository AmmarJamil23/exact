import { readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

type Sample = { median: number };
type Reading = { route: string; profile: string; lcp: Sample; cls: Sample; 'pointer-cold'?: Sample; 'pointer-warm'?: Sample };
type Bytes = { document: string; brotli: number; script_brotli: number };
type Record = { date: string; revision: string; browser: string; os: string; hardware: string; samples_per_route_profile: number };
type Lab = { record: Record; reading: Reading[]; byte_reading: { documents: Bytes[] } };
type Route = { name: string; entry_url: string; ratchet_document: string; measures: string[] };
type Workload = { id: string; name: string; icon: string };
type Metric = { id: string; group: string; label: string; description: string; unit: string; digits: number; values: (number | null)[] };

const REPO = resolve(import.meta.dir, '../../..');
const SOURCE = 'apps/web-fixture/bar-readings.toml';
const METHOD = 'apps/web-fixture/bar.toml';
const GITHUB = 'https://github.com/expo/exact/blob/main/';
const labels = { marketing: 'Marketing', docs: 'Article', counter: 'Counter', products: 'Catalogue', product: 'Product detail', form: 'Form', live: 'Live feed', notfound: 'Not found' };

function finite(value: unknown, label: string): asserts value is number {
  if (typeof value !== 'number' || !Number.isFinite(value) || value < 0) throw new Error(`Missing or invalid benchmark ${label}`);
}

export function landingBenchmarks(repo = REPO) {
  const readings = Bun.TOML.parse(readFileSync(join(repo, SOURCE), 'utf8')) as { lab: { [id: string]: Lab } };
  const bar = Bun.TOML.parse(readFileSync(join(repo, METHOD), 'utf8')) as {
    route: Route[];
    profiles: { mobile_lab: { cpu_slowdown: number; rtt_ms: number; down_kbps: number; up_kbps: number; viewport: number[] } };
  };
  const labs = Object.entries(readings.lab ?? {});
  if (!labs.length) throw new Error('No recorded web fixture lab results');
  for (const [, lab] of labs) {
    if (!Number.isFinite(Date.parse(lab.record?.date))) throw new Error('Invalid benchmark record date');
  }
  labs.sort((a, b) => Date.parse(b[1].record.date) - Date.parse(a[1].record.date));
  const [labId, lab] = labs[0];
  const record = lab.record;
  if (!/^[a-f0-9]{40}$/.test(record.revision) || !record.browser || !record.os || !record.hardware) throw new Error('Incomplete benchmark provenance');
  finite(record.samples_per_route_profile, 'sample count');
  if (!Number.isInteger(record.samples_per_route_profile) || record.samples_per_route_profile < 1) throw new Error('Invalid benchmark sample count');
  const profiles = [...new Set(lab.reading.map(row => row.profile))].filter(profile => profile !== 'mobile_lab');
  if (profiles.length !== 1) throw new Error('Expected one desktop profile in the latest lab record');
  const desktopProfile = profiles[0];
  if (!bar.route.length) throw new Error('No declared benchmark routes');
  const rows = bar.route.map(route => {
    const desktop = lab.reading.find(row => row.route === route.name && row.profile === desktopProfile);
    const mobile = lab.reading.find(row => row.route === route.name && row.profile === 'mobile_lab');
    const bytes = lab.byte_reading.documents.find(row => row.document === route.ratchet_document);
    if (!desktop || !mobile || !bytes) throw new Error(`Incomplete recorded result for ${route.name}`);
    finite(desktop.lcp?.median, `${route.name} desktop LCP`);
    finite(mobile.lcp?.median, `${route.name} mobile LCP`);
    finite(desktop.cls?.median, `${route.name} CLS`);
    finite(bytes.brotli, `${route.name} page bytes`);
    finite(bytes.script_brotli, `${route.name} script bytes`);
    for (const key of ['pointer-cold', 'pointer-warm'] as const) {
      if (route.measures.includes('inp') || desktop[key]) finite(desktop[key]?.median, `${route.name} ${key}`);
    }
    return { id: route.name, name: labels[route.name as keyof typeof labels] ?? route.name, icon: 'exact', desktop, mobile, bytes };
  });
  const mobile = bar.profiles.mobile_lab;
  for (const key of ['cpu_slowdown', 'rtt_ms', 'down_kbps', 'up_kbps'] as const) finite(mobile[key], `mobile ${key}`);
  if (mobile.viewport.length !== 2) throw new Error('Invalid mobile benchmark viewport');
  mobile.viewport.forEach(value => finite(value, 'mobile viewport'));
  const sampleDescription = `Median of ${record.samples_per_route_profile} lab loads.`;
  const measured: Metric[] = [
    { id: 'lcp-desktop', group: 'Load', label: 'LCP, desktop', description: `Largest Contentful Paint on the desktop profile. ${sampleDescription}`, unit: 'ms', digits: 0, values: rows.map(r => r.desktop.lcp.median) },
    { id: 'lcp-mobile', group: 'Load', label: 'LCP, mobile lab', description: `Largest Contentful Paint with simulated mobile CPU and network throttling on the same desktop host. ${sampleDescription}`, unit: 'ms', digits: 0, values: rows.map(r => r.mobile.lcp.median) },
    { id: 'cls-desktop', group: 'Load', label: 'CLS, desktop', description: `Cumulative Layout Shift on the desktop profile, unitless. ${sampleDescription}`, unit: '', digits: 3, values: rows.map(r => r.desktop.cls.median) },
    { id: 'pointer-cold', group: 'Interaction', label: 'First pointer input', description: 'Median desktop Event Timing duration for each route’s declared action after listener activation. Catalogue filtering navigates to another document; its duration excludes the destination load.', unit: 'ms', digits: 3, values: rows.map(r => r.desktop['pointer-cold']?.median ?? null) },
    { id: 'pointer-warm', group: 'Interaction', label: 'Warm pointer input', description: 'Median desktop Event Timing duration for the repeated declared action. A dash means no interaction measurement is recorded for that route.', unit: 'ms', digits: 3, values: rows.map(r => r.desktop['pointer-warm']?.median ?? null) },
    { id: 'page-bytes', group: 'Weight', label: 'Page bytes, Brotli', description: 'Recorded cold entry closure, including eager resources. Brotli quality 11, window 22. Deferred route code is counted separately by the benchmark.', unit: 'B', digits: 0, values: rows.map(r => r.bytes.brotli) },
    { id: 'js-bytes', group: 'Weight', label: 'JS bytes, Brotli', description: 'Recorded script payload in the cold entry closure, compressed with Brotli quality 11, window 22.', unit: 'B', digits: 0, values: rows.map(r => r.bytes.script_brotli) },
  ];
  const metrics = measured.map(metric => ({ ...metric, rows: rankedRows(rows, metric) }));
  const date = record.date.slice(0, 10);
  const summary = `Recorded results for the Exact web-fixture app. ${record.samples_per_route_profile} samples per route and profile. Lower values mean less time, layout shift or delivered data; the routes perform different work.`;
  const note = `Recorded on ${date}. Measurements describe the fixture workloads at the recorded revision.`;
  const details = [
    `${record.browser}; ${record.os}; ${record.hardware}. Recorded code revision: ${record.revision}.`,
    `The mobile lab simulates ${mobile.cpu_slowdown}× CPU slowdown, ${mobile.rtt_ms} ms RTT, ${mobile.down_kbps} Kbps download and ${mobile.up_kbps} Kbps upload at ${mobile.viewport.join(' × ')} CSS pixels on the same desktop host. Physical phone readings are a separate record.`,
    'Interaction measurements begin after listeners attach. The record separately retains early-input losses on mobile product, form and live-feed routes. Catalogue filtering replaces the document; its Event Timing duration excludes loading the next page.',
    'Page bytes count the cold entry closure. Deferred route code is recorded separately. Raw files are served in the lab; byte results use Brotli quality 11, window 22.',
    'A dash means that the route has no recorded interaction measurement.',
  ];
  return { rows: rows.map(({ id, name, icon }) => ({ id, name, icon })), metrics, summary, note, date, sourceUrl: `${GITHUB}${SOURCE}`, methodUrl: `${GITHUB}${METHOD}`, labId, desktopProfile, record, details };
}

const escapeHtml = (value: string) => value.replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;').replaceAll('"', '&quot;');
const display = (value: number | null, metric: Metric) => value === null ? '—' : value.toFixed(metric.digits) + (metric.unit ? ` ${metric.unit}` : '');

function rankedRows(rows: Workload[], metric: Metric) {
  const ranked = rows.map(({ id, name, icon }, index) => ({ id, name, icon, value: metric.values[index] }))
    .sort((a, b) => (a.value ?? Infinity) - (b.value ?? Infinity) || a.name.localeCompare(b.name));
  const valid = ranked.filter(row => row.value !== null);
  const maximum = Math.max(0, ...valid.map(row => row.value!));
  return ranked.map(row => ({
    ...row,
    rank: row.value === null ? '—' : String(valid.findIndex(item => item.value === row.value) + 1) + (valid.filter(item => item.value === row.value).length > 1 ? '=' : ''),
    width: row.value === null || maximum === 0 ? 0 : row.value / maximum * 100,
    display: display(row.value, metric),
  }));
}

export function renderLanding(template: string): string {
  const data = landingBenchmarks();
  const rows = data.metrics[0].rows.map(row =>
    `<tr data-route="${escapeHtml(row.id)}"><td>${row.rank}</td><td><span class="framework"><span class="icon exact" aria-hidden="true"><svg viewBox="0 0 48 29"><use href="#exact"/></svg></span>${escapeHtml(row.name)}</span></td><td class="bar-cell"><div class="track" aria-hidden="true"><div class="bar best" style="width:${row.width}%"></div></div></td><td class="median">${row.display}</td></tr>`
  ).join('\n');
  const note = `<div class="benchmark-note"><p>${escapeHtml(data.note)}</p><details><summary>Measurement details</summary>${data.details.map(detail => `<p>${escapeHtml(detail)}</p>`).join('')}<p><a href="${data.sourceUrl}">Recorded results</a> · <a href="${data.methodUrl}">Benchmark method</a></p></details></div>`;
  const replacements = { BENCHMARK_DATA: JSON.stringify(data).replaceAll('<', '\\u003c'), BENCHMARK_ROWS: rows, BENCHMARK_NOTE: note, BENCHMARK_VERSION: data.date, BENCHMARK_SUMMARY: escapeHtml(data.summary), BENCHMARK_DESCRIPTION: escapeHtml(data.metrics[0].description) };
  for (const [name, value] of Object.entries(replacements)) {
    const marker = `{{${name}}}`;
    if (!template.includes(marker)) throw new Error(`Missing landing template marker ${marker}`);
    template = template.replaceAll(marker, value);
  }
  return template;
}

export function benchmarkMarkdown(): string {
  const data = landingBenchmarks();
  return ['## Web benchmarks', data.summary, data.note, ...data.details, `[Recorded results](${data.sourceUrl}) · [Benchmark method](${data.methodUrl})`, ...data.metrics.map(metric => [
    `### ${metric.label}`,
    metric.description,
    '| Workload | Value |\n| --- | ---: |\n' + metric.rows.map(row => `| ${row.name} | ${row.display} |`).join('\n'),
  ].join('\n\n'))].join('\n\n');
}
