// Multi-pass Metal AIR compute runner for Trapping Rain Water on unified memory.
// Compiles 4 Shokado AIR blobs once, wraps the page-aligned height array with
// zero-copy `newBufferWithBytesNoCopy`, and dispatches all 4 passes inside one
// MTLCommandBuffer separated by MTLBarrierScopeBuffers.

#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <mach/mach_time.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

typedef struct {
    int ok;
    char gpu_name[128];
    char error[256];
    double gpu_ms;
    double wall_ms;
    uint64_t total_water;
} RainMetalRunResult;

static double now_ms(void) {
    static mach_timebase_info_data_t tb = {0, 0};
    if (tb.denom == 0) {
        mach_timebase_info(&tb);
    }
    return (double)mach_absolute_time() * (double)tb.numer / (double)tb.denom / 1e6;
}

typedef struct {
    id<MTLComputePipelineState> pipeline;
    uint32_t n_bindings;
    char binding_names[16][64];
    uint32_t binding_index[16];
} RainPass;

typedef struct {
    id<MTLDevice> device;
    id<MTLCommandQueue> queue;
    RainPass passes[4];
    char gpu_name[128];
    char error[256];
    int ok;
} RainMetalRunner;

static int compile_pass(
    id<MTLDevice> device,
    const uint8_t* air_bytes,
    size_t air_len,
    const char* entry_name,
    size_t entry_len,
    RainPass* out,
    char* err_buf,
    size_t err_cap
) {
    dispatch_data_t ddata = dispatch_data_create(
        air_bytes, air_len, dispatch_get_main_queue(), DISPATCH_DATA_DESTRUCTOR_DEFAULT
    );
    NSError* err = nil;
    id<MTLLibrary> lib = [device newLibraryWithData:ddata error:&err];
    if (!lib) {
        snprintf(err_buf, err_cap, "newLibraryWithData(%.*s): %s", (int)entry_len, entry_name,
                 err ? [[err localizedDescription] UTF8String] : "unknown");
        return 0;
    }
    NSString* fnName = [[NSString alloc] initWithBytes:entry_name
                                                length:entry_len
                                              encoding:NSUTF8StringEncoding];
    id<MTLFunction> fn = [lib newFunctionWithName:fnName];
    if (!fn) {
        NSArray<NSString*>* names = [lib functionNames];
        if (names.count > 0) {
            fn = [lib newFunctionWithName:names[0]];
        }
    }
    if (!fn) {
        snprintf(err_buf, err_cap, "entry '%.*s' missing in Metal AIR", (int)entry_len, entry_name);
        return 0;
    }
    MTLComputePipelineReflection* refl = nil;
    id<MTLComputePipelineState> pipe =
        [device newComputePipelineStateWithFunction:fn
                                            options:MTLPipelineOptionBindingInfo
                                         reflection:&refl
                                              error:&err];
    if (!pipe) {
        snprintf(err_buf, err_cap, "newComputePipelineState(%.*s): %s", (int)entry_len, entry_name,
                 err ? [[err localizedDescription] UTF8String] : "unknown");
        return 0;
    }
    out->pipeline = pipe;
    out->n_bindings = 0;
    if (refl) {
        for (id<MTLBinding> b in refl.bindings) {
            if (b.type != MTLBindingTypeBuffer) continue;
            const char* bname = [b.name UTF8String];
            if (!bname) continue;
            if (out->n_bindings < 16) {
                strncpy(out->binding_names[out->n_bindings], bname, 63);
                out->binding_index[out->n_bindings] = (uint32_t)b.index;
                out->n_bindings++;
            }
        }
    }
    return 1;
}

RainMetalRunner* rain_metal_new(
    const uint8_t* const* airs,
    const size_t* air_lens,
    const char* const* entries,
    const size_t* entry_lens
) {
    RainMetalRunner* r = (RainMetalRunner*)calloc(1, sizeof(RainMetalRunner));
    @autoreleasepool {
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        if (!device) {
            snprintf(r->error, sizeof(r->error), "MTLCreateSystemDefaultDevice returned nil");
            return r;
        }
        r->device = device;
        r->queue = [device newCommandQueue];
        const char* dname = [[device name] UTF8String];
        if (dname) {
            strncpy(r->gpu_name, dname, sizeof(r->gpu_name) - 1);
        }
        for (int i = 0; i < 4; i++) {
            if (!compile_pass(device, airs[i], air_lens[i], entries[i], entry_lens[i],
                              &r->passes[i], r->error, sizeof(r->error))) {
                return r;
            }
        }
        r->ok = 1;
    }
    return r;
}

void rain_metal_free(RainMetalRunner* r) {
    if (!r) return;
    for (int i = 0; i < 4; i++) {
        r->passes[i].pipeline = nil;
    }
    r->queue = nil;
    r->device = nil;
    free(r);
}

void* rain_metal_alloc_shared(size_t bytes) {
    size_t page = (size_t)sysconf(_SC_PAGESIZE);
    size_t aligned = (bytes + page - 1) & ~(page - 1);
    if (aligned == 0) aligned = page;
    void* ptr = NULL;
    if (posix_memalign(&ptr, page, aligned) != 0) return NULL;
    return ptr;
}

void rain_metal_free_shared(void* ptr) {
    free(ptr);
}

typedef struct {
    id<MTLBuffer> hBuf;
    id<MTLBuffer> bMaxBuf;
    id<MTLBuffer> sMaxBuf;
    id<MTLBuffer> sPrefBuf;
    id<MTLBuffer> sSuffBuf;
    id<MTLBuffer> bWaterBuf;
    id<MTLBuffer> u0;
    id<MTLBuffer> u1;
    id<MTLBuffer> u2;
    id<MTLBuffer> u3;
    uint32_t num_blocks;
    uint32_t g_blocks;
    uint32_t g_supers;
    uint32_t wg_size;
    uint32_t slots[16];
    char error[256];
    int ok;
} RainMetalPrepared;

RainMetalPrepared* rain_metal_prepare(
    RainMetalRunner* r,
    void* heights_ptr,
    size_t n,
    uint32_t block_size,
    uint32_t super_size,
    uint32_t num_blocks,
    uint32_t num_supers,
    uint32_t wg_size,
    const uint32_t* slots
) {
    RainMetalPrepared* p = (RainMetalPrepared*)calloc(1, sizeof(RainMetalPrepared));
    if (!p) return NULL;
    if (!r || !r->ok) {
        snprintf(p->error, sizeof(p->error), "%s", r ? r->error : "null runner");
        return p;
    }
    @autoreleasepool {
        size_t page = (size_t)sysconf(_SC_PAGESIZE);
        size_t h_bytes = n * sizeof(uint32_t);
        size_t h_aligned = (h_bytes + page - 1) & ~(page - 1);
        if (h_aligned == 0) h_aligned = page;

        p->hBuf = [r->device newBufferWithBytesNoCopy:heights_ptr
                                               length:h_aligned
                                              options:MTLResourceStorageModeShared
                                          deallocator:nil];
        if (!p->hBuf) {
            snprintf(p->error, sizeof(p->error), "newBufferWithBytesNoCopy failed");
            return p;
        }
        p->bMaxBuf =
            [r->device newBufferWithLength:(size_t)num_blocks * sizeof(uint32_t)
                                   options:MTLResourceStorageModeShared];
        p->sMaxBuf =
            [r->device newBufferWithLength:(size_t)num_supers * sizeof(uint32_t)
                                   options:MTLResourceStorageModeShared];
        p->sPrefBuf =
            [r->device newBufferWithLength:(size_t)num_supers * sizeof(uint32_t)
                                   options:MTLResourceStorageModeShared];
        p->sSuffBuf =
            [r->device newBufferWithLength:(size_t)num_supers * sizeof(uint32_t)
                                   options:MTLResourceStorageModeShared];
        p->bWaterBuf =
            [r->device newBufferWithLength:(size_t)num_blocks * sizeof(uint32_t)
                                   options:MTLResourceStorageModeShared];

        uint32_t p0[4] = {(uint32_t)n, block_size, num_blocks, 0};
        uint32_t p1[4] = {num_blocks, super_size, num_supers, 0};
        uint32_t p2[4] = {num_supers, 0, 0, 0};
        uint32_t p3[8] = {(uint32_t)n, block_size, super_size, num_blocks, num_supers, 0, 0, 0};

        p->u0 = [r->device newBufferWithBytes:p0 length:sizeof(p0) options:MTLResourceStorageModeShared];
        p->u1 = [r->device newBufferWithBytes:p1 length:sizeof(p1) options:MTLResourceStorageModeShared];
        p->u2 = [r->device newBufferWithBytes:p2 length:sizeof(p2) options:MTLResourceStorageModeShared];
        p->u3 = [r->device newBufferWithBytes:p3 length:sizeof(p3) options:MTLResourceStorageModeShared];

        p->num_blocks = num_blocks;
        p->wg_size = wg_size;
        p->g_blocks = (num_blocks + wg_size - 1) / wg_size;
        p->g_supers = (num_supers + wg_size - 1) / wg_size;
        if (p->g_blocks == 0) p->g_blocks = 1;
        if (p->g_supers == 0) p->g_supers = 1;
        memcpy(p->slots, slots, sizeof(p->slots));
        p->ok = 1;
    }
    return p;
}

void rain_metal_free_prepared(RainMetalPrepared* p) {
    if (!p) return;
    p->hBuf = nil;
    p->bMaxBuf = nil;
    p->sMaxBuf = nil;
    p->sPrefBuf = nil;
    p->sSuffBuf = nil;
    p->bWaterBuf = nil;
    p->u0 = nil;
    p->u1 = nil;
    p->u2 = nil;
    p->u3 = nil;
    free(p);
}

// Runs the 4-pass decoupled two-level block prefix-max scan over prepared buffers.
// Wall time covers command-buffer encode, GPU dispatch + sync, and the exact
// u64 reduction over `num_blocks` per-block totals in shared unified memory.
RainMetalRunResult rain_metal_exec_prepared(
    RainMetalRunner* r,
    RainMetalPrepared* p
) {
    RainMetalRunResult out;
    memset(&out, 0, sizeof(out));
    if (!r || !r->ok || !p || !p->ok) {
        snprintf(out.error, sizeof(out.error), "%s",
                 (p && p->error[0]) ? p->error : (r ? r->error : "null runner"));
        return out;
    }
    strncpy(out.gpu_name, r->gpu_name, sizeof(out.gpu_name) - 1);

    @autoreleasepool {
        MTLSize tpg = MTLSizeMake(p->wg_size, 1, 1);
        double tw0 = now_ms();
        id<MTLCommandBuffer> cb = [r->queue commandBuffer];
        id<MTLComputeCommandEncoder> enc = [cb computeCommandEncoder];

        // Pass 1: rain_block_max(h, block_max, n, block_size, num_blocks)
        [enc setComputePipelineState:r->passes[0].pipeline];
        [enc setBuffer:p->u0 offset:0 atIndex:p->slots[0]];
        [enc setBuffer:p->hBuf offset:0 atIndex:p->slots[1]];
        [enc setBuffer:p->bMaxBuf offset:0 atIndex:p->slots[2]];
        [enc dispatchThreadgroups:MTLSizeMake(p->g_blocks, 1, 1) threadsPerThreadgroup:tpg];
        [enc memoryBarrierWithScope:MTLBarrierScopeBuffers];

        // Pass 2: rain_super_max(block_max, super_max, num_blocks, super_size, num_supers)
        [enc setComputePipelineState:r->passes[1].pipeline];
        [enc setBuffer:p->u1 offset:0 atIndex:p->slots[3]];
        [enc setBuffer:p->bMaxBuf offset:0 atIndex:p->slots[4]];
        [enc setBuffer:p->sMaxBuf offset:0 atIndex:p->slots[5]];
        [enc dispatchThreadgroups:MTLSizeMake(p->g_supers, 1, 1) threadsPerThreadgroup:tpg];
        [enc memoryBarrierWithScope:MTLBarrierScopeBuffers];

        // Pass 3: rain_super_env(super_max, super_pref, super_suff, num_supers)
        [enc setComputePipelineState:r->passes[2].pipeline];
        [enc setBuffer:p->u2 offset:0 atIndex:p->slots[6]];
        [enc setBuffer:p->sMaxBuf offset:0 atIndex:p->slots[7]];
        [enc setBuffer:p->sPrefBuf offset:0 atIndex:p->slots[8]];
        [enc setBuffer:p->sSuffBuf offset:0 atIndex:p->slots[9]];
        [enc dispatchThreadgroups:MTLSizeMake(p->g_supers, 1, 1) threadsPerThreadgroup:tpg];
        [enc memoryBarrierWithScope:MTLBarrierScopeBuffers];

        // Pass 4: rain_water_block(h, block_max, super_pref, super_suff, block_water, n, block_size, super_size, num_blocks, num_supers)
        [enc setComputePipelineState:r->passes[3].pipeline];
        [enc setBuffer:p->u3 offset:0 atIndex:p->slots[10]];
        [enc setBuffer:p->hBuf offset:0 atIndex:p->slots[11]];
        [enc setBuffer:p->bMaxBuf offset:0 atIndex:p->slots[12]];
        [enc setBuffer:p->sPrefBuf offset:0 atIndex:p->slots[13]];
        [enc setBuffer:p->sSuffBuf offset:0 atIndex:p->slots[14]];
        [enc setBuffer:p->bWaterBuf offset:0 atIndex:p->slots[15]];
        [enc dispatchThreadgroups:MTLSizeMake(p->g_blocks, 1, 1) threadsPerThreadgroup:tpg];

        [enc endEncoding];
        [cb commit];
        [cb waitUntilCompleted];
        if (cb.error) {
            snprintf(out.error, sizeof(out.error), "commandBuffer error: %s",
                     [[cb.error localizedDescription] UTF8String]);
            return out;
        }
        const uint32_t* bw = (const uint32_t*)[p->bWaterBuf contents];
        uint64_t sum = 0;
        for (uint32_t i = 0; i < p->num_blocks; i++) {
            sum += (uint64_t)bw[i];
        }
        out.wall_ms = now_ms() - tw0;
        out.gpu_ms = (cb.GPUEndTime - cb.GPUStartTime) * 1000.0;
        out.total_water = sum;
        out.ok = 1;
    }
    return out;
}
