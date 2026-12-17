// The live's picture: NV12 planes to colour, BT.709 limited range (what hardware encoders
// tag HD screen captures with), drawn over the whole callback rect.

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// A triangle strip of four corners: (0,0) (1,0) (0,1) (1,1).
@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VertexOut {
    let uv = vec2<f32>(f32(index & 1u), f32(index >> 1u));
    var out: VertexOut;
    out.position = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    return out;
}

@group(0) @binding(0) var luma: texture_2d<f32>;
@group(0) @binding(1) var chroma: texture_2d<f32>;
@group(0) @binding(2) var planes: sampler;

fn bt709(uv: vec2<f32>) -> vec3<f32> {
    let y = (textureSample(luma, planes, uv).r * 255.0 - 16.0) * (1.0 / 219.0);
    let c = textureSample(chroma, planes, uv).rg * 255.0 - vec2<f32>(128.0, 128.0);
    let u = c.x * (1.0 / 224.0);
    let v = c.y * (1.0 / 224.0);
    let rgb = vec3<f32>(
        y + 1.5748 * v,
        y - 0.1873 * u - 0.4681 * v,
        y + 1.8556 * u,
    );
    return clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
}

// egui draws into a plain (gamma) framebuffer: the video's values go in as they are.
@fragment
fn fs_gamma(in: VertexOut) -> @location(0) vec4<f32> {
    return vec4<f32>(bt709(in.uv), 1.0);
}

// An sRGB framebuffer would encode on write: hand it linear values.
@fragment
fn fs_linear(in: VertexOut) -> @location(0) vec4<f32> {
    let gamma = bt709(in.uv);
    let low = gamma / 12.92;
    let high = pow((gamma + 0.055) / 1.055, vec3<f32>(2.4));
    return vec4<f32>(select(high, low, gamma <= vec3<f32>(0.04045)), 1.0);
}
