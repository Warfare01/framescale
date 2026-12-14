// FrameScale scalers, part 2: pixel shader entry points.
// This text is appended after third_party/ffx_fsr1.h, so the FSR macros exist.

// ---------------------------------------------------------------- frame blend

// Crossfade between two captured frames, with a guard against ghosting.
// Where the two frames differ a lot (fast motion, scene cut), the newest frame
// wins: one repeated frame looks better than a double image. Where they look
// the same, the mix is used, which gives a smooth intermediate frame.
float4 PSBlend(VSOut i) : SV_Target
{
    float4 a = srcTex.SampleLevel(linSamp, i.uv, 0);
    float4 b = srcTex2.SampleLevel(linSamp, i.uv, 0);
    float  d = max(max(abs(a.r - b.r), abs(a.g - b.g)), abs(a.b - b.b));
    // Under 3% the change is noise; over 10% it is a real move or a cut.
    float  still = 1.0 - smoothstep(0.03, 0.10, d);
    float  t = lerp(1.0, saturate(blend), still);
    return lerp(a, b, t);
}

// ---------------------------------------------------------------- integer

float4 PSInteger(VSOut i) : SV_Target
{
    return srcTex.SampleLevel(pointSamp, RegionUv(i.uv), 0);
}

// ---------------------------------------------------------------- lanczos

float4 PSLanczos(VSOut i) : SV_Target
{
    float2 srcPos = srcOrigin + i.uv * srcSize;
    float2 base   = floor(srcPos - 0.5);
    float  a      = 2.0 - 0.9 * saturate(sharpness);

    float3 acc = 0.0;
    float  wsum = 0.0;
    [unroll] for (int y = -1; y <= 2; ++y)
    {
        [unroll] for (int x = -1; x <= 2; ++x)
        {
            float2 tap = base + float2(x, y) + 0.5;
            float  w   = LanczosWeight(tap.x - srcPos.x, a) * LanczosWeight(tap.y - srcPos.y, a);
            acc  += srcTex.SampleLevel(linSamp, tap / texSize, 0).rgb * w;
            wsum += w;
        }
    }
    return float4(acc / max(wsum, 1e-5), 1.0);
}

// ---------------------------------------------------------------- FSR 1

// EASU asks for 2x2 texel groups, so these must be gathers and not samples.
// The region mapping below is exact while the region is the whole texture.
float2 EasuUv(AF2 p) { return (srcOrigin + p * srcSize) / texSize; }
AF4 FsrEasuRF(AF2 p) { return srcTex.GatherRed(linSamp, EasuUv(p)); }
AF4 FsrEasuGF(AF2 p) { return srcTex.GatherGreen(linSamp, EasuUv(p)); }
AF4 FsrEasuBF(AF2 p) { return srcTex.GatherBlue(linSamp, EasuUv(p)); }

AF4 FsrRcasLoadF(ASU2 p) { return srcTex.Load(int3(p, 0)); }
void FsrRcasInputF(inout AF1 r, inout AF1 g, inout AF1 b) { }

float4 PSEasu(VSOut i) : SV_Target
{
    AF3 pix;
    FsrEasuF(pix, AU2(i.pos.xy), fsrCon0, fsrCon1, fsrCon2, fsrCon3);
    return float4(pix, 1.0);
}

float4 PSRcas(VSOut i) : SV_Target
{
    AF1 r, g, b;
    FsrRcasF(r, g, b, ASU2(i.pos.xy), fsrRcasCon);
    return float4(r, g, b, 1.0);
}

// ---------------------------------------------------------------- sharp bilinear

// Bilinear sample with the weight pushed toward the nearest texel.
float4 PSSharpBilinear(VSOut i) : SV_Target
{
    float2 srcPos = srcOrigin + i.uv * srcSize;
    float2 fp = srcPos - 0.5;
    float2 base = floor(fp);
    float2 f = saturate(fp - base);
    float  k = 1.0 + 2.0 * saturate(sharpness);
    float2 w = saturate((f - 0.5) * k + 0.5);
    float2 uv = (base + w + 0.5) / texSize;
    return float4(srcTex.SampleLevel(linSamp, uv, 0).rgb, 1.0);
}

// ---------------------------------------------------------------- bicubic + cas

// Catmull-Rom upscale, then a contrast adaptive sharpening step on a cross
// neighbourhood. This is the idea of AMD CAS, written here in a simple form.
float4 PSBicubicCas(VSOut i) : SV_Target
{
    float2 srcPos = srcOrigin + i.uv * srcSize;
    float2 base = floor(srcPos - 0.5);
    float3 acc = 0.0;
    float  wsum = 0.0;
    [unroll] for (int y = -1; y <= 2; ++y)
    {
        [unroll] for (int x = -1; x <= 2; ++x)
        {
            float2 tap = base + float2(x, y) + 0.5;
            float  cw = CubicWeight(tap.x - srcPos.x) * CubicWeight(tap.y - srcPos.y);
            acc += srcTex.SampleLevel(linSamp, tap / texSize, 0).rgb * cw;
            wsum += cw;
        }
    }
    float3 res = acc / max(wsum, 1e-5);

    float2 center = (base + float2(1.5, 1.5)) / texSize;
    float2 dx = float2(1.0 / texSize.x, 0.0);
    float2 dy = float2(0.0, 1.0 / texSize.y);
    float3 n = srcTex.SampleLevel(linSamp, center - dy, 0).rgb;
    float3 s = srcTex.SampleLevel(linSamp, center + dy, 0).rgb;
    float3 w = srcTex.SampleLevel(linSamp, center - dx, 0).rgb;
    float3 e = srcTex.SampleLevel(linSamp, center + dx, 0).rgb;

    float3 lo = min(min(n, s), min(min(w, e), res));
    float3 hi = max(max(n, s), max(max(w, e), res));
    float3 cross4 = (n + s + w + e) * 0.25;
    // Small contrast means small sharpening, as CAS does.
    float3 guard = sqrt(saturate(min(lo, 2.0 - hi) / max(hi, 1e-4)));
    res += (res - cross4) * guard * (2.0 * saturate(sharpness));
    return float4(saturate(res), 1.0);
}

// ---------------------------------------------------------------- NIS sharpen

// One 5-tap unsharp mask along one direction, as NVSharpen does it:
// fixed profile, limited to a share of the local luma, then reduced where the
// two halves of the window have very different contrast (ringing guard).
float UsmTap5(float y0, float y1, float y2, float y3, float y4,
              float strength, float limit)
{
    float usm = (-0.6001 * y1 + 1.2002 * y2 - 0.6001 * y3) * strength;
    usm = clamp(usm, -limit, limit);

    float a_min = min(min(y0, y1), y2);
    float a_max = max(max(y0, y1), y2);
    float b_min = min(min(y2, y3), y4);
    float b_max = max(max(y2, y3), y4);
    float a_cont = a_max - a_min;
    float b_cont = b_max - b_min;
    float ratio  = max(a_cont, b_cont) / (min(a_cont, b_cont) + nis1.y);
    float lti    = 1.0 - saturate((ratio - nis0.z) * nis0.w);
    return usm * lti * nis1.x;
}

// NVIDIA Image Scaling sharpening: 5x5 luma window, four directions, weights
// from the local edge map. This follows the published NVSharpen algorithm
// (MIT, NVIDIA 2022) and runs here as a pixel shader.
// ---------------------------------------------------------------- CAS (AMD)

// CasLoad() and CasInput() are defined just before the AMD header, because it
// uses them while it is read.
float4 PSCas(VSOut i) : SV_Target
{
    AF1 r, g, b;
    ASU2 px = ASU2(i.uv * dstSize);
    // true: same size in and out, so CAS only sharpens.
    CasFilter(r, g, b, px, casCon0, casCon1, true);
    return float4(r, g, b, 1.0);
}

float4 PSNvSharpen(VSOut i) : SV_Target
{
    float2 texel = 1.0 / texSize;
    float p[5][5];
    [unroll] for (int y = 0; y < 5; ++y)
    {
        [unroll] for (int x = 0; x < 5; ++x)
        {
            float2 uv = i.uv + float2(x - 2, y - 2) * texel;
            p[y][x] = Luma(srcTex.SampleLevel(linSamp, uv, 0).rgb);
        }
    }

    // Edge map: difference of the triplets on each side of the centre pixel.
    float g_0   = abs(p[1][1] + p[1][2] + p[1][3] - p[3][1] - p[3][2] - p[3][3]);
    float g_45  = abs(p[1][1] + p[1][2] + p[2][1] - p[2][3] - p[3][2] - p[3][3]);
    float g_90  = abs(p[1][1] + p[2][1] + p[3][1] - p[1][3] - p[2][3] - p[3][3]);
    float g_135 = abs(p[1][2] + p[1][3] + p[2][3] - p[2][1] - p[3][1] - p[3][2]);

    float g_0_90_max   = max(g_0, g_90);
    float g_0_90_min   = min(g_0, g_90);
    float g_45_135_max = max(g_45, g_135);
    float g_45_135_min = min(g_45, g_135);

    float4 w = 0.0;
    if (g_0_90_max + g_45_135_max > 0.0)
    {
        float e_0_90   = min(g_0_90_max / (g_0_90_max + g_45_135_max), 1.0);
        float e_45_135 = 1.0 - e_0_90;

        bool c_0_90 = (g_0_90_max > g_0_90_min * nis0.x)
                   && (g_0_90_max > nis0.y)
                   && (g_0_90_max > g_45_135_min);
        bool c_45_135 = (g_45_135_max > g_45_135_min * nis0.x)
                     && (g_45_135_max > nis0.y)
                     && (g_45_135_max > g_0_90_min);
        bool c_g_0_90   = g_0_90_max == g_0;
        bool c_g_45_135 = g_45_135_max == g_45;

        float f_e_0_90   = (c_0_90 && c_45_135) ? e_0_90 : 1.0;
        float f_e_45_135 = (c_0_90 && c_45_135) ? e_45_135 : 1.0;

        w.x = (c_0_90 && c_g_0_90) ? f_e_0_90 : 0.0;
        w.y = (c_0_90 && !c_g_0_90) ? f_e_0_90 : 0.0;
        w.z = (c_45_135 && c_g_45_135) ? f_e_45_135 : 0.0;
        w.w = (c_45_135 && !c_g_45_135) ? f_e_45_135 : 0.0;
    }

    // Sharpening strength and limit follow the luma of the centre pixel.
    float y_center = p[2][2];
    float y_scale  = 1.0 - saturate((y_center - nis1.z) * nis1.w);
    float strength = y_scale * nis2.y + nis2.x;
    float limit    = (y_scale * nis2.w + nis2.z) * y_center;

    float4 dir;
    dir.x = UsmTap5(p[0][2], p[1][2], p[2][2], p[3][2], p[4][2], strength, limit);
    dir.y = UsmTap5(p[2][0], p[2][1], p[2][2], p[2][3], p[2][4], strength, limit);
    dir.z = UsmTap5(p[1][1], (p[2][1] + p[1][2]) * 0.5, p[2][2],
                    (p[3][2] + p[2][3]) * 0.5, p[3][3], strength, limit);
    dir.w = UsmTap5(p[3][1], (p[3][2] + p[2][1]) * 0.5, p[2][2],
                    (p[2][3] + p[1][2]) * 0.5, p[1][3], strength, limit);

    float usm = dot(dir, w);
    float4 colour = srcTex.SampleLevel(linSamp, i.uv, 0);
    return float4(saturate(colour.rgb + usm), colour.a);
}
