import { BackSide, Group, Mesh, MeshPhysicalMaterial, PMREMGenerator, Scene, ShaderChunk, ShaderMaterial, SphereGeometry, Vector2 } from 'three';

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
        float left = exp(-pow(abs((longitude + 1.18) / 0.60), 4.0))
          * exp(-pow(abs((latitude - 0.25) / 1.05), 4.0));
        float right = exp(-pow(abs((longitude - 1.55) / 0.68), 4.0))
          * exp(-pow(abs((latitude + 0.10) / 0.95), 4.0));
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
    return generator.fromScene(studio, 0.012);
  } finally {
    generator.dispose(); geometry.dispose(); material.dispose();
  }
}

export function pearl(renderer) {
  const darkEnvironment = studioReflection(renderer, false);
  const lightEnvironment = studioReflection(renderer, true);
  // Its perspective silhouette spans the inner guides, 195.708 of the grid's 522 units.
  const geometry = new SphereGeometry(102.29, 96, 64);
  const material = new MeshPhysicalMaterial({
    color: 0xe9e9ed, metalness: 0.94, roughness: 0.10,
    clearcoat: 0.5, clearcoatRoughness: 0.035,
    iridescence: 0.38, iridescenceIOR: 1.35,
    iridescenceThicknessMaximum: 360,
    envMap: lightEnvironment.texture, envMapIntensity: 1,
  });
  const burn = {
    flowTime: { value: 0 },
    revealProgress: { value: 0 },
    revealCell: { value: 2.4 },
    revealResolution: { value: new Vector2(1, 1) },
    revealLightMode: { value: 1 },
  };
  material.onBeforeCompile = shader => {
    Object.assign(shader.uniforms, burn);
    shader.vertexShader = `
      uniform float flowTime;
      varying vec3 vLiquidFlow;
      varying float vFilmThickness;
    ` + shader.vertexShader.replace('#include <begin_vertex>', `
      #include <begin_vertex>
      vec3 p = normalize(position);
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
      uniform float revealProgress;
      uniform float revealCell;
      uniform vec2 revealResolution;
      uniform float revealLightMode;
    ` + shader.fragmentShader;
    // Flow steers the metal's environment lookup, leaving the shell's normal and clearcoat smooth.
    shader.fragmentShader = shader.fragmentShader.replace('#include <envmap_physical_pars_fragment>', `
      #include <envmap_physical_pars_fragment>
      #ifdef USE_ENVMAP
      vec3 liquidRadiance(vec3 viewDir, vec3 normal, float roughness) {
        #ifdef ENVMAP_TYPE_PMREM
          vec3 reflected = reflect(-viewDir, normal);
          reflected = normalize(mix(reflected, normal, pow4(roughness)));
          float facing = smoothstep(0.05, 0.65, dot(normal, viewDir));
          reflected = normalize(reflected + vLiquidFlow * 0.38 * facing);
          reflected = transformDirectionByInverseViewMatrix(reflected, viewMatrix);
          return textureLod(envMap, envMapRotation * reflected, roughnessToMip(roughness)).rgb * envMapIntensity;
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
    // Keep the physical reflections intact; each screen-space cell reveals their final color.
    shader.fragmentShader = shader.fragmentShader.replace('#include <colorspace_fragment>', `
      #include <colorspace_fragment>
      if (revealProgress < 1.0) {
        vec2 cell = floor(gl_FragCoord.xy / revealCell);
        float noise = fract(sin(dot(cell, vec2(127.1, 311.7))) * 43758.5453);
        vec2 center = ((cell + 0.5) * revealCell - revealResolution * 0.5)
          / (revealResolution.y * 0.187);
        float threshold = noise * 0.62 + min(length(center), 1.0) * 0.30;
        float revealed = smoothstep(threshold, threshold + 0.08, revealProgress);
        vec3 flatColor = vec3(mix(0.36, 0.64, revealLightMode));
        gl_FragColor.rgb = mix(flatColor, gl_FragColor.rgb, revealed);
      }
    `);
  };
  const sphere = new Mesh(geometry, material);
  const group = new Group();
  group.add(sphere);
  return {
    group, duration: 2.05, rotationStartsAt: 2.05,
    resize(pixelRatio) {
      burn.revealCell.value = 2.4 * pixelRatio;
      renderer.getDrawingBufferSize(burn.revealResolution.value);
    },
    update(reveal, lightMode) {
      material.envMap = (lightMode ? lightEnvironment : darkEnvironment).texture;
      burn.flowTime.value = Math.max(0, reveal - 2.05);
      burn.revealLightMode.value = lightMode ? 1 : 0;
      burn.revealProgress.value = Math.max(0, Math.min(1, (reveal - 0.25) / 1.8));
    },
    dispose() {
      geometry.dispose(); material.dispose();
      darkEnvironment.dispose(); lightEnvironment.dispose();
    },
  };
}
