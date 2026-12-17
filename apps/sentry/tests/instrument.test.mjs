import { expect, test } from 'bun:test';
import { execFileSync } from 'node:child_process';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { entryPoint, instrument } from '../instrument.mjs';

test('instrumentation only reads public names and leaves skipped calls synchronous', () => {
  const source = `
    throw new Error("must never execute");
    export type Detail = string;
    export function read(value: string) { return value; }
    export async function save() { throw new Error("private"); }
  `;
  const output = entryPoint(source, ['read']);
  expect(output).toContain("return $record('save', () => $op_save(...args));");
  expect(output).toContain('return $op_read(...args);');
  expect(output).not.toContain('Breadcrumb');
  expect(output).not.toMatch(/must never execute|private|Detail/);
  expect(() => entryPoint(source, ['other'])).toThrow('Unknown operation');
  expect(() => entryPoint(source, ['read', 'save'])).toThrow('No operations');
  expect(() => entryPoint('export default function save(){}')).toThrow('reportAction');
  expect(() => entryPoint('export const grants = "time"')).toThrow('reportAction');
  expect(() => entryPoint("export * from './impl'")).toThrow('named source functions');
});

test('the same generated app entry builds for web and ibex without modifying the source', () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-report-entry-'));
  const app = join(root, 'checkout');
  const operations = join(app, 'operations.ts');
  const file = join(app, 'app.ts');
  try {
    mkdirSync(app);
    for (const name of ['app.json', 'app.contract', 'report.ts', 'build-id.ts', 'modules']) {
      cpSync(join(import.meta.dir, '..', name), join(app, name), { recursive: true });
    }
    const original = readFileSync(join(import.meta.dir, '..', 'app.ts'), 'utf8');
    writeFileSync(operations, original);
    execFileSync('bun', [join(import.meta.dir, '../instrument.mjs'), app,
      '--breadcrumbs', '--skip', 'startReporting', '--skip', 'applyCoupon']);
    const output = readFileSync(file, 'utf8');
    expect(output).toContain('addBreadcrumb: $addBreadcrumb');
    expect(output).toContain('getBreadcrumbs: $getBreadcrumbs');
    expect(output).toContain('return $op_startReporting(...args);');
    expect(output).toContain('return $op_applyCoupon(...args);');
    expect(() => instrument(app, [])).toThrow(/exist/i);
    expect(readFileSync(file, 'utf8')).toBe(output);
    expect(readFileSync(operations, 'utf8')).toBe(original);
    execFileSync('contract', ['build', join(app, 'app.contract'), '--target', 'android', '-o', join(root, 'app.plan')]);
    expect(readFileSync(join(root, 'app.ibc')).length).toBeGreaterThan(0);
    execFileSync('exact', ['--static-web', 'build', app, '--out', join(root, 'web'), '--json']);
    expect(readFileSync(join(root, 'web/index.html'), 'utf8')).toContain('Sentry Local');
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}, 30000);
