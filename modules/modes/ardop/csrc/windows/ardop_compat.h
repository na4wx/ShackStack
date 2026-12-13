// HostInterface.c defines two string functions itself unless WIN32 is set, under
// names Microsoft's library already uses with other types. Declare the library's
// first, then give ardopcf's own copies their own names.
#pragma once
#include <ctype.h>
#include <string.h>

#define _memicmp ardop_memicmp
#define strupr ardop_strupr
