// Final composite: scene + bloom, tonemap, vignette. Output is linear
// (the swapchain is sRGB so the hardware applies gamma).

struct PostParams {
    texel: vec2<f32>,
    mode: f32,
    intensity: f32,
};

@group(0) @binding(0) var hdr: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> pp: PostParams;
@group(0) @binding(3) var bloom: texture_2d<f32>;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> VOut {
    let x = f32((vi << 1u) & 2u);
    let y = f32(vi & 2u);
    var o: VOut;
    o.pos = vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(x, 1.0 - y);
    return o;
}

// Identity below the knee, smooth roll-off above (keeps base colors exact,
// lets tracers and flashes blow out to hot white).
fn soft_clip(x: f32) -> f32 {
    let k = 0.72;
    if (x <= k) {
        return x;
    }
    return k + (1.0 - k) * (1.0 - exp(-(x - k) / (1.0 - k)));
}

@fragment
fn fs_composite(in: VOut) -> @location(0) vec4<f32> {
    let base = textureSampleLevel(hdr, samp, in.uv, 0.0).rgb;
    let b = textureSampleLevel(bloom, samp, in.uv, 0.0).rgb;
    var c = base + b * pp.intensity;
    // Push overbright channels into neighbours so hot things go white.
    let over = max(max(c.r, max(c.g, c.b)) - 1.0, 0.0);
    c = c + vec3<f32>(over * 0.25);
    c = vec3<f32>(soft_clip(c.r), soft_clip(c.g), soft_clip(c.b));
    // Gentle contrast + slight warm grade.
    c = mix(c, c * c * (3.0 - 2.0 * c), 0.15);
    c = c * vec3<f32>(1.02, 1.0, 0.97);
    let d = length(in.uv - 0.5) * 1.35;
    let vig = 1.0 - smoothstep(0.55, 1.25, d) * 0.45;
    c = c * vig;
    return vec4<f32>(c, 1.0);
}
