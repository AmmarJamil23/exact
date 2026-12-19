import { expect, test } from 'bun:test';
import { createHash } from 'node:crypto';
import { decodePng } from '../../../tools/browser/png.mjs';

export function registerLandingArtTests({ visit, withPage }) {
  test('the compact landing pearl traces its grid, burns from a flat circle into a rotating material and supports deliberate input with reduced motion', () => withPage({ reducedMotion: 'no-preference', colorScheme: 'light' }, async page => {
    const errors = [], artRequests = [];
    const cdp = await page.context().newCDPSession(page);
    const setMedia = (gamut, motion) => cdp.send('Emulation.setEmulatedMedia', { features: [
      { name: 'color-gamut', value: gamut },
      { name: 'prefers-reduced-motion', value: motion },
      { name: 'prefers-color-scheme', value: 'light' },
    ] });
    await setMedia('srgb', 'no-preference');
    page.on('pageerror', error => errors.push(error.message));
    page.on('console', message => { if (message.type() === 'error') errors.push(message.text()); });
    page.on('request', request => {
      const path = new URL(request.url()).pathname;
      if (/^\/assets\/landing-art\.[^.]+\.js$/.test(path)) artRequests.push(path);
    });
    await visit(page, '/docs');
    expect(artRequests).toEqual([]);
    await page.clock.install({ time: 0 });
    await page.clock.pauseAt(1000);
    await visit(page, '/');
    const stage = page.locator('#landing-icon-stage');
    const ready = async () => {
      const canvas = page.locator('#landing-art canvas');
      await canvas.waitFor({ state: 'visible' });
      await page.locator('#landing-grid-trace').waitFor({ state: 'visible' });
      await stage.scrollIntoViewIfNeeded();
      await stage.locator('img').evaluateAll(images => Promise.all(images.map(image => image.decode())));
    };
    await ready();
    expect(artRequests.length).toBeGreaterThan(0);
    const artOnly = '#landing-grid, #landing-grid-trace { visibility: hidden !important; }';
    const gridOnly = '#landing-art canvas { visibility: hidden !important; }';
    const backgroundOnly = '#landing-art canvas, #landing-grid, #landing-grid-trace { visibility: hidden !important; }';
    const isolatedScreenshot = async style => {
      const sheet = await page.addStyleTag({ content: style });
      const clip = await stage.evaluate(element => {
        const box = element.getBoundingClientRect();
        return { x: Math.round(box.x + scrollX), y: Math.round(box.y + scrollY), width: Math.ceil(box.width), height: Math.ceil(box.height) };
      });
      try { return await page.screenshot({ clip, animations: 'disabled' }); }
      finally { await sheet.evaluate(element => element.remove()); }
    };
    let background = await isolatedScreenshot(backgroundOnly);
    const pixels = async (style = artOnly) => {
      const png = await isolatedScreenshot(style);
      const coverage = await page.evaluate(async ({ imageBytes, backgroundBytes }) => {
        const image = new Image(), grid = new Image();
        image.src = `data:image/png;base64,${imageBytes}`;
        grid.src = `data:image/png;base64,${backgroundBytes}`;
        await Promise.all([image.decode(), grid.decode()]);
        const canvas = document.createElement('canvas');
        canvas.width = image.width;
        canvas.height = image.height;
        const context = canvas.getContext('2d');
        context.drawImage(image, 0, 0);
        const data = context.getImageData(0, 0, canvas.width, canvas.height).data;
        context.clearRect(0, 0, canvas.width, canvas.height);
        context.drawImage(grid, 0, 0);
        const base = context.getImageData(0, 0, canvas.width, canvas.height).data;
        let painted = 0, vivid = 0, detailed = 0;
        const tones = [];
        const innerRadius = Math.min(canvas.width, canvas.height) * 0.14;
        const luminance = offset => data[offset] * 0.2126 + data[offset + 1] * 0.7152 + data[offset + 2] * 0.0722;
        let minX = canvas.width, minY = canvas.height, maxX = 0, maxY = 0;
        for (let i = 0; i < data.length; i += 4) {
          const x = i / 4 % canvas.width;
          const y = Math.floor(i / 4 / canvas.width);
          if ((x - canvas.width / 2) ** 2 + (y - canvas.height / 2) ** 2 < innerRadius ** 2) {
            tones.push(luminance(i));
            if (Math.max(Math.abs(luminance(i) - luminance(i + 4)), Math.abs(luminance(i) - luminance(i + canvas.width * 4))) > 25) detailed++;
            if (Math.max(data[i], data[i + 1], data[i + 2]) - Math.min(data[i], data[i + 1], data[i + 2]) > 75) vivid++;
          }
          if (Math.max(Math.abs(data[i] - base[i]), Math.abs(data[i + 1] - base[i + 1]), Math.abs(data[i + 2] - base[i + 2])) <= 12) continue;
          minX = Math.min(minX, x); minY = Math.min(minY, y);
          maxX = Math.max(maxX, x); maxY = Math.max(maxY, y);
          painted++;
        }
        const gridMarks = [[261, 0], [60, 60], [164, 80], [430, 13], [381, 57], [330, 144]].map(([px, py]) => {
          const cx = Math.round(px / 522 * canvas.width), cy = Math.round(py / 524.411 * canvas.height);
          let contrast = 0;
          for (let y = Math.max(0, cy - 2); y <= Math.min(canvas.height - 1, cy + 2); y++) {
            for (let x = Math.max(0, cx - 2); x <= Math.min(canvas.width - 1, cx + 2); x++) {
              const offset = (y * canvas.width + x) * 4;
              contrast += Math.abs(data[offset] - base[offset]);
            }
          }
          return contrast > 10;
        });
        tones.sort((a, b) => a - b);
        return {
          painted, vivid, detailed, interior: tones.length,
          highlight: tones[Math.floor(tones.length * 0.95)], shadow: tones[Math.floor(tones.length * 0.1)],
          gridMarks, width: maxX - minX + 1, height: maxY - minY + 1,
          centerX: (minX + maxX) / 2, centerY: (minY + maxY) / 2,
        };
      }, { imageBytes: png.toString('base64'), backgroundBytes: background.toString('base64') });
      return { hash: createHash('sha256').update(png).digest('hex'), ...coverage, ...(style === gridOnly ? { rgba: decodePng(png).data } : {}) };
    };
    const control = page.locator('#landing-art');
    const label = 'Pearlescent sphere. Drag or use arrow keys to rotate.';
    expect(await control.getAttribute('aria-label')).toBe(label);
    expect(await page.locator('#landing-style-cycle, #landing-style-name').count()).toBe(0);
    const initialGrid = await pixels(gridOnly);
    expect((await pixels()).painted).toBe(0);
    await page.clock.runFor(850);
    expect((await pixels(gridOnly)).gridMarks).toEqual([true, false, false, false, false, false]);
    expect((await pixels()).painted).toBe(0);
    await page.clock.runFor(1100);
    const earlyGrid = await pixels(gridOnly);
    expect(earlyGrid.painted).toBeGreaterThan(initialGrid.painted + 20);
    expect(earlyGrid.gridMarks).toEqual([true, true, false, false, false, false]);
    expect((await pixels()).painted).toBe(0);
    for (const [advance, visible] of [[1100, 3], [1300, 4], [1300, 5], [1100, 6]]) {
      await page.clock.runFor(advance);
      expect((await pixels(gridOnly)).gridMarks).toEqual(Array.from({ length: 6 }, (_, index) => index < visible));
      expect((await pixels()).painted).toBe(0);
    }
    await page.clock.runFor(600);
    const flat = await pixels();
    const completeGrid = await pixels(gridOnly);
    expect(completeGrid.gridMarks).toEqual([true, true, true, true, true, true]);
    expect(completeGrid.painted).toBeGreaterThan(earlyGrid.painted * 1.1);
    expect(flat.highlight - flat.shadow).toBeLessThan(8);
    await page.clock.runFor(1000);
    const burning = await pixels();
    expect(burning.hash).not.toBe(flat.hash);
    expect(burning.detailed).toBeGreaterThan(flat.detailed + flat.interior * 0.02);
    await page.clock.runFor(1050);
    const complete = await pixels();
    expect(complete.hash).not.toBe(burning.hash);
    expect(burning.detailed).toBeGreaterThan(complete.detailed + complete.interior * 0.02);
    const stageBox = await stage.boundingBox();
    expect(Math.abs(stageBox.width - 391.5)).toBeLessThan(1);
    const expectSphere = frame => {
      expect(frame.painted).toBeGreaterThan(100);
      expect(Math.abs(frame.width - stageBox.width * 195.708 / 522)).toBeLessThanOrEqual(4);
      expect(Math.abs(frame.width - frame.height)).toBeLessThanOrEqual(3);
      expect(Math.abs(frame.centerX - stageBox.width * 261.554 / 522)).toBeLessThanOrEqual(3);
      expect(Math.abs(frame.centerY - stageBox.height * 262.759 / 524.411)).toBeLessThanOrEqual(3);
    };
    const expectPearl = frame => {
      expectSphere(frame);
      expect(frame.highlight).toBeGreaterThan(190);
      expect(frame.highlight - frame.shadow).toBeGreaterThan(35);
      expect(frame.vivid).toBeLessThan(frame.interior * 0.2);
    };
    expectSphere(flat);
    expectSphere(burning);
    expectPearl(complete);
    const rotations = new Set([complete.hash]);
    for (const advance of [4000, 4000, 4000]) {
      await page.clock.runFor(advance);
      const rotated = await pixels();
      expectSphere(rotated);
      rotations.add(rotated.hash);
      expect(await control.getAttribute('aria-label')).toBe(label);
      expect(await page.locator('#landing-art canvas').evaluate(canvas => getComputedStyle(canvas).opacity)).toBe('1');
    }
    expect(rotations.size).toBe(4);
    await page.mouse.move(stageBox.x + stageBox.width / 2, stageBox.y + stageBox.height / 2);
    await page.mouse.down();
    const held = await pixels();
    await page.clock.runFor(1200);
    const flowing = await pixels();
    expectSphere(flowing);
    expect(flowing.hash).not.toBe(held.hash);
    await page.mouse.up();

    await setMedia('srgb', 'reduce');
    await visit(page, '/');
    await ready();
    const still = await pixels();
    const stillGrid = await pixels(gridOnly);
    const expectSameGrid = (actual, expected) => {
      const { hash: actualHash, rgba: actualRgba, ...actualCoverage } = actual;
      const { hash: expectedHash, rgba: expectedRgba, ...expectedCoverage } = expected;
      expect(actualCoverage).toEqual(expectedCoverage);
      expect(actualRgba.length).toBe(expectedRgba.length);
      // Repainting an SVG hairline can round its antialiasing by one channel level.
      let difference = 0;
      for (let i = 0; i < actualRgba.length; i++) difference = Math.max(difference, Math.abs(actualRgba[i] - expectedRgba[i]));
      expect(difference).toBeLessThanOrEqual(1);
    };
    expectSameGrid(stillGrid, completeGrid);
    expect(Math.abs(still.width - flat.width)).toBeLessThanOrEqual(2);
    expectPearl(still);
    await page.clock.runFor(8000);
    expect(await control.getAttribute('aria-label')).toBe(label);
    expect(await pixels()).toEqual(still);
    expectSameGrid(await pixels(gridOnly), stillGrid);
    expect((await pixels(backgroundOnly)).hash).not.toBe(still.hash);

    await page.getByRole('switch', { name: 'Dark mode' }).click();
    await page.clock.runFor(32);
    background = await isolatedScreenshot(backgroundOnly);
    const dark = await pixels();
    expectPearl(dark);
    expect(dark.hash).not.toBe(still.hash);
    expect((await pixels(backgroundOnly)).hash).not.toBe(dark.hash);
    await page.clock.runFor(600);
    expect(await pixels()).toEqual(dark);

    const beforeDrag = await pixels();
    const box = await control.boundingBox();
    const nextPointer = () => control.evaluateHandle(element => ({
      event: new Promise(resolve => element.addEventListener('pointerdown', event => resolve(event.pointerId), { once: true })),
    }));
    const pointer = await nextPointer();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.down();
    const pointerId = await pointer.evaluate(value => value.event);
    await pointer.dispose();
    expect(await control.evaluate((element, id) => element.hasPointerCapture(id), pointerId)).toBe(true);
    await page.mouse.move(box.x + box.width * 0.7, box.y + box.height * 0.6, { steps: 4 });
    await page.mouse.up();
    expect(await control.evaluate((element, id) => element.hasPointerCapture(id), pointerId)).toBe(false);
    const dragged = await pixels();
    expect(dragged.hash).not.toBe(beforeDrag.hash);
    await page.mouse.move(box.x + box.width * 0.3, box.y + box.height * 0.3);
    await page.clock.runFor(600);
    expect(await pixels()).toEqual(dragged);
    await control.press('ArrowRight');
    expect((await pixels()).hash).not.toBe(dragged.hash);

    await cdp.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 1 });
    try {
      const beforeTouch = await pixels();
      const touchPointer = await nextPointer();
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: box.x + box.width / 2, y: box.y + box.height / 2, id: 0 }] });
      const touchId = await touchPointer.evaluate(value => value.event);
      await touchPointer.dispose();
      expect(await control.evaluate((element, id) => element.hasPointerCapture(id), touchId)).toBe(true);
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: box.x + box.width * 0.35, y: box.y + box.height * 0.4, id: 0 }] });
      const touched = await pixels();
      expect(touched.hash).not.toBe(beforeTouch.hash);
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchCancel', touchPoints: [] });
      expect(await control.evaluate((element, id) => element.hasPointerCapture(id), touchId)).toBe(false);
      await page.clock.runFor(600);
      expect(await pixels()).toEqual(touched);
    } finally {
      await cdp.send('Emulation.setTouchEmulationEnabled', { enabled: false });
    }

    try {
      await setMedia('p3', 'reduce');
      await visit(page, '/');
      expect(await page.evaluate(() => matchMedia('(color-gamut: p3)').matches)).toBe(true);
      await ready();
      const wide = await pixels();
      expectPearl(wide);
      await page.clock.runFor(600);
      expect(await pixels()).toEqual(wide);
    } finally {
      await cdp.send('Emulation.setEmulatedMedia', { features: [] });
      await cdp.detach();
    }
    expect(errors).toEqual([]);
  }));
}
