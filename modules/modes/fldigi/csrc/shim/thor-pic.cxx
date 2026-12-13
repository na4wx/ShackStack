/* THOR pictures: what fldigi's thor-pic.cxx window did, as far as the modem needs it.
 * The received pixels are dropped: the host reads the picture from the audio (src/picture.rs).
 * GPL-3.0-or-later. */
#include "host.h"


/* fldigi's sizes, from the letter in the "pic%" header; lower case (and F) means grey. */
void thor_showRxViewer(char kind) {
	int w = 320, h = 240;
	switch (kind) {
		case 'A': case 'T': case 't': w = 59; h = 74; break;
		case 'S': case 's': w = 160; h = 120; break;
		case 'V': case 'v': case 'F': w = 640; h = 480; break;
		case 'P': case 'p': w = 240; h = 300; break;
		case 'M': case 'm': w = 120; h = 150; break;
	}
	hostpic_announced(w, h, (kind >= 'a' && kind <= 'z') || kind == 'F');
}
void thor_updateRxPic(unsigned char, int) {}
void thor_update_avatar(unsigned char, int) {}
void thor_clear_avatar() { hostpic_announced(59, 74, 0); }
void thor_enableshift() {}
void thor_clear_tximage() {}
void thor_updateTxPic(unsigned char, int) {}
int thorpic_TxGetPixel(int pos, int color) { return hostpic_tx(pos, color); }
int thor_get_avatar_pixel(int, int) { return 0; }
