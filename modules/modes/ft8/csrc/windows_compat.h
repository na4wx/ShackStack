// The C functions ft8_lib uses that Microsoft's C library does not have.
#pragma once
#include <string.h>

static inline char *stpcpy(char *to, const char *from) {
    size_t n = strlen(from);
    memcpy(to, from, n + 1);
    return to + n;
}
