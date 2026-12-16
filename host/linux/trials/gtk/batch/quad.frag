#version 450
layout(location=0) flat in ivec4 box;
layout(location=1) flat in int radius;
layout(location=2) flat in vec3 rgb;
layout(location=0) out vec4 color;
void main() {
    ivec2 p=ivec2(gl_FragCoord.xy)-box.xy;
    ivec2 d=max(abs(2*p+1-box.zw)-(box.zw-radius),ivec2(0));
    if(d.x*d.x+d.y*d.y>radius*radius)discard;
    color=vec4(rgb,1.0);
}
