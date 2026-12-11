/* Freestanding libc shim for libopus on wasm32 — Rust's compiler-builtins
   supplies these (see build.rs). */
#pragma once
#include <stddef.h>
void *memcpy(void *, const void *, size_t);
void *memmove(void *, const void *, size_t);
void *memset(void *, int, size_t);
int memcmp(const void *, const void *, size_t);
