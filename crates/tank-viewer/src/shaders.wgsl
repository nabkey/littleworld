// Living Atlas shaders. All colours are sRGB-encoded; blending happens
// in that space, like CSS, so the map and the HTML almanac match.

struct Globals {
    screen: vec4<f32>,   // width px, height px, device pixel ratio, time s
    camera: vec4<f32>,   // centre x, centre y (tiles), zoom (css px per tile), paint scale
    map: vec4<f32>,      // map width, map height (tiles), marks alpha, sharpen
    bands: vec4<f32>,    // far, mid, near weights, unused
    grade_r: vec4<f32>,  // season grade: rows of a 3x3 matrix, w = lift
    grade_g: vec4<f32>,
    grade_b: vec4<f32>,
    overlay: vec4<f32>,  // territory morph 0..1, show territories, show borders, looking back
};

@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var land_tex: texture_2d<f32>;
@group(0) @binding(2) var ink_tex: texture_2d<f32>;
@group(0) @binding(3) var lin: sampler;
@group(0) @binding(4) var stock_tex: texture_2d<f32>;
@group(0) @binding(5) var terr_now: texture_2d<f32>;
@group(0) @binding(6) var terr_now_aux: texture_2d<f32>;
@group(0) @binding(7) var terr_was: texture_2d<f32>;
@group(0) @binding(8) var terr_was_aux: texture_2d<f32>;
@group(0) @binding(9) var fields_tex: texture_2d<f32>;

const PAPER: vec3<f32> = vec3<f32>(0.949, 0.918, 0.847);
const INK: vec3<f32> = vec3<f32>(0.180, 0.165, 0.141);
const INK_SOFT: vec3<f32> = vec3<f32>(0.420, 0.384, 0.325);
const WATER: vec3<f32> = vec3<f32>(0.847, 0.890, 0.875);
const GRAIN: vec3<f32> = vec3<f32>(0.761, 0.573, 0.169);
const FRUIT: vec3<f32> = vec3<f32>(0.541, 0.231, 0.306);
const ORE: vec3<f32> = vec3<f32>(0.310, 0.388, 0.471);
const BLOOD: vec3<f32> = vec3<f32>(0.635, 0.255, 0.184);

fn world_to_clip(p: vec2<f32>) -> vec2<f32> {
    let px = (p - g.camera.xy) * g.camera.z * g.screen.z + g.screen.xy * 0.5;
    return vec2<f32>(px.x / g.screen.x * 2.0 - 1.0, 1.0 - px.y / g.screen.y * 2.0);
}

fn hash2(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(0.1031, 0.1030));
    let r = q + dot(q, q.yx + 33.33);
    return fract((r.x + r.y) * r.x);
}

fn vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash2(i);
    let b = hash2(i + vec2<f32>(1.0, 0.0));
    let c = hash2(i + vec2<f32>(0.0, 1.0));
    let d = hash2(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// ---------------------------------------------------------------- map

struct MapOut {
    @builtin(position) pos: vec4<f32>,
};

@vertex
fn vs_map(@builtin(vertex_index) i: u32) -> MapOut {
    var p = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    var o: MapOut;
    o.pos = vec4<f32>(p[i], 0.0, 1.0);
    return o;
}

@fragment
fn fs_map(in: MapOut) -> @location(0) vec4<f32> {
    let px = in.pos.xy;
    let scale = g.camera.z * g.screen.z;
    let world = g.camera.xy + (px - g.screen.xy * 0.5) / scale;
    let uv = world / g.map.xy;
    let cuv = clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0));
    let land = textureSampleLevel(land_tex, lin, cuv, 0.0);
    var ink = textureSampleLevel(ink_tex, lin, cuv, 0.0);
    let graded = vec3<f32>(
        dot(g.grade_r.xyz, land.rgb) + g.grade_r.w,
        dot(g.grade_g.xyz, land.rgb) + g.grade_g.w,
        dot(g.grade_b.xyz, land.rgb) + g.grade_b.w,
    );
    var rgb = mix(land.rgb, clamp(graded, vec3<f32>(0.0), vec3<f32>(1.0)), land.a);
    // Territories: a watercolour wash with pooled edges, granulation and inked borders.
    if (g.overlay.y > 0.01) {
        let wob = vec2<f32>(vnoise(world * 0.35) - 0.5, vnoise(world * 0.35 + 17.0) - 0.5) * 1.6;
        let tuv = clamp((world + wob) / g.map.xy, vec2<f32>(0.0), vec2<f32>(1.0));
        let now_c = textureSampleLevel(terr_now, lin, tuv, 0.0);
        let now_a = textureSampleLevel(terr_now_aux, lin, tuv, 0.0);
        let was_c = textureSampleLevel(terr_was, lin, tuv, 0.0);
        let was_a = textureSampleLevel(terr_was_aux, lin, tuv, 0.0);
        let t = g.overlay.x;
        let col = mix(was_c, now_c, t);
        let aux = mix(was_a, now_a, t);
        let cover = col.a + (vnoise(world * 1.3) - 0.5) * 0.18;
        let body = smoothstep(0.12, 0.42, cover);
        // Pigment pools where the wash thins out at its edge.
        let pool = (1.0 - smoothstep(0.0, 0.16, abs(cover - 0.2))) * 0.55;
        let grain = 0.85 + 0.3 * vnoise(world * 6.0);
        var a = (body * 0.58 + pool) * grain * land.a;
        a = a * (1.0 + aux.b * 0.9) * g.overlay.y;
        let tint = col.rgb / max(max(col.r, max(col.g, col.b)), 0.001);
        rgb = mix(rgb, rgb * mix(vec3<f32>(1.0), tint * 0.92, 0.85), clamp(a, 0.0, 0.9));
        if (g.overlay.z > 0.5) {
            let edge = smoothstep(0.35, 0.75, aux.r) * smoothstep(0.1, 0.3, cover);
            rgb = mix(rgb, INK_SOFT, edge * 0.55);
        }
    }
    // Landscape fields overlay (worn paths, rustling, aroma, death scent, shelter).
    let fld = textureSampleLevel(fields_tex, lin, cuv, 0.0);
    if (fld.a > 0.005) {
        rgb = mix(rgb, fld.rgb, clamp(fld.a * land.a, 0.0, 0.88));
    }
    // Looking back: an old, sepia map.
    if (g.overlay.w > 0.5) {
        let l = dot(rgb, vec3<f32>(0.299, 0.587, 0.114));
        rgb = mix(rgb, vec3<f32>(l * 1.04 + 0.03, l * 0.95 + 0.02, l * 0.78), 0.75);
    }
    // Keep ink crisp when magnified beyond the painted resolution.
    // Firm up soft baked lines a little (more when magnified) without breaking thin ones.
    // Magnified, the soft baked lines become an iso-contour at their middle, so they
    // stay their true width and crisp instead of blurring or bloating.
    let mag = clamp(scale / g.camera.w, 1.0, 8.0);
    let half_w = 0.32 / mag;
    ink.a = smoothstep(0.36 - half_w, 0.36 + half_w, ink.a) * 0.92;
    rgb = mix(rgb, ink.rgb, clamp(ink.a, 0.0, 1.0));
    // Like an old chart, the sea dissolves into bare paper toward and beyond the map's edge.
    let edge = min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y)) * max(g.map.x, g.map.y);
    let fade = 1.0 - smoothstep(-45.0, 10.0, edge);
    rgb = mix(rgb, PAPER * 0.985, fade);
    // Paper grain, fixed to the map so it travels with the land.
    let n = vnoise(world * 9.0) * 0.5 + vnoise(world * 31.0) * 0.3 + vnoise(px * 0.9) * 0.2;
    let fibre = vnoise(vec2<f32>(world.x * 2.0 + world.y * 0.3, world.y * 40.0));
    rgb = rgb * (0.965 + 0.05 * n) - vec3<f32>(0.012 * smoothstep(0.7, 0.95, fibre));
    // Faint vignette.
    let q = px / g.screen.xy - 0.5;
    rgb = rgb * (1.0 - 0.18 * dot(q, q));
    return vec4<f32>(rgb, 1.0);
}

// ---------------------------------------------------------------- abundance marks

struct MarkIn {
    @location(0) pos: vec2<f32>,
    @location(1) kind: u32,
    @location(2) threshold: f32,
    @location(3) seed: f32,
};

struct MarkOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) @interpolate(flat) kind: u32,
    @location(2) alpha: f32,
    @location(3) radius_px: f32,
    @location(4) seed: f32,
};

fn corner(i: u32) -> vec2<f32> {
    var c = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    return c[i % 6u];
}

@vertex
fn vs_mark(@builtin(vertex_index) vi: u32, m: MarkIn) -> MarkOut {
    var o: MarkOut;
    let tile = vec2<i32>(floor(m.pos));
    let stock = textureLoad(stock_tex, tile, 0).r;
    let c = corner(vi);
    let visible = stock >= m.threshold && g.map.z > 0.01;
    let r = 0.17 * g.camera.z * g.screen.z;
    o.local = c;
    o.kind = m.kind;
    o.alpha = select(0.0, g.map.z, visible);
    o.radius_px = r;
    o.seed = m.seed;
    let center = world_to_clip(m.pos);
    let off = c * r / g.screen.xy * vec2<f32>(2.0, -2.0);
    o.pos = select(vec4<f32>(2.0, 2.0, 2.0, 1.0), vec4<f32>(center + off, 0.0, 1.0), visible);
    return o;
}

fn sd_circle(p: vec2<f32>, c: vec2<f32>, r: f32) -> f32 {
    return length(p - c) - r;
}

fn sd_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0);
    return length(pa - ba * h);
}

fn fill(d: f32, aa: f32) -> f32 {
    return 1.0 - smoothstep(-aa, aa, d);
}

// Premultiplied fill with an ink outline.
fn inked(d: f32, aa: f32, colour: vec3<f32>, outline: f32) -> vec4<f32> {
    let body = fill(d, aa);
    let edge = fill(abs(d) - outline, aa);
    let rgb = mix(colour, INK, edge);
    let a = max(body, edge);
    return vec4<f32>(rgb * a, a);
}

@fragment
fn fs_mark(in: MarkOut) -> @location(0) vec4<f32> {
    // A small random tilt so fields look drawn, not stamped.
    let ang = (in.seed - 0.5) * 0.7;
    let cs = cos(ang);
    let sn = sin(ang);
    let p = vec2<f32>(cs * in.local.x - sn * in.local.y, sn * in.local.x + cs * in.local.y);
    let aa = 2.0 / max(in.radius_px, 1.0);
    var col = vec4<f32>(0.0);
    if (in.kind == 0u) {
        // A grain stalk with a seed head.
        let stem = sd_segment(p, vec2<f32>(0.0, 0.9), vec2<f32>(0.05, -0.2)) - 0.07;
        let head = length((p - vec2<f32>(0.05, -0.45)) / vec2<f32>(0.22, 0.42)) - 1.0;
        let d = min(stem, head * 0.25);
        col = vec4<f32>(GRAIN, 1.0) * fill(d, aa) * 0.6;
    } else if (in.kind == 1u) {
        let d = min(sd_circle(p, vec2<f32>(-0.3, 0.15), 0.34), sd_circle(p, vec2<f32>(0.3, -0.12), 0.34));
        col = inked(d, aa, FRUIT, 0.08) * 0.75;
    } else {
        let d = (abs(p.x) + abs(p.y * 1.25)) - 0.62;
        col = inked(d, aa, ORE, 0.08) * 0.85;
    }
    return col * in.alpha;
}

// ---------------------------------------------------------------- sprites

struct SpriteIn {
    @location(0) pos: vec2<f32>,
    @location(1) pos2: vec2<f32>,
    @location(2) size: f32,
    @location(3) min_px: f32,
    @location(4) kind: u32,
    @location(5) colour: vec4<f32>,
    @location(6) param: vec4<f32>,
};

struct SpriteOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) @interpolate(flat) kind: u32,
    @location(2) colour: vec4<f32>,
    @location(3) param: vec4<f32>,
    @location(4) radius_px: f32,
    @location(5) span_px: f32,
};

const K_FIGURE: u32 = 0u;
const K_DOT: u32 = 1u;
const K_SPLAT: u32 = 2u;
const K_GATHER: u32 = 3u;
const K_GIVE: u32 = 4u;
const K_STRIKE: u32 = 5u;
const K_SIGNAL: u32 = 6u;
const K_BLOOM: u32 = 7u;
const K_DEATH: u32 = 8u;
const K_SCAR: u32 = 9u;
const K_RING: u32 = 10u;
const K_HALO: u32 = 11u;
const K_ROUTE: u32 = 12u;
const K_HATCH: u32 = 13u;

@vertex
fn vs_sprite(@builtin(vertex_index) vi: u32, s: SpriteIn) -> SpriteOut {
    var o: SpriteOut;
    let c = corner(vi);
    let px_per_tile = g.camera.z * g.screen.z;
    let r = max(s.size * px_per_tile, s.min_px * g.screen.z);
    o.kind = s.kind;
    o.colour = s.colour;
    o.param = s.param;
    o.radius_px = r;
    if (s.kind == K_GIVE || s.kind == K_ROUTE) {
        // A quad from giver to recipient, tall enough for the arc.
        let a = (s.pos - g.camera.xy) * px_per_tile;
        let b = (s.pos2 - g.camera.xy) * px_per_tile;
        let d = b - a;
        let len = max(length(d), 1.0);
        let dir = d / len;
        let n = vec2<f32>(-dir.y, dir.x);
        let h = len * 0.45 + r;
        let along = (c.x * 0.5 + 0.5) * (len + 2.0 * r) - r;
        let across = c.y * h;
        let p = a + dir * along + n * across + g.screen.xy * 0.5;
        o.pos = vec4<f32>(p.x / g.screen.x * 2.0 - 1.0, 1.0 - p.y / g.screen.y * 2.0, 0.0, 1.0);
        o.local = vec2<f32>(along, across);
        o.span_px = len;
        return o;
    }
    let center = world_to_clip(s.pos);
    let off = c * r / g.screen.xy * vec2<f32>(2.0, -2.0);
    o.pos = vec4<f32>(center + off, 0.0, 1.0);
    o.local = c;
    o.span_px = 0.0;
    return o;
}

fn dash(token: u32, angle: f32) -> f32 {
    let f = fract(angle / 6.2831853 + 1.0);
    switch token {
        case 1u: { return 1.0; }
        case 2u: { return step(fract(f * 6.0), 0.7); }
        case 3u: { let k = fract(f * 6.0); return step(k, 0.5) + step(0.65, k) * step(k, 0.75); }
        case 4u: { return step(fract(f * 16.0), 0.35); }
        case 6u: { let k = fract(f * 5.0); return step(k, 0.45) + step(0.55, k) * step(k, 0.62) + step(0.72, k) * step(k, 0.79); }
        case 7u: { return step(fract(f * 6.0), 0.16); }
        default: { return 1.0; }
    }
}

@fragment
fn fs_sprite(in: SpriteOut) -> @location(0) vec4<f32> {
    let p = in.local;
    let aa = 1.6 / max(in.radius_px, 1.0);
    let a0 = in.colour.a;
    let t = in.param.x;
    var o = vec4<f32>(0.0);
    switch in.kind {
        case 0u: { // figure: head and cloak, filled with lineage hue, inked
            let head = sd_circle(p, vec2<f32>(0.0, -0.48), 0.3);
            let y = clamp((p.y + 0.12) / 0.95, 0.0, 1.0);
            let hw = mix(0.26, 0.58, y);
            let body = max(abs(p.x) - hw, max(-(p.y + 0.12), p.y - 0.85));
            let d = min(head, body);
            o = inked(d, aa, in.colour.rgb, 0.11);
        }
        case 1u: { // dot
            o = inked(length(p) - 0.78, aa, in.colour.rgb, 0.2);
        }
        case 2u: { // density splat
            let r2 = min(dot(p, p), 1.0);
            // Gaussian shifted to reach exactly zero at the quad's edge (no visible seams).
            let a = max(exp(-3.5 * r2) - 0.0302, 0.0) / 0.9698;
            o = vec4<f32>(in.colour.rgb * a, a);
        }
        case 3u: { // gather: a little sheaf
            var d = sd_segment(p, vec2<f32>(0.0, 0.7), vec2<f32>(-0.45, -0.55));
            d = min(d, sd_segment(p, vec2<f32>(0.0, 0.7), vec2<f32>(0.0, -0.7)));
            d = min(d, sd_segment(p, vec2<f32>(0.0, 0.7), vec2<f32>(0.45, -0.55)));
            d = min(d, sd_segment(p, vec2<f32>(-0.3, 0.2), vec2<f32>(0.3, 0.2)));
            let a = fill(d - 0.09, aa) * (1.0 - t) * smoothstep(0.0, 0.15, t);
            o = vec4<f32>(in.colour.rgb * a, a);
        }
        case 4u: { // give: an arc from giver to recipient with a travelling bead
            let len = in.span_px;
            let u = clamp(p.x / len, 0.0, 1.0);
            let bulge = len * 0.28;
            let curve = -4.0 * bulge * u * (1.0 - u);
            let w = max(1.0, in.radius_px * 0.12);
            let line = 1.0 - smoothstep(w * 0.5, w * 1.5, abs(p.y - curve));
            let inside = step(0.0, p.x) * step(p.x, len);
            let fade = (1.0 - smoothstep(0.7, 1.0, t)) * smoothstep(0.0, 0.1, t);
            let la = line * inside * 0.55 * fade;
            let bt = clamp(t * 1.25, 0.0, 1.0);
            let bead_c = vec2<f32>(bt * len, -4.0 * bulge * bt * (1.0 - bt));
            let br = max(2.5, in.radius_px * 0.45);
            let ba = fill(length(p - bead_c) - br, 1.2) * fade;
            let rgb = mix(INK_SOFT, in.colour.rgb, 0.7);
            let a = max(la, ba);
            o = vec4<f32>(mix(rgb, in.colour.rgb, ba) * a, a);
        }
        case 5u: { // strike: a sharp ink burst
            let ang = atan2(p.y, p.x);
            let spikes = pow(abs(cos(ang * 4.0 + in.param.y)), 6.0);
            let grow = 0.35 + 0.65 * smoothstep(0.0, 0.3, t);
            let d = length(p) - (0.22 + 0.55 * spikes) * grow;
            let a = (1.0 - smoothstep(0.55, 1.0, t));
            o = inked(d, aa, in.colour.rgb, 0.06) * a;
        }
        case 6u: { // signal ripple, dash pattern by token
            let token = u32(in.param.y);
            let ang = atan2(p.y, p.x);
            var rr = 0.2 + t * 0.75;
            if (token == 8u) { rr = rr + sin(ang * 9.0) * 0.035; }
            var d = abs(length(p) - rr) - 0.035;
            if (token == 5u) { d = min(d, abs(length(p) - (rr - 0.13)) - 0.03); }
            let a = fill(d, aa) * dash(token, ang) * (1.0 - t) * 0.9;
            o = vec4<f32>(INK_SOFT * a, a);
        }
        case 7u: { // birth: a small bloom
            let ang = atan2(p.y, p.x);
            let open = smoothstep(0.0, 0.4, t);
            let d = length(p) - (0.15 + 0.5 * open * abs(cos(ang * 2.5)));
            let a = 1.0 - smoothstep(0.6, 1.0, t);
            o = inked(d, aa, mix(in.colour.rgb, PAPER, 0.25), 0.06) * a;
        }
        case 8u: { // death: a mark that sinks and fades
            let q = p - vec2<f32>(0.0, -0.3 + t * 0.6);
            let d = min(sd_segment(q, vec2<f32>(0.0, -0.45), vec2<f32>(0.0, 0.45)),
                        sd_segment(q, vec2<f32>(-0.3, -0.15), vec2<f32>(0.3, -0.15))) - 0.07;
            let a = fill(d, aa) * (1.0 - t);
            o = vec4<f32>(INK * a, a);
        }
        case 9u: { // scar: where blood was spilled, fading over days
            let ang = atan2(p.y, p.x);
            let wob = vnoise(vec2<f32>(ang * 2.0 + in.param.y, in.param.y)) * 0.35;
            var d = length(p) - (0.32 + wob);
            d = min(d, sd_circle(p, vec2<f32>(0.6, -0.35), 0.1));
            d = min(d, sd_circle(p, vec2<f32>(-0.55, 0.45), 0.07));
            let a = fill(d, aa) * in.param.x * 0.75;
            o = vec4<f32>(BLOOD * a, a);
        }
        case 10u: { // selection ring
            let d = abs(length(p) - 0.82) - 0.07;
            let a = fill(d, aa);
            o = vec4<f32>(INK * a, a);
        }
        case 12u: { // trade route: a steady ink line along the same arc as gifts
            let len = in.span_px;
            let u = clamp(p.x / len, 0.0, 1.0);
            let bulge = len * 0.28;
            let curve = -4.0 * bulge * u * (1.0 - u);
            let w = max(0.8, in.param.y);
            let line = 1.0 - smoothstep(w * 0.5, w * 0.5 + 1.2, abs(p.y - curve));
            let inside = step(0.0, p.x) * step(p.x, len);
            let a = line * inside * 0.75;
            o = vec4<f32>(in.colour.rgb * a, a);
        }
        case 13u: { // war front: hatching
            let d = (p.x + p.y) * 3.0;
            let stripe = 1.0 - smoothstep(0.2, 0.45, abs(fract(d) - 0.5));
            let edge = 1.0 - smoothstep(0.75, 1.0, max(abs(p.x), abs(p.y)));
            let a = stripe * edge * 0.8;
            o = vec4<f32>(BLOOD * a, a);
        }
        default: { // halo for relatives
            let r = length(p);
            let a = exp(-pow((r - 0.7) / 0.18, 2.0)) * 0.75;
            o = vec4<f32>(in.colour.rgb * a, a);
        }
    }
    return o * a0;
}
