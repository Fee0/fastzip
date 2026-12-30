/* What each C library's shim.c offers to common/src/lib.rs. Every function returns 0 on success. */
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#define CHUNK (64 << 10)
typedef struct {
    void *ctx;
    size_t (*next)(void *);                              /* index of the next entry for this thread, ascending */
    void (*begin)(void *, const char *name);
    void (*chunk)(void *, const uint8_t *, size_t);
    void (*end)(void *);
} Out;
typedef struct {
    const char *name, *path;
    const uint8_t *data; /* NULL: read the file at path */
    size_t size;
} In;
/* Archive from path, or from memory if path is NULL. */
int shim_unpack(const char *path, const uint8_t *d, size_t n, const Out *o);
/* Archive to path, or to emit() if path is NULL. Deflate level 6. */
int shim_pack(const In *in, size_t count, const char *path, void *ctx, void (*emit)(void *, const uint8_t *, size_t));
