/* The part of fldigi's `modem` base class that the vendored modes use. */
#pragma once
#include <string>
#include <vector>
#include "host.h"
#include "ascii.h"
#include "filters.h"

#define OUTBUFSIZE 65536
#define TWOPI (2.0 * M_PI)
#define SIGSEARCH 5

class Digiscope { public: enum scope_mode { SCOPE, PHASE, PHASE1, PHASE2, PHASE3, RTTY, XHAIRS, WWV, DOMDATA, DOMWF, BLANK }; };
inline void set_scope_mode(Digiscope::scope_mode) {}
inline void set_scope(double *, int, bool = true) {}
template <class T> inline void set_phase(T, T, bool) {}

class modem {
public:
	static double frequency;
	static double tx_frequency;
	static bool freqlock;
	static bool XMLRPC_CPS_TEST;
	/* ShackStack collects transmit audio here instead of playing it. */
	std::vector<double> tx_audio;
protected:
	trx_mode mode;
	bool stopflag = false;
	int fragmentsize = 512;
	int samplerate = 8000;
	bool reverse = false;
	int sigsearch = 0;
	bool sig_start = false, sig_stop = false;
	int sig_smpl = 0;
	int symlen = 0;
	double bandwidth = 0;
	double freqerr = 0;
	double squelch = 0;
	double metric = 0;
	double syncpos = 0;
	int backspaces = 0;
	bool historyON = false;
	Digiscope::scope_mode scopemode = Digiscope::SCOPE;
	double outbuf[OUTBUFSIZE];
	unsigned cap = 0;
	double s2n_ncount = 0, s2n_sum = 0, s2n_sum2 = 0, s2n_metric = 0;
	bool s2n_valid = false;
	bool CW_EOT = false;
	int scptr = 0;
public:
	enum { CAP_AFC = 1 << 0, CAP_AFC_SR = 1 << 1, CAP_REV = 1 << 2, CAP_IMG = 1 << 3, CAP_BW = 1 << 4, CAP_RX = 1 << 5, CAP_TX = 1 << 6 };
	modem() {}
	/* Carrier bookkeeping for the multi-carrier PSK modes. */
	int numcarriers = 1, symbols = 0, acc_symbols = 0, char_symbols = 0, xmt_symbols = 0, ovhd_symbols = 0;
	int acc_samples = 0, char_samples = 0, xmt_samples = 0, ovhd_samples = 0;
	virtual ~modem() {}
	virtual void init() { stopflag = false; }
	virtual void tx_init() = 0;
	virtual void rx_init() = 0;
	virtual void restart() = 0;
	virtual void rx_flush() {}
	virtual int tx_process() { return 0; }
	virtual int rx_process(const double *, int len) = 0;
	virtual void shutdown() {}
	virtual void searchDown() {}
	virtual void searchUp() {}
	/* Picture sending, as declared by fldigi's modem base class. */
	bool fsq_tx_image = false;
	virtual void send_color_image(std::string) {}
	virtual void send_Grey_image(std::string) {}
	virtual void ifkp_send_image(std::string = "", bool = false) {}
	virtual void ifkp_send_avatar() {}
	virtual void m_ifkp_send_avatar() {}
	virtual void thor_send_image(std::string = "", bool = false) {}
	virtual void thor_send_avatar() {}
	virtual void m_thor_send_avatar() {}
	virtual void fsq_send_image(std::string) {}
	virtual bool fsq_squelch_open() { return false; }
	virtual void fsq_transmit(void *) {}
	virtual void send_ack(std::string = "") {}
	virtual bool fsq_is_rx() { return false; }

	trx_mode get_mode() const { return mode; }
	virtual void set_freq(double f);
	int get_freq() const { return (int)(frequency + 0.5); }
	void init_freqlock() {}
	void set_freqlock(bool on) { freqlock = on; }
	void set_sigsearch(int n) { sigsearch = n; freqerr = 0; }
	bool freqlocked() const { return freqlock; }
	double get_txfreq() const { return tx_frequency; }
	double get_txfreq_woffset() const { return tx_frequency; }
	void set_metric(double m) { metric = m; }
	void display_metric(double m) { metric = m; }
	double get_metric() const { return metric; }
	void set_reverse(bool on) { reverse = on; }
	bool get_reverse() const { return reverse; }
	double get_bandwidth() const { return bandwidth; }
	bool sends_pictures() const { return cap & CAP_IMG; }
	void set_bandwidth(double b) { bandwidth = b; }
	int get_samplerate() const { return samplerate; }
	void set_samplerate(int r) { samplerate = r; }
	void set_stopflag(bool b) { stopflag = b; }
	bool get_stopflag() const { return stopflag; }

	void ModulateXmtr(double *buffer, int len) { tx_audio.insert(tx_audio.end(), buffer, buffer + len); }
	void ModulateStereo(double *left, double *, int len, bool = true) { ModulateXmtr(left, len); }
	void ModulateVideo(double *buffer, int len) { ModulateXmtr(buffer, len); }
	void videoText() {}
	void pretone() {}
	void cwid() {}
	void s2nreport() {}
	int update_quality(int value, int = 0) { return value; }
	int get_quality(int = 0) { return 0; }
};
extern modem *active_modem;
