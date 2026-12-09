// Stamps decals into the persistent battlefield texture.

struct DIn {
    @location(0) pos: vec2<f32>,
    @location(1) size: f32,
    @location(2) rot: f32,
    @location(3) color: vec4<f32>,
    @location(4) kind: u32,
    @location(5) seed: f32,
};

struct DOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) @interpolate(flat) kind: u32,
    @location(3) seed: f32,
};

@vertex
fn vs_decal(@builtin(vertex_index) vi: u32, inst: DIn) -> DOut {
    let c = quad_corner(vi);
    let w = inst.pos + rot2(c, inst.rot) * inst.size;
    let ndc = w / g.map_size * 2.0 - 1.0;
    var o: DOut;
    o.clip = vec4<f32>(ndc.x, -ndc.y, 0.0, 1.0);
    o.uv = c;
    o.color = inst.color;
    o.kind = inst.kind;
    o.seed = inst.seed;
    return o;
}

@fragment
fn fs_decal(in: DOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let r = length(uv);
    let s = in.seed * 97.0;
    if (in.kind == 0u) {
        // Irregular blood splat with droplets.
        let ang = atan2(uv.y, uv.x);
        let edge = 0.55 + (vnoise(vec2<f32>(ang * 1.6 + s, s * 0.37)) - 0.5) * 0.45;
        var a = 1.0 - smoothstep(edge - 0.08, edge + 0.02, r);
        for (var k = 0; k < 5; k = k + 1) {
            let fk = f32(k);
            let h = vec2<f32>(hash21(vec2<f32>(s, fk)), hash21(vec2<f32>(fk, s + 3.0)));
            let dp = rot2(vec2<f32>(0.55 + h.x * 0.38, 0.0), h.y * 6.283);
            let dr = 0.05 + h.x * 0.08;
            a = max(a, 1.0 - smoothstep(dr - 0.03, dr, length(uv - dp)));
        }
        let dark = mix(0.7, 1.0, smoothstep(0.0, edge, r));
        let al = a * in.color.a;
        return vec4<f32>(in.color.rgb * dark * al, al);
    } else if (in.kind == 1u) {
        // Fallen soldier: torso, head, an arm flung out.
        let torso = (length(uv / vec2<f32>(0.5, 0.3)) - 1.0) * 0.3;
        let head = length(uv - vec2<f32>(0.62, 0.05)) - 0.2;
        let arm = sd_seg(uv, vec2<f32>(0.2, 0.2), vec2<f32>(0.45, 0.55 * (hash21(vec2<f32>(s, 1.0)) - 0.3))) - 0.08;
        let leg = sd_seg(uv, vec2<f32>(-0.3, 0.1), vec2<f32>(-0.85, 0.22)) - 0.09;
        let leg2 = sd_seg(uv, vec2<f32>(-0.3, -0.1), vec2<f32>(-0.82, -0.3)) - 0.09;
        let d = min(min(torso, head), min(arm, min(leg, leg2)));
        let a = clamp(0.5 - d * 18.0, 0.0, 1.0) * in.color.a;
        let shade = 0.8 + 0.2 * (-uv.y);
        var c = in.color.rgb * shade;
        if (head < 0.0) {
            c = c * 0.6;
        }
        return vec4<f32>(c * a, a);
    }
    // Scorch / dust.
    let n = vnoise(uv * 3.0 + vec2<f32>(s, s));
    let a = (1.0 - smoothstep(0.2, 1.0, r + (n - 0.5) * 0.4)) * in.color.a;
    return vec4<f32>(in.color.rgb * a, a);
}
