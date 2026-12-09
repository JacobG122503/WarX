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

@vertex
fn vs_unit(@builtin(vertex_index) vi: u32, inst: UIn) -> UOut {
    let c = quad_corner(vi);
    let rpx = max(inst.radius * g.zoom, MIN_PX);
    let rr = rpx / g.zoom;
    var o: UOut;
    o.clip = world_to_clip(inst.pos + c * EXT * rr);
    o.q = c * EXT;
    o.dir = inst.dir;
    o.team = inst.team;
    o.kind_flags = inst.kind_flags;
    o.misc = vec4<f32>(inst.hp, inst.flash, inst.hit, rpx);
    return o;
}

@fragment
fn fs_shadow(in: UOut) -> @location(0) vec4<f32> {
    if (((in.kind_flags >> 8u) & 128u) != 0u) {
        return vec4<f32>(0.0);
    }
    let rpx = in.misc.w;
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
        return health_bar(draw_tank(in.dir, q, team, flash, hit, aa), q, rpx, hp, aa);
    }

    // Far zoom: plain dot, bright so huge armies read as solid color masses.
    if (rpx < 3.0) {
        let a = cov(body_d, aa);
        let shade = 0.85 + 0.25 * clamp(-q.y, -1.0, 1.0);
        let c = mix(min(team * 1.1 * shade, vec3<f32>(0.9)), vec3<f32>(0.9), hit * 0.5);
        var o = vec4<f32>(c * a, a);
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
    }

    // Body.
    let shade = 0.85 + 0.3 * clamp(dot(q, L), -1.0, 1.0);
    var bc = team * shade;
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

fn draw_tank(fwd: vec2<f32>, q: vec2<f32>, team: vec3<f32>, flash: f32, hit: f32, aa: f32) -> vec4<f32> {
    let rt = vec2<f32>(-fwd.y, fwd.x);
    let f = vec2<f32>(dot(q, fwd), dot(q, rt));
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
