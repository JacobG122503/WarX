// Terrain and defenses (walls, sandbags, wire), and the persistent decals.
//
// Terrain and defenses rarely change, so `fs_terrain` draws them into a
// screen-sized cache that wraps around: moving the camera only draws the
// strips that came into view. `fs_ground` puts cache and decals together.

@group(1) @binding(0) var decal_tex: texture_2d<f32>;
@group(1) @binding(1) var lin_samp: sampler;
@group(1) @binding(2) var wall_tex: texture_2d<f32>;
@group(1) @binding(3) var cache_tex: texture_2d<f32>;

// The land beyond the battlefield (terrain::Scenery): drawn from the same
// formulas the battlefield was made with, on past the edge of the map.
struct Land {
    // Battlefield corners.
    arena: vec4<f32>,
    // Forest cut, how wooded, forests at all, how many lakes.
    forest: vec4<f32>,
    // Forest seed, pond seed, rivers.
    seeds: vec4<u32>,
    // Three per river: (o, d), (wide, wander, phase 0, phase 1), (phase 2, phase 3).
    rivers: array<vec4<f32>, 48>,
};
@group(1) @binding(4) var<uniform> land: Land;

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

struct TerrainOut {
    @builtin(position) pos: vec4<f32>,
    // Pixel on the screen this part of the cache stands for.
    @location(0) screen: vec2<f32>,
};

// One instance per side of the cache's wrap-around: bit 0 across, bit 1 down.
@vertex
fn vs_terrain(@builtin(vertex_index) vi: u32, @builtin(instance_index) part: u32) -> TerrainOut {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    let wrap = vec2<f32>(f32(part & 1u), f32(part >> 1u));
    var o: TerrainOut;
    o.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    o.screen = (uv + wrap) * g.viewport - g.params.zw;
    return o;
}

fn tile_at(c: vec2<i32>) -> u32 {
    let w = i32(g.params.y);
    if (c.x < 0 || c.y < 0 || c.x >= w || c.y >= w) {
        return 0u;
    }
    return u32(textureLoad(wall_tex, c, 0).r * 255.0 + 0.5);
}

// ---- the same noise as terrain.rs, bit for bit

fn lhash(x: i32, y: i32, seed: u32) -> f32 {
    var h = (bitcast<u32>(x) * 0x8DA6B343u) ^ (bitcast<u32>(y) * 0xD8163841u) ^ (seed * 0xCB1AB31Fu);
    h = h ^ (h >> 13u);
    h = h * 0x5BD1E995u;
    h = h ^ (h >> 15u);
    return f32(h & 0xFFFFFFu) / f32(0xFFFFFFu);
}

fn lnoise(p: vec2<f32>, seed: u32) -> f32 {
    let i = floor(p);
    let f = p - i;
    let x = i32(i.x);
    let y = i32(i.y);
    let u = f * f * (3.0 - 2.0 * f);
    let top = mix(lhash(x, y, seed), lhash(x + 1, y, seed), u.x);
    let bottom = mix(lhash(x, y + 1, seed), lhash(x + 1, y + 1, seed), u.x);
    return mix(top, bottom, u.y);
}

fn lfbm(p: vec2<f32>, seed: u32) -> f32 {
    var sum = 0.0;
    var amp = 1.0;
    var q = p;
    var total = 0.0;
    for (var k = 0u; k < 4u; k = k + 1u) {
        sum = sum + lnoise(q, seed + k * 7919u) * amp;
        total = total + amp;
        amp = amp * 0.5;
        q = q * 2.03;
    }
    return sum / total;
}

// How far `p` is outside the battlefield, m.
fn beyond(p: vec2<f32>) -> f32 {
    return length(max(max(land.arena.xy - p, p - land.arena.zw), vec2<f32>(0.0)));
}

// River k: is `p` in it? (terrain::Course::wets)
fn river_wets(p: vec2<f32>, k: u32) -> bool {
    let a = land.rivers[k * 3u];
    let b = land.rivers[k * 3u + 1u];
    let c = land.rivers[k * 3u + 2u];
    let d = a.zw;
    let r = p - a.xy;
    let side = dot(r, vec2<f32>(-d.y, d.x));
    // Bends swing at most 51 m times its wander either way.
    if (abs(side) > 51.0 * b.y + b.x) {
        return false;
    }
    let s = dot(r, d);
    let tau = 6.2831853;
    let f = vec3<f32>(tau / 700.0, tau / 260.0, tau / 110.0);
    let arg = s * f + vec3<f32>(b.z, b.w, c.x);
    let h = vec3<f32>(35.0, 12.0, 4.0);
    let m = dot(h, sin(arg)) * b.y;
    let slope = dot(h * f, cos(arg)) * b.y;
    let width = b.x * (0.85 + 0.2 * sin(s * tau / 400.0 + c.y));
    return abs(side - m) / sqrt(1.0 + slope * slope) < width * 0.5;
}

// Worked out once a pixel: woodiness and pond depth (above 0.5) there.
var<private> here_wood: f32;
var<private> here_pond: f32;

fn pond_at(p: vec2<f32>) -> f32 {
    if (land.forest.w < 0.5) {
        return 0.0;
    }
    let near = max(1.0 - beyond(p) / 150.0, 0.0);
    let cut = 0.74 - min(land.forest.w, 12.0) * 0.008 + near * 0.4;
    return 0.5 + (lfbm(p * 0.0035, land.seeds.y) - cut) * 12.0;
}

// What's in cell `c` out beyond the battlefield (terrain::scenery_cell).
fn scenery_cell(c: vec2<i32>) -> u32 {
    let p = (vec2<f32>(c) + 0.5) * g.cell;
    for (var k = 0u; k < land.seeds.z; k = k + 1u) {
        if (river_wets(p, k)) {
            return 5u;
        }
    }
    if (land.forest.z > 0.5 && here_pond < 0.4) {
        let roll = lhash(c.x, c.y, land.seeds.x ^ 0x51u);
        let thick = clamp((here_wood - land.forest.x) * 14.0 + 0.35, 0.0, 1.0);
        if (roll < thick * 0.3 || roll < 0.004 * land.forest.y) {
            return 6u;
        }
    }
    return 0u;
}

// What the ground looks like in cell `c`: the battlefield's own tiles, and
// the scenery everywhere else.
fn look(c: vec2<i32>) -> u32 {
    let w = i32(g.params.y);
    if (c.x >= 0 && c.y >= 0 && c.x < w && c.y < w) {
        let t = u32(textureLoad(wall_tex, c, 0).r * 255.0 + 0.5);
        if (t != 10u) {
            return t;
        }
    }
    return scenery_cell(c);
}

fn tile_world(p: vec2<f32>) -> u32 {
    return tile_at(vec2<i32>(floor(p / g.cell)));
}

fn hash23(p: vec2<f32>) -> vec3<f32> {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * vec3<f32>(0.1031, 0.1030, 0.0973));
    p3 = p3 + dot(p3, p3.yxz + 33.33);
    return fract((p3.xxy + p3.yzz) * p3.zyx);
}

// Nearest scattered feature point: (distance in cell units, random id 0..1,
// offset from the feature to this pixel).
fn voronoi(p: vec2<f32>) -> vec4<f32> {
    let i = floor(p);
    let f = fract(p);
    var best = 64.0;
    var id = 0.0;
    var off = vec2<f32>(0.0);
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let o = vec2<f32>(f32(x), f32(y));
            let h = hash23(i + o);
            let dv = f - (o + 0.1 + h.xy * 0.8);
            let d = dot(dv, dv);
            if (d < best) {
                best = d;
                id = h.z;
                off = dv;
            }
        }
    }
    return vec4<f32>(sqrt(best), id, off);
}

// Irregular blob around a feature: radius r wobbles with angle. `spikes`
// lobes, `sharp` > 1 makes them pointy (grass tufts), ~1 lumpy (stones).
fn shape(v: vec4<f32>, r: f32, spikes: f32, amp: f32, sharp: f32, aa: f32) -> f32 {
    let a = atan2(v.w, v.z);
    let w = pow(abs(cos(a * spikes * 0.5 + v.y * 37.0)), sharp);
    let rr = r * (1.0 - amp + amp * w);
    return 1.0 - smoothstep(rr - aa, rr + aa, v.x);
}

fn terrain(p: vec2<f32>, px: f32) -> vec3<f32> {
    // Broad, low-contrast color variation across the field.
    let n1 = vnoise(rot2(p, 0.5) * 0.011) * 0.65 + vnoise(rot2(p, 1.9) * 0.023) * 0.35;
    let n2 = vnoise(rot2(p, 1.1) * 0.043 + vec2<f32>(17.0, 3.0));
    let n3 = vnoise(rot2(p, 2.3) * 0.19 + vec2<f32>(3.0, 41.0));
    let f4 = 1.0 - smoothstep(0.25, 0.8, px * 0.9 * 4.0);
    var n4 = 0.5;
    if (f4 > 0.0) {
        n4 = vnoise(rot2(p, 0.8) * 0.9 + vec2<f32>(9.0, 5.0));
    }

    let grass_dark = vec3<f32>(0.072, 0.092, 0.046);
    let grass_light = vec3<f32>(0.094, 0.114, 0.056);
    let dry = vec3<f32>(0.120, 0.116, 0.066);
    let dirt = vec3<f32>(0.112, 0.094, 0.068);

    let m = n1 * 0.6 + n2 * 0.4;
    var col = mix(grass_dark, grass_light, smoothstep(0.2, 0.8, m));
    col = mix(col, dry, smoothstep(0.5, 0.9, n2 * 0.7 + n3 * 0.3) * 0.45);
    col = col * (1.0 + (n4 - 0.5) * 0.16 * f4);

    // Dirt patches with a defined (but anti-aliased) edge.
    let dm = n1 * 0.55 + n2 * 0.30 + (n3 - 0.5) * 0.3 + 0.08;
    let dw = max(fwidth(dm) * 1.2, 0.03);
    let dirt_mask = smoothstep(0.72 - dw, 0.72 + dw, dm);
    let worn = smoothstep(0.62, 0.72, dm) * (1.0 - dirt_mask);
    col = mix(col, mix(col, dirt, 0.4), worn);
    col = mix(col, dirt, dirt_mask * 0.8);
    let grass = 1.0 - dirt_mask * 0.85;

    // ---- small crisp details: these give the ground a readable scale.
    // Grass tufts, ~1.1 m apart: spiky clumps, darker at the root.
    let s1 = 1.1;
    let fade1 = smoothstep(2.5, 6.0, s1 / px);
    if (fade1 > 0.0) {
        let v = voronoi(rot2(p, 0.7) / s1);
        if (v.y > 0.3) {
            let r = 0.24 + 0.18 * fract(v.y * 5.7);
            let aa = px / s1 * 1.2;
            let mask = shape(v, r, 7.0, 0.65, 3.0, aa);
            let lightish = fract(v.y * 11.3) > 0.5;
            var tint = vec3<f32>(0.80, 0.82, 0.76);
            if (lightish) {
                tint = vec3<f32>(1.22, 1.24, 1.05);
            }
            let root = mix(0.8, 1.0, smoothstep(0.0, r, v.x));
            col = col * mix(vec3<f32>(1.0), tint * root, mask * fade1 * grass * (1.0 - worn * 0.5));
        }
    }
    // Small tufts and straw flecks, ~0.5 m.
    let s2 = 0.5;
    let fade2 = smoothstep(3.0, 7.0, s2 / px);
    if (fade2 > 0.0) {
        let v = voronoi(rot2(p, 2.1) / s2 + vec2<f32>(11.0, 4.0));
        let aa = px / s2 * 1.2;
        if (v.y > 0.55) {
            let mask = shape(v, 0.3, 5.0, 0.7, 3.0, aa);
            col = col * mix(1.0, mix(0.82, 1.15, fract(v.y * 3.3)), mask * fade2 * grass);
        } else if (v.y < 0.06) {
            let fleck = shape(v, 0.22, 2.0, 0.8, 2.0, aa) * fade2 * grass;
            col = mix(col, vec3<f32>(0.15, 0.14, 0.078), fleck * 0.7);
        }
    }
    // Stones in the dirt, ~0.9 m: sparse, lumpy, a little lighter than the soil.
    let s3 = 0.9;
    let fade3 = smoothstep(2.5, 6.0, s3 / px);
    if (fade3 > 0.0 && dirt_mask > 0.0) {
        let q = p / s3 + vec2<f32>(5.0, 23.0);
        let v = voronoi(q);
        if (v.y > 0.72) {
            let r = 0.1 + 0.14 * fract(v.y * 7.3);
            let aa = px / s3 * 1.2;
            let body = shape(v, r, 3.0, 0.3, 1.0, aa);
            // Shadow: the same stone nudged toward the bottom-right.
            let vs = vec4<f32>(length(v.zw - vec2<f32>(0.05, 0.07)), v.y, v.zw - vec2<f32>(0.05, 0.07));
            let shadow = shape(vs, r, 3.0, 0.3, 1.0, aa) * (1.0 - body);
            let k = fade3 * dirt_mask;
            col = col * (1.0 - shadow * 0.4 * k);
            let stone = dirt * mix(1.15, 1.45, fract(v.y * 13.1));
            let lit = 1.08 - smoothstep(-r, r, v.z + v.w) * 0.25;
            col = mix(col, stone * lit, body * k);
        }
    }
    // Dirt grain.
    let f5 = (1.0 - smoothstep(0.25, 0.8, px * 3.1 * 4.0)) * dirt_mask;
    if (f5 > 0.0) {
        let n5 = vnoise(rot2(p, 2.9) * 3.1 + vec2<f32>(1.0, 77.0));
        col = col * (1.0 + (n5 - 0.5) * 0.2 * f5);
    }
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
    } else if (t == 4u) {
        // Half wall: poured concrete blocks with a lighter cap and seams.
        let fine = 1.0 - smoothstep(0.1, 0.4, px * 4.0);
        let n = vnoise(p * 2.3) * 0.5 + vnoise(p * 7.0) * 0.5 * fine;
        let block = hash21(vec2<f32>(ci) + vec2<f32>(3.0, 1.0)) * 0.05;
        c = vec3<f32>(0.36, 0.355, 0.335) * (0.86 + n * 0.16 + block);
        // Rebar-free formwork seams every 2 m along both axes.
        let sx = abs(fract(p.x * 0.5) - 0.5);
        let sy = abs(fract(p.y * 0.5) - 0.5);
        let seam = (1.0 - smoothstep(0.0, 0.03, 0.5 - max(sx, sy))) * fine;
        c = c * (1.0 - seam * 0.25);
        c = c + vec3<f32>(e.x * 0.12);
        c = c * (1.0 - e.y * 0.40);
        let crack_n = abs(vnoise(p * 2.2 + vec2<f32>(7.0, 2.0)) - 0.5);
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

// ---- the lay of the land: water, fords, bridges, trees, the edge.

fn is_bridge(t: u32) -> bool {
    return t == 7u || t == 8u;
}

// 1 where cell `c` is part of `what`: 0 wet ground (water, fords, under
// bridges), 1 fords, 2 off limits.
fn part_of(c: vec2<i32>, what: u32) -> f32 {
    if (what == 0u) {
        let t = look(c);
        return select(0.0, 1.0, t == 5u || t == 9u || is_bridge(t));
    }
    // Fords are only ever on the battlefield.
    return select(0.0, 1.0, tile_at(c) == 9u);
}

// How much of `what` is here (0 wet ground, 1 fords), blended between cell
// middles so outlines run smooth instead of along the grid.
fn field(p: vec2<f32>, what: u32) -> f32 {
    let q = p / g.cell - 0.5;
    let i = vec2<i32>(floor(q));
    let f = fract(q);
    let s = f * f * (3.0 - 2.0 * f);
    let a = part_of(i, what);
    let b = part_of(i + vec2<i32>(1, 0), what);
    let c = part_of(i + vec2<i32>(0, 1), what);
    let d = part_of(i + vec2<i32>(1, 1), what);
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}

fn water(p: vec2<f32>, col: vec3<f32>, px: f32) -> vec4<f32> {
    let wob = (vnoise(p * 0.45) - 0.5) * 0.3 + (vnoise(p * 1.3 + vec2<f32>(7.0, 1.0)) - 0.5) * 0.12;
    // Ponds out in the scenery have their own smooth shores.
    let w = max(field(p, 0u) + wob, here_pond + wob * 0.5);
    let aa = max(fwidth(w) * 0.8, 0.01);
    let wet = smoothstep(0.5 - aa, 0.5 + aa, w);
    // Damp, darker earth along the bank.
    let bank = smoothstep(0.2, 0.5, w) * (1.0 - wet);
    var c = col * (1.0 - bank * 0.35);
    if (wet <= 0.0) {
        return vec4<f32>(c, 1.0 - bank * 0.3);
    }
    let deep = smoothstep(0.55, 1.15, w);
    let shallow = field(p, 1u);
    var wc = mix(vec3<f32>(0.040, 0.078, 0.090), vec3<f32>(0.016, 0.040, 0.066), deep);
    // Fords: shallow enough to see the stones.
    let stones = vnoise(p * 2.6) * 0.6 + vnoise(p * 7.0) * 0.4;
    wc = mix(wc, vec3<f32>(0.070, 0.092, 0.088) * (0.8 + stones * 0.4), shallow * 0.75);
    // Slow ripples and glints, fading out when zoomed far away.
    let fine = 1.0 - smoothstep(0.08, 0.35, px);
    let r = vnoise(rot2(p, 0.4) * vec2<f32>(0.35, 1.6)) * 0.6 + vnoise(rot2(p, 0.4) * vec2<f32>(1.1, 4.5)) * 0.4;
    wc = wc * (0.9 + r * 0.22 * fine);
    let glint = smoothstep(0.78, 0.9, r) * fine * (1.0 - shallow);
    wc = wc + vec3<f32>(0.020, 0.030, 0.034) * glint;
    // Foam at the edge.
    let foam = (1.0 - smoothstep(0.0, 0.18, w - 0.5)) * wet;
    wc = mix(wc, vec3<f32>(0.11, 0.13, 0.13), foam * 0.35);
    c = mix(c, wc, wet);
    return vec4<f32>(c, (1.0 - wet) + shallow * wet * 0.5);
}

// Plank deck with rails along the open sides.
fn bridge(p: vec2<f32>, ci: vec2<i32>, t: u32, px: f32) -> vec3<f32> {
    let along_x = t == 7u;
    let f = fract(p / g.cell);
    // Planks run across the way traffic goes.
    let a = select(p.y, p.x, along_x);
    let b = select(f.x, f.y, along_x);
    let fine = 1.0 - smoothstep(0.08, 0.3, px);
    let plank = floor(a * 2.6);
    let seam = (1.0 - smoothstep(0.03, 0.09, abs(fract(a * 2.6) - 0.5) * 2.0 - 0.86)) ;
    var c = vec3<f32>(0.160, 0.118, 0.072) * (0.86 + hash21(vec2<f32>(plank, 3.0)) * 0.22);
    c = c * (0.92 + vnoise(vec2<f32>(a * 2.6, (b + f32(select(ci.x, ci.y, along_x))) * 9.0)) * 0.16);
    c = c * (1.0 - (1.0 - seam) * 0.35 * fine);
    // Rails where the deck ends.
    var side_a = vec2<i32>(0, -1);
    var side_b = vec2<i32>(0, 1);
    if (!along_x) {
        side_a = vec2<i32>(-1, 0);
        side_b = vec2<i32>(1, 0);
    }
    let rail_w = 0.16;
    var rail = 0.0;
    if (tile_at(ci + side_a) != t) {
        rail = max(rail, 1.0 - smoothstep(rail_w, rail_w + 0.05, b));
    }
    if (tile_at(ci + side_b) != t) {
        rail = max(rail, 1.0 - smoothstep(rail_w, rail_w + 0.05, 1.0 - b));
    }
    c = mix(c, vec3<f32>(0.215, 0.165, 0.100) * 1.1, rail);
    return c;
}

struct Crowns {
    col: vec3<f32>,
    // How much crown covers this point, and how much shadow lies on the ground.
    cover: f32,
    shade: f32,
};

// Tree crowns over the ground: the cells around `ci` that hold a tree.
fn canopy(p: vec2<f32>, ci: vec2<i32>, px: f32) -> Crowns {
    var best = 0.0;
    var col = vec3<f32>(0.0);
    var shade = 0.0;
    let L = vec2<f32>(0.6, 0.8);
    let aa = px * 1.5;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let c = ci + vec2<i32>(x, y);
            if (look(c) != 6u) {
                continue;
            }
            let h = hash23(vec2<f32>(c) * 1.37);
            let mid = (vec2<f32>(c) + 0.5 + (h.xy - 0.5) * 0.5) * g.cell;
            let r = g.cell * (0.62 + h.z * 0.22);
            let d = p - mid;
            // Shadow cast down-right onto whatever's under it.
            let ds = length(d - L * 0.9);
            shade = max(shade, (1.0 - smoothstep(r * 0.8, r * 1.15, ds)) * 0.55);
            let ang = atan2(d.y, d.x);
            let lobes = 1.0 + 0.10 * sin(ang * 7.0 + h.x * 20.0) + 0.06 * sin(ang * 13.0 + h.y * 30.0);
            let k = 1.0 - smoothstep(r * lobes - aa, r * lobes + aa, length(d));
            if (k > 0.0) {
                // Lit from the top-left, darker at the rim.
                let lit = 1.0 - dot(d / r, L) * 0.35 - smoothstep(0.4, 1.0, length(d) / r) * 0.25;
                let leaves = vnoise(p * 3.1 + h.xy * 50.0) * 0.6 + vnoise(p * 8.0) * 0.4 * (1.0 - smoothstep(0.05, 0.2, px));
                var tc = mix(vec3<f32>(0.030, 0.058, 0.026), vec3<f32>(0.052, 0.088, 0.036), h.z);
                tc = tc * lit * (0.82 + leaves * 0.36);
                // Later crowns sit on earlier ones.
                col = mix(col, tc, k);
                best = max(best, k);
            }
        }
    }
    return Crowns(col, best, shade);
}

// Color without decals, and how brightly decals lie on it: 0 where they can't
// (wall tops, off the map).
@fragment
fn fs_terrain(in: TerrainOut) -> @location(0) vec4<f32> {
    let p = (in.screen - g.viewport * 0.5) / g.zoom + g.center;
    let px = 1.0 / g.zoom;
    let ms = g.map_size;
    let off_map = p.x < 0.0 || p.y < 0.0 || p.x > ms || p.y > ms;
    // The scenery's woods and ponds, near enough the battlefield's edge for them to show.
    let out = beyond(p);
    here_wood = 0.0;
    here_pond = 0.0;
    if (out > 0.0 || any(p - land.arena.xy < vec2<f32>(8.0)) || any(land.arena.zw - p < vec2<f32>(8.0))) {
        if (land.forest.z > 0.5) {
            here_wood = lfbm(p * 0.011, land.seeds.x) + (lfbm(p * 0.05, land.seeds.x ^ 99u) - 0.5) * 0.12;
        }
        here_pond = pond_at(p);
    }
    let res = terrain_at(p, px);
    // Off the battlefield: the same land, a little dimmer.
    let dim = smoothstep(0.0, 10.0, out);
    let gray = dot(res.rgb, vec3<f32>(0.33));
    let c = mix(res.rgb, mix(res.rgb, vec3<f32>(gray), 0.25) * 0.68, dim);
    return vec4<f32>(c, select(res.a * (1.0 - dim), 0.0, off_map));
}

fn terrain_at(p: vec2<f32>, px: f32) -> vec4<f32> {
    var col = terrain(p, px);

    // Placement grid (setup mode).
    let ga = g.params.x;
    if (ga > 0.001) {
        let spacing = 16.0;
        let gd = abs(fract(p / spacing - 0.5) - 0.5) * spacing / px;
        let line = 1.0 - smoothstep(0.0, 1.2, min(gd.x, gd.y));
        col = mix(col, col * 1.6 + vec3<f32>(0.01), line * ga);
    }

    var lit = 0.0;
    let cellp = p / g.cell;
    let ci = vec2<i32>(floor(cellp));
    let t = look(ci);

    if (is_bridge(t)) {
        col = bridge(p, ci, t, px);
        return vec4<f32>(col, 1.0);
    }
    if (t == 0u || t == 3u || t == 5u || t == 6u || t == 9u) {
        let w = water(p, col, px);
        col = w.rgb;
        let wet_lit = w.a;
        let tree = canopy(p, ci, px);
        let crown = tree.cover;
        let tree_shade = tree.shade;
        // Long soft shadows from walls, short ones from sandbags; light from top-left.
        let L = vec2<f32>(0.6, 0.8);
        var sh = 0.0;
        for (var k = 1; k <= 6; k = k + 1) {
            let dist = f32(k) * 0.42;
            let tt = tile_world(p - L * dist);
            if (tt == 1u) {
                sh = max(sh, 1.0 - f32(k - 1) * 0.13);
            } else if (tt == 4u && k <= 4) {
                sh = max(sh, 0.85 - f32(k - 1) * 0.2);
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
        if (tl == 1u || tl == 2u || tl == 4u) { ao = ao + 0.25; }
        if (tr == 1u || tr == 2u || tr == 4u) { ao = ao + 0.25; }
        if (tu == 1u || tu == 2u || tu == 4u) { ao = ao + 0.25; }
        if (td == 1u || td == 2u || td == 4u) { ao = ao + 0.25; }
        lit = (1.0 - sh * 0.5) * (1.0 - ao * 0.3);
        col = col * lit * (1.0 - tree_shade);
        if (t == 3u) {
            col = wire_overlay(p, col, px);
        }
        col = mix(col, tree.col, crown);
        lit = lit * wet_lit * (1.0 - crown);
    } else {
        col = wall_top(p, ci, t, fract(cellp), px);
    }

    return vec4<f32>(col, lit);
}

@fragment
fn fs_ground(in: FsOut) -> @location(0) vec4<f32> {
    let size = vec2<i32>(g.viewport);
    var c = vec2<i32>(in.pos.xy) + vec2<i32>(g.params.zw);
    c = select(c, c - size, c >= size);
    let base = textureLoad(cache_tex, c, 0);
    if (base.a <= 0.0) {
        return vec4<f32>(base.rgb, 1.0);
    }
    // Persistent decals: blood, corpses, scorch.
    let p = (in.pos.xy - g.viewport * 0.5) / g.zoom + g.center;
    let dc = textureSampleLevel(decal_tex, lin_samp, p / g.map_size, 0.0);
    return vec4<f32>(base.rgb * (1.0 - dc.a) + dc.rgb * base.a, 1.0);
}
