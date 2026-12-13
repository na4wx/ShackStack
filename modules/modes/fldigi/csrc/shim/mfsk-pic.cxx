/* MFSK picture transfer: received pixels go to the host; a picture to send is packed
 * as pic_TxSendColor in fldigi's mfsk-pic.cxx does. GPL-3.0-or-later. */
#include "host.h"

static mfsk *serviceme = nullptr;
void setpicture_link(mfsk *me) { serviceme = me; }
void updateRxPic(unsigned char data, int pos) { hostpic_put(data, pos); }
void showRxViewer(int w, int h) { hostpic_begin(w, h); }
void createRxViewer() {}
void createTxViewer() {}
void updateTxPic(unsigned char) {}
int load_image(const char *) { return 0; }

extern int hostpic_tx_width, hostpic_tx_height;

/* Colour only: each row is sent as a red, a green and a blue line. */
void pic_TxSendColor() {
	const int W = hostpic_tx_width, H = hostpic_tx_height;
	delete[] xmtpicbuff;
	xmtpicbuff = new unsigned char[W * H * 3];
	for (int y = 0; y < H; y++)
		for (int rgb = 0; rgb < 3; rgb++)
			for (int x = 0; x < W; x++) xmtpicbuff[y * W * 3 + rgb * W + x] = hostpic_tx(y * W + x, rgb);
	snprintf(serviceme->picheader, PICHEADER, "\nSending Pic:%dx%dC;", W, H);
	serviceme->xmtbytes = W * H * 3;
	serviceme->color = true;
	serviceme->rgb = serviceme->col = serviceme->row = serviceme->pixelnbr = 0;
	serviceme->startpic = true;
}
void pic_TxSendGrey() {}
