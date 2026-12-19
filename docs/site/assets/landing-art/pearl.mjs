import { BackSide, DataTexture, DataUtils, Group, HalfFloatType, LinearFilter, LinearMipmapLinearFilter, Mesh, MeshPhysicalMaterial, PMREMGenerator, RepeatWrapping, RGBAFormat, Scene, ShaderMaterial, SphereGeometry, Vector2 } from 'three';
import { ImprovedNoise } from 'three/addons/math/ImprovedNoise.js';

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

function nacreTexture() {
  const width = 256, height = 128;
  const noise = new ImprovedNoise();
  const data = new Uint16Array(width * height * 4);
  for (let row = 0; row < height; row++) {
    const latitude = row / (height - 1) * Math.PI;
    for (let column = 0; column < width; column++) {
      const longitude = column / width * Math.PI * 2;
      const x = Math.sin(latitude) * Math.cos(longitude);
      const y = Math.cos(latitude);
      const z = Math.sin(latitude) * Math.sin(longitude);
      const layers = noise.noise(x * 2.2 + 8.4, y * 2.2, z * 2.2) * 0.32;
      const grain = noise.noise(x * 4.8, y * 4.8 + 3.1, z * 4.8) * 0.06;
      const offset = (row * width + column) * 4;
      data[offset] = data[offset + 1] = data[offset + 2] = DataUtils.toHalfFloat(0.55 + layers + grain);
      data[offset + 3] = DataUtils.toHalfFloat(1);
    }
  }
  const texture = new DataTexture(data, width, height, RGBAFormat, HalfFloatType);
  texture.wrapS = RepeatWrapping;
  texture.magFilter = LinearFilter;
  texture.minFilter = LinearMipmapLinearFilter;
  texture.generateMipmaps = true;
  texture.needsUpdate = true;
  return texture;
}

export function pearl(renderer) {
  const darkEnvironment = studioReflection(renderer, false);
  const lightEnvironment = studioReflection(renderer, true);
  // Its perspective silhouette spans the inner guides, 195.708 of the grid's 522 units.
  const geometry = new SphereGeometry(102.29, 96, 64);
  const nacre = nacreTexture();
  const material = new MeshPhysicalMaterial({
    color: 0xe9e5df, metalness: 0.88, roughness: 0.12,
    roughnessMap: nacre, bumpMap: nacre, bumpScale: 14,
    clearcoat: 0.65, clearcoatRoughness: 0.045,
    iridescence: 0.42, iridescenceIOR: 1.35,
    iridescenceThicknessMap: nacre,
    iridescenceThicknessMinimum: 260, iridescenceThicknessMaximum: 430,
    envMap: lightEnvironment.texture, envMapIntensity: 1,
  });
  const burn = {
    revealProgress: { value: 0 },
    revealCell: { value: 2.4 },
    revealResolution: { value: new Vector2(1, 1) },
    revealLightMode: { value: 1 },
  };
  material.onBeforeCompile = shader => {
    Object.assign(shader.uniforms, burn);
    shader.fragmentShader = `
      uniform float revealProgress;
      uniform float revealCell;
      uniform vec2 revealResolution;
      uniform float revealLightMode;
    ` + shader.fragmentShader;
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
      burn.revealLightMode.value = lightMode ? 1 : 0;
      burn.revealProgress.value = Math.max(0, Math.min(1, (reveal - 0.25) / 1.8));
    },
    dispose() {
      geometry.dispose(); material.dispose(); nacre.dispose();
      darkEnvironment.dispose(); lightEnvironment.dispose();
    },
  };
}
