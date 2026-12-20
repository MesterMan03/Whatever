// The bridge owns one scaler. The queue and textures are borrowed from wgpu.
// Load MetalFX only on supported systems so older players can still start.
#import <Foundation/Foundation.h>
#import <MetalFX/MetalFX.h>
#include <stdbool.h>

static bool compatible(id<MTLTexture> texture, MTLTextureUsage usage) {
    return texture && (texture.usage & usage) == usage;
}

bool whatever_metal_fx_supports_temporal(id<MTLDevice> device) {
    @autoreleasepool {
        if (@available(macOS 13, iOS 16, *)) {
            NSBundle *framework = [NSBundle bundleWithPath:@"/System/Library/Frameworks/MetalFX.framework"];
            return [framework load] && [NSClassFromString(@"MTLFXTemporalScalerDescriptor") supportsDevice:device];
        }
        return false;
    }
}

void *whatever_metal_fx_create(id<MTLTexture> color, id<MTLTexture> output,
                               id<MTLTexture> depth, id<MTLTexture> motion) {
    @autoreleasepool {
        if (@available(macOS 13, iOS 16, *)) {
            NSBundle *framework = [NSBundle bundleWithPath:@"/System/Library/Frameworks/MetalFX.framework"];
            if (![framework load] || output.storageMode != MTLStorageModePrivate) return NULL;
            // wgpu storage textures use a UNORM allocation. Match the scene's
            // transfer function with a view, sharing the same private memory.
            bool srgb = color.pixelFormat == MTLPixelFormatBGRA8Unorm_sRGB ||
                        color.pixelFormat == MTLPixelFormatRGBA8Unorm_sRGB;
            if (srgb) {
                output = [output newTextureViewWithPixelFormat:MTLPixelFormatRGBA8Unorm_sRGB];
                if (!output) return NULL;
            }
            id<MTLDevice> device = color.device;
            if (depth) {
                Class cls = NSClassFromString(@"MTLFXTemporalScalerDescriptor");
                if (![cls supportsDevice:device]) return NULL;
                MTLFXTemporalScalerDescriptor *desc = [[cls alloc] init];
                desc.inputWidth = color.width;
                desc.inputHeight = color.height;
                desc.outputWidth = output.width;
                desc.outputHeight = output.height;
                desc.colorTextureFormat = color.pixelFormat;
                desc.outputTextureFormat = output.pixelFormat;
                desc.depthTextureFormat = depth.pixelFormat;
                desc.motionTextureFormat = motion.pixelFormat;
                desc.autoExposureEnabled = NO;
                id<MTLFXTemporalScaler> scaler = [desc newTemporalScalerWithDevice:device];
                if (!scaler || !compatible(color, scaler.colorTextureUsage) ||
                    !compatible(output, scaler.outputTextureUsage) ||
                    !compatible(depth, scaler.depthTextureUsage) ||
                    !compatible(motion, scaler.motionTextureUsage)) return NULL;
                scaler.inputContentWidth = color.width;
                scaler.inputContentHeight = color.height;
                scaler.depthReversed = NO;
                scaler.motionVectorScaleX = color.width;
                scaler.motionVectorScaleY = color.height;
                scaler.depthTexture = depth;
                scaler.motionTexture = motion;
                scaler.outputTexture = output;
                return (__bridge_retained void *)scaler;
            }
            Class cls = NSClassFromString(@"MTLFXSpatialScalerDescriptor");
            if (![cls supportsDevice:device]) return NULL;
            MTLFXSpatialScalerDescriptor *desc = [[cls alloc] init];
            desc.inputWidth = color.width;
            desc.inputHeight = color.height;
            desc.outputWidth = output.width;
            desc.outputHeight = output.height;
            desc.colorTextureFormat = color.pixelFormat;
            desc.outputTextureFormat = output.pixelFormat;
            desc.colorProcessingMode = srgb ? MTLFXSpatialScalerColorProcessingModePerceptual
                                            : MTLFXSpatialScalerColorProcessingModeLinear;
            id<MTLFXSpatialScaler> scaler = [desc newSpatialScalerWithDevice:device];
            if (!scaler || !compatible(color, scaler.colorTextureUsage) ||
                !compatible(output, scaler.outputTextureUsage)) return NULL;
            scaler.inputContentWidth = color.width;
            scaler.inputContentHeight = color.height;
            scaler.outputTexture = output;
            return (__bridge_retained void *)scaler;
        }
        return NULL;
    }
}

bool whatever_metal_fx_encode(void *handle, id<MTLCommandQueue> queue, id<MTLTexture> color,
                               bool temporal, float x, float y, bool reset) {
    @autoreleasepool {
        if (@available(macOS 13, iOS 16, *)) {
            id<MTLCommandBuffer> commands = [queue commandBuffer];
            if (!commands) return false;
            if (temporal) {
                id<MTLFXTemporalScaler> scaler = (__bridge id)handle;
                commands.label = @"MetalFX Temporal";
                scaler.colorTexture = color;
                scaler.jitterOffsetX = x;
                scaler.jitterOffsetY = y;
                scaler.reset = reset;
                [scaler encodeToCommandBuffer:commands];
            } else {
                id<MTLFXSpatialScaler> scaler = (__bridge id)handle;
                commands.label = @"MetalFX Spatial";
                scaler.colorTexture = color;
                [scaler encodeToCommandBuffer:commands];
            }
            [commands commit];
            return true;
        }
        return false;
    }
}

void whatever_metal_fx_release(void *handle) {
    CFRelease(handle);
}
