/*!
 * Adapted from Paper Shaders, copyright 2026 Paper, Apache-2.0.
 * Source: https://github.com/paper-design/shaders/blob/6a745ab08e96aadab785e52923bab84d41a5f9fe/packages/shaders/src/shaders/liquid-metal.ts
 * Modified: removed image-mask and tint branches for three-dimensional radiance.
 * License and NOTICE: /assets/landing/paper-shaders-LICENSE.txt and paper-shaders-NOTICE.txt.
 */
export const paperMetalChannel = `
  float paperMetalChannel(float bright, float dark, float phase, vec3 widths, float blur, float bump) {
    float color = mix(dark, bright, smoothstep(0.0, 2.0 * blur, phase));
    float border = widths.x;
    color = mix(color, dark, smoothstep(border, border + 2.0 * blur, phase));
    border = widths.x + 0.4 * (1.0 - bump) * widths.y;
    color = mix(color, bright, smoothstep(border, border + 2.0 * blur, phase));
    border = widths.x + 0.5 * (1.0 - bump) * widths.y;
    color = mix(color, dark, smoothstep(border, border + 2.0 * blur, phase));
    border = widths.x + widths.y;
    color = mix(color, bright, smoothstep(border, border + 2.0 * blur, phase));
    float gradient = mix(bright, dark, smoothstep(0.0, 1.0, (phase - border) / widths.z));
    return mix(color, gradient, smoothstep(border, border + 0.5 * blur, phase));
  }
`;
