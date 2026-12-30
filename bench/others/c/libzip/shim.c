#include "shim.h"
#include <zip.h>
int shim_unpack(const char *path, const uint8_t *d, size_t n, const Out *o) {
    zip_error_t e;
    int err = 0, r = 0;
    zip_t *z = path ? zip_open(path, ZIP_RDONLY, &err) : zip_open_from_source(zip_source_buffer_create(d, n, 0, &e), ZIP_RDONLY, &e);
    if (!z) return 1;
    uint8_t *buf = malloc(CHUNK);
    zip_int64_t count = zip_get_num_entries(z, 0);
    for (size_t i = o->next(o->ctx); !r && i < (size_t)count; i = o->next(o->ctx)) {
        const char *name = zip_get_name(z, i, 0);
        if (name[strlen(name) - 1] == '/') continue;
        zip_file_t *f = zip_fopen_index(z, i, 0);
        if (!f) { r = 2; break; }
        zip_int64_t k;
        o->begin(o->ctx, name);
        while ((k = zip_fread(f, buf, CHUNK)) > 0) o->chunk(o->ctx, buf, k);
        o->end(o->ctx);
        if (k < 0 || zip_fclose(f)) r = 3;
    }
    free(buf);
    zip_discard(z);
    return r;
}
int shim_pack(const In *in, size_t count, const char *path, void *ctx, void (*emit)(void *, const uint8_t *, size_t)) {
    zip_error_t e;
    int err = 0;
    zip_source_t *mem = NULL;
    zip_t *z;
    if (path) z = zip_open(path, ZIP_CREATE | ZIP_TRUNCATE, &err);
    else {
        mem = zip_source_buffer_create(NULL, 0, 0, &e);
        zip_source_keep(mem);
        z = zip_open_from_source(mem, ZIP_TRUNCATE, &e);
    }
    if (!z) return 1;
    for (size_t i = 0; i < count; i++) {
        zip_source_t *s = in[i].data ? zip_source_buffer(z, in[i].data, in[i].size, 0) : zip_source_file(z, in[i].path, 0, -1);
        zip_int64_t k = zip_file_add(z, in[i].name, s, 0);
        if (k < 0 || zip_set_file_compression(z, k, ZIP_CM_DEFLATE, 6)) return 2;
    }
    if (zip_close(z)) return 3;
    if (mem) {
        uint8_t *buf = malloc(1 << 20);
        zip_int64_t k;
        if (zip_source_open(mem)) return 4;
        while ((k = zip_source_read(mem, buf, 1 << 20)) > 0) emit(ctx, buf, k);
        zip_source_close(mem);
        zip_source_free(mem);
        free(buf);
    }
    return 0;
}
