// XSETTINGS: The settings DEMIURGE hands the X11 applications under
// XWayland, GTK's and Qt's, from [font], [cursor] and [appearance] and the
// font DPI the monitors name. The compositor gives them to the XSETTINGS
// manager its X11 window manager keeps, which writes the property the
// applications read.
//
// Protocol: https://specifications.freedesktop.org/xsettings-spec/0.5/

use crate::config::Config;

/// A setting's value: An integer, a string, or a color as its red, green,
/// blue and alpha.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Int(i32),
    Str(String),
    Color([u16; 4]),
}

/// One setting under its XSETTINGS name. `named` is false where neither the
/// config nor a monitor names one: `value` is then what hands the choice
/// back to the toolkit, for a manager that was given the name before and
/// cannot take a setting away.
#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    pub name: &'static str,
    pub value: Value,
    pub named: bool,
}

// GTK's own theme and icon theme, which it falls to where none is named.
const GTK_DEFAULT: &str = "Adwaita";

/// The settings the config names, kept to be given again as the font DPI
/// changes: That one is the monitors' to say, not the config's alone.
pub struct Settings(Vec<Setting>);

impl Settings {
    /// The font and the cursor's theme and size, always; the GTK theme and
    /// the icon theme, named where [appearance] names them; and the accent,
    /// a color for whichever theme or application reads it.
    pub fn of(cfg: &Config) -> Self {
        let text = |name, value: &str| Setting { name, value: Value::Str(value.to_string()), named: true };
        let theme = |name, value: &str| Setting {
            name,
            value: Value::Str(if value.is_empty() { GTK_DEFAULT } else { value }.to_string()),
            named: !value.is_empty(),
        };
        let (r, g, b) = crate::torrentius::parse_hex(&cfg.appearance.accent);
        let part = |c: f64| (c * 65535.0).round() as u16;
        Self(vec![
            text("Gtk/FontName", &cfg.font.default),
            text("Gtk/CursorThemeName", &cfg.cursor.theme),
            Setting { name: "Gtk/CursorThemeSize", value: Value::Int(cfg.cursor.size as i32), named: true },
            theme("Net/ThemeName", &cfg.appearance.gtk_theme),
            theme("Net/IconThemeName", &cfg.appearance.icon_theme),
            Setting { name: "DEMIURGE/Accent", value: Value::Color([part(r), part(g), part(b), 65535]), named: true },
        ])
    }

    /// These settings and `Xft/DPI`, which Xft counts in 1024ths of a dot
    /// per inch: `dpi` where a monitor names one, and where none does, as 0
    /// says, -1, which a toolkit takes for no setting.
    pub fn with_dpi(&self, dpi: u32) -> Vec<Setting> {
        let value = if dpi > 0 { dpi.saturating_mul(1024).min(i32::MAX as u32) as i32 } else { -1 };
        let mut settings = self.0.clone();
        settings.push(Setting { name: "Xft/DPI", value: Value::Int(value), named: dpi > 0 });
        settings
    }
}
