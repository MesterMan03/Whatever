# Upscaling and frame generation dependencies

The DX12 renderer embeds the following upstream shader sources and coefficient tables. The versions are pinned here so engine builds can run offline. The Windows export includes both MIT notices in `RUNTIME-LICENSES.md`.

## [NVIDIAGameWorks/NVIDIAImageScaling](https://github.com/NVIDIAGameWorks/NVIDIAImageScaling/tree/35e13ba316c98eeecf16f37eae70ce88019911f6)

Commit `35e13ba316c98eeecf16f37eae70ce88019911f6`

| File | SHA-256 |
| --- | --- |
| [nis/NIS_Config.h](https://github.com/NVIDIAGameWorks/NVIDIAImageScaling/blob/35e13ba316c98eeecf16f37eae70ce88019911f6/NIS/NIS_Config.h) | `f33c5dd82bb63f3c1cc7cefd86690053de0bd3fe0e730463a5e63e90e7778754` |
| [nis/NIS_Main.hlsl](https://github.com/NVIDIAGameWorks/NVIDIAImageScaling/blob/35e13ba316c98eeecf16f37eae70ce88019911f6/NIS/NIS_Main.hlsl) | `46402103801007b402aeeb8481d60b1bda37799bf68b543b32daea65f255f301` |
| [nis/NIS_Scaler.h](https://github.com/NVIDIAGameWorks/NVIDIAImageScaling/blob/35e13ba316c98eeecf16f37eae70ce88019911f6/NIS/NIS_Scaler.h) | `2d3bd5b45d6a0c4169fe36dfe349e7ff5a099dff6fb6876f8a3286489f74d3bf` |

## [GPUOpen-Effects/FidelityFX-FSR](https://github.com/GPUOpen-Effects/FidelityFX-FSR/tree/a21ffb8f6c13233ba336352bdff293894c706575)

Commit `a21ffb8f6c13233ba336352bdff293894c706575`

| File | SHA-256 |
| --- | --- |
| [fsr/ffx_a.h](https://github.com/GPUOpen-Effects/FidelityFX-FSR/blob/a21ffb8f6c13233ba336352bdff293894c706575/ffx-fsr/ffx_a.h) | `f60e2722fcd13989523b9164d776ab382b3692791767f3bf8bb19967f763f3fb` |
| [fsr/ffx_fsr1.h](https://github.com/GPUOpen-Effects/FidelityFX-FSR/blob/a21ffb8f6c13233ba336352bdff293894c706575/ffx-fsr/ffx_fsr1.h) | `93c3922362ea7fc99cbcc698ca30c98de4f8c246d1fbb0b09e015ddef38ce3a5` |
| [fsr/license.txt](https://github.com/GPUOpen-Effects/FidelityFX-FSR/blob/a21ffb8f6c13233ba336352bdff293894c706575/license.txt) | `db089274ce766da70f5b7d791029c3486f9f9e27c8c79c652689603d3192e802` |

For a refresh, fetch the same paths from a reviewed upstream revision and verify their Git blob IDs and SHA-256 digests. Review the DX12 bindings, configuration constants, workgroup sizes and license text. Run the shader and DX12 image readback tests in `docs/UPSCALING.md`.

The NIS shader assembler corrects mixed signed and unsigned arithmetic at the top and left border when compiling with FXC. The checked-in upstream files are unmodified.

## AMD FidelityFX SDK 1.1.4

The [FidelityFX SDK release](https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/tree/c6efa6bf7f2027b3ec94f28578bb5965eabb9e55) provides a standalone signed x64 Direct3D 12 library for FSR 3.1 temporal upscaling, optical flow and frame interpolation. Source revision `c6efa6bf7f2027b3ec94f28578bb5965eabb9e55` includes the [API headers](https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/tree/c6efa6bf7f2027b3ec94f28578bb5965eabb9e55/ffx-api/include/ffx_api). Windows players package the [MIT license](fsr3/LICENSE.txt) in `RUNTIME-LICENSES.md`.

The unmodified [amd_fidelityfx_dx12.dll](https://github.com/GPUOpen-LibrariesAndSDKs/FidelityFX-SDK/blob/c6efa6bf7f2027b3ec94f28578bb5965eabb9e55/PrebuiltSignedDLL/amd_fidelityfx_dx12.dll) has SHA-256 `12a5081257ec95b0b53ad51b4a87fb3c03f97fe0bbb59f9496968f8d50ef93a6`. Check the digest, the Advanced Micro Devices Authenticode signature and the descriptor layouts together when updating.
