// Übergänge zwischen zwei Clips einer Spur (Mac: `TransitionRenderer.swift`). Beide Bilder liegen
// schon fertig platziert in eigenen Texturen (vormultipliziert, außerhalb der Ebene durchsichtig);
// `area` ist das Rechteck der Ebene, damit ein Übergang im Bild-im-Bild-Fenster dort bleibt.

struct P {
    area: vec4<f32>,      // x, y, w, h normiert
    solid: vec4<f32>,     // Farbe für Blenden (linear)
    out_size: vec2<f32>,
    progress: f32,
    eased: f32,
    kind: f32,            // 0 Überblenden, 1 Schwarz, 2 Weiß, 3 Wischen, 4 Schieben, 5 Hereinschieben, 6 Zoom, 7 Unschärfe
    dir: f32,             // 0 links, 1 rechts, 2 oben, 3 unten
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var ta: texture_2d<f32>;
@group(0) @binding(2) var tb: texture_2d<f32>;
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

fn inside(uv: vec2<f32>) -> f32 {
    let a = p.area;
    return select(0.0, 1.0, uv.x >= a.x && uv.y >= a.y && uv.x <= a.x + a.z && uv.y <= a.y + a.w);
}

fn sa(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(ta, s, uv, 0.0) * inside(uv);
}

fn sb(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(tb, s, uv, 0.0) * inside(uv);
}

// Bewegungsrichtung in normierten Bildkoordinaten (y nach unten), eine ganze Ebene weit
fn travel() -> vec2<f32> {
    let d = i32(p.dir);
    if (d == 0) { return vec2(-p.area.z, 0.0); }
    if (d == 1) { return vec2(p.area.z, 0.0); }
    if (d == 2) { return vec2(0.0, -p.area.w); }
    return vec2(0.0, p.area.w);
}

fn over(top: vec4<f32>, bottom: vec4<f32>) -> vec4<f32> {
    return top + bottom * (1.0 - top.a);
}

fn blurred(which: i32, uv: vec2<f32>, radius_px: f32) -> vec4<f32> {
    if (radius_px < 0.5) {
        return select(sb(uv), sa(uv), which == 0);
    }
    var acc = vec4(0.0);
    var n = 0.0;
    let px = radius_px / p.out_size;
    for (var y = -3; y <= 3; y++) {
        for (var x = -3; x <= 3; x++) {
            let o = vec2(f32(x), f32(y)) / 3.0;
            if (dot(o, o) > 1.0) { continue; }
            let q = uv + o * px;
            acc += select(sb(q), sa(q), which == 0);
            n += 1.0;
        }
    }
    return acc / n;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let t = clamp(p.progress, 0.0, 1.0);
    let e = clamp(p.eased, 0.0, 1.0);
    let k = i32(p.kind);
    let a = sa(uv);
    let b = sb(uv);
    if (k == 1 || k == 2) {
        let solid = vec4(p.solid.rgb, 1.0) * inside(uv);
        if (t < 0.5) {
            return mix(a, solid, t * 2.0);
        }
        return mix(solid, b, (t - 0.5) * 2.0);
    }
    if (k == 3) {
        // weiche Kante wandert über die Ebene und gibt B frei
        let px = uv * p.out_size;
        let ar = p.area * vec4(p.out_size, p.out_size);
        let soft = max(ar.z, ar.w) * 0.04;
        let d = i32(p.dir);
        var m = 0.0;
        if (d == 1) {
            let x = ar.x - soft + (ar.z + soft) * e;
            m = clamp((x + soft - px.x) / soft, 0.0, 1.0);
        } else if (d == 0) {
            let x = ar.x + ar.z + soft - (ar.z + soft) * e;
            m = clamp((px.x - (x - soft)) / soft, 0.0, 1.0);
        } else if (d == 3) {
            let y = ar.y - soft + (ar.w + soft) * e;
            m = clamp((y + soft - px.y) / soft, 0.0, 1.0);
        } else {
            let y = ar.y + ar.w + soft - (ar.w + soft) * e;
            m = clamp((px.y - (y - soft)) / soft, 0.0, 1.0);
        }
        return mix(a, b, m);
    }
    if (k == 4 || k == 5) {
        let v = travel();
        let incoming = sb(uv + v * (1.0 - e)) * inside(uv);
        var outgoing = a;
        if (k == 4) {
            outgoing = sa(uv - v * e) * inside(uv);
        }
        return over(incoming, outgoing);
    }
    if (k == 6) {
        let c = p.area.xy + p.area.zw * 0.5;
        let oa = sa(c + (uv - c) / (1.0 + 0.35 * e)) * inside(uv);
        let ob = sb(c + (uv - c) / (1.35 - 0.35 * e)) * inside(uv);
        return mix(oa, ob, e);
    }
    if (k == 7) {
        let r = p.area.w * p.out_size.y * 0.04;
        return mix(blurred(0, uv, r * t), blurred(1, uv, r * (1.0 - t)), t);
    }
    return mix(a, b, t);
}
