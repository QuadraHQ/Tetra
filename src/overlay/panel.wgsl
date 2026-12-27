struct Panel {
    origin: vec2<f32>,
    scale: f32,
    linear_target: u32,
    width: u32,
    height: u32,
    pixels: array<u32>,
}

@group(0) @binding(0) var<storage, read> panel: Panel;

@vertex
fn cover(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}

fn texel(at: vec2<i32>) -> vec4<f32> {
    if at.x < 0 || at.y < 0 || at.x >= i32(panel.width) || at.y >= i32(panel.height) {
        return vec4<f32>(0.0);
    }
    let color = unpack4x8unorm(panel.pixels[u32(at.y) * panel.width + u32(at.x)]);
    return vec4<f32>(color.rgb * color.a, color.a);
}

fn to_linear(color: vec3<f32>) -> vec3<f32> {
    let low = color / 12.92;
    let high = pow((color + 0.055) / 1.055, vec3<f32>(2.4));
    return select(high, low, color <= vec3<f32>(0.04045));
}

@fragment
fn paint(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let at = (position.xy - panel.origin) / panel.scale - 0.5;
    let base = vec2<i32>(floor(at));
    let part = fract(at);
    let top = mix(texel(base), texel(base + vec2<i32>(1, 0)), part.x);
    let bottom = mix(texel(base + vec2<i32>(0, 1)), texel(base + vec2<i32>(1, 1)), part.x);
    let color = mix(top, bottom, part.y);
    if panel.linear_target == 0u || color.a == 0.0 {
        return color;
    }
    return vec4<f32>(to_linear(color.rgb / color.a) * color.a, color.a);
}
