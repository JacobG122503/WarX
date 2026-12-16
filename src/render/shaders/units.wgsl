// Instanced soldiers drawn procedurally with signed distance fields.

struct UIn {
    @location(0) pos: vec2<f32>,
    @location(1) dir: vec2<f32>,
    @location(2) radius: f32,
    @location(3) hp: f32,
    @location(4) team: u32,
    @location(5) kind_flags: u32,
    @location(6) flash: f32,
    @location(7) hit: f32,
};

struct UOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) q: vec2<f32>,
    @location(1) dir: vec2<f32>,
    @location(2) @interpolate(flat) team: u32,
    @location(3) @interpolate(flat) kind_flags: u32,
    // hp, flash, hit, radius in px
    @location(4) misc: vec4<f32>,
};

const EXT: f32 = 2.6;
const MIN_PX: f32 = 1.15;
// Troops smaller than this are drawn as plain dots, on smaller squares.
const DOT_PX: f32 = 3.0;
const DOT_EXT: f32 = 1.65;
// An exclamation mark over a troop's head.
const MARK: u32 = 200u;
// Flags stay big enough to spot from any distance.
const FLAG: u32 = 16u;
// A land mine on the ground.
const MINE: u32 = 201u;
const CARRIER: u32 = 22u;
const GENERAL: u32 = 23u;
const RAILGUNNER: u32 = 24u;
const SUPER_RAILGUNNER: u32 = 11u;

// Five-pointed star pointing along +y, outer radius `r` (iq).
fn sd_star5(p_in: vec2<f32>, r: f32, rf: f32) -> f32 {
    let k1 = vec2<f32>(0.809016994375, -0.587785252292);
    let k2 = vec2<f32>(-k1.x, k1.y);
    var p = vec2<f32>(abs(p_in.x), p_in.y);
    p -= 2.0 * max(dot(k1, p), 0.0) * k1;
    p -= 2.0 * max(dot(k2, p), 0.0) * k2;
    p.x = abs(p.x);
    p.y -= r;
    let ba = rf * vec2<f32>(-k1.y, k1.x) - vec2<f32>(0.0, 1.0);
    let h = clamp(dot(p, ba) / dot(ba, ba), 0.0, r);
    return length(p - ba * h) * sign(p.y * ba.x - p.x * ba.y);
}

fn is_truck(kind: u32) -> bool {
    return kind == 19u || kind == 20u || kind == CARRIER;
}

// Which way a truck or tank itself points; `dir` is its gun.
fn hull_dir(kind_flags: u32) -> vec2<f32> {
    let a = f32(kind_flags >> 16u) * (6.2831853 / 65536.0);
    return vec2<f32>(cos(a), sin(a));
}

// Vehicles, nests, barracks and flags keep their shape at any size.
fn plain_dot(kind_flags: u32) -> bool {
    let kind = kind_flags & 255u;
    let special = kind == FLAG || kind == 5u || kind == 7u || kind == 8u || kind == 13u || is_truck(kind);
    return !special && ((kind_flags >> 8u) & 192u) == 0u;
}

@vertex
fn vs_unit(@builtin(vertex_index) vi: u32, inst: UIn) -> UOut {
    return unit_quad(vi, inst);
}

@vertex
fn vs_shadow(@builtin(vertex_index) vi: u32, inst: UIn) -> UOut {
    var o = unit_quad(vi, inst);
    let kind = inst.kind_flags & 255u;
    let ghost = ((inst.kind_flags >> 8u) & 128u) != 0u;
    // Nothing to see: shadows fade out on small troops (barracks keep theirs).
    if (ghost || kind == MARK || kind == MINE || (o.misc.w <= 2.5 && kind != 13u)) {
        o.clip = vec4<f32>(2.0, 2.0, 0.0, 1.0);
    }
    return o;
}

fn unit_quad(vi: u32, inst: UIn) -> UOut {
    let c = quad_corner(vi);
    let mark = (inst.kind_flags & 255u) == MARK;
    // Marks carry their smallest on-screen size in hp and the radius of the
    // troop underneath in hit, and float just above it.
    let rpx = max(inst.radius * g.zoom, select(select(MIN_PX, 5.0, (inst.kind_flags & 255u) == FLAG), inst.hp, mark));
    let rr = rpx / g.zoom;
    var o: UOut;
    let lift = select(0.0, max(inst.hit, MIN_PX / g.zoom) + 1.9 * rr, mark);
    // Far away troops are plain dots (see fs_unit).
    let ext = select(EXT, DOT_EXT, !mark && rpx < DOT_PX && plain_dot(inst.kind_flags));
    o.clip = world_to_clip(inst.pos - vec2<f32>(0.0, lift) + c * ext * rr);
    o.q = c * ext;
    o.dir = inst.dir;
    o.team = inst.team;
    o.kind_flags = inst.kind_flags;
    o.misc = vec4<f32>(inst.hp, inst.flash, inst.hit, rpx);
    return o;
}

@fragment
fn fs_shadow(in: UOut) -> @location(0) vec4<f32> {
    if (((in.kind_flags >> 8u) & 128u) != 0u || (in.kind_flags & 255u) == MARK || (in.kind_flags & 255u) == MINE) {
        return vec4<f32>(0.0);
    }
    let rpx = in.misc.w;
    if ((in.kind_flags & 255u) == 13u) {
        // Barracks: a long boxy shadow cast down-right.
        let fwd = in.dir;
        let rt = vec2<f32>(-fwd.y, fwd.x);
        let sq = in.q - vec2<f32>(0.22, 0.3);
        let f = vec2<f32>(dot(sq, fwd), dot(sq, rt));
        let d = sd_box(f, vec2<f32>(0.8, 0.98));
        return vec4<f32>(0.0, 0.0, 0.0, (1.0 - smoothstep(-0.05, 0.25, d)) * 0.45);
    }
    if (is_truck(in.kind_flags & 255u)) {
        let fwd = hull_dir(in.kind_flags);
        let sq = in.q - vec2<f32>(0.2, 0.28);
        let f = vec2<f32>(dot(sq, fwd), dot(sq, vec2<f32>(-fwd.y, fwd.x)));
        let half = select(vec2<f32>(1.42, 0.62), vec2<f32>(1.66, 0.72), (in.kind_flags & 255u) == CARRIER);
        let d = sd_box(f, half);
        return vec4<f32>(0.0, 0.0, 0.0, (1.0 - smoothstep(-0.1, 0.25, d)) * 0.42 * smoothstep(2.5, 5.0, rpx));
    }
    let d = length(in.q - vec2<f32>(0.32, 0.45));
    let a = (1.0 - smoothstep(0.5, 1.4, d)) * 0.42 * smoothstep(2.5, 5.0, rpx);
    return vec4<f32>(0.0, 0.0, 0.0, a);
}

fn muzzle_glow(col: vec4<f32>, f: vec2<f32>, tip: vec2<f32>, flash: f32, size: f32) -> vec4<f32> {
    let k = clamp((flash - 0.45) * 2.0, 0.0, 1.0);
    if (k <= 0.0) {
        return col;
    }
    let d = f - tip;
    // Elongated forward flame.
    let e = d * vec2<f32>(0.7, 1.4) / size;
    let gl = exp(-dot(e, e) * 5.0) * k;
    let hot = vec3<f32>(4.5, 2.7, 0.9);
    return vec4<f32>(col.rgb + hot * gl, max(col.a, min(gl, 1.0)));
}

@fragment
fn fs_unit(in: UOut) -> @location(0) vec4<f32> {
    let rpx = in.misc.w;
    let hp = in.misc.x;
    let flash = in.misc.y;
    let hit = in.misc.z;
    let kind = in.kind_flags & 255u;
    let flags = in.kind_flags >> 8u;
    let aa = 1.4 / rpx;
    let q = in.q;
    let team = g.team[in.team].rgb;
    let body_d = length(q) - 1.0;

    if (kind == MARK) {
        if (rpx < 1.6) {
            return vec4<f32>(0.0);
        }
        if ((flags & 1u) != 0u) {
            // Running: a white flag on a short pole, flapping.
            let p = in.q;
            let pole = sd_box(p - vec2<f32>(-0.55, 0.1), vec2<f32>(0.09, 1.3));
            let wave = 0.12 * sin(p.x * 4.0 + g.time * 9.0);
            let cloth = sd_box(p - vec2<f32>(0.25, -0.65 + wave), vec2<f32>(0.75, 0.5)) - 0.04;
            let d = min(pole, cloth);
            var m = vec4<f32>(0.0);
            m = over(m, vec3<f32>(0.02, 0.015, 0.01), cov(d - 0.22, aa));
            m = over(m, vec3<f32>(0.35, 0.3, 0.25), cov(pole, aa));
            m = over(m, mix(vec3<f32>(1.0), team, 0.1), cov(cloth, aa));
            return m;
        }
        // Pops in a little oversized, fades at the end.
        let p = in.q / (1.0 + 0.45 * smoothstep(0.8, 1.0, flash) * (1.0 - smoothstep(0.98, 1.0, flash)));
        let w = mix(0.2, 0.36, clamp((0.6 - p.y) / 2.2, 0.0, 1.0));
        let bar = sd_box(p - vec2<f32>(0.0, -0.5), vec2<f32>(w, 1.05)) - 0.08;
        let dot_ = length(p - vec2<f32>(0.0, 1.25)) - 0.36;
        let d = min(bar, dot_);
        let fade = smoothstep(0.0, 0.35, flash);
        var m = vec4<f32>(0.0);
        m = over(m, vec3<f32>(0.02, 0.015, 0.01), cov(d - 0.26, aa));
        m = over(m, mix(team, vec3<f32>(1.0), 0.12), cov(d, aa));
        return m * fade;
    }

    if (kind == MINE) {
        // Squat disc with a pressure plate in its team's color, studs around it.
        let d = length(q) - 1.0;
        var m = vec4<f32>(0.0);
        m = over(m, vec3<f32>(0.0), cov(length(q - vec2<f32>(0.18, 0.24)) - 1.0, aa) * 0.4);
        let lit = 0.85 + 0.3 * clamp(dot(q, normalize(vec2<f32>(-0.6, -0.8))), -1.0, 1.0);
        m = over(m, vec3<f32>(0.075, 0.08, 0.065) * lit, cov(d, aa));
        m = over(m, vec3<f32>(0.03, 0.032, 0.028), cov(abs(d + 0.08) - 0.05, aa));
        if (rpx > 4.0) {
            for (var k = 0; k < 6; k = k + 1) {
                let a = f32(k) * 1.0471976;
                m = over(m, vec3<f32>(0.16, 0.165, 0.15), cov(length(q - vec2<f32>(cos(a), sin(a)) * 0.68) - 0.1, aa));
            }
        }
        m = over(m, team * 0.8 * lit, cov(length(q) - 0.4, aa));
        return m;
    }

    if (kind == FLAG) {
        // The bar sits under the base, clear of the cloth.
        return health_bar(draw_flag(in.q, team, flash, hit, aa), in.q - vec2<f32>(0.0, 3.5), rpx, hp, aa);
    }

    // Placement preview: faint outline where the troop will stand.
    if ((flags & 128u) != 0u) {
        let ring = abs(body_d + 0.1) - 0.1;
        let a_ring = cov(ring, aa) * 0.6 * smoothstep(2.5, 4.5, rpx);
        let a_fill = cov(body_d, aa) * mix(0.35, 0.10, smoothstep(2.5, 4.5, rpx));
        let a = max(a_ring, a_fill);
        let c = min(team * 1.3 + vec3<f32>(0.12), vec3<f32>(1.0));
        return vec4<f32>(c * a, a);
    }

    if (kind == 5u) {
        return health_bar(draw_tank(hull_dir(in.kind_flags), in.dir, q, team, flash, hit, aa), q, rpx, hp, aa);
    }
    if (kind == CARRIER) {
        let open = (flags & 4u) != 0u;
        return health_bar(draw_carrier(hull_dir(in.kind_flags), q, team, hit, aa, open), q, rpx, hp, aa);
    }
    if (is_truck(kind)) {
        return health_bar(draw_truck(hull_dir(in.kind_flags), in.dir, q, team, flash, hit, aa, kind), q, rpx, hp, aa);
    }
    if (kind == 7u || kind == 8u) {
        return health_bar(draw_nest(in.dir, q, team, flash, hit, aa, kind), q, rpx, hp, aa);
    }
    if (kind == 13u) {
        let filled = (in.kind_flags & 65536u) != 0u;
        return health_bar(draw_barracks(in.dir, q, team, flash, hit, hp, aa, filled), q, rpx, hp, aa);
    }

    // Far zoom: plain dot, bright so huge armies read as solid color masses.
    if (rpx < DOT_PX) {
        let a = cov(body_d, aa);
        let shade = 0.85 + 0.25 * clamp(-q.y, -1.0, 1.0);
        let c = mix(min(team * 1.1 * shade, vec3<f32>(0.9)), vec3<f32>(0.9), hit * 0.5);
        var o = vec4<f32>(c * a, a);
        if (kind == GENERAL) {
            // A gold rim so he stands out in the crowd.
            o = over(o, vec3<f32>(0.95, 0.72, 0.2), cov(abs(body_d + 0.12) - 0.14, aa) * a);
        }
        if (flash > 0.5 && kind != 2u) {
            let gl = exp(-dot(q, q) * 2.0) * (flash - 0.5) * 2.0;
            o = vec4<f32>(o.rgb + vec3<f32>(1.2, 0.8, 0.3) * gl, max(o.a, gl * 0.5));
        }
        return o;
    }

    let fwd = in.dir;
    let rt = vec2<f32>(-fwd.y, fwd.x);
    let f = vec2<f32>(dot(q, fwd), dot(q, rt));
    let L = normalize(vec2<f32>(-0.6, -0.8));
    let gunmetal = vec3<f32>(0.035, 0.035, 0.04);
    var col = vec4<f32>(0.0);

    // Under-body gear.
    if (kind == 3u) {
        let pack = sd_box(f - vec2<f32>(-0.72, 0.0), vec2<f32>(0.3, 0.55)) - 0.08;
        col = over(col, vec3<f32>(0.06, 0.06, 0.04), cov(pack, aa));
    } else if (kind == 17u) {
        // Zeus rides a storm cloud, flickering from within.
        let ang = atan2(q.y, q.x);
        let puff = 0.16 * sin(ang * 5.0 + g.time * 0.9) + 0.10 * sin(ang * 9.0 - g.time * 1.4);
        let n = vnoise(q * 1.8 + vec2<f32>(g.time * 0.5, -g.time * 0.3));
        let cloud = smoothstep(2.15 + puff, 1.0, length(q)) * (0.45 + 0.5 * n);
        let spark = step(0.6, hash21(vec2<f32>(floor(g.time * 9.0), 5.0)));
        let vein = abs(vnoise(q * 2.6 + vec2<f32>(floor(g.time * 9.0) * 3.7, 1.0)) - 0.5);
        let lit = spark * smoothstep(0.05, 0.0, vein) * 0.8;
        col = over(col, vec3<f32>(0.15, 0.16, 0.21) * (0.7 + 0.7 * n) + (team * 0.8 + vec3<f32>(0.6)) * lit, clamp(cloud, 0.0, 0.9));
    } else if (kind == 21u) {
        // Flamethrower: two fuel tanks on the back with a hose between.
        for (var k = -1.0; k <= 1.0; k += 2.0) {
            let tp = f - vec2<f32>(-0.78, 0.27 * k);
            let tank = length(tp) - 0.27;
            let tl = 0.8 + 0.5 * clamp(dot(tp / 0.27, L), -1.0, 1.0);
            col = over(col, vec3<f32>(0.26, 0.24, 0.12) * tl, cov(tank, aa));
            col = over(col, vec3<f32>(0.05, 0.05, 0.04), cov(length(tp) - 0.08, aa));
        }
        let hose = abs(length(f - vec2<f32>(-0.2, 0.62)) - 0.5) - 0.045;
        col = over(col, vec3<f32>(0.03, 0.03, 0.03), cov(max(hose, f.y - 0.62), aa));
    } else if (kind == RAILGUNNER) {
        // Railgunner's power pack, with a charge light.
        let pack = sd_box(f - vec2<f32>(-0.74, 0.0), vec2<f32>(0.26, 0.48)) - 0.06;
        col = over(col, vec3<f32>(0.08, 0.085, 0.095), cov(pack, aa));
        let cell = sd_box(f - vec2<f32>(-0.82, 0.0), vec2<f32>(0.05, 0.34));
        col = over(col, team * 1.6 + vec3<f32>(0.25), cov(cell, aa));
    } else if (kind == 9u) {
        // Engineer's toolbox backpack.
        let pack = sd_box(f - vec2<f32>(-0.75, 0.0), vec2<f32>(0.26, 0.5)) - 0.06;
        col = over(col, vec3<f32>(0.22, 0.10, 0.04), cov(pack, aa));
    }

    // Body.
    let shade = 0.85 + 0.3 * clamp(dot(q, L), -1.0, 1.0);
    var bc = team * shade;
    if (kind == 12u) {
        // Polished plate rather than a team-colored uniform.
        bc = vec3<f32>(0.50, 0.53, 0.58) * shade;
    } else if (kind == 17u) {
        // A white robe with folds, and a sash of the team's color.
        let fold = 0.93 + 0.07 * sin(f.y * 14.0 + f.x * 5.0);
        bc = vec3<f32>(0.80, 0.78, 0.72) * shade * fold;
        bc = mix(bc, team * shade, smoothstep(0.24, 0.19, abs(dot(f, vec2<f32>(0.6, 0.8)) + 0.05)));
    } else if (kind == GENERAL) {
        // A darker dress coat.
        bc = mix(team, vec3<f32>(0.11, 0.11, 0.08), 0.35) * shade;
    } else if (kind == SUPER_RAILGUNNER) {
        // Steel hull with panel seams.
        let seam = min(abs(f.x + 0.15), abs(abs(f.y) - 0.42)) - 0.018;
        bc = mix(vec3<f32>(0.42, 0.45, 0.50), vec3<f32>(0.16, 0.17, 0.19), cov(seam, aa)) * shade;
    }
    if (kind == 1u) {
        // Ghillie texture on snipers.
        let n = vnoise(q * 3.0 + vec2<f32>(f32(in.team) * 7.0, 1.0));
        bc = mix(bc, vec3<f32>(0.05, 0.07, 0.03), smoothstep(0.45, 0.7, n) * 0.55);
    }
    bc = mix(bc, team * 0.3, smoothstep(-0.16, 0.0, body_d));
    bc = mix(bc, vec3<f32>(1.0, 0.95, 0.9), hit * 0.65);
    col = over(col, bc, cov(body_d, aa));

    // Weapons + headgear per troop type.
    if (kind == 0u) {
        // Infantry: rifle + olive helmet.
        let rifle = sd_box(f - vec2<f32>(0.9, 0.3), vec2<f32>(0.75, 0.075)) - 0.02;
        col = over(col, gunmetal, cov(rifle, aa));
        col = muzzle_glow(col, f, vec2<f32>(1.75, 0.3), flash, 0.55);
        let hp_ = f - vec2<f32>(-0.05, 0.0);
        let hd = length(hp_) - 0.47;
        let hl = clamp(dot(hp_ / 0.47, L), -1.0, 1.0);
        let hc = mix(team * 0.55, vec3<f32>(0.10, 0.11, 0.07), 0.3) * (0.8 + 0.45 * hl);
        col = over(col, hc, cov(hd, aa));
    } else if (kind == 1u) {
        // Sniper: long rifle with scope, hooded.
        let rifle = sd_box(f - vec2<f32>(1.2, 0.28), vec2<f32>(1.1, 0.055)) - 0.015;
        col = over(col, gunmetal, cov(rifle, aa));
        let scope = sd_box(f - vec2<f32>(0.55, 0.28), vec2<f32>(0.22, 0.09)) - 0.02;
        col = over(col, vec3<f32>(0.02, 0.02, 0.025), cov(scope, aa));
        col = muzzle_glow(col, f, vec2<f32>(2.35, 0.28), flash, 0.75);
        let hd = length(f - vec2<f32>(-0.08, 0.0)) - 0.46;
        col = over(col, mix(team * 0.45, vec3<f32>(0.06, 0.08, 0.035), 0.5), cov(hd, aa));
    } else if (kind == 2u) {
        // Swordsman: shield on the left, blade on the right with swing animation.
        let swing = mix(0.55, -1.2, flash);
        let hand = vec2<f32>(0.2, 0.6);
        let tip = hand + rot2(vec2<f32>(1.35, 0.0), swing);
        let blade = sd_seg(f, hand, tip) - 0.06;
        let steel = vec3<f32>(0.70, 0.72, 0.76) + vec3<f32>(1.6, 1.7, 2.0) * flash * 0.6;
        col = over(col, steel, cov(blade, aa));
        let guard = sd_seg(f, hand + rot2(vec2<f32>(0.12, -0.2), swing), hand + rot2(vec2<f32>(0.12, 0.2), swing)) - 0.05;
        col = over(col, vec3<f32>(0.25, 0.2, 0.08), cov(guard, aa));
        let sq = (f - vec2<f32>(0.5, -0.5)) / vec2<f32>(0.24, 0.58);
        let shield = (length(sq) - 1.0) * 0.24;
        let rim = abs(shield + 0.04) - 0.04;
        col = over(col, vec3<f32>(0.32, 0.33, 0.36) * (0.9 + 0.3 * clamp(dot(q, L), -1.0, 1.0)), cov(shield, aa));
        col = over(col, team * 0.9, cov(rim, aa));
        let hd = length(f - vec2<f32>(-0.05, 0.0)) - 0.5;
        col = over(col, vec3<f32>(0.42, 0.43, 0.46) * (0.8 + 0.4 * clamp(dot(q, L), -1.0, 1.0)), cov(hd, aa));
        let plume = sd_box(f - vec2<f32>(-0.05, 0.0), vec2<f32>(0.42, 0.08));
        col = over(col, team * 1.1, cov(plume, aa));
    } else if (kind == 3u) {
        // Heavy: LMG with ammo box, big dark helmet.
        let gun = sd_box(f - vec2<f32>(0.95, 0.24), vec2<f32>(0.78, 0.13)) - 0.03;
        col = over(col, gunmetal, cov(gun, aa));
        let ammo = sd_box(f - vec2<f32>(0.5, 0.55), vec2<f32>(0.2, 0.15)) - 0.03;
        col = over(col, vec3<f32>(0.14, 0.15, 0.08), cov(ammo, aa));
        col = muzzle_glow(col, f, vec2<f32>(1.8, 0.24), flash, 0.6);
        let hd = length(f - vec2<f32>(-0.05, 0.0)) - 0.58;
        col = over(col, vec3<f32>(0.07, 0.07, 0.075) * (0.8 + 0.6 * clamp(dot(q, L), -1.0, 1.0)), cov(hd, aa));
        let band = abs(length(f - vec2<f32>(-0.05, 0.0)) - 0.42) - 0.05;
        col = over(col, team * 0.8, cov(band, aa));
    } else if (kind == 6u) {
        // Rocket soldier: launcher tube over the shoulder, olive helmet.
        let tube = sd_box(f - vec2<f32>(0.45, 0.45), vec2<f32>(1.05, 0.14)) - 0.02;
        col = over(col, vec3<f32>(0.30, 0.33, 0.20) * (0.85 + 0.3 * clamp(dot(q, L), -1.0, 1.0)), cov(tube, aa));
        let ends = min(sd_box(f - vec2<f32>(1.48, 0.45), vec2<f32>(0.05, 0.17)), sd_box(f - vec2<f32>(-0.58, 0.45), vec2<f32>(0.05, 0.17)));
        col = over(col, gunmetal, cov(ends, aa));
        if (flash < 0.05) {
            let warhead = length((f - vec2<f32>(1.66, 0.45)) / vec2<f32>(1.6, 1.0)) - 0.14;
            col = over(col, vec3<f32>(0.22, 0.24, 0.15), cov(warhead, aa));
        }
        col = muzzle_glow(col, f, vec2<f32>(1.6, 0.45), flash, 0.6);
        // Backblast out of the rear of the tube.
        col = muzzle_glow(col, vec2<f32>(-f.x, f.y), vec2<f32>(0.7, 0.45), flash, 0.8);
        let hp_ = f - vec2<f32>(-0.05, 0.0);
        let hd = length(hp_) - 0.47;
        let hl = clamp(dot(hp_ / 0.47, L), -1.0, 1.0);
        col = over(col, mix(team * 0.55, vec3<f32>(0.10, 0.11, 0.07), 0.3) * (0.8 + 0.45 * hl), cov(hd, aa));
    } else if (kind == 9u) {
        // Engineer: carbine, yellow hard hat, welding sparks while working.
        let working = (flags & 4u) != 0u;
        let gun = sd_box(f - vec2<f32>(0.75, 0.28), vec2<f32>(0.45, 0.065)) - 0.02;
        col = over(col, gunmetal, cov(gun, aa));
        if (!working) {
            col = muzzle_glow(col, f, vec2<f32>(1.22, 0.28), flash, 0.45);
        }
        let hp_ = f - vec2<f32>(-0.05, 0.0);
        let hd = length(hp_) - 0.5;
        let hl = clamp(dot(hp_ / 0.5, L), -1.0, 1.0);
        col = over(col, vec3<f32>(0.85, 0.62, 0.10) * (0.8 + 0.4 * hl), cov(hd, aa));
        let ridge = sd_box(hp_, vec2<f32>(0.42, 0.06));
        col = over(col, vec3<f32>(0.55, 0.38, 0.05), cov(ridge, aa));
        if (working) {
            let fl = 0.5 + 0.5 * sin(g.time * 47.0 + f32(in.team) * 3.0 + q.x * 2.0);
            let d = f - vec2<f32>(1.0, -0.1);
            let gl = exp(-dot(d, d) * 25.0) * fl;
            col = vec4<f32>(col.rgb + vec3<f32>(3.0, 2.6, 1.6) * gl, max(col.a, min(gl, 1.0)));
        }
    } else if (kind == 10u) {
        // Flash: sleek suit, cowl with little wing ears, crackling with his
        // team-colored lightning; fists glow mid-flurry.
        let bolt_col = team * 4.0 + vec3<f32>(0.6);
        let ang = atan2(q.y, q.x);
        let sector = floor(ang * 2.2 + g.time * 31.0 + f32(in.team) * 5.0);
        let on = step(0.55, hash21(vec2<f32>(sector, floor(g.time * 23.0))));
        let wob = 0.18 * sin(ang * 9.0 + g.time * 57.0) + 0.08 * sin(ang * 23.0 - g.time * 83.0);
        let arc = abs(length(q) - 1.32 - wob);
        let gl = exp(-arc * arc * 260.0) * on;
        col = vec4<f32>(col.rgb + bolt_col * gl * 0.6, max(col.a, min(gl, 1.0) * 0.8));
        let punching = clamp((flash - 0.3) * 2.0, 0.0, 1.0);
        for (var s = -1.0; s <= 1.0; s += 2.0) {
            let fist = f - vec2<f32>(0.85 + 0.25 * punching, 0.38 * s);
            let fd = length(fist) - 0.17;
            col = over(col, team * 0.8, cov(fd, aa));
            let fg = exp(-dot(fist, fist) * 30.0) * punching;
            col = vec4<f32>(col.rgb + bolt_col * fg * 0.5, max(col.a, min(fg, 1.0)));
        }
        let hp_ = f - vec2<f32>(-0.02, 0.0);
        let hd = length(hp_) - 0.46;
        let hl = clamp(dot(hp_ / 0.46, L), -1.0, 1.0);
        col = over(col, team * (0.75 + 0.4 * hl), cov(hd, aa));
        col = over(col, team * 0.35, cov(abs(hd + 0.02) - 0.025, aa));
        // Wraparound amber speed visor and a swept back-fin on the cowl.
        let visor = max(abs(length(hp_) - 0.36) - 0.07, -(hp_.x - 0.05));
        col = over(col, vec3<f32>(1.6, 1.05, 0.25), cov(visor, aa));
        let fin = sd_seg(f, vec2<f32>(-0.1, 0.0), vec2<f32>(-0.55, 0.0)) - 0.06;
        col = over(col, team * 0.5, cov(fin, aa));
    } else if (kind == 12u) {
        // Shardbearer: broad pauldrons, team tabard, huge greatsword with a cold
        // edge-glow, visor light; glowing cracks spread across damaged plate.
        let swing = mix(0.75, -1.35, flash);
        let hand = vec2<f32>(0.25, 0.55);
        let dirb = rot2(vec2<f32>(1.0, 0.0), swing);
        let nrm = vec2<f32>(-dirb.y, dirb.x);
        let bl = f - hand;
        let along = dot(bl, dirb);
        let across = dot(bl, nrm);
        let taper = mix(0.2, 0.05, clamp((along - 0.3) / 1.9, 0.0, 1.0));
        let blade = max(max(abs(across) - taper, -(along - 0.3)), along - 2.25);
        let edge = exp(-max(blade + 0.03, 0.0) * 40.0) * 0.35;
        col = over(col, vec3<f32>(0.80, 0.85, 0.92) + vec3<f32>(0.9, 1.3, 2.0) * (edge + flash * 0.4), cov(blade, aa));
        let guard = sd_seg(f, hand + nrm * 0.35 + dirb * 0.28, hand - nrm * 0.35 + dirb * 0.28) - 0.07;
        col = over(col, vec3<f32>(0.25, 0.26, 0.3), cov(guard, aa));
        for (var s = -1.0; s <= 1.0; s += 2.0) {
            let pc = f - vec2<f32>(-0.05, 0.72 * s);
            let pd = length(pc / vec2<f32>(1.25, 1.0)) - 0.42;
            let pl = clamp(dot(pc / 0.42, L), -1.0, 1.0);
            col = over(col, vec3<f32>(0.56, 0.59, 0.65) * (0.75 + 0.45 * pl), cov(pd, aa));
            col = over(col, team * 0.85, cov(abs(pd + 0.05) - 0.035, aa));
        }
        let tabard = sd_box(f - vec2<f32>(-0.15, 0.0), vec2<f32>(0.75, 0.2));
        col = over(col, team * 0.9, cov(tabard, aa));
        let hp_ = f - vec2<f32>(0.0, 0.0);
        let hd = length(hp_) - 0.48;
        let hl = clamp(dot(hp_ / 0.48, L), -1.0, 1.0);
        col = over(col, vec3<f32>(0.62, 0.65, 0.71) * (0.75 + 0.5 * hl), cov(hd, aa));
        let visor = sd_box(hp_ - vec2<f32>(0.3, 0.0), vec2<f32>(0.05, 0.26));
        col = over(col, vec3<f32>(1.4, 2.0, 2.8), cov(visor, aa));
        if (hp < 0.6) {
            let n = vnoise(q * 4.5 + vec2<f32>(f32(in.team) * 3.1, 7.0));
            let crack = abs(n - 0.5) - 0.025 * (0.6 - hp) * 2.5;
            let inside = cov(body_d + 0.05, aa) * step(crack, 0.0);
            let pulse = 0.7 + 0.3 * sin(g.time * 5.0);
            col = vec4<f32>(col.rgb + vec3<f32>(0.9, 1.6, 2.6) * inside * pulse * (0.6 - hp) * 2.0, col.a);
        }
    } else if (kind == 18u) {
        // Shotgunner: short double barrel with a wooden pump that racks after
        // each shot, red shells on a bandolier, brown flat cap.
        let belt = abs(dot(f, vec2<f32>(0.77, 0.64)) + 0.1) - 0.11;
        col = over(col, vec3<f32>(0.10, 0.055, 0.03), cov(max(belt, body_d + 0.08), aa));
        let along = dot(f, vec2<f32>(-0.64, 0.77));
        let shell = length(vec2<f32>((fract(along * 3.6) - 0.5) / 3.6, belt + 0.11)) - 0.085;
        col = over(col, vec3<f32>(0.55, 0.06, 0.04), cov(max(shell, body_d + 0.12), aa));
        let gun = sd_box(f - vec2<f32>(0.85, 0.3), vec2<f32>(0.62, 0.11)) - 0.02;
        col = over(col, gunmetal, cov(gun, aa));
        let groove = sd_box(f - vec2<f32>(1.0, 0.3), vec2<f32>(0.46, 0.014));
        col = over(col, vec3<f32>(0.12, 0.12, 0.13), cov(groove, aa));
        let rack = 0.22 * smoothstep(0.0, 0.25, flash) * (1.0 - smoothstep(0.25, 0.6, flash));
        let pump = sd_box(f - vec2<f32>(0.98 - rack, 0.3), vec2<f32>(0.2, 0.15)) - 0.03;
        col = over(col, vec3<f32>(0.26, 0.12, 0.045), cov(pump, aa));
        col = muzzle_glow(col, f, vec2<f32>(1.6, 0.3), flash, 0.7);
        let hp_ = f - vec2<f32>(-0.05, 0.0);
        let hd = length(hp_) - 0.5;
        let hl = clamp(dot(hp_ / 0.5, L), -1.0, 1.0);
        let brim = length((f - vec2<f32>(0.36, 0.0)) / vec2<f32>(0.62, 1.0)) - 0.36;
        col = over(col, vec3<f32>(0.075, 0.05, 0.03), cov(brim, aa));
        col = over(col, mix(team * 0.35, vec3<f32>(0.17, 0.11, 0.065), 0.75) * (0.8 + 0.45 * hl), cov(hd, aa));
    } else if (kind == 17u) {
        // Zeus: bare arms, a thunderbolt blazing in the raised right hand,
        // flowing white hair and beard under a gold laurel.
        let throwing = clamp(flash, 0.0, 1.0);
        let skin = vec3<f32>(0.55, 0.33, 0.20);
        let hand = vec2<f32>(0.75 + 0.45 * throwing, 0.95 - 0.25 * throwing);
        col = over(col, skin * 0.9, cov(sd_seg(f, vec2<f32>(0.05, 0.85), hand) - 0.17, aa));
        col = over(col, skin * 0.9, cov(sd_seg(f, vec2<f32>(0.05, -0.85), vec2<f32>(0.6, -0.75)) - 0.17, aa));
        let jig = 0.05 * sin(g.time * 47.0);
        let p0 = hand + vec2<f32>(-1.0, 0.2);
        let p1 = hand + vec2<f32>(-0.15, -0.14 + jig);
        let p2 = hand + vec2<f32>(0.12, 0.16 - jig);
        let p3 = hand + vec2<f32>(0.95, -0.1);
        let bd = min(min(sd_seg(f, p0, p1), sd_seg(f, p1, p2)), sd_seg(f, p2, p3));
        let blaze = 0.8 + 0.2 * sin(g.time * 31.0) + throwing * 0.5;
        let gl = exp(-bd * bd * 60.0) * blaze;
        let light = team * 1.2 + vec3<f32>(1.5, 1.4, 1.1);
        col = vec4<f32>(col.rgb + light * gl * 0.22, max(col.a, min(gl, 1.0) * 0.35));
        col = over(col, vec3<f32>(1.5, 1.35, 0.85) * (1.0 + 0.5 * throwing), cov(bd - 0.06, aa));
        let hp_ = f - vec2<f32>(-0.02, 0.0);
        let hl = clamp(dot(hp_ / 0.5, L), -1.0, 1.0);
        let strands = 0.9 + 0.1 * sin(atan2(hp_.y, hp_.x) * 15.0);
        let white = vec3<f32>(0.86, 0.86, 0.88) * (0.78 + 0.32 * hl) * strands;
        let beard = length((hp_ - vec2<f32>(0.42, 0.0)) / vec2<f32>(1.25, 1.0)) - 0.27;
        col = over(col, white * 0.92, cov(beard, aa));
        col = over(col, white, cov(length((hp_ - vec2<f32>(-0.1, 0.0)) / vec2<f32>(1.15, 1.0)) - 0.5, aa));
        let laurel = max(abs(length(hp_) - 0.4) - 0.06, hp_.x - 0.3);
        let leaf = 0.75 + 0.35 * sin(atan2(hp_.y, hp_.x) * 18.0);
        col = over(col, vec3<f32>(0.95, 0.66, 0.16) * leaf, cov(laurel, aa));
    } else if (kind == 21u) {
        // Flamethrower: a stubby wand with a pilot light, under a gas mask and helmet.
        let wand = sd_box(f - vec2<f32>(0.85, 0.3), vec2<f32>(0.6, 0.085)) - 0.02;
        col = over(col, gunmetal, cov(wand, aa));
        let grip = sd_box(f - vec2<f32>(0.55, 0.3), vec2<f32>(0.1, 0.13)) - 0.02;
        col = over(col, vec3<f32>(0.2, 0.17, 0.1), cov(grip, aa));
        let tip = f - vec2<f32>(1.5, 0.3);
        let flicker = 0.75 + 0.25 * sin(g.time * 23.0 + f32(in.team) * 3.0);
        let pilot = exp(-dot(tip * vec2<f32>(0.8, 1.5), tip * vec2<f32>(0.8, 1.5)) * 60.0) * flicker;
        col = vec4<f32>(col.rgb + vec3<f32>(1.6, 0.9, 0.25) * pilot * 0.6, max(col.a, min(pilot * 0.6, 1.0)));
        col = muzzle_glow(col, f, vec2<f32>(1.75, 0.3), flash, 1.3);
        let hp_ = f - vec2<f32>(-0.05, 0.0);
        let hl = clamp(dot(hp_ / 0.5, L), -1.0, 1.0);
        col = over(col, vec3<f32>(0.08, 0.085, 0.07) * (0.8 + 0.5 * hl), cov(length(hp_) - 0.5, aa));
        col = over(col, team * 0.85, cov(abs(length(hp_) - 0.36) - 0.045, aa));
        // Mask filter, out front.
        col = over(col, vec3<f32>(0.14, 0.14, 0.12) * (0.8 + 0.5 * hl), cov(length(f - vec2<f32>(0.42, 0.0)) - 0.15, aa));
    } else if (kind == 15u) {
        // Scout: wide-brimmed hat, both hands holding binoculars up.
        for (var k = -1.0; k <= 1.0; k += 2.0) {
            let tube = sd_box(f - vec2<f32>(0.98, 0.2 * k), vec2<f32>(0.3, 0.1)) - 0.05;
            col = over(col, gunmetal, cov(tube, aa));
            col = over(col, vec3<f32>(0.25, 0.55, 0.8), cov(length((f - vec2<f32>(1.32, 0.2 * k)) / vec2<f32>(0.5, 1.0)) - 0.12, aa));
            col = over(col, vec3<f32>(0.42, 0.26, 0.17), cov(length(f - vec2<f32>(0.78, 0.42 * k)) - 0.16, aa));
        }
        let hp_ = f - vec2<f32>(-0.08, 0.0);
        let hl = clamp(dot(hp_ / 0.7, L), -1.0, 1.0);
        col = over(col, vec3<f32>(0.19, 0.14, 0.07) * (0.85 + 0.35 * hl), cov(length(hp_) - 0.72, aa));
        col = over(col, team * 0.8, cov(abs(length(hp_) - 0.42) - 0.05, aa));
        col = over(col, vec3<f32>(0.26, 0.20, 0.10) * (0.85 + 0.45 * hl), cov(length(hp_) - 0.37, aa));
        col = muzzle_glow(col, f, vec2<f32>(1.2, 0.45), flash, 0.4);
    } else if (kind == 14u) {
        // Suicide bomber: sticks of explosive strapped across the chest with a
        // blinking light, dark balaclava.
        for (var k = -1; k <= 1; k = k + 1) {
            let sp = f - vec2<f32>(0.62, f32(k) * 0.38);
            let stick = sd_box(sp, vec2<f32>(0.36, 0.12)) - 0.03;
            col = over(col, vec3<f32>(0.52, 0.36, 0.16) * (0.85 + 0.3 * clamp(dot(q, L), -1.0, 1.0)), cov(stick, aa));
            col = over(col, vec3<f32>(0.30, 0.05, 0.03), cov(sd_box(sp - vec2<f32>(0.34, 0.0), vec2<f32>(0.04, 0.12)) - 0.02, aa));
        }
        let strap = sd_box(f - vec2<f32>(0.52, 0.0), vec2<f32>(0.05, 0.62));
        col = over(col, gunmetal, cov(strap, aa));
        let wire = abs(length(f - vec2<f32>(0.2, 0.0)) - 0.62) - 0.025;
        col = over(col, vec3<f32>(0.45, 0.03, 0.02), cov(max(wire, -f.x), aa));
        let hp_ = f - vec2<f32>(-0.18, 0.0);
        let hl = clamp(dot(hp_ / 0.45, L), -1.0, 1.0);
        col = over(col, vec3<f32>(0.045, 0.042, 0.04) * (0.8 + 0.7 * hl), cov(length(hp_) - 0.45, aa));
        col = over(col, team * 0.95, cov(abs(length(hp_) - 0.36) - 0.04, aa));
        let blink = step(0.5, fract(g.time * 4.0 + hash21(vec2<f32>(f32(in.team), 3.0))));
        let lp = f - vec2<f32>(0.55, 0.0);
        col = over(col, vec3<f32>(0.25, 0.02, 0.01) + vec3<f32>(1.3, 0.05, 0.02) * blink, cov(length(lp) - 0.09, aa));
        let gl = exp(-dot(lp, lp) * 22.0) * blink * 0.18;
        col = vec4<f32>(col.rgb + vec3<f32>(2.2, 0.2, 0.08) * gl, max(col.a, min(gl, 1.0)));
    } else if (kind == GENERAL) {
        // General: gold epaulettes, a big chrome .50 pistol, and a peaked cap
        // with a gold band and star.
        for (var k = -1.0; k <= 1.0; k += 2.0) {
            let ep = sd_box(f - vec2<f32>(-0.08, 0.7 * k), vec2<f32>(0.17, 0.13)) - 0.05;
            col = over(col, vec3<f32>(0.9, 0.68, 0.18) * (0.85 + 0.3 * clamp(dot(q, L), -1.0, 1.0)), cov(ep, aa));
        }
        let pistol = sd_box(f - vec2<f32>(0.74, 0.3), vec2<f32>(0.34, 0.1)) - 0.025;
        col = over(col, vec3<f32>(0.40, 0.41, 0.44), cov(pistol, aa));
        col = over(col, vec3<f32>(0.75, 0.76, 0.8), cov(sd_box(f - vec2<f32>(0.78, 0.27), vec2<f32>(0.26, 0.025)), aa));
        col = muzzle_glow(col, f, vec2<f32>(1.1, 0.3), flash, 0.7);
        let hp_ = f - vec2<f32>(-0.05, 0.0);
        let hl = clamp(dot(hp_ / 0.5, L), -1.0, 1.0);
        let visor = length((f - vec2<f32>(0.3, 0.0)) / vec2<f32>(0.6, 1.0)) - 0.4;
        col = over(col, vec3<f32>(0.03, 0.03, 0.03), cov(visor, aa));
        col = over(col, mix(team * 0.4, vec3<f32>(0.08, 0.08, 0.06), 0.5) * (0.8 + 0.45 * hl), cov(length(hp_) - 0.5, aa));
        col = over(col, vec3<f32>(0.9, 0.68, 0.18), cov(abs(length(hp_) - 0.43) - 0.05, aa));
        let star = sd_star5(vec2<f32>(hp_.y, hp_.x), 0.24, 0.45);
        col = over(col, vec3<f32>(1.0, 0.8, 0.25), cov(star, aa));
    } else if (kind == RAILGUNNER) {
        // Railgunner: twin rails with coils that flare on the shot, a dark
        // helmet with a lit visor.
        let glow = (team * 1.6 + vec3<f32>(0.25)) * (1.0 + 2.5 * flash);
        let rails = min(sd_box(f - vec2<f32>(1.2, 0.2), vec2<f32>(0.85, 0.04)), sd_box(f - vec2<f32>(1.2, 0.38), vec2<f32>(0.85, 0.04))) - 0.01;
        col = over(col, gunmetal, cov(rails, aa));
        let cx = (fract((f.x - 0.55) * 2.6) - 0.5) / 2.6;
        let coil = max(sd_box(vec2<f32>(cx, f.y - 0.29), vec2<f32>(0.035, 0.12)), abs(f.x - 1.25) - 0.7);
        col = over(col, glow, cov(coil, aa));
        let housing = sd_box(f - vec2<f32>(0.32, 0.29), vec2<f32>(0.24, 0.15)) - 0.03;
        col = over(col, vec3<f32>(0.06, 0.065, 0.075), cov(housing, aa));
        let hp_ = f - vec2<f32>(-0.05, 0.0);
        let hl = clamp(dot(hp_ / 0.47, L), -1.0, 1.0);
        col = over(col, mix(team * 0.4, vec3<f32>(0.10, 0.11, 0.12), 0.6) * (0.8 + 0.45 * hl), cov(length(hp_) - 0.47, aa));
        col = over(col, team * 1.8 + vec3<f32>(0.3), cov(sd_box(hp_ - vec2<f32>(0.3, 0.0), vec2<f32>(0.05, 0.22)), aa));
    } else if (kind == SUPER_RAILGUNNER) {
        // Super Railgunner: a steel war robot. Plated shoulders with team
        // stripes, the railgun built into the right arm, a squat head with a
        // lit eye slit.
        let glow = (team * 1.6 + vec3<f32>(0.25)) * (1.0 + 2.5 * flash);
        let lit = 0.8 + 0.4 * clamp(dot(q, L), -1.0, 1.0);
        for (var s = -1.0; s <= 1.0; s += 2.0) {
            let pc = f - vec2<f32>(-0.05, 0.7 * s);
            col = over(col, vec3<f32>(0.34, 0.36, 0.40) * lit, cov(sd_box(pc, vec2<f32>(0.34, 0.22)) - 0.06, aa));
            col = over(col, team, cov(sd_box(pc - vec2<f32>(-0.05, 0.0), vec2<f32>(0.26, 0.05)), aa));
        }
        let rails = min(sd_box(f - vec2<f32>(1.3, 0.52), vec2<f32>(0.85, 0.05)), sd_box(f - vec2<f32>(1.3, 0.74), vec2<f32>(0.85, 0.05))) - 0.01;
        col = over(col, gunmetal, cov(rails, aa));
        let cx = (fract((f.x - 0.7) * 2.4) - 0.5) / 2.4;
        let coil = max(sd_box(vec2<f32>(cx, f.y - 0.63), vec2<f32>(0.04, 0.14)), abs(f.x - 1.35) - 0.7);
        col = over(col, glow, cov(coil, aa));
        let housing = sd_box(f - vec2<f32>(0.45, 0.63), vec2<f32>(0.3, 0.2)) - 0.04;
        col = over(col, vec3<f32>(0.22, 0.23, 0.26) * lit, cov(housing, aa));
        let hp_ = f - vec2<f32>(0.05, 0.0);
        col = over(col, vec3<f32>(0.55, 0.58, 0.63) * lit, cov(sd_box(hp_, vec2<f32>(0.3, 0.27)) - 0.08, aa));
        col = over(col, team * 1.8 + vec3<f32>(0.2), cov(sd_box(hp_ - vec2<f32>(0.28, 0.0), vec2<f32>(0.045, 0.2)), aa));
    } else {
        // Medic: pistol, white helmet with red cross, green aura while healing.
        let healing = (flags & 4u) != 0u;
        if (healing) {
            let pulse = 0.6 + 0.4 * sin(g.time * 9.0);
            let ring = abs(length(q) - 1.9) - 0.1;
            let gl = exp(-max(ring, 0.0) * 6.0) * pulse;
            col = vec4<f32>(col.rgb + vec3<f32>(0.3, 1.6, 0.5) * gl * 0.5, max(col.a, gl * 0.3));
        }
        let pistol = sd_box(f - vec2<f32>(0.65, 0.28), vec2<f32>(0.25, 0.065)) - 0.02;
        col = over(col, gunmetal, cov(pistol, aa));
        if (!healing) {
            col = muzzle_glow(col, f, vec2<f32>(0.95, 0.28), flash, 0.4);
        }
        let hd = length(f - vec2<f32>(-0.05, 0.0)) - 0.52;
        col = over(col, vec3<f32>(0.80, 0.80, 0.78) * (0.85 + 0.25 * clamp(dot(q, L), -1.0, 1.0)), cov(hd, aa));
        let cp = f - vec2<f32>(-0.05, 0.0);
        let cross = min(sd_box(cp, vec2<f32>(0.3, 0.085)), sd_box(cp, vec2<f32>(0.085, 0.3)));
        col = over(col, vec3<f32>(0.75, 0.04, 0.04), cov(cross, aa));
    }

    return health_bar(col, q, rpx, hp, aa);
}

// Stone base, a pole and a cloth waving in the wind. `flash` is 1 the moment
// it changes hands: the new color runs up the pole.
fn draw_flag(q: vec2<f32>, team: vec3<f32>, flash: f32, hit: f32, aa: f32) -> vec4<f32> {
    var col = vec4<f32>(0.0);
    // Shadow of the pole and cloth on the ground.
    let sh = sd_box(q - vec2<f32>(1.35, 0.1), vec2<f32>(0.85, 0.42));
    col = over(col, vec3<f32>(0.0), (1.0 - smoothstep(-0.1, 0.3, sh)) * 0.28);
    let base = q - vec2<f32>(0.0, 0.35);
    let L = normalize(vec2<f32>(-0.6, -0.8));
    col = over(col, vec3<f32>(0.10, 0.095, 0.085), cov(length(base) - 0.72, aa));
    col = over(col, vec3<f32>(0.30, 0.28, 0.25) * (0.85 + 0.3 * clamp(dot(base, L), -1.0, 1.0)), cov(length(base) - 0.6, aa));
    col = over(col, team * 0.8, cov(abs(length(base) - 0.43) - 0.06, aa));
    // Cloth.
    let drop = flash * flash * 1.4;
    let c = q - vec2<f32>(0.0, -2.3 + drop);
    let u = clamp(c.x / 2.1, 0.0, 1.0);
    let wave = sin(c.x * 3.4 - g.time * 5.0) * 0.16 * u + 0.06 * u;
    let y = c.y - wave;
    let cloth = max(max(-c.x, c.x - 2.1), max(-y, y - 1.3));
    let fold = cos(c.x * 3.4 - g.time * 5.0) * 0.22 * u;
    var cc = min(team * (1.05 + fold), vec3<f32>(1.0));
    cc = mix(cc, vec3<f32>(1.0), hit * 0.35);
    col = over(col, team * 0.22, cov(cloth - 0.07, aa));
    col = over(col, cc, cov(cloth, aa));
    // Pole with a gold finial.
    let pole = sd_box(q - vec2<f32>(0.0, -1.0), vec2<f32>(0.075, 1.4));
    col = over(col, vec3<f32>(0.05, 0.045, 0.04), cov(pole - 0.05, aa));
    col = over(col, vec3<f32>(0.62, 0.58, 0.50), cov(pole, aa));
    col = over(col, vec3<f32>(0.95, 0.62, 0.12), cov(length(q - vec2<f32>(0.0, -2.42)) - 0.13, aa));
    return col;
}

fn draw_tank(hull_fwd: vec2<f32>, aim: vec2<f32>, q_in: vec2<f32>, team: vec3<f32>, flash: f32, hit: f32, aa_in: f32) -> vec4<f32> {
    // Drawn a bit smaller than the quad so the hull fits the collision circle.
    let q = q_in / 0.86;
    let aa = aa_in / 0.86;
    var f = vec2<f32>(dot(q, hull_fwd), dot(q, vec2<f32>(-hull_fwd.y, hull_fwd.x)));
    let L = normalize(vec2<f32>(-0.6, -0.8));
    let lit = 0.85 + 0.3 * clamp(dot(q, L) * 0.6, -1.0, 1.0);
    var col = vec4<f32>(0.0);

    // Tracks with tread stripes.
    let tr = sd_box(vec2<f32>(f.x, abs(f.y) - 0.8), vec2<f32>(1.22, 0.24)) - 0.04;
    let tread = 0.7 + 0.3 * step(0.5, fract(f.x * 3.2));
    col = over(col, vec3<f32>(0.05, 0.05, 0.055) * tread, cov(tr, aa));

    // Hull: team color toned toward olive so it reads as armor.
    let hull = sd_box(f, vec2<f32>(1.1, 0.6)) - 0.06;
    var hc = mix(team, vec3<f32>(0.16, 0.17, 0.12), 0.3) * 0.85 * lit;
    hc = mix(hc, vec3<f32>(1.0, 0.95, 0.9), hit * 0.5);
    col = over(col, hc, cov(hull, aa));
    let edge = abs(hull + 0.05) - 0.05;
    col = over(col, team * 0.25, cov(edge, aa) * 0.8);
    let deck = sd_box(f - vec2<f32>(-0.78, 0.0), vec2<f32>(0.16, 0.36));
    col = over(col, vec3<f32>(0.05, 0.05, 0.05), cov(deck, aa) * 0.75);

    // Barrel (recoils when firing) with a muzzle brake.
    f = vec2<f32>(dot(q, aim), dot(q, vec2<f32>(-aim.y, aim.x)));
    let recoil = flash * 0.3;
    let barrel = sd_box(f - vec2<f32>(1.2 - recoil, 0.0), vec2<f32>(0.9, 0.075)) - 0.02;
    col = over(col, vec3<f32>(0.08, 0.085, 0.08), cov(barrel, aa));
    let brake = sd_box(f - vec2<f32>(2.08 - recoil, 0.0), vec2<f32>(0.08, 0.12)) - 0.01;
    col = over(col, vec3<f32>(0.06, 0.06, 0.06), cov(brake, aa));

    // Turret with hatch.
    let tp = f - vec2<f32>(-0.05, 0.0);
    let tur = sd_box(tp, vec2<f32>(0.42, 0.34)) - 0.15;
    let tl = 0.8 + 0.4 * clamp(dot(tp, L), -1.0, 1.0);
    col = over(col, mix(team, vec3<f32>(0.16, 0.17, 0.12), 0.2) * tl, cov(tur, aa));
    col = over(col, team * 0.3, cov(abs(tur + 0.04) - 0.04, aa) * 0.8);
    let hatch = length(tp - vec2<f32>(-0.18, 0.14)) - 0.13;
    col = over(col, team * 0.45, cov(hatch, aa));

    return muzzle_glow(col, f, vec2<f32>(2.2 - recoil, 0.0), flash, 0.9);
}

// Pickup truck with a machine gun or a mortar on the back, which turns by
// itself: `hull` is the way the truck points, `aim` the weapon.
fn draw_truck(hull: vec2<f32>, aim: vec2<f32>, q: vec2<f32>, team: vec3<f32>, flash: f32, hit: f32, aa: f32, kind: u32) -> vec4<f32> {
    let h = vec2<f32>(dot(q, hull), dot(q, vec2<f32>(-hull.y, hull.x)));
    let L = normalize(vec2<f32>(-0.6, -0.8));
    let gunmetal = vec3<f32>(0.035, 0.035, 0.04);
    let lit = 0.88 + 0.25 * clamp(dot(q, L) * 0.7, -1.0, 1.0);
    var col = vec4<f32>(0.0);

    // Wheels sticking out a little.
    let wheel = sd_box(vec2<f32>(abs(h.x) - 0.92, abs(h.y) - 0.63), vec2<f32>(0.24, 0.1)) - 0.03;
    col = over(col, vec3<f32>(0.03, 0.03, 0.033), cov(wheel, aa));

    // Body, a worn coat of the team's color.
    let body = sd_box(h, vec2<f32>(1.34, 0.52)) - 0.13;
    let wear = 0.92 + 0.08 * vnoise(h * 5.0);
    var bc = mix(team, vec3<f32>(0.20, 0.18, 0.14), 0.18) * 0.9 * lit * wear;
    bc = mix(bc, vec3<f32>(1.0, 0.95, 0.9), hit * 0.22);
    col = over(col, bc, cov(body, aa));
    col = over(col, team * 0.25, cov(abs(body + 0.035) - 0.035, aa) * 0.8);

    // Bed with planks, dark between the sides.
    let bed = sd_box(h - vec2<f32>(-0.74, 0.0), vec2<f32>(0.60, 0.46)) - 0.02;
    let plank = 0.75 + 0.25 * smoothstep(0.04, 0.10, abs(fract(h.y * 4.5) - 0.5));
    col = over(col, vec3<f32>(0.085, 0.07, 0.05) * plank * lit, cov(bed, aa));
    // Hood creases and headlights.
    let crease = abs(abs(h.y) - 0.3) - 0.012;
    col = over(col, team * 0.35, cov(max(crease, 0.92 - h.x), aa) * step(h.x, 1.36) * 0.8);
    let lamp = sd_box(vec2<f32>(h.x - 1.42, abs(h.y) - 0.44), vec2<f32>(0.03, 0.09)) - 0.02;
    col = over(col, vec3<f32>(1.0, 0.92, 0.65), cov(lamp, aa));
    // Cab: glass all around under a roof.
    let cab = sd_box(h - vec2<f32>(0.36, 0.0), vec2<f32>(0.42, 0.5)) - 0.05;
    col = over(col, vec3<f32>(0.05, 0.075, 0.09) * (0.8 + 0.6 * lit), cov(cab, aa));
    let roof = sd_box(h - vec2<f32>(0.27, 0.0), vec2<f32>(0.24, 0.4)) - 0.06;
    col = over(col, bc * 1.12, cov(roof, aa));

    // The weapon, on its mount in the bed.
    let f = vec2<f32>(dot(q - hull * -0.58, aim), dot(q - hull * -0.58, vec2<f32>(-aim.y, aim.x)));
    let cap = mix(team * 0.55, vec3<f32>(0.10, 0.11, 0.07), 0.3);
    if (kind == 19u) {
        let rc = flash * 0.06;
        col = over(col, vec3<f32>(0.07, 0.07, 0.075), cov(length(f) - 0.16, aa));
        let gp = f - vec2<f32>(-0.34, 0.0);
        col = over(col, team * lit, cov(length(gp) - 0.29, aa));
        col = over(col, cap * lit, cov(length(gp) - 0.19, aa));
        let gun = min(sd_box(f - vec2<f32>(0.18 - rc, 0.0), vec2<f32>(0.3, 0.075)), sd_box(f - vec2<f32>(0.75 - rc, 0.0), vec2<f32>(0.36, 0.035)));
        col = over(col, gunmetal, cov(gun - 0.015, aa));
        // Shield in front of the gunner.
        let plate = sd_box(vec2<f32>(f.x - 0.16, abs(f.y) - 0.2), vec2<f32>(0.035, 0.12)) - 0.015;
        col = over(col, vec3<f32>(0.16, 0.17, 0.14), cov(plate, aa));
        let ammo = sd_box(f - vec2<f32>(0.02, 0.17), vec2<f32>(0.1, 0.07)) - 0.01;
        col = over(col, vec3<f32>(0.14, 0.15, 0.08), cov(ammo, aa));
        col = muzzle_glow(col, f, vec2<f32>(1.14 - rc, 0.0), flash, 0.45);
    } else {
        col = over(col, vec3<f32>(0.08, 0.08, 0.085), cov(length(f) - 0.24, aa));
        let tube = sd_box(f - vec2<f32>(0.2 - flash * 0.08, 0.0), vec2<f32>(0.28, 0.1)) - 0.03;
        col = over(col, vec3<f32>(0.10, 0.11, 0.09) * lit, cov(tube, aa));
        col = over(col, vec3<f32>(0.01, 0.01, 0.01), cov(length(f - vec2<f32>(0.46 - flash * 0.08, 0.0)) - 0.07, aa));
        // Loader beside it, shells along the tailgate.
        let cp = h - vec2<f32>(-0.62, 0.36);
        col = over(col, team * lit, cov(length(cp) - 0.23, aa));
        col = over(col, cap * lit, cov(length(cp) - 0.15, aa));
        for (var k = 0; k < 3; k = k + 1) {
            let sp = h - vec2<f32>(-1.18, -0.30 + f32(k) * 0.15);
            col = over(col, vec3<f32>(0.42, 0.32, 0.10) * lit, cov(sd_box(sp, vec2<f32>(0.09, 0.04)) - 0.02, aa));
        }
        col = muzzle_glow(col, f, vec2<f32>(0.5, 0.0), flash, 0.4);
    }
    return col;
}

// Troop carrier: a cab up front and a long canvas-covered bed on six wheels.
// `open`: the ramp is down at the back and troops are getting out.
fn draw_carrier(hull: vec2<f32>, q: vec2<f32>, team: vec3<f32>, hit: f32, aa: f32, open: bool) -> vec4<f32> {
    let h = vec2<f32>(dot(q, hull), dot(q, vec2<f32>(-hull.y, hull.x)));
    let L = normalize(vec2<f32>(-0.6, -0.8));
    let lit = 0.88 + 0.25 * clamp(dot(q, L) * 0.6, -1.0, 1.0);
    var col = vec4<f32>(0.0);

    for (var k = 0; k < 3; k = k + 1) {
        let x = select(select(-1.12, -0.55, k == 1), 1.12, k == 0);
        let wheel = sd_box(vec2<f32>(h.x - x, abs(h.y) - 0.72), vec2<f32>(0.24, 0.11)) - 0.03;
        col = over(col, vec3<f32>(0.03, 0.03, 0.033), cov(wheel, aa));
    }
    if (open) {
        // Ramp down behind it.
        let ramp = sd_box(h - vec2<f32>(-1.88, 0.0), vec2<f32>(0.28, 0.44)) - 0.02;
        let slats = 0.75 + 0.25 * smoothstep(0.05, 0.12, abs(fract(h.x * 6.0) - 0.5));
        col = over(col, vec3<f32>(0.10, 0.085, 0.06) * slats * lit, cov(ramp, aa));
    }
    // Chassis and cab in the team's color.
    var bc = mix(team, vec3<f32>(0.20, 0.18, 0.14), 0.2) * 0.9 * lit * (0.92 + 0.08 * vnoise(h * 5.0));
    bc = mix(bc, vec3<f32>(1.0, 0.95, 0.9), hit * 0.22);
    let chassis = sd_box(h - vec2<f32>(-0.05, 0.0), vec2<f32>(1.62, 0.6)) - 0.08;
    col = over(col, bc * 0.8, cov(chassis, aa));
    let cab = sd_box(h - vec2<f32>(1.18, 0.0), vec2<f32>(0.42, 0.58)) - 0.1;
    col = over(col, bc, cov(cab, aa));
    col = over(col, team * 0.25, cov(abs(cab + 0.03) - 0.03, aa) * 0.8);
    let glass = sd_box(h - vec2<f32>(1.04, 0.0), vec2<f32>(0.12, 0.48)) - 0.04;
    col = over(col, vec3<f32>(0.05, 0.075, 0.09) * (0.8 + 0.6 * lit), cov(glass, aa));
    let lamp = sd_box(vec2<f32>(h.x - 1.62, abs(h.y) - 0.46), vec2<f32>(0.03, 0.09)) - 0.02;
    col = over(col, vec3<f32>(1.0, 0.92, 0.65), cov(lamp, aa));
    // Canvas over the bed: hoops under it, a ridge down the middle.
    let canvas = sd_box(h - vec2<f32>(-0.48, 0.0), vec2<f32>(1.14, 0.64)) - 0.04;
    let arch = 1.0 - 0.28 * abs(h.y) / 0.64;
    let hoop = 0.82 + 0.18 * smoothstep(0.06, 0.16, abs(fract((h.x + 0.48) * 1.4) - 0.5));
    var cc = mix(vec3<f32>(0.20, 0.19, 0.12), team * 0.6, 0.25) * arch * hoop * lit * (0.94 + 0.12 * vnoise(h * 7.0));
    cc = mix(cc, vec3<f32>(1.0, 0.95, 0.9), hit * 0.22);
    col = over(col, cc, cov(canvas, aa));
    col = over(col, cc * 1.12, cov(max(abs(h.y) - 0.04, abs(h.x + 0.48) - 1.1), aa) * 0.7);
    if (open) {
        // The flap rolled up: dark inside.
        let door = sd_box(h - vec2<f32>(-1.56, 0.0), vec2<f32>(0.08, 0.4));
        col = over(col, vec3<f32>(0.015, 0.015, 0.015), cov(door, aa));
    }
    return col;
}

// MG / mortar nest: a dug-in pit inside a ring of sandbags, weapon and crew in the middle.
fn draw_nest(fwd: vec2<f32>, q: vec2<f32>, team: vec3<f32>, flash: f32, hit: f32, aa: f32, kind: u32) -> vec4<f32> {
    let rt = vec2<f32>(-fwd.y, fwd.x);
    let f = vec2<f32>(dot(q, fwd), dot(q, rt));
    let L = normalize(vec2<f32>(-0.6, -0.8));
    let gunmetal = vec3<f32>(0.035, 0.035, 0.04);
    let lit = clamp(dot(q, L), -1.0, 1.0);
    var col = vec4<f32>(0.0);
    let r = length(q);

    col = over(col, vec3<f32>(0.055, 0.047, 0.033), cov(r - 0.75, aa));
    // Sandbags (screen-aligned so the ring doesn't spin with the weapon),
    // two staggered rows.
    let ring = abs(r - 0.88) - 0.21;
    let ang = atan2(q.y, q.x) / 6.2831853;
    let outer = r > 0.88;
    let seg = fract(ang * 13.0 + select(0.0, 0.5, outer));
    let seam = smoothstep(0.40, 0.5, abs(seg - 0.5)) + (1.0 - smoothstep(0.0, 0.03, abs(r - 0.88)));
    var bag = vec3<f32>(0.255, 0.205, 0.120) * (0.85 + 0.35 * lit) * (1.0 - clamp(seam, 0.0, 1.0) * 0.4);
    bag = mix(bag, vec3<f32>(1.0, 0.95, 0.9), hit * 0.4);
    col = over(col, bag, cov(ring, aa));

    if (kind == 8u) {
        // Machine gun on a tripod with its gunner.
        let tri = min(sd_seg(f, vec2<f32>(0.2, 0.0), vec2<f32>(-0.1, 0.3)), sd_seg(f, vec2<f32>(0.2, 0.0), vec2<f32>(-0.1, -0.3))) - 0.03;
        col = over(col, vec3<f32>(0.07, 0.07, 0.075), cov(tri, aa));
        let rc = flash * 0.08;
        let body = sd_box(f - vec2<f32>(0.25 - rc, 0.0), vec2<f32>(0.28, 0.09)) - 0.02;
        let jacket = sd_box(f - vec2<f32>(0.72 - rc, 0.0), vec2<f32>(0.22, 0.06));
        let barrel = sd_box(f - vec2<f32>(1.0 - rc, 0.0), vec2<f32>(0.3, 0.035));
        col = over(col, gunmetal, cov(min(min(body, jacket), barrel), aa));
        let ammo = sd_box(f - vec2<f32>(0.25, 0.24), vec2<f32>(0.1, 0.08)) - 0.02;
        col = over(col, vec3<f32>(0.14, 0.15, 0.08), cov(ammo, aa));
        let gp = f - vec2<f32>(-0.28, 0.0);
        col = over(col, team * (0.85 + 0.3 * lit), cov(length(gp) - 0.3, aa));
        col = over(col, mix(team * 0.55, vec3<f32>(0.10, 0.11, 0.07), 0.3) * (0.8 + 0.4 * lit), cov(length(gp) - 0.19, aa));
        col = muzzle_glow(col, f, vec2<f32>(1.32 - rc, 0.0), flash, 0.5);
    } else {
        // Mortar tube on its base plate, shells, two crew.
        col = over(col, vec3<f32>(0.08, 0.08, 0.085), cov(length(f - vec2<f32>(-0.05, 0.0)) - 0.2, aa));
        let tube = sd_box(f - vec2<f32>(0.22, 0.0), vec2<f32>(0.32, 0.11)) - 0.03;
        col = over(col, vec3<f32>(0.10, 0.11, 0.09) * (0.9 + 0.3 * lit), cov(tube, aa));
        col = over(col, vec3<f32>(0.01, 0.01, 0.01), cov(length(f - vec2<f32>(0.54, 0.0)) - 0.07, aa));
        for (var k = 0; k < 3; k = k + 1) {
            let sp = f - vec2<f32>(-0.52, -0.14 + f32(k) * 0.14);
            col = over(col, vec3<f32>(0.42, 0.32, 0.10) * (0.8 + 0.3 * lit), cov(sd_box(sp, vec2<f32>(0.11, 0.045)) - 0.02, aa));
        }
        for (var k = 0; k < 2; k = k + 1) {
            let side = f32(k) * 2.0 - 1.0;
            let cp = f - vec2<f32>(-0.12, 0.44 * side);
            col = over(col, team * (0.85 + 0.3 * lit), cov(length(cp) - 0.22, aa));
            col = over(col, mix(team * 0.55, vec3<f32>(0.10, 0.11, 0.07), 0.3), cov(length(cp) - 0.14, aa));
        }
        col = muzzle_glow(col, f, vec2<f32>(0.62, 0.0), flash, 0.7);
    }
    return col;
}

// Barracks: a long hut with a gabled roof (ridge along its facing), a door at
// the front, a team banner when filled. Empty ones are unpainted and shut.
fn draw_barracks(fwd: vec2<f32>, q: vec2<f32>, team: vec3<f32>, flash: f32, hit: f32, hp: f32, aa: f32, filled: bool) -> vec4<f32> {
    let rt = vec2<f32>(-fwd.y, fwd.x);
    let f = vec2<f32>(dot(q, fwd), dot(q, rt));
    let L = normalize(vec2<f32>(-0.6, -0.8));
    var col = vec4<f32>(0.0);

    // Foundation slab.
    let slab = sd_box(f, vec2<f32>(0.86, 1.04)) - 0.02;
    col = over(col, vec3<f32>(0.16, 0.155, 0.14), cov(slab, aa));

    // Roof: two planes meeting at the ridge, lit differently.
    let roof_d = sd_box(f, vec2<f32>(0.8, 0.98)) - 0.03;
    let plane_n = select(-rt, rt, f.y > 0.0);
    let lit = 0.78 + 0.32 * dot(plane_n, L);
    let base = select(vec3<f32>(0.30, 0.29, 0.27), mix(team, vec3<f32>(0.22, 0.20, 0.17), 0.35), filled);
    // Corrugated sheet lines across each plane.
    let ribs = 0.92 + 0.08 * smoothstep(0.3, 0.5, abs(fract(f.x * 6.0) - 0.5));
    var roof = base * lit * ribs;
    // Damage: darker scorched patches as it is shot up.
    let burn = smoothstep(0.65, 0.1, hp) * (0.5 + 0.5 * sin(f.x * 9.0 + f.y * 7.0));
    roof = roof * (1.0 - burn * 0.45);
    roof = mix(roof, vec3<f32>(1.0, 0.95, 0.9), hit * 0.35);
    col = over(col, roof, cov(roof_d, aa));
    // Ridge cap and eaves.
    col = over(col, base * 0.55, cov(abs(f.y) - 0.04, aa) * cov(roof_d, aa));
    col = over(col, base * 0.5, cov(abs(roof_d + 0.03) - 0.025, aa));

    // Door at the front gable; it glows when a recruit marches out.
    let door = sd_box(f - vec2<f32>(0.83, 0.0), vec2<f32>(0.05, 0.22));
    let door_c = select(vec3<f32>(0.10, 0.08, 0.06), vec3<f32>(0.06, 0.05, 0.04) + vec3<f32>(1.6, 1.1, 0.5) * flash, filled);
    col = over(col, door_c, cov(door, aa));

    if (filled) {
        // Team banner on a pole at the back corner.
        let pole = f - vec2<f32>(-0.62, -0.78);
        col = over(col, vec3<f32>(0.08, 0.08, 0.08), cov(length(pole) - 0.05, aa));
        let flag = sd_box(pole - vec2<f32>(-0.16, 0.0), vec2<f32>(0.14, 0.09));
        col = over(col, min(team * 1.35 + vec3<f32>(0.05), vec3<f32>(1.0)), cov(flag, aa));
    } else {
        // Boarded-up X across the door of an empty barracks.
        let x1 = sd_seg(f, vec2<f32>(0.80, -0.2), vec2<f32>(0.86, 0.2)) - 0.015;
        let x2 = sd_seg(f, vec2<f32>(0.80, 0.2), vec2<f32>(0.86, -0.2)) - 0.015;
        col = over(col, vec3<f32>(0.45, 0.36, 0.22), cov(min(x1, x2), aa));
    }
    return col;
}

fn health_bar(c: vec4<f32>, q: vec2<f32>, rpx: f32, hp: f32, aa: f32) -> vec4<f32> {
    var col = c;
    // Health bar (screen aligned) once zoomed in.
    if (rpx > 7.0 && hp < 0.999) {
        let bq = q - vec2<f32>(0.0, -1.85);
        let bd = sd_box(bq, vec2<f32>(1.15, 0.16));
        let ba = cov(bd, aa) * smoothstep(7.0, 10.0, rpx);
        if (ba > 0.0) {
            let filled = (q.x + 1.15) / 2.3 < hp;
            var bcol = vec3<f32>(0.03, 0.03, 0.03);
            if (filled) {
                bcol = mix(vec3<f32>(0.9, 0.12, 0.05), vec3<f32>(0.25, 0.85, 0.2), hp);
            }
            col = over(col, bcol, ba);
        }
    }
    return col;
}
