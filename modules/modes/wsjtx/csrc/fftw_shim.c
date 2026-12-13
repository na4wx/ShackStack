/* The few FFTW calls WSJT-X makes, on top of KISS FFT, so that FFTW need not be
 * installed. Single precision; transforms are unnormalised, as FFTW's are.
 * GPL-3.0-or-later. */
#include <stdlib.h>
#include <string.h>
#include "fft/kiss_fft.h"
#include "fft/kiss_fftr.h"

enum kind { C2C, R2C, C2R };
typedef struct {
    enum kind kind;
    int n;
    void *in, *out;
    kiss_fft_cfg c;
    kiss_fftr_cfg r;
} plan_t;

static plan_t *plan_new(enum kind kind, int n, void *in, void *out, int inverse) {
    plan_t *p = calloc(1, sizeof *p);
    p->kind = kind; p->n = n; p->in = in; p->out = out;
    /* KISS real transforms need an even length; others go through complex. */
    if (kind != C2C && n % 2 == 0) p->r = kiss_fftr_alloc(n, inverse, 0, 0);
    else p->c = kiss_fft_alloc(n, inverse, 0, 0);
    return p;
}

static void run(const plan_t *p, void *in, void *out) {
    int n = p->n, i;
    if (p->kind == C2C) {
        kiss_fft_cpx *copy = malloc(sizeof *copy * n);
        memcpy(copy, in, sizeof *copy * n);
        kiss_fft(p->c, copy, out);
        free(copy);
    } else if (p->kind == R2C) {
        kiss_fft_cpx *spectrum = malloc(sizeof *spectrum * (n + 1));
        if (p->r) {
            float *copy = malloc(sizeof *copy * n);
            memcpy(copy, in, sizeof *copy * n);
            kiss_fftr(p->r, copy, spectrum);
            free(copy);
        } else {
            kiss_fft_cpx *wide = calloc(n, sizeof *wide);
            for (i = 0; i < n; i++) wide[i].r = ((float *)in)[i];
            kiss_fft(p->c, wide, spectrum);
            free(wide);
        }
        memcpy(out, spectrum, sizeof *spectrum * (n / 2 + 1));
        free(spectrum);
    } else {
        kiss_fft_cpx *spectrum = malloc(sizeof *spectrum * (n + 1));
        memcpy(spectrum, in, sizeof *spectrum * (n / 2 + 1));
        if (p->r) {
            kiss_fftri(p->r, spectrum, out);
        } else {
            kiss_fft_cpx *wide = malloc(sizeof *wide * n);
            for (i = n / 2 + 1; i < n; i++) {
                spectrum[i].r = spectrum[n - i].r;
                spectrum[i].i = -spectrum[n - i].i;
            }
            kiss_fft(p->c, spectrum, wide);
            for (i = 0; i < n; i++) ((float *)out)[i] = wide[i].r;
            free(wide);
        }
        free(spectrum);
    }
}

static void destroy(plan_t *p) {
    if (!p) return;
    free(p->c); free(p->r); free(p);
}

/* C interface (also reached from Fortran through iso_c_binding). FFTW_FORWARD is -1. */
void *fftwf_plan_dft_1d(int n, void *in, void *out, int sign, unsigned flags) { return plan_new(C2C, n, in, out, sign > 0); }
void *fftwf_plan_dft_r2c_1d(int n, void *in, void *out, unsigned flags) { return plan_new(R2C, n, in, out, 0); }
void *fftwf_plan_dft_c2r_1d(int n, void *in, void *out, unsigned flags) { return plan_new(C2R, n, in, out, 1); }
void fftwf_execute(void *p) { run(p, ((plan_t *)p)->in, ((plan_t *)p)->out); }
void fftwf_execute_dft(void *p, void *in, void *out) { run(p, in, out); }
void fftwf_execute_dft_r2c(void *p, void *in, void *out) { run(p, in, out); }
void fftwf_execute_dft_c2r(void *p, void *in, void *out) { run(p, in, out); }
void fftwf_destroy_plan(void *p) { destroy(p); }
void *fftwf_malloc(size_t n) { return malloc(n); }
void fftwf_free(void *p) { free(p); }
int fftwf_init_threads(void) { return 1; }
void fftwf_plan_with_nthreads(int n) {}
void fftwf_cleanup(void) {}
void fftwf_cleanup_threads(void) {}
void fftwf_forget_wisdom(void) {}
int fftwf_import_wisdom_from_filename(const char *f) { return 0; }
int fftwf_export_wisdom_to_filename(const char *f) { return 1; }
int fftwf_import_system_wisdom(void) { return 0; }

/* Fortran's legacy interface: every argument by reference, plans in an integer*8. */
void sfftw_plan_dft_1d_(plan_t **p, const int *n, void *in, void *out, const int *sign, const int *flags) { *p = plan_new(C2C, *n, in, out, *sign > 0); }
void sfftw_plan_dft_r2c_1d_(plan_t **p, const int *n, void *in, void *out, const int *flags) { *p = plan_new(R2C, *n, in, out, 0); }
void sfftw_plan_dft_c2r_1d_(plan_t **p, const int *n, void *in, void *out, const int *flags) { *p = plan_new(C2R, *n, in, out, 1); }
void sfftw_execute_(plan_t **p) { run(*p, (*p)->in, (*p)->out); }
void sfftw_destroy_plan_(plan_t **p) { destroy(*p); *p = 0; }
void sfftw_cleanup_(void) {}
float *fftwf_alloc_real(size_t n) { return malloc(n * sizeof(float)); }
void *fftwf_alloc_complex(size_t n) { return malloc(n * sizeof(kiss_fft_cpx)); }
int fftwf_import_wisdom_from_file(void *f) { return 0; }
void fftwf_export_wisdom_to_file(void *f) {}
