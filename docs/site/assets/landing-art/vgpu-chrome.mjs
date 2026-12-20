// Chrome Logo WGSL port: https://vgpu.sh/examples/chrome-logo/source.md
// Source revision and MIT notice: ../landing/vgpu-NOTICE.txt and vgpu-LICENSE.txt.
import { Camera, HalfFloatType, LinearFilter, LinearMipmapLinearFilter, Mesh, NearestFilter, PlaneGeometry, RepeatWrapping, Scene, ShaderMaterial, Texture, WebGLRenderTarget } from 'three';

export async function chromeEnvironment(renderer, signal) {
  const response = await fetch('/assets/landing/studio-small-08.rgbe.png', { signal });
  if (!response.ok) throw new Error('Could not load the chrome environment');
  const bitmap = await createImageBitmap(await response.blob(), { colorSpaceConversion: 'none', premultiplyAlpha: 'none' });
  if (signal.aborted) { bitmap.close(); signal.throwIfAborted(); }
  const packed = new Texture(bitmap);
  packed.flipY = false;
  packed.minFilter = packed.magFilter = NearestFilter;
  packed.generateMipmaps = false;
  packed.needsUpdate = true;
  const target = new WebGLRenderTarget(1024, 512, {
    type: HalfFloatType, minFilter: LinearMipmapLinearFilter, magFilter: LinearFilter,
    wrapS: RepeatWrapping, generateMipmaps: true, depthBuffer: false,
  });
  const geometry = new PlaneGeometry(2, 2);
  const material = new ShaderMaterial({
    toneMapped: false, depthTest: false, depthWrite: false,
    uniforms: { rgbeMap: { value: packed } },
    vertexShader: `
      varying vec2 texcoord;
      void main() { texcoord = uv; gl_Position = vec4(position, 1.0); }
    `,
    fragmentShader: `
      varying vec2 texcoord;
      uniform sampler2D rgbeMap;
      vec3 decode(ivec2 p, ivec2 size) {
        ivec2 q = ivec2((p.x % size.x + size.x) % size.x, clamp(p.y, 0, size.y - 1));
        vec4 rgbe = texelFetch(rgbeMap, q, 0) * 255.0;
        return rgbe.rgb * (rgbe.a > 0.0 ? exp2(rgbe.a - 136.0) : 0.0);
      }
      void main() {
        ivec2 size = textureSize(rgbeMap, 0);
        vec2 position = texcoord * vec2(size) - 0.5;
        ivec2 p = ivec2(floor(position));
        vec2 f = fract(position);
        vec3 top = mix(decode(p, size), decode(p + ivec2(1, 0), size), f.x);
        vec3 bottom = mix(decode(p + ivec2(0, 1), size), decode(p + ivec2(1), size), f.x);
        vec3 radiance = mix(top, bottom, f.y);
        gl_FragColor = vec4(radiance / (1.0 + radiance / 3.0), 1.0);
      }
    `,
  });
  const scene = new Scene();
  scene.add(new Mesh(geometry, material));
  const previous = renderer.getRenderTarget();
  try {
    // Decode RGBE before filtering; compress peak radiance to soften studio fixtures.
    renderer.setRenderTarget(target);
    renderer.render(scene, new Camera());
    return target;
  } catch (error) {
    target.dispose();
    throw error;
  } finally {
    renderer.setRenderTarget(previous);
    packed.dispose(); bitmap.close(); geometry.dispose(); material.dispose();
  }
}

export const chromeShading = `
  uniform sampler2D studio;
  uniform float flowTime;
  uniform float edgeProgress;
  uniform vec2 studioTilt;
  varying vec3 objectPosition;
  varying vec3 viewPosition;
  varying vec3 surfaceNormal;

  vec3 studioDirection(vec3 direction) {
    float angle = sin(flowTime * 0.18) * 0.18 + studioTilt.x;
    float c = cos(angle), s = sin(angle);
    vec3 d = vec3(c * direction.x + s * direction.z, direction.y, -s * direction.x + c * direction.z);
    c = cos(-0.22 + studioTilt.y); s = sin(-0.22 + studioTilt.y);
    return normalize(vec3(d.x, c * d.y - s * d.z, s * d.y + c * d.z));
  }

  vec3 environment(vec3 d, float spread) {
    vec2 uv = vec2(atan(d.x, -d.z) / 6.28318530718 + 0.5, acos(clamp(d.y, -1.0, 1.0)) / 3.14159265359);
    float lod = clamp(log2(exp2(8.0) + spread), 0.0, 9.0);
    return textureLod(studio, uv, lod).rgb;
  }

  vec3 shadeChrome(vec3 normal, vec3 view, float spread, vec3 position) {
    vec2 flow = vec2(
      sin(position.x * 9.0 + position.y * 5.0 + flowTime * 0.65)
        + 0.45 * sin(position.y * 15.0 - flowTime * 0.43),
      cos(position.y * 8.0 - position.x * 6.0 + flowTime * 0.52)
        + 0.4 * sin(position.x * 14.0 + flowTime * 0.38)
    );
    // The logo's distance-field face mask becomes a smooth spherical silhouette mask.
    float faceMotion = smoothstep(0.08, 0.55, abs(dot(normal, view)));
    vec3 n = normalize(normal + vec3(flow * 0.026 * faceMotion, 0.0));
    float k = 0.045 * edgeProgress;
    vec3 rr = studioDirection(reflect(view, normalize(n * vec3(1.0 + k, 1.0 + k, 1.0))));
    vec3 rg = studioDirection(reflect(view, n));
    vec3 rb = studioDirection(reflect(view, normalize(n * vec3(1.0 - k, 1.0 - k, 1.0))));
    float reflectionSpread = spread + (1.0 - faceMotion) * 1.5;
    vec3 color = vec3(environment(rr, reflectionSpread).r, environment(rg, reflectionSpread).g, environment(rb, reflectionSpread).b);
    // The shared motion clock starts the edge orbit after the reveal.
    float angle = flowTime * 0.18;
    float c = cos(angle), s = sin(angle);
    mat2 orbit = mat2(c, s, -s, c);
    rr.xy = orbit * rr.xy;
    rg.xy = orbit * rg.xy;
    rb.xy = orbit * rb.xy;
    // The broad reflections share dispersion with the environment.
    vec3 keyDirection = normalize(vec3(-0.58, 0.72, 0.0));
    vec3 keyAlignment = vec3(dot(rr, keyDirection), dot(rg, keyDirection), dot(rb, keyDirection));
    vec3 key = 0.5 + atan(keyAlignment * 4.0) / (2.0 * atan(4.0));
    vec3 softboxDirection = normalize(vec3(-0.22, 0.3, -0.93));
    vec3 softboxAlignment = vec3(dot(rr, softboxDirection), dot(rg, softboxDirection), dot(rb, softboxDirection));
    vec3 softbox = pow(max(softboxAlignment, vec3(0.0)), vec3(8.0));
    float reflection = clamp(max(key.g, softbox.g), 0.0, 1.0);
    float transition = 4.0 * reflection * (1.0 - reflection);
    float colorFlow = 0.5 + 0.5 * sin(dot(position, vec3(3.4, 2.6, -3.1)) + flowTime * 0.12);
    vec3 fringe = mix(vec3(0.16, 0.35, 0.72), vec3(0.48, 0.24, 0.64), colorFlow);
    float grazing = pow(1.0 - clamp(abs(dot(n, view)), 0.0, 1.0), 2.0);
    float gold = pow(max(dot(rg, normalize(vec3(0.3, -0.68, -0.67))), 0.0), 48.0);
    color = color * 0.3 + vec3(0.96, 0.98, 1.0) * key * 1.2
      + vec3(0.98, 0.99, 1.0) * softbox * 0.7
      + edgeProgress * (fringe * transition * 0.28
        + vec3(1.0, 0.61, 0.24) * gold * grazing * 0.8);
    return color * mix(1.08, 0.82, smoothstep(0.6, 1.0, abs(dot(n, view))));
  }

  vec3 chromeColor() {
    vec3 normal = normalize(surfaceNormal);
    vec3 view = normalize(viewPosition);
    vec3 dx = dFdx(normal), dy = dFdy(normal);
    float spread = max(length(dx), length(dy)) * 163.0;
    // Four normals integrate narrow HDR reflections without blurring the whole material.
    vec3 color = shadeChrome(normalize(normal + dx * 0.125 + dy * 0.375), view, spread, objectPosition);
    color += shadeChrome(normalize(normal - dx * 0.375 + dy * 0.125), view, spread, objectPosition);
    color += shadeChrome(normalize(normal - dx * 0.125 - dy * 0.375), view, spread, objectPosition);
    color += shadeChrome(normalize(normal + dx * 0.375 - dy * 0.125), view, spread, objectPosition);
    color *= 0.25 * 1.15;
    vec3 compressed = color / (1.0 + color * 0.18);
    return min(compressed, vec3(0.75))
      + 0.25 * (1.0 - exp(-4.0 * max(compressed - 0.75, vec3(0.0))));
  }
`;
