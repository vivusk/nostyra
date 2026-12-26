#include <metal_stdlib>
using namespace metal;

struct VertexOut {
    float4 position [[position]];
    float2 texCoord;
};

vertex VertexOut nostyraBlitVertex(
    uint vertexId [[vertex_id]],
    // First row of the picture to draw and how much of it, as shares of its height.
    constant float2 &rows [[buffer(0)]]
) {
    constexpr float2 positions[4] = {
        float2(-1.0, -1.0),
        float2( 1.0, -1.0),
        float2(-1.0,  1.0),
        float2( 1.0,  1.0),
    };
    constexpr float2 texCoords[4] = {
        float2(0.0, 1.0),
        float2(1.0, 1.0),
        float2(0.0, 0.0),
        float2(1.0, 0.0),
    };
    VertexOut out;
    out.position = float4(positions[vertexId], 0.0, 1.0);
    out.texCoord = float2(texCoords[vertexId].x, rows.x + texCoords[vertexId].y * rows.y);
    return out;
}

fragment float4 nostyraBlitFragment(
    VertexOut in [[stage_in]],
    texture2d<float> source [[texture(0)]],
    sampler nearestSampler [[sampler(0)]]
) {
    return source.sample(nearestSampler, in.texCoord);
}
