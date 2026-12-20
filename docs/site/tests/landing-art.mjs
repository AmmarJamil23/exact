import { expect, test } from 'bun:test';
import { createHash } from 'node:crypto';
import { decodePng } from '../../../tools/browser/png.mjs';

export function registerLandingArtTests({ visit, withPage }) {
  test('the landing pearl traces its grid, scales from a faint gray disc into chrome with a moving chromatic edge and supports deliberate input with reduced motion', () => withPage({ reducedMotion: 'no-preference', colorScheme: 'light' }, async page => {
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
      const { edgeSamples, edgeChroma, ...coverage } = await page.evaluate(async ({ imageBytes, backgroundBytes, contrastThreshold }) => {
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
        const tones = [], centerTones = [], outerTones = [], rimTones = [], edgeTones = [], edgeSamples = [];
        const innerRadius = Math.min(canvas.width, canvas.height) * 0.14;
        const luminance = offset => data[offset] * 0.2126 + data[offset + 1] * 0.7152 + data[offset + 2] * 0.0722;
        let minX = canvas.width, minY = canvas.height, maxX = 0, maxY = 0;
        for (let i = 0; i < data.length; i += 4) {
          const x = i / 4 % canvas.width;
          const y = Math.floor(i / 4 / canvas.width);
          const radius = Math.hypot(x - canvas.width / 2, y - canvas.height / 2) / Math.min(canvas.width, canvas.height);
          if (radius < 0.08) centerTones.push(luminance(i));
          if (radius > 0.15 && radius < 0.175) outerTones.push(luminance(i));
          if (radius > 0.18 && radius < 0.192) rimTones.push(luminance(i));
          if (radius > 0.17 && radius < 0.185) {
            edgeTones.push(Math.max(data[i], data[i + 1], data[i + 2]) - Math.min(data[i], data[i + 1], data[i + 2]));
            edgeSamples.push(data[i] - data[i + 1], data[i + 2] - data[i + 1]);
          }
          if ((x - canvas.width / 2) ** 2 + (y - canvas.height / 2) ** 2 < innerRadius ** 2) {
            tones.push(luminance(i));
            if (Math.max(Math.abs(luminance(i) - luminance(i + 4)), Math.abs(luminance(i) - luminance(i + canvas.width * 4))) > 25) detailed++;
            if (Math.max(data[i], data[i + 1], data[i + 2]) - Math.min(data[i], data[i + 1], data[i + 2]) > 75) vivid++;
          }
          if (Math.max(Math.abs(data[i] - base[i]), Math.abs(data[i + 1] - base[i + 1]), Math.abs(data[i + 2] - base[i + 2])) <= contrastThreshold) continue;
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
        for (const sample of [tones, centerTones, outerTones, rimTones, edgeTones]) sample.sort((a, b) => a - b);
        return {
          painted, vivid, detailed, interior: tones.length,
          edgeSamples, edgeChroma: edgeTones[Math.floor(edgeTones.length * 0.95)],
          highlight: tones[Math.floor(tones.length * 0.95)], shadow: tones[Math.floor(tones.length * 0.1)],
          stageLuminance: base[0] * 0.2126 + base[1] * 0.7152 + base[2] * 0.0722,
          centerHighlight: centerTones[Math.floor(centerTones.length * 0.95)],
          centerShadow: centerTones[Math.floor(centerTones.length * 0.1)],
          outerHighlight: outerTones[Math.floor(outerTones.length * 0.95)],
          outerShadow: outerTones[Math.floor(outerTones.length * 0.1)],
          rimHighlight: rimTones[Math.floor(rimTones.length * 0.9)],
          rimShadow: rimTones[Math.floor(rimTones.length * 0.1)],
          gridMarks, width: maxX - minX + 1, height: maxY - minY + 1,
          centerX: (minX + maxX) / 2, centerY: (minY + maxY) / 2,
        };
      }, { imageBytes: png.toString('base64'), backgroundBytes: background.toString('base64'), contrastThreshold: style === artOnly ? 3 : 12 });
      return {
        hash: createHash('sha256').update(png).digest('hex'), ...coverage,
        ...(style === artOnly ? { edgeChroma, edgeHash: createHash('sha256').update(new Int16Array(edgeSamples)).digest('hex') } : {}),
        ...(style === gridOnly ? { rgba: decodePng(png).data } : {}),
      };
    };
    const control = page.locator('#landing-art');
    const label = 'Pearlescent sphere. Move your pointer or use arrow keys to tilt.';
    expect(await control.getAttribute('aria-label')).toBe(label);
    expect(await page.locator('#landing-style-cycle, #landing-style-name').count()).toBe(0);
    const initialGrid = await pixels(gridOnly);
    expect((await pixels()).painted).toBe(0);
    await page.clock.runFor(180);
    expect((await pixels(gridOnly)).gridMarks).toEqual([true, false, false, false, false, false]);
    expect((await pixels()).painted).toBe(0);
    await page.clock.runFor(270);
    const earlyGrid = await pixels(gridOnly);
    expect(earlyGrid.painted).toBeGreaterThan(initialGrid.painted + 20);
    expect(earlyGrid.gridMarks).toEqual([true, true, true, false, false, false]);
    expect((await pixels()).painted).toBe(0);
    await page.clock.runFor(350);
    const curvedGrid = await pixels(gridOnly);
    expect(curvedGrid.gridMarks).toEqual([true, true, true, true, true, true]);
    expect(curvedGrid.painted).toBeGreaterThan(earlyGrid.painted + 20);
    expect((await pixels()).painted).toBe(0);
    await page.clock.runFor(180);
    expect((await pixels()).painted).toBe(0);
    await page.clock.runFor(80);
    const appearing = await pixels();
    expect(appearing.painted).toBeGreaterThan(100);
    await page.clock.runFor(90);
    const fading = await pixels();
    expect(fading.width).toBeGreaterThan(appearing.width + 2);
    expect(appearing.shadow).toBeGreaterThan(fading.highlight);
    await page.clock.runFor(110);
    const flat = await pixels();
    const completeGrid = await pixels(gridOnly);
    expect(completeGrid.gridMarks).toEqual([true, true, true, true, true, true]);
    expect(completeGrid.painted).toBeGreaterThan(earlyGrid.painted * 1.1);
    expect(flat.width).toBeGreaterThan(appearing.width + 4);
    expect(flat.stageLuminance - flat.highlight).toBeGreaterThan(2);
    expect(flat.stageLuminance - flat.shadow).toBeLessThan(25);
    expect(flat.rimShadow).toBeLessThan(flat.shadow - 2);
    expect(flat.highlight - flat.shadow).toBeLessThan(4);
    await page.clock.runFor(360);
    const radial = await pixels();
    expect(radial.hash).not.toBe(flat.hash);
    expect(radial.centerShadow).toBeLessThan(flat.shadow - 30);
    expect(radial.centerHighlight - radial.centerShadow).toBeGreaterThan(30);
    expect(Math.abs(radial.outerHighlight - flat.outerHighlight)).toBeLessThanOrEqual(2);
    expect(Math.abs(radial.outerShadow - flat.outerShadow)).toBeLessThanOrEqual(2);
    expect(radial.detailed).toBeLessThan(radial.interior * 0.025);
    await page.clock.runFor(296);
    const complete = await pixels();
    expect(complete.hash).not.toBe(radial.hash);
    expect(complete.outerShadow).toBeLessThan(flat.outerShadow - 20);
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
      expect(Math.max(frame.highlight, frame.outerHighlight)).toBeGreaterThan(190);
      expect(frame.highlight - frame.shadow).toBeGreaterThan(35);
      expect(frame.vivid).toBeLessThan(frame.interior * 0.2);
    };
    expectSphere(flat);
    expectSphere(radial);
    expectPearl(complete);
    await page.clock.runFor(600);
    const chromatic = await pixels();
    expectPearl(chromatic);
    expect(chromatic.edgeChroma).toBeGreaterThan(complete.edgeChroma + 4);
    const rotations = new Set([chromatic.hash]);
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
    const stationary = await pixels();
    await page.clock.runFor(1200);
    const flowing = await pixels();
    expectSphere(flowing);
    expect(flowing.hash).not.toBe(stationary.hash);
    expect(flowing.edgeHash).not.toBe(stationary.edgeHash);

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

    const box = await control.boundingBox();
    await page.mouse.move(0, 0);
    const neutral = await pixels();
    await page.mouse.move(box.x + box.width * 0.7, box.y + box.height * 0.4);
    const hovered = await pixels();
    expect(hovered.hash).not.toBe(neutral.hash);
    await page.clock.runFor(600);
    expect(await pixels()).toEqual(hovered);
    const nextPointer = () => control.evaluateHandle(element => ({
      event: new Promise(resolve => element.addEventListener('pointerdown', event => resolve({
        id: event.pointerId, prevented: event.defaultPrevented,
      }), { once: true })),
    }));
    const pointer = await nextPointer();
    await page.mouse.down();
    const mouseDown = await pointer.evaluate(value => value.event);
    await pointer.dispose();
    expect(mouseDown.prevented).toBe(false);
    expect(await control.evaluate((element, id) => element.hasPointerCapture(id), mouseDown.id)).toBe(false);
    expect(await control.evaluate(element => ({
      focusOutline: element.matches(':focus-visible'), cursor: getComputedStyle(element).cursor,
      touchAction: getComputedStyle(element).touchAction,
    }))).toEqual({ focusOutline: false, cursor: 'default', touchAction: 'auto' });
    expect(await pixels()).toEqual(hovered);
    await page.mouse.up();
    await page.mouse.move(0, 0);
    expect(await pixels()).toEqual(neutral);
    await control.press('ArrowRight');
    expect((await pixels()).hash).not.toBe(neutral.hash);
    await control.evaluate(element => element.blur());

    await cdp.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 1 });
    try {
      const beforeTouch = await pixels();
      const touchPointer = await nextPointer();
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: box.x + box.width / 2, y: box.y + box.height / 2, id: 0 }] });
      const touchDown = await touchPointer.evaluate(value => value.event);
      await touchPointer.dispose();
      expect(touchDown.prevented).toBe(false);
      // Keep this move below the browser's pan threshold; the full swipe is checked below.
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: box.x + box.width / 2 - 3, y: box.y + box.height / 2 - 2, id: 0 }] });
      expect(await pixels()).toEqual(beforeTouch);
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchCancel', touchPoints: [] });
      await page.clock.runFor(600);
      expect(await pixels()).toEqual(beforeTouch);
    } finally {
      await cdp.send('Emulation.setTouchEmulationEnabled', { enabled: false });
    }

    await setMedia('srgb', 'no-preference');
    await visit(page, '/');
    await ready();
    background = await isolatedScreenshot(backgroundOnly);
    await page.clock.runFor(1260);
    const darkFlat = await pixels();
    expectSphere(darkFlat);
    expect(darkFlat.stageLuminance - darkFlat.highlight).toBeGreaterThan(2);
    expect(darkFlat.stageLuminance - darkFlat.shadow).toBeLessThan(25);
    expect(darkFlat.highlight - darkFlat.shadow).toBeLessThan(4);
    expect(darkFlat.rimHighlight).toBeGreaterThan(darkFlat.highlight + 2);

    try {
      await setMedia('p3', 'reduce');
      await visit(page, '/');
      expect(await page.evaluate(() => matchMedia('(color-gamut: p3)').matches)).toBe(true);
      await ready();
      const wide = await pixels();
      expectPearl(wide);
      await page.clock.runFor(600);
      expect(await pixels()).toEqual(wide);
      await page.setViewportSize({ width: 390, height: 300 });
      await stage.scrollIntoViewIfNeeded();
      const touchBox = await control.boundingBox();
      const scrollBefore = await page.evaluate(() => scrollY);
      const x = touchBox.x + touchBox.width / 2, y = touchBox.y + touchBox.height / 2;
      await cdp.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 1 });
      try {
        await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y, id: 0 }] });
        for (const distance of [20, 40, 80]) {
          await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x, y: y - distance, id: 0 }] });
        }
        await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
        await page.clock.runFor(32);
        expect(await page.evaluate(() => scrollY)).toBeGreaterThan(scrollBefore);
      } finally {
        await cdp.send('Emulation.setTouchEmulationEnabled', { enabled: false });
      }
    } finally {
      await cdp.send('Emulation.setEmulatedMedia', { features: [] });
      await cdp.detach();
    }
    expect(errors).toEqual([]);
  }));
}
