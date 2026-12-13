// Runs fldigi's modems inside ShackStack: what the rest of fldigi would provide, and
// a small C interface for the Rust crate. GPL-3.0-or-later.
//
// fldigi keeps modem state in globals, so the Rust side holds one lock around
// every call here.

#include <algorithm>
#include <cstring>
#include <new>
#include <memory>
#include <string>
#include <vector>

#include <set>

#include "contestia.h"
#include "feld.h"
#include "fsq.h"
#include "ifkp.h"
#include "navtex.h"
#include "wefax.h"
#include "wefax-pic.h"
#include "dominoex.h"
#include "mfsk.h"
#include "mt63.h"
#include "olivia.h"
#include "psk.h"
#include "rsid.h"
#include "scamp.h"
#include "thor.h"
#include "throb.h"

configuration progdefaults;
status progStatus;
static waterfall waterfall_instance;
waterfall *wf = &waterfall_instance;
double modem::frequency = 1500;
double modem::tx_frequency = 1500;
bool modem::freqlock = false;
bool modem::XMLRPC_CPS_TEST = false;
modem *active_modem = nullptr;
bool mailserver = false, mailclient = false;

static Fl_Button button;
static Fl_Double_Window tx_window;
Fl_Double_Window *picRxWin = &tx_window, *picTxWin = &tx_window;
Fl_Button *btnpicTxSPP = &button, *btnpicTxSendColor = &button, *btnpicTxSendGrey = &button,
          *btnpicTxSendAbort = &button, *btnpicTxLoad = &button, *btnpicTxClose = &button;
unsigned char *xmtpicbuff = nullptr;
int txSPP = 8;
void createRxViewer();
void createTxViewer();
void MilliSleep(long) {}
std::string thor::imageheader;
std::string thor::avatarheader;
int thor::IMAGEspp = THOR_IMAGESPP;
std::string ifkp::imageheader;
std::string ifkp::avatarheader;
fsq *fsq_modem = nullptr;

struct LPM_VALUES all_lpm_values[] = {{240, "240"}, {120, "120"}, {90, "90"}, {60, "60"}};

void modem::set_freq(double f) { frequency = tx_frequency = f; }

namespace {

struct Row {
	int image, width, height, y;
	std::vector<unsigned char> rgb;
};

/* The picture being received, and the rows not yet collected. */
struct Picture {
	int width = 0, height = 0, image = 0, current = -1;
	bool changed = false, written = false;
	std::vector<unsigned char> data;
	std::vector<Row> out;

	void begin(int w, int h) {
		flush();
		width = w;
		height = h;
		current = -1;
		++image;
		data.assign(static_cast<size_t>(w) * h * 3, 0);
	}
	void push(int y) {
		const unsigned char *p = data.data() + static_cast<size_t>(y) * width * 3;
		out.push_back({image, width, height, y, std::vector<unsigned char>(p, p + width * 3)});
	}
	void put(int value, int pos) {
		if (pos < 0 || pos >= static_cast<int>(data.size())) return;
		int y = pos / (width * 3);
		if (current >= 0 && y != current && changed) push(current);
		current = y;
		data[pos] = static_cast<unsigned char>(value);
		changed = written = true;
	}
	void flush() {
		if (current >= 0 && changed) push(current);
		changed = false;
	}
};

/* Hellschreiber arrives a column at a time; lines of it are stacked into a picture. */
struct Raster {
	static const int WIDTH = 400, LINES = 8;
	int column = 0, line = 0, rows = 0;
	bool changed = false;

	void add(Picture &p, const int *data, int len) {
		if (len != rows) {
			rows = len;
			column = line = 0;
			p.begin(WIDTH, rows * LINES);
			std::fill(p.data.begin(), p.data.end(), 255);
		}
		if (column == WIDTH) {
			flush(p);
			column = 0;
			if (++line == LINES) {
				line = 0;
				p.begin(WIDTH, rows * LINES);
				std::fill(p.data.begin(), p.data.end(), 255);
			}
		}
		for (int i = 0; i < len; i++) {
			// The first value is the bottom pixel.
			size_t at = (static_cast<size_t>(line * rows + len - 1 - i) * WIDTH + column) * 3;
			unsigned char v = static_cast<unsigned char>(std::max(0, std::min(255, data[i])));
			p.data[at] = p.data[at + 1] = p.data[at + 2] = v;
		}
		++column;
		changed = true;
	}
	void flush(Picture &p) {
		if (!changed) return;
		for (int y = line * rows; y < (line + 1) * rows; y++) p.push(y);
		changed = false;
	}
};

struct Received {
	std::string text, secondary;
	Picture picture;
	Raster raster;
	/* A picture just announced: width, height and grey, or zero width. */
	int announced[3] = {0, 0, 0};
	/* fldigi's signal estimate for the last FSQ header that checked out. */
	double fsq_db = 0;
	bool fsq_db_new = false;
};

Received *received = nullptr;
const unsigned char *to_send = nullptr;
size_t to_send_len = 0;
// NAVTEX reads its whole message up to "nothing more for now".
bool to_send_drains = false;
const unsigned char *send_rgb = nullptr;
// Only the tests send DominoEX and THOR secondary text: this many idle characters.
int idle_first = 0;
}  // namespace

int hostpic_tx_width = 0, hostpic_tx_height = 0;

void hostpic_begin(int w, int h) {
	if (received && w > 0 && h > 0 && w <= 4096 && h <= 4096) received->picture.begin(w, h);
}
void hostpic_put(int value, int pos) {
	if (received) received->picture.put(value, pos);
}
void hostpic_end() {
	if (received) received->picture.flush();
}
void hostpic_announced(int w, int h, int grey) {
	if (!received) return;
	received->announced[0] = w;
	received->announced[1] = h;
	received->announced[2] = grey;
}
void hostfsq_heard(const std::string &estimate) {
	if (!received || estimate.empty()) return;
	received->fsq_db = atof(estimate.c_str());
	received->fsq_db_new = true;
}
int hostpic_tx(int pos, int color) {
	if (!send_rgb || pos < 0 || pos >= hostpic_tx_width * hostpic_tx_height) return 0;
	return send_rgb[pos * 3 + color];
}
void hostraster_column(const int *data, int len) {
	if (received) received->raster.add(received->picture, data, len);
}

static int fax_width = 0;
void wefax_pic::resize_rx_viewer(int width) { fax_width = width; }
void wefax_pic::update_rx_pic_bw(unsigned char v, int pos) {
	if (!received) return;
	Picture &p = received->picture;
	// A position before the row being drawn is the start of the next chart.
	if (fax_width > 0 && (p.width != fax_width || (p.current > 0 && pos / (p.width * 3) < p.current - 1)))
		p.begin(fax_width, progdefaults.WEFAX_MaxRows);
	for (int i = 0; i < 3; i++) p.put(v, pos + i);
}
void wefax_pic::abort_rx_viewer() {
	if (!received) return;
	received->picture.flush();
	received->picture.width = 0;
}
void wefax_pic::save_image(const std::string &, const std::string &) { abort_rx_viewer(); }

/* The spectrum, as fldigi's waterfall computes it: an 8192 point transform of the
 * latest audio, read back by frequency. Only NAVTEX and weather fax ask. */
struct Spectrum {
	static const int N = 8192;
	std::vector<double> ring = std::vector<double>(N), power = std::vector<double>(IMAGE_WIDTH);
	size_t next = 0;
	int rate = 8000;
	bool stale = true;

	void feed(const double *audio, int n) {
		for (int i = 0; i < n; i++) ring[next++ % N] = audio[i];
		stale = true;
	}
	void update() {
		static g_fft<double> fft(N);
		static std::vector<cmplx> buf(N);
		for (int i = 0; i < N; i++) {
			double w = 0.42 - 0.5 * cos(TWOPI * i / N) + 0.08 * cos(2 * TWOPI * i / N);
			buf[i] = cmplx(ring[(next + i) % N] * w * 2.0 / N, 0);
		}
		fft.ComplexFFT(buf.data());
		for (int hz = 0; hz < IMAGE_WIDTH; hz++) {
			int bin = static_cast<int>(hz * static_cast<double>(N) / rate + 0.5);
			power[hz] = bin < N / 2 ? norm(buf[bin]) : 0;
		}
		stale = false;
	}
};
static Spectrum *spectrum = nullptr;

static void refresh() {
	if (spectrum && spectrum->stale) spectrum->update();
}

double waterfall::powerDensity(double f0, double bw) {
	refresh();
	int low = static_cast<int>(f0 - bw / 2), high = static_cast<int>(f0 + bw / 2);
	if (!spectrum || low < 0 || high >= IMAGE_WIDTH) return 0;
	double sum = 0;
	for (int i = low; i <= high; i++) sum += spectrum->power[i];
	return sum / (bw + 1);
}

double waterfall::powerDensityMaximum(int bw_nb, const int (*bw)[2]) {
	refresh();
	const int center = static_cast<int>(carrier);
	if (!spectrum || bw_nb < 1) return center;
	std::vector<int> peak(bw_nb, center);
	std::vector<double> total(bw_nb, 0);
	double all = 0;
	for (int i = 0; i < bw_nb; i++) {
		double most = 0;
		for (int n = std::max(0, center + bw[i][0]); n < std::min<int>(IMAGE_WIDTH, center + bw[i][1]); n++) {
			if (spectrum->power[n] > most) {
				most = spectrum->power[n];
				peak[i] = n;
			}
			total[i] += spectrum->power[n];
		}
		if (total[i] == 0) return center;
		all += total[i];
	}
	int mid = 0;
	for (int i = 0; i < bw_nb; i++) mid += peak[i] * total[i] / all;
	return mid;
}

void notify_rsid(int mode, double freq) {
	if (!received || mode < 0 || mode >= NUM_MODES) return;
	char line[96];
	snprintf(line, sizeof(line), "RSID: %s at %.0f Hz\n", mode_info[mode].sname, freq);
	received->text += line;
}

/* cRsId asks the running modem for its sample rate and frequency; this is that
 * modem when only identifiers are wanted. */
struct rsid_listener : public modem {
	rsid_listener() {
		mode = MODE_NULL;
		samplerate = 11025;
	}
	void tx_init() override {}
	void rx_init() override {}
	void restart() override {}
	int rx_process(const double *, int) override { return 0; }
};

void put_rx_char(unsigned int data, int) {
	if (received && data < 256) received->text.push_back(static_cast<char>(data));
}
int get_tx_char() {
	if (idle_first > 0) {
		--idle_first;
		return GET_TX_CHAR_NODATA;
	}
	if (!to_send_len) return to_send_drains ? GET_TX_CHAR_NODATA : GET_TX_CHAR_ETX;
	--to_send_len;
	return *to_send++;
}
int get_secondary_char() { return 0; }
void put_sec_char(char c) {
	if (!received || c < ' ' || c > '~') return;
	received->secondary.push_back(c);
	if (received->secondary.size() > 60) received->secondary.erase(0, received->secondary.size() - 60);
}
void put_echo_char(unsigned int, int) {}
/* FSQ prints for its own window: the raw stream is what a transcript shows. */
void display_fsq_rx_text(const std::string &text, int style) {
	if (style != FTextBase::FSQ_UND || !received) return;
	received->text += text;
}
void put_status(const char *, double, int) {}
void put_Status1(const char *, double, int) {}
void put_Status2(const char *, double, int) {}
void put_MODEstatus(trx_mode) {}
void put_MODEstatus(const char *, ...) {}

namespace {

enum Family { MFSK, OLIVIA, CONTESTIA, DOMINOEX, THOR, MT63, THROB, PSK, HELL, IFKP, FSQ, NAVTEX, WEFAX, SCAMP };

struct Mode {
	const char *id, *name, *family_name;
	Family family;
	trx_mode code;
};

#define M(fam, label, id, name, code) { id, name, label, fam, code }
const Mode MODES[] = {
	M(MFSK, "MFSK", "mfsk4", "MFSK4", MODE_MFSK4),
	M(MFSK, "MFSK", "mfsk8", "MFSK8", MODE_MFSK8),
	M(MFSK, "MFSK", "mfsk11", "MFSK11", MODE_MFSK11),
	M(MFSK, "MFSK", "mfsk16", "MFSK16", MODE_MFSK16),
	M(MFSK, "MFSK", "mfsk22", "MFSK22", MODE_MFSK22),
	M(MFSK, "MFSK", "mfsk31", "MFSK31", MODE_MFSK31),
	M(MFSK, "MFSK", "mfsk32", "MFSK32", MODE_MFSK32),
	M(MFSK, "MFSK", "mfsk64", "MFSK64", MODE_MFSK64),
	M(MFSK, "MFSK", "mfsk128", "MFSK128", MODE_MFSK128),
	M(MFSK, "MFSK", "mfsk64l", "MFSK64L", MODE_MFSK64L),
	M(MFSK, "MFSK", "mfsk128l", "MFSK128L", MODE_MFSK128L),
#define OL(t, b) M(OLIVIA, "Olivia", "olivia-" #t "-" #b, "Olivia " #t "/" #b, MODE_OLIVIA_##t##_##b)
	OL(4, 125), OL(4, 250), OL(4, 500), OL(4, 1000), OL(4, 2000),
	OL(8, 125), OL(8, 250), OL(8, 500), OL(8, 1000), OL(8, 2000),
	OL(16, 500), OL(16, 1000), OL(16, 2000), OL(32, 1000), OL(32, 2000),
	OL(64, 500), OL(64, 1000), OL(64, 2000),
#define CT(t, b) M(CONTESTIA, "Contestia", "contestia-" #t "-" #b, "Contestia " #t "/" #b, MODE_CONTESTIA_##t##_##b)
	CT(4, 125), CT(4, 250), CT(4, 500), CT(4, 1000), CT(4, 2000),
	CT(8, 125), CT(8, 250), CT(8, 500), CT(8, 1000), CT(8, 2000),
	CT(16, 250), CT(16, 500), CT(16, 1000), CT(16, 2000), CT(32, 1000), CT(32, 2000),
	CT(64, 500), CT(64, 1000), CT(64, 2000),
#define DX(n, code) M(DOMINOEX, "DominoEX", "dominoex-" #n, "DominoEX " #n, code)
	DX(micro, MODE_DOMINOEXMICRO), DX(4, MODE_DOMINOEX4), DX(5, MODE_DOMINOEX5),
	DX(8, MODE_DOMINOEX8), DX(11, MODE_DOMINOEX11), DX(16, MODE_DOMINOEX16),
	DX(22, MODE_DOMINOEX22), DX(44, MODE_DOMINOEX44), DX(88, MODE_DOMINOEX88),
#define TH(n, code) M(THOR, "THOR", "thor-" #n, "THOR " #n, code)
	TH(micro, MODE_THORMICRO), TH(4, MODE_THOR4), TH(5, MODE_THOR5), TH(8, MODE_THOR8),
	TH(11, MODE_THOR11), TH(16, MODE_THOR16), TH(22, MODE_THOR22), TH(25, MODE_THOR25),
	TH(32, MODE_THOR32), TH(44, MODE_THOR44), TH(56, MODE_THOR56), TH(25x4, MODE_THOR25x4),
	TH(50x1, MODE_THOR50x1), TH(50x2, MODE_THOR50x2), TH(100, MODE_THOR100),
	M(MT63, "MT63", "mt63-500s", "MT63-500 short", MODE_MT63_500S),
	M(MT63, "MT63", "mt63-500l", "MT63-500 long", MODE_MT63_500L),
	M(MT63, "MT63", "mt63-1000s", "MT63-1000 short", MODE_MT63_1000S),
	M(MT63, "MT63", "mt63-1000l", "MT63-1000 long", MODE_MT63_1000L),
	M(MT63, "MT63", "mt63-2000s", "MT63-2000 short", MODE_MT63_2000S),
	M(MT63, "MT63", "mt63-2000l", "MT63-2000 long", MODE_MT63_2000L),
	M(THROB, "Throb", "throb1", "Throb 1", MODE_THROB1),
	M(THROB, "Throb", "throb2", "Throb 2", MODE_THROB2),
	M(THROB, "Throb", "throb4", "Throb 4", MODE_THROB4),
	M(THROB, "Throb", "throbx1", "ThrobX 1", MODE_THROBX1),
	M(THROB, "Throb", "throbx2", "ThrobX 2", MODE_THROBX2),
	M(THROB, "Throb", "throbx4", "ThrobX 4", MODE_THROBX4),
	M(PSK, "QPSK", "qpsk31", "QPSK31", MODE_QPSK31),
	M(PSK, "QPSK", "qpsk63", "QPSK63", MODE_QPSK63),
	M(PSK, "QPSK", "qpsk125", "QPSK125", MODE_QPSK125),
	M(PSK, "QPSK", "qpsk250", "QPSK250", MODE_QPSK250),
	M(PSK, "QPSK", "qpsk500", "QPSK500", MODE_QPSK500),
	M(PSK, "PSK-FEC", "psk63f", "PSK63F", MODE_PSK63F),
	M(PSK, "PSK-R", "psk125r", "PSK125R", MODE_PSK125R),
	M(PSK, "PSK-R", "psk250r", "PSK250R", MODE_PSK250R),
	M(PSK, "PSK-R", "psk500r", "PSK500R", MODE_PSK500R),
	M(PSK, "PSK-R", "psk1000r", "PSK1000R", MODE_PSK1000R),
	M(PSK, "PSK", "psk1000", "PSK1000", MODE_PSK1000),
	M(PSK, "8PSK", "8psk125", "8PSK125", MODE_8PSK125),
	M(PSK, "8PSK", "8psk250", "8PSK250", MODE_8PSK250),
	M(PSK, "8PSK", "8psk500", "8PSK500", MODE_8PSK500),
	M(PSK, "8PSK", "8psk1000", "8PSK1000", MODE_8PSK1000),
	M(PSK, "8PSK", "8psk125fl", "8PSK125FL", MODE_8PSK125FL),
	M(PSK, "8PSK", "8psk125f", "8PSK125F", MODE_8PSK125F),
	M(PSK, "8PSK", "8psk250fl", "8PSK250FL", MODE_8PSK250FL),
	M(PSK, "8PSK", "8psk250f", "8PSK250F", MODE_8PSK250F),
	M(PSK, "8PSK", "8psk500f", "8PSK500F", MODE_8PSK500F),
	M(PSK, "8PSK", "8psk1000f", "8PSK1000F", MODE_8PSK1000F),
	M(PSK, "8PSK", "8psk1200f", "8PSK1200F", MODE_8PSK1200F),
	M(PSK, "PSK multi-carrier", "psk-2xpsk250r", "2X PSK250R", MODE_2X_PSK250R),
	M(PSK, "PSK multi-carrier", "psk-3xpsk250r", "3X PSK250R", MODE_3X_PSK250R),
	M(PSK, "PSK multi-carrier", "psk-5xpsk250r", "5X PSK250R", MODE_5X_PSK250R),
	M(PSK, "PSK multi-carrier", "psk-6xpsk250r", "6X PSK250R", MODE_6X_PSK250R),
	M(PSK, "PSK multi-carrier", "psk-7xpsk250r", "7X PSK250R", MODE_7X_PSK250R),
	M(PSK, "PSK multi-carrier", "psk-4xpsk63r", "4X PSK63R", MODE_4X_PSK63R),
	M(PSK, "PSK multi-carrier", "psk-5xpsk63r", "5X PSK63R", MODE_5X_PSK63R),
	M(PSK, "PSK multi-carrier", "psk-10xpsk63r", "10X PSK63R", MODE_10X_PSK63R),
	M(PSK, "PSK multi-carrier", "psk-20xpsk63r", "20X PSK63R", MODE_20X_PSK63R),
	M(PSK, "PSK multi-carrier", "psk-32xpsk63r", "32X PSK63R", MODE_32X_PSK63R),
	M(PSK, "PSK multi-carrier", "psk-4xpsk125r", "4X PSK125R", MODE_4X_PSK125R),
	M(PSK, "PSK multi-carrier", "psk-5xpsk125r", "5X PSK125R", MODE_5X_PSK125R),
	M(PSK, "PSK multi-carrier", "psk-10xpsk125r", "10X PSK125R", MODE_10X_PSK125R),
	M(PSK, "PSK multi-carrier", "psk-12xpsk125r", "12X PSK125R", MODE_12X_PSK125R),
	M(PSK, "PSK multi-carrier", "psk-16xpsk125r", "16X PSK125R", MODE_16X_PSK125R),
	M(PSK, "PSK multi-carrier", "psk-2xpsk500r", "2X PSK500R", MODE_2X_PSK500R),
	M(PSK, "PSK multi-carrier", "psk-3xpsk500r", "3X PSK500R", MODE_3X_PSK500R),
	M(PSK, "PSK multi-carrier", "psk-4xpsk500r", "4X PSK500R", MODE_4X_PSK500R),
	M(PSK, "PSK multi-carrier", "psk-2xpsk500", "2X PSK500", MODE_2X_PSK500),
	M(PSK, "PSK multi-carrier", "psk-4xpsk500", "4X PSK500", MODE_4X_PSK500),
	M(PSK, "PSK multi-carrier", "psk-2xpsk800", "2X PSK800", MODE_2X_PSK800),
	M(PSK, "PSK multi-carrier", "psk-2xpsk800r", "2X PSK800R", MODE_2X_PSK800R),
	M(PSK, "PSK multi-carrier", "psk-2xpsk1000", "2X PSK1000", MODE_2X_PSK1000),
	M(PSK, "PSK multi-carrier", "psk-2xpsk1000r", "2X PSK1000R", MODE_2X_PSK1000R),
	M(PSK, "PSK multi-carrier", "psk-6xpsk250", "6X PSK250", MODE_6X_PSK250),
	M(PSK, "PSK multi-carrier", "psk-12xpsk125", "12X PSK125", MODE_12X_PSK125),
	M(PSK, "OFDM", "ofdm-500f", "OFDM-500F", MODE_OFDM_500F),
	M(PSK, "OFDM", "ofdm-750f", "OFDM-750F", MODE_OFDM_750F),
	M(SCAMP, "SCAMP", "scamp-fsk", "SCAMP FSK", MODE_SCAMPFSK),
	M(SCAMP, "SCAMP", "scamp-fsk-slow", "SCAMP FSK slow", MODE_SCFSKSLW),
	M(SCAMP, "SCAMP", "scamp-ook-slow", "SCAMP OOK slow", MODE_SCOOKSLW),
	M(SCAMP, "SCAMP", "scamp-fsk-veryslow", "SCAMP FSK very slow", MODE_SCFSKVSL),
	M(HELL, "Hellschreiber", "feldhell", "Feld Hell", MODE_FELDHELL),
	M(HELL, "Hellschreiber", "slowhell", "Slow Hell", MODE_SLOWHELL),
	M(HELL, "Hellschreiber", "hellx5", "Hell X5", MODE_HELLX5),
	M(HELL, "Hellschreiber", "hellx9", "Hell X9", MODE_HELLX9),
	M(HELL, "Hellschreiber", "fskhell245", "FSK Hell 245", MODE_FSKH245),
	M(HELL, "Hellschreiber", "fskhell105", "FSK Hell 105", MODE_FSKH105),
	M(HELL, "Hellschreiber", "hell80", "Hell 80", MODE_HELL80),
	M(IFKP, "IFKP", "ifkp", "IFKP", MODE_IFKP),
	M(FSQ, "FSQ", "fsq", "FSQ", MODE_FSQ),
	M(NAVTEX, "NAVTEX", "navtex", "NAVTEX", MODE_NAVTEX),
	M(NAVTEX, "NAVTEX", "sitorb", "SITOR-B", MODE_SITORB),
	M(WEFAX, "Weather fax", "wefax576", "WEFAX 576", MODE_WEFAX_576),
	M(WEFAX, "Weather fax", "wefax288", "WEFAX 288", MODE_WEFAX_288),
};
const int MODE_COUNT = static_cast<int>(sizeof(MODES) / sizeof(MODES[0]));

// Several modems never set some of their own members (Hellschreiber's peak level
// and previous sample among them) and rely on new memory being zero, which it
// usually is in a freshly started fldigi but not in a long-running program. So
// each one is built in cleared memory; `delete` releases it as usual.
template <class T, class Code> T *zeroed(Code code) {
	void *memory = ::operator new(sizeof(T));
	std::memset(memory, 0, sizeof(T));
	// Keeps the compiler from dropping the clear as a store nobody reads.
	__asm__ __volatile__("" : : "r"(memory) : "memory");
	return new (memory) T(code);
}

modem *build(const Mode &m, double center_hz) {
	progdefaults.PSKsweetspot = center_hz;
	progStatus.carrier = 0;
	wf->carrier = center_hz;
	modem *d = nullptr;
	switch (m.family) {
		case MFSK: d = zeroed<mfsk>(m.code); break;
		case OLIVIA: d = zeroed<olivia>(m.code); break;
		case CONTESTIA: d = zeroed<contestia>(m.code); break;
		case DOMINOEX: d = zeroed<dominoex>(m.code); break;
		case THOR: d = zeroed<thor>(m.code); break;
		case MT63: d = zeroed<mt63>(m.code); break;
		case THROB: d = zeroed<throb>(m.code); break;
		case PSK: d = zeroed<psk>(m.code); break;
		case HELL: d = zeroed<feld>(m.code); break;
		case IFKP: d = zeroed<ifkp>(m.code); break;
		case FSQ: d = fsq_modem = zeroed<fsq>(m.code); break;
		case NAVTEX: d = zeroed<navtex>(m.code); break;
		case WEFAX: d = zeroed<wefax>(m.code); break;
		case SCAMP: d = zeroed<scamp>(m.code); break;
	}
	active_modem = d;
	d->init();
	d->set_freq(center_hz);
	return d;
}

/* IFKP runs at 0.5, 1 or 2 times its normal speed; FSQ at 2, 3, 4.5 or 6 baud. */
void set_speed(double speed) {
	progdefaults.ifkp_baud = speed < 0.75 ? 0 : speed > 1.5 && speed < 2.5 ? 2 : 1;
	progdefaults.fsqbaud = speed < 2.5 ? 2.0 : speed < 3.75 ? 3.0 : speed < 5.25 ? 4.5 : 6.0;
}

struct Session {
	std::unique_ptr<modem> m;
	Received in;
	double center_hz, speed;
	// fldigi keeps the tuned frequency in a global that transmitting also sets.
	double tuned_hz = 0;
	// The receive filter width for this Hellschreiber speed, also a global.
	double hell_bw = 0;
	bool hell, manual;
	long quiet = 0;
	std::unique_ptr<Spectrum> spectrum_of_input;
};

void destroy(modem *m) {
	if (m == fsq_modem) {
		delete m;
		fsq_modem = nullptr;
	} else {
		delete m;
	}
	active_modem = nullptr;
}

}  // namespace

extern "C" {

int shackstack_fl_count(void) { return MODE_COUNT; }
const char *shackstack_fl_id(int i) { return MODES[i].id; }
const char *shackstack_fl_name(int i) { return MODES[i].name; }
const char *shackstack_fl_family(int i) { return MODES[i].family_name; }

/* Sample rate and occupied bandwidth of a mode, both set by its constructor. */
void shackstack_fl_info(int i, int *sample_rate, double *bandwidth_hz, int *pictures) {
	set_speed(0);
	modem *m = build(MODES[i], 1500);
	*sample_rate = m->get_samplerate();
	*bandwidth_hz = m->get_bandwidth();
	*pictures = m->sends_pictures();
	destroy(m);
}

void *shackstack_fl_open(int i, double center_hz, double squelch, double speed, int manual) {
	progStatus.sqlonoff = squelch > 0;
	progStatus.sldrSquelchValue = squelch;
	set_speed(speed);
	auto *s = new Session;
	s->center_hz = center_hz;
	s->speed = speed;
	s->manual = manual != 0;
	s->hell = MODES[i].family == HELL;
	if (MODES[i].family == NAVTEX || MODES[i].family == WEFAX) s->spectrum_of_input.reset(new Spectrum);
	spectrum = s->spectrum_of_input.get();
	received = &s->in;
	s->m.reset(build(MODES[i], center_hz));
	// Building the modem put its own speed's width in the slider.
	if (s->hell) s->hell_bw = sldrHellBW->value();
	if (MODES[i].family == WEFAX) static_cast<wefax *>(s->m.get())->set_rx_manual_mode(s->manual);
	if (spectrum) spectrum->rate = s->m->get_samplerate();
	s->tuned_hz = modem::frequency;
	spectrum = nullptr;
	received = nullptr;
	return s;
}

void shackstack_fl_close(void *p) {
	auto *s = static_cast<Session *>(p);
	active_modem = s->m.get();
	destroy(s->m.release());
	delete s;
}

/* Feeds audio at the mode's sample rate; returns how many received bytes were
 * copied into `out`. */
int shackstack_fl_receive(void *p, const double *audio, int n, double squelch, char *out, int cap) {
	auto *s = static_cast<Session *>(p);
	active_modem = s->m.get();
	progStatus.sqlonoff = squelch > 0;
	progStatus.sldrSquelchValue = squelch;
	set_speed(s->speed);
	received = &s->in;
	spectrum = s->spectrum_of_input.get();
	modem::frequency = modem::tx_frequency = s->tuned_hz;
	wf->carrier = s->tuned_hz;
	if (spectrum) {
		spectrum->feed(audio, n);
		wf->carrier = s->m->get_freq();
	}
	s->in.picture.written = false;
	if (s->hell) progdefaults.HELL_BW = s->hell_bw;
	s->m->rx_process(audio, n);
	s->tuned_hz = modem::frequency;
	// Hellschreiber is shown as it arrives; a picture's last row once it stops growing.
	const int rate = s->m->get_samplerate();
	s->quiet = s->in.picture.written ? 0 : s->quiet + n;
	if (s->hell) {
		if (s->quiet >= rate / 2) {
			s->in.raster.flush(s->in.picture);
			s->quiet = 0;
		}
	} else if (s->quiet > rate * 3 / 2) {
		s->in.picture.flush();
	}
	spectrum = nullptr;
	received = nullptr;
	int len = std::min<int>(cap, static_cast<int>(s->in.text.size()));
	std::memcpy(out, s->in.text.data(), len);
	s->in.text.erase(0, len);
	return len;
}

/* Makes everything drawn so far ready to collect. */
void shackstack_fl_flush(void *p) {
	auto *s = static_cast<Session *>(p);
	if (s->hell)
		s->in.raster.flush(s->in.picture);
	else
		s->in.picture.flush();
}

/* The next picture row, if any: 0, or the number of bytes written to `rgb`.
 * `info` receives image number, width, height and row. */
int shackstack_fl_row(void *p, int *info, unsigned char *rgb, int cap) {
	auto &out = static_cast<Session *>(p)->in.picture.out;
	if (out.empty()) return 0;
	const Row &r = out.front();
	int len = std::min<int>(cap, static_cast<int>(r.rgb.size()));
	info[0] = r.image;
	info[1] = r.width;
	info[2] = r.height;
	info[3] = r.y;
	std::memcpy(rgb, r.rgb.data(), len);
	out.erase(out.begin());
	return len;
}

/* Takes the announcement of a picture, if one was just made, and the centre
 * frequency it is being sent on. */
int shackstack_fl_announced(void *p, int *info, double *center_hz) {
	auto *s = static_cast<Session *>(p);
	if (!s->in.announced[0]) return 0;
	std::copy(s->in.announced, s->in.announced + 3, info);
	s->in.announced[0] = 0;
	*center_hz = s->tuned_hz;
	return 1;
}

/* The signal estimate of an FSQ header heard since the last call. */
int shackstack_fl_fsq_db(void *p, double *db) {
	auto &in = static_cast<Session *>(p)->in;
	if (!in.fsq_db_new) return 0;
	in.fsq_db_new = false;
	*db = in.fsq_db;
	return 1;
}

/* The latest secondary text of DominoEX and THOR. */
int shackstack_fl_secondary(void *p, char *out, int cap) {
	const std::string &text = static_cast<Session *>(p)->in.secondary;
	int len = std::min<int>(cap, static_cast<int>(text.size()));
	std::memcpy(out, text.data(), len);
	return len;
}

struct Rsid {
	rsid_listener modem_stub;
	std::unique_ptr<cRsId> id{new cRsId};
	Received in;
};

void *shackstack_fl_rsid_open(double center_hz) {
	auto *r = new Rsid;
	modem::frequency = modem::tx_frequency = center_hz;
	return r;
}
void shackstack_fl_rsid_close(void *p) { delete static_cast<Rsid *>(p); }
/* Feeds audio at 11025 Hz; returns the bytes of report lines copied into `out`. */
int shackstack_fl_rsid_receive(void *p, const float *audio, int n, char *out, int cap) {
	auto *r = static_cast<Rsid *>(p);
	active_modem = &r->modem_stub;
	received = &r->in;
	r->id->receive(audio, n);
	received = nullptr;
	active_modem = nullptr;
	int len = std::min<int>(cap, static_cast<int>(r->in.text.size()));
	std::memcpy(out, r->in.text.data(), len);
	r->in.text.erase(0, len);
	return len;
}

double shackstack_fl_metric(void *p) { return static_cast<Session *>(p)->m->get_metric(); }

/* The whole transmission for `text`, or a picture of w by h RGB pixels, or null
 * if it does not end within `max_samples`. Free with shackstack_fl_free. `call` is
 * the sending station, which FSQ's protocol carries. */
double *shackstack_fl_transmit(int i, double center_hz, const unsigned char *text, int len,
                          double speed, const char *call, const unsigned char *rgb, int w, int h,
                          int identify, int max_samples, int *out_len) {
	const Family family = MODES[i].family;
	set_speed(speed);
	progdefaults.myCall = call;
	progdefaults.fsq_directed = *call != 0;
	modem *m = build(MODES[i], center_hz);
	to_send = text;
	to_send_len = static_cast<size_t>(len);
	to_send_drains = family == NAVTEX;
	send_rgb = rgb;
	hostpic_tx_width = w;
	hostpic_tx_height = h;
	if (family == WEFAX && rgb) static_cast<wefax *>(m)->set_tx_parameters(120, rgb, false, w, h);
	if (identify) {
		// Leaves nothing behind for a mode that has no identifier.
		std::unique_ptr<cRsId> id(new cRsId);
		id->send(true);
	}
	m->tx_init();
	if (rgb) {
		// The "pic%" letter names the size; lower case would be grey.
		const bool wide = w >= h;
		const std::string header = std::string("pic%") + (wide ? 'S' : 'M');
		if (family == MFSK) pic_TxSendColor();
		if (family == THOR) {
			selthorpicSize->value(wide ? 3 : 1);
			m->thor_send_image(header + " \n", false);
		}
		if (family == IFKP) {
			selifkppicSize->value(wide ? 3 : 1);
			m->ifkp_send_image(" " + header, false);
		}
		if (family == FSQ) {
			selfsqpicSize->value(wide ? 0 : 6);
			m->fsq_tx_image = true;
		}
	}
	bool done = false;
	while (m->tx_audio.size() <= static_cast<size_t>(max_samples)) {
		if (m->tx_process() < 0) {
			done = true;
			break;
		}
	}
	to_send = nullptr;
	to_send_len = 0;
	to_send_drains = false;
	send_rgb = nullptr;
	progdefaults.myCall.clear();
	progdefaults.fsq_directed = false;
	std::vector<double> audio;
	audio.swap(m->tx_audio);
	destroy(m);
	if (!done || audio.size() > static_cast<size_t>(max_samples)) return nullptr;
	*out_len = static_cast<int>(audio.size());
	double *out = new double[audio.size()];
	std::copy(audio.begin(), audio.end(), out);
	return out;
}

void shackstack_fl_free(double *p) { delete[] p; }

/* For tests: idle characters the next DominoEX or THOR transmission sends first. */
void shackstack_fl_test_secondary(const char *text) {
	progdefaults.secText = progdefaults.THORsecText = text ? text : "";
	idle_first = text ? 60 : 0;
}

}
