// The XSETTINGS blob: Header framing, setting count and theme names.

use demiurge_core::config::Config;
use demiurge_core::xsettings::{Settings, serialize};

// Decode just enough of the blob header to assert the framing is
// well-formed: byte order, serial, count.
#[test]
fn blob_header_is_well_formed() {
    let cfg = Config::default();
    let blob = serialize(&cfg, 7);
    assert_eq!(blob[0], 1, "LSBFirst byte order");
    assert_eq!(&blob[1..4], &[0, 0, 0], "header pad");
    let serial = u32::from_le_bytes([blob[4], blob[5], blob[6], blob[7]]);
    assert_eq!(serial, 7);
    let n = u32::from_le_bytes([blob[8], blob[9], blob[10], blob[11]]);
    // Defaults: font + cursor theme + cursor size + accent color = 4
    // (no gtk_theme / icon_theme by default).
    assert_eq!(n, 4);
    // Whole blob stays 4-byte aligned.
    assert_eq!(blob.len() % 4, 0);
}

#[test]
fn theme_names_appear_when_set() {
    let mut cfg = Config::default();
    cfg.appearance.gtk_theme = "Adwaita-dark".into();
    cfg.appearance.icon_theme = "Papirus-Dark".into();
    let blob = serialize(&cfg, 0);
    let n = u32::from_le_bytes([blob[8], blob[9], blob[10], blob[11]]);
    assert_eq!(n, 6, "font + cursor name + cursor size + accent + 2 themes");
    // The theme name string is present somewhere in the blob.
    let haystack = String::from_utf8_lossy(&blob);
    assert!(haystack.contains("Net/ThemeName"));
    assert!(haystack.contains("Adwaita-dark"));
}

// The font DPI is the monitors' to say, so it is given as the settings are
// written: `Xft/DPI`, an integer in 1024ths of a dot per inch as Xft counts
// it, the last setting of the blob; with none named the blob is the
// config's alone.
#[test]
fn the_font_dpi_is_written_where_one_is_named() {
    let cfg = Config::default();
    let settings = Settings::of(&cfg);
    assert_eq!(settings.serialize(0, 7), serialize(&cfg, 7), "a blob with no DPI is not the config's alone");

    let blob = settings.serialize(138, 7);
    let n = u32::from_le_bytes([blob[8], blob[9], blob[10], blob[11]]);
    assert_eq!(n, 5, "font + cursor theme + cursor size + accent + DPI");
    assert_eq!(blob.len() % 4, 0);
    let at = blob.windows(7).position(|w| w == b"Xft/DPI").expect("Xft/DPI in the blob");
    // type 0 (integer), pad, the name's length, the name padded to 4, the
    // serial it changed at, the value.
    assert_eq!(&blob[at - 4..at], &[0, 0, 7, 0]);
    let value = &blob[at + 8 + 4..at + 8 + 8];
    assert_eq!(i32::from_le_bytes(value.try_into().unwrap()), 138 * 1024);
    assert_eq!(blob.len(), at + 8 + 8, "the DPI is not the blob's last setting");
}
