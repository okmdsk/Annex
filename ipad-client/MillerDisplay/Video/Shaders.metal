#include <metal_stdlib>
using namespace metal;

struct VertexOut {
    float4 position [[position]];
    float2 texCoord;
};

struct QuadUniforms {
    float2 scale;
};

vertex VertexOut vertex_passthrough(
    uint vertexID [[vertex_id]],
    constant QuadUniforms &uniforms [[buffer(0)]]
) {
    // Triangle strip quad: bottom-left, bottom-right, top-left, top-right
    const float2 positions[4] = {
        float2(-1.0, -1.0),
        float2( 1.0, -1.0),
        float2(-1.0,  1.0),
        float2( 1.0,  1.0)
    };
    const float2 texCoords[4] = {
        float2(0.0, 1.0),
        float2(1.0, 1.0),
        float2(0.0, 0.0),
        float2(1.0, 0.0)
    };

    VertexOut out;
    out.position = float4(positions[vertexID] * uniforms.scale, 0.0, 1.0);
    out.texCoord = texCoords[vertexID];
    return out;
}

// BT.709 video-range NV12 (Y + CbCr bi-planar) -> RGB
fragment float4 fragment_nv12_bt709(
    VertexOut in [[stage_in]],
    texture2d<float, access::sample> yTex [[texture(0)]],
    texture2d<float, access::sample> cbcrTex [[texture(1)]]
) {
    constexpr sampler texSampler(mag_filter::linear, min_filter::linear, address::clamp_to_edge);

    float y = yTex.sample(texSampler, in.texCoord).r;
    float2 cbcr = cbcrTex.sample(texSampler, in.texCoord).rg;

    float yScaled = (y - (16.0 / 255.0)) * (255.0 / 219.0);
    float u = cbcr.x - 0.5;
    float v = cbcr.y - 0.5;

    // BT.709 limited-range conversion matrix
    float r = yScaled + 1.5748 * v;
    float g = yScaled - 0.1873 * u - 0.4681 * v;
    float b = yScaled + 1.8556 * u;

    return float4(clamp(float3(r, g, b), 0.0, 1.0), 1.0);
}
