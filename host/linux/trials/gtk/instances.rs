//! One desktop GL 3.3 context owned by a GtkGLArea.
use super::*;
use std::ffi::c_void;
use std::mem::size_of_val;

#[link(name = "libGL.so.1", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn glGenVertexArrays(n: i32, ids: *mut u32);
    fn glBindVertexArray(id: u32);
    fn glGenBuffers(n: i32, ids: *mut u32);
    fn glBindBuffer(target: u32, buffer: u32);
    fn glBufferData(target: u32, n: isize, data: *const c_void, usage: u32);
    fn glEnableVertexAttribArray(index: u32);
    fn glVertexAttribIPointer(index: u32, size: i32, kind: u32, stride: i32, data: *const c_void);
    fn glVertexAttribDivisor(index: u32, divisor: u32);
    fn glCreateShader(stage: u32) -> u32;
    fn glShaderSource(id: u32, n: i32, src: *const *const i8, len: *const i32);
    fn glCompileShader(id: u32);
    fn glGetShaderiv(id: u32, what: u32, ok: *mut i32);
    fn glDeleteProgram(id: u32);
    fn glDeleteVertexArrays(n: i32, ids: *const u32);
    fn glDeleteBuffers(n: i32, ids: *const u32);
    fn glCreateProgram() -> u32;
    fn glAttachShader(program: u32, id: u32);
    fn glDeleteShader(id: u32);
    fn glLinkProgram(program: u32);
    fn glGetProgramiv(program: u32, what: u32, ok: *mut i32);
    fn glUseProgram(program: u32);
    fn glGetUniformLocation(program: u32, name: *const i8) -> i32;
    fn glUniform2f(index: i32, x: f32, y: f32);
    fn glClearColor(r: f32, g: f32, b: f32, a: f32);
    fn glClear(mask: u32);
    fn glDrawArraysInstanced(mode: u32, start: i32, count: i32, n: i32);
    fn glGetError() -> u32;
}

const VERT: &str = r#"#version 330 core
layout(location = 0) in ivec4 bounds;
layout(location = 1) in ivec4 clip;
layout(location = 2) in ivec2 style;
uniform vec2 size;
flat out ivec4 box;
flat out int radius;
flat out vec3 rgb;
void main() {
    vec2 corner = vec2(gl_VertexID & 1,gl_VertexID >> 1);
    vec2 pixel = vec2(clip.xy) + corner * vec2(clip.zw);
    gl_Position = vec4(pixel / size * vec2(2,-2) + vec2(-1,1), 0, 1);
    box = bounds;
    radius = style.x * 2;
    rgb = vec3((style.y >> 24) & 255, (style.y >> 16) & 255, (style.y >> 8) & 255) / 255.0;
}"#;

// Test pixel centres in doubled units, as frame::cut does for equal radii.
const FRAG: &str = r#"#version 330 core
uniform vec2 size;
flat in ivec4 box;
flat in int radius;
flat in vec3 rgb;
out vec4 color;
void main() {
    ivec2 p = ivec2(gl_FragCoord.x, size.y - gl_FragCoord.y) - box.xy;
    ivec2 d = max(abs(2 * p + 1 - box.zw) - (box.zw - radius), ivec2(0));
    if (d.x * d.x + d.y * d.y > radius * radius) discard;
    color = vec4(rgb, 1.0);
}"#;

type Instance = [i32; 10];

const VERTEX_SHADER: u32 = 0x8b31;
const FRAGMENT_SHADER: u32 = 0x8b30;
const COMPILE_STATUS: u32 = 0x8b81;
const LINK_STATUS: u32 = 0x8b82;
const ARRAY_BUFFER: u32 = 0x8892;
const INT: u32 = 0x1404;
const STREAM_DRAW: u32 = 0x88e0;
const COLOR_BUFFER_BIT: u32 = 0x4000;
const TRIANGLE_STRIP: u32 = 5;

#[derive(Default)]
pub(super) struct Pipeline {
    program: u32,
    size: i32,
    array: u32,
    buffer: u32,
    instances: Vec<Instance>,
}

impl Pipeline {
    fn start(&mut self) -> bool {
        // GTK makes the area's private context current for render. The source
        // lengths are explicit, and each attribute fits in a single Instance.
        unsafe {
            self.program = glCreateProgram();
            for (stage, source) in [(VERTEX_SHADER, VERT), (FRAGMENT_SHADER, FRAG)] {
                let shader = glCreateShader(stage);
                glShaderSource(shader, 1, &source.as_ptr().cast(), &(source.len() as i32));
                glCompileShader(shader);
                let mut ok = 0;
                glGetShaderiv(shader, COMPILE_STATUS, &mut ok);
                glAttachShader(self.program, shader);
                glDeleteShader(shader);
                if ok == 0 {
                    return false;
                }
            }
            glLinkProgram(self.program);
            let mut ok = 0;
            glGetProgramiv(self.program, LINK_STATUS, &mut ok);
            if ok == 0 {
                return false;
            }
            self.size = glGetUniformLocation(self.program, c"size".as_ptr());
            glGenVertexArrays(1, &mut self.array);
            glBindVertexArray(self.array);
            glGenBuffers(1, &mut self.buffer);
            glBindBuffer(ARRAY_BUFFER, self.buffer);
            for (index, count) in [(0, 4), (1, 4), (2, 2)] {
                glEnableVertexAttribArray(index);
                let offset = index as usize * size_of::<[i32; 4]>();
                glVertexAttribIPointer(
                    index,
                    count,
                    INT,
                    size_of::<Instance>() as i32,
                    offset as *const c_void,
                );
                glVertexAttribDivisor(index, 1);
            }
            self.size >= 0 && glGetError() == 0
        }
    }

    pub(super) fn draw(&mut self, area: &gtk4::GLArea, items: &[Quad]) -> bool {
        if self.program == 0 && !self.start() {
            std::mem::take(self).release();
            return false;
        }
        self.instances.clear();
        self.instances.extend(items.iter().map(|q| {
            let r = q.rect;
            let c = q.clip;
            [
                r.x,
                r.y,
                r.w,
                r.h,
                c.x,
                c.y,
                c.w,
                c.h,
                q.radius.into(),
                q.rgba as i32,
            ]
        }));
        // The bound buffer owns a copy before the draw. On allocation failure
        // never draw the new count against the previous, possibly smaller buffer.
        unsafe {
            glBindVertexArray(self.array);
            glBindBuffer(ARRAY_BUFFER, self.buffer);
            glBufferData(
                ARRAY_BUFFER,
                size_of_val(self.instances.as_slice()) as isize,
                self.instances.as_ptr().cast(),
                STREAM_DRAW,
            );
            if glGetError() != 0 {
                return false;
            }
            glClearColor(1., 1., 1., 1.);
            glClear(COLOR_BUFFER_BIT);
            glUseProgram(self.program);
            glUniform2f(self.size, area.width() as f32, area.height() as f32);
            glDrawArraysInstanced(TRIANGLE_STRIP, 0, 4, items.len() as i32);
            glBindVertexArray(0);
            glUseProgram(0);
            glGetError() == 0
        }
    }

    pub(super) fn release(self) {
        // Runs in the creating context before GTK releases it.
        unsafe {
            glDeleteVertexArrays(1, &self.array);
            glDeleteBuffers(1, &self.buffer);
            glDeleteProgram(self.program);
        }
    }
}
