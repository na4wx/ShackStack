/* The FFTW calls JS8.cpp makes; csrc/fftw_shim.c provides them over KISS FFT. */
#pragma once
#ifdef __cplusplus
extern "C" {
#endif
typedef float fftwf_complex[2];
typedef struct js8_plan * fftwf_plan;
#define FFTW_FORWARD (-1)
#define FFTW_BACKWARD 1
#define FFTW_ESTIMATE_PATIENT 64u
fftwf_plan fftwf_plan_dft_1d(int n, fftwf_complex * in, fftwf_complex * out, int sign, unsigned flags);
fftwf_plan fftwf_plan_dft_r2c_1d(int n, float * in, fftwf_complex * out, unsigned flags);
void fftwf_execute(fftwf_plan plan);
void fftwf_destroy_plan(fftwf_plan plan);
#ifdef __cplusplus
}
#endif
