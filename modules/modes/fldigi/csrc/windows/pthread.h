// What fldigi's code uses of <pthread.h>, for Microsoft's library. The Rust
// wrapper serialises every call, so its locks have nothing to do. No thread is
// ever started: the one fldigi would start (FSQ's sounder) is reported as failed,
// and ShackStack sends its own heartbeats.
#pragma once

typedef int pthread_mutex_t;
typedef int pthread_t;
#define PTHREAD_MUTEX_INITIALIZER 0

static inline int pthread_mutex_init(pthread_mutex_t *, const void *) { return 0; }
static inline int pthread_mutex_destroy(pthread_mutex_t *) { return 0; }
static inline int pthread_mutex_lock(pthread_mutex_t *) { return 0; }
static inline int pthread_mutex_unlock(pthread_mutex_t *) { return 0; }
static inline int pthread_create(pthread_t *, const void *, void *(*)(void *), void *) { return -1; }
static inline int pthread_join(pthread_t, void **) { return 0; }
