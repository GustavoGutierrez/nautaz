// Spec 054: agent activity glow over one page panel (window only, never in the OSR frame).
// Every color comes from the uniform block (the `agent_activity_glow.colors` preferences,
// defaults from nautaz_theme::AGENT_GLOW); this file holds none. The animated curves are
// computed on the CPU (agent_glow_model.rs, unit-tested) and only sampled here.

struct Glow {
    // Page rect in framebuffer pixels: x, y, w, h.
    rect: vec4<f32>,
    primary: vec4<f32>,
    secondary: vec4<f32>,
    ambient: vec4<f32>,
    dots: vec4<f32>,
    highlight: vec4<f32>,
    // alpha (intensity × fade × breathing), spread px, blur px, on.
    halo: vec4<f32>,
    // radius px, spacing px, alpha (opacity × fade), on.
    dot: vec4<f32>,
    // x: 1 when the framebuffer is sRGB (linear blending); y: how far the dots turn
    // toward the highlight under the halo (0 over a light page: they keep their contrast).
    misc: vec4<f32>,
    reach: array<vec4<f32>, 8>,
    bright: array<vec4<f32>, 8>,
};

@group(0) @binding(0) var<uniform> u: Glow;

const POINTS: f32 = 32.0;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    // One triangle that covers the viewport (the panel rect); the scissor clips it.
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}

fn pick(v: vec4<f32>, k: u32) -> f32 {
    if k == 0u { return v.x; }
    if k == 1u { return v.y; }
    if k == 2u { return v.z; }
    return v.w;
}

// Point i of the closed curve `which` (0 = reach, 1 = bright).
fn curve_at(which: u32, i: u32) -> f32 {
    if which == 0u {
        return pick(u.reach[i / 4u], i % 4u);
    }
    return pick(u.bright[i / 4u], i % 4u);
}

// Smooth (cosine) interpolation of a closed curve at perimeter coordinate s in [0, 1).
fn sample(which: u32, s: f32) -> f32 {
    let f = fract(s) * POINTS;
    let i0 = u32(floor(f)) % 32u;
    let i1 = (i0 + 1u) % 32u;
    let t = f - floor(f);
    let w = 0.5 - 0.5 * cos(t * 3.14159265);
    return mix(curve_at(which, i0), curve_at(which, i1), w);
}

struct Edge {
    // Inward tail (0–1), bright rim (0–1).
    tail: f32,
    rim: f32,
};

fn edge(d: f32, s: f32) -> Edge {
    let reach = sample(0u, s);
    let bright = sample(1u, s);
    let extent = max(u.halo.y * reach, 1.0);
    let blur = max(u.halo.z, 1.0);
    var e: Edge;
    // The tail reaches `extent` px inward (Gaussian); the rim is a thin line softened by
    // the blur radius. Both scale with the local brightness of the wave.
    e.tail = bright * exp(-0.5 * pow(d / (extent * 0.5), 2.0));
    e.rim = bright * exp(-0.5 * pow(d / (blur * 0.35), 2.0));
    return e;
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return pow(c, vec3<f32>(2.2));
}

@fragment
fn fs_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let local = position.xy - u.rect.xy;
    let w = max(u.rect.z, 1.0);
    let h = max(u.rect.w, 1.0);
    let perimeter = 2.0 * (w + h);
    let x = clamp(local.x, 0.0, w);
    let y = clamp(local.y, 0.0, h);
    // Distance to each edge and the perimeter coordinate of its projection (clockwise
    // from the top left corner, as the CPU curves).
    let top = edge(y, x / perimeter);
    let right = edge(w - x, (w + y) / perimeter);
    let bottom = edge(h - y, (w + h + (w - x)) / perimeter);
    let left = edge(x, (2.0 * w + h + (h - y)) / perimeter);
    // Screen-combine the edges so corners glow without doubling.
    let tail = 1.0 - (1.0 - top.tail) * (1.0 - right.tail) * (1.0 - bottom.tail) * (1.0 - left.tail);
    let rim = 1.0 - (1.0 - top.rim) * (1.0 - right.rim) * (1.0 - bottom.rim) * (1.0 - left.rim);
    // The far tail fades faster than linear so the page center keeps no haze.
    let field = clamp(0.5 * pow(tail, 1.4) + 0.5 * rim, 0.0, 1.0);

    // Halo: ambient only at the faint far tail, primary body brightening toward the
    // secondary where the wave is strong, luminous rim, highlight on the crests.
    var color = mix(u.ambient.rgb, u.primary.rgb, smoothstep(0.0, 0.35, tail));
    color = mix(color, u.secondary.rgb, smoothstep(0.35, 1.0, tail) * 0.7);
    color = mix(color, u.secondary.rgb, smoothstep(0.1, 0.8, rim));
    color = mix(color, u.highlight.rgb, smoothstep(0.7, 1.0, rim) * 0.5);
    let halo_a = clamp(u.halo.x * field * u.halo.w, 0.0, 1.0);

    // Micro-dots: a fixed grid anchored to the page corner; their light follows the halo.
    let spacing = max(u.dot.y, 1.0);
    // Each dot is centred on a whole pixel (the page corner can be fractional),
    // so a small dot stays round instead of smearing over two pixel rows.
    let grid = position.xy - floor(u.rect.xy);
    let id = floor(grid / spacing);
    let center = floor((id + vec2<f32>(0.5)) * spacing) + vec2<f32>(0.5);
    let coverage = 1.0 - smoothstep(u.dot.x - 0.4, u.dot.x + 0.8, length(grid - center));
    // A stable per-dot variation (hash of the cell), never animated.
    let jitter = fract(sin(dot(id, vec2<f32>(12.9898, 78.233))) * 43758.5453);
    // Visible over the whole page (at `opacity` × 0.6), brightest under the halo.
    let dot_light = (0.6 + 0.4 * field) * (0.85 + 0.15 * jitter);
    let dot_a = clamp(u.dot.z * coverage * dot_light * u.dot.w, 0.0, 1.0);
    let dot_color = mix(u.dots.rgb, u.highlight.rgb, field * u.misc.y);

    var halo_rgb = color;
    var dot_rgb = dot_color;
    if u.misc.x > 0.5 {
        halo_rgb = to_linear(halo_rgb);
        dot_rgb = to_linear(dot_rgb);
    }
    // Premultiplied: the dot over the halo.
    let rgb = dot_rgb * dot_a + halo_rgb * halo_a * (1.0 - dot_a);
    let a = dot_a + halo_a * (1.0 - dot_a);
    return vec4<f32>(rgb, a);
}
