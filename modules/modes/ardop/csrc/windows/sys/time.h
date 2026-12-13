// The one part of <sys/time.h> ardopcf uses, for Microsoft's C library.
#pragma once
#include <time.h>

struct timeval {
    long tv_sec;
    long tv_usec;
};

static inline int gettimeofday(struct timeval *tv, void *zone) {
    struct timespec now;
    (void)zone;
    timespec_get(&now, TIME_UTC);
    tv->tv_sec = (long)now.tv_sec;
    tv->tv_usec = now.tv_nsec / 1000;
    return 0;
}
