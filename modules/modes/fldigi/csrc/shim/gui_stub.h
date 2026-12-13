/* The modems mention picture windows and widgets; ShackStack has its own UI, so these do nothing. */
#pragma once
class Fl_Widget { public: void hide() {} void show() {} void redraw() {} void activate() {} void deactivate() {} void value(int) {} int value() { return 0; } void label(const char *) {} int visible() { return 1; } };
class Fl_Double_Window : public Fl_Widget {};
class Fl_Button : public Fl_Widget {};
// Keeps what is set: the Hellschreiber modem reports its filter width this way.
class Fl_Value_Slider : public Fl_Widget { double kept = 0; public: void value(double v) { kept = v; } double value() { return kept; } };
class Fl_Shared_Image { public: void reload() {} int count() { return 0; } void release() {} int w() { return 0; } int h() { return 0; } int d() { return 0; } static Fl_Shared_Image *get(const char *, int = 0, int = 0) { return nullptr; } const char *const *data() { return nullptr; } Fl_Shared_Image *copy(int, int) { return nullptr; } };
class Fl_Group : public Fl_Widget { public: int x() { return 0; } int y() { return 0; } int w() { return 0; } int h() { return 0; } void add(Fl_Widget *) {} };
#define FL_PATH_MAX 2048
