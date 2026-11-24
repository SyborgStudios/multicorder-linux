// Hintergrund weichzeichnen oder ersetzen (Mac: `BackgroundEffect.swift`).
// Durchläufe: small (256×144 fürs Modell), prep (Hintergrund ohne Person, Viertelauflösung),
// blur (Gauß, waagerecht/senkrecht), final (zusammensetzen).

struct P {
    // xy = Richtung × Texelgröße (blur), z = Sigma in Texeln, w = Modus (0 weich, 1 Bild)
    a: vec4<f32>,
    // xy = Seitenverhältnis-Ausgleich für das Bild (cover), zw = Versatz
    b: vec4<f32>,
};

@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var t0: texture_2d<f32>;
@group(0) @binding(2) var t1: texture_2d<f32>;
@group(0) @binding(3) var s: sampler;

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

// Für das Modell: kleines Bild mit gamma-kodierten Werten (wie eine Bilddatei)
@fragment
fn fs_small(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSampleLevel(t0, s, in.uv, 0.0).rgb;
    return vec4(to_gamma(c), 1.0);
}

// Hintergrund ohne Person: Farbe × (1 − Maske), Gewicht in Alpha
@fragment
fn fs_prep(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSampleLevel(t0, s, in.uv, 0.0).rgb;
    let m = textureSampleLevel(t1, s, in.uv, 0.0).r;
    let w = 1.0 - m;
    return vec4(c * w, w);
}

@fragment
fn fs_blur(in: VsOut) -> @location(0) vec4<f32> {
    let sigma = max(p.a.z, 0.5);
    let r = i32(ceil(sigma * 2.5));
    var acc = vec4(0.0);
    var wsum = 0.0;
    for (var k = -r; k <= r; k++) {
        let w = exp(-0.5 * f32(k * k) / (sigma * sigma));
        acc += textureSampleLevel(t0, s, in.uv + p.a.xy * f32(k), 0.0) * w;
        wsum += w;
    }
    return acc / wsum;
}

@fragment
fn fs_final(in: VsOut) -> @location(0) vec4<f32> {
    let src = textureSampleLevel(t0, s, in.uv, 0.0).rgb;
    let m = smoothstep(0.25, 0.75, textureSampleLevel(t1, s, in.uv, 0.0).r);
    return vec4(src * m, m);
}

// Hintergrund für das Zusammensetzen: weichgezeichnet (normiert) oder Bild (cover)
@fragment
fn fs_background(in: VsOut) -> @location(0) vec4<f32> {
    if (p.a.w > 0.5) {
        let uv = (in.uv - vec2(0.5)) * p.b.xy + vec2(0.5);
        return vec4(textureSampleLevel(t0, s, uv, 0.0).rgb, 1.0);
    }
    let b = textureSampleLevel(t0, s, in.uv, 0.0);
    // Wo nur Person war (Gewicht ~0), bleibt der Rand der Unschärfe erhalten
    let c = b.rgb / max(b.a, 0.02);
    return vec4(c, 1.0);
}
