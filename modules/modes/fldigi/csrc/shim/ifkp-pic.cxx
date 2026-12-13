/* IFKP pictures: what fldigi's ifkp-pic.cxx window did, as far as the modem needs it.
 * GPL-3.0-or-later. */
#include "host.h"


void ifkp_showRxViewer(char kind) {
	int w = 320, h = 240;
	switch (kind) {
		case 'A': case 'T': case 't': w = 59; h = 74; break;
		case 'S': case 's': w = 160; h = 120; break;
		case 'V': case 'v': case 'F': w = 640; h = 480; break;
		case 'P': case 'p': w = 240; h = 300; break;
		case 'M': case 'm': w = 120; h = 150; break;
	}
	hostpic_begin(w, h);
}
void ifkp_updateRxPic(unsigned char data, int pos) { hostpic_put(data, pos); }
void ifkp_update_avatar(unsigned char data, int pos) { hostpic_put(data, pos); }
void ifkp_clear_avatar() { hostpic_begin(59, 74); }
void ifkp_enableshift() { hostpic_end(); }
void ifkp_clear_rximage() {}
void ifkp_clear_tximage() {}
void ifkp_updateTxPic(unsigned char, int) {}
int ifkppic_TxGetPixel(int pos, int color) { return hostpic_tx(pos, color); }
void ifkp_deleteTxViewer() {}
void ifkp_deleteRxViewer() {}
