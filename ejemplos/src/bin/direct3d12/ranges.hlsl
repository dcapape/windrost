// The same as `shaders.hlsl`, for the model 5.1, where resources go in ranges of registers, with
// their space, and which one is used can be known when running. `direct3d12.exe model51` uses them:
// everything comes from a table with more things than are used, so that whoever takes the wrong
// register draws something else.

struct Turn { float4 cosine_and_sine; };
struct Tint { float4 color; };

ConstantBuffer<Turn> turn : register(b3, space2);
ConstantBuffer<Tint> tints[3] : register(b2, space1);
Texture2D<float4> pictures[4] : register(t5, space3);
StructuredBuffer<uint> chosen : register(t0, space255);
SamplerState samplers[2] : register(s1, space4);
static const SamplerState repeating = samplers[chosen[1]];

struct Point
{
    float4 position : SV_Position;
    float4 color : COLOR;
    nointerpolation uint picture : PICTURE;
};

Point vertices(uint number : SV_VertexID)
{
    float2 points[3] = { float2(0, 0.8), float2(0.7, -0.6), float2(-0.7, -0.6) };
    float2 from = points[number];
    float4 by = turn.cosine_and_sine;
    Point result;
    result.position = float4(from.x * by.x - from.y * by.y, from.x * by.y + from.y * by.x, 0, 1);
    result.color = tints[NonUniformResourceIndex(number)].color;
    result.picture = chosen[0];
    return result;
}

// Only the picture 2 has something white, its left half. 1.25 falls on it if the picture is
// repeated; without repeating it, on the right one.
float4 pixels(Point from) : SV_Target
{
    float4 light = pictures[NonUniformResourceIndex(from.picture)].SampleLevel(
        repeating, float2(1.25, 0.5), 0);
    return from.color * light * pictures[2].Load(int3(0, 0, 0));
}

StructuredBuffer<uint> first : register(t3, space6);
RWStructuredBuffer<uint> parts[4] : register(u1, space7);

// Each group writes in its own part.
[numthreads(64, 1, 1)]
void compute(uint3 at : SV_DispatchThreadID)
{
    parts[NonUniformResourceIndex(at.x / 64)][at.x % 64] = at.x * at.x + first[1];
}
