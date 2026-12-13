// boost::augmented_crc, the one function of Boost.CRC that JS8 uses: the message
// is divided as given (most significant bit first), with no zero bits appended.
#pragma once
#include <cstddef>
namespace boost {
template <std::size_t Bits, unsigned long Poly>
unsigned long augmented_crc(void const * data, std::size_t length, unsigned long remainder = 0)
{
  auto const * bytes = static_cast<unsigned char const *>(data);
  unsigned long const top = 1ul << (Bits - 1), mask = (top << 1) - 1;
  for (std::size_t i = 0; i < length; ++i)
    for (int bit = 7; bit >= 0; --bit)
    {
      bool const carry = remainder & top;
      remainder = ((remainder << 1) | ((bytes[i] >> bit) & 1)) & mask;
      if (carry) remainder ^= Poly;
    }
  return remainder;
}
}
