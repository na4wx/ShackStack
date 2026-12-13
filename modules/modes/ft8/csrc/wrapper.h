/* The only surface of ft8_lib that Rust sees.
 *
 * Ownership: the caller owns every buffer. `shackstack_ft8_calls` carries callsigns
 * heard earlier (to resolve hashed calls) and must be zeroed before first use.
 * No global state is retained between calls, so calls on different threads with
 * different tables are safe. There is no cancellation; a call is bounded by one slot.
 */
#include <stdint.h>

#define SHACKSTACK_FT8_TEXT 36
#define SHACKSTACK_FT8_SYMBOLS 105
#define SHACKSTACK_FT8_CALLS 256

typedef struct {
    float freq_hz;
    float time_s; /* signal start within the supplied audio */
    int32_t score;
    char text[SHACKSTACK_FT8_TEXT];
    uint8_t tones[SHACKSTACK_FT8_SYMBOLS]; /* channel symbols of this decode, for level measurement */
} shackstack_ft8_decode_t;

typedef struct {
    char call[12];
    uint32_t hash; /* 22 bits */
} shackstack_ft8_call_t;

typedef struct {
    shackstack_ft8_call_t entry[SHACKSTACK_FT8_CALLS];
    uint32_t next;
} shackstack_ft8_calls_t;

/* Returns the number of decodes written, or -1 for unusable arguments or no memory. */
int shackstack_ft8_decode(const float* samples, int count, int sample_rate, int ft4, shackstack_ft8_calls_t* calls,
                     shackstack_ft8_decode_t* out, int max_out);

/* Packs `message` and writes its channel symbols (tone numbers). `canonical` (SHACKSTACK_FT8_TEXT bytes) receives
 * the text a receiver will print. Returns the symbol count, or -1 if the message cannot be sent. */
int shackstack_ft8_encode(const char* message, int ft4, shackstack_ft8_calls_t* calls, uint8_t* tones, int max_tones,
                     char* canonical);
