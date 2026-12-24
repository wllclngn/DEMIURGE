// The window over the three files, with no window: What each press and key
// does to a file, what is asked before it is done, and what is drawn.
// `DEMIURGE_RENDERS=DIR` keeps the windows drawn here as PNGs in DIR.

use std::fs;
use std::time::{Duration, Instant};

use demiurge_core::menu;
use demiurge_core::titlebar::Light;
use settings::back::Request;
use settings::doc::Change;
use settings::schema::File::{self, Abraxas, Cherrypie, Settings};
use settings::schema::{ACTIONS, Control, MODS, TABLES};
use settings::view::{Act, EDGE, Edge, HEIGHT, Mods, Part, View, WIDTH};

mod common;
use common::{Desk, at};

const UP: u32 = 0xff52;
const DOWN: u32 = 0xff54;
const LEFT: u32 = 0xff51;
const RIGHT: u32 = 0xff53;
const PAGE_DOWN: u32 = 0xff56;
const HOME: u32 = 0xff50;
const END: u32 = 0xff57;
const RETURN: u32 = 0xff0d;
const BACKSPACE: u32 = 0xff08;
const DELETE: u32 = 0xffff;
const TAB: u32 = 0xff09;
const ESCAPE: u32 = 0xff1b;
const F2: u32 = 0xffbf;
const F3: u32 = 0xffc0;
const F5: u32 = 0xffc2;
const MENU: u32 = 0xff67;
const SPACE: u32 = 0x20;

const PLAIN: Mods = Mods { ctrl: false, shift: false, alt: false };
const CTRL: Mods = Mods { ctrl: true, shift: false, alt: false };
const SHIFT: Mods = Mods { ctrl: false, shift: true, alt: false };
const ALT: Mods = Mods { ctrl: false, shift: false, alt: true };
const CTRL_SHIFT: Mods = Mods { ctrl: true, shift: true, alt: false };

const BINDS: &str = "\
[[keybind]]
mods = [\"Super\"]
key = \"a\"
action = \"lock\"

[[keybind]]
mods = [\"Super\"]
key = \"b\"
action = \"spawn\"
args = \"kitty\"

[[keybind]]
key = \"c\"
action = \"quit\"
";

struct Window {
    desk: Desk,
    view: View,
    now: Instant,
}

impl Window {
    fn of(texts: [Option<&str>; 3]) -> Self {
        let desk = Desk::of(texts);
        let mut view = View::new(&desk.shown.config).expect("the view");
        view.took(&desk.shown);
        Self { desk, view, now: Instant::now() }
    }

    // The window of a settings.toml, on one of its tables.
    fn on(table: &str, text: &str) -> Self {
        let mut window = Self::of([Some(text), None, None]);
        window.table(table);
        window
    }

    // What an act asks of the files done, as the window does it, and what it
    // asks of the window handed on.
    fn act(&mut self, act: Act) -> Act {
        match act {
            Act::Ask(request) => self.ask(request),
            Act::Then(request, then) => match (self.ask(request), self.act(*then)) {
                (told, Act::None) => told,
                (_, act) => act,
            },
            act => act,
        }
    }

    fn ask(&mut self, request: Request) -> Act {
        match request {
            Request::Change { file, change, seen } => self.desk.files.change(file, change, seen),
            Request::Reload => self.desk.files.reload(),
        }
        self.shown()
    }

    fn shown(&mut self) -> Act {
        self.desk.shown = self.desk.files.snapshot();
        match self.view.took(&self.desk.shown) {
            Act::None => Act::Dirty,
            act => act,
        }
    }

    fn elsewhere(&mut self, file: File, text: &str) {
        self.desk.elsewhere(file, text);
        self.view.took(&self.desk.shown);
    }

    // A press on the middle of a part, long after the last one.
    fn press(&mut self, part: Part) -> Act {
        self.now += Duration::from_secs(5);
        self.again(part, PLAIN)
    }

    // One right after the last.
    fn again(&mut self, part: Part, mods: Mods) -> Act {
        self.now += Duration::from_millis(100);
        let (x, y) = self.view.middle(part, &self.desk.shown).unwrap_or_else(|| panic!("no {part:?} to press"));
        let act = self.view.press(x, y, mods, self.now, &self.desk.shown);
        self.view.release();
        self.act(act)
    }

    fn right(&mut self, part: Part) -> Act {
        let (x, y) = self.view.middle(part, &self.desk.shown).unwrap_or_else(|| panic!("no {part:?} to press"));
        let act = self.view.context(x, y, &self.desk.shown);
        self.act(act)
    }

    fn key(&mut self, sym: u32) -> Act {
        self.held(sym, PLAIN)
    }

    fn held(&mut self, sym: u32, mods: Mods) -> Act {
        self.now += Duration::from_millis(100);
        let act = self.view.key(sym, "", mods, self.now, &self.desk.shown);
        self.act(act)
    }

    fn types(&mut self, text: &str) {
        for letter in text.chars() {
            self.now += Duration::from_millis(100);
            let act = self.view.key(letter as u32, &letter.to_string(), PLAIN, self.now, &self.desk.shown);
            self.act(act);
        }
    }

    fn table(&mut self, name: &str) {
        let nth = TABLES.iter().position(|table| table.name == name).unwrap_or_else(|| panic!("no table {name}"));
        self.press(Part::Table(nth));
    }

    fn names(&self) -> Vec<String> {
        self.view.rows(&self.desk.shown).into_iter().map(|row| row.name).collect()
    }

    fn nth(&self, name: &str) -> usize {
        self.names().iter().position(|row| row == name).unwrap_or_else(|| panic!("no {name} in {:?}", self.names()))
    }

    // What the row of a name is given, and whether the file says it.
    fn value(&self, name: &str) -> (String, bool) {
        let row = self.view.rows(&self.desk.shown).swap_remove(self.nth(name));
        (row.value, row.set)
    }

    fn press_value(&mut self, name: &str) -> Act {
        self.press(Part::Value(self.nth(name)))
    }

    // The name of the cursor's row.
    fn cursor(&self) -> String {
        self.names().swap_remove(self.view.cursor())
    }

    fn typing(&self) -> bool {
        self.view.middle(Part::Typed, &self.desk.shown).is_some()
    }

    fn wrong(&self) -> Option<String> {
        self.view.wrong(&self.desk.shown)
    }

    // The rows of the menu open: What each says, and whether it can be
    // picked.
    fn menu(&self) -> Vec<(String, bool)> {
        let row = |row: &menu::Row| match row {
            menu::Row::Item(item) => (item.label.clone(), !item.disabled),
            _ => (String::new(), false),
        };
        self.view.menu().expect("a menu open").rows().iter().map(row).collect()
    }

    // The menu's row of a label pressed.
    fn pick(&mut self, label: &str) -> Act {
        let nth = self.menu().iter().position(|(row, _)| row == label).unwrap_or_else(|| panic!("no {label} in {:?}", self.menu()));
        let menu = self.view.menu().unwrap();
        let y = (0..menu.height()).find(|&y| menu.item_at(20, y) == Some(nth)).unwrap_or_else(|| panic!("{label} cannot be picked"));
        let act = self.view.menu_press(20, y, &self.desk.shown);
        self.act(act)
    }

    fn text(&self) -> String {
        self.desk.text(Settings)
    }

    // The window drawn and kept, and the colour of a pixel of it.
    fn drawn(&self, name: &str) -> impl Fn(f64, f64) -> (u8, u8, u8) + use<> {
        let (w, h) = self.view.size();
        let mut surface = cairo::ImageSurface::create(cairo::Format::Rgb24, w.into(), h.into()).unwrap();
        self.view.draw(&cairo::Context::new(&surface).unwrap(), &self.desk.shown).expect("the window drawn");
        keep(&surface, name);
        let stride = surface.stride() as usize;
        let data = surface.data().unwrap().to_vec();
        move |x: f64, y: f64| {
            let at = y as usize * stride + x as usize * 4;
            (data[at + 2], data[at + 1], data[at])
        }
    }

    fn keep_drawn(&self, name: &str) {
        let _ = self.drawn(name);
    }

    fn keep_menu(&self, name: &str) {
        let hang = self.view.hung().expect("a menu open");
        let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, hang.size.0 + 2 * menu::MARGIN, hang.size.1 + 2 * menu::MARGIN).unwrap();
        self.view.draw_menu(&cairo::Context::new(&surface).unwrap()).expect("the menu drawn");
        keep(&surface, name);
    }
}

fn keep(surface: &cairo::ImageSurface, name: &str) {
    if let Some(dir) = std::env::var_os("DEMIURGE_RENDERS") {
        let path = std::path::Path::new(&dir).join(name);
        demiurge_core::torrentius::surface_to_png(surface, &path).expect("the render kept");
    }
}

fn set(text: &str) -> (String, bool) {
    (text.into(), true)
}

#[test]
fn every_table_is_in_the_side_and_every_key_in_its_list() {
    let mut window = Window::of([None; 3]);
    for table in TABLES {
        window.table(table.name);
        match table.control {
            Control::Keys(keys) => assert_eq!(window.names(), keys.iter().map(|key| key.name).collect::<Vec<_>>()),
            Control::Entries(entry) => assert_eq!(window.names().last(), Some(&format!("New {}", entry.item))),
            _ => unreachable!("{} is neither", table.name),
        }
        assert_eq!(window.wrong(), None);
        window.keep_drawn(&format!("settings-{}.png", table.name));
    }
}

#[test]
fn a_value_is_changed_where_it_is_pressed() {
    let mut window = Window::on("general", "[general]\ntitle_bars = false # none\n");
    assert_eq!(window.press_value("title_bars"), Act::Dirty);
    assert_eq!((window.value("title_bars"), window.text().as_str()), (set("true"), "[general]\ntitle_bars = true # none\n"));

    // A choice hangs its words under it, open on the one that holds.
    assert_eq!(window.press_value("default_layout"), Act::Menu);
    assert_eq!(window.menu(), ["floating", "tile", "monocle"].map(|word| (word.to_string(), true)));
    assert_eq!(window.view.menu().unwrap().selected, Some(0));
    window.keep_menu("settings-menu.png");
    window.pick("tile");
    assert_eq!(window.value("default_layout"), set("tile"));

    // A number is typed over, and so is a colour.
    window.press_value("master_ratio");
    assert!(window.typing());
    window.types("0.6");
    window.key(RETURN);
    assert_eq!((window.typing(), window.value("master_ratio")), (false, set("0.6")));
    window.table("bar");
    window.press_value("bg");
    window.types("204060");
    window.keep_drawn("settings-typed.png");
    window.key(RETURN);
    assert_eq!(window.value("bg"), set("#204060"));

    // The name beside a value is only chosen, and a second press on it does
    // what Return does.
    window.table("general");
    let nth = window.nth("title_bars");
    window.press(Part::Row(nth));
    assert_eq!((window.cursor().as_str(), window.value("title_bars")), ("title_bars", set("true")));
    window.again(Part::Row(nth), PLAIN);
    assert_eq!(window.value("title_bars"), set("false"));
    assert_eq!(window.desk.unsaved(Settings), None);
}

#[test]
fn the_keys_change_what_the_cursor_is_on() {
    let mut window = Window::on("general", "[general]\nmaster_ratio = 0.5\n");
    assert_eq!(window.cursor(), "tags");
    window.key(END);
    assert_eq!(window.cursor(), "alt_tab_preview");
    assert_eq!(window.key(DOWN), Act::None);
    window.key(UP);
    window.key(SPACE);
    assert_eq!(window.value("title_bars"), set("true"));
    window.key(RETURN);
    assert_eq!(window.value("title_bars"), set("false"));
    // There is nothing to type over a toggle.
    assert_eq!((window.key(F2), window.value("title_bars")), (Act::None, set("false")));
    // Unset, what stands there by itself is back.
    window.key(DELETE);
    assert_eq!((window.value("title_bars").1, window.text().as_str()), (false, "[general]\nmaster_ratio = 0.5\n"));
    assert_eq!(window.key(DELETE), Act::None);
    window.key(UP);
    window.key(F2);
    window.types("0.7");
    window.key(RETURN);
    assert_eq!(window.value("master_ratio"), set("0.7"));
    // What a name begins with is typed toward it.
    window.key(HOME);
    window.types("al");
    assert_eq!(window.cursor(), "alt_tab_preview");
    // The menu of a choice by its keys.
    window.now += Duration::from_secs(5);
    window.types("d");
    assert_eq!((window.cursor().as_str(), window.key(RETURN)), ("default_layout", Act::Menu));
    window.key(DOWN);
    window.key(DOWN);
    window.key(RETURN);
    assert_eq!(window.value("default_layout"), set("monocle"));
    window.key(RETURN);
    window.key(ESCAPE);
    assert!(window.view.menu().is_none());
    // The menu of one that is set takes it out as well.
    window.key(RETURN);
    window.pick("Unset");
    assert_eq!(window.value("default_layout"), ("floating".into(), false));
    window.key(RETURN);
    assert_eq!(window.menu().len(), 3);
    window.key(ESCAPE);
    assert_eq!(window.held('w' as u32, CTRL), Act::Close);
}

#[test]
fn what_is_typed_is_given_or_let_go() {
    let text = "[bar]\nheight = 40\n";
    let mut window = Window::on("bar", text);
    // What the key cannot be given is still typed, and told.
    window.press_value("height");
    window.types("tall");
    window.key(RETURN);
    assert_eq!((window.typing(), window.wrong().as_deref()), (true, Some("This takes a whole number, 0 or more.")));
    window.keep_drawn("settings-refused.png");
    // Another letter is another text.
    window.types("e");
    assert_eq!(window.wrong(), None);
    window.key(ESCAPE);
    assert_eq!((window.typing(), window.text().as_str()), (false, text));
    // The same text, or none where that is no value, changes nothing.
    let seq = window.desk.shown.seq;
    window.press_value("height");
    window.key(RETURN);
    assert_eq!((window.typing(), window.desk.shown.seq), (false, seq));
    window.press_value("height");
    window.key(BACKSPACE);
    window.key(RETURN);
    assert!(window.typing());
    window.key(ESCAPE);

    // A press elsewhere gives it, and does what it falls on.
    window.press_value("height");
    window.types("32");
    window.press_value("tag_focused_bg");
    assert_eq!((window.value("height"), window.cursor().as_str(), window.typing()), (set("32"), "tag_focused_bg", true));
    // No text at all unsets a key that has a word for that.
    window.types("#112233");
    window.key(RETURN);
    assert_eq!(window.value("tag_focused_bg"), set("#112233"));
    window.key(RETURN);
    window.key(DELETE);
    window.key(RETURN);
    assert_eq!((window.value("tag_focused_bg"), window.text().as_str()), ((String::new(), false), "[bar]\nheight = 32\n"));

    // A press in the field moves its caret, and one beside it with what
    // cannot be given leaves it open.
    window.press_value("height");
    window.press(Part::Typed);
    window.key(HOME);
    window.types("1");
    window.types("x");
    window.press(Part::Row(0));
    assert_eq!((window.typing(), window.wrong().is_some()), (true, true));
    window.key(BACKSPACE);
    window.key(TAB);
    window.key(RETURN);
    assert_eq!(window.value("height"), set("132"));
    // The clipboard's text is typed as well, on the one line.
    window.key(RETURN);
    assert_eq!(window.held('v' as u32, CTRL), Act::PasteText);
    window.view.pasted("24\n");
    assert_eq!(window.held('a' as u32, CTRL), Act::Dirty);
    assert_eq!(window.held('c' as u32, CTRL), Act::CopyText("24".into()));
    window.key(RETURN);
    assert_eq!(window.value("height"), set("24"));
}

#[test]
fn a_new_bind_is_made_key_by_key() {
    let mut window = Window::on("keybind", BINDS);
    assert_eq!(window.names(), ["Super+a", "Super+b", "c", "New bind"]);
    assert_eq!(window.value("Super+b"), set("spawn kitty"));
    // One press puts it in, and opens it on the first key it needs.
    window.press(Part::Row(3));
    assert_eq!((window.names(), window.cursor()), (["mods", "key", "action", "args"].map(String::from).to_vec(), "key".into()));
    assert_eq!(window.wrong().as_deref(), Some("Not saved: bind 4 needs its key"));
    window.keep_drawn("settings-bind-new.png");
    window.key(RETURN);
    window.types("Retrun");
    window.key(RETURN);
    assert_eq!(window.wrong().as_deref(), Some("This takes a key's name, which 'Retrun' is not."));
    window.held('a' as u32, CTRL);
    window.types("Return");
    window.key(RETURN);
    assert_eq!(window.wrong().as_deref(), Some("Not saved: bind 4 needs its action"));

    // The actions are more than a menu holds: A page of them, each with what
    // it does, and one press picks.
    window.press_value("action");
    assert_eq!(window.names(), ACTIONS.iter().map(|(name, _)| *name).collect::<Vec<_>>());
    window.types("sp");
    assert_eq!(window.cursor(), "spawn");
    window.keep_drawn("settings-actions.png");
    window.key(RETURN);
    assert_eq!((window.cursor().as_str(), window.value("action")), ("action", set("spawn")));
    assert_eq!(window.wrong().as_deref(), Some("Not saved: bind 4: spawn requires args"));
    window.press_value("args");
    window.types("kitty --hold");
    window.key(RETURN);
    assert_eq!(window.wrong(), None);

    // Its modifiers are turned one by one, and lie in the file in the order
    // they were.
    window.press_value("mods");
    assert_eq!(window.names(), MODS);
    window.press_value("Super");
    window.key(END);
    window.key(SPACE);
    assert_eq!((window.value("Super"), window.value("Alt"), window.value("Shift")), (set("true"), set("false"), set("true")));
    window.keep_drawn("settings-mods.png");
    window.key(BACKSPACE);
    assert_eq!((window.cursor().as_str(), window.value("mods")), ("mods", set("Super, Shift")));
    window.key(BACKSPACE);
    assert_eq!(window.names(), ["Super+a", "Super+b", "c", "Super+Shift+Return", "New bind"]);
    assert_eq!(window.text(), format!("{BINDS}\n[[keybind]]\nkey = \"Return\"\naction = \"spawn\"\nargs = \"kitty --hold\"\nmods = [\"Super\", \"Shift\"]\n"));
    window.keep_drawn("settings-binds.png");
}

#[test]
fn an_action_is_picked_by_one_press_from_wherever_its_page_was_opened() {
    let mut window = Window::on("keybind", BINDS);
    window.press(Part::Row(0));
    window.again(Part::Row(0), PLAIN);
    assert_eq!(window.names()[0], "mods");
    // The page opens on the action the bind has.
    window.press_value("action");
    assert_eq!(window.cursor(), "lock");
    let screenshot = window.nth("screenshot");
    window.press(Part::Row(screenshot));
    assert_eq!((window.cursor().as_str(), window.value("action")), ("action", set("screenshot")));
    // Back goes to the list, not to the page that was left.
    window.press(Part::Back);
    assert_eq!(window.names()[0], "Super+a");
}

#[test]
fn an_entry_is_taken_out_once_that_is_asked() {
    let mut window = Window::on("keybind", BINDS);
    window.press(Part::Row(1));
    window.key(DELETE);
    // Under the sheet there is nothing else to press but the lights.
    assert_eq!(window.view.middle(Part::Row(0), &window.desk.shown), None);
    assert!(window.view.middle(Part::Light(Light::Close), &window.desk.shown).is_some());
    window.keep_drawn("settings-remove.png");
    window.key(ESCAPE);
    assert_eq!(window.text(), BINDS);
    window.key(DELETE);
    window.press(Part::Answer(0));
    assert_eq!(window.text(), BINDS);
    window.key(DELETE);
    window.key(LEFT);
    window.key(RETURN);
    assert_eq!(window.text(), BINDS);
    window.key(DELETE);
    window.press(Part::Answer(1));
    assert_eq!((window.names(), window.cursor()), (["Super+a", "c", "New bind"].map(String::from).to_vec(), "c".into()));
    // The list's own row has nothing to take out.
    window.key(END);
    assert_eq!(window.key(DELETE), Act::None);
}

#[test]
fn an_entry_is_moved_and_the_cursor_with_it() {
    let mut window = Window::on("keybind", BINDS);
    window.held(DOWN, CTRL_SHIFT);
    window.held(DOWN, CTRL_SHIFT);
    assert_eq!((window.names()[..3].to_vec(), window.view.cursor()), (["Super+b", "c", "Super+a"].map(String::from).to_vec(), 2));
    // Past the last there is only the row that adds one.
    assert_eq!(window.held(DOWN, CTRL_SHIFT), Act::None);
    window.held(UP, CTRL_SHIFT);
    window.held(UP, CTRL_SHIFT);
    assert_eq!((window.text().as_str(), window.view.cursor(), window.held(UP, CTRL_SHIFT)), (BINDS, 0, Act::None));
    // One put in goes after the cursor's.
    window.held('n' as u32, CTRL_SHIFT);
    window.key(BACKSPACE);
    assert_eq!(window.names(), ["Super+a", "bind 2", "Super+b", "c", "New bind"]);
}

#[test]
fn a_list_of_words_is_typed_item_by_item() {
    let mut window = Window::on("general", "[general]\ntags = [\"X\", \"Y\"]\n");
    let tags = |window: &Window| window.text().lines().nth(1).unwrap().to_string();
    window.press_value("tags");
    assert_eq!(window.names(), ["X", "Y", "New tag"]);
    // One more, typed in a row of its own before the list has it.
    window.press(Part::Row(2));
    assert_eq!((window.names().len(), window.typing(), tags(&window)), (4, true, "tags = [\"X\", \"Y\"]".into()));
    window.types("Z");
    window.keep_drawn("settings-tag-new.png");
    window.key(RETURN);
    assert_eq!((window.names(), window.cursor(), tags(&window)), (["X", "Y", "Z", "New tag"].map(String::from).to_vec(), "Z".into(), "tags = [\"X\", \"Y\", \"Z\"]".into()));
    // Nothing typed is nothing put in, by Escape or by a press elsewhere.
    for leave in [ESCAPE, RETURN] {
        window.held('n' as u32, CTRL_SHIFT);
        assert_eq!((window.names().len(), window.typing()), (5, true));
        window.key(leave);
        assert_eq!((window.names().len(), window.typing()), (4, false));
    }
    // After the cursor's row.
    window.key(HOME);
    window.held('n' as u32, CTRL_SHIFT);
    window.types("W");
    window.press(Part::Row(0));
    assert_eq!(tags(&window), "tags = [\"X\", \"W\", \"Y\", \"Z\"]");
    // The right button elsewhere puts it in as well, and hangs no menu of a
    // row that has moved.
    window.held('n' as u32, CTRL_SHIFT);
    window.types("U");
    assert_eq!((window.right(Part::Row(3)), window.view.menu().is_none()), (Act::Dirty, true));
    assert_eq!(tags(&window), "tags = [\"X\", \"W\", \"U\", \"Y\", \"Z\"]");
    window.press(Part::Row(2));
    window.key(DELETE);
    // Typed over, moved, and taken out unasked, or by an empty text.
    window.press(Part::Row(1));
    window.key(F2);
    window.types("V");
    window.key(RETURN);
    window.held(UP, CTRL_SHIFT);
    assert_eq!((tags(&window), window.cursor()), ("tags = [\"V\", \"X\", \"Y\", \"Z\"]".into(), "V".into()));
    window.key(DELETE);
    window.key(RETURN);
    window.key(BACKSPACE);
    window.key(RETURN);
    assert_eq!(tags(&window), "tags = [\"Y\", \"Z\"]");
    // The last of them is one the program needs.
    window.key(DELETE);
    window.key(DELETE);
    assert_eq!(window.wrong().as_deref(), Some("Not saved: general.tags must not be empty"));
    assert_eq!(tags(&window), "tags = [\"Z\"]");
}

#[test]
fn a_list_of_a_few_words_hangs_them() {
    let mut window = Window::on("gnosis", "[gnosis]\ncolumns = [\"size\"]\n");
    window.press_value("columns");
    assert_eq!(window.press(Part::Row(1)), Act::Menu);
    assert_eq!(window.menu(), [("date".to_string(), true), ("type".to_string(), true), ("size".to_string(), false)]);
    window.pick("date");
    assert_eq!((window.names(), window.text().as_str()), (["size", "date", "New column"].map(String::from).to_vec(), "[gnosis]\ncolumns = [\"size\", \"date\"]\n"));
}

#[test]
fn the_search_finds_keys_and_entries_and_changes_them_where_they_are_found() {
    let mut window = Window::of([Some(BINDS), Some("[[rule]]\nclass = \"^mpv$\"\nposition = \"center\"\n"), None]);
    assert_eq!(window.held('f' as u32, CTRL), Act::Dirty);
    window.types("repeat");
    // First those with it in their name.
    assert_eq!(window.names()[..2], ["input.keyboard.repeat_delay", "input.keyboard.repeat_rate"].map(String::from));
    window.keep_drawn("settings-search.png");
    window.key(DOWN);
    window.key(DOWN);
    window.key(RETURN);
    window.types("30");
    window.key(RETURN);
    assert_eq!(window.value("input.keyboard.repeat_rate"), set("30"));
    assert!(window.text().ends_with("\n[input.keyboard]\nrepeat_rate = 30\n"), "{}", window.text());

    // Words apart are looked for apart, in a value and in what a key is for.
    window.press(Part::Search);
    window.held('a' as u32, CTRL);
    window.types("kitty super");
    assert_eq!(window.names(), ["keybind   Super+b"]);
    window.held('a' as u32, CTRL);
    window.types("MPV");
    assert_eq!(window.names(), ["rule   ^mpv$"]);
    // An entry found is opened, and Back is what was found from.
    window.key(RETURN);
    window.key(RETURN);
    assert_eq!((window.names()[0].as_str(), window.value("class")), ("class", set("^mpv$")));
    // A key no entry has yet is its table's.
    window.key(F3);
    window.types("dsr");
    assert_eq!(window.names(), ["display"]);
    window.key(RETURN);
    window.key(RETURN);
    assert_eq!(window.names(), ["New display"]);
    // Nothing found, and the search let go.
    window.key(F3);
    window.types("zzzz");
    assert!(window.names().is_empty());
    window.keep_drawn("settings-search-none.png");
    for sym in [DOWN, RETURN, DELETE, SPACE, F2, MENU] {
        window.key(RETURN);
        window.key(sym);
        assert!(window.names().is_empty());
        window.view.unmenu();
    }
    window.key(ESCAPE);
    assert_eq!(window.names(), ["New display"]);
}

#[test]
fn back_forward_and_up_go_where_the_list_was() {
    let mut window = Window::on("keybind", BINDS);
    assert_eq!((window.press(Part::Up), window.press(Part::Forward)), (Act::None, Act::None));
    window.key(DOWN);
    window.key(RETURN);
    window.press_value("mods");
    assert_eq!(window.names(), MODS);
    // Up is the place this one is in, on the row it is of.
    window.held(UP, ALT);
    assert_eq!(window.cursor(), "mods");
    window.press(Part::Up);
    assert_eq!(window.cursor(), "Super+b");
    window.held(LEFT, ALT);
    assert_eq!(window.cursor(), "mods");
    window.press(Part::Back);
    assert_eq!(window.names(), MODS);
    window.held(RIGHT, ALT);
    window.press(Part::Forward);
    assert_eq!((window.cursor().as_str(), window.press(Part::Forward)), ("Super+b", Act::None));
    // The crumbs: The file's first table, the table, the entry and its key.
    window.key(RETURN);
    window.press_value("mods");
    window.press(Part::Crumb(2));
    assert_eq!(window.names()[1], "key");
    window.press(Part::Crumb(1));
    assert_eq!(window.names()[0], "Super+a");
    window.press(Part::Crumb(0));
    assert_eq!(window.names()[0], "tags");
    // Backspace goes back until there is nowhere left.
    while window.key(BACKSPACE) != Act::None {}
    assert_eq!(window.names()[0], "tags");
}

#[test]
fn a_page_is_left_as_its_entry_goes() {
    let mut window = Window::on("keybind", BINDS);
    window.press(Part::Row(2));
    window.key(RETURN);
    window.press_value("key");
    assert!(window.typing());
    window.elsewhere(Settings, &BINDS[..BINDS.find("\n[[keybind]]\nkey").unwrap()]);
    assert_eq!((window.names(), window.typing()), (["Super+a", "Super+b", "New bind"].map(String::from).to_vec(), false));
    // What is typed meanwhile is not disturbed by another key's change.
    window.table("bar");
    window.press_value("height");
    window.types("3");
    window.elsewhere(Settings, &format!("[bar]\nfg = \"#ffffff\"\n\n{BINDS}"));
    window.types("2");
    window.key(RETURN);
    assert_eq!((window.value("height"), window.value("fg")), (set("32"), set("#ffffff")));
}

#[test]
fn the_side_is_walked_by_tab() {
    let mut window = Window::of([Some(BINDS), None, None]);
    window.key(TAB);
    window.key(DOWN);
    window.keep_drawn("settings-side.png");
    window.key(RETURN);
    assert_eq!(window.names()[0], "height");
    // The list's own keys wait for the list, and the window's do not.
    assert_eq!(window.key(DELETE), Act::None);
    window.key(END);
    window.key(RETURN);
    assert_eq!(window.names(), ["latitude", "longitude"]);
    window.key(BACKSPACE);
    assert_eq!(window.names()[0], "height");
    window.key(ESCAPE);
    window.key(DOWN);
    assert_eq!(window.cursor(), "font");
    // A press on the list takes the keys back too.
    window.key(TAB);
    window.press(Part::Row(0));
    window.key(DOWN);
    assert_eq!(window.cursor(), "font");
}

#[test]
fn the_window_closes_with_everything_given() {
    let mut window = Window::on("bar", "[bar]\nheight = 40\n");
    window.press_value("height");
    window.types("32");
    assert_eq!(window.press(Part::Light(Light::Close)), Act::Close);
    assert_eq!(window.text(), "[bar]\nheight = 32\n");
    // What cannot be given is let go.
    window.press_value("height");
    window.types("x");
    assert_eq!(window.press(Part::Light(Light::Close)), Act::Close);

    // With something not saved it is asked about first.
    window.table("keybind");
    window.press(Part::Row(0));
    assert_eq!(window.held('w' as u32, CTRL), Act::Dirty);
    window.keep_drawn("settings-close.png");
    window.key(ESCAPE);
    assert_eq!(window.wrong().as_deref(), Some("Not saved: bind 1 needs its key"));
    let act = window.view.close(&window.desk.shown);
    assert_eq!(act, Act::Dirty);
    assert_eq!(window.press(Part::Answer(1)), Act::Close);
    // Read again from the file, there is nothing to ask about.
    window.key(F5);
    assert_eq!((window.wrong(), window.held('w' as u32, CTRL)), (None, Act::Close));
}

#[test]
fn the_strip_is_the_windows_handle_while_the_lights_are_its_own() {
    let mut window = Window::of([None; 3]);
    assert_eq!(window.press(Part::Light(Light::Minimize)), Act::Minimize);
    assert_eq!(window.press(Part::Light(Light::Zoom)), Act::Zoom);
    assert_eq!(window.press(Part::Strip), Act::Move);
    assert_eq!(window.again(Part::Strip, PLAIN), Act::Zoom);
    assert_eq!(window.view.edge(-1.0, 300.0), Some(Edge::Left));
    assert_eq!(window.view.edge(WIDTH as f64 + EDGE + 1.0, 300.0), None);
    window.view.set_framed(true);
    assert_eq!(window.view.middle(Part::Light(Light::Close), &window.desk.shown), None);
    assert_eq!(window.press(Part::Strip), Act::None);
    window.view.set_focused(false);
    window.keep_drawn("settings-framed.png");
}

#[test]
fn a_small_window_scrolls_its_list_and_its_side() {
    let binds: String = (0..60).map(|nth| format!("[[keybind]]\nkey = \"F{}\"\naction = \"view_tag\"\nargs = \"{nth}\"\n\n", nth % 12 + 1)).collect();
    let mut window = Window::on("keybind", &binds);
    window.view.resize(600, 300);
    window.view.took(&window.desk.shown);
    let top = |window: &Window| (0..61).find(|&row| window.view.middle(Part::Row(row), &window.desk.shown).is_some()).unwrap();
    assert_eq!(top(&window), 0);
    // The cursor takes the list with it, and the wheel leaves the cursor.
    window.key(END);
    assert_eq!((window.view.cursor(), top(&window) > 40), (60, true));
    window.key(HOME);
    window.key(PAGE_DOWN);
    let page = window.view.cursor();
    assert!(page > 2 && page < 12, "a page is {page} rows");
    let (x, y) = window.view.middle(Part::Row(top(&window)), &window.desk.shown).unwrap();
    window.view.motion(x, y, &window.desk.shown);
    assert_eq!(window.view.wheel(9, &window.desk.shown), Act::Dirty);
    assert_eq!((window.view.cursor(), top(&window)), (page, 9));
    window.view.wheel(-90, &window.desk.shown);
    assert_eq!((top(&window), window.view.wheel(-3, &window.desk.shown)), (0, Act::None));
    window.keep_drawn("settings-small.png");

    // The scroller dragged to its end.
    let (x, y) = window.view.middle(Part::Scroller, &window.desk.shown).unwrap();
    window.view.press(x, y, PLAIN, window.now, &window.desk.shown);
    assert_eq!(window.view.motion(x, 1000.0, &window.desk.shown), Act::Dirty);
    assert!(top(&window) > 40);
    window.view.release();
    assert_eq!(window.view.motion(x, 0.0, &window.desk.shown), Act::None);

    // The side: Its last table is under its end until it is scrolled to, by
    // the wheel over it or by the keys.
    let last = Part::Table(TABLES.len() - 1);
    assert_eq!(window.view.middle(last, &window.desk.shown), None);
    window.view.motion(20.0, 200.0, &window.desk.shown);
    assert_eq!(window.view.wheel(90, &window.desk.shown), Act::Dirty);
    assert!(window.view.middle(last, &window.desk.shown).is_some());
    window.view.wheel(-90, &window.desk.shown);
    window.key(TAB);
    window.key(END);
    assert!(window.view.middle(last, &window.desk.shown).is_some());
    window.keep_drawn("settings-small-side.png");
    window.key(HOME);
    assert!(window.view.middle(Part::Table(0), &window.desk.shown).is_some());
}

#[test]
fn the_right_button_hangs_the_menu_of_what_it_falls_on() {
    let mut window = Window::on("keybind", BINDS);
    assert_eq!(window.right(Part::Row(0)), Act::Menu);
    let rows = |rows: &[(&str, bool)]| rows.iter().map(|(label, can)| (label.to_string(), *can)).collect::<Vec<_>>();
    assert_eq!(window.menu(), rows(&[("Open", true), ("", false), ("Move Up", false), ("Move Down", true), ("", false), ("New bind", true), ("Remove", true)]));
    window.keep_menu("settings-context.png");
    window.pick("Move Down");
    assert_eq!((window.names()[1].as_str(), window.view.cursor()), ("Super+a", 1));
    window.right(Part::Row(1));
    window.pick("Remove");
    window.press(Part::Answer(1));
    assert_eq!(window.names(), ["Super+b", "c", "New bind"]);
    // Below the rows it is the list's.
    window.right(Part::List);
    assert_eq!(window.menu(), rows(&[("New bind", true), ("Refresh", true)]));
    window.pick("New bind");
    assert_eq!(window.wrong().as_deref(), Some("Not saved: bind 3 needs its key"));

    window.table("general");
    window.right(Part::Row(3));
    assert_eq!(window.menu(), rows(&[("Turn On", true), ("", false), ("Unset", false)]));
    window.pick("Turn On");
    assert_eq!(window.value("title_bars"), set("true"));
    window.key(MENU);
    window.pick("Unset");
    assert_eq!(window.value("title_bars"), ("false".into(), false));
    // It gives what is typed first.
    window.press_value("master_ratio");
    window.types("0.4");
    assert_eq!(window.right(Part::Row(0)), Act::Menu);
    assert_eq!(window.value("master_ratio"), set("0.4"));
    window.view.unmenu();
    // There is none for what is no row.
    assert_eq!(window.right(Part::Table(1)), Act::None);

    // What it does is to the list it was hung over.
    window.elsewhere(Settings, "[general]\ntags = [\"X\", \"Y\"]\n");
    window.press_value("tags");
    window.right(Part::Row(0));
    let turned = "[general]\ntags = [\"Y\", \"X\"]\n";
    window.elsewhere(Settings, turned);
    window.pick("Remove");
    assert_eq!((window.wrong().as_deref(), window.text().as_str()), (Some("settings.toml was changed elsewhere just now, so nothing was done"), turned));
}

#[test]
fn an_items_word_and_a_choices_are_turned_by_their_menus_too() {
    let mut window = Window::on("keybind", BINDS);
    window.key(RETURN);
    window.press_value("mods");
    window.right(Part::Row(2));
    window.pick("Put In");
    assert_eq!(window.value("Alt"), set("true"));
    window.right(Part::Row(0));
    window.pick("Take Out");
    window.key(BACKSPACE);
    assert_eq!(window.value("mods"), set("Alt"));
    window.press_value("action");
    let quit = window.nth("quit");
    window.key(END);
    window.key(HOME);
    while window.view.cursor() < quit {
        window.key(DOWN);
    }
    window.key(MENU);
    window.pick("Choose");
    assert_eq!(window.value("action"), set("quit"));
}

#[test]
fn each_file_is_changed_by_its_own_tables() {
    let mut window = Window::of([None; 3]);
    window.table("rule");
    window.press(Part::Row(0));
    // A rule needs any one matcher, and opens on the first of them.
    assert_eq!(window.cursor(), "class");
    window.key(RETURN);
    window.types("^mpv$");
    window.key(RETURN);
    window.press_value("position");
    window.types("center");
    window.key(RETURN);
    window.press_value("size");
    window.types("60%, 70%");
    window.key(RETURN);
    window.press_value("monitor");
    window.types("1");
    window.key(RETURN);
    window.press_value("focus");
    assert_eq!(window.desk.text(Cherrypie), "[[rule]]\nclass = \"^mpv$\"\nposition = \"center\"\nsize = [\"60%\", \"70%\"]\nmonitor = 1\nfocus = true\n");
    window.keep_drawn("settings-rule-page.png");
    window.press(Part::Up);
    assert_eq!(window.value("^mpv$"), set("position center   size 60%, 70%   monitor 1   focus true"));

    window.table("location");
    window.press_value("latitude");
    window.types("10.5");
    window.key(RETURN);
    assert_eq!(window.wrong().as_deref(), Some("Not saved: location needs its longitude"));
    window.press_value("longitude");
    window.types("-181");
    window.key(RETURN);
    assert_eq!(window.wrong().as_deref(), Some("This takes a number from -180.0 to 180.0."));
    window.held('a' as u32, CTRL);
    window.types("-20");
    window.key(RETURN);
    assert_eq!(window.desk.text(Abraxas), "[location]\nlatitude = 10.5\nlongitude = -20.0\n");
    // DEMIURGE's own is not made for it.
    assert!(!window.desk.path(Settings).exists());
}

#[test]
fn what_a_file_says_is_drawn_bright_and_its_colours_as_they_are() {
    let mut window = Window::on("appearance", "[appearance]\naccent = \"#208040\"\n\n[general]\ntitle_bars = true\n");
    let shown = &window.desk.shown;
    let (x, y) = window.view.middle(Part::Value(1), shown).unwrap();
    let (_, first) = window.view.middle(Part::Value(0), shown).unwrap();
    // The window is in the file's own accent: Its bar under the cursor, and
    // the swatch of the accent on it.
    let pixel = window.drawn("settings-accent.png");
    assert_eq!(pixel(x + 1.0, first), (0x20, 0x80, 0x40));
    let (row_x, _) = window.view.middle(Part::Row(0), shown).unwrap();
    assert_eq!(pixel(row_x, first - 9.0), (0x20, 0x80, 0x40));
    assert_ne!(pixel(row_x, y - 9.0), (0x20, 0x80, 0x40));

    // A toggle that is on is in it too.
    window.table("general");
    window.key(HOME);
    let nth = window.nth("title_bars");
    let (x, y) = window.view.middle(Part::Value(nth), &window.desk.shown).unwrap();
    let pixel = window.drawn("settings-toggles.png");
    assert_eq!(pixel(x + 1.0, y), (0x20, 0x80, 0x40));
    let off = window.nth("alt_tab_preview");
    window.press_value("alt_tab_preview");
    window.key(HOME);
    let (x, y) = window.view.middle(Part::Value(off), &window.desk.shown).unwrap();
    assert_ne!(window.drawn("settings-toggles-off.png")(x + 1.0, y), (0x20, 0x80, 0x40));

    // Another accent saved elsewhere is the window's as it is told of it.
    window.elsewhere(Settings, "[appearance]\naccent = \"#802040\"\n");
    window.view.configure(&window.desk.shown.config).unwrap();
    window.table("appearance");
    let (x, y) = window.view.middle(Part::Value(0), &window.desk.shown).unwrap();
    assert_eq!(window.drawn("settings-accent-other.png")(x + 1.0, y), (0x80, 0x20, 0x40));
}

// The shipped accent is dark, on a ground that is: What is wrong is told in
// one that can be read there.
#[test]
fn what_is_wrong_can_be_read_in_the_shipped_colours() {
    let mut window = Window::of([Some(include_str!("../../../config.default.toml")), None, None]);
    window.table("keybind");
    window.keep_drawn("settings-shipped-binds.png");
    window.key(END);
    window.key(RETURN);
    window.key(END);
    let pixel = window.drawn("settings-shipped-wrong.png");
    assert!(window.wrong().is_some());
    let light = |(r, g, b): (u8, u8, u8)| {
        let part = |c: u8| (f64::from(c) / 255.0).powf(2.2);
        0.2126 * part(r) + 0.7152 * part(g) + 0.0722 * part(b)
    };
    // The last line of the window, from where the list is.
    let line = |x: u16| (HEIGHT - 22..HEIGHT - 6).map(move |y| (x, y));
    let brightest = (200..500).flat_map(line).map(|(x, y)| light(pixel(x.into(), y.into()))).fold(0.0, f64::max);
    let ground = light(pixel(f64::from(WIDTH) - 20.0, f64::from(HEIGHT) - 12.0));
    let contrast = (brightest + 0.05) / (ground + 0.05);
    assert!(contrast > 4.0, "what is wrong is told at {contrast:.1} to 1");
}

#[test]
fn a_change_counts_by_what_was_shown() {
    let mut window = Window::on("keybind", BINDS);
    // Saved elsewhere before the window is told of it: What is asked of an
    // entry then may be of another one, and is not done.
    fs::write(window.desk.path(Settings), &BINDS[BINDS.find("\n[[keybind]]").unwrap() + 1..]).unwrap();
    let text = window.text();
    window.held(DOWN, CTRL_SHIFT);
    assert_eq!((window.text(), window.wrong().as_deref()), (text, Some("settings.toml was changed elsewhere just now, so nothing was done")));
    assert_eq!(window.names(), ["Super+b", "c", "New bind"]);
}

#[test]
fn a_press_with_shift_selects_in_the_field() {
    let mut window = Window::on("font", "[font]\ndefault = \"Noto Sans 9\"\n");
    window.press_value("default");
    // A second press in the field selects all of it, and Shift from where
    // the caret was.
    window.press(Part::Typed);
    window.again(Part::Typed, PLAIN);
    assert_eq!(window.held('c' as u32, CTRL), Act::CopyText("Noto Sans 9".into()));
    window.key(HOME);
    window.press(Part::Typed);
    window.key(HOME);
    window.now += Duration::from_secs(5);
    window.again(Part::Typed, SHIFT);
    assert_eq!(window.held('x' as u32, CTRL), Act::CopyText("Noto Sans 9".into()));
    window.types("Inter 10");
    window.key(RETURN);
    assert_eq!(window.value("default"), set("Inter 10"));
    assert_eq!(window.view.size(), (WIDTH, HEIGHT));
    // An act that is asked names the file, the change and what was seen.
    window.key(DELETE);
    let seen = window.desk.shown.seq;
    let act = window.view.key(DELETE, "", PLAIN, window.now, &window.desk.shown);
    assert_eq!(act, Act::None);
    window.press_value("default");
    window.types("Inter 9");
    let act = window.view.key(RETURN, "\r", PLAIN, window.now, &window.desk.shown);
    assert_eq!(act, Act::Ask(Request::Change { file: Settings, change: Change::Set(at("font.default"), "Inter 9".into()), seen }));
}
