import { expect, test } from 'bun:test';
import { maskedLayout } from '../report.ts';
import { addLayout } from '../modules/reporter/web/masked-layout.mjs';

const root = { x: 32, y: 100, width: 640, height: 1280, unavailable: false, provisional: false };
const button = { kind: 'button', frame: { ...root, x: 12, y: 200, width: 620, height: 96 } };

test('layout clips to the selected root and keeps only measured, known shapes', () => {
  const layout = maskedLayout(root, [
    { ...button, title: 'private', frame: { ...button.frame, text: 'private' } },
    { kind: 'text', frame: { ...root, y: 1300 } },
    { kind: 'private', frame: root },
    ...[{ x: 672 }, { y: NaN }, { width: 0 }, { unavailable: true }, { provisional: true }]
      .map(change => ({ kind: 'button', frame: { ...root, ...change } })),
  ]);
  expect(layout.boxes).toEqual([
    { x: 0, y: 50, width: 300, height: 48, radius: 5, color: 0x5342bd },
    { x: 0, y: 610, width: 320, height: 20, radius: 5, color: 0x848599 },
  ]);
  const tree = JSON.parse(new TextDecoder().decode(layout.hierarchy));
  expect(tree.rendering_system).toBe('exact');
  expect(tree.windows[0].children).toEqual([
    { type: 'button', x: 0, y: 50, width: 300, height: 48, visibility: 'visible' },
    { type: 'text', x: 0, y: 600, width: 320, height: 40, visibility: 'visible' },
  ]);
  expect(JSON.stringify(tree)).not.toContain('private');
  expect(maskedLayout({ ...root, provisional: true }, [button])).toBeNull();
  expect(maskedLayout({ ...root, width: Infinity }, [button])).toBeNull();
  expect(maskedLayout(root, [])).toBeNull();
  expect(maskedLayout(root, Array(65).fill(button))).toBeNull();
});

test('a headless report keeps the hierarchy within the shared attachment budget', () => {
  const attachments = [];
  const scope = { addAttachment(file) { attachments.push(file); } };
  const layout = maskedLayout(root, Array(64).fill(button));
  const file = { filename: 'note.txt', data: new Uint8Array(1) };
  addLayout(scope, layout, [file, file, file]);
  addLayout(scope, layout, [{ ...file, filename: 'screenshot.png' }]);
  addLayout(scope, layout, [{ ...file, filename: 'view-hierarchy.json' }]);
  addLayout(scope, layout, [{ ...file, data: new Uint8Array(128 * 1024) }]);
  addLayout(scope, { ...layout, width: 641 }, []);
  expect(attachments).toHaveLength(0);
  addLayout(scope, layout, [file, file]);
  layout.hierarchy.fill(0);
  expect(attachments).toHaveLength(1);
  expect(attachments[0].attachmentType).toBe('event.view_hierarchy');
  expect(JSON.parse(new TextDecoder().decode(attachments[0].data)).windows[0].children).toHaveLength(64);
});
