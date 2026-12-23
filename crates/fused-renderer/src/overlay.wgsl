struct Viewport {
    size: vec2f,
    density: f32,
    // 1 if the GPU mixes colors by the amount of light.
    linear: f32,
}

@group(0) @binding(0) var<uniform> viewport: Viewport;
@group(0) @binding(1) var atlas: texture_2d<f32>;

struct Instance {
    // Left, top, right, bottom in pixels.
    @location(0) area: vec4f,
    @location(1) clip: vec4f,
    // A second clip with round corners. Its radius is in detail.w. A negative
    // radius here and below cuts the corners straight.
    @location(2) round: vec4f,
    @location(3) color: vec4f,
    // Atlas position of a glyph, or corner radius and stroke width.
    // The third value is 1 for glyphs and 0 for rectangles.
    @location(4) detail: vec4f,
}

struct Varying {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) area: vec4f,
    @location(1) @interpolate(flat) clip: vec4f,
    @location(2) @interpolate(flat) round: vec4f,
    @location(3) @interpolate(flat) color: vec4f,
    @location(4) @interpolate(flat) detail: vec4f,
}

@vertex
fn vertex(@builtin(vertex_index) index: u32, instance: Instance) -> Varying {
    // Whole pixels that the visible part touches.
    let low = floor(max(instance.area.xy, instance.clip.xy));
    let high = max(ceil(min(instance.area.zw, instance.clip.zw)), low);
    let corner = vec2f(f32(index & 1u), f32(index >> 1u));
    let place = mix(low, high, corner) / viewport.size;
    var out: Varying;
    out.position = vec4f(place.x * 2.0 - 1.0, 1.0 - place.y * 2.0, 0.0, 1.0);
    out.area = instance.area;
    out.clip = instance.clip;
    out.round = instance.round;
    out.color = instance.color;
    out.detail = instance.detail;
    return out;
}

// Part of the pixel around `p` that lies inside the area.
fn inside(p: vec2f, area: vec4f) -> f32 {
    let size = clamp(min(p + 0.5, area.zw) - max(p - 0.5, area.xy), vec2f(0.0), vec2f(1.0));
    return size.x * size.y;
}

fn inside_round(p: vec2f, area: vec4f, radius: f32) -> f32 {
    let half_size = max((area.zw - area.xy) * 0.5, vec2f(0.0));
    let r = min(abs(radius), min(half_size.x, half_size.y));
    let q = abs(p - (area.xy + area.zw) * 0.5) - half_size + r;
    if r <= 0.0 || q.x <= 0.0 || q.y <= 0.0 {
        return inside(p, area);
    }
    if radius < 0.0 {
        return min(inside(p, area), clamp(0.5 - (q.x + q.y - r) * 0.70710678, 0.0, 1.0));
    }
    return clamp(0.5 - (length(q) - r), 0.0, 1.0);
}

// Pixels are mixed in sRGB. Mixed by the amount of light, half covered pixels
// would be brighter: light text on dark would look bolder and dark text on
// light thinner. Follow that model as far as Windows does.
const GAMMA: f32 = 1.4;
const CONTRAST: f32 = 1.0;
const LINEAR_DARK_GAMMA: f32 = 1.8;

fn correct(raw: f32, color: f32) -> f32 {
    let coverage = pow(raw, 1.0 / viewport.density);
    if viewport.linear == 1.0 {
        // Mixed by the amount of light, dark letters on a light background
        // look faded. Light letters need no change.
        let dark = 1.0 - pow(1.0 - coverage, LINEAR_DARK_GAMMA);
        return mix(coverage, dark, saturate(1.0 - 1.5 * color));
    }
    let light = pow(coverage, 1.0 / GAMMA);
    let dark = 1.0 - pow(1.0 - coverage, 1.0 / GAMMA);
    let a = mix(dark, light, color);
    let contrast = CONTRAST * (1.0 - color);
    return a * (contrast + 1.0) / (a * contrast + 1.0);
}

fn to_linear(color: vec3f) -> vec3f {
    let low = color / 12.92;
    let high = pow((color + 0.055) / 1.055, vec3f(2.4));
    return select(high, low, color <= vec3f(0.04045));
}

fn shade(in: Varying, channel: u32) -> vec4f {
    let p = in.position.xy;
    var alpha = inside(p, in.clip) * inside_round(p, in.round, in.detail.w) * in.color.a;
    if in.detail.z == 1.0 {
        let texel = vec2i(floor(p - in.area.xy) + in.detail.xy);
        alpha *= correct(textureLoad(atlas, texel, 0)[channel], in.color[channel]);
    } else {
        let stroke = in.detail.y;
        var cover = inside_round(p, in.area, in.detail.x);
        if stroke > 0.0 {
            let inner = in.area + vec4f(stroke, stroke, -stroke, -stroke);
            if all(inner.xy < inner.zw) {
                // A straight cut moves less than the sides.
                var radius = max(in.detail.x - stroke, 0.0);
                if in.detail.x < 0.0 {
                    radius = min(in.detail.x + stroke * 0.58578644, 0.0);
                }
                cover -= inside_round(p, inner, radius);
            }
        }
        alpha *= clamp(cover, 0.0, 1.0);
    }
    if viewport.linear == 1.0 {
        return vec4f(to_linear(in.color.rgb), alpha);
    }
    return vec4f(in.color.rgb, alpha);
}

@fragment
fn red(in: Varying) -> @location(0) vec4f {
    return shade(in, 0u);
}

@fragment
fn green(in: Varying) -> @location(0) vec4f {
    return shade(in, 1u);
}

@fragment
fn blue(in: Varying) -> @location(0) vec4f {
    return shade(in, 2u);
}
