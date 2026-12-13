#pragma once
#include "../gui_stub.h"
#pragma once
inline const char *fl_filename_name(const char *p) { const char *s = p; for (; *p; ++p) if (*p == '/') s = p + 1; return s; }
