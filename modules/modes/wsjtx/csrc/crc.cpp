// The CRCs of WSJT-X's lib/crc{10,13,14}.cpp without Boost: an augmented CRC
// (the message already ends in zero bits where the CRC goes). GPL-3.0-or-later.

namespace {
unsigned augmented(int bits, unsigned poly, const unsigned char *data, int length) {
    unsigned rem = 0, top = 1u << (bits - 1), mask = (1u << bits) - 1;
    for (int i = 0; i < length; i++)
        for (int b = 7; b >= 0; b--) {
            bool carry = rem & top;
            rem = ((rem << 1) | ((data[i] >> b) & 1u)) & mask;
            if (carry) rem ^= poly;
        }
    return rem;
}
}  // namespace

extern "C" {
short crc10(unsigned char const *d, int n) { return augmented(10, 0x08f, d, n); }
bool crc10_check(unsigned char const *d, int n) { return !augmented(10, 0x08f, d, n); }
short crc13(unsigned char const *d, int n) { return augmented(13, 0x15D7, d, n); }
bool crc13_check(unsigned char const *d, int n) { return !augmented(13, 0x15D7, d, n); }
short crc14(unsigned char const *d, int n) { return augmented(14, 0x2757, d, n); }
bool crc14_check(unsigned char const *d, int n) { return !augmented(14, 0x2757, d, n); }
}
