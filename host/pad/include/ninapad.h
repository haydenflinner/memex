/* ninapad — C FFI for the iPad Nina front-end (literate-pad crate). */
#ifndef NINAPAD_H
#define NINAPAD_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct NinapadPad NinapadPad;

NinapadPad *ninapad_new(void);
/* Load a .loro document. NULL on failure — see ninapad_last_error(). */
NinapadPad *ninapad_load(const uint8_t *bytes, size_t len);
void ninapad_free(NinapadPad *pad);
const char *ninapad_last_error(void);

/* Full .loro export; free with ninapad_free_bytes. */
uint8_t *ninapad_save(NinapadPad *pad, size_t *out_len);
void ninapad_free_bytes(uint8_t *ptr, size_t len);
/* CRDT-merge a second .loro into the open doc. 0 on success. */
int ninapad_merge(NinapadPad *pad, const uint8_t *bytes, size_t len);
/* {"title", "cells", "strokes", "layers", "undo"} — free with ninapad_free_str. */
char *ninapad_info_json(NinapadPad *pad);
void ninapad_free_str(char *ptr);

/* Bind the renderer to a CAMetalLayer. w/h in points, scale = contentsScale. */
int ninapad_gpu_attach(NinapadPad *pad, void *ca_metal_layer, double w, double h, double scale);
void ninapad_resize(NinapadPad *pad, double w, double h, double scale);
/* Render one frame; nonzero while the engine wants more (animations etc.). */
int ninapad_render(NinapadPad *pad, double time_secs);

/* Camera, screen-space pixels. */
void ninapad_pan(NinapadPad *pad, double dx, double dy);
void ninapad_zoom(NinapadPad *pad, double sx, double sy, double factor);
void ninapad_set_view(NinapadPad *pad);

/* Ink. "comment" (orange) or "code" (teal). Screen pixels for sx/sy. */
void ninapad_set_pen(NinapadPad *pad, const char *name);
void ninapad_ink_begin(NinapadPad *pad, double sx, double sy, double pressure, double time_ms);
void ninapad_ink_move(NinapadPad *pad, double sx, double sy, double pressure, double time_ms);
void ninapad_ink_end(NinapadPad *pad);
void ninapad_ink_cancel(NinapadPad *pad);
int ninapad_undo(NinapadPad *pad);
int ninapad_redo(NinapadPad *pad);

#ifdef __cplusplus
}
#endif
#endif
