/* ShackStack keeps its own log: fldigi's logbook entries go nowhere. */
#pragma once
#include <string>
#include <cassert>
enum ADIF_FIELD { QTH, CALL, COUNTRY, GRIDSQUARE, NAME, XCHG1, SRX, NOTES, TX_PWR, ADIF_MODE };
#define ADIF_EOL "\n"
struct cQsoRec { void putField(int, const char *) {} void clearRec() {} void setFrequency(long long) {} void setDateTime(bool) {} };
struct QsoHelper {
	QsoHelper(int) {}
	template <class T> void Push(ADIF_FIELD, const T &) {}
};
struct qso_db_stub { void qsoNewRec(cQsoRec *) {} void isdirty(int) {} };
struct adif_stub { void writeLog(const char *, qso_db_stub *) {} };
inline qso_db_stub qsodb;
inline adif_stub adifFile;
inline std::string logbook_filename;
inline void loadBrowser(bool) {}
