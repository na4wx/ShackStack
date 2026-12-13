/* jt9 can take its audio from WSJT-X through shared memory; ShackStack only ever
 * gives it files. GPL-3.0-or-later. */
#include <stddef.h>
void *shmem_address(void) { return NULL; }
int shmem_attach(void) { return 0; }
int shmem_detach(void) { return 1; }
int shmem_lock(void) { return 0; }
int shmem_unlock(void) { return 0; }
int shmem_size(void) { return 0; }
void shmem_setkey(char *const key) {}
