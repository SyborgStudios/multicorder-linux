// Videoeffekte (Mac: `VideoEffect.swift`, `FilterLooks.swift`): Spiegeln, Farb-Looks, Overlays.
// Eingangstextur ist sRGB (Abtasten liefert linear), Ziel ebenso. Kurven und Sättigung wirken
// wie in Foto-Apps auf gamma-kodierten Werten.

struct Fx {
    curve0: vec4<f32>,     // Tonkurve bei 0, ¼, ½, ¾
    curve1: vec4<f32>,     // x = Tonkurve bei 1, y = Sättigung, z = Lebendigkeit, w = Wärme
    look: vec4<f32>,       // x = Vignette, y = Mono (0 aus, 1 an), z = Intensität, w = Crisp-Polynom (0/1)
    flags: vec4<f32>,      // x = Eingang spiegeln, y = Look an, z = Overlay-Deckkraft, w = –
    overlay: vec4<f32>,    // Overlay-Rechteck (normiert x, y, w, h)
};

@group(0) @binding(0) var<uniform> fx: Fx;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var ovl: texture_2d<f32>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) i: u32) -> VsOut {
    let c = array<vec2<f32>, 3>(vec2(0.0, 0.0), vec2(2.0, 0.0), vec2(0.0, 2.0))[i];
    var o: VsOut;
    o.pos = vec4(c.x * 2.0 - 1.0, 1.0 - c.y * 2.0, 0.0, 1.0);
    o.uv = c;
    return o;
}

fn to_gamma(c: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3(0.0031308));
}
fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3(2.4)), c / 12.92, c <= vec3(0.04045));
}

// The five points of the curve are read straight from the uniform: an array built here and
// indexed by a computed value fails to compile on Intel's Vulkan driver (Mesa ANV).
fn curve(x: f32) -> f32 {
    let t = clamp(x, 0.0, 1.0) * 4.0;
    let i = min(u32(t), 3u);
    let f = t - f32(i);
    let lo = fx.curve0[i];
    let hi = select(fx.curve0[min(i + 1u, 3u)], fx.curve1.x, i == 3u);
    return mix(lo, hi, f);
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3(0.2126, 0.7152, 0.0722));
}

fn apply_look(lin: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    // Wärme auf linearen Werten (Mac: CIColorMatrix)
    let a = fx.curve1.w;
    var c = lin * vec3(1.0 + a, 1.0 + a * 0.15, 1.0 - a * 1.4);
    var g = to_gamma(clamp(c, vec3(0.0), vec3(1.0)));
    if (fx.look.y > 0.5) {
        let y = luma(g);
        g = vec3(y);
    } else {
        // Lebendigkeit: wenig gesättigte Farben stärker anheben
        let y = luma(g);
        let sat = (max(g.r, max(g.g, g.b)) - min(g.r, min(g.g, g.b)));
        g = mix(vec3(y), g, 1.0 + fx.curve1.z * (1.0 - sat));
        g = mix(vec3(luma(g)), g, fx.curve1.y);
    }
    g = vec3(curve(g.r), curve(g.g), curve(g.b));
    if (fx.look.w > 0.5) {
        // Crisp: kühle Schatten, warmes Licht
        g = vec3(0.97 * g.r + 0.03 * g.r * g.r, 0.01 + 0.99 * g.g, 0.05 + 0.95 * g.b);
    }
    var out = to_linear(clamp(g, vec3(0.0), vec3(1.0)));
    // Vignette
    let d = length((uv - vec2(0.5)) * vec2(1.0, 1.0)) / 0.7071;
    out = out * clamp(1.0 - fx.look.x * d * d * 0.85, 0.0, 1.0);
    return out;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    var uv = in.uv;
    if (fx.flags.x > 0.5) {
        uv.x = 1.0 - uv.x;
    }
    var c = textureSampleLevel(src, samp, uv, 0.0).rgb;
    if (fx.flags.y > 0.5) {
        c = mix(c, apply_look(c, in.uv), fx.look.z);
    }
    // Overlay (vormultipliertes Alpha) in seinem Rechteck
    let r = fx.overlay;
    if (fx.flags.z > 0.0 && in.uv.x >= r.x && in.uv.y >= r.y && in.uv.x <= r.x + r.z && in.uv.y <= r.y + r.w) {
        let ouv = (in.uv - r.xy) / r.zw;
        let o = textureSampleLevel(ovl, samp, ouv, 0.0);
        let a = o.a * fx.flags.z;
        c = c * (1.0 - a) + o.rgb * a;
    }
    return vec4(c, 1.0);
}
