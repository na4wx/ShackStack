#include "wrapper.h"

#include <string.h>
#include <common/monitor.h>
#include <ft8/constants.h>
#include <ft8/decode.h>
#include <ft8/encode.h>
#include <ft8/message.h>
#include <stdio.h>

#define MAX_CANDIDATES 140
#define MIN_SCORE 10
#define LDPC_ITERATIONS 25
#define MAX_MESSAGES 50

/* ft8_lib's hash callbacks carry no context pointer. */
static _Thread_local shackstack_ft8_calls_t* current;

static void save_call(const char* call, uint32_t n22)
{
    for (int i = 0; i < SHACKSTACK_FT8_CALLS; ++i)
        if (current->entry[i].hash == n22 && strncmp(current->entry[i].call, call, 11) == 0)
            return;
    shackstack_ft8_call_t* slot = &current->entry[current->next++ % SHACKSTACK_FT8_CALLS];
    strncpy(slot->call, call, 11);
    slot->call[11] = '\0';
    slot->hash = n22;
}

static bool lookup_call(ftx_callsign_hash_type_t type, uint32_t hash, char* call)
{
    int shift = type == FTX_CALLSIGN_HASH_10_BITS ? 12 : type == FTX_CALLSIGN_HASH_12_BITS ? 10 : 0;
    for (int i = 0; i < SHACKSTACK_FT8_CALLS; ++i) {
        if (current->entry[i].call[0] && (current->entry[i].hash >> shift) == hash) {
            strcpy(call, current->entry[i].call);
            return true;
        }
    }
    call[0] = '\0';
    return false;
}

int shackstack_ft8_decode(const float* samples, int count, int sample_rate, int ft4, shackstack_ft8_calls_t* calls,
                     shackstack_ft8_decode_t* out, int max_out)
{
    /* A symbol (0.16 s FT8, 0.048 s FT4) must be a whole, even number of samples. */
    int num = ft4 ? 6 : 4, den = ft4 ? 125 : 25;
    if (!samples || !calls || !out || count < 0 || max_out < 0 || sample_rate < 8000 || sample_rate > 192000 ||
        (sample_rate * num) % den != 0 || ((sample_rate * num) / den) % 2 != 0)
        return -1;

    monitor_config_t config = { .f_min = 200, .f_max = 3000, .sample_rate = sample_rate,
                                .time_osr = 4, .freq_osr = 2,
                                .protocol = ft4 ? FTX_PROTOCOL_FT4 : FTX_PROTOCOL_FT8 };
    monitor_t monitor;
    monitor_init(&monitor, &config);
    if (!monitor.window || !monitor.last_frame || !monitor.wf.mag || !monitor.fft_cfg) {
        monitor_free(&monitor);
        return -1;
    }
    /* ft8_lib converts levels to integers without checking, so NaN or huge input is undefined there. */
    float block[monitor.block_size];
    for (int at = 0; at + monitor.block_size <= count; at += monitor.block_size) {
        for (int i = 0; i < monitor.block_size; ++i) {
            float v = samples[at + i];
            block[i] = v >= -1.0f && v <= 1.0f ? v : v > 1.0f ? 1.0f : v < -1.0f ? -1.0f : 0.0f;
        }
        monitor_process(&monitor, block);
    }

    ftx_candidate_t candidates[MAX_CANDIDATES];
    int found = ftx_find_candidates(&monitor.wf, MAX_CANDIDATES, candidates, MIN_SCORE);
    ftx_message_t seen[MAX_MESSAGES];
    int total = 0;
    ftx_callsign_hash_interface_t hashes = { .lookup_hash = lookup_call, .save_hash = save_call };
    current = calls;

    for (int i = 0; i < found && total < MAX_MESSAGES && total < max_out; ++i) {
        const ftx_candidate_t* c = &candidates[i];
        ftx_message_t message;
        ftx_decode_status_t status;
        if (!ftx_decode_candidate(&monitor.wf, c, LDPC_ITERATIONS, &message, &status))
            continue;
        int duplicate = 0;
        for (int k = 0; k < total; ++k)
            duplicate |= memcmp(seen[k].payload, message.payload, sizeof message.payload) == 0;
        if (duplicate)
            continue;
        char text[128];
        ftx_message_offsets_t offsets;
        if (ftx_message_decode(&message, &hashes, text, &offsets) != FTX_MESSAGE_RC_OK)
            continue; /* unsupported message type: never shown as a guess */
        seen[total] = message;
        shackstack_ft8_decode_t* d = &out[total++];
        d->freq_hz = (monitor.min_bin + c->freq_offset + (float)c->freq_sub / monitor.wf.freq_osr) /
                     monitor.symbol_period;
        d->time_s = (c->time_offset + (float)c->time_sub / monitor.wf.time_osr) * monitor.symbol_period;
        d->score = c->score;
        strncpy(d->text, text, SHACKSTACK_FT8_TEXT - 1);
        d->text[SHACKSTACK_FT8_TEXT - 1] = '\0';
        memset(d->tones, 0, sizeof d->tones);
        if (ft4)
            ft4_encode(message.payload, d->tones);
        else
            ft8_encode(message.payload, d->tones);
    }
    current = NULL;
    monitor_free(&monitor);
    return total;
}

/* The grid-exchange contest form "TO DE R GRID": ft8_lib decodes it but its
 * text encoder does not pack it, so the standard message is packed with the
 * grid alone and its R flag set (bit 15 of the grid field, payload[7] bit 5). */
static ftx_message_rc_t encode_message(ftx_message_t* msg, ftx_callsign_hash_interface_t* hashes,
                                       const char* message)
{
    char to[14], de[14], r[2], grid[5], extra;
    if (sscanf(message, "%13s %13s %1s %4s %c", to, de, r, grid, &extra) == 4 && strcmp(r, "R") == 0 &&
        strlen(grid) == 4 && grid[0] >= 'A' && grid[0] <= 'R' && grid[1] >= 'A' && grid[1] <= 'R' &&
        grid[2] >= '0' && grid[2] <= '9' && grid[3] >= '0' && grid[3] <= '9') {
        ftx_message_rc_t rc = ftx_message_encode_std(msg, hashes, to, de, grid);
        if (rc == FTX_MESSAGE_RC_OK)
            msg->payload[7] |= 0x20;
        return rc;
    }
    return ftx_message_encode(msg, hashes, message);
}

int shackstack_ft8_encode(const char* message, int ft4, shackstack_ft8_calls_t* calls, uint8_t* tones, int max_tones,
                     char* canonical)
{
    int count = ft4 ? FT4_NN : FT8_NN;
    if (!message || !calls || !tones || !canonical || max_tones < count || strlen(message) >= SHACKSTACK_FT8_TEXT)
        return -1;
    for (const char* p = message; *p; ++p)
        if (*p < ' ' || *p > '~')
            return -1;
    ftx_callsign_hash_interface_t hashes = { .lookup_hash = lookup_call, .save_hash = save_call };
    ftx_message_t packed;
    ftx_message_offsets_t offsets;
    char text[128];
    int ok = -1;
    current = calls;
    ftx_message_init(&packed);
    if (encode_message(&packed, &hashes, message) == FTX_MESSAGE_RC_OK &&
        ftx_message_decode(&packed, &hashes, text, &offsets) == FTX_MESSAGE_RC_OK &&
        strlen(text) < SHACKSTACK_FT8_TEXT) {
        strcpy(canonical, text);
        if (ft4)
            ft4_encode(packed.payload, tones);
        else
            ft8_encode(packed.payload, tones);
        ok = count;
    }
    current = NULL;
    return ok;
}
