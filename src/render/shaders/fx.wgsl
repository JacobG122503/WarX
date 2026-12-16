// Particles and tracers. Same shader for alpha-blended and additive passes;
// both output premultiplied color.

struct FIn {
    @location(0) a: vec2<f32>,
    @location(1) b: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) width: f32,
    @location(4) kind: u32,
    @location(5) fade: f32,
    @location(6) seed: f32,
};

struct FOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) @interpolate(flat) kind: u32,
    @location(3) extra: vec2<f32>,
    /// Railgun beams: (length, quad half-width), both in beam widths.
    @location(4) beam: vec2<f32>,
};

@vertex
fn vs_fx(@builtin(vertex_index) vi: u32, inst: FIn) -> FOut {
    let c = quad_corner(vi);
    var o: FOut;
    o.color = inst.color;
    o.kind = inst.kind;
    o.extra = vec2<f32>(inst.fade, inst.seed);
    o.beam = vec2<f32>(0.0);
    if (inst.kind == 7u) {
        // Railgun beam: a wide quad, room for the helix to uncoil into.
        let w = max(inst.width, 0.9 / g.zoom);
        let ab = inst.b - inst.a;
        let len = max(length(ab), 1e-4);
        let d = ab / len;
        let n = vec2<f32>(-d.y, d.x);
        let half = 9.0;
        let along = mix(-half * w, len + half * w, c.x * 0.5 + 0.5);
        o.clip = world_to_clip(inst.a + d * along + n * c.y * half * w);
        o.uv = vec2<f32>(along / w, c.y * half);
        o.beam = vec2<f32>(len / w, half);
        o.color.a = inst.color.a * clamp(inst.width / w, 0.25, 1.0);
    } else if (inst.kind == 1u) {
        // Streak from a (tail) to b (head).
        let w = max(inst.width, 0.9 / g.zoom);
        let ab = inst.b - inst.a;
        let len = max(length(ab), 1e-4);
        let d = ab / len;
        let n = vec2<f32>(-d.y, d.x);
        let pad = w * 3.0;
        let along = mix(-pad, len + pad, c.x * 0.5 + 0.5);
        let across = c.y * w * 3.0;
        o.clip = world_to_clip(inst.a + d * along + n * across);
        o.uv = vec2<f32>(along / len, c.y * 3.0);
        o.extra = vec2<f32>(inst.fade, pad / len);
        // Energy conservation when widened to stay visible at far zoom.
        o.color.a = inst.color.a * clamp(inst.width / w, 0.15, 1.0);
    } else if (inst.kind == 6u) {
        // A piece of a lightning bolt. It overlaps the next one a little, and
        // the two fade into each other there (see fs_fx).
        let w = max(inst.width, 0.8 / g.zoom);
        let ab = inst.b - inst.a;
        let len = max(length(ab), 1e-4);
        let d = ab / len;
        let pad = min(w, len * 0.5);
        let s = mix(-pad, len + pad, c.x * 0.5 + 0.5);
        o.clip = world_to_clip(inst.a + d * s + vec2<f32>(-d.y, d.x) * c.y * w * 3.0);
        o.uv = vec2<f32>(s / pad, c.y * 3.0);
        o.extra = vec2<f32>(len / pad, 0.0);
        o.color.a = inst.color.a * clamp(inst.width / w, 0.2, 1.0);
    } else {
        let r = max(inst.width, 0.8 / g.zoom);
        o.clip = world_to_clip(inst.a + c * r);
        o.uv = c;
        let k = inst.width / r;
        o.color.a = inst.color.a * clamp(k * k, 0.1, 1.0);
    }
    return o;
}

@fragment
fn fs_fx(in: FOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let fade = in.extra.x;
    let col = in.color;
    if (in.kind == 7u) {
        return rail_beam(in);
    }
    if (in.kind == 1u) {
        let t = uv.x;
        let across = uv.y;
        let core = exp(-across * across * 1.6);
        let halo = exp(-across * across * 0.25) * 0.25;
        var along = smoothstep(0.0, 1.0, t);
        if (t > 1.0) {
            along = 1.0 - smoothstep(1.0, 1.0 + in.extra.y, t);
        }
        let i = (core + halo) * along * col.a;
        return vec4<f32>(col.rgb * i, 0.0);
    } else if (in.kind == 6u) {
        let along = clamp(uv.x * 0.5 + 0.5, 0.0, 1.0) * clamp((in.extra.x - uv.x) * 0.5 + 0.5, 0.0, 1.0);
        let i = exp(-uv.y * uv.y * 1.3) * along * col.a;
        return vec4<f32>(col.rgb * i, 0.0);
    } else if (in.kind == 2u) {
        // Smoke / dust puff.
        let d = length(uv);
        let n = vnoise(uv * 2.2 + vec2<f32>(in.extra.y * 37.0, in.extra.y * 11.0));
        let a = (1.0 - smoothstep(0.25, 1.0, d + (n - 0.5) * 0.45)) * col.a * fade;
        return vec4<f32>(col.rgb * a, a);
    } else if (in.kind == 3u) {
        // Blood droplet.
        let d = length(uv) - 0.75;
        let a = clamp(0.5 - d * 4.0, 0.0, 1.0) * col.a * min(fade * 2.0, 1.0);
        return vec4<f32>(col.rgb * a, a);
    } else if (in.kind == 4u) {
        let d = abs(length(uv) - 0.75);
        let a = exp(-d * d * 120.0) * fade * col.a;
        return vec4<f32>(col.rgb * a, 0.0);
    } else if (in.kind == 5u) {
        let d2 = dot(uv, uv);
        let a = exp(-d2 * 9.0) * fade * col.a;
        return vec4<f32>(col.rgb * a, 0.0);
    }
    // Glow.
    let d2 = dot(uv, uv);
    let a = exp(-d2 * 4.0) * fade * col.a;
    return vec4<f32>(col.rgb * a, 0.0);
}

// A railgun's beam, in beam widths: `s` along it from the muzzle, `y` across.
// It draws itself out to the target in a blink with a blazing head, then
// hangs: a white-hot core racing with pulses inside the team's glow, a double
// helix winding round it that uncoils, spreads and breaks into motes as it
// fades, and arcs crackling off the core while it's fresh.
fn rail_beam(in: FOut) -> vec4<f32> {
    let s = in.uv.x;
    let y = in.uv.y;
    let lenw = in.beam.x;
    let fade = in.extra.x;
    let seed = in.extra.y;
    let age = 1.0 - fade;
    let team = in.color.rgb;
    // Soft ends, and the stretch drawn so far.
    let ends = smoothstep(-1.5, 0.5, s) * smoothstep(-1.5, 0.5, lenw - s);
    let reach = clamp(age / 0.05, 0.0, 1.0) * lenw;
    let front = s - reach;
    let drawn = 1.0 - smoothstep(-0.5, 1.5, front);
    let head = exp(-(front * front + y * y) * 1.5) * (1.0 - smoothstep(0.7, 1.0, age / 0.05)) * 0.35;

    // Core: thick and blinding at first, a thread at the end.
    let cw = mix(0.3, 0.1, sqrt(age));
    let pulse = 0.65 + 0.35 * sin(s * 0.9 - g.time * 80.0 + seed * 40.0);
    let core = exp(-(y * y) / (cw * cw)) * pow(fade, 2.2) * 0.8 * pulse;
    // Glow around it, widening as it cools.
    let hw = mix(1.8, 5.0, age);
    let halo = exp(-(y * y) / (hw * hw)) * pow(fade, 1.4) * 0.25;

    // The helix: two strands half a turn apart, brighter on the near side.
    let r = mix(1.1, 7.0, 1.0 - pow(fade, 0.55));
    let ph = s * 0.42 + seed * 6.2832 + age * 5.0;
    let th = mix(0.45, 1.0, age);
    var helix = 0.0;
    for (var k = 0; k < 2; k++) {
        let p = ph + f32(k) * 3.14159;
        let off = y - r * sin(p);
        let near = 0.3 + 0.7 * (0.5 + 0.5 * cos(p));
        helix += exp(-(off * off) / (th * th)) * near;
    }
    // Coming apart into motes as it fades.
    let grain = vnoise(vec2<f32>(s * 0.55 + seed * 31.0, y * 0.9 + age * 4.0));
    helix *= pow(fade, 1.1) * mix(1.0, smoothstep(0.35, 0.75, grain) * 2.0, smoothstep(0.1, 0.8, age));

    // Arcs: jagged filaments flickering off the core while it's fresh.
    let tick = floor(g.time * 40.0);
    let wander = (vnoise(vec2<f32>(s * 0.8 + tick * 5.3, seed * 50.0)) - 0.5) * 5.0;
    let lit = step(0.55, vnoise(vec2<f32>(s * 0.2 + seed * 13.0, tick * 1.7)));
    let arc = exp(-pow(y - wander, 2.0) * 10.0) * lit * pow(fade, 3.0) * 2.0;

    let white = vec3<f32>(1.0, 1.0, 1.0);
    // The core is only white-hot at its very middle; the rest is the team's.
    let rgb = white * (core * 0.35 + head * 0.5) + team * (core * 0.6 + halo + helix * 1.3 + arc);
    return vec4<f32>(rgb * ends * drawn * in.color.a, 0.0);
}
