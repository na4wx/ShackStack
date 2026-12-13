// Standard C complex numbers for codec2 under clang-cl. Microsoft's <complex.h>
// uses its own struct types; clang itself supports the standard ones, so this
// stands in for it with the functions codec2 calls.
#pragma once
#include <math.h>

#define complex _Complex
#define _Complex_I (__extension__ 1.0iF)
#define I _Complex_I

static inline float crealf(float _Complex z) { return __real__ z; }
static inline float cimagf(float _Complex z) { return __imag__ z; }
static inline float _Complex conjf(float _Complex z) { return __builtin_conjf(z); }
static inline float cabsf(float _Complex z) { return hypotf(__real__ z, __imag__ z); }
static inline float cargf(float _Complex z) { return atan2f(__imag__ z, __real__ z); }
static inline double creal(double _Complex z) { return __real__ z; }
static inline double cimag(double _Complex z) { return __imag__ z; }
static inline double _Complex conj(double _Complex z) { return __builtin_conj(z); }

static inline double _Complex cexp(double _Complex z) {
    const double size = exp(__real__ z);
    double _Complex out;
    __real__ out = size * cos(__imag__ z);
    __imag__ out = size * sin(__imag__ z);
    return out;
}
