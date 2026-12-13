/* The FFTW calls JS8.cpp makes, on top of KISS FFT, so that FFTW need not be
 * installed. Single precision; transforms are unnormalised, as FFTW's are.
 * GPL-3.0-or-later. */
#include <stdlib.h>
#include <string.h>
#include <fftw3.h>
#include "fft/kiss_fft.h"
#include "fft/kiss_fftr.h"

struct js8_plan {
    int n;
    void *in, *out;
    kiss_fft_cfg c;
    kiss_fftr_cfg r; /* set for a real-to-complex plan */
    kiss_fft_cpx *work;
};

static struct js8_plan *plan_new(int n, void *in, void *out) {
    struct js8_plan *p = calloc(1, sizeof *p);
    if (!p) return 0;
    p->n = n; p->in = in; p->out = out;
    p->work = malloc(sizeof *p->work * (size_t)(n + 1));
    return p;
}

static struct js8_plan *checked(struct js8_plan *p) {
    if (p && p->work && (p->c || p->r)) return p;
    fftwf_destroy_plan(p);
    return 0;
}

fftwf_plan fftwf_plan_dft_1d(int n, fftwf_complex *in, fftwf_complex *out, int sign, unsigned flags) {
    struct js8_plan *p = plan_new(n, in, out);
    (void)flags;
    if (p) p->c = kiss_fft_alloc(n, sign == FFTW_BACKWARD, 0, 0);
    return checked(p);
}

fftwf_plan fftwf_plan_dft_r2c_1d(int n, float *in, fftwf_complex *out, unsigned flags) {
    struct js8_plan *p = plan_new(n, in, out);
    (void)flags;
    /* KISS real transforms need an even length; every length used here is. */
    if (p && n % 2 == 0) p->r = kiss_fftr_alloc(n, 0, 0, 0);
    return checked(p);
}

void fftwf_execute(fftwf_plan p) {
    if (p->r) {
        /* In place: the real input and complex output may share memory. */
        memcpy(p->work, p->in, sizeof(float) * (size_t)p->n);
        kiss_fftr(p->r, (const float *)p->work, p->out);
    } else {
        memcpy(p->work, p->in, sizeof *p->work * (size_t)p->n);
        kiss_fft(p->c, p->work, p->out);
    }
}

void fftwf_destroy_plan(fftwf_plan p) {
    if (!p) return;
    free(p->c); free(p->r); free(p->work); free(p);
}
