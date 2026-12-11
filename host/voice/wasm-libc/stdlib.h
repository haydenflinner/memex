/* Freestanding libc shim for libopus on wasm32 — allocation is Rust's
   (lib.rs `malloc`/`free`). */
#pragma once
#include <stddef.h>
void *malloc(size_t);
void *calloc(size_t, size_t);
void *realloc(void *, size_t);
void free(void *);
void abort(void) __attribute__((noreturn));
#define abs(x) __builtin_abs(x)
