//! Build registration for first-party modules. Adding a module means adding a
//! crate and one line here; the engine and shell do not change.

use shackstack_domain::module::ModeProvider;
use shackstack_mode_ft8::{FtxProvider, Protocol};
use shackstack_mode_keyboard::{KeyboardProvider, Variant};
use shackstack_mode_voice::{Emission, VoiceProvider};

pub fn providers() -> Vec<Box<dyn ModeProvider>> {
    let keyboard = Variant::ALL.map(|v| Box::new(KeyboardProvider(v)) as Box<dyn ModeProvider>);
    let mut providers: Vec<Box<dyn ModeProvider>> = vec![
        Box::new(shackstack_mode_signal_inspector::SignalInspectorProvider),
        Box::new(shackstack_mode_cw::CwProvider),
        Box::new(FtxProvider(Protocol::Ft8)),
        Box::new(FtxProvider(Protocol::Ft4)),
        Box::new(shackstack_mode_packet::PacketProvider),
        Box::new(shackstack_mode_packet::Packet300Provider),
        Box::new(shackstack_mode_packet::Packet9600Provider),
        Box::new(shackstack_mode_ardop::ArdopProvider),
        Box::new(shackstack_mode_adrl::NetProvider),
        Box::new(VoiceProvider(Emission::Usb)),
        Box::new(VoiceProvider(Emission::Lsb)),
        Box::new(VoiceProvider(Emission::Am)),
        Box::new(VoiceProvider(Emission::Fm)),
    ];
    providers.splice(4..4, keyboard);
    let after = 4 + Variant::ALL.len();
    providers.splice(after..after, shackstack_mode_fldigi::providers());
    providers.splice(4..4, shackstack_mode_js8::providers());
    // The WSJT-X modes sit with FT8 and FT4.
    providers.splice(4..4, shackstack_mode_wsjtx::providers());
    providers.extend(shackstack_mode_sstv::providers());
    providers.extend(shackstack_mode_digital_voice::providers());
    providers
}
