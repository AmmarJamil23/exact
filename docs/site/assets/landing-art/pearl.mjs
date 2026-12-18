import { Mesh, PlaneGeometry, ShaderMaterial, SphereGeometry } from 'three';

const spectrum = `
  vec3 prism(float shift) {
    float phase = fract(shift) * 4.0;
    if (phase < 1.0) return mix(palette[0], palette[1], phase);
    if (phase < 2.0) return mix(palette[1], palette[5], phase - 1.0);
    if (phase < 3.0) return mix(palette[5], palette[6], phase - 2.0);
    return mix(palette[6], palette[0], phase - 3.0);
  }
`;

export function pearl(uniforms) {
  const surface = new SphereGeometry(66, 48, 32);
  const plane = new PlaneGeometry(276, 276);
  const material = new ShaderMaterial({
    uniforms, depthTest: true, depthWrite: true,
    vertexShader: `
      uniform float reveal;
      varying vec3 surfaceNormal;
      void main() {
        float growth = smoothstep(0.0, 0.70, reveal);
        surfaceNormal = normalize(normalMatrix * normal);
        gl_Position = projectionMatrix * modelViewMatrix * vec4(position * growth, 1.0);
      }
    `,
    fragmentShader: `
      uniform float elapsed; uniform float reveal; uniform float lightMode;
      uniform mat3 outputPrimaries; uniform vec3 palette[8];
      varying vec3 surfaceNormal;
      ${spectrum}
      void main() {
        if (reveal < 0.001) discard;
        vec3 n = normalize(surfaceNormal);
        vec3 light = normalize(vec3(-0.45 + sin(elapsed * 0.3) * 0.2, 0.65, 1.0));
        float diffuse = max(0.0, dot(n, light));
        float rim = pow(1.0 - max(n.z, 0.0), 1.5);
        float arcPosition = n.y + 0.22 * n.x + sin(n.x * 3.0 + elapsed * 0.4) * 0.15;
        float arc = exp(-pow((arcPosition - 0.32) * 5.0, 2.0));
        float lowerArc = exp(-pow((arcPosition + 0.42) * 9.0, 2.0));
        float hue = n.x * 0.3 + n.y * 0.12 + elapsed * 0.035 + 0.5;
        vec3 iridescence = prism(hue);
        iridescence = mix(iridescence, prism(hue + 0.35), rim * 0.6);
        vec3 body = vec3(0.83, 0.82, 0.88) * (0.66 + diffuse * 0.34);
        body = mix(body, vec3(0.96, 0.95, 0.93), diffuse * 0.5);
        body = mix(body, iridescence, min(0.78, arc * 0.64 + lowerArc * 0.38 + rim * 0.38));
        float caustic = exp(-pow((n.y - abs(n.x) * 0.65 + 0.15) * 24.0, 2.0));
        caustic *= smoothstep(-0.6, -0.1, n.y) * (1.0 - smoothstep(0.3, 0.65, n.y));
        float highlight = pow(max(0.0, dot(n, normalize(light + vec3(0.0, 0.0, 1.0)))), 55.0);
        float pulse = 0.5 + 0.5 * sin(elapsed * 1.8);
        body += vec3(0.15, 0.16, 0.18) * caustic + vec3(0.24) * highlight;
        body *= mix(0.94, 1.0, lightMode) + pulse * 0.025;
        gl_FragColor = vec4(clamp(outputPrimaries * body, 0.0, 1.0), 1.0);
        #include <colorspace_fragment>
      }
    `,
  });
  const haloMaterial = new ShaderMaterial({
    uniforms, transparent: true, depthTest: true, depthWrite: false,
    vertexShader: `
      uniform float reveal; uniform float elapsed;
      varying vec2 haloPosition;
      void main() {
        haloPosition = uv * 2.0 - 1.0;
        float growth = smoothstep(0.0, 0.70, reveal);
        float pulse = 1.0 + sin(elapsed * 1.8) * 0.06;
        vec4 center = modelViewMatrix * vec4(0.0, 0.0, 0.0, 1.0);
        center.xy += position.xy * growth * pulse;
        gl_Position = projectionMatrix * center;
      }
    `,
    fragmentShader: `
      uniform float elapsed; uniform float reveal; uniform float lightMode;
      uniform mat3 outputPrimaries; uniform vec3 palette[8];
      varying vec2 haloPosition;
      ${spectrum}
      void main() {
        float radius = length(haloPosition);
        float pulse = 0.75 + 0.25 * sin(elapsed * 1.8);
        float alpha = exp(-pow((radius - 0.46) * 3.8, 2.0));
        alpha *= (1.0 - smoothstep(0.75, 1.0, radius)) * smoothstep(0.0, 0.70, reveal);
        alpha *= pulse * mix(0.08, 0.26, lightMode);
        if (alpha < 0.002) discard;
        float shift = atan(haloPosition.y, haloPosition.x) / 6.283185 + elapsed * 0.035;
        vec3 color = prism(shift);
        gl_FragColor = vec4(clamp(outputPrimaries * color, 0.0, 1.0), alpha);
        #include <colorspace_fragment>
      }
    `,
  });
  const sphere = new Mesh(surface, material);
  const halo = new Mesh(plane, haloMaterial);
  sphere.renderOrder = 0;
  halo.renderOrder = 2;
  return {
    sphere, halo,
    dispose() {
      surface.dispose(); plane.dispose();
      material.dispose(); haloMaterial.dispose();
    },
  };
}
