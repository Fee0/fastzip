/* Intel ISA-L and libdeflate behind the same few functions. A thread makes one State and reuses it. */
#include <isal/crc.h>
#include <isal/igzip_lib.h>
#include <libdeflate.h>
#include <stdlib.h>
#define CHUNK (128 << 10)
typedef struct {
    int isal, level;
    struct isal_zstream pack;
    struct inflate_state unpack;
    uint8_t *level_buf, *chunk;
    struct libdeflate_compressor *c;
    struct libdeflate_decompressor *d;
} State;
State *st_new(int isal, int level) {
    static const uint32_t size[] = {ISAL_DEF_LVL0_DEFAULT, ISAL_DEF_LVL1_DEFAULT, ISAL_DEF_LVL2_DEFAULT, ISAL_DEF_LVL3_DEFAULT};
    State *s = calloc(1, sizeof *s);
    s->isal = isal;
    s->level = level;
    if (isal) {
        s->level_buf = malloc(size[level] + 1);
        s->chunk = malloc(CHUNK);
        isal_deflate_init(&s->pack);
        s->pack.level = level;
        s->pack.level_buf = s->level_buf;
        s->pack.level_buf_size = size[level];
    } else {
        s->c = libdeflate_alloc_compressor(level);
        s->d = libdeflate_alloc_decompressor();
    }
    return s;
}
void st_free(State *s) {
    if (s->c) libdeflate_free_compressor(s->c);
    if (s->d) libdeflate_free_decompressor(s->d);
    free(s->level_buf);
    free(s->chunk);
    free(s);
}
uint32_t st_crc(State *s, uint32_t crc, const uint8_t *d, size_t n) {
    return s->isal ? crc32_gzip_refl(crc, d, n) : libdeflate_crc32(crc, d, n);
}
size_t st_bound(size_t n) { return n + n / 8 + 1024; }
/* Compressed size, or 0 on failure. */
size_t st_pack(State *s, const uint8_t *in, size_t n, uint8_t *out, size_t cap) {
    if (!s->isal) return libdeflate_deflate_compress(s->c, in, n, out, cap);
    isal_deflate_reset(&s->pack);
    s->pack.end_of_stream = 1;
    s->pack.next_in = (uint8_t *)in;
    s->pack.avail_in = (uint32_t)n;
    s->pack.next_out = out;
    s->pack.avail_out = (uint32_t)cap;
    if (isal_deflate(&s->pack) != COMP_OK || s->pack.internal_state.state != ZSTATE_END) return 0;
    return s->pack.total_out;
}
/* Unpacks a whole entry; 0 on success. */
int st_unpack(State *s, const uint8_t *in, size_t n, uint8_t *out, size_t size) {
    if (!s->isal) return libdeflate_deflate_decompress(s->d, in, n, out, size, NULL);
    isal_inflate_init(&s->unpack);
    s->unpack.next_in = (uint8_t *)in;
    s->unpack.avail_in = (uint32_t)n;
    s->unpack.next_out = out;
    s->unpack.avail_out = (uint32_t)size;
    return isal_inflate_stateless(&s->unpack) || s->unpack.total_out != size;
}
/* Unpacks piece by piece, which keeps the pieces in the CPU's cache. ISA-L only. */
int st_stream(State *s, const uint8_t *in, size_t n, uint32_t *crc, void *ctx, void (*piece)(void *, const uint8_t *, size_t)) {
    isal_inflate_init(&s->unpack);
    s->unpack.next_in = (uint8_t *)in;
    s->unpack.avail_in = (uint32_t)n;
    while (s->unpack.block_state != ISAL_BLOCK_FINISH) {
        s->unpack.next_out = s->chunk;
        s->unpack.avail_out = CHUNK;
        if (isal_inflate(&s->unpack)) return 1;
        size_t k = CHUNK - s->unpack.avail_out;
        if (!k && s->unpack.block_state != ISAL_BLOCK_FINISH) return 2;
        *crc = crc32_gzip_refl(*crc, s->chunk, k);
        piece(ctx, s->chunk, k);
    }
    return 0;
}
