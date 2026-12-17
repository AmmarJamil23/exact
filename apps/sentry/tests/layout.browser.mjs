import assert from 'node:assert/strict';

export async function testLayout(browser, script) {
  const page = await browser.newPage();
  await page.setContent('<button style="background:pink">private</button>');
  await page.addScriptTag({ content: script });
  const result = await page.evaluate(async () => {
    const envelopes = [];
    const reporter = createReporter(() => ({
      async send([, items]) { envelopes.push(items); return { statusCode: 200 }; },
      async flush() { return true; },
    }));
    await reporter.initialize({ deployment: { environment: 'test', dsn: 'http://public@127.0.0.1:48761/1', tracesSampleRate: 1, nativeProfileSampleRate: 0 } });
    const root = { x: 0, y: 0, width: 300, height: 120 };
    const layout = maskedLayout(root, [{ kind: 'button', frame: { x: 10, y: 10, width: 280, height: 64 } }]);
    const details = { tags: [], contexts: [], attachments: [], featureFlags: [], fingerprint: [], breadcrumbs: [] };
    await reporter.captureMessage({ message: 'One', details: { ...details, layout } });
    await reporter.captureMessage({ message: 'Two', details: { ...details, layout, excludeScreen: true } });
    await reporter.captureMessage({ message: 'Three', details });
    await reporter.destroy();
    const [[, [header, tree], [image, bytes]], next, last] = envelopes;
    const bitmap = await createImageBitmap(new Blob([bytes], { type: image.content_type }));
    const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
    const draw = canvas.getContext('2d');
    draw.drawImage(bitmap, 0, 0);
    const pixel = y => [...draw.getImageData(100, y, 1, 1).data];
    return {
      first: header.attachment_type, tree: new TextDecoder().decode(tree),
      image: image.filename, size: [bitmap.width, bitmap.height], button: pixel(50), blank: pixel(100),
      next: next.map(([h]) => h.type), last: last.map(([h]) => h.type),
    };
  });
  assert.equal(result.first, 'event.view_hierarchy');
  assert.doesNotMatch(result.tree, /private|pink/);
  assert.equal(result.image, 'screenshot.png');
  assert.deepEqual(result.size, [300, 120]);
  assert.deepEqual(result.button, [83, 66, 189, 255]);
  assert.deepEqual(result.blank, [255, 255, 255, 255]);
  assert.deepEqual(result.next, ['event']);
  assert.deepEqual(result.last, ['event']);
  await page.close();
}
