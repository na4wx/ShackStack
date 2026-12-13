/* fldigi's regular expression wrapper, the two members FSQ uses. */
#pragma once
#include <regex>
class fre_t {
	std::regex r;
public:
	fre_t(const char *pattern, int) : r(pattern, std::regex::extended) {}
	bool match(const char *s) { return std::regex_search(s, r); }
};
#define REG_EXTENDED 1
