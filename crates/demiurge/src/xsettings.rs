// The settings GTK and Qt apps read, from DEMIURGE's [font], [cursor] and
// [appearance]: X11 apps under XWayland through XSETTINGS, from the manager
// the X11 window manager keeps, which is given them here
// (demiurge_core::xsettings names them); Wayland GTK apps, which read
// GSettings rather than XSETTINGS, through org.gnome.desktop.interface's
// keys, written as the real screen's session starts.

use smithay::xwayland::xwm::settings::Value as Wire;

use demiurge_core::config::{Config, display_for};
use demiurge_core::xsettings::Value;

use crate::wm::Wm;

impl Wm {
    /// The font DPI X11 applications are handed, XSETTINGS' `Xft/DPI`: That
    /// of the first monitor lit whose `[[display]]` entry names one, 0 for
    /// none.
    pub fn xft_dpi(&self) -> u32 {
        self.monitors
            .iter()
            .filter_map(|m| display_for(&self.displays, &m.name))
            .map(|d| d.dpi)
            .find(|&dpi| dpi > 0)
            .unwrap_or(0)
    }

    /// XSETTINGS brought to what the config and the monitors lit ask for
    /// now: As XWayland comes up, as a config is applied, and as a monitor
    /// comes or goes. The manager is given the settings that changed and no
    /// others, so an application is told of a change only when there is
    /// one. It keeps every setting it was once given: One that is named no
    /// longer is given the value that hands it back to the toolkit, and one
    /// never named is not given at all.
    pub(crate) fn publish_xsettings(&mut self) {
        self.xsettings_dpi = self.xft_dpi();
        let Some(xwm) = self.xwm.as_mut() else {
            return;
        };
        let mut changed = Vec::new();
        for setting in self.xsettings_values.with_dpi(self.xsettings_dpi) {
            match self.xsettings_given.iter_mut().find(|(name, _)| *name == setting.name) {
                Some((_, held)) if *held == setting.value => continue,
                Some((_, held)) => *held = setting.value.clone(),
                None if !setting.named => continue,
                None => self.xsettings_given.push((setting.name, setting.value.clone())),
            }
            let value = match setting.value {
                Value::Int(value) => Wire::Integer(value),
                Value::Str(value) => Wire::String(value),
                Value::Color(value) => Wire::Color(value),
            };
            changed.push((setting.name.to_string(), value));
        }
        if changed.is_empty() {
            return;
        }
        // The manager writes the property and leaves it unsent: A question
        // asked of XWayland and waited on sends it.
        let sent = xwm
            .set_xsettings(changed.into_iter())
            .map_err(|e| e.to_string())
            .and_then(|()| xwm.get_randr_primary_output().map(drop).map_err(|e| e.to_string()));
        if let Err(e) = sent {
            tracing::warn!("XSETTINGS: {}", e);
        }
    }
}

/// The `gsettings set` commands carrying `cfg` to Wayland GTK apps, in
/// org.gnome.desktop.interface; a theme only where [appearance] names one.
pub fn gsettings_commands(cfg: &Config) -> Vec<String> {
    let mut keys = vec![
        ("font-name", cfg.font.default.clone()),
        ("cursor-theme", cfg.cursor.theme.clone()),
        ("cursor-size", cfg.cursor.size.to_string()),
    ];
    if !cfg.appearance.gtk_theme.is_empty() {
        keys.push(("gtk-theme", cfg.appearance.gtk_theme.clone()));
    }
    if !cfg.appearance.icon_theme.is_empty() {
        keys.push(("icon-theme", cfg.appearance.icon_theme.clone()));
    }
    keys.into_iter()
        .map(|(key, value)| format!("gsettings set org.gnome.desktop.interface {key} {}", quoted(&value)))
        .collect()
}

// `value` as one word to sh.
fn quoted(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}
