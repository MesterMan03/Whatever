// Bind the upstream FP32 EASU and RCAS entry points. The input is already
// display-referred SDR. Keep full-resolution UI outside both passes.
#define A_GPU 1
#define A_HLSL 1
#include "ffx_a.h"

cbuffer Parameters : register(b0) {
    uint4 con0;
    uint4 con1;
    uint4 con2;
    uint4 con3;
    uint2 size;
};
Texture2D<float4> color : register(t0);
RWTexture2D<float4> result : register(u0);
SamplerState linearClamp : register(s0);

#if EASU
#define FSR_EASU_F 1
AF4 FsrEasuRF(AF2 p) { return color.GatherRed(linearClamp, p); }
AF4 FsrEasuGF(AF2 p) { return color.GatherGreen(linearClamp, p); }
AF4 FsrEasuBF(AF2 p) { return color.GatherBlue(linearClamp, p); }
#else
#define FSR_RCAS_F 1
AF4 FsrRcasLoadF(ASU2 p) {
    return color.Load(int3(clamp(p, int2(0, 0), int2(size) - 1), 0));
}
void FsrRcasInputF(inout AF1 r, inout AF1 g, inout AF1 b) {}
#endif
#include "ffx_fsr1.h"

void filterPixel(uint2 pixel) {
    if (any(pixel >= size)) return;
    AF3 rgb;
#if EASU
    FsrEasuF(rgb, pixel, con0, con1, con2, con3);
#else
    FsrRcasF(rgb.r, rgb.g, rgb.b, pixel, con0);
#endif
    result[pixel] = float4(rgb, 1.0);
}

[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint thread : SV_GroupIndex) {
    const uint2 origin = group.xy * 16u + ARmp8x8(thread);
    filterPixel(origin);
    filterPixel(origin + uint2(8, 0));
    filterPixel(origin + uint2(8, 8));
    filterPixel(origin + uint2(0, 8));
}
