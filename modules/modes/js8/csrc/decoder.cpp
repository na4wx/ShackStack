// C interface to JS8Call's decoder and encoder. build.rs copies the parts of
// vendor/js8call/JS8.cpp that need no Qt into js8_core.inc, unchanged.
// GPL-3.0-or-later.
#include <algorithm>
#include <cassert>
#include <cstdio>
#include <iterator>
#include <memory>
#include <optional>
#include <tuple>
#include <type_traits>

#include "js8_core.inc"

std::mutex fftw_mutex;

extern "C" {
typedef void (*js8_found)(void * context, int snr, float dt, float freq, int type, float quality,
                          char const * message);
}

namespace
{
  template <typename Mode>
  void run(std::int16_t const * samples, std::size_t count, int low, int high, int near,
           js8_found found, void * context)
  {
    auto data   = std::make_unique<struct dec_data>();
    auto decode = std::make_unique<DecodeMode<Mode>>();

    std::size_t const size = std::min<std::size_t>(count, Mode::NMAX);
    std::copy(samples, samples + size, data->d2);
    data->params.nfa       = low;
    data->params.nfb       = high;
    data->params.nfqso     = near;
    data->params.syncStats = false;

    (*decode)(*data, 0, Mode::NMAX, [&](JS8::Event::Variant const & event)
    {
      if (auto const * d = std::get_if<JS8::Event::Decoded>(&event))
        found(context, d->snr, d->xdt, d->frequency, d->type, d->quality, d->data.c_str());
    });
  }
}

// Decodes one period of 12 kHz audio. Returns 0, or -1 with a message in `error`.
extern "C" int js8_decode(int submode, std::int16_t const * samples, std::size_t count, int low,
                          int high, int near, js8_found found, void * context, char * error,
                          std::size_t error_size)
{
  try
  {
    switch (submode)
    {
      case 0: run<ModeA>(samples, count, low, high, near, found, context); break;
      case 1: run<ModeB>(samples, count, low, high, near, found, context); break;
      case 2: run<ModeC>(samples, count, low, high, near, found, context); break;
      case 4: run<ModeE>(samples, count, low, high, near, found, context); break;
      case 8: run<ModeI>(samples, count, low, high, near, found, context); break;
      default: throw std::runtime_error("unknown JS8 submode");
    }
    return 0;
  }
  catch (std::exception const & e)
  {
    std::snprintf(error, error_size, "%s", e.what());
  }
  catch (...)
  {
    std::snprintf(error, error_size, "JS8 decoder failed");
  }
  return -1;
}

// The 79 tones for a 12-character frame. `modified` selects the Costas arrays
// used by every submode but Normal. Returns -1 for a character outside the set.
extern "C" int js8_tones(int type, int modified, char const * frame, int * tones)
{
  try
  {
    auto const costas = JS8::Costas::array(modified ? JS8::Costas::Type::MODIFIED
                                                    : JS8::Costas::Type::ORIGINAL);
    JS8::encode(type, costas, frame, tones);
    return 0;
  }
  catch (...)
  {
    return -1;
  }
}
