/* SCAMP's signal browser, which ShackStack does not have, and the sleep its unused
 * timing helper asks for. GPL-3.0-or-later. */
#pragma once
#include <cerrno>
#include <ctime>
#include <sys/time.h>
#include "modem.h"
class view_scamp {
public:
	void restart() {}
	void clear() {}
	void clearch(int) {}
	void rx_process(const double *, int) {}
};
inline int nano_sleep(const struct timespec *, struct timespec *) { return 0; }
