/* The interface fldigi's weather fax windows offer the modem. GPL-3.0-or-later. */
#pragma once
#include <string>
class wefax;
struct LPM_VALUES { int m_value; const char *m_label; };
extern struct LPM_VALUES all_lpm_values[];
class wefax_pic {
public:
	static void set_tx_pic(unsigned char, int, int, bool) {}
	static void update_rx_pic_bw(unsigned char data, int pos);
	static void resize_rx_viewer(int width);
	static void restart_tx_viewer() {}
	static void abort_rx_viewer();
	static void abort_tx_viewer() {}
	static void set_rx_label(const std::string &) {}
	static void skip_rx_apt() {}
	static void skip_rx_phasing(bool) {}
	static void setwefax_map_link(wefax *) {}
	static void save_image(const std::string &, const std::string &);
	static void send_image(const std::string &) {}
	static void set_manual(bool) {}
	static void create_both(bool) {}
};
inline void activate_wefax_image_item(bool) {}
