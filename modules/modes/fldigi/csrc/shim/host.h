/* What the vendored modems expect from the rest of fldigi: settings, the text
 * interface and the sound output. Defaults are fldigi's own. */
#pragma once
#include <bitset>
#include <functional>
#include <string>
#include "config.h"
#include "gui_stub.h"
#include "globals.h"
#include "gfft.h"

struct configuration {
	bool slowcpu = true, StartAtSweetSpot = true, softDOMINOEX = true, softMFSK = true, softTHOR = true;
	bool rx_lowercase = false, Pskmails2nreport = false;
	double PSKsweetspot = 1500;
	int SoftStart = 100, mfsk_avg = 32;
	int oliviatones = 2, oliviabw = 2, oliviasmargin = 8, oliviasinteg = 4;
	bool olivia8bit = true, olivia_start_tones = true, olivia_reset_fec = false;
	int contestiatones = 2, contestiabw = 2, contestiasmargin = 8, contestiasinteg = 4;
	bool contestia8bit = true, contestia_start_tones = true, contestia_reset_fec = false;
	double THOR_BW = 2.0, THOR_RISETIME = 4.0, ThorCWI = 0.0;
	bool THOR_FILTER = true, THOR_PREAMBLE = true, THOR_SOFTSYMBOLS = true, THOR_SOFTBITS = true;
	int THOR_PATHS = 5, DOMINOEX_PATHS = 5;
	std::string THORsecText, secText, myCall, thor_avatar_image_file;
	double DOMINOEX_BW = 2.0;
	bool DOMINOEX_FILTER = true, DOMINOEX_FEC = false;
	bool mt63_8bit = true, mt63_rx_integration = false, mt63_twotones = true, mt63_usetones = true;
	// fldigi's fixed placement option: lower edge at 500 Hz, where stations expect MT63.
	bool mt63_at500 = true, mt63_centered = false;
	int mt63_tone_duration = 4;
	bool PSKmailSweetSpot = false, pskpilot = false, softPSK = false, report_when_visible = false;
	bool StatusDim = true;
	double ServerACQsn = 9.0, ACQsn = 9.0, pilot_power = -30.0, StatusTimeout = 15.0;
	int ServerCarrier = 1500, ServerOffset = 50, ServerAFCrange = 25, SearchRange = 50;
	int LowFreqCutoff = 0, HighFreqCutoff = 3000, VIEWERchannels = 30, VIEWERtimeout = 15;
	// Hellschreiber
	double HELL_BW = 245, HELL_BW_FH = 245, HELL_BW_SH = 30, HELL_BW_X5 = 1225, HELL_BW_X9 = 2205;
	double HELL_BW_FSKH245 = 800, HELL_BW_FSKH105 = 120, HELL_BW_HELL80 = 1200;
	int HellRcvWidth = 2, HellRcvHeight = 20, HellXmtWidth = 1, HellPulseFast = 0, hellagc = 2;
	bool HellBlackboard = false, HellMarquee = false, HellXmtIdle = false;
	int feldfontnbr = 4;
	// IFKP and FSQ. Logging stays off; nothing is written to disk.
	int ifkp_baud = 1, fsq_movavg = 4, fsqhits = 3, fsq_sounder = 0, fsq_time_out = 8, fsq_notify_time_out = 8;
	int fsq_heard_aging = 0;
	double fsqbaud = 3.0, fsq_img_filter = 500;
	bool ifkp_enable_heard_log = false, ifkp_enable_audit_log = false, ifkp_lowercase = false;
	bool ifkp_lowercase_call = false, ifkp_freqlock = false, fsq_lowercase = false;
	bool fsq_directed = false, fsq_enable_heard_log = false, fsq_enable_audit_log = false;
	bool always_append = false, add_fsq_msg_dt = false, fsq_fastavg = false, fsq_show_monitor = false;
	std::string ifkp_heard_log, ifkp_audit_log, fsq_heard_log, fsq_audit_log, ifkp_avatar_image_file;
	std::string operCall, myName, myQth, myLocator, fsqQTCtext;
	// NAVTEX: nothing is logged to files.
	bool ITA2 = false, NVTX_AdifLog = false, NVTX_KmlLog = false;
	int NVTX_MinSizLoggedMsg = 0;
	// Weather fax. lpm index: 0 = 240, 1 = 120, 2 = 90, 3 = 60.
	int WEFAX_Center = 1900, WEFAX_Shift = 800, WEFAX_MaxRows = 2000, WEFAX_NoiseMargin = 1;
	int WEFAX_NoiseThreshold = 5, wefax_lpm_576 = 1, wefax_lpm_288 = 1, wefax_filter = 0;
	int wefax_correlation_rows = 15, wefax_auto_after = 0, wefax_align_stop = 0, wefax_align_rows = 10;
	double wefax_correlation = 0.05, wefax_slant = 0;
	bool wefax_autocenter = false, WEFAX_AdifLog = false, WEFAX_HideTx = false;
	// RSID: only ever reports what it hears; it never changes mode or frequency.
	bool rsidWideSearch = true, rsid_notify_only = true, rsid_post = false, rsid_mark = false;
	bool rsid_squelch = false, rsid_auto_disable = false, rsid_eot_squelch = false;
	bool disable_rsid_warning_dialog_box = false, disable_rsid_freq_change = true, ENABLE_RSID_MATCH = false;
	int rsid_min_bw = 200, RsID_label_type = 2, sample_converter = 2;
	std::string RSID_MATCH;
	std::bitset<1024> rsid_rx_modes = std::bitset<1024>().set(), rsid_tx_modes = std::bitset<1024>().set();
	int rtty_baud = 0, rtty_bits = 0, rtty_shift = 0;
	int ScampResync = 0, ScampRepeat = 1;
};
extern configuration progdefaults;

struct status {
	int carrier = 0;
	bool sqlonoff = true, afconoff = true, thordebug = false;
	double sldrSquelchValue = 5.0, VIEWER_psksquelch = 5.0;
	bool psk8DCDShortFlag = false, show_channels = false;
	bool ifkp_rx_abort = false, fsq_rx_abort = false;
};
extern status progStatus;

#define WF_FFTLEN 8192
#define WF_BLOCKSIZE 512
#define IMAGE_WIDTH 4000
/* The waterfall's spectrum, for the modes that measure power or tune by it. */
class waterfall {
public:
	double carrier = 1500;
	int Carrier() { return (int)carrier; }
	void Carrier(int f) { carrier = f; }
	double Pwr(int) { return 0; }
	double powerDensity(double f0, double bw);
	double powerDensityMaximum(int bw_nb, const int (*bw)[2]);
	long long rfcarrier() { return 0; }
	bool USB() { return true; }
	bool Reverse() { return false; }
	void redraw_marker() {}
};
extern waterfall *wf;

#define GET_TX_CHAR_NODATA -1
#define GET_TX_CHAR_ETX -3
int get_tx_char();
int get_secondary_char();
void put_rx_char(unsigned int data, int style = 0);
void put_sec_char(char c);
void put_echo_char(unsigned int data, int style = 0);
void put_status(const char *msg, double timeout = 0, int action = 0);
void put_Status1(const char *msg, double timeout = 0, int action = 0);
void put_Status2(const char *msg, double timeout = 0, int action = 0);
void put_MODEstatus(trx_mode mode);
void put_MODEstatus(const char *fmt, ...);

/* fldigi queues these for its interface thread; here they run at once. */
#define REQ(...) std::invoke(__VA_ARGS__)
#define REQ_SYNC(...) std::invoke(__VA_ARGS__)
#define REQ_FLUSH(...) ((void)0)
#define ENSURE_THREAD(...)
#define LOG_DEBUG(...) ((void)0)
#define LOG_VERBOSE(...) ((void)0)
#define LOG_INFO(...) ((void)0)
#define LOG_WARN(...) ((void)0)
#define LOG_ERROR(...) ((void)0)
#define LOG_PERROR(...) ((void)0)

#define CLAMP(x, low, high) (((x)>(high))?(high):(((x)<(low))?(low):(x)))
#define SCBLOCKSIZE 512
/* One lock in the Rust wrapper serialises every call, so fldigi's own locks do nothing. */
struct guard_lock { template <class T> explicit guard_lock(T *) {} };
#include <pthread.h>
namespace debug { enum { LOG_MODEM }; }
#define LOG_FILE_SOURCE(x) static_assert(true, "")
#define STATUS_CLEAR 0
/* Fl::awake with a callback is how FSQ schedules automatic replies: they are dropped,
   so nothing can queue a transmission by itself. */
namespace Fl { template <class... T> inline void awake(T...) {} template <class... T> inline void add_timeout(T...) {}
	template <class... T> inline void remove_timeout(T...) {} template <class... T> inline void repeat_timeout(T...) {} inline void lock() {} inline void unlock() {} }
template <class... T> inline void set_video(T...) {}
inline void activate_mfsk_image_item(bool) {}
inline void activate_thor_image_item(bool) {}
extern bool mailserver, mailclient;
inline int trx_state = STATE_RX;
/* Pictures: received pixels go to the host, pictures to send come from it. */
void hostpic_begin(int width, int height);
void hostpic_put(int value, int pos);
void hostpic_end();
int hostpic_tx(int pos, int color);
/* A THOR or FSQ picture was announced; the host reads it from the audio itself. */
void hostpic_announced(int width, int height, int grey);
void hostraster_column(const int *data, int len);
inline void put_rx_data(int *data, int len) { hostraster_column(data, len); }
class mfsk;
void setpicture_link(mfsk *);
extern int txSPP;
inline std::string PicsDir, AvatarDir;
/* A path below a device file: fldigi's message store can neither be read nor written. */
inline std::string TempDir = "/dev/null/";
inline void start_deadman() {}
inline void stop_deadman() {}
inline void start_tx() {}
struct choice_stub { int v = 0; int value() const { return v; } void value(int n) { v = n; } };
/* Picture sizes chosen for sending, and the windows that must count as open. */
inline choice_stub *selthorpicSize = new choice_stub, *selifkppicSize = new choice_stub, *selfsqpicSize = new choice_stub;
inline Fl_Double_Window *thorpicTxWin = new Fl_Double_Window, *ifkppicTxWin = new Fl_Double_Window,
                        *fsqpicTxWin = new Fl_Double_Window;
class Raster { public: void set_marquee(bool) {} };
inline Raster *FHdisp = nullptr;
inline Fl_Value_Slider *sldrHellBW = new Fl_Value_Slider;
inline void set_contestia_tab_widgets() {}
inline void set_olivia_tab_widgets() {}
inline void viewaddchr(...) {}
inline void viewclearchannel(...) {}
/* Waits used only by fldigi's remote control; nothing ever waits here. */
struct syncobj {
	pthread_mutex_t m = PTHREAD_MUTEX_INITIALIZER;
	pthread_mutex_t *mtxp() { return &m; }
	void signal() {}
	bool wait(double) { return false; }
};
/* What cRsId::apply mentions. In notify-only mode all it does is notify_rsid. */
void notify_rsid(int mode, double freq);
inline void notify_rsid_eot(int, double) {}
struct audio_alert_stub { void alert(const std::string &) {} };
inline audio_alert_stub *audio_alert = nullptr;
inline void pskmail_notify_rsid(int) {}
inline void toggleRSID() {}
inline void rsid_eot_squelch() {}
inline void note_qrg(bool, const char *, const char *, trx_mode, long long, double) {}
inline void init_modem(int, double) {}
inline void init_modem_squelch(int, double) {}
inline void set_rtty_tab_widgets() {}
inline void set_dominoex_tab_widgets() {}
enum { KISS_IO = 2, RSID_KISS_NOTIFY = 0 };
#define unlikely(x) (x)
inline int data_io_enabled = 0;
inline void bcast_rsid_kiss_frame(double, int, int, int, int) {}
struct FTextBase { enum { RECV, ALTR, CTRL, FSQ_TX, FSQ_DIR, FSQ_UND }; };
void display_fsq_rx_text(const std::string &text, int style = 0);
inline void display_fsq_mon_text(const std::string &, int = 0) {}
inline Fl_Shared_Image *my_avatar_img = nullptr;
inline unsigned char avatar[59 * 74 * 3];
#define STATUS_DIM 1
/* fldigi's signal browser and test-signal dialogs do not exist here. */
inline Fl_Double_Window *dlgViewer = nullptr, *test_signal_window = nullptr;
inline bool bHistory = false;
struct check_stub { int value() { return 0; } };
struct number_stub { double value() { return 0; } };
inline check_stub *btn_imd_on = nullptr, *btnOffsetOn = nullptr;
inline number_stub *ctrl_freq_offset = nullptr;
inline number_stub *xmtimd = nullptr;
