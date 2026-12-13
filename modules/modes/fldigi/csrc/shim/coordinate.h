/* Station coordinates, only used by NAVTEX logging which is off. */
#pragma once
#include <istream>
#include <ostream>
#include <string>
namespace CoordinateT {
struct Single {
	bool is_lon() const { return false; }
	double angle() const { return 0; }
};
inline std::istream &operator>>(std::istream &s, Single &) { return s; }
struct Pair {
	Single lat_, lon_;
	Pair() {}
	Pair(const std::string &) {}
	const Single &latitude() const { return lat_; }
	const Single &longitude() const { return lon_; }
	Single &latitude() { return lat_; }
	Single &longitude() { return lon_; }
	std::string locator() const { return ""; }
	double distance(const Pair &) const { return 0; }
};
inline std::ostream &operator<<(std::ostream &s, const Pair &) { return s; }
}
