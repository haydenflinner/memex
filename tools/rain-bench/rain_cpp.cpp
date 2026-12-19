// r[impl bench.rain-water.harness]
// Reproducible C++20 Trapping Rain Water benchmark for Apple M3 Max.
// Compares:
//   1. Idiomatic <numeric> std::inclusive_scan (prefix-max + reverse suffix-max
//      + std::transform_reduce).
//   2. Optimal hand-written two-pointer O(1)-space loop.
//
// Build (Phase 2 on M3 Max):
//   clang++ -O3 -std=c++20 -march=native -o rain_cpp tools/rain-bench/rain_cpp.cpp
// Run:
//   ./rain_cpp --n 10000000 --warmup 30 --runs 30
//   ./rain_cpp --n 100000000 --warmup 30 --runs 30

#include <algorithm>
#include <chrono>
#include <cstdint>
#include <cstdlib>
#include <iomanip>
#include <iostream>
#include <numeric>
#include <string>
#include <string_view>
#include <vector>

namespace {

constexpr uint32_t kDefaultSeed = 0x9E3779B9u; // 2654435769
constexpr uint32_t kHeightMask = 1023u;        // elevations in [0, 1023]

// Exact cross-language deterministic PRNG (matches rain.lina & rain_gpu_metal.rs).
inline uint32_t xorshift32(uint32_t& state) {
    state ^= state << 13;
    state ^= state >> 17;
    state ^= state << 5;
    return state;
}

std::vector<uint32_t> generate_heights(std::size_t n, uint32_t seed) {
    std::vector<uint32_t> h(n);
    uint32_t state = seed;
    for (std::size_t i = 0; i < n; ++i) {
        h[i] = xorshift32(state) & kHeightMask;
    }
    return h;
}

uint64_t trap_numeric_scan(const std::vector<uint32_t>& h,
                           std::vector<uint32_t>& pref,
                           std::vector<uint32_t>& suff) {
    if (h.empty()) {
        return 0;
    }
    auto max_op = [](uint32_t a, uint32_t b) { return a > b ? a : b; };
    std::inclusive_scan(h.begin(), h.end(), pref.begin(), max_op);
    std::inclusive_scan(h.rbegin(), h.rend(), suff.rbegin(), max_op);
    return std::transform_reduce(
        h.begin(), h.end(), uint64_t{0}, std::plus<uint64_t>{},
        [&](const uint32_t& elem) -> uint64_t {
            const std::size_t i = static_cast<std::size_t>(&elem - h.data());
            const uint32_t wall = std::min(pref[i], suff[i]);
            return static_cast<uint64_t>(wall - elem);
        });
}

uint64_t trap_two_pointer(const std::vector<uint32_t>& h) {
    if (h.empty()) {
        return 0;
    }
    std::size_t l = 0;
    std::size_t r = h.size() - 1;
    uint32_t lmax = 0;
    uint32_t rmax = 0;
    uint64_t water = 0;
    const uint32_t* v = h.data();
    while (l <= r) {
        if (lmax < rmax) {
            const uint32_t hl = v[l];
            if (hl > lmax) {
                lmax = hl;
            } else {
                water += static_cast<uint64_t>(lmax - hl);
            }
            ++l;
        } else {
            const uint32_t hr = v[r];
            if (hr > rmax) {
                rmax = hr;
            } else {
                water += static_cast<uint64_t>(rmax - hr);
            }
            if (r == 0) {
                break;
            }
            --r;
        }
    }
    return water;
}

struct Stats {
    double median_ms = 0.0;
    double min_ms = 0.0;
    double gbps = 0.0;
    uint64_t checksum = 0;
};

Stats summarize(std::vector<double>& times_ms, uint64_t checksum, double logical_bytes) {
    std::sort(times_ms.begin(), times_ms.end());
    const std::size_t k = times_ms.size();
    const double median =
        (k % 2 == 1) ? times_ms[k / 2] : 0.5 * (times_ms[k / 2 - 1] + times_ms[k / 2]);
    const double min_v = times_ms.front();
    const double gbps = (logical_bytes / 1e9) / (median / 1e3);
    return Stats{median, min_v, gbps, checksum};
}

// Keep optimizer from eliding timed loops.
volatile uint64_t g_sink = 0;

struct Options {
    std::size_t n = 10'000'000;
    int warmup = 30;
    int runs = 30;
    uint32_t seed = kDefaultSeed;
    bool json = false;
};

Options parse_args(int argc, char** argv) {
    Options opt;
    for (int i = 1; i < argc; ++i) {
        std::string_view arg(argv[i]);
        auto next_val = [&]() -> const char* {
            if (i + 1 >= argc) {
                std::cerr << "missing value for " << arg << "\n";
                std::exit(2);
            }
            return argv[++i];
        };
        if (arg == "--n") {
            opt.n = static_cast<std::size_t>(std::strtoull(next_val(), nullptr, 10));
        } else if (arg == "--warmup") {
            opt.warmup = std::atoi(next_val());
        } else if (arg == "--runs") {
            opt.runs = std::atoi(next_val());
        } else if (arg == "--seed") {
            opt.seed = static_cast<uint32_t>(std::strtoul(next_val(), nullptr, 10));
        } else if (arg == "--json") {
            opt.json = true;
        } else if (arg == "--help" || arg == "-h") {
            std::cout << "usage: rain_cpp [--n N] [--warmup W] [--runs R] [--seed S] [--json]\n";
            std::exit(0);
        } else {
            std::cerr << "unknown arg: " << arg << "\n";
            std::exit(2);
        }
    }
    return opt;
}

} // namespace

int main(int argc, char** argv) {
    // Classic 12-bar sanity check before timing.
    const std::vector<uint32_t> classic = {0, 1, 0, 2, 1, 0, 1, 3, 2, 1, 2, 1};
    std::vector<uint32_t> cp(classic.size()), cs(classic.size());
    const uint64_t classic_scan = trap_numeric_scan(classic, cp, cs);
    const uint64_t classic_2p = trap_two_pointer(classic);
    if (classic_scan != 6 || classic_2p != 6) {
        std::cerr << "FAIL classic check: scan=" << classic_scan << " two_ptr=" << classic_2p
                  << " expected=6\n";
        return 1;
    }

    const Options opt = parse_args(argc, argv);
    if (opt.n == 0 || opt.runs <= 0) {
        std::cerr << "FAIL: --n and --runs must be > 0\n";
        return 2;
    }

    const std::vector<uint32_t> h = generate_heights(opt.n, opt.seed);
    std::vector<uint32_t> pref(opt.n);
    std::vector<uint32_t> suff(opt.n);

    // Effective input bytes read once (apples-to-apples logical bandwidth).
    const double input_bytes = static_cast<double>(opt.n) * sizeof(uint32_t);
    // Physical traffic of 3-pass <numeric> scan: read h + write pref + read h + write suff + read 3 arrays.
    const double scan_traffic_bytes = input_bytes * 7.0;

    // 1. C++20 <numeric> inclusive_scan
    uint64_t scan_sum = 0;
    for (int i = 0; i < opt.warmup; ++i) {
        scan_sum = trap_numeric_scan(h, pref, suff);
        g_sink ^= scan_sum;
    }
    std::vector<double> scan_times;
    scan_times.reserve(static_cast<std::size_t>(opt.runs));
    for (int i = 0; i < opt.runs; ++i) {
        const auto t0 = std::chrono::steady_clock::now();
        scan_sum = trap_numeric_scan(h, pref, suff);
        const auto t1 = std::chrono::steady_clock::now();
        g_sink ^= scan_sum;
        scan_times.push_back(std::chrono::duration<double, std::milli>(t1 - t0).count());
    }
    const Stats scan_stats = summarize(scan_times, scan_sum, input_bytes);
    const double scan_dram_gbps = (scan_traffic_bytes / 1e9) / (scan_stats.median_ms / 1e3);

    // 2. Optimal hand-written two-pointer O(1)-space
    uint64_t tp_sum = 0;
    for (int i = 0; i < opt.warmup; ++i) {
        tp_sum = trap_two_pointer(h);
        g_sink ^= tp_sum;
    }
    std::vector<double> tp_times;
    tp_times.reserve(static_cast<std::size_t>(opt.runs));
    for (int i = 0; i < opt.runs; ++i) {
        const auto t0 = std::chrono::steady_clock::now();
        tp_sum = trap_two_pointer(h);
        const auto t1 = std::chrono::steady_clock::now();
        g_sink ^= tp_sum;
        tp_times.push_back(std::chrono::duration<double, std::milli>(t1 - t0).count());
    }
    const Stats tp_stats = summarize(tp_times, tp_sum, input_bytes);

    if (scan_sum != tp_sum) {
        std::cerr << "FAIL checksum mismatch: scan=" << scan_sum << " two_ptr=" << tp_sum << "\n";
        return 1;
    }

    std::cout << std::fixed << std::setprecision(4);
    if (opt.json) {
        std::cout << "{\"n\":" << opt.n << ",\"seed\":" << opt.seed
                  << ",\"checksum\":" << scan_sum
                  << ",\"warmup\":" << opt.warmup << ",\"runs\":" << opt.runs
                  << ",\"numeric_scan\":{\"median_ms\":" << scan_stats.median_ms
                  << ",\"min_ms\":" << scan_stats.min_ms
                  << ",\"effective_gbps\":" << scan_stats.gbps
                  << ",\"dram_gbps\":" << scan_dram_gbps << "}"
                  << ",\"two_pointer\":{\"median_ms\":" << tp_stats.median_ms
                  << ",\"min_ms\":" << tp_stats.min_ms
                  << ",\"effective_gbps\":" << tp_stats.gbps << "}}\n";
    } else {
        std::cout << "rain_cpp n=" << opt.n << " seed=" << opt.seed
                  << " warmup=" << opt.warmup << " runs=" << opt.runs
                  << " checksum=" << scan_sum << " max_diff=0\n";
        std::cout << "  cpp_numeric_scan  median=" << scan_stats.median_ms
                  << " ms  min=" << scan_stats.min_ms
                  << " ms  eff=" << scan_stats.gbps
                  << " GB/s  dram~=" << scan_dram_gbps << " GB/s\n";
        std::cout << "  cpp_two_pointer   median=" << tp_stats.median_ms
                  << " ms  min=" << tp_stats.min_ms
                  << " ms  eff=" << tp_stats.gbps << " GB/s\n";
    }
    return 0;
}
