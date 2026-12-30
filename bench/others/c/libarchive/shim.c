#include "shim.h"
#include <archive.h>
#include <archive_entry.h>
#include <stdio.h>
#include <windows.h>
/* fopen would read the UTF-8 path as ANSI. */
static FILE *open_utf8(const char *path) {
    wchar_t w[4096];
    return MultiByteToWideChar(CP_UTF8, 0, path, -1, w, 4096) ? _wfopen(w, L"rb") : NULL;
}
int shim_unpack(const char *path, const uint8_t *d, size_t n, const Out *o) {
    struct archive *a = archive_read_new();
    struct archive_entry *e;
    int r;
    archive_read_support_format_zip_seekable(a);
    if (path ? archive_read_open_filename(a, path, 1 << 20) : archive_read_open_memory(a, d, n)) return 1;
    size_t want = o->next(o->ctx);
    for (size_t i = 0; (r = archive_read_next_header(a, &e)) == ARCHIVE_OK; i++) {
        if (i != want) continue;
        if (archive_entry_filetype(e) != AE_IFDIR) {
            const void *b;
            size_t k;
            la_int64_t at;
            o->begin(o->ctx, archive_entry_pathname_utf8(e));
            while ((r = archive_read_data_block(a, &b, &k, &at)) == ARCHIVE_OK) o->chunk(o->ctx, b, k);
            o->end(o->ctx);
            if (r != ARCHIVE_EOF) return 2;
        }
        want = o->next(o->ctx);
    }
    archive_read_free(a);
    return r != ARCHIVE_EOF;
}
typedef struct {
    void *ctx;
    void (*emit)(void *, const uint8_t *, size_t);
} To;
static la_ssize_t put(struct archive *a, void *c, const void *d, size_t n) {
    To *t = c;
    (void)a;
    t->emit(t->ctx, d, n);
    return n;
}
int shim_pack(const In *in, size_t count, const char *path, void *ctx, void (*emit)(void *, const uint8_t *, size_t)) {
    struct archive *a = archive_write_new();
    To t = {ctx, emit};
    static uint8_t buf[1 << 20];
    archive_write_set_format_zip(a);
    if (archive_write_set_options(a, "zip:compression=deflate,zip:compression-level=6")) return 1;
    if (path ? archive_write_open_filename(a, path) : archive_write_open(a, &t, NULL, put, NULL)) return 2;
    for (size_t i = 0; i < count; i++) {
        struct archive_entry *e = archive_entry_new();
        FILE *f = in[i].data ? NULL : open_utf8(in[i].path);
        size_t size = in[i].size, k;
        if (!f && !in[i].data) return 6;
        if (f) {
            setvbuf(f, NULL, _IONBF, 0);
            _fseeki64(f, 0, SEEK_END);
            size = _ftelli64(f);
            _fseeki64(f, 0, SEEK_SET);
        }
        archive_entry_set_pathname_utf8(e, in[i].name);
        archive_entry_set_size(e, size);
        archive_entry_set_filetype(e, AE_IFREG);
        archive_entry_set_perm(e, 0644);
        if (archive_write_header(a, e)) return 3;
        if (f) {
            while ((k = fread(buf, 1, sizeof buf, f)) > 0)
                if (archive_write_data(a, buf, k) < 0) return 4;
            fclose(f);
        } else
            for (size_t at = 0; at < size; at += k) {
                k = size - at < sizeof buf ? size - at : sizeof buf;
                if (archive_write_data(a, in[i].data + at, k) < 0) return 4;
            }
        archive_entry_free(e);
    }
    if (archive_write_close(a)) return 5;
    archive_write_free(a);
    return 0;
}
