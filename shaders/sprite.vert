#version 450
// Compile: glslc sprite.vert -o sprite.vert.spv

layout(push_constant) uniform Push {
    vec2 screen_size;
} pc;

layout(location = 0) in vec2 in_pos;   // window pixels, origin top-left
layout(location = 1) in vec2 in_uv;
layout(location = 2) in vec4 in_color; // linear, straight alpha

layout(location = 0) out vec2 v_uv;
layout(location = 1) out vec4 v_color;

void main() {
    // Vulkan clip space is Y-down, so pixels map without a flip.
    gl_Position = vec4(in_pos / pc.screen_size * 2.0 - 1.0, 0.0, 1.0);
    v_uv = in_uv;
    v_color = in_color;
}
