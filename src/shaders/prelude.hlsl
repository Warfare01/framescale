// FrameScale scalers, part 1: resources, constants, vertex shader, helpers.
// Part 2 (entry points) is appended after the FSR 1 header at compile time.

Texture2D<float4> srcTex : register(t0);
Texture2D<float4> srcTex2 : register(t1);
SamplerState linSamp : register(s0);
SamplerState pointSamp : register(s1);

cbuffer Params : register(b0)
{
    float2 srcOrigin;   // top-left corner of the region to read, in texels
    float2 srcSize;     // size of that region, in texels
    float2 texSize;     // size of the whole source texture, in texels
    float2 dstSize;     // size of the viewport, in pixels
    float  sharpness;   // 0..1
    float  blend;       // 0..1, weight of the second image in PSBlend
    float2 dstOrigin;   // top-left corner of the viewport in the target, in pixels
    uint4  fsrCon0;
    uint4  fsrCon1;
    uint4  fsrCon2;
    uint4  fsrCon3;
    uint4  fsrRcasCon;
    // NVIDIA Image Scaling constants. See NisConstants() in d3d.rs.
    float4 nis0;  // detect ratio, detect threshold, min contrast ratio, ratio norm
    float4 nis1;  // contrast boost, epsilon, sharp start luma, sharp luma scale
    float4 nis2;  // sharp strength min, sharp strength scale, sharp limit min, sharp limit scale
    // FidelityFX CAS constants, from CasSetup().
    uint4  casCon0;
    uint4  casCon1;
};

struct VSOut
{
    float4 pos : SV_Position;
    float2 uv  : TEXCOORD0;
};

VSOut VSMain(uint vid : SV_VertexID)
{
    float2 t = float2((vid << 1) & 2, vid & 2);
    VSOut o;
    o.pos = float4(t * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    o.uv  = t;
    return o;
}

float2 RegionUv(float2 uv)
{
    return (srcOrigin + uv * srcSize) / texSize;
}

float Luma(float3 c)
{
    return dot(c, float3(0.2126, 0.7152, 0.0722));
}

float Sinc(float x)
{
    if (abs(x) < 1e-4) return 1.0;
    float p = 3.14159265359 * x;
    return sin(p) / p;
}

float LanczosWeight(float x, float a)
{
    if (abs(x) >= a) return 0.0;
    return Sinc(x) * Sinc(x / a);
}

float CubicWeight(float x)
{
    x = abs(x);
    if (x <= 1.0) return 1.5 * x * x * x - 2.5 * x * x + 1.0;
    if (x <  2.0) return -0.5 * x * x * x + 2.5 * x * x - 4.0 * x + 2.0;
    return 0.0;
}
