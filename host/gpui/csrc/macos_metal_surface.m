#import <CoreFoundation/CoreFoundation.h>
#import <CoreVideo/CoreVideo.h>
#import <Foundation/Foundation.h>
#import <IOSurface/IOSurface.h>
#import <Metal/Metal.h>
#include <mach/mach_time.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define SHOKADO_RING_SLOTS 3

static double shokado_now_ms(void) {
    static mach_timebase_info_data_t tb = {0, 0};
    if (tb.denom == 0) {
        mach_timebase_info(&tb);
    }
    return (double)mach_absolute_time() * (double)tb.numer / (double)tb.denom / 1e6;
}

typedef struct {
    id<MTLDevice> device;
    id<MTLCommandQueue> queue;
    IOSurfaceRef surfaces[SHOKADO_RING_SLOTS];
    CVPixelBufferRef pixel_buffers[SHOKADO_RING_SLOTS];
    id<MTLTexture> textures[SHOKADO_RING_SLOTS];
    uint32_t surface_ids[SHOKADO_RING_SLOTS];
    uint32_t width;
    uint32_t height;
    char device_name[128];
} MacMetalSurfaceRing;

static void shokado_set_err(char *err_out, size_t err_cap, const char *msg) {
    if (!err_out || err_cap == 0) {
        return;
    }
    snprintf(err_out, err_cap, "%s", msg ? msg : "unknown error");
}

void mac_metal_surface_ring_free(MacMetalSurfaceRing *ring) {
    if (!ring) {
        return;
    }
    @autoreleasepool {
        for (int i = 0; i < SHOKADO_RING_SLOTS; i++) {
            ring->textures[i] = nil;
            if (ring->pixel_buffers[i]) {
                CVPixelBufferRelease(ring->pixel_buffers[i]);
                ring->pixel_buffers[i] = NULL;
            }
            if (ring->surfaces[i]) {
                CFRelease(ring->surfaces[i]);
                ring->surfaces[i] = NULL;
            }
        }
        ring->queue = nil;
        ring->device = nil;
    }
    free(ring);
}

MacMetalSurfaceRing *mac_metal_surface_ring_new(
    uint32_t width,
    uint32_t height,
    char *err_out,
    size_t err_cap
) {
    if (width == 0) {
        width = 1;
    }
    if (height == 0) {
        height = 1;
    }

    MacMetalSurfaceRing *ring = (MacMetalSurfaceRing *)calloc(1, sizeof(MacMetalSurfaceRing));
    if (!ring) {
        shokado_set_err(err_out, err_cap, "calloc(MacMetalSurfaceRing) failed");
        return NULL;
    }
    ring->width = width;
    ring->height = height;

    @autoreleasepool {
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        if (!device) {
            shokado_set_err(err_out, err_cap, "MTLCreateSystemDefaultDevice returned nil");
            mac_metal_surface_ring_free(ring);
            return NULL;
        }
        ring->device = device;
        const char *name = [[device name] UTF8String];
        if (name) {
            strncpy(ring->device_name, name, sizeof(ring->device_name) - 1);
        }

        id<MTLCommandQueue> queue = [device newCommandQueue];
        if (!queue) {
            shokado_set_err(err_out, err_cap, "newCommandQueue returned nil");
            mac_metal_surface_ring_free(ring);
            return NULL;
        }
        ring->queue = queue;

        const uint32_t bpe = 4;
        const uint32_t bpr = (width * bpe + 15u) & ~15u;
        const uint32_t alloc_size = bpr * height;
        const OSType pixel_format = kCVPixelFormatType_32BGRA;

        NSDictionary *surf_props = @{
            (__bridge NSString *)kIOSurfaceWidth : @(width),
            (__bridge NSString *)kIOSurfaceHeight : @(height),
            (__bridge NSString *)kIOSurfaceBytesPerElement : @(bpe),
            (__bridge NSString *)kIOSurfaceBytesPerRow : @(bpr),
            (__bridge NSString *)kIOSurfaceAllocSize : @(alloc_size),
            (__bridge NSString *)kIOSurfacePixelFormat : @(pixel_format),
        };

        MTLTextureDescriptor *desc =
            [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm
                                                               width:width
                                                              height:height
                                                           mipmapped:NO];
        desc.usage =
            MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite;
        desc.storageMode = MTLStorageModeShared;

        for (int i = 0; i < SHOKADO_RING_SLOTS; i++) {
            IOSurfaceRef surf = IOSurfaceCreate((__bridge CFDictionaryRef)surf_props);
            if (!surf) {
                shokado_set_err(err_out, err_cap, "IOSurfaceCreate returned NULL");
                mac_metal_surface_ring_free(ring);
                return NULL;
            }
            ring->surfaces[i] = surf;
            ring->surface_ids[i] = (uint32_t)IOSurfaceGetID(surf);

            CVPixelBufferRef pxbuf = NULL;
            CVReturn cv_rc =
                CVPixelBufferCreateWithIOSurface(kCFAllocatorDefault, surf, NULL, &pxbuf);
            if (cv_rc != kCVReturnSuccess || !pxbuf) {
                char buf[128];
                snprintf(
                    buf,
                    sizeof(buf),
                    "CVPixelBufferCreateWithIOSurface failed (CVReturn=%d)",
                    (int)cv_rc
                );
                shokado_set_err(err_out, err_cap, buf);
                mac_metal_surface_ring_free(ring);
                return NULL;
            }
            ring->pixel_buffers[i] = pxbuf;

            IOSurfaceRef attached = CVPixelBufferGetIOSurface(pxbuf);
            if (attached != surf) {
                shokado_set_err(err_out, err_cap, "CVPixelBufferGetIOSurface mismatch");
                mac_metal_surface_ring_free(ring);
                return NULL;
            }

            id<MTLTexture> tex = [device newTextureWithDescriptor:desc iosurface:surf plane:0];
            if (!tex) {
                shokado_set_err(
                    err_out,
                    err_cap,
                    "newTextureWithDescriptor:iosurface:plane: returned nil"
                );
                mac_metal_surface_ring_free(ring);
                return NULL;
            }
            ring->textures[i] = tex;
        }
    }

    return ring;
}

int mac_metal_surface_ring_exec_frame(
    MacMetalSurfaceRing *ring,
    uint32_t slot,
    uint32_t frame_index,
    double *wall_ms_out,
    double *gpu_ms_out,
    char *err_out,
    size_t err_cap
) {
    if (!ring || slot >= SHOKADO_RING_SLOTS) {
        shokado_set_err(err_out, err_cap, "invalid ring or slot index");
        return -1;
    }

    @autoreleasepool {
        id<MTLTexture> target = ring->textures[slot];
        if (!target) {
            shokado_set_err(err_out, err_cap, "slot texture is nil");
            return -1;
        }

        MTLRenderPassDescriptor *rpd = [MTLRenderPassDescriptor renderPassDescriptor];
        MTLRenderPassColorAttachmentDescriptor *att = rpd.colorAttachments[0];
        att.texture = target;
        att.loadAction = MTLLoadActionClear;
        att.storeAction = MTLStoreActionStore;
        double phase = (double)(frame_index % 256u) / 255.0;
        att.clearColor = MTLClearColorMake(0.07 + 0.05 * phase, 0.08, 0.11, 1.0);

        double t0 = shokado_now_ms();
        id<MTLCommandBuffer> cb = [ring->queue commandBuffer];
        if (!cb) {
            shokado_set_err(err_out, err_cap, "commandBuffer returned nil");
            return -1;
        }
        id<MTLRenderCommandEncoder> enc = [cb renderCommandEncoderWithDescriptor:rpd];
        if (!enc) {
            shokado_set_err(err_out, err_cap, "renderCommandEncoderWithDescriptor returned nil");
            return -1;
        }
        [enc endEncoding];
        [cb commit];
        [cb waitUntilCompleted];
        double wall_ms = shokado_now_ms() - t0;

        if (cb.error || cb.status != MTLCommandBufferStatusCompleted) {
            const char *desc = cb.error ? [[cb.error localizedDescription] UTF8String]
                                        : "command buffer did not complete";
            shokado_set_err(err_out, err_cap, desc);
            return -1;
        }

        double gpu_ms = 0.0;
        if (cb.GPUEndTime > cb.GPUStartTime) {
            gpu_ms = (cb.GPUEndTime - cb.GPUStartTime) * 1000.0;
        }
        if (wall_ms_out) {
            *wall_ms_out = wall_ms;
        }
        if (gpu_ms_out) {
            *gpu_ms_out = gpu_ms;
        }
    }

    return 0;
}

void mac_metal_surface_ring_info(
    const MacMetalSurfaceRing *ring,
    char *device_out,
    size_t device_cap,
    uint32_t surface_ids_out[SHOKADO_RING_SLOTS]
) {
    if (!ring) {
        return;
    }
    if (device_out && device_cap > 0) {
        snprintf(device_out, device_cap, "%s", ring->device_name);
    }
    if (surface_ids_out) {
        for (int i = 0; i < SHOKADO_RING_SLOTS; i++) {
            surface_ids_out[i] = ring->surface_ids[i];
        }
    }
}
