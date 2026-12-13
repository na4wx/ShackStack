/* The IFKP and FSQ windows: heard lists, alerts, avatars and command queues.
 * None of it exists here. */
#pragma once
#include <ctime>
#include <string>
#include "host.h"
#include "re.h"
#include "timeops.h"

struct FTextTX {
	void clear() {}
	void addstr(const std::string &) {}
	int nextChar() { return -1; }
};
inline FTextTX *TransmitText = new FTextTX, *fsq_tx_text = new FTextTX;
inline choice_stub *btn_SELCAL = [] { auto *c = new choice_stub; c->value(1); return c; }();
template <class... T> inline void write_fsq_que(T...) {}
inline void fsq_que_clear() {}
/* The signal estimate of the station just heard, as "-7 db". */
void hostfsq_heard(const std::string &estimate);
inline void add_to_heard_list(const std::string &, const std::string &estimate) { hostfsq_heard(estimate); }
class fsq;
extern fsq *fsq_modem;
void fsq_xmt(std::string);
inline std::string heard_list() { return ""; }
inline void age_heard_list() {}
inline void enableSELCAL() {}
inline void close_fsqMonitor() {}
struct notify_dialog { void notify(const char *, double) {} };
inline void show_notifier(notify_dialog *) {}
inline const char *zshowtime() { return ""; }
inline int fl_utf8froma(char *, unsigned, const char *, unsigned) { return 0; }
inline time_t secs() { return time(nullptr); }
#define SET_THREAD_CANCEL()
#define SET_THREAD_ID(x)
#include "gettext.h"

inline void put_freq(double) {}
inline void activate_ifkp_image_item(bool) {}
inline int ifkp_get_avatar_pixel(int, int) { return 0; }
inline unsigned char tux_img[59 * 74 * 3];
namespace FSEL { inline const char *select(const char *, const char *, const char *) { return nullptr; } }
