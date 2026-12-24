// A change made to a file's text: What it is of is changed, and every other
// byte stays, comments and spacing and order.

use settings::doc::{self, Change, Step};
use settings::schema::{Control, File, TABLES};
use toml::Value;

mod common;
use common::{insert, remove, set, to, value};

const SHIPPED: &str = include_str!("../../../config.default.toml");

fn becomes(before: &str, change: Change, after: &str) {
    match doc::apply(before, &change) {
        Ok(made) => assert!(made == after, "{change:?} made of\n{before}\nthis\n{made}\nand not\n{after}"),
        Err(why) => panic!("{change:?}: {why}, of\n{before}"),
    }
}

#[test]
fn a_key_is_set_where_it_stands() {
    let bar = "[bar]\n# How high.\nheight = 40   # pixels\nfont = 'Noto Sans 9'\n";
    becomes(bar, set("bar.height", "32"), &bar.replace("40", "32"));
    becomes(bar, set("bar.font", "\"Inter 10\""), &bar.replace("'Noto Sans 9'", "\"Inter 10\""));
    // As dotted keys and in braces too.
    becomes("input.keyboard.repeat_delay = 200 # ms\n", set("input.keyboard.repeat_delay", "300"), "input.keyboard.repeat_delay = 300 # ms\n");
    becomes("[input]\nkeyboard = { repeat_delay = 200, layout = \"us\" }\n", set("input.keyboard.repeat_delay", "300"), "[input]\nkeyboard = { repeat_delay = 300, layout = \"us\" }\n");
    // An entry's, and one of a list on a line.
    becomes("[[keybind]]\nkey = \"a\"\n[[keybind]]\nkey = \"b\"\n", set("keybind.1.key", "\"c\""), "[[keybind]]\nkey = \"a\"\n[[keybind]]\nkey = \"c\"\n");
    becomes("keybind = [{ key = \"a\" }, { key = \"b\" }]\n", set("keybind.1.key", "\"c\""), "keybind = [{ key = \"a\" }, { key = \"c\" }]\n");
    becomes("[general]\ntags = [\"X\", \"Y\"]\n", set("general.tags.1", "\"Q\""), "[general]\ntags = [\"X\", \"Q\"]\n");
}

#[test]
fn a_key_the_table_lacks_goes_under_its_last() {
    becomes(
        "[bar]\n  height = 40 # pixels\n# fg = \"#888888\"\n\n[gnosis]\nplaces = true\n",
        set("bar.fg", "\"#ffffff\""),
        "[bar]\n  height = 40 # pixels\n  fg = \"#ffffff\"\n# fg = \"#888888\"\n\n[gnosis]\nplaces = true\n",
    );
    // Under a header that has none yet.
    becomes("[bar]\n\n[gnosis]\n", set("bar.height", "32"), "[bar]\nheight = 32\n\n[gnosis]\n");
    // A list over many lines ends where it ends.
    becomes("[general]\ntags = [\n  \"X\",\n]\n[bar]\n", set("general.title_bars", "true"), "[general]\ntags = [\n  \"X\",\n]\ntitle_bars = true\n[bar]\n");
    // Without a last newline.
    becomes("[bar]\nheight = 40", set("bar.fg", "\"#ffffff\""), "[bar]\nheight = 40\nfg = \"#ffffff\"\n");
    // Where its fellows are dotted, so is it.
    becomes("input.keyboard.layout = \"us\"\n", set("input.keyboard.variant", "\"dvorak\""), "input.keyboard.layout = \"us\"\ninput.keyboard.variant = \"dvorak\"\n");
    becomes("[input]\nkeyboard.layout = \"us\"\n", set("input.keyboard.variant", "\"dvorak\""), "[input]\nkeyboard.layout = \"us\"\nkeyboard.variant = \"dvorak\"\n");
    // Where they are in braces, there.
    becomes("[input]\nkeyboard = { layout = \"us\" } # US\n", set("input.keyboard.repeat_rate", "30"), "[input]\nkeyboard = { layout = \"us\", repeat_rate = 30 } # US\n");
    becomes("[input]\nkeyboard = {}\n", set("input.keyboard.repeat_rate", "30"), "[input]\nkeyboard = { repeat_rate = 30 }\n");
    becomes("[[keybind]]\nkey = \"a\"\n\n[[keybind]]\nkey = \"b\"\n", set("keybind.0.action", "\"lock\""), "[[keybind]]\nkey = \"a\"\naction = \"lock\"\n\n[[keybind]]\nkey = \"b\"\n");
}

#[test]
fn a_table_the_file_lacks_is_made() {
    becomes("", set("bar.height", "32"), "[bar]\nheight = 32\n");
    becomes("# Mine.\n[general]\ntags = [\"X\"]\n", set("bar.height", "32"), "# Mine.\n[general]\ntags = [\"X\"]\n\n[bar]\nheight = 32\n");
    becomes("[general]\ntags = [\"X\"]", set("bar.height", "32"), "[general]\ntags = [\"X\"]\n\n[bar]\nheight = 32\n");
    becomes("[general]\ntags = [\"X\"]\n\n", set("bar.height", "32"), "[general]\ntags = [\"X\"]\n\n[bar]\nheight = 32\n");
    // Beside those that share its first name.
    becomes(
        "[input.idle]\nlock_seconds = 300\n\n[gnosis]\nplaces = true\n",
        set("input.pointer.tap", "true"),
        "[input.idle]\nlock_seconds = 300\n\n[input.pointer]\ntap = true\n\n[gnosis]\nplaces = true\n",
    );
    becomes("input = { idle = { lock_seconds = 300 } }\n", set("input.pointer.tap", "true"), "input = { idle = { lock_seconds = 300 }, pointer = { tap = true } }\n");
}

#[test]
fn a_key_is_unset_with_its_line() {
    // What is said over it stays, for whoever sets it again.
    becomes("[bar]\n# How high.\nheight = 40 # pixels\nfg = \"#888888\"\n", remove("bar.height"), "[bar]\n# How high.\nfg = \"#888888\"\n");
    becomes("[bar]\nheight = 40", remove("bar.height"), "[bar]\n");
    becomes("[general]\ntags = [\n  \"X\",\n]\ntitle_bars = true\n", remove("general.tags"), "[general]\ntitle_bars = true\n");
    becomes("input.keyboard.layout = \"us\"\ninput.keyboard.repeat_rate = 30\n", remove("input.keyboard.layout"), "input.keyboard.repeat_rate = 30\n");
    let braces = "keyboard = { layout = \"us\", variant = \"\", repeat_rate = 30 }\n";
    for (gone, left) in [("layout", "{ variant = \"\", repeat_rate = 30 }"), ("variant", "{ layout = \"us\", repeat_rate = 30 }"), ("repeat_rate", "{ layout = \"us\", variant = \"\" }")] {
        let path = vec![Step::Key("input"), Step::Key("keyboard"), Step::Key(gone)];
        becomes(&format!("[input]\n{braces}"), Change::Remove(path), &format!("[input]\nkeyboard = {left}\n"));
    }
    let nothing = doc::apply("[bar]\nheight = 40\n", &remove("bar.fg"));
    assert_eq!(nothing, Err("what this would change is not in the file".into()));
}

const BINDS: &str = "\
# The binds.

# Terminal
[[keybind]]
key = \"a\"
action = \"lock\" # A

[[keybind]]
key = \"b\"

# Third,
# said over two lines.
[[keybind]]
key = \"c\"
# Under it.

[gnosis]
places = true
";

#[test]
fn an_entry_goes_in_and_out_with_what_is_said_of_it() {
    let new = "{ action = \"quit\", mods = [\"Super\"], key = \"n\" }";
    // Its keys in the order the window has them.
    let written = "[[keybind]]\nmods = [\"Super\"]\nkey = \"n\"\naction = \"quit\"\n";
    becomes("", insert("keybind", 0, new), written);
    becomes("[gnosis]\nplaces = true\n", insert("keybind", 0, new), &format!("[gnosis]\nplaces = true\n\n{written}"));
    becomes(BINDS, insert("keybind", 0, new), &BINDS.replace("# Terminal", &format!("{written}\n# Terminal")));
    becomes(BINDS, insert("keybind", 2, new), &BINDS.replace("# Third", &format!("{written}\n# Third")));
    becomes(BINDS, insert("keybind", 3, new), &BINDS.replace("# Under it.\n", &format!("# Under it.\n\n{written}")));

    becomes(BINDS, remove("keybind.0"), &BINDS.replace("# Terminal\n[[keybind]]\nkey = \"a\"\naction = \"lock\" # A\n\n", ""));
    becomes(BINDS, remove("keybind.1"), &BINDS.replace("[[keybind]]\nkey = \"b\"\n\n", ""));
    becomes(BINDS, remove("keybind.2"), &BINDS.replace("# Third,\n# said over two lines.\n[[keybind]]\nkey = \"c\"\n# Under it.\n\n", ""));
    // The last one goes with its list, and what is left before it is no
    // blank line.
    becomes("[bar]\nheight = 40\n\n[[keybind]]\nkey = \"a\"\n", remove("keybind.0"), "[bar]\nheight = 40\n");
    // One with a table of its own name before it goes after that.
    becomes("[startup]\ncommands = []\n\n[session]\nlocker = \"l\"\n", insert("startup.spawn", 0, "{ cmd = \"kitty\" }"), "[startup]\ncommands = []\n\n[[startup.spawn]]\ncmd = \"kitty\"\n\n[session]\nlocker = \"l\"\n");
}

#[test]
fn an_entry_moves_with_what_is_said_of_it() {
    let [a, b, c] = ["# Terminal\n[[keybind]]\nkey = \"a\"\naction = \"lock\" # A\n", "[[keybind]]\nkey = \"b\"\n", "# Third,\n# said over two lines.\n[[keybind]]\nkey = \"c\"\n# Under it.\n"];
    let laid = |order: [&str; 3]| format!("# The binds.\n\n{}\n[gnosis]\nplaces = true\n", order.map(|lines| format!("{lines}\n")).join("").trim_end_matches('\n').to_string() + "\n");
    assert_eq!(laid([a, b, c]), BINDS);
    for (from, place, order) in [
        ("keybind.0", 1, [b, a, c]),
        ("keybind.0", 2, [b, c, a]),
        ("keybind.1", 0, [b, a, c]),
        ("keybind.1", 2, [a, c, b]),
        ("keybind.2", 0, [c, a, b]),
        ("keybind.2", 1, [a, c, b]),
    ] {
        becomes(BINDS, to(from, place), &laid(order));
    }
    // The last of a text with no last newline.
    becomes("[[rule]]\nclass = \"a\"\n\n[[rule]]\nclass = \"b\"", to("rule.1", 0), "[[rule]]\nclass = \"b\"\n\n[[rule]]\nclass = \"a\"\n");
    becomes("[[rule]]\nclass = \"a\"\n\n[[rule]]\nclass = \"b\"", to("rule.0", 1), "[[rule]]\nclass = \"b\"\n\n[[rule]]\nclass = \"a\"\n");
}

#[test]
fn a_list_on_one_line_stays_on_one() {
    let tags = |list: &str| format!("[general]\ntags = {list} # Three\n");
    let three = tags("[\"X\", \"Y\", \"Z\"]");
    becomes(&three, insert("general.tags", 0, "\"A\""), &tags("[\"A\", \"X\", \"Y\", \"Z\"]"));
    becomes(&three, insert("general.tags", 3, "\"A\""), &tags("[\"X\", \"Y\", \"Z\", \"A\"]"));
    becomes(&three, remove("general.tags.0"), &tags("[\"Y\", \"Z\"]"));
    becomes(&three, remove("general.tags.2"), &tags("[\"X\", \"Y\"]"));
    becomes(&three, to("general.tags.0", 2), &tags("[\"Y\", \"Z\", \"X\"]"));
    becomes(&three, to("general.tags.2", 0), &tags("[\"Z\", \"X\", \"Y\"]"));
    becomes(&tags("[]"), insert("general.tags", 0, "\"A\""), &tags("[\"A\"]"));
    becomes(&tags("[\"A\"]"), remove("general.tags.0"), &tags("[]"));
    becomes(&tags("[ \"A\" ]"), insert("general.tags", 1, "\"B\""), &tags("[ \"A\", \"B\" ]"));
    becomes("", insert("general.tags", 0, "\"A\""), "[general]\ntags = [\"A\"]\n");
    // Entries in braces, and the last of them, which takes the list along.
    let spawn = "[startup]\nspawn = [{ cmd = \"kitty\" }, { cmd = \"mpv\", tag = \"X\" }]\n";
    becomes(spawn, insert("startup.spawn", 1, "{ cmd = \"top\" }"), &spawn.replace("}, {", "}, { cmd = \"top\" }, {"));
    becomes(spawn, remove("startup.spawn.1"), "[startup]\nspawn = [{ cmd = \"kitty\" }]\n");
    becomes("[startup]\nspawn = [{ cmd = \"kitty\" }]\n", remove("startup.spawn.0"), "[startup]\n");
}

const WORDS: &str = "\
[startup]
commands = [
    # First.
    \"one\", # And its own.
    \"two\",

    # The last,
    # over two lines.
    \"three\" # No comma after it.
    # Under them all.
]
";

#[test]
fn a_list_with_a_line_to_each_keeps_one_for_each() {
    becomes(WORDS, insert("startup.commands", 1, "\"new\""), &WORDS.replace("    \"two\",", "    \"new\",\n    \"two\","));
    becomes(WORDS, insert("startup.commands", 3, "\"new\""), &WORDS.replace("\"three\" # No comma after it.\n", "\"three\", # No comma after it.\n    \"new\"\n"));
    becomes(WORDS, remove("startup.commands.1"), &WORDS.replace("    \"two\",\n", ""));
    becomes(WORDS, remove("startup.commands.0"), "[startup]\ncommands = [\n    \"two\",\n\n    # The last,\n    # over two lines.\n    \"three\" # No comma after it.\n    # Under them all.\n]\n");
    becomes(
        WORDS,
        to("startup.commands.0", 1),
        "[startup]\ncommands = [\n    \"two\",\n    # First.\n    \"one\", # And its own.\n\n    # The last,\n    # over two lines.\n    \"three\" # No comma after it.\n    # Under them all.\n]\n",
    );
    // The comma after the last stays where there was one.
    let tags = "[general]\ntags = [\n  \"X\",\n  \"Y\",\n]\n";
    becomes(tags, insert("general.tags", 2, "\"Z\""), "[general]\ntags = [\n  \"X\",\n  \"Y\",\n  \"Z\",\n]\n");
    becomes(tags, remove("general.tags.1"), "[general]\ntags = [\n  \"X\",\n]\n");
    becomes(tags, to("general.tags.1", 0), "[general]\ntags = [\n  \"Y\",\n  \"X\",\n]\n");
}

#[test]
fn what_a_file_cannot_take_leaves_it_alone() {
    let refused = |text: &str, change: Change| assert!(doc::apply(text, &change).is_err(), "{change:?} was made of\n{text}");
    refused("[bar\n", set("bar.height", "32"));
    refused("bar = 3\n", set("bar.height", "32"));
    refused(BINDS, set("keybind.3.key", "\"d\""));
    refused(BINDS, insert("keybind", 4, "{ key = \"d\" }"));
    refused(BINDS, remove("keybind.3"));
    refused(BINDS, to("keybind.0", 3));
    refused("[general]\ntags = \"X\"\n", insert("general.tags", 0, "\"Y\""));
}

// Whether each line of `few` is in `many`, in its order.
fn within(few: &str, many: &str) -> bool {
    let mut many = many.lines();
    few.lines().all(|line| many.any(|other| other == line))
}

// Every key of the shipped file, and every entry: No line goes but the ones
// the change is of.
#[test]
fn the_shipped_file_keeps_every_line_a_change_is_not_of() {
    let made = |change: &Change, text: &str| doc::apply(text, change).unwrap_or_else(|why| panic!("{change:?}: {why}"));
    for table in TABLES.iter().filter(|table| table.file == File::Settings) {
        match table.control {
            Control::Keys(keys) => {
                for key in keys {
                    let path = [table.path(), vec![Step::Key(key.name)]].concat();
                    let to = match key.control {
                        Control::Toggle => Value::Boolean(true),
                        Control::Whole => Value::Integer(7),
                        Control::Number(..) => Value::Float(0.25),
                        Control::List(..) => Value::Array(vec!["one".into(), "two".into()]),
                        Control::Entries(_) => continue,
                        _ => Value::String("word".into()),
                    };
                    let had = doc::reach(&SHIPPED.parse().unwrap(), &path).is_some();
                    let set = made(&Change::Set(path.clone(), to), SHIPPED);
                    let gone = made(&Change::Remove(path.clone()), &set);
                    assert!(within(&gone, &set) && within(&gone, SHIPPED) || !had && within(SHIPPED, &gone), "{path:?}");
                    assert!(SHIPPED.lines().count() - gone.lines().count().min(SHIPPED.lines().count()) <= 1, "{path:?} took more than its line");
                    if !had {
                        assert!(within(SHIPPED, &set), "{path:?} took a line");
                    }
                }
            }
            Control::Entries(_) => {
                let list = table.path();
                let count = doc::reach(&SHIPPED.parse().unwrap(), &list).and_then(Value::as_array).map_or(0, Vec::len);
                let step = |at: usize| [list.clone(), vec![Step::At(at)]].concat();
                for at in 0..=count {
                    // One put in and taken out again leaves the file as it was.
                    let with = made(&Change::Insert(list.clone(), at, value("{ label = \"new\" }")), SHIPPED);
                    assert!(within(SHIPPED, &with), "{} put in at {at} took a line", table.name);
                    assert!(made(&Change::Remove(step(at)), &with) == SHIPPED, "{} put in at {at} and taken out is not as it was", table.name);
                }
                for at in 0..count {
                    assert!(within(&made(&Change::Remove(step(at)), SHIPPED), SHIPPED), "{} {at}, taken out", table.name);
                    // One moved and moved back as well.
                    for to in [0, at.saturating_sub(1), (at + 1).min(count - 1), count - 1] {
                        let moved = made(&Change::Move(step(at), to), SHIPPED);
                        assert!(made(&Change::Move(step(to), at), &moved) == SHIPPED, "{} {at} to {to} and back is not as it was", table.name);
                    }
                }
            }
            _ => {}
        }
    }
}
