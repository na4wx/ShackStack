//! The waterfall's width comes from each mode's manifest.

#[test]
fn each_mode_says_how_much_audio_it_uses() {
    for provider in shackstack_builtins::providers() {
        let manifest = provider.manifest();
        let expected = match manifest.id.as_str() {
            "shackstack.mode.cw" => 1_500,
            "shackstack.mode.packet9600" => 10_000,
            // The net's wide tone set on FM reaches about 4.1 kHz.
            "shackstack.mode.adrl" => 4_500,
            _ => 3_500,
        };
        assert_eq!(manifest.scope_hz, expected, "{}", manifest.id);
    }
}
