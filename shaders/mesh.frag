#version 450
// Compile: glslc mesh.frag -o mesh.frag.spv

layout(set = 0, binding = 0) uniform sampler2D tex;

layout(location = 0) in vec3 v_normal;
layout(location = 1) in vec2 v_uv;
layout(location = 2) in vec3 v_color;

layout(location = 0) out vec4 out_color;

void main() {
    vec3 n = normalize(v_normal);
    vec3 light = normalize(vec3(0.4, 1.0, 0.3));
    float diffuse = max(dot(n, light), 0.0);
    float sky = 0.5 + 0.5 * n.y;
    vec3 albedo = texture(tex, v_uv).rgb * v_color;
    out_color = vec4(albedo * (0.25 + 0.15 * sky + 0.75 * diffuse), 1.0);
}
