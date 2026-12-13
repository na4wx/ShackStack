/* cRsId resamples to 11025 Hz with libsamplerate. ShackStack resamples before
 * handing it audio, so the ratio is always 1 and this only copies. */
#pragma once
struct SRC_STATE {};
struct SRC_DATA {
	float *data_in, *data_out;
	long input_frames, output_frames, input_frames_used, output_frames_gen;
	int end_of_input;
	double src_ratio;
};
inline SRC_STATE *src_new(int, int, int *error) { *error = 0; return new SRC_STATE; }
inline void src_delete(SRC_STATE *s) { delete s; }
inline int src_reset(SRC_STATE *) { return 0; }
inline int src_set_ratio(SRC_STATE *, double) { return 0; }
inline const char *src_strerror(int) { return ""; }
inline int src_process(SRC_STATE *, SRC_DATA *d) {
	long n = d->input_frames < d->output_frames ? d->input_frames : d->output_frames;
	for (long i = 0; i < n; i++) d->data_out[i] = d->data_in[i];
	d->input_frames_used = d->output_frames_gen = n;
	return 0;
}
