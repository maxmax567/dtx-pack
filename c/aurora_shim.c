/*
 * Shim para Aurora.
 * NO modifica aurora.c. Lo incluye tal cual, con main renombrado,
 * y expone solo 2 funciones + free para Rust.
 * aurora.c se queda en C, sin reescribir en Rust.
 */
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#define main aurora_main_unused
#include "aurora.c"
#undef main

int aurora_compress(const uint8_t *in, uint32_t n, uint8_t **out, uint32_t *out_len) {
    if (!out || !out_len) return -1;
    *out = NULL;
    *out_len = 0;
    if (n == 0) {
        uint8_t *buf = (uint8_t*)malloc(6);
        if (!buf) return -2;
        buf[0] = 0xA7; buf[1] = 0; buf[2] = 0; buf[3] = 0; buf[4] = 0; buf[5] = 0;
        *out = buf; *out_len = 6;
        return 0;
    }
    if (!in) return -1;
    size_t best = 0;
    uint8_t *bo = NULL;
    int bp = 0;
    for (int p = 0; p < NPRESET; p++) {
        size_t nn = 0;
        uint8_t *o = compress_preset(in, n, p, &nn);
        if (!o) { free(bo); return -2; }
        if (!bo || nn < best) { free(bo); bo = o; best = nn; bp = p; }
        else free(o);
    }
    uint8_t *buf = (uint8_t*)malloc(best + 6);
    if (!buf) { free(bo); return -2; }
    buf[0] = 0xA7; buf[1] = (uint8_t)bp;
    buf[2] = (uint8_t)n; buf[3] = (uint8_t)(n >> 8);
    buf[4] = (uint8_t)(n >> 16); buf[5] = (uint8_t)(n >> 24);
    memcpy(buf + 6, bo, best);
    free(bo);
    *out = buf; *out_len = (uint32_t)(best + 6);
    return 0;
}

int aurora_decompress(const uint8_t *in, uint32_t n, uint8_t **out, uint32_t *out_len) {
    if (!out || !out_len || !in || n < 6) return -1;
    if (in[0] != 0xA7) return -3;
    int preset = in[1];
    if (preset < 0 || preset >= NPRESET) return -3;
    uint32_t nn = (uint32_t)in[2] | ((uint32_t)in[3] << 8) | ((uint32_t)in[4] << 16) | ((uint32_t)in[5] << 24);
    *out = NULL; *out_len = 0;
    if (nn == 0) {
        uint8_t *buf = (uint8_t*)malloc(1);
        if (!buf) return -2;
        *out = buf; *out_len = 0;
        return 0;
    }
    init_tables();
    P *s = p_new(preset, nn);
    if (!s) return -2;
    byte_update(s); s->pos = 0;
    const uint8_t *src = in + 6;
    long sp = 0, sl = (long)n - 6;
    uint32_t x1 = 0, x2 = 0xFFFFFFFFu, x = 0;
    for (int i = 0; i < 4; i++) x = (x << 8) | (sp < sl ? src[sp++] : 0);
    for (uint32_t i = 0; i < nn; i++) {
        for (int j = 0; j < 8; j++) {
            int p = predict(s);
            uint32_t xm = x1 + (uint32_t)(((uint64_t)(x2 - x1) * (uint32_t)p) >> 16);
            int bit = x <= xm;
            if (bit) x2 = xm; else x1 = xm + 1;
            while (((x1 ^ x2) & 0xFF000000u) == 0) {
                x1 <<= 8; x2 = (x2 << 8) | 255; x = (x << 8) | (sp < sl ? src[sp++] : 0);
            }
            update(s, bit);
        }
    }
    uint8_t *buf = (uint8_t*)malloc(nn);
    if (!buf) { p_free(s); return -2; }
    memcpy(buf, s->buf, nn);
    p_free(s);
    *out = buf; *out_len = nn;
    return 0;
}

void aurora_free(void *p) { free(p); }
