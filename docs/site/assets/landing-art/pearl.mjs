import { BackSide, Group, Mesh, MeshPhysicalMaterial, PMREMGenerator, Scene, ShaderChunk, ShaderMaterial, SphereGeometry, Vector2 } from 'three';
import { paperMetalChannel } from './paper-metal.mjs';

function studioReflection(renderer, lightMode) {
  const studio = new Scene();
  const geometry = new SphereGeometry(40, 32, 16);
  const material = new ShaderMaterial({
    side: BackSide, toneMapped: false,
    uniforms: { lightMode: { value: lightMode ? 1 : 0 } },
    vertexShader: `
      varying vec3 direction;
      void main() {
        direction = position;
        gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
      }
    `,
    fragmentShader: `
      varying vec3 direction;
      uniform float lightMode;
      void main() {
        vec3 n = normalize(direction);
        float longitude = atan(n.x, n.z);
        float latitude = asin(clamp(n.y, -1.0, 1.0));
        float left = exp(-pow(abs((longitude + 1.18) / 0.60), 10.0))
          * exp(-pow(abs((latitude - 0.25) / 1.05), 10.0));
        float right = exp(-pow(abs((longitude - 1.55) / 0.68), 10.0))
          * exp(-pow(abs((latitude + 0.10) / 0.95), 10.0));
        float ceiling = smoothstep(0.20, 0.95, n.y);
        float surround = smoothstep(0.10, 0.90, -n.z);
        vec3 ambient = vec3(mix(0.008, 0.035, lightMode) + ceiling * 0.25 + surround * 0.38);
        vec3 radiance = ambient + vec3(1.0, 0.98, 0.95) * left * 3.5
          + vec3(0.94, 0.97, 1.0) * right * 2.6;
        gl_FragColor = vec4(radiance, 1.0);
      }
    `,
  });
  studio.add(new Mesh(geometry, material));
  const generator = new PMREMGenerator(renderer);
  try {
    return generator.fromScene(studio);
  } finally {
    generator.dispose(); geometry.dispose(); material.dispose();
  }
}

export function pearl(renderer) {
  const duration = 1.5, rotationDuration = 0.3;
  const appearanceDuration = 0.22, revealStart = 0.35, revealEnd = 0.9;
  const darkEnvironment = studioReflection(renderer, false);
  const lightEnvironment = studioReflection(renderer, true);
  // Its perspective silhouette spans the inner guides, 195.708 of the grid's 522 units.
  const geometry = new SphereGeometry(102.29, 96, 64);
  const material = new MeshPhysicalMaterial({
    color: 0xe9e9ed, metalness: 0.98, roughness: 0.05,
    transparent: true,
    clearcoat: 0.5, clearcoatRoughness: 0.035,
    iridescence: 0.38, iridescenceIOR: 1.35,
    iridescenceThicknessMaximum: 360,
    envMap: lightEnvironment.texture, envMapIntensity: 1,
  });
  const uniforms = {
    flowTime: { value: 0 },
    revealProgress: { value: 0 },
    edgeProgress: { value: 0 },
    lightMode: { value: 1 },
    pixelRatio: { value: 1 },
    revealResolution: { value: new Vector2(1, 1) },
  };
  material.onBeforeCompile = shader => {
    Object.assign(shader.uniforms, uniforms);
    shader.vertexShader = `
      uniform float flowTime;
      varying vec3 vLiquidFlow;
      varying float vFilmThickness;
      varying vec3 vPearlPosition;
    ` + shader.vertexShader.replace('#include <begin_vertex>', `
      #include <begin_vertex>
      vec3 p = normalize(position);
      vPearlPosition = p;
      vec3 q = p * 1.5;
      float t = flowTime * 0.18;
      vec3 flow = sin(q.yzx + 0.7 * sin(q.zxy + vec3(t, -t * 0.7, t * 0.6)));
      flow -= p * dot(p, flow);
      vLiquidFlow = mat3(modelViewMatrix) * flow;
      vFilmThickness = 360.0 + 45.0 * sin(dot(p, vec3(1.9, 1.1, -0.6)) + t);
    `);
    shader.fragmentShader = `
      varying vec3 vLiquidFlow;
      varying float vFilmThickness;
      varying vec3 vPearlPosition;
      uniform float revealProgress;
      uniform float edgeProgress;
      uniform float lightMode;
      uniform float pixelRatio;
      uniform float flowTime;
      uniform vec2 revealResolution;
    ` + shader.fragmentShader;
    // Flow steers the metal's environment lookup, leaving the shell's normal and clearcoat smooth.
    shader.fragmentShader = shader.fragmentShader.replace('#include <envmap_physical_pars_fragment>', `
      #include <envmap_physical_pars_fragment>
      ${paperMetalChannel}
      #ifdef USE_ENVMAP
      vec3 liquidRadiance(vec3 viewDir, vec3 normal, float roughness) {
        #ifdef ENVMAP_TYPE_PMREM
          vec3 reflected = reflect(-viewDir, normal);
          reflected = normalize(mix(reflected, normal, pow4(roughness)));
          float facing = smoothstep(0.05, 0.65, dot(normal, viewDir));
          reflected = normalize(reflected + vLiquidFlow * 0.38 * facing);
          reflected = transformDirectionByInverseViewMatrix(reflected, viewMatrix);
          vec3 studio = textureLod(envMap, envMapRotation * reflected, roughnessToMip(roughness)).rgb * envMapIntensity;
          vec3 p = normalize(vPearlPosition);
          float t = flowTime * 0.18;
          vec3 warped = p * 1.7 + 0.35 * sin(p.zxy * 2.4 + vec3(t * 0.6, -t * 0.4, t * 0.3));
          float contour = pow(1.0 - clamp(dot(normal, viewDir), 0.0, 1.0), 2.0);
          float phase = dot(warped, vec3(0.4, 0.8, -0.38))
            + 0.22 * sin(warped.x + warped.z * 1.1 - t * 0.8);
          phase = phase * 0.85 - t * 0.28 + contour * (0.18 + 0.15 * sin(warped.y + t * 0.5));
          float blur = 0.025 + 0.65 * fwidth(phase);
          float bump = 0.6 + 0.25 * sin(warped.y - warped.z - t * 0.4);
          float dispersion = 0.003 + 0.017 * contour * edgeProgress;
          vec3 widths = vec3(0.10, 0.08, 0.82);
          vec3 liquid = vec3(
            paperMetalChannel(2.5, 0.035, fract(phase + dispersion), widths, blur, bump),
            paperMetalChannel(2.5, 0.035, fract(phase), widths, blur, bump),
            paperMetalChannel(2.5, 0.035, fract(phase - dispersion), widths, blur, bump)
          );
          liquid *= 0.6 + 0.4 * sqrt(clamp(dot(normal, viewDir), 0.0, 1.0));
          return mix(studio, liquid, 0.78);
        #else
          return getIBLRadiance(viewDir, normal, roughness);
        #endif
      }
      #endif
    `).replace('#include <lights_fragment_maps>', ShaderChunk.lights_fragment_maps.replace(
      'getIBLRadiance( geometryViewDir, geometryNormal, material.roughness )',
      'liquidRadiance( geometryViewDir, geometryNormal, material.roughness )',
    )).replace('#include <lights_physical_fragment>', `
      #include <lights_physical_fragment>
      material.iridescenceThickness = vFilmThickness;
    `);
    shader.fragmentShader = shader.fragmentShader.replace('#include <opaque_fragment>', `
      float facing = clamp(dot(nonPerturbedNormal, geometryViewDir), 0.0, 1.0);
      vec3 p = normalize(vPearlPosition);
      float t = flowTime * 0.22;
      vec3 warped = p * 2.0 + 0.38 * sin(p.yzx * 2.7 + vec3(t * 0.6, -t * 0.43, t * 0.31));
      float flow = 0.65 * sin(dot(warped, vec3(2.1, -0.9, 1.3)) + t)
        + 0.35 * sin(dot(warped.zxy, vec3(-1.2, 2.3, 1.7)) - t * 0.7);
      float edge = 1.0 - facing;
      float boundary = 0.40 + 0.15 * flow;
      float rim = smoothstep(boundary, boundary + 0.16, edge) * pow(edge, 1.6);
      float film = 360.0 + 150.0 * flow + 45.0 * sin(warped.x + warped.z - t * 0.4);
      vec3 spectrum = evalIridescence(1.0, 1.35, 0.55, film, vec3(0.22));
      outgoingLight += spectrum * rim * edgeProgress * 0.8;
      #include <opaque_fragment>
    `).replace('#include <colorspace_fragment>', `
      #include <colorspace_fragment>
      if (revealProgress < 1.0) {
        vec2 radialPosition = (gl_FragCoord.xy - revealResolution * 0.5)
          / (revealResolution.y * 0.187);
        float radius = revealProgress * 1.25;
        float revealed = 1.0 - smoothstep(radius - 0.25, radius, length(radialPosition));
        float surfaceRadius = length(cross(nonPerturbedNormal, geometryViewDir));
        float strokeWidth = max(fwidth(surfaceRadius), 0.0001) * pixelRatio * 0.5;
        float outline = smoothstep(1.0 - strokeWidth, 1.0, surfaceRadius);
        vec3 fill = mix(vec3(0.086, 0.090, 0.102), vec3(0.929, 0.933, 0.945), lightMode);
        vec3 stroke = mix(vec3(0.242, 0.246, 0.256), vec3(0.830, 0.830, 0.837), lightMode);
        gl_FragColor.rgb = mix(mix(fill, stroke, outline), gl_FragColor.rgb, revealed);
      }
    `);
  };
  const sphere = new Mesh(geometry, material);
  const group = new Group();
  group.add(sphere);
  return {
    group, duration, rotationDuration, rotationStartsAt: revealEnd,
    resize() {
      renderer.getDrawingBufferSize(uniforms.revealResolution.value);
      uniforms.pixelRatio.value = renderer.getPixelRatio();
    },
    update(reveal, lightMode) {
      material.envMap = (lightMode ? lightEnvironment : darkEnvironment).texture;
      uniforms.lightMode.value = lightMode ? 1 : 0;
      const appearance = Math.max(0, Math.min(1, reveal / appearanceDuration));
      const appeared = 1 - (1 - appearance) ** 3;
      sphere.scale.setScalar(0.88 + appeared * 0.12);
      material.opacity = appeared;
      uniforms.flowTime.value = Math.max(0, reveal - duration);
      const progress = Math.max(0, Math.min(1, (reveal - revealStart) / (revealEnd - revealStart)));
      uniforms.revealProgress.value = progress * progress * (3 - 2 * progress);
      const edge = Math.max(0, Math.min(1, (reveal - revealEnd) / (duration - revealEnd)));
      uniforms.edgeProgress.value = edge * edge * (3 - 2 * edge);
    },
    dispose() {
      geometry.dispose(); material.dispose();
      darkEnvironment.dispose(); lightEnvironment.dispose();
    },
  };
}
