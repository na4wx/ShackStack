# whisper.cpp

Source: https://github.com/ggml-org/whisper.cpp at commit c331e9ca30b539cb5104150cabd654b6d6cd011c
(version 1.9.6), MIT (`LICENSE`). Only the files the CPU build needs are copied, unmodified: `src/whisper*`,
`include/whisper.h`, and ggml's core and CPU backend for Arm and x86.

The speech models are not part of the source or the app. The operator downloads one from
https://huggingface.co/ggerganov/whisper.cpp (MIT, conversions of OpenAI's Whisper models, MIT), pinned to
revision 5359861c739e955e79d9a303bcbc70fb988958b1 and checked against its SHA-256.
