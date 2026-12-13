/* The host ardopcf expects around its modem, with no sound card, no serial
 * port and no sockets: audio is exchanged in memory, "PTT" only marks where a
 * burst ends, and time is counted in samples. The caller serialises access;
 * the upstream code is all global state.
 *
 * GPL-3.0-or-later. */

#include "common/ARDOPC.h"
#include "rockliff/rrs.h"
#include "common/version.h"
#include <errno.h>
#include <stdarg.h>
#define SOCKET int

#define RATE 12000
#define PER_MS (RATE / 1000)

/* Upstream symbols that have no header declaration. */
extern enum _ReceiveState State;
extern int Number;
extern StationId Callsign, ConnectToCall;
extern Locator GridSquare;
extern BOOL NeedID, NeedCWID, NeedConReq, NeedPing, NeedTwoToneTest, blnPending, blnARQConnected;
extern BOOL blnEnbARQRpt, blnDISCRepeating, blnARQDisconnect, blnTimeoutTriggered, EnablePingAck;
extern unsigned int tmrSendTimeout, tmrFinalID, tmrIRSPendingTimeout, LastIDFrameTime, dttNextPlay;
extern int intRepeatCount, intLastFrameIDToHost, intLastFailedFrameID, bytFailedDataLength;
extern int crcLastFECDataPassedToHost, intCalcLeader, LeaderLength;
extern int extraDelay, intFrameRepeatInterval, intFECFramesSent, FECRepeatsSent;
void CheckTimers();
BOOL MainPoll();
void ProcessCommandFromHost(char *cmd);
void ResetMemoryARQ();
void ClearAllMixedSamples();
void InitializeConnection();
void AddTrailer();

/* ---- time ---------------------------------------------------------------- */

static unsigned long long samples_elapsed = 10ULL * RATE;

unsigned int getTicks() { return (unsigned int)(samples_elapsed / PER_MS); }

/* ---- transmitted audio --------------------------------------------------- */

static short *tx;
static size_t tx_len, tx_cap;
static short card[2][SendSize];
static int card_index;
static size_t burst_start;

static void tx_append(const short *data, size_t n)
{
	if (tx_len + n > tx_cap)
	{
		size_t cap = (tx_len + n) * 2;
		short *grown = realloc(tx, cap * sizeof(short));
		if (!grown)
			return;
		tx = grown;
		tx_cap = cap;
	}
	if (data)
		memcpy(tx + tx_len, data, n * sizeof(short));
	else
		memset(tx + tx_len, 0, n * sizeof(short));
	tx_len += n;
}

unsigned short *SoundInit()
{
	card_index = 0;
	burst_start = tx_len;
	return (unsigned short *)card[0];
}

unsigned short *SendtoCard(unsigned short *buf, int n)
{
	tx_append((const short *)buf, (size_t)n);
	card_index = !card_index;
	return (unsigned short *)card[card_index];
}

void SoundFlush()
{
	AddTrailer();
	tx_append(card[card_index], (size_t)Number);
	Number = 0;
	/* The burst takes this long on the air; nothing is received meanwhile. */
	samples_elapsed += tx_len - burst_start;
	SoundIsPlaying = FALSE;
	if (blnEnbARQRpt > 0 || blnDISCRepeating)
		dttNextPlay = Now + intFrameRepeatInterval + extraDelay;
	KeyPTT(FALSE);
}

/* A pause before answering is silence at the head of the next burst. */
void txSleep(int ms)
{
	if (ms <= 0)
		return;
	tx_append(NULL, (size_t)ms * PER_MS);
	samples_elapsed += (unsigned long long)ms * PER_MS;
}

/* ---- events -------------------------------------------------------------- */

static unsigned char events[1 << 17];
static size_t events_len;

static void event(int kind, const void *tag, size_t tag_len, const void *data, size_t n)
{
	size_t total = tag_len + n;
	if (total > 0xFFFF || events_len + 3 + total > sizeof(events))
		return;
	events[events_len++] = (unsigned char)kind;
	events[events_len++] = (unsigned char)(total & 0xFF);
	events[events_len++] = (unsigned char)(total >> 8);
	memcpy(events + events_len, tag, tag_len);
	memcpy(events + events_len + tag_len, data, n);
	events_len += total;
}

/* kind 1: data for the host, with its three letter tag */
void TCPAddTagToDataAndSendToHost(UCHAR *data, char *tag, int len)
{
	if (len >= 0)
		event(1, tag, 3, data, (size_t)len);
}

/* kind 2: command port traffic */
static void command(const char *text) { event(2, "", 0, text, strlen(text)); }
void TCPSendCommandToHost(char *text) { command(text); }
void TCPSendCommandToHostQuiet(char *text) { (void)text; }
void TCPQueueCommandToHost(char *text) { command(text); }
void TCPSendReplyToHost(char *text) { command(text); }

BOOL KeyPTT(BOOL on)
{
	blnLastPTT = on;
	return TRUE;
}

/* ---- everything a sound card, a GUI or a serial port would do ------------ */

char CaptureDevice[80] = "NOSOUND";
char PlaybackDevice[80] = "NOSOUND";
char *CaptureDevices = "";
char *PlaybackDevices = "";
int CurrentLevel;
BOOL UseLeftRX = TRUE, UseRightRX = TRUE, UseLeftTX = TRUE, UseRightTX = TRUE;
int intARQDefaultDlyMs = 240;
int wg_port = 0;
BOOL WriteRxWav = FALSE, WriteTxWav = FALSE, UseSDFT = FALSE, FixTiming = TRUE, WG_DevMode = FALSE;
char DecodeWav[5][256];
char HostCommands[3000];
short InputNoiseStdDev;
unsigned int PKTLEDTimer;
int WebGuiNumConnected;
SOCKET TCPControlSock, TCPDataSock;

int PTTMode = 0;
void displayState(const char *s) {}
void displayCall(int dirn, const char *c) {}

bool try_parse_long(const char *str, long *num)
{
	char *end;
	if (!str || !*str)
		return false;
	errno = 0;
	*num = strtol(str, &end, 10);
	return *end == '\0';
}

void DrawAxes(int q, char *m) {}
void DrawDecode(char *d) {}
void DrawRXFrame(int s, const char *f) {}
void DrawTXFrame(const char *f) {}
void DrawTXMode(const char *f) {}
void clearDisplay() {}
void updateDisplay() {}
void mySetPixel(unsigned char x, unsigned char y, unsigned int c) {}
int SendtoGUI(char t, unsigned char *m, int n) { return 0; }
void SetLED(int led, int on) {}
void printtick(char *m) {}
void StartCapture() {}
void StopCapture() {}
void StartTxWav() {}
int InitSound() { return TRUE; }
void PollReceivedSamples() {}
void PlatformSleep() {}
const char *PlatformSignalAbbreviation(int s) { return ""; }
BOOL TCPHostInit() { return TRUE; }
void TCPHostPoll() {}
void WebguiInit() {}
void WebguiPoll() {}
int add_noise(short *s, unsigned int n, short d) { return 0; }
BOOL WriteCOMBlock(HANDLE h, char *b, int n) { return FALSE; }

int wg_send_bandwidth(int c) { return 0; }
int wg_send_busy(int c, bool b) { return 0; }
int wg_send_drivelevel(int c) { return 0; }
int wg_send_fftdata(float *m, int n) { return 0; }
int wg_send_hostdatab(int c, char *p, unsigned char *d, int n) { return 0; }
int wg_send_hostdatat(int c, char *p, unsigned char *d, int n) { return 0; }
int wg_send_hostmsg(int c, char t, unsigned char *s) { return 0; }
int wg_send_irsled(int c, bool b) { return 0; }
int wg_send_issled(int c, bool b) { return 0; }
int wg_send_mycall(int c, char *s) { return 0; }
int wg_send_protocolmode(int c) { return 0; }
int wg_send_quality(int c, unsigned char q, unsigned int a, unsigned int b) { return 0; }
int wg_send_rcall(int c, char *s) { return 0; }
int wg_send_rxframet(int c, unsigned char s, const char *f) { return 0; }
int wg_send_state(int c) { return 0; }
int wg_send_txframet(int c, const char *f) { return 0; }

/* Logging is off; these satisfy the upstream references to zf_log. */
int _zf_log_global_output_lvl = ZF_LOG_NONE;
void _zf_log_write(const int lvl, const char *const tag, const char *const fmt, ...) {}
void _zf_log_write_mem(const int lvl, const char *const tag, const void *const d,
	const unsigned d_sz, const char *const fmt, ...) {}
void ardop_log_set_port(const uint16_t port) {}
void ardop_log_session_header(const char *remote, const time_t duration) {}
void ardop_log_session_footer() {}
bool ardop_log_set_directory(const char *const d) { return true; }
void ardop_log_enable_files(const bool f) {}
bool ardop_log_is_enabled_files() { return false; }
int ardop_log_get_level_console() { return ZF_LOG_NONE; }
int ardop_log_get_level_file() { return ZF_LOG_NONE; }
void ardop_log_set_level_console(const int l) {}
void ardop_log_set_level_file(const int l) {}

/* ---- what the Rust side calls -------------------------------------------- */

size_t ssk_tx_len(void) { return tx_len; }
const short *ssk_tx(void) { return tx; }
void ssk_tx_clear(void) { tx_len = 0; burst_start = 0; }
size_t ssk_events_len(void) { return events_len; }
const unsigned char *ssk_events(void) { return events; }
void ssk_events_clear(void) { events_len = 0; }

void setProtocolMode(char *mode);

void ssk_command(const char *text)
{
	char copy[512];
	snprintf(copy, sizeof(copy), "%s", text);
	ProcessCommandFromHost(copy);
}

/* Returns the modem to a disconnected, idle state. `arq` picks the protocol. */
void ssk_reset(int arq)
{
	static int started;
	static int rs_lengths[] = {2, 4, 8, 16, 32, 36, 50, 64};

	if (!started)
	{
		init_rs(rs_lengths, 8);
		srand((unsigned int)time(NULL));
		started = 1;
	}
	blnEnbARQRpt = blnDISCRepeating = blnAbort = blnARQDisconnect = FALSE;
	blnTimeoutTriggered = blnPending = blnARQConnected = SoundIsPlaying = FALSE;
	NeedID = NeedCWID = NeedConReq = NeedPing = NeedTwoToneTest = FALSE;
	tmrSendTimeout = tmrFinalID = tmrIRSPendingTimeout = LastIDFrameTime = dttNextPlay = 0;
	intRepeatCount = 0;
	EnablePingAck = FALSE;
	ProtocolState = DISC;
	ARQState = None;
	ClearDataToSend();
	setProtocolMode(arq ? "ARQ" : "FEC");
	InitializeConnection();
	ResetMemoryARQ();
	ClearAllMixedSamples();
	State = SearchingForLeader;
	intLastFrameIDToHost = intLastFailedFrameID = -1;
	bytFailedDataLength = crcLastFECDataPassedToHost = 0;
	stationid_init(&Callsign);
	locator_init(&GridSquare);
	ssk_tx_clear();
	events_len = 0;
}

/* Feeds received audio; `timers` also runs the ARQ timers and sender. */
void ssk_rx(short *samples, int n, int timers)
{
	samples_elapsed += (unsigned long long)n;
	ProcessNewSamples(samples, n);
	if (timers)
	{
		CheckTimers();
		MainPoll();
	}
}

/* Makes the audio of a complete FEC transmission. Returns 0 if the mode or the
 * data were refused, or if it would be longer than `limit` samples. */
int ssk_fec(unsigned char *data, int len, const char *mode, int repeats, size_t limit)
{
	char copy[16];
	size_t before;

	snprintf(copy, sizeof(copy), "%s", mode);
	intCalcLeader = LeaderLength;
	LastIDFrameTime = 0;
	intFECFramesSent = FECRepeatsSent = 0;
	if (!StartFEC((UCHAR *)data, len, copy, repeats, FALSE))
		return 0;
	while (tx_len <= limit)
	{
		before = tx_len;
		LastIDFrameTime = 0;  /* no timed ID inside one short transmission */
		if (!GetNextFECFrame())
			return 1;
		/* A repeat only counts; upstream's main loop modulates it again. */
		if (tx_len == before)
			RemodulateLastFrame();
		blnEnbARQRpt = FALSE;
	}
	return 0;
}

/* An ID frame for MYCALL and GRIDSQUARE. */
void ssk_id(void)
{
	intCalcLeader = LeaderLength;
	SendID(NULL, "operator");
}

/* Queues data for an ARQ session. Returns the bytes now waiting. */
int ssk_send(unsigned char *data, int len)
{
	if (len > 0 && len <= DATABUFFERSIZE - bytDataToSendLength)
		AddDataToDataToSend(data, len);
	return bytDataToSendLength;
}
