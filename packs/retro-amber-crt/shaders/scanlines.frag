#version 330 core
// FormaDeck starter shader: CRT scanlines with a soft amber phosphor vignette.
in vec2 v_uv;
out vec4 fragColor;
uniform sampler2D u_scene;
uniform float intensity;  // 0.0 .. 1.0 scanline strength
uniform float line_count; // scanlines across the viewport

void main() {
    vec4 base = texture(u_scene, v_uv);
    float wave = 0.5 + 0.5 * sin(v_uv.y * line_count * 6.2831853);
    float scan = mix(1.0, wave, clamp(intensity, 0.0, 1.0));
    vec2 centered = v_uv - vec2(0.5);
    float vignette = 1.0 - 0.3 * dot(centered, centered);
    vec3 amber = base.rgb * vec3(1.05, 0.92, 0.72);
    fragColor = vec4(amber * scan * vignette, base.a);
}
