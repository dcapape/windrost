// The shaders of `direct3d12.exe`, which compiles them itself for model 5.0. They are also here
// already compiled for model 6.0, which only the compiler of Direct3D 12 does. To do it again:
//
//   dxc -T vs_6_0 -E vertices -Fo vertices.dxil shaders.hlsl
//   dxc -T ps_6_0 -E pixels -Fo pixels.dxil shaders.hlsl
//   dxc -T cs_6_0 -E compute -Fo compute.dxil shaders.hlsl

cbuffer Turn : register(b0)
{
    float4 turn; // cosine and sine
};

struct Point
{
    float4 position : SV_Position;
    float4 color : COLOR;
};

Point vertices(uint number : SV_VertexID)
{
    float2 points[3] = { float2(0, 0.8), float2(0.7, -0.6), float2(-0.7, -0.6) };
    float4 colors[3] = { float4(1, 0, 0, 1), float4(0, 1, 0, 1), float4(0, 0, 1, 1) };
    float2 from = points[number];
    Point result;
    result.position = float4(
        from.x * turn.x - from.y * turn.y, from.x * turn.y + from.y * turn.x, 0, 1);
    result.color = colors[number];
    return result;
}

float4 pixels(Point from) : SV_Target
{
    return from.color;
}

RWStructuredBuffer<uint> values : register(u0);

[numthreads(64, 1, 1)]
void compute(uint3 at : SV_DispatchThreadID)
{
    values[at.x] = at.x * at.x + 7;
}
