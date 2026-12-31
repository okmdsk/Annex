#include <metal_stdlib>
using namespace metal;

struct VertexOut {
    float4 position [[position]];
    float2 texCoord;
};

struct QuadUniforms {
    float2 scale;
};

struct CursorUniforms {
    float2 videoSize;
    float2 cursorOrigin;
    float2 cursorSize;
    uint visible;
    uint format; // 0 = BGRA straight alpha, 1 = BGRA masked (a > 0.75 opaque, a > 0.25 XOR)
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

// BT.709 video-range NV12 (Y + CbCr bi-planar) -> RGB with single-pass remote cursor compositing
fragment float4 fragment_nv12_bt709(
    VertexOut in [[stage_in]],
    texture2d<float, access::sample> yTex [[texture(0)]],
    texture2d<float, access::sample> cbcrTex [[texture(1)]],
    texture2d<float, access::sample> cursorTex [[texture(2)]],
    constant CursorUniforms &cursor [[buffer(0)]]
) {
    constexpr sampler texSampler(mag_filter::linear, min_filter::linear, address::clamp_to_edge);
    constexpr sampler nearestSampler(mag_filter::nearest, min_filter::nearest, address::clamp_to_edge);

    float y = yTex.sample(texSampler, in.texCoord).r;
    float2 cbcr = cbcrTex.sample(texSampler, in.texCoord).rg;

    float yScaled = (y - (16.0 / 255.0)) * (255.0 / 219.0);
    float u = cbcr.x - 0.5;
    float v = cbcr.y - 0.5;

    // BT.709 limited-range conversion matrix
    float3 rgb = clamp(float3(
        yScaled + 1.5748 * v,
        yScaled - 0.1873 * u - 0.4681 * v,
        yScaled + 1.8556 * u
    ), 0.0, 1.0);

    if (cursor.visible != 0 && cursor.cursorSize.x > 0.0 && cursor.cursorSize.y > 0.0) {
        float2 videoPos = in.texCoord * cursor.videoSize;
        float2 localPos = (videoPos - cursor.cursorOrigin) / cursor.cursorSize;
        if (localPos.x >= 0.0 && localPos.x < 1.0 && localPos.y >= 0.0 && localPos.y < 1.0) {
            if (cursor.format == 0) {
                float4 c = cursorTex.sample(texSampler, localPos);
                rgb = mix(rgb, c.rgb, c.a);
            } else {
                float4 c = cursorTex.sample(nearestSampler, localPos);
                if (c.a > 0.75) {
                    rgb = c.rgb;
                } else if (c.a > 0.25) {
                    uint3 bg = uint3(clamp(round(rgb * 255.0), 0.0, 255.0));
                    uint3 fg = uint3(clamp(round(c.rgb * 255.0), 0.0, 255.0));
                    rgb = float3(bg ^ fg) / 255.0;
                }
            }
        }
    }

    return float4(rgb, 1.0);
}
