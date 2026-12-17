import assert from 'node:assert/strict';

// drive trusted inputs, including a slow sibling with the very same marker.
export async function testInteractions(browser, script) {
  const page = await browser.newPage();
  page.setDefaultTimeout(8000);
  const failures = [];
  page.on('pageerror', error => failures.push(error.message));
  await page.route('**/*', route => route.abort());
  await page.setContent(`
    <main><section data-testid="sentry-replay">
      <button id="private-button">Private checkout</button><input value="private">
    </section></main>
    <aside><section data-testid="sentry-replay"><button>Other app</button></section></aside>
  `);
  await page.addScriptTag({ content: script });
  await page.evaluate(async () => {
    window.spans = [];
    window.inputs = [];
    const observer = new PerformanceObserver(list => {
      for (const entry of list.getEntries()) {
        if (entry.name === 'click' || entry.name === 'keydown') inputs.push(entry.name);
      }
    });
    observer.observe({ type: 'event', durationThreshold: 40 });
    const mount = document.querySelector('main');
    const transport = () => ({
      async send([, items]) {
        for (const [header, data] of items) if (header.type === 'span') spans.push(...data.items);
        return { statusCode: 200 };
      },
      async flush() { return true; },
    });
    window.reporter = createReporter(transport, false, { root: mount });
    const deployment = { dsn: 'http://public@127.0.0.1:48761/1', tracesSampleRate: 1, nativeProfileSampleRate: 0, webInteractions: true };
    await reporter.initialize({ deployment });
    window.disabled = createReporter(transport, false, { root: mount });
    await disabled.initialize({ deployment: { ...deployment, webInteractions: false } });
    function slow() {
      const start = performance.now();
      while (performance.now() - start < 100) {}
      document.body.style.background = 'rgb(' + inputs.length + ', 0, 0)';
    }
    mount.querySelector('button').onclick = async () => {
      const trace = await reporter.beginTrace({ name: 'Save', operation: 'test' });
      slow();
      await reporter.finishTrace({ trace, failed: false, attributes: null });
    };
    mount.querySelector('input').onkeydown = document.querySelector('aside button').onclick = slow;
  });
  await page.locator('aside button').click();
  await page.locator('main button').click();
  const input = page.locator('input');
  await input.press('q');
  await page.waitForFunction(() => inputs.length >= 3);
  const spans = await page.evaluate(async () => {
    await reporter.flush({ timeoutMs: 1000 });
    await reporter.destroy();
    return window.spans;
  });
  assert.equal(spans.length, 3);
  const action = spans.find(item => item.name === 'Save');
  const click = spans.find(item => item.name === 'Click');
  const key = spans.find(item => item.name === 'Key press');
  assert.equal(click.links[0].trace_id, action.trace_id);
  assert.equal(click.links[0].span_id, action.span_id);
  assert.ok(!key.links?.length);
  for (const span of [click, key]) {
    assert.ok(span.attributes['ui.processing_ms'].value >= 99);
    assert.ok(span.attributes['ui.presentation_delay_ms'].value >= 0);
    assert.ok(span.attributes['ui.input_delay_ms'].value >= 0);
    assert.ok(span.end_timestamp - span.start_timestamp > 0.09);
  }
  assert.doesNotMatch(JSON.stringify(spans), /private|other app|sentry-replay|"q"/i);
  await input.press('r');
  await page.waitForFunction(() => inputs.length >= 4);
  assert.equal(await page.evaluate(async () => { await disabled.destroy(); return window.spans.length; }), 3);
  assert.deepEqual(failures, []);
  await page.close();
}
