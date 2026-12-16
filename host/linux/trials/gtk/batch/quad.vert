#version 450
layout(location=0) in ivec4 bounds;
layout(location=1) in ivec4 clip;
layout(location=2) in ivec2 style;
layout(push_constant) uniform Push { vec2 size; };
layout(location=0) flat out ivec4 box;
layout(location=1) flat out int radius;
layout(location=2) flat out vec3 rgb;
void main() {
    vec2 corner = vec2(gl_VertexIndex & 1,gl_VertexIndex >> 1);
    vec2 pixel = vec2(clip.xy) + corner * vec2(clip.zw);
    gl_Position = vec4(pixel / size * 2.0 - 1.0,0,1);
    box = bounds;
    radius = style.x*2;
    rgb=vec3((style.y>>24)&255,(style.y>>16)&255,(style.y>>8)&255)/255.0;
}
