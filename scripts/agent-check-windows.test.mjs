import { describe, expect, test } from 'bun:test';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { checkOp, judge } from './agent-check.mjs';
import { encodePng } from './png.mjs';
import { report, testEnd } from './verify.mjs';

const solid = (w, h, rgba) => {
  const data = new Uint8Array(w * h * 4);
  for (let i = 0; i < w * h; i++) data.set(rgba, i * 4);
  return { width: w, height: h, data };
};

// The button has room around it. The dim label appears only in dark mode.
const observation = (scheme) => {
  const bg = scheme === 'dark' ? [32, 32, 32] : [243, 243, 243];
  return {
    scheme,
    target: 24,
    viewport: { x: 0, y: 0, w: 400, h: 300 },
    capture: { x: 0, y: 0, w: 400, h: 300 },
    items: [
      { id: 1, x: 16, y: 16, w: 20, h: 20, control: true, sized: 'author', name: 'Close' },
      { id: 2, x: 16, y: 60, w: 200, h: 20, text: 'Hello', fg: scheme === 'dark' ? [255, 255, 255, 1] : [0, 0, 0, 1], bg, size: 14, weight: 400 },
      ...(scheme === 'dark' ? [{ id: 3, x: 16, y: 100, w: 200, h: 20, text: 'Dim', fg: [60, 60, 60, 1], fgFixed: true, bg, size: 14, weight: 400 }] : []),
    ],
  };
};

describe('check on the Windows host', () => {
  test('judges in px, and an undersized target with room around it passes, as on the web (WCAG 2.5.8)', () => {
    const obs = observation('light');
    const windows = judge(obs, null, { host: 'windows' });
    expect(windows.filter((f) => f.kind === 'target')).toEqual([]);
    // Without room around it, it is under the 24 px minimum, named in px.
    const crowded = { ...obs, items: [...obs.items, { id: 4, x: 38, y: 16, w: 20, h: 20, control: true, sized: 'author', name: 'Open' }] };
    const found = judge(crowded, null, { host: 'windows' }).filter((f) => f.kind === 'target');
    expect(found.map((f) => [f.id, f.detail.unit, f.detail.min])).toEqual([[1, 'px', 24], [4, 'px', 24]]);
    // Centres 40 px apart clear a mouse target but overlap at the coarse pointer minimum.
    const pair = { ...obs, items: [obs.items[0], { ...obs.items[0], id: 4, x: 56 }] };
    expect(judge(pair, null, { host: 'windows' })).toEqual([]);
    const coarse = judge({ ...pair, target: 44 }, null, { host: 'windows' });
    expect(coarse.map(f => [f.kind, f.detail.min])).toEqual([['target', 44], ['target', 44]]);
    // iOS has no spacing exception.
    expect(judge(obs, null, { host: 'ios' }).some((f) => f.kind === 'target')).toBe(true);
  });

  function windowsSession(calls = []) {
    let scheme = 'light';
    return {
      host: 'windows',
      tagged: (r) => r,
      async prefer(facts) {
        calls.push(['prefer', facts['prefers-color-scheme']]);
        scheme = facts['prefers-color-scheme'];
        return {};
      },
      async clock(arg) {
        calls.push(['clock', arg]);
        return {};
      },
      async op(req) {
        if (req.op === 'check') {
          if (req.capture || req.release) throw new Error('UIKit capture hold must not reach Windows');
          calls.push(['check', scheme]);
          return observation(scheme);
        }
        if (req.op === 'tree') return { nodes: [{ id: 3, type: 'Text', props: { testId: 'dim' } }] };
        throw new Error(`unexpected op ${JSON.stringify(req)}`);
      },
      carrier: {
        async screenshot(path) {
          calls.push(['screenshot', scheme]);
          await Bun.write(path, encodePng(solid(400, 300, scheme === 'dark' ? [32, 32, 32, 255] : [243, 243, 243, 255])));
          return { screenshot: path, w: 400, h: 300 };
        },
      },
    };
  }

  test('checkOp observes and captures each scheme, settles after each change, and puts the scheme back', async () => {
    const calls = [];
    const res = await checkOp(windowsSession(calls), ['both']);
    expect(res.check.map((r) => [r.scheme, r.findings.map((f) => f.kind)])).toEqual([['light', []], ['dark', ['contrast']]]);
    expect(res.check[1].findings[0].node).toBe('dim');
    expect(calls).toEqual([
      ['check', 'light'], ['screenshot', 'light'],
      ['prefer', 'dark'], ['clock', 'settle'], ['check', 'dark'], ['screenshot', 'dark'],
      ['prefer', 'light'], ['clock', 'settle'],
    ]);
    expect(res.text).toContain('check windows · light');
    expect(res.text).toContain('targets ≥ 24 px or spaced apart');
  });

  test('verify checks both schemes at a test end and counts a failed resource once', async () => {
    const dir = mkdtempSync(resolve(tmpdir(), 'exact-windows-check-'));
    try {
      const session = {
        ...windowsSession(),
        state: async () => ({ failed: { feed: 'offline' } }),
        tree: async () => ({ nodes: [] }),
        logs: async () => ({}),
      };
      const end = await testEnd('windows', dir, [])(session, { name: 'Home', index: 0 });
      expect(end.runs.map(r => r.scheme)).toEqual(['light', 'dark']);
      const result = report({
        host: 'windows', checks: end.runs, shots: [end.shot], ms: 100, strict: true,
        desktop: { shot: resolve(dir, 'windows-window.png'), size: [400, 300] },
      });
      expect(result.lines.filter(l => l.includes('resource feed'))).toHaveLength(1);
      expect(result.lines.some(l => l.includes('(dark only) contrast') && l.includes('dim'))).toBe(true);
      expect(result.problems).toBe(2);
      expect(result.exit).toBe(1);
      expect(result.lines.join('\n')).not.toContain('captured unjudged');
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});
