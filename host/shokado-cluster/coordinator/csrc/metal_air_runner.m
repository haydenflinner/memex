#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <stdint.h>
#include <stddef.h>
#include <string.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <fcntl.h>
#include <unistd.h>
#include <mach/mach_time.h>

typedef struct {
    int ok;
    char gpu_name[128];
    char error[256];
    double lib_compile_ms;
    double pipe_compile_ms;
    double gpu_ms;
    double wall_ms;
    uint32_t counts[8];
    uint32_t games_slot;
    uint32_t counts_slot;
    uint32_t params_slot;
} MetalAirBenchResult;

static double now_ms(void) {
    static mach_timebase_info_data_t tb = {0, 0};
    if (tb.denom == 0) mach_timebase_info(&tb);
    return (double)mach_absolute_time() * (double)tb.numer / (double)tb.denom / 1e6;
}

typedef struct {
    id<MTLDevice> device;
    id<MTLCommandQueue> queue;
    id<MTLComputePipelineState> pipeline;
    uint32_t games_slot;
    uint32_t counts_slot;
    uint32_t params_slot;
    double lib_compile_ms;
    double pipe_compile_ms;
    char gpu_name[128];
    char error[256];
    int ok;
} MetalAirRunner;

MetalAirRunner* metal_air_runner_new(
    const uint8_t* air_bytes,
    size_t air_len,
    const char* entry_name,
    size_t entry_len
) {
    MetalAirRunner* r = (MetalAirRunner*)calloc(1, sizeof(MetalAirRunner));
    @autoreleasepool {
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        if (!device) {
            snprintf(r->error, sizeof(r->error), "MTLCreateSystemDefaultDevice returned nil");
            return r;
        }
        r->device = device;
        r->queue = [device newCommandQueue];
        const char* dname = [[device name] UTF8String];
        if (dname) strncpy(r->gpu_name, dname, sizeof(r->gpu_name) - 1);

        double t0 = now_ms();
        dispatch_data_t ddata = dispatch_data_create(
            air_bytes, air_len, dispatch_get_main_queue(), DISPATCH_DATA_DESTRUCTOR_DEFAULT
        );
        NSError* err = nil;
        id<MTLLibrary> lib = [device newLibraryWithData:ddata error:&err];
        r->lib_compile_ms = now_ms() - t0;
        if (!lib) {
            snprintf(r->error, sizeof(r->error), "newLibraryWithData: %s",
                     err ? [[err localizedDescription] UTF8String] : "unknown");
            return r;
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
            snprintf(r->error, sizeof(r->error), "function '%.*s' not found in Metal AIR library",
                     (int)entry_len, entry_name);
            return r;
        }

        double t1 = now_ms();
        MTLComputePipelineReflection* refl = nil;
        id<MTLComputePipelineState> pipe =
            [device newComputePipelineStateWithFunction:fn
                                                options:MTLPipelineOptionBindingInfo
                                             reflection:&refl
                                                  error:&err];
        r->pipe_compile_ms = now_ms() - t1;
        if (!pipe) {
            snprintf(r->error, sizeof(r->error), "newComputePipelineState: %s",
                     err ? [[err localizedDescription] UTF8String] : "unknown");
            return r;
        }

        r->pipeline = pipe;
        r->games_slot = 0;
        r->counts_slot = 1;
        r->params_slot = 2;

        if (refl) {
            for (id<MTLBinding> b in refl.bindings) {
                if (b.type != MTLBindingTypeBuffer) continue;
                const char* bname = [b.name UTF8String];
                if (!bname) continue;
                if (strstr(bname, "storage0") != NULL) {
                    r->games_slot = (uint32_t)b.index;
                } else if (strstr(bname, "storage1") != NULL) {
                    r->counts_slot = (uint32_t)b.index;
                } else if (strstr(bname, "constant") != NULL) {
                    r->params_slot = (uint32_t)b.index;
                }
            }
        }
        r->ok = 1;
    }
    return r;
}

void metal_air_runner_free(MetalAirRunner* r) {
    if (!r) return;
    r->pipeline = nil;
    r->queue = nil;
    r->device = nil;
    free(r);
}

// Allocate page-aligned unified memory zero-copy buffer directly accessible by CPU & GPU
void* metal_air_alloc_shared(size_t bytes) {
    size_t page = (size_t)sysconf(_SC_PAGESIZE);
    size_t aligned = (bytes + page - 1) & ~(page - 1);
    if (aligned == 0) aligned = page;
    void* ptr = NULL;
    if (posix_memalign(&ptr, page, aligned) != 0) return NULL;
    return ptr;
}

void metal_air_free_shared(void* ptr) {
    free(ptr);
}

// Execute Metal AIR compute kernel directly over zero-copy unified memory!
// `games_ptr` MUST be page-aligned (from metal_air_alloc_shared or mmap).
MetalAirBenchResult metal_air_run_zerocopy(
    MetalAirRunner* r,
    void* games_ptr,
    size_t n_games,
    uint32_t min_elo,
    uint32_t workgroups,
    uint32_t wg_size,
    int trials
) {
    MetalAirBenchResult out;
    memset(&out, 0, sizeof(out));
    if (!r || !r->ok) {
        if (r) strncpy(out.error, r->error, sizeof(out.error) - 1);
        else snprintf(out.error, sizeof(out.error), "null runner");
        return out;
    }
    strncpy(out.gpu_name, r->gpu_name, sizeof(out.gpu_name) - 1);
    out.lib_compile_ms = r->lib_compile_ms;
    out.pipe_compile_ms = r->pipe_compile_ms;
    out.games_slot = r->games_slot;
    out.counts_slot = r->counts_slot;
    out.params_slot = r->params_slot;

    @autoreleasepool {
        size_t page = (size_t)sysconf(_SC_PAGESIZE);
        size_t raw_bytes = n_games * sizeof(uint32_t);
        size_t aligned_bytes = (raw_bytes + page - 1) & ~(page - 1);
        if (aligned_bytes == 0) aligned_bytes = page;

        // ZERO-COPY unified memory wrap: 0 bytes copied!
        id<MTLBuffer> gamesBuf =
            [r->device newBufferWithBytesNoCopy:games_ptr
                                         length:aligned_bytes
                                        options:MTLResourceStorageModeShared
                                    deallocator:nil];
        if (!gamesBuf) {
            snprintf(out.error, sizeof(out.error), "newBufferWithBytesNoCopy failed");
            return out;
        }

        id<MTLBuffer> countsBuf =
            [r->device newBufferWithLength:64 options:MTLResourceStorageModeShared];
        uint32_t params_data[4] = { (uint32_t)n_games, min_elo, workgroups * wg_size, 0 };
        id<MTLBuffer> paramsBuf =
            [r->device newBufferWithBytes:params_data
                                   length:sizeof(params_data)
                                  options:MTLResourceStorageModeShared];

        MTLSize grid = MTLSizeMake(workgroups, 1, 1);
        MTLSize tpg = MTLSizeMake(wg_size, 1, 1);

        double best_wall = 1e9;
        double best_gpu = 1e9;

        int total_runs = trials + 1; // 1 warmup + N timed trials
        for (int t = 0; t < total_runs; t++) {
            memset([countsBuf contents], 0, 64);

            double tw0 = now_ms();
            id<MTLCommandBuffer> cb = [r->queue commandBuffer];
            id<MTLComputeCommandEncoder> enc = [cb computeCommandEncoder];
            [enc setComputePipelineState:r->pipeline];
            [enc setBuffer:gamesBuf offset:0 atIndex:r->games_slot];
            [enc setBuffer:countsBuf offset:0 atIndex:r->counts_slot];
            [enc setBuffer:paramsBuf offset:0 atIndex:r->params_slot];
            [enc dispatchThreadgroups:grid threadsPerThreadgroup:tpg];
            [enc endEncoding];
            [cb commit];
            [cb waitUntilCompleted];
            double tw = now_ms() - tw0;

            if (cb.error) {
                snprintf(out.error, sizeof(out.error), "commandBuffer error: %s",
                         [[cb.error localizedDescription] UTF8String]);
                return out;
            }

            double tgpu = (cb.GPUEndTime - cb.GPUStartTime) * 1000.0;
            if (t > 0) {
                if (tw < best_wall) {
                    best_wall = tw;
                    best_gpu = tgpu;
                }
            }
            memcpy(out.counts, [countsBuf contents], sizeof(out.counts));
        }

        out.wall_ms = best_wall;
        out.gpu_ms = best_gpu;
        out.ok = 1;
    }
    return out;
}

// Direct disk-file mmap -> Metal zero-copy unified memory compute!
MetalAirBenchResult metal_air_run_mmap_file(
    MetalAirRunner* r,
    const char* path,
    size_t n_games,
    uint32_t min_elo,
    uint32_t workgroups,
    uint32_t wg_size,
    int trials
) {
    MetalAirBenchResult out;
    memset(&out, 0, sizeof(out));
    int fd = open(path, O_RDONLY);
    if (fd < 0) {
        snprintf(out.error, sizeof(out.error), "open(%s) failed", path);
        return out;
    }
    struct stat st;
    if (fstat(fd, &st) != 0) {
        close(fd);
        snprintf(out.error, sizeof(out.error), "fstat failed");
        return out;
    }
    size_t page = (size_t)sysconf(_SC_PAGESIZE);
    size_t map_len = ((size_t)st.st_size + page - 1) & ~(page - 1);
    void* mapped = mmap(NULL, map_len, PROT_READ, MAP_SHARED, fd, 0);
    close(fd);
    if (mapped == MAP_FAILED) {
        snprintf(out.error, sizeof(out.error), "mmap failed");
        return out;
    }
    // Hint sequential page-in
    madvise(mapped, map_len, MADV_SEQUENTIAL);
    out = metal_air_run_zerocopy(r, mapped, n_games, min_elo, workgroups, wg_size, trials);
    munmap(mapped, map_len);
    return out;
}
