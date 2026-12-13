#pragma once
#include "gui_stub.h"
class picture : public Fl_Widget {
public:
	picture() {}
	picture(int, int, int, int) {}
	void save_png(const char *) {}
	void video(const unsigned char *, int) {}
	void noslant() {}
	void callback(void (*)(Fl_Widget *, void *)) {}
	void tooltip(const char *) {}
};
