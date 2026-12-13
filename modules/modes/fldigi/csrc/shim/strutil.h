/* The few string helpers NAVTEX and weather fax use. */
#pragma once
#include <cstdarg>
#include <cstdio>
#include <string>
inline std::string strformat(const char *fmt, ...) {
	char buf[512];
	va_list ap;
	va_start(ap, fmt);
	vsnprintf(buf, sizeof(buf), fmt, ap);
	va_end(ap);
	return buf;
}
inline std::string ucasestr(std::string s) { for (auto &c : s) c = toupper(c); return s; }
inline std::string strreplace(std::string s, const std::string &from, const std::string &to) {
	for (size_t p = 0; (p = s.find(from, p)) != std::string::npos; p += to.size()) s.replace(p, from.size(), to);
	return s;
}
inline int levenshtein(const std::string &, const std::string &) { return 0; }
