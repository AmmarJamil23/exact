import { BufferGeometry, ColorManagement, Float32BufferAttribute, Group, LinearSRGBColorSpace, LineSegments, Matrix3, Points, ShaderMaterial, Vector3 } from 'three';
import { DisplayP3ColorSpaceImpl } from 'three/addons/math/ColorSpaces.js';
import { SRGBToLinear } from 'three/src/math/ColorManagement.js';
import { pearl } from './pearl.mjs';

const colorShader = `
  uniform float elapsed;
  uniform vec3 palette[8];
  uniform mat3 outputPrimaries;
  varying float tint;
  varying float growth;
  vec3 bloomColor() {
    float hue = mod(tint * 8.0 + elapsed * 0.018, 8.0);
    int first = int(floor(hue));
    int next = first == 7 ? 0 : first + 1;
    vec3 petals = mix(palette[first], palette[next], fract(hue));
    return clamp(outputPrimaries * petals, 0.0, 1.0);
  }
`;

export function bloom(seed, wideGamut = false) {
  let state = seed >>> 0;
  const random = () => {
    state = (Math.imul(1664525, state) + 1013904223) >>> 0;
    return state / 4294967296;
  };
  const points = [], sizes = [], kinds = [], hues = [], pointStarts = [], pointSpans = [];
  const lines = [], lineWarmth = [], lineHues = [], origins = [], lineStarts = [], lineSpans = [], distances = [];
  let duration = 0;
  const point = (p, start, span, isTip = true) => {
    points.push(...p);
    sizes.push(isTip ? 8 + random() * 6 : 3.2 + random() * 3.8);
    kinds.push(Math.floor(random() * 12));
    hues.push(random());
    pointStarts.push(start);
    pointSpans.push(span);
    duration = Math.max(duration, start + span);
  };
  const trace = (from, to, start, span, hue, warm = false) => {
    lines.push(...from, ...to);
    origins.push(...from, ...from);
    lineWarmth.push(warm ? 1 : 0, 0);
    lineHues.push(hue, hue);
    lineStarts.push(start, start);
    lineSpans.push(span, span);
    distances.push(0, 1);
    duration = Math.max(duration, start + span);
  };
  const goldenAngle = Math.PI * (3 - Math.sqrt(5));
  for (let i = 0; i < 512; i++) {
    const y = 1 - 2 * (i + 0.5) / 512;
    const around = i * goldenAngle + (random() - 0.5) * 0.10;
    const ring = Math.sqrt(1 - y * y);
    const direction = [Math.cos(around) * ring, y, Math.sin(around) * ring];
    const tangent = [-Math.sin(around), 0, Math.cos(around)];
    const across = [y * Math.cos(around), -ring, y * Math.sin(around)];
    const at = radius => direction.map(v => v * radius);
    const bend = (p, side, lift) => p.map((v, axis) => v + tangent[axis] * side + across[axis] * lift);
    const radius = 175 + random() * 45;
    const hue = random();
    const start = 0.76 + random() * 1.45;
    const span = 0.20 + random() * 0.20;
    const base = at(20 + random() * 10);
    const tip = bend(at(radius), (random() - 0.5) * 8, (random() - 0.5) * 8);
    const stem = t => base.map((value, axis) => value + (tip[axis] - value) * t);
    trace(base, tip, start, span, hue, true);
    point(stem(1), start + span + random() * 0.04, 0.07 + random() * 0.06);
    for (let fork = 0; fork < 3; fork++) {
      const from = 0.35 + fork * 0.18 + random() * 0.04;
      const to = 0.56 + fork * 0.16 + random() * 0.06;
      const sign = random() < 0.5 ? -1 : 1;
      const base = stem(from);
      const tip = bend(stem(to), sign * (8 + random() * 20), (random() - 0.5) * 16);
      const forkStart = start + from * span + 0.01 + random() * 0.035;
      const forkSpan = 0.18 + random() * 0.16;
      trace(base, tip, forkStart, forkSpan, hue);
      const arrival = forkStart + forkSpan;
      point(tip, arrival + random() * 0.04, 0.07 + random() * 0.06);
      point(tip.map(v => v + (random() - 0.5) * 10), arrival + random() * 0.05, 0.07 + random() * 0.06, false);
    }
  }
  const attribute = (geometry, name, values, size = 1) => geometry.setAttribute(name, new Float32BufferAttribute(values, size));
  const geometry = (positions, hue, starts, spans) => {
    const result = new BufferGeometry();
    attribute(result, 'position', positions, 3);
    attribute(result, 'hue', hue);
    attribute(result, 'onset', starts);
    attribute(result, 'span', spans);
    return result;
  };
  const branches = geometry(lines, lineHues, lineStarts, lineSpans);
  attribute(branches, 'warmth', lineWarmth);
  attribute(branches, 'origin', origins, 3);
  attribute(branches, 'distanceAlong', distances);
  const flowers = geometry(points, hues, pointStarts, pointSpans);
  attribute(flowers, 'size', sizes);
  attribute(flowers, 'kind', kinds);
  // Display-P3 and sRGB share a transfer curve; only fallback changes primaries.
  const linearP3 = values => new Vector3(...values.map(SRGBToLinear));
  const outputPrimaries = new Matrix3();
  if (!wideGamut) outputPrimaries.copy(ColorManagement.spaces[LinearSRGBColorSpace].fromXYZ).multiply(DisplayP3ColorSpaceImpl.toXYZ);
  const uniforms = {
    elapsed: { value: 0 }, reveal: { value: 0 }, completedAt: { value: duration }, pixelScale: { value: 1 }, cameraDistance: { value: 1 },
    outputPrimaries: { value: outputPrimaries }, lightMode: { value: 1 },
    palette: { value: [
      [0.352941, 0.615686, 0.925490], [0.937255, 0.588235, 0.701961],
      [0.870588, 0.576471, 0.811765], [0.352941, 0.615686, 0.925490],
      [0.937255, 0.588235, 0.701961], [0.949020, 0.729412, 0.580392],
      [0.705882, 0.941176, 0.576471], [0.937255, 0.588235, 0.701961],
    ].map(linearP3) },
  };
  const branchMaterial = new ShaderMaterial({
    uniforms, transparent: true, depthWrite: false, depthTest: true,
    vertexShader: `
      uniform float reveal; uniform float cameraDistance;
      attribute float warmth; attribute float hue; attribute float onset; attribute float span;
      attribute vec3 origin; attribute float distanceAlong;
      varying float glow; varying float tint; varying float depth; varying float growth; varying float pathDistance;
      void main() {
        growth = clamp((reveal - onset) / span, 0.0, 1.0);
        glow = warmth; tint = hue; pathDistance = distanceAlong;
        vec4 eye = modelViewMatrix * vec4(mix(origin, position, growth), 1.0);
        depth = smoothstep(-240.0, 240.0, eye.z + cameraDistance);
        gl_Position = projectionMatrix * eye;
      }
    `,
    fragmentShader: `
      uniform float elapsed; uniform float completedAt; uniform float lightMode;
      varying float glow; varying float tint; varying float depth; varying float growth; varying float pathDistance;
      void main() {
        float cycle = mod(max(0.0, elapsed - completedAt) + tint * 18.0, 18.0);
        float pulse = exp(-pow((pathDistance - cycle / 3.2) * 22.0, 2.0));
        pulse *= step(0.93, tint) * (1.0 - step(3.2, cycle)) * smoothstep(completedAt, completedAt + 1.0, elapsed);
        float alpha = mix(mix(0.10, 0.26, depth), 0.40, glow) + pulse * 0.14;
        float coverage = alpha * growth;
        if (coverage < 0.002) discard;
        float neutral = mix(0.55, 0.20, lightMode);
        gl_FragColor = vec4(vec3(neutral), coverage);
        #include <colorspace_fragment>
      }
    `,
  });
  const flowerMaterial = new ShaderMaterial({
    uniforms, transparent: false, depthWrite: true, depthTest: true, alphaToCoverage: true,
    vertexShader: `
      uniform float pixelScale; uniform float reveal; uniform float cameraDistance;
      attribute float size; attribute float kind; attribute float hue;
      attribute float onset; attribute float span;
      varying float flowerKind; varying float tint; varying float growth;
      void main() {
        growth = smoothstep(0.0, 1.0, (reveal - onset) / span);
        flowerKind = kind; tint = hue;
        vec4 eye = modelViewMatrix * vec4(position, 1.0);
        gl_PointSize = size * pixelScale * cameraDistance / max(1.0, -eye.z) * growth;
        gl_Position = projectionMatrix * eye;
      }
    `,
    fragmentShader: `${colorShader}
      varying float flowerKind;
      void main() {
        vec2 p = gl_PointCoord * 2.0 - 1.0;
        float edge = length(p) - 0.65;
        if (flowerKind > 7.5 && flowerKind < 9.5) edge = abs(max(abs(p.x), abs(p.y)) - 0.65) - 0.12;
        if (flowerKind > 9.5) {
          vec2 q = vec2(p.x + p.y, p.x - p.y) * 0.7071;
          edge = min(min(max(abs(p.x) - 0.12, abs(p.y) - 0.8), max(abs(p.x) - 0.8, abs(p.y) - 0.12)),
                     min(max(abs(q.x) - 0.10, abs(q.y) - 0.7), max(abs(q.x) - 0.7, abs(q.y) - 0.10)));
        }
        float alpha = (1.0 - smoothstep(-0.12, 0.18, edge)) * growth;
        if (flowerKind > 7.5 && growth < 0.999) {
          float angle = fract(atan(p.y, p.x) / 6.283185 + 0.5 + tint);
          alpha *= 1.0 - smoothstep(growth, growth + 0.08, angle);
        }
        if (alpha < 0.03) discard;
        gl_FragColor = vec4(bloomColor(), alpha);
        #include <colorspace_fragment>
      }
    `,
  });
  const group = new Group();
  const core = pearl(uniforms);
  const stems = new LineSegments(branches, branchMaterial);
  const tips = new Points(flowers, flowerMaterial);
  tips.renderOrder = 1;
  stems.renderOrder = 3;
  group.add(core.sphere, tips, core.halo, stems);
  return {
    group, uniforms, duration,
    dispose() {
      core.dispose(); branches.dispose(); flowers.dispose();
      branchMaterial.dispose(); flowerMaterial.dispose();
    },
  };
}
