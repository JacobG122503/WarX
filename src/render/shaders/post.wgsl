// Bloom downsample / upsample chain (dual filter, CoD-style taps).

struct PostParams {
    texel: vec2<f32>,
    mode: f32,
    intensity: f32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<uniform> pp: PostParams;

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

fn s(uv: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(src, samp, uv, 0.0).rgb;
}

fn prefilter(c: vec3<f32>) -> vec3<f32> {
    let threshold = 1.2;
    let knee = 0.6;
    let br = max(c.r, max(c.g, c.b));
    var soft = br - threshold + knee;
    soft = clamp(soft, 0.0, 2.0 * knee);
    soft = soft * soft / (4.0 * knee + 1e-4);
    let contrib = max(soft, br - threshold) / max(br, 1e-4);
    return min(c * contrib, vec3<f32>(40.0));
}

@fragment
fn fs_down(in: VOut) -> @location(0) vec4<f32> {
    let t = pp.texel;
    let uv = in.uv;
    if (pp.mode > 0.5) {
        // Full resolution in: a wide enough box is four taps.
        let c = s(uv + t * vec2<f32>(-1.0, -1.0)) + s(uv + t * vec2<f32>(1.0, -1.0))
            + s(uv + t * vec2<f32>(-1.0, 1.0)) + s(uv + t * vec2<f32>(1.0, 1.0));
        return vec4<f32>(prefilter(c * 0.25), 1.0);
    }
    let a = s(uv + t * vec2<f32>(-2.0, -2.0));
    let b = s(uv + t * vec2<f32>(0.0, -2.0));
    let c = s(uv + t * vec2<f32>(2.0, -2.0));
    let d = s(uv + t * vec2<f32>(-2.0, 0.0));
    let e = s(uv);
    let f = s(uv + t * vec2<f32>(2.0, 0.0));
    let gg = s(uv + t * vec2<f32>(-2.0, 2.0));
    let h = s(uv + t * vec2<f32>(0.0, 2.0));
    let i = s(uv + t * vec2<f32>(2.0, 2.0));
    let j = s(uv + t * vec2<f32>(-1.0, -1.0));
    let k = s(uv + t * vec2<f32>(1.0, -1.0));
    let l = s(uv + t * vec2<f32>(-1.0, 1.0));
    let m = s(uv + t * vec2<f32>(1.0, 1.0));
    let col = e * 0.125 + (a + c + gg + i) * 0.03125 + (b + d + f + h) * 0.0625 + (j + k + l + m) * 0.125;
    return vec4<f32>(col, 1.0);
}

@fragment
fn fs_up(in: VOut) -> @location(0) vec4<f32> {
    let t = pp.texel;
    let uv = in.uv;
    // A 3x3 tent out of four taps between the texels.
    let col = s(uv + t * vec2<f32>(-0.5, -0.5)) + s(uv + t * vec2<f32>(0.5, -0.5))
        + s(uv + t * vec2<f32>(-0.5, 0.5)) + s(uv + t * vec2<f32>(0.5, 0.5));
    return vec4<f32>(col * 0.25 * pp.intensity, 1.0);
}
