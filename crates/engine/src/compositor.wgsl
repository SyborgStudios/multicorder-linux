// Eine Ebene zeichnen (Mac: `Compositor.swift`): Ausschnitt, Füllen/Einpassen, Spiegeln,
// abgerundete Ecken und Deckkraft. Koordinaten der Ebene normiert 0–1, Ursprung oben links.

struct Layer {
    frame: vec4<f32>,      // x, y, w, h (normiert)
    crop: vec4<f32>,       // x, y, w, h im Quellbild (normiert)
    out_size: vec2<f32>,   // Ausgabe in Pixeln
    src_size: vec2<f32>,   // Quelle in Pixeln
    radius: f32,           // Eckenradius in Pixeln
    opacity: f32,
    fit: f32,              // 1 = einpassen, 0 = füllen
    mirror: f32,           // 1 = horizontal spiegeln
    no_signal: f32,        // 1 = kein Bild: grau
    straight: f32,         // 1 = Bild mit geradem Alpha (Overlay)
    solid: f32,            // 1 = einfarbig, Farbe (linear) in crop.xyz
    _pad2: f32,
};

@group(0) @binding(0) var<uniform> layer: Layer;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
};

@vertex
fn vs(@builtin(vertex_index) i: u32) -> VsOut {
    let corners = array<vec2<f32>, 6>(
        vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0),
        vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 1.0)
    );
    let c = corners[i];
    let p = layer.frame.xy + c * layer.frame.zw;
    var out: VsOut;
    out.pos = vec4(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
    out.local = c;
    return out;
}

fn rounded_alpha(px: vec2<f32>, size: vec2<f32>, r: f32) -> f32 {
    if (r <= 0.0) {
        return 1.0;
    }
    let q = abs(px - size * 0.5) - (size * 0.5 - vec2(r));
    let d = length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - r;
    return clamp(0.5 - d, 0.0, 1.0);
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let fsize = layer.frame.zw * layer.out_size;
    let px = in.local * fsize;
    let edge = rounded_alpha(px, fsize, layer.radius);
    if (layer.solid > 0.5) {
        return vec4(layer.crop.xyz, 1.0) * edge * layer.opacity;
    }
    if (layer.no_signal > 0.5) {
        // „Kein Signal“-Grau ist als sRGB-Wert gemeint (0,11 0,11 0,13) → linear
        return vec4(0.0116, 0.0116, 0.0152, 1.0) * edge * layer.opacity;
    }
    let csize = layer.crop.zw * layer.src_size;
    let sx = fsize.x / csize.x;
    let sy = fsize.y / csize.y;
    var s = max(sx, sy);
    if (layer.fit > 0.5) {
        s = min(sx, sy);
    }
    let dsize = csize * s;
    let offset = (fsize - dsize) * 0.5;
    let uv_local = (px - offset) / dsize;
    if (uv_local.x < 0.0 || uv_local.y < 0.0 || uv_local.x > 1.0 || uv_local.y > 1.0) {
        discard;
    }
    var uv = layer.crop.xy + uv_local * layer.crop.zw;
    if (layer.mirror > 0.5) {
        uv.x = 1.0 - uv.x;
    }
    let color = textureSampleLevel(tex, samp, uv, 0.0);
    var a = edge * layer.opacity;
    if (layer.straight > 0.5) {
        a = a * color.a;
    }
    return vec4(color.rgb * a, a);
}
