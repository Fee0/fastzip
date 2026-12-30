#include "shim.h"
#include <minizip-ng/mz.h>
#include <minizip-ng/mz_strm.h>
#include <minizip-ng/mz_strm_mem.h>
#include <minizip-ng/mz_zip.h>
#include <minizip-ng/mz_zip_rw.h>
int shim_unpack(const char *path, const uint8_t *d, size_t n, const Out *o) {
    void *z = mz_zip_reader_create();
    if (path ? mz_zip_reader_open_file(z, path) : mz_zip_reader_open_buffer(z, d, (int32_t)n, 0)) return 1;
    uint8_t *buf = malloc(CHUNK);
    size_t want = o->next(o->ctx);
    int32_t r = mz_zip_reader_goto_first_entry(z), k;
    for (size_t i = 0; r == MZ_OK; i++, r = mz_zip_reader_goto_next_entry(z)) {
        if (i != want) continue;
        if (mz_zip_reader_entry_is_dir(z) != MZ_OK) {
            mz_zip_file *f;
            if (mz_zip_reader_entry_get_info(z, &f) || mz_zip_reader_entry_open(z)) return 2;
            o->begin(o->ctx, f->filename);
            while ((k = mz_zip_reader_entry_read(z, buf, CHUNK)) > 0) o->chunk(o->ctx, buf, k);
            o->end(o->ctx);
            if (k < 0 || mz_zip_reader_entry_close(z)) return 3;
        }
        want = o->next(o->ctx);
    }
    free(buf);
    mz_zip_reader_close(z);
    mz_zip_reader_delete(&z);
    return r != MZ_END_OF_LIST;
}
int shim_pack(const In *in, size_t count, const char *path, void *ctx, void (*emit)(void *, const uint8_t *, size_t)) {
    void *z = mz_zip_writer_create(), *mem = NULL;
    mz_zip_writer_set_compress_method(z, MZ_COMPRESS_METHOD_DEFLATE);
    mz_zip_writer_set_compress_level(z, 6);
    if (path) {
        if (mz_zip_writer_open_file(z, path, 0, 0)) return 1;
    } else {
        mem = mz_stream_mem_create();
        mz_stream_mem_set_grow_size(mem, 64 << 20);
        if (mz_stream_open(mem, NULL, MZ_OPEN_MODE_CREATE) || mz_zip_writer_open(z, mem, 0)) return 1;
    }
    for (size_t i = 0; i < count; i++) {
        mz_zip_file f = {0};
        f.filename = in[i].name;
        f.compression_method = MZ_COMPRESS_METHOD_DEFLATE;
        f.flag = MZ_ZIP_FLAG_UTF8;
        if (in[i].data ? mz_zip_writer_add_buffer(z, in[i].data, (int32_t)in[i].size, &f) : mz_zip_writer_add_file(z, in[i].path, in[i].name)) return 2;
    }
    if (mz_zip_writer_close(z)) return 3;
    if (mem) {
        const void *p;
        int32_t n;
        mz_stream_mem_get_buffer(mem, &p);
        mz_stream_mem_get_buffer_length(mem, &n);
        emit(ctx, p, n);
        mz_stream_close(mem);
        mz_stream_mem_delete(&mem);
    }
    mz_zip_writer_delete(&z);
    return 0;
}
