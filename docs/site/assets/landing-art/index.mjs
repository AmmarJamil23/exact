import { PerspectiveCamera, Scene, WebGLRenderer } from 'three';
import { bloom } from './bloom.mjs';

class LandingArt {
  constructor(element) {
    this.element = element;
    this.document = element.ownerDocument;
    this.window = this.document.defaultView;
    this.listeners = new AbortController();
    this.canvas = this.document.createElement('canvas');
    this.canvas.setAttribute('aria-hidden', 'true');
    this.canvas.style.cssText = 'display:none;width:100%;height:100%;pointer-events:none';
    this.canvas.hidden = true;
    element.append(this.canvas);
    this.seed = 27;
    this.motion = this.window.matchMedia('(prefers-reduced-motion: reduce)');
    this.reducedMotion = this.motion.matches;
    this.colorScheme = this.window.matchMedia('(prefers-color-scheme: dark)');
    this.rotation = { x: 0, y: 0 };
    this.target = { x: 0, y: 0 };
    this.setInteractive(false);
    this.elapsed = 0;
    this.idleAngle = 0;
    this.frame = 0;
    this.visible = false;
    this.width = this.height = 0;
    this.tick = time => this.draw(time);
    const options = { signal: this.listeners.signal };
    this.motion.addEventListener('change', () => {
      this.reducedMotion = this.motion.matches;
      this.elapsed = 0;
      this.idleAngle = 0;
      this.update();
    }, options);
    this.colorScheme.addEventListener('change', () => this.update(), options);
    this.themeObserver = new MutationObserver(() => this.update());
    this.themeObserver.observe(this.document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
    this.document.addEventListener('visibilitychange', () => {
      if (this.document.hidden) this.endDrag();
      this.update();
    }, options);
    this.window.addEventListener('blur', () => this.endDrag(), options);
    this.window.addEventListener('resize', () => { this.resize(); this.update(); }, options);
    this.element.addEventListener('pointerdown', event => {
      if (!this.interactive || this.drag || event.button !== 0) return;
      this.element.setPointerCapture(event.pointerId);
      const box = this.element.getBoundingClientRect();
      this.drag = { id: event.pointerId, x: event.clientX, y: event.clientY,
        angleX: this.target.x, angleY: this.target.y, width: box.width, height: box.height };
      this.element.style.cursor = 'grabbing';
      this.element.focus({ preventScroll: true });
      event.preventDefault();
    }, options);
    this.element.addEventListener('pointermove', event => {
      const drag = this.drag;
      if (!drag || event.pointerId !== drag.id) return;
      this.target.x = Math.max(-1.2, Math.min(1.2, drag.angleX + (event.clientY - drag.y) * Math.PI / drag.height));
      this.target.y = drag.angleY + (event.clientX - drag.x) * Math.PI / drag.width;
      if (this.reducedMotion) this.update();
      event.preventDefault();
    }, options);
    for (const type of ['pointerup', 'pointercancel', 'lostpointercapture']) {
      this.element.addEventListener(type, event => this.endDrag(event.pointerId), options);
    }
    this.element.addEventListener('keydown', event => {
      if (!this.interactive || event.altKey || event.ctrlKey || event.metaKey) return;
      if (event.key === 'Escape') { this.endDrag(); return; }
      const directions = { ArrowLeft: [0, -0.15], ArrowRight: [0, 0.15], ArrowUp: [-0.15, 0], ArrowDown: [0.15, 0] };
      const direction = directions[event.key];
      if (!direction) return;
      this.target.x = Math.max(-1.2, Math.min(1.2, this.target.x + direction[0]));
      this.target.y += direction[1];
      this.update();
      event.preventDefault();
    }, options);
    this.canvas.addEventListener('webglcontextlost', event => {
      event.preventDefault();
      this.failed = true;
      this.release();
    }, options);
    this.canvas.addEventListener('webglcontextrestored', () => {
      this.failed = false;
      this.update();
    }, options);
    this.sizeObserver = new ResizeObserver(([entry]) => {
      this.width = entry.contentRect.width;
      this.height = entry.contentRect.height;
      this.resize();
      this.update();
    });
    this.sizeObserver.observe(element);
    this.intersection = new IntersectionObserver(([entry]) => {
      this.visible = entry.isIntersecting;
      this.update();
    });
    this.intersection.observe(element);
    this.update();
  }

  setInteractive(enabled) {
    if (this.interactive === enabled) return;
    this.interactive = enabled;
    if (!enabled) this.endDrag();
    this.element.style.touchAction = enabled ? 'pinch-zoom' : 'auto';
    this.element.style.cursor = enabled ? 'grab' : 'default';
  }

  endDrag(pointerId) {
    const drag = this.drag;
    if (!drag || pointerId !== undefined && pointerId !== drag.id) return;
    this.drag = null;
    if (this.element.hasPointerCapture(drag.id)) this.element.releasePointerCapture(drag.id);
    this.element.style.cursor = this.interactive ? 'grab' : 'default';
  }

  update() {
    this.stop();
    if (this.destroyed || this.failed || !this.visible || this.document.hidden || !this.width || !this.height) return;
    if (!this.renderer) this.initialize();
    if (!this.renderer) return;
    this.render();
    if (!this.reducedMotion) this.frame = this.window.requestAnimationFrame(this.tick);
  }

  initialize() {
    const context = this.canvas.getContext('webgl2', { alpha: true, antialias: true, powerPreference: 'low-power' });
    if (!context) { this.failed = true; return; }
    const supportsColorSpace = 'drawingBufferColorSpace' in context;
    try {
      this.renderer = new WebGLRenderer({ canvas: this.canvas, context, alpha: true, antialias: true });
      this.renderer.setClearColor(0, 0);
      this.scene = new Scene();
      this.camera = new PerspectiveCamera(40, 522 / 524.411, 1, 2000);
      this.camera.position.z = 760;
      let wideGamut = false;
      if (supportsColorSpace) {
        const requested = this.window.matchMedia('(color-gamut: p3)').matches ? 'display-p3' : 'srgb';
        try { context.drawingBufferColorSpace = requested; } catch {}
        wideGamut = context.drawingBufferColorSpace === 'display-p3';
      }
      this.flowers = bloom(this.seed, wideGamut);
      this.flowers.uniforms.cameraDistance.value = this.camera.position.z;
      this.scene.add(this.flowers.group);
      this.resize();
    } catch {
      this.failed = true;
      this.release();
    }
  }

  resize() {
    if (!this.renderer || !this.width || !this.height) return;
    const ratio = Math.min(this.window.devicePixelRatio || 1, 2);
    this.renderer.setPixelRatio(ratio);
    this.renderer.setSize(this.width, this.height, false);
    this.camera.aspect = this.width / this.height;
    this.camera.updateProjectionMatrix();
    this.flowers.uniforms.pixelScale.value = this.width / 522 * ratio;
  }

  render() {
    const { group, uniforms, duration } = this.flowers;
    const still = this.reducedMotion;
    uniforms.elapsed.value = still ? 0 : this.elapsed;
    uniforms.reveal.value = still ? duration : this.elapsed;
    const theme = this.document.documentElement.dataset.theme;
    uniforms.lightMode.value = (theme ? theme === 'dark' : this.colorScheme.matches) ? 0 : 1;
    const follow = still ? 1 : 0.18;
    this.rotation.x += (this.target.x - this.rotation.x) * follow;
    this.rotation.y += (this.target.y - this.rotation.y) * follow;
    group.rotation.x = this.rotation.x;
    group.rotation.y = this.rotation.y + (still ? 0 : this.idleAngle);
    group.rotation.z = still ? 0 : Math.sin(this.elapsed * 0.12) * 0.015;
    group.scale.setScalar(still ? 1 : 1 + Math.sin(this.elapsed * 0.5) * 0.008);
    this.renderer.render(this.scene, this.camera);
    this.canvas.hidden = false;
    this.canvas.style.display = 'block';
    this.setInteractive(true);
  }

  draw(time) {
    this.frame = 0;
    if (!this.renderer || this.destroyed) return;
    const delta = this.lastTime === undefined ? 0 : Math.min(time - this.lastTime, 50);
    this.lastTime = time;
    this.elapsed += delta / 1000;
    const entrance = Math.min(this.elapsed / this.flowers.duration, 1);
    const spin = 0.25 + 0.75 * entrance * entrance * (3 - 2 * entrance);
    if (!this.drag) this.idleAngle += delta / 1000 * 0.04 * spin;
    this.render();
    this.frame = this.window.requestAnimationFrame(this.tick);
  }

  stop() {
    if (this.frame) this.window.cancelAnimationFrame(this.frame);
    this.frame = 0;
    this.lastTime = undefined;
  }

  release() {
    this.stop();
    this.setInteractive(false);
    this.canvas.hidden = true;
    this.canvas.style.display = 'none';
    this.flowers?.dispose();
    this.renderer?.dispose();
    this.flowers = this.renderer = this.scene = null;
  }

  destroy() {
    if (this.destroyed) return;
    this.destroyed = true;
    this.listeners.abort();
    this.themeObserver.disconnect();
    this.sizeObserver.disconnect();
    this.intersection.disconnect();
    const renderer = this.renderer;
    this.release();
    renderer?.forceContextLoss();
    this.canvas.remove();
  }
}

const element = document.getElementById('landing-art');
if (element) {
  let artwork = new LandingArt(element);
  window.addEventListener('pagehide', () => {
    artwork?.destroy();
    artwork = null;
  });
  window.addEventListener('pageshow', event => {
    if (event.persisted && !artwork) artwork = new LandingArt(element);
  });
}
