import { Group, Mesh, ShaderMaterial, SphereGeometry, Vector2 } from 'three';
import { chromeEnvironment, chromeShading } from './vgpu-chrome.mjs';

export function pearl(renderer, onReady, onError) {
  const duration = 1.5, rotationDuration = 0.3;
  const appearanceDuration = 0.22, revealStart = 0.35, revealEnd = 0.9;
  const loading = new AbortController();
  let environment, ready = false;
  // Its perspective silhouette spans the inner guides, 195.708 of the grid's 522 units.
  const geometry = new SphereGeometry(102.29, 96, 64);
  const uniforms = {
    studio: { value: null },
    studioTilt: { value: new Vector2() },
    flowTime: { value: 0 },
    revealProgress: { value: 0 },
    edgeProgress: { value: 0 },
    opacity: { value: 0 },
    lightMode: { value: 1 },
    pixelRatio: { value: 1 },
    revealResolution: { value: new Vector2(1, 1) },
  };
  const material = new ShaderMaterial({
    transparent: true, toneMapped: false, uniforms,
    vertexShader: `
      varying vec3 objectPosition;
      varying vec3 viewPosition;
      varying vec3 surfaceNormal;
      void main() {
        objectPosition = normalize(position) * 0.5;
        surfaceNormal = normalMatrix * normal;
        vec4 p = modelViewMatrix * vec4(position, 1.0);
        viewPosition = p.xyz;
        gl_Position = projectionMatrix * p;
      }
    `,
    fragmentShader: `
      ${chromeShading}
      uniform float revealProgress;
      uniform float opacity;
      uniform float lightMode;
      uniform float pixelRatio;
      uniform vec2 revealResolution;
      void main() {
        vec3 color = chromeColor();
        if (revealProgress < 1.0) {
          vec2 radialPosition = (gl_FragCoord.xy - revealResolution * 0.5)
            / (revealResolution.y * 0.187);
          float radius = revealProgress * 1.25;
          float revealed = 1.0 - smoothstep(radius - 0.25, radius, length(radialPosition));
          float surfaceRadius = length(cross(normalize(surfaceNormal), normalize(viewPosition)));
          float strokeWidth = max(fwidth(surfaceRadius), 0.0001) * pixelRatio * 0.5;
          float outline = smoothstep(1.0 - strokeWidth, 1.0, surfaceRadius);
          vec3 fill = mix(vec3(0.086, 0.090, 0.102), vec3(0.929, 0.933, 0.945), lightMode);
          vec3 stroke = mix(vec3(0.242, 0.246, 0.256), vec3(0.830, 0.830, 0.837), lightMode);
          color = mix(mix(fill, stroke, outline), color, revealed);
        }
        gl_FragColor = vec4(color, opacity);
      }
    `,
  });
  const sphere = new Mesh(geometry, material);
  const group = new Group();
  group.add(sphere);
  chromeEnvironment(renderer, loading.signal).then(target => {
    if (loading.signal.aborted) { target.dispose(); return; }
    environment = target;
    uniforms.studio.value = target.texture;
    ready = true;
    onReady();
  }).catch(error => { if (!loading.signal.aborted) onError(error); });
  return {
    group, duration, rotationDuration, rotationStartsAt: revealEnd,
    get ready() { return ready; },
    resize() {
      renderer.getDrawingBufferSize(uniforms.revealResolution.value);
      uniforms.pixelRatio.value = renderer.getPixelRatio();
    },
    update(reveal, lightMode, tilt) {
      uniforms.studioTilt.value.set(tilt.y, tilt.x);
      uniforms.lightMode.value = lightMode ? 1 : 0;
      const appearance = Math.max(0, Math.min(1, reveal / appearanceDuration));
      const appeared = 1 - (1 - appearance) ** 3;
      sphere.scale.setScalar(0.88 + appeared * 0.12);
      uniforms.opacity.value = appeared;
      uniforms.flowTime.value = Math.max(0, reveal - duration);
      const progress = Math.max(0, Math.min(1, (reveal - revealStart) / (revealEnd - revealStart)));
      uniforms.revealProgress.value = progress * progress * (3 - 2 * progress);
      const edge = Math.max(0, Math.min(1, (reveal - revealEnd) / (duration - revealEnd)));
      uniforms.edgeProgress.value = edge * edge * (3 - 2 * edge);
    },
    dispose() {
      loading.abort();
      geometry.dispose(); material.dispose(); environment?.dispose();
    },
  };
}
