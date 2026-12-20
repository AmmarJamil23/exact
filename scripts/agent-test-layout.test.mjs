import { afterAll, test, expect } from 'bun:test';
import { spawnSync } from 'node:child_process';
import { createServer } from 'node:http';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { planDragStep } from './agent-drag-during.mjs';
import { open } from './agent.mjs';
import { layoutExpectation, runTests } from './agent-test.mjs';
import { serveBuildTree } from '../host/web/serve.mjs';
import { engineTests } from './coverage.mjs';
import { contractTool } from './tools.mjs';

const engineTest = await engineTests(['chromium']);
const scratches = [];
const scratch = (prefix) => { const dir = mkdtempSync(join(tmpdir(), prefix)); scratches.push(dir); return dir; };
afterAll(() => { for (const dir of scratches) rmSync(dir, { recursive: true, force: true }); });

test('expect layout bounds the width or height `layout <target>` prints, and says the size it found', async () => {
  const unshown = 'the iOS navigation bar does not show this node; in the app it is not visible';
  const tree = [
    { id: 2, type: 'Image', props: { testId: 'status-mark' } },
    { id: 6, type: 'Image', props: { testId: 'fixed-mark' } },
    { id: 7, type: 'Text', props: { testId: 'tagline' }, unshown },
  ];
  const boxes = { 2: { x: 0, y: 0, w: 420, h: 309.778 }, 6: { x: 0, y: 0, w: 47, h: 19 } };
  const asked = [];
  const tags = { generation: 1, epoch: 1, incarnation: 1 };
  const spaceOf = (id) => {
    if (boxes[id]) return { viewport: boxes[id] };
    if (id === 8) return { unavailable: 'native swipe action is not revealed' };
    return {};
  };
  const s = {
    async layout(id) {
      asked.push(id);
      const n = tree.find((x) => x.id === id) ?? { id, type: 'View', props: { testId: 'boxless' } };
      return { node: { ...tags, id, type: n.type, props: n.props, space: spaceOf(id) } };
    },
  };
  const step = (target, dimension, comparison, value) => layoutExpectation(s, tree, { target, dimension, comparison, value });
  expect(await step('fixed-mark', 'height', 'at-most', 24)).toBeNull();
  expect(await step('fixed-mark', 'width', 'at-least', 47)).toBeNull();
  expect(await step('fixed-mark', 'height', 'equal', 19)).toBeNull();
  expect(await step('status-mark', 'height', 'equal', 309.78)).toBeNull(); // the two decimals a layout reply carries
  expect((await step('status-mark', 'height', 'at-most', 24)).message).toBe('height of "status-mark" is 309.78, expected <= 24 (its box is 420×309.78)');
  expect((await step('status-mark', 'width', 'equal', 47)).message).toBe('width of "status-mark" is 420, expected 47 (its box is 420×309.78)');
  expect((await step('fixed-mark', 'width', 'at-least', 64)).message).toBe('width of "fixed-mark" is 47, expected >= 64 (its box is 47×19)');
  expect(asked).toEqual([6, 6, 6, 2, 2, 2, 6]);
  expect((await step('gone', 'height', 'at-most', 24)).message).toBe('height of "gone" is absent (no view carries that testId)');
  expect(await step('tagline', 'height', 'at-most', 24)).toEqual({ message: `testId "tagline" is in the tree, but ${unshown}`, unshown: true });
  const relative = {
    target: 'status-mark', dimension: 'centerY', comparison: 'equal',
    value: { target: 'fixed-mark', dimension: 'bottom' }, tolerance: 136,
  };
  expect(await layoutExpectation(s, tree, relative)).toBeNull();
  expect((await layoutExpectation(s, tree, { ...relative, tolerance: 135 })).message).toContain('bottom of "fixed-mark" (19) within 135 pt');
  expect(asked.slice(-4)).toEqual([2, 6, 2, 6]);
  // Ordinary single-view and two-view assertions keep targeted `layout <id>` reads so they pass on an
  // attached painted display when an unrelated commit awaits acknowledgement, while `targets` snapshots refuse.
  const behind = {
    async layout(id) {
      return { node: { id, type: 'View', props: { testId: id === 10 ? 'row' : 'row-at' }, space: { viewport: { x: 0, y: 20, w: 120, h: 40 } } } };
    },
    async op() {
      return { error: 'layout snapshot: the presenter has not shown the runner\'s newest commit. Run clock settle first.' };
    },
  };
  const behindTree = [
    { id: 10, type: 'View', props: { testId: 'row' } },
    { id: 11, type: 'View', props: { testId: 'row-at' } },
  ];
  expect(await layoutExpectation(
    behind,
    behindTree,
    { target: 'row', dimension: 'width', comparison: 'equal', value: 120 },
  )).toBeNull();
  expect(await layoutExpectation(
    behind,
    behindTree,
    { target: 'row', dimension: 'top', comparison: 'equal', value: { target: 'row-at', dimension: 'top' } },
  )).toBeNull();
  const boxless = (id) => layoutExpectation(
    s,
    [{ id, type: 'View', props: { testId: 'boxless' } }],
    { target: 'boxless', dimension: 'width', comparison: 'at-most', value: 1 },
  );
  expect((await boxless(8)).message).toBe('width of "boxless" is unknown: native swipe action is not revealed');
  expect((await boxless(9)).message).toBe('width of "boxless" is unknown: the host reports no box for it');
});

test('expect layout compares right-hand box measures with offsets, within, and two-decimal boundaries', async () => {
  const tree = [
    { id: 1, type: 'View', props: { testId: 'row' } },
    { id: 2, type: 'View', props: { testId: 'row-at' } },
  ];
  const makeSession = (rowTop, restTop) => ({
    layout: async (id) => ({
      node: {
        id,
        type: 'View',
        props: { testId: id === 1 ? 'row' : 'row-at' },
        space: { viewport: id === 1 ? { x: 0, y: rowTop, w: 120, h: 40 } : { x: 0, y: restTop, w: 120, h: 40 } },
      },
    }),
  });
  const check = (rowTop, restTop, comparison, offset, tolerance) =>
    layoutExpectation(makeSession(rowTop, restTop), tree, {
      target: 'row',
      dimension: 'top',
      comparison,
      value: { target: 'row-at', dimension: 'top', ...(offset === undefined ? {} : { offset }) },
      ...(tolerance === undefined ? {} : { tolerance }),
    });

  // An exact two-decimal boundary must hold even when binary addition rounds it.
  for (const base of [20, 1.14]) {
    const below = Number((base + 1.99).toFixed(2));
    const exact = Number((base + 2.00).toFixed(2));
    const above = Number((base + 2.01).toFixed(2));
    expect(await check(below, base, 'at-least', 2)).not.toBeNull();
    expect(await check(below, base, 'equal', 2)).not.toBeNull();
    expect(await check(below, base, 'at-most', 2)).toBeNull();

    expect(await check(exact, base, 'at-least', 2)).toBeNull();
    expect(await check(exact, base, 'equal', 2)).toBeNull();
    expect(await check(exact, base, 'at-most', 2)).toBeNull();

    expect(await check(above, base, 'at-least', 2)).toBeNull();
    expect(await check(above, base, 'equal', 2)).not.toBeNull();
    expect(await check(above, base, 'at-most', 2)).not.toBeNull();
  }

  // A subtraction offset on each operator and a fractional addition.
  expect(await check(17.99, 20, 'at-most', -2)).toBeNull();
  expect(await check(17.99, 20, 'equal', -2)).not.toBeNull();
  expect(await check(17.99, 20, 'at-least', -2)).not.toBeNull();
  expect(await check(18.00, 20, 'at-most', -2)).toBeNull();
  expect(await check(18.00, 20, 'equal', -2)).toBeNull();
  expect(await check(18.00, 20, 'at-least', -2)).toBeNull();
  expect(await check(18.01, 20, 'at-most', -2)).not.toBeNull();
  expect(await check(18.01, 20, 'equal', -2)).not.toBeNull();
  expect(await check(18.01, 20, 'at-least', -2)).toBeNull();
  expect(await check(0.3, 0.1, 'equal', 0.2)).toBeNull();
  expect(await check(0.3, 0.1, 'at-least', 0.2)).toBeNull();
  expect(await check(0.3, 0.1, 'at-most', 0.2)).toBeNull();

  // `within` applies to the right side after its offset on every operator.
  expect(await check(21.49, 20, 'at-least', 2, 0.5)).not.toBeNull();
  expect(await check(21.50, 20, 'at-least', 2, 0.5)).toBeNull();
  expect(await check(21.50, 20, 'equal', 2, 0.5)).toBeNull();
  expect(await check(22.50, 20, 'equal', 2, 0.5)).toBeNull();
  expect(await check(22.51, 20, 'equal', 2, 0.5)).not.toBeNull();
  expect(await check(22.50, 20, 'at-most', 2, 0.5)).toBeNull();
  expect(await check(22.51, 20, 'at-most', 2, 0.5)).not.toBeNull();

  // A zero offset preserves the unshifted comparison at a tolerance boundary.
  const narrowTolerance = 0.009999999999999;
  for (const [comparison, left, right] of [
    ['equal', 20.01, 20],
    ['at-most', 20.01, 20],
    ['at-least', 20, 20.01],
  ]) {
    expect(await check(left, right, comparison, undefined, narrowTolerance)).toBeNull();
    expect(await check(left, right, comparison, 0, narrowTolerance)).toBeNull();
  }

  // Failure messages name both measured values, the offset, the target, and the operator.
  expect((await check(20, 25, 'equal', 0)).message).toBe(
    'top of "row" is 20, expected == top of "row-at" + 0 (25 + 0 = 25) (its box is 120×40)',
  );
  expect((await check(20, 20, 'at-least', 2)).message).toBe(
    'top of "row" is 20, expected >= top of "row-at" + 2 (20 + 2 = 22) (its box is 120×40)',
  );
  expect((await check(20, 20, 'at-most', -2)).message).toBe(
    'top of "row" is 20, expected <= top of "row-at" - 2 (20 - 2 = 18) (its box is 120×40)',
  );
  expect((await check(20, 20, 'equal', 2)).message).toBe(
    'top of "row" is 20, expected == top of "row-at" + 2 (20 + 2 = 22) (its box is 120×40)',
  );
  expect((await check(20, 20, 'at-least', 2, 0.5)).message).toBe(
    'top of "row" is 20, expected >= top of "row-at" + 2 (20 + 2 = 22) within 0.5 pt (its box is 120×40)',
  );
  expect((await check(3.13, 1.14, 'at-least', 2)).message).toBe(
    'top of "row" is 3.13, expected >= top of "row-at" + 2 (1.14 + 2 = 3.14) (its box is 120×40)',
  );
  for (const pos of [0, 20, 1000]) {
    expect(await check(pos, pos, 'at-least', 1e-16)).not.toBeNull();
    expect(await check(pos, pos, 'equal', 1e-16)).not.toBeNull();
    expect(await check(pos, pos, 'at-most', 1e-16)).toBeNull();
    expect(await check(pos, pos, 'at-least', 1e-16, 0)).not.toBeNull();
    expect(await check(pos, pos, 'at-least', 2e-16, 1e-16)).not.toBeNull();
    expect(await check(pos, pos, 'at-least', 2e-16, 2e-16)).toBeNull();
    expect(await check(pos, pos, 'at-most', -1e-16)).not.toBeNull();
  }
  expect(await layoutExpectation(makeSession(0, 0), tree, {
    target: 'row', dimension: 'top', comparison: 'equal', value: 4e-16, tolerance: 1e-16,
  })).not.toBeNull();
  expect(await check(1000.30, 1000.10, 'equal', 0.2)).toBeNull();
  expect(await check(21.30, 20.00, 'equal', 1.1, 0.2)).toBeNull();
  expect(await check(21.31, 20.00, 'equal', 1.1, 0.2)).not.toBeNull();
  expect(await check(22, 20, 'at-least', 2.0000000000000004, 3e-16)).not.toBeNull();
  expect(await check(22, 20, 'at-least', 2.0000000000000004, 4e-16)).toBeNull();
  // Shifted target keeps full precision so the failure message shows the difference that missed.
  expect((await check(22, 20, 'at-least', 2.00000000001)).message).toBe(
    'top of "row" is 22, expected >= top of "row-at" + 2.00000000001 (20 + 2.00000000001 = 22.00000000001) (its box is 120×40)',
  );
  expect((await check(22, 20, 'at-least', 2.0000000000000004)).message).toBe(
    'top of "row" is 22, expected >= top of "row-at" + 2.0000000000000004 (20 + 2.0000000000000004 = 22.0000000000000004) (its box is 120×40)',
  );
  expect((await check(0, 0, 'at-least', 1e-16)).message).toBe(
    'top of "row" is 0, expected >= top of "row-at" + 1e-16 (0 + 1e-16 = 0.0000000000000001) (its box is 120×40)',
  );
  expect((await check(20, 20, 'at-least', 1e-16)).message).toBe(
    'top of "row" is 20, expected >= top of "row-at" + 1e-16 (20 + 1e-16 = 20.0000000000000001) (its box is 120×40)',
  );
  expect((await check(-20, -20, 'at-least', 1e-50)).message).toBe(
    `top of "row" is -20, expected >= top of "row-at" + 1e-50 (-20 + 1e-50 = -19.${'9'.repeat(50)}) (its box is 120×40)`,
  );
  // Without an offset, the failure message stays unchanged.
  expect((await check(20, 25, 'equal', undefined)).message).toBe(
    'top of "row" is 20, expected top of "row-at" (25) (its box is 120×40)',
  );
});

engineTest.chromium('expect layout offset proves a pressed face translates while held on the web JS target and fails at rest', async () => {
  const dir = scratch('exact-layout-offset-');
  const contractFile = join(dir, 'app.contract');
  const testFile = join(dir, 'app.test.contract');
  const plan = join(dir, 'app.plan');
  const dist = join(dir, 'dist');
  // No return transition: releasing the press snaps back immediately, so the offset
  // assertion can only pass while the contact is genuinely held down.
  writeFileSync(contractFile, `component App
  state pressed = false
  state presses = 0
  state dragY = 0
  state dragStart = 0
  state dragging = false
  action onDown
    pressed = true
    presses = presses + 1
  action onUp
    pressed = false
  action dragDown(e: PointerEvent)
    dragging = true
    dragStart = e.clientY
    dragY = 0
  action dragMove(e: PointerEvent)
    if dragging
      dragY = e.clientY - dragStart
  action dragUp
    dragging = false
    dragY = 0
  view
    column padding="20px" gap="20px"
      box testId="row-at" width=120 height=40
        button "Row" testId="row" width=120 height=40 pointerdown=onDown pointerup=onUp
          translate=(pressed ? "0 6px" : "0 0")
      box testId="still-at" width=120 height=40
        button "Still" testId="still" width=120 height=40 pointerdown=onDown pointerup=onUp
      box testId="drag-row-at" width=120 height=40
        box testId="drag-row" width=120 height=40 touch-action="none" pointerdown=dragDown pointermove=dragMove pointerup=dragUp
          translate=(\`0 \${dragY}px\`)
      box testId="preview" width=120 height=40 display=(pressed ? "flex" : "none")
      row gap="8px"
        text "Rest" testId="label-at"
        text "Move" testId="label" translate=(pressed ? "0 6px" : "0 0")
      row gap="8px"
        box testId="dup" width=40 height=20
        box testId="dup" width=80 height=20
      column display="none"
        box padding="10px" testId="hidden-pad"
          text "Folded"
        box padding="10px"
          text "Hidden" testId="hidden-label"
      box padding="10px" width=40 height=20 transform="scale(0.1)" testId="scaled-pad"
        text "Tiny"
`);
  writeFileSync(testFile, `test "pressed face moves while held and returns after lift"
  tap "row" drag 0 0 press 300 hold 300 during "expect layout \\"row\\" top >= layout \\"row-at\\" top + 2" "expect layout \\"preview\\" height == 40"
  expect layout "row" top == layout "row-at" top
  expect layout "row" bottom == layout "row-at" top + 40
  expect layout "label" baseline == layout "label-at" baseline
test "offset fails after release"
  tap "row" drag 0 0 press 300
  expect layout "row" top >= layout "row-at" top + 2
test "still face fails held checkpoint naming both measures"
  tap "still" drag 0 0 press 300 hold 300 during "expect layout \\"still\\" top >= layout \\"still-at\\" top + 2"
test "moving drag leg checks layout during drag"
  tap "drag-row" drag 0 40 mouse over 120 hold 300 during "expect layout \\"drag-row\\" top >= layout \\"drag-row-at\\" top + 20"
  expect layout "drag-row" top == layout "drag-row-at" top
test "missing right-hand marker is refused before pointer down"
  tap "row" drag 0 0 press 300 hold 300 during "expect layout \\"row\\" top >= layout \\"missing-marker\\" top + 2"
test "ambiguous active testId is refused before pointer down"
  tap "row" drag 0 0 press 300 hold 300 during "expect layout \\"dup\\" width == 40"
`);
  const root = fileURLToPath(new URL('..', import.meta.url));
  const compiler = contractTool({ targetDir: process.env.CARGO_TARGET_DIR });
  expect(compiler).not.toBeNull();
  const compile = spawnSync(compiler.cmd, [...compiler.pre, 'build', contractFile, '-o', plan], { cwd: root, env: compiler.env, encoding: 'utf8' });
  expect(compile.status, compile.stderr).toBe(0);
  writeFileSync(join(dir, 'app.json'), JSON.stringify({
    name: 'LayoutOffset',
    app: { id: 'test.layout.offset', name: 'LayoutOffset' },
    host: { web: {} },
    rust: false,
  }));
  // Baseline inside `during "expect layout …"` is refused at compile time on either operand.
  for (const bad of [
    'tap "row" drag 0 0 press 300 hold 300 during "expect layout \\"label\\" baseline == layout \\"label-at\\" baseline"',
    'tap "row" drag 0 0 press 300 hold 300 during "expect layout \\"label\\" baseline >= 10"',
    'tap "row" drag 0 0 press 300 hold 300 during "expect layout \\"label\\" top >= layout \\"label-at\\" baseline"',
  ]) {
    const badFile = join(dir, 'bad-baseline.test.contract');
    writeFileSync(badFile, `test "refuse baseline"\n  ${bad}\n`);
    const badRes = spawnSync(compiler.cmd, [...compiler.pre, 'test', badFile, '--app', dir], { cwd: root, env: compiler.env, encoding: 'utf8' });
    expect(badRes.status).not.toBe(0);
    expect(badRes.stderr + badRes.stdout).toContain('baseline');
  }
  const compiledTests = spawnSync(compiler.cmd, [...compiler.pre, 'test', testFile, '--app', dir], { cwd: root, env: compiler.env, encoding: 'utf8' });
  expect(compiledTests.status, compiledTests.stderr).toBe(0);
  const { tests } = JSON.parse(compiledTests.stdout);
  const [pressStep, releasedEqualStep] = tests[0].steps;
  const pressedOffsetStep = tests[1].steps[1];
  expect(pressStep.during[0]).toMatchObject({
    op: 'expect-layout',
    target: 'row',
    dimension: 'top',
    comparison: 'at-least',
    value: { target: 'row-at', dimension: 'top', offset: 2 },
  });
  expect(pressedOffsetStep).toMatchObject({
    op: 'expect-layout',
    target: 'row',
    dimension: 'top',
    comparison: 'at-least',
    value: { target: 'row-at', dimension: 'top', offset: 2 },
  });
  const build = spawnSync(process.execPath, ['host/web-js/build.mjs', 'layout-offset', '--plan', plan, '--out', dist, '--render', 'none'],
    { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, encoding: 'utf8' });
  expect(build.status, build.stderr).toBe(0);
  const server = createServer((req, res) => serveBuildTree(dist, req, res));
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const url = `http://127.0.0.1:${server.address().port}/`;
  try {
    // Plain `during` targeted layout reads still produce the same held measurements.
    const s = await open({ host: 'web', app: dir, webDist: dist, url });
    try {
      const { drag } = planDragStep(s, {
        op: 'drag', target: 'row', dx: 0, dy: 0, press: 300, hold: 300,
        during: ['tree', 'layout row', 'layout row-at'],
      });
      const dragReply = await s.tap('row', { drag });
      expect(dragReply.error).toBeUndefined();
      expect(dragReply.during).toHaveLength(3);
      const [treeSnap, ...boxes] = dragReply.during;
      const sample = {
        layout: async (id) => boxes.find(({ node }) => node?.id === id),
      };
      expect(await layoutExpectation(sample, treeSnap.nodes, pressedOffsetStep)).toBeNull();
      expect((await layoutExpectation(sample, treeSnap.nodes, releasedEqualStep))?.message).toBe(
        'top of "row" is 26, expected top of "row-at" (20) (its box is 120×40)',
      );

      // A folded text whose parent's padding exceeds the parent's rectangle (a hidden parent, a scaled one) reports no
      // negative size, so a held checkpoint takes the box the ordinary step reads instead of refusing it as malformed.
      const hiddenTree = await s.tree();
      const foldedHidden = hiddenTree.nodes.find((n) => n.props?.text === 'Folded');
      const scaledFolded = hiddenTree.nodes.find((n) => n.props?.text === 'Tiny');
      const hiddenLabel = hiddenTree.nodes.find((n) => n.props?.testId === 'hidden-label');
      await s.carrier.evaluate(`document.querySelector('[data-testid="hidden-label"]').style.display = 'contents'`);
      for (const node of [foldedHidden, scaledFolded, hiddenLabel]) {
        const { w, h } = (await s.layout(node.id)).node.space.viewport;
        expect([node.id, w >= 0 && h >= 0]).toEqual([node.id, true]);
      }
      const heldHidden = await s.op({ op: 'layout', targets: ['hidden-label'] });
      expect(heldHidden.details[0].space.viewport).toEqual((await s.layout(hiddenLabel.id)).node.space.viewport);
      expect(await layoutExpectation(s, hiddenTree.nodes, { target: 'hidden-label', dimension: 'top', comparison: 'equal', value: 0 })).toBeNull();
      expect(await layoutExpectation(s, hiddenTree.nodes, {
        target: 'hidden-label', dimension: 'top', comparison: 'equal',
        value: { target: 'hidden-pad', dimension: 'top' },
      })).toBeNull();
    } finally {
      await s.close();
    }

    // End-to-end authored test runner check on the same web JS build.
    const r = await runTests({
      host: 'web',
      file: testFile,
      app: dir,
      webDist: dist,
      url,
      atEnd: async (session) => ({ presses: (await session.state()).slots.presses }),
    });
    expect(r.results[0].failures).toEqual([]);
    expect(r.results[0].end.presses).toBe(1);
    expect(r.results[1].failures).toHaveLength(1);
    expect(r.results[1].failures[0]).toContain(
      'top of "row" is 20, expected >= top of "row-at" + 2 (20 + 2 = 22) (its box is 120×40)',
    );
    expect(r.results[2].failures).toHaveLength(1);
    expect(r.results[2].failures[0]).toContain(
      'checkpoint 1: top of "still" is 80, expected >= top of "still-at" + 2 (80 + 2 = 82) (its box is 120×40)',
    );
    expect(r.results[3].failures).toEqual([]);
    expect(r.results[4].failures).toHaveLength(1);
    expect(r.results[4].failures[0]).toContain('checkpoint 1: top of "missing-marker" is absent');
    expect(r.results[4].end.presses).toBe(0);
    expect(r.results[5].failures).toHaveLength(1);
    expect(r.results[5].failures[0]).toContain('checkpoint 1: width of "dup" is ambiguous (2 active views carry testId "dup")');
    expect(r.results[5].end.presses).toBe(0);
    expect([r.passed, r.failed]).toEqual([2, 4]);
  } finally {
    server.close();
  }
}, 180_000);

engineTest.chromium('moving common parent measures both expect layout operands in one Chromium snapshot', async () => {
  const dir = scratch('exact-layout-moving-parent-');
  const testFile = join(dir, 'moving.test.contract');
  mkdirSync(join(dir, 'modules/web'), { recursive: true });
  writeFileSync(join(dir, 'app.json'), JSON.stringify({
    name: 'MovingParent',
    app: { id: 'test.layout.movingparent', name: 'MovingParent' },
    hatches: { rise: ['web'] },
    rust: false,
  }));
  writeFileSync(join(dir, 'app.contract'), `component App
  state presses: number = 0
  action onDown
    presses = presses + 1
  view
    column padding="20px"
      box hatch="rise" testId="parent" width=120 height=40
        box testId="row-at" width=120 height=40
          button "Still" testId="row" width=120 height=40 pointerdown=onDown
`);
  writeFileSync(join(dir, 'modules/web/index.js'), `export const abi = 1;
export const roster = {};
export function element(e) {
  if (e.hatch !== 'rise') return;
  let y = 240;
  const step = () => {
    y = y <= 20 ? 240 : y - 4;
    e.element.style.transform = \`translateY(\${y}px)\`;
  };
  e.element.style.transform = \`translateY(\${y}px)\`;
  const timer = setInterval(step, 4);
  return { end() { clearInterval(timer); } };
}
`);
  writeFileSync(testFile, `test "held checkpoint fails when only the common parent moves"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" top >= layout \\"row-at\\" top + 2"
`);
  const root = fileURLToPath(new URL('..', import.meta.url));
  const built = spawnSync(process.execPath, ['host/web/build.mjs', '--render', 'none'], {
    cwd: root,
    env: { ...process.env, EXACT_APP_DIR: dir },
    encoding: 'utf8',
  });
  expect(built.status, built.stderr + built.stdout).toBe(0);

  // Verify the `targets` snapshot wire contract (valid details, deduplication, malformed bounds)
  // directly on the built web-js app, then run the held checkpoint test end to end.
  const s = await open({ host: 'web', app: dir });
  try {
    const tree = await s.tree();
    const row = tree.nodes.find((n) => n.props?.testId === 'row');
    const marker = tree.nodes.find((n) => n.props?.testId === 'row-at');
    const byTarget = await s.op({ op: 'layout', targets: ['row', 'row-at', 'missing', 'row'] });
    expect(byTarget.ids).toEqual([row.id, marker.id]);
    expect(byTarget.details).toHaveLength(2);
    expect(byTarget.details[0].id).toBe(row.id);
    expect(byTarget.details[0].props?.testId).toBe('row');
    expect(byTarget.details[1].id).toBe(marker.id);
    expect(byTarget.details[1].props?.testId).toBe('row-at');
    expect(byTarget.details[0].space.viewport.y).toBe(byTarget.details[1].space.viewport.y);
    expect(Array.isArray(byTarget.tree) && byTarget.tree.length > 0).toBe(true);
    for (const [bad, pattern] of [
      [{ targets: [] }, 'non-empty array'],
      [{ id: row.id, targets: ['row'] }, 'cannot be combined'],
      [{ id: row.id, targets: ['row'], world: true }, 'cannot be combined'],
      [{ targets: ['row'], entity: 'hero' }, 'cannot be combined'],
      [{ targets: ['row'], agree: false }, 'cannot be combined'],
      [{ targets: ['row'], native: false }, 'cannot be combined'],
      [{ targets: [1] }, 'string testIds'],
      [{ targets: Array(65).fill('row') }, 'at most 64'],
    ]) {
      await expect(s.op({ op: 'layout', ...bad })).rejects.toThrow(pattern);
    }
  } finally {
    await s.close();
  }

  const r = await runTests({ host: 'web', file: testFile, app: dir });
  expect([r.passed, r.failed]).toEqual([0, 1]);
  const checkpointMatch = /checkpoint 1: top of "row" is (\d+(?:\.\d+)?), expected >= top of "row-at" \+ 2 \((\d+(?:\.\d+)?) \+ 2 =/.exec(r.results[0].failures[0] ?? '');
  expect(checkpointMatch, r.results[0].failures.join('\n')).not.toBeNull();
  expect(checkpointMatch[1]).toBe(checkpointMatch[2]);
}, 180_000);

engineTest.chromium('duplicate active testId introduced during press or via DOM hatch fails in one Chromium snapshot', async () => {
  const dir = scratch('exact-layout-dup-snapshot-');
  const testFile = join(dir, 'dup.test.contract');
  mkdirSync(join(dir, 'modules/web'), { recursive: true });
  writeFileSync(join(dir, 'app.json'), JSON.stringify({
    name: 'DupSnapshot',
    app: { id: 'test.layout.dupsnapshot', name: 'DupSnapshot' },
    hatches: { dupdom: ['web'] },
    rust: false,
  }));
  writeFileSync(join(dir, 'app.contract'), `component App
  state pressed = false
  state presses = 0
  action onDown
    pressed = true
    presses = presses + 1
  action onUp
    pressed = false
  view
    column padding="20px" gap="12px"
      box testId="row-at" width=120 height=40
        button "Row" testId="row" width=120 height=40 pointerdown=onDown pointerup=onUp
          translate=(pressed ? "0 6px" : "0 0")
      box testId=(pressed ? "row" : "other") width=120 height=40
      button "Dup" hatch="dupdom" testId="hatch-box" width=120 height=40
`);
  writeFileSync(join(dir, 'modules/web/index.js'), `export const abi = 1;
export const roster = {};
export function element(e) {
  if (e.hatch !== 'dupdom') return;
  const onDown = () => { e.element.dataset.testid = 'row'; };
  e.element.addEventListener('pointerdown', onDown);
  return { end() { e.element.removeEventListener('pointerdown', onDown); } };
}
`);
  writeFileSync(testFile, `test "commit creating a second active row during hold fails ambiguity check"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" top >= layout \\"row-at\\" top + 2"
`);
  const root = fileURLToPath(new URL('..', import.meta.url));
  const built = spawnSync(process.execPath, ['host/web/build.mjs', '--render', 'none'], {
    cwd: root,
    env: { ...process.env, EXACT_APP_DIR: dir },
    encoding: 'utf8',
  });
  expect(built.status, built.stderr + built.stdout).toBe(0);

  // Contract commit during press adds a second active "row"; held checkpoint must see ambiguity in its snapshot.
  const r = await runTests({ host: 'web', file: testFile, app: dir });
  expect([r.passed, r.failed]).toEqual([0, 1]);
  expect(r.results[0].failures[0]).toContain('checkpoint 1: top of "row" is ambiguous (2 active views carry testId "row")');

  // Direct DOM hatch mutation without a commit (epoch unchanged) is also caught atomically in preflight before pointer down.
  const s = await open({ host: 'web', app: dir });
  try {
    await s.clock('data');
    const before = await s.op({ op: 'layout', targets: ['row', 'row-at'] });
    expect(before.ids).toHaveLength(2);
    await s.tap('hatch-box');
    const after = await s.op({ op: 'layout', targets: ['row', 'row-at'] });
    expect(after.epoch).toBe(before.epoch);
    expect(after.ids).toHaveLength(1);
    const { drag } = planDragStep(s, {
      op: 'drag', target: 'row', dx: 0, dy: 0, press: 50, hold: 100,
      during: [{ op: 'expect-layout', target: 'row', dimension: 'top', comparison: 'at-least', value: { target: 'row-at', dimension: 'top', offset: 2 }, line: 2 }],
    });
    await expect(s.tap('row', { drag })).rejects.toThrow('checkpoint 1: top of "row" is ambiguous (2 active views carry testId "row")');
    expect((await s.state()).slots.presses).toBe(0);
  } finally {
    await s.close();
  }
}, 180_000);

test('layout refuses stale nodes, records mismatches and checks the replay’s own screenshots', () => {
  const dir = scratch('exact-layout-stale-stop-'), testFile = join(dir, 'app.test.contract');
  writeFileSync(join(dir, 'app.contract'), 'component App\n  view\n    box testId="row" width=120 height=40\n');
  writeFileSync(testFile, `test "stale node stops before tap submit"
  expect layout "row" width == 40
  tap "submit"
test "a width mismatch still runs the tap and compares the row before and after"
  expect layout "row" width == 40
  perf
    screenshot "row.png"
    expect screenshot "row" matches "row.png"
    tap "submit"
    screenshot "after/row.png"
  expect screenshot "row" matches "row.png"
  screenshot "row.png"
  expect screenshot "row" matches "row.png"
test "a different test still reads its fixture"
  expect screenshot "row" matches "row.png"
`);
  const root = fileURLToPath(new URL('..', import.meta.url)), script = join(dir, 'drive.mjs');
  writeFileSync(script, `import { mock } from 'bun:test';
import { writeFileSync } from 'node:fs';
import { encodePng } from ${JSON.stringify(join(root, 'scripts/png.mjs'))};
const image = shade => encodePng({ width: 120, height: 40, data: Buffer.alloc(120 * 40 * 4, Buffer.from([shade, shade, shade, 255])) });
writeFileSync('row.png', image(255));
const taps = [];
let run = 0;
mock.module(${JSON.stringify(join(root, 'scripts/agent.mjs'))}, () => ({
  open: async () => {
    const id = ++run, row = { id: 1, type: 'View', props: { testId: 'row' } };
    return {
      host: 'linux', session: 'main', now: 0, carrier: { hostLines: [] },
      async perf() { return { plan: 'row', sites: [] }; },
      async screenshot(path) {
        writeFileSync(path, image(taps.at(-1)?.[0] === id ? 0 : 255));
        return { screenshot: path, w: 120, h: 40 };
      },
      async clock() { return { clock: 0, settled: true }; },
      async state() { return { slots: {}, derives: {}, resources: {}, mutationRequests: 0 }; },
      async tree() { return { generation: 1, epoch: 1, incarnation: 1, nodes: [row, { id: 2, type: 'Pressable', props: { testId: 'submit' } }] }; },
      async layout(nid) {
        if (id === 1) throw Object.assign(new Error(\`layout: stale node #\${nid}\`), { reply: { error: \`stale node #\${nid}\` } });
        return { node: { generation: 1, epoch: 1, incarnation: 1, ...row, space: { viewport: { x: 0, y: 0, w: 120, h: 40 } } } };
      },
      async op() { return { lines: [], next: 0 }; },
      async tap(target) { taps.push([id, target]); return { tapped: 2, delivery: 'recognized' }; },
      async logs() { return { lines: [], host: [] }; }, async close() {},
    };
  },
}));
const { runTests } = await import(${JSON.stringify(join(root, 'scripts/agent-test.mjs'))});
const r = await runTests({ host: 'linux', app: process.cwd(), file: ${JSON.stringify(testFile)}, replayShots: 'replay' });
console.log(JSON.stringify({ taps, failures: r.results.map(x => x.failures) }));
`);
  const out = spawnSync(process.execPath, [script], { cwd: dir, encoding: 'utf8' });
  expect(out.status, out.stderr).toBe(0);
  const { taps, failures } = JSON.parse(out.stdout.trim().split('\n').at(-1));
  expect(taps).toEqual([[2, 'submit']]);
  expect(failures.map(list => list.length)).toEqual([1, 2, 0]);
  expect(failures[0][0]).toContain('layout: stale node #1');
  expect(failures[1][0]).toContain('width of "row" is 120, expected 40');
  expect(failures[1][1]).toContain('line 11: 4800 of 4800 points differ');
});

test('drag layout preflight stays within one bounded snapshot and rejects >64 distinct targets before input', async () => {
  const { readLayoutTargetsSnapshot, validateLayoutDetail } = await import('./agent-compare.mjs');
  const nodes64 = Array.from({ length: 64 }, (_, i) => ({ id: i + 1, type: 'Box', props: { testId: `t${i}` } }));
  let reads = 0;
  const s64 = {
    async op(req) {
      reads++;
      const ids = req.targets.map((t) => nodes64.find((n) => n.props.testId === t)?.id).filter((id) => id != null);
      return {
        generation: 1,
        epoch: 1,
        incarnation: 1,
        tree: nodes64,
        ids,
        details: ids.map((id) => ({ generation: 1, epoch: 1, incarnation: 1, id, type: 'Box', props: nodes64[id - 1].props, space: { viewport: { x: 0, y: 0, w: 10, h: 10 } } })),
      };
    },
  };
  const leg1 = Array.from({ length: 32 }, (_, i) => ({
    op: 'expect-layout', target: `t${i * 2}`, dimension: 'top', comparison: 'equal', value: { target: `t${i * 2 + 1}`, dimension: 'top' }, line: 2,
  }));
  const atCap = planDragStep(s64, {
    op: 'drag', target: 't0', dx: 0, dy: 0, hold: 100, during: leg1,
    path: [{ dx: 0, dy: 0, hold: 100, during: [{ op: 'expect-layout', target: 't0', dimension: 'top', comparison: 'equal', value: 0, line: 2 }] }],
  });
  await atCap.drag.beforeInput([{ dx: 0, dy: 0 }, { dx: 0, dy: 0 }]);
  expect(reads).toBe(1);

  expect(() => planDragStep(s64, {
    op: 'drag', target: 't0', dx: 0, dy: 0, hold: 100, during: leg1,
    path: [{ dx: 0, dy: 0, hold: 100, during: [{ op: 'expect-layout', target: 't64', dimension: 'top', comparison: 'equal', value: 0, line: 2 }] }],
  })).toThrow('at most 64 distinct layout targets (found 65)');

  // Malformed target snapshot replies, missing/contradictory identity tags, and invalid per-detail
  // envelopes throw rather than turning into deferred checkpoint failures or passing geometry.
  const idTags = { generation: 1, epoch: 1, incarnation: 1 };
  const rowNode = { id: 1, type: 'View', props: { testId: 'row' } };
  const rowAtNode = { id: 2, type: 'View', props: { testId: 'row-at' } };
  const otherNode = { id: 9, type: 'View', props: { testId: 'other' } };
  const rowBox = { viewport: { x: 0, y: 26, w: 120, h: 40 } };
  const goodDetail = { ...idTags, ...rowNode, space: rowBox };
  const rowAtDetail = { ...idTags, ...rowAtNode, space: rowBox };
  const otherDetail = { ...idTags, ...otherNode, space: rowBox };
  const badGeometry = [
    'box',
    { viewport: { x: 0, y: 26, w: -10, h: 40 } },
    { viewport: { x: 0, y: 26, w: 120, h: -1 } },
    { viewport: { x: 0, y: 26, w: 'wrong', h: 40 } },
    { viewport: { x: '0', y: 26, w: 120, h: 40 } },
    { viewport: { x: 0, y: 26, w: 120 } },
    { viewport: [0, 26, 120, 40] },
    { viewport: { x: 0, y: 26, w: 120, h: 40 }, baseline: '30' },
  ];
  const unavailableGeometry = [
    undefined,
    { viewport: null, unavailable: 'no view of its own' },
    { viewport: { x: null, y: null, w: null, h: null } },
    { viewport: { x: 0, y: 26, w: 0, h: 0 }, baseline: null },
  ];
  for (const bad of [
    null,
    { ...idTags, tree: [], ids: [1], details: [] },
    { ...idTags, tree: [], ids: [2], details: [{ ...idTags, id: 2, type: 'View', props: { testId: 'row' }, space: rowBox }] },
    { ...idTags, tree: [rowNode], ids: [], details: [] },
    { ...idTags, tree: [rowNode, { id: 2, type: 'View', props: { testId: 'row' } }], ids: [1], details: [goodDetail] },
    { ...idTags, tree: [{ ...rowNode, unshown: 'omitted by the navigation bar' }], ids: [1], details: [goodDetail] },
    { ...idTags, tree: [{ id: 'bad', type: 'View', props: { testId: 'row' } }], ids: [], details: [] },
    { ...idTags, tree: null, ids: [], details: [] },
    { ...idTags, tree: [], ids: [1, 1], details: [{}, {}] },
    { ...idTags, tree: [], ids: ['1'], details: [{}] },
    { ...idTags, tree: [], ids: [1], details: [null] },
    { error: '' },
    { ...idTags, error: null, tree: [], ids: [], details: [] },
    { malformed: true, error: 'bad targets' },
    { malformed: true, error: 'layout snapshot: node #1 detail omitted valid commit tags' },
    { ...idTags, malformed: 'yes', tree: [], ids: [], details: [] },
    { epoch: 1, incarnation: 1, tree: [rowNode], ids: [1], details: [goodDetail] },
    { generation: 1, epoch: 1, tree: [rowNode], ids: [1], details: [goodDetail] },
    { generation: 1, incarnation: 1, tree: [rowNode], ids: [1], details: [goodDetail] },
    { ...idTags, tree: [rowNode], ids: [1], details: [{ ...rowNode, space: rowBox }] },
    { ...idTags, tree: [rowNode], ids: [1], details: [{ epoch: 1, incarnation: 1, ...rowNode, space: rowBox }] },
    { ...idTags, tree: [rowNode], ids: [1], details: [{ generation: 1, epoch: 1, ...rowNode, space: rowBox }] },
    { ...idTags, tree: [rowNode], ids: [1], details: [{ generation: 1, incarnation: 1, ...rowNode, space: rowBox }] },
    { ...idTags, tree: [rowNode], ids: [1], details: [{ ...goodDetail, generation: 2 }] },
    { ...idTags, tree: [rowNode], ids: [1], details: [{ ...goodDetail, incarnation: 2 }] },
    { ...idTags, tree: [rowNode], ids: [1], details: [{ ...goodDetail, epoch: 2 }] },
    { ...idTags, tree: [rowNode], ids: [1], details: [{ error: 'stale node #1', generation: 1, incarnation: 1, epoch: 2 }] },
    { ...idTags, tree: [rowNode], ids: [1], details: [{ malformed: true, ...goodDetail }] },
    { ...idTags, tree: [rowNode], ids: [1], details: [{ malformed: true, error: 'bad detail', ...rowNode }] },
    { ...idTags, tree: [rowNode], ids: [1], details: [{ malformed: 'yes', ...goodDetail }] },
    { ...idTags, tree: [rowNode], ids: [1], details: [{ error: '', ...goodDetail }] },
    { ...idTags, tree: [rowNode], ids: [1], details: [{ error: null, ...goodDetail }] },
    { ...idTags, tree: [rowNode], ids: [1], details: [{ error: 42, ...rowNode }] },
    { ...idTags, tree: [rowNode], ids: [1], details: [{ refused: 'bad', ...rowNode }] },
    ...badGeometry.map((space) => ({ ...idTags, tree: [rowNode], ids: [1], details: [{ ...goodDetail, space }] })),
  ]) {
    await expect(readLayoutTargetsSnapshot({ op: async () => bad }, ['row'])).rejects.toThrow();
  }
  for (const space of unavailableGeometry) {
    const read = await readLayoutTargetsSnapshot({ op: async () => ({ ...idTags, tree: [rowNode], ids: [1], details: [{ ...goodDetail, space }] }) }, ['row']);
    expect(read.byId.get(1).space).toEqual(space);
  }
  for (const [targets, bad] of [
    [['row', 'missing'], { ...idTags, tree: [rowNode, otherNode], ids: [1, 9], details: [goodDetail, otherDetail] }],
    [['row', 'row-at'], { ...idTags, tree: [rowNode, rowAtNode], ids: [2, 1], details: [rowAtDetail, goodDetail] }],
    [['row', 'row-at'], { ...idTags, tree: [rowNode, { id: 1, type: 'View', props: { testId: 'row-at' } }], ids: [1], details: [goodDetail] }],
    [['row'], {
      ...idTags,
      tree: [{ id: 7, type: 'View', props: { testId: 'row' } }, { id: 7, type: 'View', props: { testId: 'other' } }],
      ids: [7],
      details: [{ ...idTags, id: 7, type: 'View', props: { testId: 'row' }, space: { viewport: { x: 0, y: 20, w: 120, h: 40 } } }],
    }],
    [['row'], {
      ...idTags,
      tree: [rowNode, { id: 'bad', type: 'View', props: { testId: 'other' } }],
      ids: [1],
      details: [goodDetail],
    }],
  ]) {
    await expect(readLayoutTargetsSnapshot({ op: async () => bad }, targets)).rejects.toThrow();
  }
  for (const badDetail of [
    { malformed: true, ...goodDetail },
    { malformed: true, error: 'bad detail', ...rowNode },
    { malformed: 'yes', ...goodDetail },
    { error: '', ...goodDetail },
    { error: null, ...goodDetail },
    { error: 42, ...rowNode },
    { refused: 'bad', ...rowNode },
    { ...rowNode, space: rowBox },
    { epoch: 1, incarnation: 1, ...rowNode, space: rowBox },
    { generation: 1, epoch: 1, ...rowNode, space: rowBox },
    { generation: 1, incarnation: 1, ...rowNode, space: rowBox },
    { ...goodDetail, generation: 2 },
    { ...goodDetail, incarnation: 2 },
    { ...goodDetail, epoch: 2 },
  ]) {
    expect(() => validateLayoutDetail(badDetail, 'row', rowNode, idTags, idTags)).toThrow();
  }
  expect(() => validateLayoutDetail(undefined, 'row', rowNode, idTags, idTags)).toThrow('layout snapshot omitted detail for "row" (#1)');
  expect(() => validateLayoutDetail(goodDetail, 'row', rowNode, idTags, { ...idTags, generation: 2 })).toThrow();
  expect(() => validateLayoutDetail(goodDetail, 'row', rowNode, { ...idTags, generation: 2 }, idTags)).toThrow();
  expect(() => validateLayoutDetail(goodDetail, 'row', rowNode, { ...idTags, incarnation: 2 }, idTags)).toThrow();
  expect(() => validateLayoutDetail(goodDetail, 'row', rowNode, { incarnation: 1 }, idTags)).toThrow();
  expect(() => validateLayoutDetail(goodDetail, 'row', rowNode, idTags, { generation: 1, incarnation: 1 })).toThrow();
  const refusal = await readLayoutTargetsSnapshot(
    { op: async () => ({ error: 'The UIKit targets are moving. Run clock settle first.' }) },
    ['row'],
  );
  expect(refusal).toEqual({ error: 'The UIKit targets are moving. Run clock settle first.' });
  const spanned = await readLayoutTargetsSnapshot(
    { op: async () => ({ error: 'layout snapshot spanned a commit during inspection' }) },
    ['row'],
  );
  expect(spanned).toEqual({ error: 'layout snapshot spanned a commit during inspection' });
});

test('malformed held layout reply aborts before following tap submit while host read refusal stays deferred', () => {
  const dir = scratch('exact-layout-malformed-stop-');
  writeFileSync(join(dir, 'app.json'), JSON.stringify({
    name: 'MalformedStop',
    app: { id: 'test.layout.malformedstop', name: 'MalformedStop' },
    host: { web: {} },
    rust: false,
  }));
  writeFileSync(join(dir, 'app.contract'), `component App
  view
    column
      box testId="row" width=120 height=40
      box testId="row-at" width=120 height=40
      button "Submit" testId="submit"
`);
  const testFile = join(dir, 'app.test.contract');
  writeFileSync(testFile, `test "malformed held reply stops before tap submit"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" top >= layout \\"row-at\\" top + 2"
  tap "submit"
test "omitted detail stops before tap submit"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" top >= layout \\"row-at\\" top + 2"
  tap "submit"
test "omitted node type stops before tap submit"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" top >= layout \\"row-at\\" top + 2"
  tap "submit"
test "malformed detail with matching box aborts before tap submit"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" top == 26"
  tap "submit"
test "malformed detail with error aborts before tap submit"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" top == 26"
  tap "submit"
test "invalid detail error shape aborts before tap submit"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" top == 26"
  tap "submit"
test "well-formed moving refusal stays deferred after lift"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" top >= layout \\"row-at\\" top + 2"
  tap "submit"
test "well-formed detail host refusal stays deferred after lift"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" top == 26"
  tap "submit"
test "detail naming another node than its tree entry stops before tap submit"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" top >= layout \\"row-at\\" top + 2"
  tap "submit"
test "empty tree with returned id and detail stops before tap submit"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" top == 26"
  tap "submit"
test "ambiguous tree with returned id stops before tap submit"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" top == 26"
  tap "submit"
test "malformed missing-tags reply stops before tap submit"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" top == 26"
  tap "submit"
test "negative width stops before tap submit"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" width <= 1"
  tap "submit"
test "non-numeric width stops before tap submit"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" width <= 1"
  tap "submit"
test "spanned commit host refusal stays deferred after lift"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" top == 26"
  tap "submit"
test "duplicate node id on unrelated tree entry stops before tap submit"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" top == 20"
  tap "submit"
`);
  const root = fileURLToPath(new URL('..', import.meta.url));
  const script = join(dir, 'drive.mjs');
  writeFileSync(script, `import { mock } from 'bun:test';
import { sessionInput } from ${JSON.stringify(join(root, 'scripts/agent-input.mjs'))};
const taps = [];
const cancels = [];
let run = 0;
const tree = [
  { id: 1, type: 'View', props: { testId: 'row' } },
  { id: 2, type: 'View', props: { testId: 'row-at' } },
  { id: 3, type: 'Pressable', props: { testId: 'submit' } },
];
const validReply = {
  generation: 1, epoch: 1, incarnation: 1, tree, ids: [1, 2],
  details: [
    { generation: 1, epoch: 1, incarnation: 1, id: 1, type: 'View', props: { testId: 'row' }, space: { viewport: { x: 0, y: 0, w: 120, h: 40 } } },
    { generation: 1, epoch: 1, incarnation: 1, id: 2, type: 'View', props: { testId: 'row-at' }, space: { viewport: { x: 0, y: 0, w: 120, h: 40 } } },
  ],
};
mock.module(${JSON.stringify(join(root, 'scripts/agent.mjs'))}, () => ({
  open: async () => {
    const id = ++run;
    let targetReads = 0;
    const carrier = {
      hostLines: [],
      async reveal() { return { scrolled: false }; },
      async input(nid, kind) {
        if (kind === 'cancel' || kind === 'up') cancels.push([id, kind]);
        return { at: [60, 20], delivery: 'platform', clock: 0 };
      },
    };
    const s = {
      host: 'linux', session: 'main', now: 0, contact: null, held: null, carrier,
      async clock() { return { clock: 0, settled: true }; },
      async state() { return { slots: {}, derives: {}, resources: {}, mutationRequests: 0 }; },
      async tree() { return { generation: 1, epoch: 1, incarnation: 1, nodes: tree }; },
      async target(name) { const n = tree.find((x) => x.props.testId === name); return { id: n.id }; },
      async find(name) { return tree.find((x) => x.props.testId === name); },
      async layout() { return { viewport: { w: 400, h: 400 }, nodes: [{ id: 1, x: 0, y: 0, w: 120, h: 40 }, { id: 2, x: 0, y: 0, w: 120, h: 40 }, { id: 3, x: 0, y: 80, w: 120, h: 40 }] }; },
      async op(req) {
        if (req.op === 'logs') return { lines: [], next: 0 };
        if (req.op === 'layout' && Array.isArray(req.targets)) {
          targetReads++;
          if (targetReads === 1) {
            return req.targets.length === 1
              ? { generation: 1, epoch: 1, incarnation: 1, tree, ids: [1], details: [validReply.details[0]] }
              : validReply;
          }
          if (id === 1) return { generation: 1, epoch: 1, incarnation: 1, tree: [], ids: [1], details: [] };
          if (id === 2) return { generation: 1, epoch: 1, incarnation: 1, tree, ids: [], details: [] };
          if (id === 3) return {
            generation: 1, epoch: 1, incarnation: 1, tree, ids: [1, 2],
            details: [
              { generation: 1, epoch: 1, incarnation: 1, id: 1, props: { testId: 'row' }, space: { viewport: { x: 0, y: 6, w: 120, h: 40 } } },
              { generation: 1, epoch: 1, incarnation: 1, id: 2, type: 'View', props: { testId: 'row-at' }, space: { viewport: { x: 0, y: 0, w: 120, h: 40 } } },
            ],
          };
          if (id === 4) return {
            generation: 1, epoch: 1, incarnation: 1, tree, ids: [1],
            details: [{ malformed: true, generation: 1, epoch: 1, incarnation: 1, id: 1, type: 'View', props: { testId: 'row' }, space: { viewport: { x: 0, y: 26, w: 120, h: 40 } } }],
          };
          if (id === 5) return {
            generation: 1, epoch: 1, incarnation: 1, tree, ids: [1],
            details: [{ malformed: true, error: 'bad layout detail', id: 1, type: 'View', props: { testId: 'row' } }],
          };
          if (id === 6) return {
            generation: 1, epoch: 1, incarnation: 1, tree, ids: [1],
            details: [{ error: '', generation: 1, epoch: 1, incarnation: 1, id: 1, type: 'View', props: { testId: 'row' }, space: { viewport: { x: 0, y: 26, w: 120, h: 40 } } }],
          };
          if (id === 7) return { error: 'The UIKit targets are moving. Run clock settle first.' };
          if (id === 8) return {
            generation: 1, epoch: 1, incarnation: 1, tree, ids: [1],
            details: [{ error: 'stale node #1' }],
          };
          if (id === 9) return {
            generation: 1, epoch: 1, incarnation: 1, tree, ids: [1, 2],
            details: [
              validReply.details[0],
              { generation: 1, epoch: 1, incarnation: 1, id: 9, type: 'View', props: { testId: 'row-at' }, space: { viewport: { x: 0, y: 0, w: 120, h: 40 } } },
            ],
          };
          if (id === 10) return {
            generation: 1, epoch: 1, incarnation: 1, tree: [], ids: [2],
            details: [
              { generation: 1, epoch: 1, incarnation: 1, id: 2, type: 'View', props: { testId: 'row' }, space: { viewport: { x: 0, y: 26, w: 120, h: 40 } } },
            ],
          };
          if (id === 11) return {
            generation: 1, epoch: 1, incarnation: 1,
            tree: [
              { id: 1, type: 'View', props: { testId: 'row' } },
              { id: 4, type: 'View', props: { testId: 'row' } },
            ],
            ids: [1],
            details: [validReply.details[0]],
          };
          if (id === 12) return {
            malformed: true,
            error: 'layout snapshot: node #1 detail omitted valid commit tags',
          };
          if (id === 13 || id === 14) return {
            generation: 1, epoch: 1, incarnation: 1, tree, ids: [1],
            details: [{ ...validReply.details[0], space: { viewport: { x: 0, y: 0, w: id === 13 ? -10 : 'wrong', h: 40 } } }],
          };
          if (id === 16) return {
            generation: 1, epoch: 1, incarnation: 1,
            tree: [
              { id: 7, type: 'View', props: { testId: 'row' } },
              { id: 7, type: 'View', props: { testId: 'other' } },
            ],
            ids: [7],
            details: [
              { generation: 1, epoch: 1, incarnation: 1, id: 7, type: 'View', props: { testId: 'row' }, space: { viewport: { x: 0, y: 20, w: 120, h: 40 } } },
            ],
          };
          return { error: 'layout snapshot spanned a commit during inspection' };
        }
        return {};
      },
      async tagged(r) { return r; },
      async landed(r) { return r; },
      async logs() { return { lines: [], host: [] }; },
      async close() {},
    };
    const input = sessionInput(s, { carrier, host: 'linux', timing: 'agent', touch: 'agent', app: {} });
    Object.assign(s, input);
    const dragTap = s.tap;
    s.tap = async (target, opts) => {
      if (!opts?.drag) { taps.push([id, target]); return { tapped: 3, delivery: 'recognized' }; }
      return dragTap(target, opts);
    };
    return s;
  },
}));
const { runTests } = await import(${JSON.stringify(join(root, 'scripts/agent-test.mjs'))});
const r = await runTests({ host: 'linux', app: ${JSON.stringify(dir)}, file: ${JSON.stringify(testFile)} });
console.log(JSON.stringify({ taps, cancels, results: r.results.map(x => ({ name: x.name, failures: x.failures })) }));
`);
  const out = spawnSync(process.execPath, [script], { cwd: root, env: process.env, encoding: 'utf8' });
  expect(out.status, out.stderr).toBe(0);
  const parsed = JSON.parse(out.stdout.trim().split('\n').at(-1));
  expect(parsed.taps).toEqual([[7, 'submit'], [8, 'submit'], [15, 'submit']]);
  for (const aborted of [1, 2, 3, 4, 5, 6, 9, 10, 11, 12, 13, 14, 16]) {
    expect(parsed.cancels.some(([id, kind]) => id === aborted && kind === 'cancel')).toBe(true);
  }
  expect(parsed.results[0].failures[0]).toContain('layout snapshot returned mismatched tree or detail count');
  expect(parsed.results[1].failures[0]).toContain('layout snapshot ids ([]) contradicted resolved tree targets ([1, 2])');
  expect(parsed.results[2].failures[0]).toContain('layout: target "row" changed during inspection (expected View, got no type)');
  expect(parsed.results[3].failures[0]).toContain('malformed layout detail');
  expect(parsed.results[4].failures[0]).toContain('bad layout detail');
  expect(parsed.results[5].failures[0]).toContain('layout snapshot detail returned invalid error');
  expect(parsed.results[6].failures[0]).toContain('checkpoint 1: layout read failed: The UIKit targets are moving. Run clock settle first.');
  expect(parsed.results[7].failures[0]).toContain('checkpoint 1: top of "row" is unknown: stale node #1');
  expect(parsed.results[8].failures).toEqual([expect.stringContaining('layout: target "row-at" changed during inspection (expected node #2, got #9)')]);
  expect(parsed.results[9].failures).toEqual([expect.stringContaining('layout snapshot ids ([2]) contradicted resolved tree targets ([])')]);
  expect(parsed.results[10].failures).toEqual([expect.stringContaining('layout snapshot ids ([1]) contradicted resolved tree targets ([])')]);
  expect(parsed.results[11].failures).toEqual([expect.stringContaining('layout snapshot: node #1 detail omitted valid commit tags')]);
  expect(parsed.results[12].failures).toEqual([expect.stringContaining('layout snapshot detail #1 returned invalid viewport box {"x":0,"y":0,"w":-10,"h":40}')]);
  expect(parsed.results[13].failures).toEqual([expect.stringContaining('layout snapshot detail #1 returned invalid viewport box {"x":0,"y":0,"w":"wrong","h":40}')]);
  expect(parsed.results[14].failures[0]).toContain('checkpoint 1: layout read failed: layout snapshot spanned a commit during inspection');
  expect(parsed.results[15].failures).toEqual([expect.stringContaining('layout snapshot tree reused node id #7')]);
});

test('missing or contradictory snapshot identity aborts held drags before following tap submit', () => {
  const dir = scratch('exact-layout-identity-stop-');
  writeFileSync(join(dir, 'app.json'), JSON.stringify({
    name: 'IdentityStop',
    app: { id: 'test.layout.identitystop', name: 'IdentityStop' },
    host: { web: {} },
    rust: false,
  }));
  writeFileSync(join(dir, 'app.contract'), `component App
  view
    column
      box testId="row" width=120 height=40
      box testId="row-at" width=120 height=40
      button "Submit" testId="submit"
`);
  const testFile = join(dir, 'app.test.contract');
  writeFileSync(testFile, `test "held checkpoint omits detail generation and incarnation"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" top >= layout \\"row-at\\" top + 2"
  tap "submit"
test "held checkpoint mixes row and row-at across epochs"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" top >= layout \\"row-at\\" top + 2"
  tap "submit"
test "held checkpoint detail generation contradicts reply"
  tap "row" drag 0 0 press 50 hold 100 during "expect layout \\"row\\" top >= layout \\"row-at\\" top + 2"
  tap "submit"
`);
  const root = fileURLToPath(new URL('..', import.meta.url));
  const script = join(dir, 'drive.mjs');
  writeFileSync(script, `import { mock } from 'bun:test';
import { sessionInput } from ${JSON.stringify(join(root, 'scripts/agent-input.mjs'))};
const taps = [];
const cancels = [];
let run = 0;
const tree = [
  { id: 1, type: 'View', props: { testId: 'row' } },
  { id: 2, type: 'View', props: { testId: 'row-at' } },
  { id: 3, type: 'Pressable', props: { testId: 'submit' } },
];
const rowBox = { viewport: { x: 0, y: 26, w: 120, h: 40 } };
const restBox = { viewport: { x: 0, y: 20, w: 120, h: 40 } };
const validReply = {
  generation: 1, epoch: 1, incarnation: 1, tree, ids: [1, 2],
  details: [
    { generation: 1, epoch: 1, incarnation: 1, id: 1, type: 'View', props: { testId: 'row' }, space: restBox },
    { generation: 1, epoch: 1, incarnation: 1, id: 2, type: 'View', props: { testId: 'row-at' }, space: restBox },
  ],
};
mock.module(${JSON.stringify(join(root, 'scripts/agent.mjs'))}, () => ({
  open: async () => {
    const id = ++run;
    let targetReads = 0;
    const carrier = {
      hostLines: [],
      async reveal() { return { scrolled: false }; },
      async input(nid, kind) {
        if (kind === 'cancel' || kind === 'up') cancels.push([id, kind]);
        return { at: [60, 20], delivery: 'platform', clock: 0 };
      },
    };
    const s = {
      host: 'linux', session: 'main', now: 0, contact: null, held: null, carrier,
      async clock() { return { clock: 0, settled: true }; },
      async state() { return { slots: {}, derives: {}, resources: {}, mutationRequests: 0 }; },
      async tree() { return { generation: 1, epoch: 1, incarnation: 1, nodes: tree }; },
      async target(name) { const n = tree.find((x) => x.props.testId === name); return { id: n.id }; },
      async find(name) { return tree.find((x) => x.props.testId === name); },
      async layout() { return { viewport: { w: 400, h: 400 }, nodes: [{ id: 1, x: 0, y: 20, w: 120, h: 40 }, { id: 2, x: 0, y: 20, w: 120, h: 40 }, { id: 3, x: 0, y: 80, w: 120, h: 40 }] }; },
      async op(req) {
        if (req.op === 'logs') return { lines: [], next: 0 };
        if (req.op === 'layout' && Array.isArray(req.targets)) {
          targetReads++;
          if (targetReads === 1) return validReply;
          if (id === 1) return {
            generation: 1, epoch: 1, incarnation: 1, tree, ids: [1, 2],
            details: [
              { id: 1, type: 'View', props: { testId: 'row' }, space: rowBox },
              { id: 2, type: 'View', props: { testId: 'row-at' }, space: restBox },
            ],
          };
          if (id === 2) return {
            generation: 1, epoch: 2, incarnation: 1, tree, ids: [1, 2],
            details: [
              { generation: 1, epoch: 1, incarnation: 1, id: 1, type: 'View', props: { testId: 'row' }, space: rowBox },
              { generation: 1, epoch: 2, incarnation: 1, id: 2, type: 'View', props: { testId: 'row-at' }, space: restBox },
            ],
          };
          return {
            generation: 2, epoch: 1, incarnation: 1, tree, ids: [1, 2],
            details: [
              { generation: 1, epoch: 1, incarnation: 1, id: 1, type: 'View', props: { testId: 'row' }, space: rowBox },
              { generation: 1, epoch: 1, incarnation: 1, id: 2, type: 'View', props: { testId: 'row-at' }, space: restBox },
            ],
          };
        }
        return {};
      },
      async tagged(r) { return r; },
      async landed(r) { return r; },
      async logs() { return { lines: [], host: [] }; },
      async close() {},
    };
    const input = sessionInput(s, { carrier, host: 'linux', timing: 'agent', touch: 'agent', app: {} });
    Object.assign(s, input);
    const dragTap = s.tap;
    s.tap = async (target, opts) => {
      if (!opts?.drag) { taps.push([id, target]); return { tapped: 3, delivery: 'recognized' }; }
      return dragTap(target, opts);
    };
    return s;
  },
}));
const { runTests } = await import(${JSON.stringify(join(root, 'scripts/agent-test.mjs'))});
const r = await runTests({ host: 'linux', app: ${JSON.stringify(dir)}, file: ${JSON.stringify(testFile)} });
console.log(JSON.stringify({ taps, cancels, results: r.results.map(x => ({ name: x.name, failures: x.failures })) }));
`);
  const out = spawnSync(process.execPath, [script], { cwd: root, env: process.env, encoding: 'utf8' });
  expect(out.status, out.stderr).toBe(0);
  const parsed = JSON.parse(out.stdout.trim().split('\n').at(-1));
  expect(parsed.taps).toEqual([]);
  for (const aborted of [1, 2, 3]) {
    expect(parsed.cancels.some(([id, kind]) => id === aborted && kind === 'cancel')).toBe(true);
  }
  expect(parsed.results[0].failures[0]).toContain('layout snapshot detail omitted valid generation');
  expect(parsed.results[1].failures[0]).toContain('layout snapshot detail epoch (1) contradicted reply epoch (2)');
  expect(parsed.results[2].failures[0]).toContain('layout snapshot detail generation (1) contradicted reply generation (2)');
});
