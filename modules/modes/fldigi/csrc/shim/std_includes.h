// Standard headers fldigi's sources use without including: Apple's library
// brings them in by way of others, GNU's and Microsoft's do not.
#ifdef __cplusplus
#include <algorithm>
#include <climits>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <iterator>
#ifdef _MSC_VER
#include <ctime>
// POSIX's thread-safe gmtime, which Microsoft spells the other way round.
inline struct tm *gmtime_r(const time_t *when, struct tm *out) { return gmtime_s(out, when) == 0 ? out : nullptr; }
inline struct tm *localtime_r(const time_t *when, struct tm *out) { return localtime_s(out, when) == 0 ? out : nullptr; }
#endif
#endif
