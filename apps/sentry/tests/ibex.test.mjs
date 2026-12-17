import { expect, test } from 'bun:test';
import { SourceMap } from 'node:module';
import { ibexSamples } from '../ibex-profile.mjs';

const map = new SourceMap({
  version: 3, sources: ['private/checkout.ts', 'node_modules/local/meter.ts'], names: [], mappings: 'AAAA;AACA;ACDA',
});

function fixture() {
  function node(id, functionName, lineNumber, children, url = 'app.bundle.mjs') {
    return { id, children, callFrame: { functionName, url, lineNumber, columnNumber: 0 } };
  }
  return {
    exact: { started_us: 1_740_000_000_000_000 },
    startTime: 0, endTime: 4100, samples: [3, 4, 3, 5, 6], timeDeltas: [0, 200, 800, 1700, 1300],
    nodes: [
      node(1, '(root)', -1, [2, 6], ''),
      node(2, 'checkout', 0, [3, 5]),
      node(3, 'calculate', 1, [4]),
      node(4, 'private', -1, [], '[native]'),
      node(5, 'private number: 123', 2, []),
      node(6, 'unrelated', 1, [], 'file:///private.ts'),
    ],
  };
}

test('ibex maps leaf-first stacks, deduplicates them and keeps only code locations', () => {
  const result = ibexSamples(fixture(), map);
  expect(result.frames).toEqual([
    { filename: 'checkout.ts', function: 'calculate', lineno: 2, colno: 1, in_app: true },
    { filename: 'checkout.ts', function: 'checkout', lineno: 1, colno: 1, in_app: true },
    { function: '<native>', in_app: false },
    { filename: 'meter.ts', function: '<anonymous>', lineno: 1, colno: 1, in_app: false },
  ]);
  expect(result.stacks).toEqual([[0, 1], [2, 0, 1], [3, 1]]);
  expect(result.samples.map(s => s.stack_id)).toEqual([0, 1, 0, 2]);
  expect(result.samples.map(s => s.timestamp)).toEqual([
    1740000000, 1740000000.0002, 1740000000.001, 1740000000.0027,
  ]);
  expect(JSON.stringify(result)).not.toMatch(/private|unrelated|node_modules|file:/);
});

test('ibex refuses cycles, ambiguous parents, invalid samples and missing source positions', () => {
  for (const mutate of [
    f => f.nodes[1].children.push(1),
    f => f.nodes[0].children.push(5),
    f => f.nodes[0].children.pop(),
    f => f.nodes[0].id = 42,
    f => f.samples[0] = 7,
    f => f.timeDeltas.pop(),
    f => f.timeDeltas[1] = -3,
    f => f.endTime = 4000,
    f => f.exact.started_us = 0,
    f => f.samples.fill(6),
    f => f.nodes.forEach(n => n.callFrame.lineNumber = 6),
  ]) {
    const input = fixture();
    mutate(input);
    expect(() => ibexSamples(input, map)).toThrow();
  }
});
