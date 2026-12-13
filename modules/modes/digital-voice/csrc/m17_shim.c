// SPDX-License-Identifier: GPL-3.0-or-later
// libm17's short decode functions share one global Viterbi state. These give
// each call its own, so sessions on different threads cannot disturb each other.
#include "m17.h"

_Static_assert(sizeof(lsf_t) == 30, "the Rust side treats an LSF as 30 bytes");

uint32_t sdv_m17_decode_lsf(uint8_t lsf[30], const float pld[SYM_PER_PLD]) {
    viterbi_ctx_t ctx;
    return decode_LSF_ctx(&ctx, (lsf_t *)lsf, pld);
}

uint32_t sdv_m17_decode_stream(uint8_t data[16], uint8_t lich[5], uint16_t *fn, uint8_t *lich_cnt,
                               const float pld[SYM_PER_PLD]) {
    viterbi_ctx_t ctx;
    return decode_str_frame_ctx(&ctx, data, lich, fn, lich_cnt, pld);
}
