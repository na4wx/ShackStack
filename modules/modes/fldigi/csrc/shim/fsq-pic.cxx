/* FSQ pictures: what fldigi's fsq-pic.cxx window did, as far as the modem needs it.
 * GPL-3.0-or-later. */
#include "host.h"


/* The received pixels are dropped: the host reads the picture from the audio (src/picture.rs). */
void fsq_showRxViewer(int w, int h, char kind) { hostpic_announced(w, h, kind == 'F' || kind == 'p' || kind == 'm'); }
void fsq_updateRxPic(unsigned char, int) {}
void fsq_enableshift() {}
void fsq_clear_rximage() {}
void fsq_clear_tximage() {}
void fsq_updateTxPic(unsigned char, int) {}
int fsqpic_TxGetPixel(int pos, int color) { return hostpic_tx(pos, color); }
void fsq_createRxViewer() {}
void fsq_deleteTxViewer() {}
void fsq_deleteRxViewer() {}
