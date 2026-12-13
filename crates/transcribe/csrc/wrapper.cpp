// A small C interface to whisper.cpp for one English transcription at a time.

#include "whisper.h"

#include <cstring>
#include <string>

extern "C" {

static void quiet(enum ggml_log_level, const char *, void *) {}

void *shackstack_whisper_load(const char *path) {
    whisper_log_set(quiet, nullptr);
    whisper_context_params params = whisper_context_default_params();
    params.use_gpu = false;
    return whisper_init_from_file_with_params(path, params);
}

void shackstack_whisper_free(void *ctx) { whisper_free(static_cast<whisper_context *>(ctx)); }

// Writes the text, without segments the model itself takes for silence, into
// `out`. Returns 0 on success.
int shackstack_whisper_run(void *ctx, const float *samples, int n, int threads, char *out, int size) {
    auto *w = static_cast<whisper_context *>(ctx);
    whisper_full_params p = whisper_full_default_params(WHISPER_SAMPLING_GREEDY);
    p.n_threads = threads;
    p.language = "en";
    p.translate = false;
    p.no_context = true;
    p.no_timestamps = true;
    p.suppress_blank = true;
    p.suppress_nst = true;
    p.print_progress = false;
    p.print_realtime = false;
    p.print_special = false;
    p.print_timestamps = false;
    if (whisper_full(w, p, samples, n) != 0) return 1;
    std::string text;
    for (int i = 0; i < whisper_full_n_segments(w); ++i) {
        if (whisper_full_get_segment_no_speech_prob(w, i) > 0.6f) continue;
        text += whisper_full_get_segment_text(w, i);
    }
    if (size <= 0) return 1;
    std::strncpy(out, text.c_str(), static_cast<size_t>(size) - 1);
    out[size - 1] = '\0';
    return 0;
}

}

// The optional Neural Engine encoder is not built: it loads outside code named by
// an environment variable. These stand in so that setting the variable does nothing
// but fail to load.
#include "aneforge/whisper-aneforge.h"

struct whisper_aneforge_context *whisper_aneforge_init(const char *) { return nullptr; }
void whisper_aneforge_encode(struct whisper_aneforge_context *, int64_t, int64_t, const float *, float *) {}
void whisper_aneforge_free(struct whisper_aneforge_context *) {}
