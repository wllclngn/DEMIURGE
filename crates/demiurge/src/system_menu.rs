// The system menu, hung from the bar's logo by a click on it or by the
// system_menu action: The rows [[system_menu]] lists, and where it lists
// none the menu DEMIURGE ships, what macOS keeps under its apple. A row
// runs its action as a key bound to it would. One marked `confirm` asks
// first, the menu swapped for the row and Cancel. A row shows the keys
// bound to its action, and force_quit's names the window it would kill
// and is dim with none.

use demiurge_core::Action;
use demiurge_core::config::{Config, Keybind, MenuRow};
use demiurge_core::keys::parse_action;
use demiurge_core::menu::{Item, Row};

use crate::menu::Kind;
use crate::session::name_of;
use crate::wm::Wm;

// The id of Cancel in the menu that asks; any other row's is its entry's
// place among the entries.
const CANCEL: u64 = u64::MAX;

/// A row of the system menu as it runs.
pub struct Entry {
    label: String,
    // None: A line between groups.
    action: Option<Action>,
    confirm: bool,
    // The keys bound to the same action, as the row shows them.
    keys: Option<String>,
}

/// The system menu's entries from the config's rows. A row whose action
/// does not parse is said and left out, as a keybind's is.
pub fn entries(cfg: &Config) -> Vec<Entry> {
    cfg.system_menu_rows()
        .iter()
        .enumerate()
        .filter_map(|(i, row)| {
            if row.separator {
                return Some(Entry { label: String::new(), action: None, confirm: false, keys: None });
            }
            match parse_action(&row.action, &row.args, i) {
                Ok(action) => Some(Entry { label: row.label.clone(), action: Some(action), confirm: row.confirm, keys: bound_keys(cfg, row) }),
                Err(e) => {
                    tracing::warn!("system_menu: {}", e);
                    None
                }
            }
        })
        .collect()
}

// The keys of the first bind that does what `row` does, as the row shows
// them: "Super+Escape". The lock's row takes a bind that spawns the locker
// too.
fn bound_keys(cfg: &Config, row: &MenuRow) -> Option<String> {
    let same = |bind: &&Keybind| {
        (bind.action == row.action && bind.args == row.args)
            || (row.action == "lock"
                && bind.action == "spawn"
                && bind.args.as_deref().is_some_and(|cmd| crate::lock::is_locker(cmd, &cfg.session.locker)))
    };
    let bind = cfg.keybinds.iter().find(same)?;
    Some(bind.mods.iter().chain(std::iter::once(&bind.key)).map(String::as_str).collect::<Vec<_>>().join("+"))
}

impl Wm {
    /// Open the system menu under the logo on `monitor`'s bar: From its key
    /// with the first row chosen, from a click with none.
    pub fn open_system_menu(&mut self, monitor: usize, from_key: bool) {
        if self.menu.is_some() || self.locked() {
            return;
        }
        let window = self.focused_toplevel().map(name_of);
        let rows = self
            .system_menu
            .iter()
            .enumerate()
            .map(|(i, entry)| {
                let item = |label: String, disabled| Row::Item(Item { id: i as u64, label, disabled, keys: entry.keys.clone(), ..Default::default() });
                match (&entry.action, &window) {
                    (None, _) => Row::Separator,
                    (Some(Action::ForceQuit), None) => item(entry.label.clone(), true),
                    (Some(Action::ForceQuit), Some(name)) if !name.is_empty() => item(format!("{} {}", entry.label, name), false),
                    (Some(_), _) => item(entry.label.clone(), false),
                }
            })
            .collect();
        self.open_menu(Kind::System, monitor, self.logo_x(), rows, from_key);
    }

    // Where the system menu hangs along a bar: The logo's cell's left edge.
    fn logo_x(&self) -> i32 {
        self.cells.logo.map_or(0, |cell| cell.0)
    }

    // A row of the system menu picked. One that asks first swaps the menu
    // for itself and Cancel, the row chosen when a key picked it and
    // neither when the pointer did, so a second click where the first one
    // fell runs nothing. Any other closes the menu and runs.
    pub(crate) fn pick_command(&mut self, kind: Kind, id: u64, by_key: bool) {
        let monitor = self.menu.as_ref().map_or(self.focused_monitor, |open| open.monitor);
        let picked = self.system_menu.get(id as usize).and_then(|entry| Some((entry.action.clone()?, entry.confirm, entry.label.clone())));
        match picked {
            Some((_, true, label)) if kind == Kind::System => {
                let asked = label.trim_end_matches('…').trim_end_matches('.').trim_end().to_string();
                let rows = [(id, asked), (CANCEL, "Cancel".to_string())]
                    .into_iter()
                    .map(|(id, label)| Row::Item(Item { id, label, ..Default::default() }))
                    .collect();
                self.open_menu(Kind::Asking, monitor, self.logo_x(), rows, by_key);
            }
            Some((action, ..)) => {
                self.close_menu();
                tracing::info!(?action, "the system menu");
                self.handle_action(&action);
            }
            // Cancel.
            None => self.close_menu(),
        }
    }
}
