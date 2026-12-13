// The time calls fldigi's code makes, for Microsoft's library.
#pragma once
#include <time.h>

struct timeval {
    long tv_sec;
    long tv_usec;
};

#define CLOCK_REALTIME 0

static inline int clock_gettime(int, struct timespec *now) {
    return timespec_get(now, TIME_UTC) == TIME_UTC ? 0 : -1;
}

static inline int gettimeofday(struct timeval *tv, void *) {
    struct timespec now;
    timespec_get(&now, TIME_UTC);
    tv->tv_sec = (long)now.tv_sec;
    tv->tv_usec = now.tv_nsec / 1000;
    return 0;
}
