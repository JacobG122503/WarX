// Fullscreen terrain + persistent decals + defenses (walls, sandbags, wire).

@group(1) @binding(0) var decal_tex: texture_2d<f32>;
@group(1) @binding(1) var lin_samp: sampler;
@group(1) @binding(2) var wall_tex: texture_2d<f32>;

struct FsOut {
    @builtin(position) pos: vec4<f32>,
};

@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> FsOut {
    let x = f32((vi << 1u) & 2u);
    let y = f32(vi & 2u);
    var o: FsOut;
    o.pos = vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
    return o;
}

fn tile_at(c: vec2<i32>) -> u32 {
    let w = i32(g.params.y);
    if (c.x < 0 || c.y < 0 || c.x >= w || c.y >= w) {
        return 0u;
    }
    return u32(textureLoad(wall_tex, c, 0).r * 255.0 + 0.5);
}

fn tile_world(p: vec2<f32>) -> u32 {
    return tile_at(vec2<i32>(floor(p / g.cell)));
}

fn terrain(p: vec2<f32>, px: f32) -> vec3<f32> {
    let n1 = vnoise(rot2(p, 0.5) * 0.011) * 0.65 + vnoise(rot2(p, 1.9) * 0.023) * 0.35;
    let n2 = vnoise(rot2(p, 1.1) * 0.043 + vec2<f32>(17.0, 3.0));
    let n3 = vnoise(rot2(p, 2.3) * 0.19 + vec2<f32>(3.0, 41.0));
    let n4 = vnoise(rot2(p, 0.8) * 0.9 + vec2<f32>(9.0, 5.0));
    let n5 = vnoise(rot2(p, 2.9) * 3.1 + vec2<f32>(1.0, 77.0));
    // Fade fine octaves out before they alias.
    let f3 = 1.0 - smoothstep(0.25, 0.8, px * 0.19 * 4.0);
    let f4 = 1.0 - smoothstep(0.25, 0.8, px * 0.9 * 4.0);
    let f5 = 1.0 - smoothstep(0.25, 0.8, px * 3.1 * 4.0);

    let grass_dark = vec3<f32>(0.070, 0.088, 0.046);
    let grass_light = vec3<f32>(0.096, 0.112, 0.058);
    let dry = vec3<f32>(0.118, 0.115, 0.066);
    let dirt = vec3<f32>(0.112, 0.094, 0.066);

    let m = n1 * 0.6 + n2 * 0.4;
    var col = mix(grass_dark, grass_light, smoothstep(0.2, 0.8, m));
    col = mix(col, dry, smoothstep(0.5, 0.9, n2 * 0.7 + n3 * 0.3) * 0.5);
    let dirt_mask = smoothstep(0.6, 0.8, n1 * 0.55 + n2 * 0.30 + (n3 - 0.5) * 0.3 * f3 + 0.08);
    col = mix(col, dirt, dirt_mask * 0.8);
    let detail = (n3 - 0.5) * 0.14 * f3 + (n4 - 0.5) * 0.22 * f4 + (n5 - 0.5) * 0.16 * f5;
    col = col * (1.0 + detail);
    return col;
}

// Returns (highlight, shadow, distance to an exposed edge in cell units).
fn edge_info(ci: vec2<i32>, t: u32, f: vec2<f32>, bw: f32) -> vec3<f32> {
    let l = tile_at(ci + vec2<i32>(-1, 0)) != t;
    let r = tile_at(ci + vec2<i32>(1, 0)) != t;
    let u = tile_at(ci + vec2<i32>(0, -1)) != t;
    let d = tile_at(ci + vec2<i32>(0, 1)) != t;
    var hi = 0.0;
    var lo = 0.0;
    var e = 10.0;
    if (l) { hi = max(hi, 1.0 - smoothstep(0.0, bw, f.x)); e = min(e, f.x); }
    if (u) { hi = max(hi, 1.0 - smoothstep(0.0, bw, f.y)); e = min(e, f.y); }
    if (r) { lo = max(lo, 1.0 - smoothstep(0.0, bw, 1.0 - f.x)); e = min(e, 1.0 - f.x); }
    if (d) { lo = max(lo, 1.0 - smoothstep(0.0, bw, 1.0 - f.y)); e = min(e, 1.0 - f.y); }
    return vec3<f32>(hi, lo, e);
}

fn wall_top(p: vec2<f32>, ci: vec2<i32>, t: u32, f: vec2<f32>, px: f32) -> vec3<f32> {
    let hp = textureLoad(wall_tex, ci, 0).g;
    let dmg = 1.0 - hp;
    let e = edge_info(ci, t, f, 0.22);
    let edge_px = e.z * g.cell / px;
    var c: vec3<f32>;
    if (t == 1u) {
        let fine = 1.0 - smoothstep(0.1, 0.4, px * 4.0);
        let n = vnoise(p * 1.7) * 0.6 + vnoise(p * 6.0) * 0.4 * fine;
        let block = hash21(vec2<f32>(ci)) * 0.06;
        c = vec3<f32>(0.205, 0.205, 0.215) * (0.86 + n * 0.22 + block);
        c = c + vec3<f32>(e.x * 0.10);
        c = c * (1.0 - e.y * 0.45);
        let crack_n = abs(vnoise(p * 1.9 + vec2<f32>(4.0, 9.0)) - 0.5);
        let crack = 1.0 - smoothstep(0.0, 0.03 + dmg * 0.05, crack_n);
        c = c * (1.0 - crack * smoothstep(0.1, 0.8, dmg) * 0.7 * fine);
    } else {
        // Sandbags: staggered rows of soft rectangles.
        let fine = 1.0 - smoothstep(0.06, 0.22, px);
        let bp = p * vec2<f32>(1.1, 2.2);
        let row = floor(bp.y);
        let lf = vec2<f32>(fract(bp.x + row * 0.5), fract(bp.y)) - 0.5;
        let sd = sd_box(lf, vec2<f32>(0.36, 0.30)) - 0.1;
        let seam = smoothstep(-0.04, 0.05, sd);
        let bulge = 1.0 + (-lf.x * 0.25 - lf.y * 0.6) * 0.5;
        let base = vec3<f32>(0.255, 0.205, 0.120) * (0.9 + vnoise(p * 4.0) * 0.2);
        let patterned = base * mix(bulge, 0.55, seam);
        c = mix(base * 0.92, patterned, fine);
        c = c + vec3<f32>(e.x * 0.07);
        c = c * (1.0 - e.y * 0.35);
    }
    c = c * mix(0.45, 1.0, smoothstep(0.6, 1.6, edge_px));
    c = c * (1.0 - dmg * 0.3);
    return c;
}

fn wire_overlay(p: vec2<f32>, col: vec3<f32>, px: f32) -> vec3<f32> {
    let s = 1.4;
    let k = 0.70710678;
    let d1 = abs(fract((p.x + p.y) * s * k) - 0.5);
    let d2 = abs(fract((p.x - p.y) * s * k + 0.25) - 0.5);
    let w = 0.05 + px * s * 0.8;
    let line = 1.0 - smoothstep(w * 0.5, w, min(d1, d2));
    let barb = 1.0 - smoothstep(w, w * 2.2, length(vec2<f32>(d1, d2)));
    let ground = col * 0.78;
    let metal = vec3<f32>(0.10, 0.10, 0.11);
    return mix(ground, metal, clamp(line * 0.85 + barb * 0.6, 0.0, 1.0));
}

@fragment
fn fs_ground(in: FsOut) -> @location(0) vec4<f32> {
    let p = (in.pos.xy - g.viewport * 0.5) / g.zoom + g.center;
    let px = 1.0 / g.zoom;
    let ms = g.map_size;
    if (p.x < 0.0 || p.y < 0.0 || p.x > ms || p.y > ms) {
        let d = max(max(-p.x, p.x - ms), max(-p.y, p.y - ms));
        let glow = exp(-d * 0.05) * 0.025;
        return vec4<f32>(vec3<f32>(0.012, 0.014, 0.017) + vec3<f32>(glow * 0.7, glow * 0.8, glow), 1.0);
    }

    var col = terrain(p, px);

    // Placement grid (setup mode).
    let ga = g.params.x;
    if (ga > 0.001) {
        let spacing = 16.0;
        let gd = abs(fract(p / spacing - 0.5) - 0.5) * spacing / px;
        let line = 1.0 - smoothstep(0.0, 1.2, min(gd.x, gd.y));
        col = mix(col, col * 1.6 + vec3<f32>(0.01), line * ga);
    }

    // Persistent decals: blood, corpses, scorch.
    let dc = textureSampleLevel(decal_tex, lin_samp, p / ms, 0.0);
    col = col * (1.0 - dc.a) + dc.rgb;

    let cellp = p / g.cell;
    let ci = vec2<i32>(floor(cellp));
    let t = tile_at(ci);

    if (t == 0u || t == 3u) {
        // Long soft shadows from walls, short ones from sandbags; light from top-left.
        let L = vec2<f32>(0.6, 0.8);
        var sh = 0.0;
        for (var k = 1; k <= 6; k = k + 1) {
            let dist = f32(k) * 0.42;
            let tt = tile_world(p - L * dist);
            if (tt == 1u) {
                sh = max(sh, 1.0 - f32(k - 1) * 0.13);
            } else if (tt == 2u && k <= 3) {
                sh = max(sh, 0.75 - f32(k - 1) * 0.22);
            }
        }
        var ao = 0.0;
        let o = 0.55;
        let tl = tile_world(p + vec2<f32>(-o, 0.0));
        let tr = tile_world(p + vec2<f32>(o, 0.0));
        let tu = tile_world(p + vec2<f32>(0.0, -o));
        let td = tile_world(p + vec2<f32>(0.0, o));
        if (tl == 1u || tl == 2u) { ao = ao + 0.25; }
        if (tr == 1u || tr == 2u) { ao = ao + 0.25; }
        if (tu == 1u || tu == 2u) { ao = ao + 0.25; }
        if (td == 1u || td == 2u) { ao = ao + 0.25; }
        col = col * (1.0 - sh * 0.5) * (1.0 - ao * 0.3);
        if (t == 3u) {
            col = wire_overlay(p, col, px);
        }
    } else {
        col = wall_top(p, ci, t, fract(cellp), px);
    }

    return vec4<f32>(col, 1.0);
}
