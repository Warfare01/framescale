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
    // Pixel position counted from the picture corner, without the black bars:
    // EASU expects the coordinates of the scaled image itself.
    FsrEasuF(pix, AU2(i.pos.xy - dstOrigin), fsrCon0, fsrCon1, fsrCon2, fsrCon3);
    return float4(pix, 1.0);
}

float4 PSRcas(VSOut i) : SV_Target
{
    AF1 r, g, b;
    // Same reason: the second pass reads the intermediate image at the
    // picture position, not at the screen position inside the bars.
    FsrRcasF(r, g, b, ASU2(i.pos.xy - dstOrigin), fsrRcasCon);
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

// ---------------------------------------------------------------- xBR

// xBR-lv2 for 2D and pixel art. Around each source pixel it measures the
// edges, then rounds the corners of the pixel with its neighbours when an
// edge is diagonal: solid colour blocks stay solid, diagonals become smooth
// steps instead of stairs. One texel of the source is kept sharply defined.
//
// Port of Hyllian's xBR-lv2 shader (MIT, Copyright (C) 2011-2016 Hyllian,
// sergiogdb@gmail.com; ideas from the SABR shader by Joshua Street),
// rewritten for this single-pass pipeline. The scale comes from the viewport,
// so the corner size follows any screen size.

static const float3 XBR_W = float3(14.352, 28.176, 5.472);

// Size of the difference, and 1 where the two values differ at all.
float4 XbrDf(float4 a, float4 b) { return abs(a - b); }
float4 XbrDiff(float4 a, float4 b) { return step(1e-5, abs(a - b)); }
float4 XbrEq(float4 a, float4 b) { return step(XbrDf(a, b), float4(15.0, 15.0, 15.0, 15.0)); }
float4 XbrNeq(float4 a, float4 b) { return 1.0 - XbrEq(a, b); }

float4 XbrWd(float4 a, float4 b, float4 c, float4 d, float4 e, float4 f, float4 g, float4 h)
{
    return XbrDf(a, b) + XbrDf(a, c) + XbrDf(d, e) + XbrDf(d, f) + 4.0 * XbrDf(g, h);
}

float XbrCdf(float3 a, float3 b)
{
    float3 v = abs(a - b);
    return v.r + v.g + v.b;
}

float3 XbrTexel(float2 base, float2 off)
{
    return srcTex.SampleLevel(pointSamp, (base + off + 0.5) / texSize, 0).rgb;
}

float4 PSXbr(VSOut i) : SV_Target
{
    float2 srcPos = srcOrigin + i.uv * srcSize;
    float2 base = floor(srcPos);
    float2 fp = srcPos - base;

    // Destination pixels per source pixel. Same on both axes with a kept ratio.
    float scale = max(0.5 * (dstSize.x / max(srcSize.x, 1.0) + dstSize.y / max(srcSize.y, 1.0)), 1.0);
    float4 delta   = 1.0 / scale;
    float4 delta_l = float4(0.5, 1.0, 0.5, 1.0) * delta;
    float4 delta_u = delta_l.yxwz;

    float3 A1 = XbrTexel(base, float2(-1, -2));
    float3 B1 = XbrTexel(base, float2( 0, -2));
    float3 C1 = XbrTexel(base, float2( 1, -2));
    float3 A  = XbrTexel(base, float2(-1, -1));
    float3 B  = XbrTexel(base, float2( 0, -1));
    float3 C  = XbrTexel(base, float2( 1, -1));
    float3 D  = XbrTexel(base, float2(-1,  0));
    float3 E  = XbrTexel(base, float2( 0,  0));
    float3 F  = XbrTexel(base, float2( 1,  0));
    float3 G  = XbrTexel(base, float2(-1,  1));
    float3 H  = XbrTexel(base, float2( 0,  1));
    float3 I  = XbrTexel(base, float2( 1,  1));
    float3 G5 = XbrTexel(base, float2(-1,  2));
    float3 H5 = XbrTexel(base, float2( 0,  2));
    float3 I5 = XbrTexel(base, float2( 1,  2));
    float3 A0 = XbrTexel(base, float2(-2, -1));
    float3 D0 = XbrTexel(base, float2(-2,  0));
    float3 G0 = XbrTexel(base, float2(-2,  1));
    float3 C4 = XbrTexel(base, float2( 2, -1));
    float3 F4 = XbrTexel(base, float2( 2,  0));
    float3 I4 = XbrTexel(base, float2( 2,  1));

    float4 b = float4(dot(B, XBR_W), dot(D, XBR_W), dot(H, XBR_W), dot(F, XBR_W));
    float4 c = float4(dot(C, XBR_W), dot(A, XBR_W), dot(G, XBR_W), dot(I, XBR_W));
    float4 d = b.yzwx;
    float4 e = dot(E, XBR_W);
    float4 f = b.wxyz;
    float4 g = c.zwxy;
    float4 h = b.zwxy;
    float4 i2 = c.wxyz;
    float4 i4 = float4(dot(I4, XBR_W), dot(C1, XBR_W), dot(A0, XBR_W), dot(G5, XBR_W));
    float4 i5 = float4(dot(I5, XBR_W), dot(C4, XBR_W), dot(A1, XBR_W), dot(G0, XBR_W));
    float4 h5 = float4(dot(H5, XBR_W), dot(F4, XBR_W), dot(B1, XBR_W), dot(D0, XBR_W));
    float4 f4 = h5.yzwx;

    // Straight lines under which the corner blend happens.
    float4 Ao = float4( 1.0, -1.0, -1.0,  1.0);
    float4 Bo = float4( 1.0,  1.0, -1.0, -1.0);
    float4 Co = float4( 1.5,  0.5, -0.5,  0.5);
    float4 Ax = float4( 1.0, -1.0, -1.0,  1.0);
    float4 Bx = float4( 0.5,  2.0, -0.5, -2.0);
    float4 Cx = float4( 1.0,  1.0, -0.5,  0.0);
    float4 Ay = float4( 1.0, -1.0, -1.0,  1.0);
    float4 By = float4( 2.0,  0.5, -2.0, -0.5);
    float4 Cy = float4( 2.0,  0.0, -1.0,  0.5);
    float4 Ci = 0.25;

    float4 fx   = Ao * fp.y + Bo * fp.x;
    float4 fx_l = Ax * fp.y + Bx * fp.x;
    float4 fx_u = Ay * fp.y + By * fp.x;

    // Edge detection rule, with the lv2 corner protection.
    float4 irlv0 = XbrDiff(e, f) * XbrDiff(e, h);
    float4 irlv1 = irlv0 * (XbrNeq(f, b) * XbrNeq(f, c) + XbrNeq(h, d) * XbrNeq(h, g)
                 + XbrEq(e, i2) * (XbrNeq(f, f4) * XbrNeq(f, i4) + XbrNeq(h, h5) * XbrNeq(h, i5))
                 + XbrEq(e, g) + XbrEq(e, c));
    float4 irlv2l = XbrDiff(e, g) * XbrDiff(d, g);
    float4 irlv2u = XbrDiff(e, c) * XbrDiff(b, c);

    float4 fx45i = saturate((fx   + delta   - Co - Ci) / (2.0 * delta));
    float4 fx45  = saturate((fx   + delta   - Co     ) / (2.0 * delta));
    float4 fx30  = saturate((fx_l + delta_l - Cx     ) / (2.0 * delta_l));
    float4 fx60  = saturate((fx_u + delta_u - Cy     ) / (2.0 * delta_u));

    float4 wd1 = XbrWd(e, c, g, i2, h5, f4, h, f);
    float4 wd2 = XbrWd(h, d, i5, f, i4, b, e, i2);

    float4 edri  = step(wd1, wd2) * irlv0;
    float4 edr   = step(wd1 + 0.1, wd2) * step(0.5, irlv1);
    float4 edr_l = step(2.0 * XbrDf(f, g), XbrDf(h, c)) * irlv2l * edr;
    float4 edr_u = step(2.0 * XbrDf(h, c), XbrDf(f, g)) * irlv2u * edr;

    fx45  = edr   * fx45;
    fx30  = edr_l * fx30;
    fx60  = edr_u * fx60;
    fx45i = edri  * fx45i;

    float4 px = step(XbrDf(e, f), XbrDf(e, h));

    float4 maximos = max(max(fx30, fx60), max(fx45, fx45i));

    float3 res1 = E;
    res1 = lerp(res1, lerp(H, F, px.x), maximos.x);
    res1 = lerp(res1, lerp(B, D, px.z), maximos.z);

    float3 res2 = E;
    res2 = lerp(res2, lerp(F, B, px.y), maximos.y);
    res2 = lerp(res2, lerp(D, H, px.w), maximos.w);

    float3 res = lerp(res1, res2, step(XbrCdf(E, res1), XbrCdf(E, res2)));
    return float4(res, 1.0);
}
