#include "shim.h"
#include <miniz/miniz.h>
static size_t got(void *c, mz_uint64 at, const void *d, size_t n) {
    const Out *o = c;
    (void)at;
    o->chunk(o->ctx, d, n);
    return n;
}
int shim_unpack(const char *path, const uint8_t *d, size_t n, const Out *o) {
    mz_zip_archive z = {0};
    char name[1024];
    int r = 0;
    if (!(path ? mz_zip_reader_init_file(&z, path, 0) : mz_zip_reader_init_mem(&z, d, n, 0))) return 1;
    mz_uint count = mz_zip_reader_get_num_files(&z);
    for (size_t i = o->next(o->ctx); !r && i < count; i = o->next(o->ctx)) {
        if (mz_zip_reader_is_file_a_directory(&z, (mz_uint)i)) continue;
        mz_zip_reader_get_filename(&z, (mz_uint)i, name, sizeof name);
        o->begin(o->ctx, name);
        if (!mz_zip_reader_extract_to_callback(&z, (mz_uint)i, got, (void *)o, 0)) r = 2;
        o->end(o->ctx);
    }
    mz_zip_reader_end(&z);
    return r;
}
int shim_pack(const In *in, size_t count, const char *path, void *ctx, void (*emit)(void *, const uint8_t *, size_t)) {
    mz_zip_archive z = {0};
    if (!(path ? mz_zip_writer_init_file(&z, path, 0) : mz_zip_writer_init_heap(&z, 0, 0))) return 1;
    for (size_t i = 0; i < count; i++)
        if (!(in[i].data ? mz_zip_writer_add_mem(&z, in[i].name, in[i].data, in[i].size, 6) : mz_zip_writer_add_file(&z, in[i].name, in[i].path, NULL, 0, 6))) return 2;
    if (path) {
        if (!mz_zip_writer_finalize_archive(&z)) return 3;
    } else {
        void *p;
        size_t n;
        if (!mz_zip_writer_finalize_heap_archive(&z, &p, &n)) return 3;
        emit(ctx, p, n);
        mz_free(p);
    }
    return !mz_zip_writer_end(&z);
}
