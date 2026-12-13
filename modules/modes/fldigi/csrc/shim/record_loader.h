/* fldigi's station list loader: ShackStack ships no list. */
#pragma once
#include <istream>
#include <sstream>
#include <string>
#include <utility>
template <class T> bool read_until_delim(char d, std::istream &s, T &v) {
	std::string field;
	if (!std::getline(s, field, d)) return false;
	std::istringstream(field) >> v;
	return true;
}
inline bool read_until_delim(char d, std::istream &s) {
	std::string field;
	return static_cast<bool>(std::getline(s, field, d));
}
template <class C> struct RecordLoader {
	static C &InstCatalog() { static C c; return c; }
	int LoadAndRegister() { return 0; }
	std::pair<std::string, bool> storage_filename() const { return {"", false}; }
};
