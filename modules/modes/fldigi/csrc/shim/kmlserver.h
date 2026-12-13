#pragma once
#include <string>
#include "coordinate.h"
struct KmlServer {
	struct CustomDataT { template <class T> void Push(const char *, const T &) {} };
	static KmlServer *GetInstance() { static KmlServer k; return &k; }
	template <class... T> void Broadcast(T &&...) {}
};
