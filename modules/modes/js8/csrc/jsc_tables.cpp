// Read access to JS8Call's JSC word tables. GPL-3.0-or-later.
#include "jsc.h"

extern "C" char const * js8_jsc(int table, unsigned at, int * size, int * index)
{
  Tuple const * t = nullptr;
  if (table == 0 && at < 262144) t = &JSC::map[at];
  if (table == 1 && at < 262144) t = &JSC::list[at];
  if (table == 2 && at < 103)    t = &JSC::prefix[at];
  if (!t) return nullptr;
  *size  = t->size;
  *index = t->index;
  return t->str;
}
