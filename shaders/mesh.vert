#version 450
// Compile: glslc mesh.vert -o mesh.vert.spv

layout(push_constant) uniform Push {
    mat4 mvp;
    mat4 model;
} pc;

layout(location = 0) in vec3 in_pos;
layout(location = 1) in vec3 in_normal;
layout(location = 2) in vec2 in_uv;
layout(location = 3) in vec3 in_color;

layout(location = 0) out vec3 v_normal;
layout(location = 1) out vec2 v_uv;
layout(location = 2) out vec3 v_color;

void main() {
    gl_Position = pc.mvp * vec4(in_pos, 1.0);
    v_normal = mat3(pc.model) * in_normal;
    v_uv = in_uv;
    v_color = in_color;
}
