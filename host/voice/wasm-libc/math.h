/* Freestanding libc shim for libopus on wasm32. sqrt/floor/ceil/fabs/rint
   lower to wasm instructions; the transcendentals come from Rust's libm
   (lib.rs re-exports them unmangled). */
#pragma once
#define sqrt(x) __builtin_sqrt(x)
#define sqrtf(x) __builtin_sqrtf(x)
#define floor(x) __builtin_floor(x)
#define floorf(x) __builtin_floorf(x)
#define ceil(x) __builtin_ceil(x)
#define ceilf(x) __builtin_ceilf(x)
#define fabs(x) __builtin_fabs(x)
#define fabsf(x) __builtin_fabsf(x)
#define HUGE_VAL __builtin_huge_val()
#define INFINITY __builtin_inff()
#define NAN __builtin_nanf("")
#define M_PI 3.14159265358979323846
static inline long lrintf(float x) { return (long)__builtin_rintf(x); }
static inline long lrint(double x) { return (long)__builtin_rint(x); }
double exp(double);
float expf(float);
double log(double);
float logf(float);
double log10(double);
float log10f(float);
double pow(double, double);
float powf(float, float);
double cos(double);
float cosf(float);
double sin(double);
float sinf(float);
double tan(double);
double atan(double);
float atanf(float);
double atan2(double, double);
float atan2f(float, float);
double tanh(double);
float tanhf(float);
