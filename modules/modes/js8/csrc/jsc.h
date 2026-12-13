// Declares the parts of JS8Call's JSC class that its word tables define.
// GPL-3.0-or-later.
#pragma once
struct Tuple { char const * str; int size; int index; };
class JSC
{
public:
  static const Tuple map[262144];
  static const Tuple list[262144];
  static const Tuple prefix[103];
};
