// The settings XSETTINGS carries: What the config names, the two themes it
// may leave unnamed and what is given for them then, and the font DPI.

use demiurge_core::config::Config;
use demiurge_core::xsettings::{Setting, Settings, Value};

fn named(settings: &[Setting]) -> Vec<&'static str> {
    settings.iter().filter(|setting| setting.named).map(|setting| setting.name).collect()
}

fn value<'a>(settings: &'a [Setting], name: &str) -> &'a Value {
    &settings.iter().find(|setting| setting.name == name).unwrap_or_else(|| panic!("no {name}")).value
}

// The defaults name the font, the cursor's theme and size and the accent,
// and no theme: Each theme is there unnamed, as GTK's own.
#[test]
fn the_configs_settings_are_named() {
    let cfg = Config::default();
    let settings = Settings::of(&cfg).with_dpi(0);
    assert_eq!(named(&settings), ["Gtk/FontName", "Gtk/CursorThemeName", "Gtk/CursorThemeSize", "DEMIURGE/Accent"]);
    assert_eq!(value(&settings, "Gtk/FontName"), &Value::Str(cfg.font.default.clone()));
    assert_eq!(value(&settings, "Gtk/CursorThemeName"), &Value::Str(cfg.cursor.theme.clone()));
    assert_eq!(value(&settings, "Gtk/CursorThemeSize"), &Value::Int(cfg.cursor.size as i32));
    for name in ["Net/ThemeName", "Net/IconThemeName"] {
        assert_eq!(value(&settings, name), &Value::Str("Adwaita".into()), "{name}");
    }

    // The accent is its red, green and blue of 65535, opaque.
    let mut cfg = Config::default();
    cfg.appearance.accent = "#ff8000".into();
    assert_eq!(value(&Settings::of(&cfg).with_dpi(0), "DEMIURGE/Accent"), &Value::Color([65535, 32896, 0, 65535]));
}

// A theme [appearance] names is named, in the config's words.
#[test]
fn a_theme_is_named_where_the_config_names_it() {
    let mut cfg = Config::default();
    cfg.appearance.gtk_theme = "Adwaita-dark".into();
    cfg.appearance.icon_theme = "Papirus-Dark".into();
    let settings = Settings::of(&cfg).with_dpi(0);
    assert_eq!(
        named(&settings),
        ["Gtk/FontName", "Gtk/CursorThemeName", "Gtk/CursorThemeSize", "Net/ThemeName", "Net/IconThemeName", "DEMIURGE/Accent"]
    );
    assert_eq!(value(&settings, "Net/ThemeName"), &Value::Str("Adwaita-dark".into()));
    assert_eq!(value(&settings, "Net/IconThemeName"), &Value::Str("Papirus-Dark".into()));
}

// The font DPI is the monitors' to say: `Xft/DPI`, in the 1024ths of a dot
// per inch Xft counts it in, named where a monitor names one. With none it
// is -1 and unnamed, the last setting either way.
#[test]
fn the_font_dpi_is_named_where_a_monitor_names_one() {
    let settings = Settings::of(&Config::default());
    let with = settings.with_dpi(138);
    assert_eq!(with.last(), Some(&Setting { name: "Xft/DPI", value: Value::Int(138 * 1024), named: true }));
    let without = settings.with_dpi(0);
    assert_eq!(without.last(), Some(&Setting { name: "Xft/DPI", value: Value::Int(-1), named: false }));
    assert_eq!(with.len(), without.len());
}
