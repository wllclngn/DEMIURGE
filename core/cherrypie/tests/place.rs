// Where a rule puts a window: The monitor it names, and the place and size
// it gives on the part of that monitor windows have.

use cherrypie::config;
use cherrypie::place::{self, MonitorGeometry};
use cherrypie::rules::{self, CompiledRule};

// What a rule of these lines compiles to.
fn rule(lines: &str) -> CompiledRule {
    rules::compile(&config::parse(&format!("[[rule]]\nclass = 'x'\n{lines}")).unwrap()).unwrap().remove(0)
}

fn monitor(name: &str, x: i32, y: i32, width: u32, height: u32) -> MonitorGeometry {
    MonitorGeometry { name: name.into(), x, y, width, height }
}

// Where a rule of these lines puts a window that lies 400 by 200 at (7, 9):
// The work area is a second monitor's, right of the first and under a bar.
fn put(lines: &str) -> Option<(i32, i32, u32, u32)> {
    place::geometry(&rule(lines), &monitor("DP-2", 1920, 24, 1280, 696), (7, 9, 400, 200))
}

#[test]
fn a_named_place_is_on_the_monitors_work_area() {
    for (name, x, y) in [
        ("center", 2360, 272),
        ("top-left", 1920, 24),
        ("top-right", 2800, 24),
        ("bottom-left", 1920, 520),
        ("bottom-right", 2800, 520),
        ("left", 1920, 272),
        ("right", 2800, 272),
        ("top", 2360, 24),
        ("bottom", 2360, 520),
    ] {
        assert_eq!(put(&format!("position = '{name}'")), Some((x, y, 400, 200)), "{name}");
    }
}

// Percentages and numbers in quotes are of the work area, plain numbers a
// point of the whole layout. A window keeps the place or the size its rule
// does not give, is a pixel wide and high at least, and is placed by the
// size it is given.
#[test]
fn numbers_place_and_size_a_window() {
    for (lines, wanted) in [
        ("position = [10, 20]", Some((10, 20, 400, 200))),
        ("position = ['10', '20']", Some((1930, 44, 400, 200))),
        ("position = ['25%', '50%']", Some((2240, 372, 400, 200))),
        ("size = [800, 600]", Some((7, 9, 800, 600))),
        ("size = ['800', '50%']", Some((7, 9, 800, 348))),
        ("size = ['0', '0%']", Some((7, 9, 1, 1))),
        ("size = ['50%', '50%']\nposition = 'bottom-right'", Some((2560, 372, 640, 348))),
        ("focus = true", None),
    ] {
        assert_eq!(put(lines), wanted, "{lines}");
    }
}

#[test]
fn a_rule_names_its_monitor_by_index_or_by_output() {
    let monitors = [monitor("DP-1", 0, 0, 1920, 1080), monitor("DP-2", 1920, 0, 1280, 720)];
    for (lines, wanted) in [
        ("monitor = 0", Some("DP-1")),
        ("monitor = 1", Some("DP-2")),
        ("monitor = 2", None),
        ("monitor = 'DP-2'", Some("DP-2")),
        ("monitor = 'HDMI-A-1'", None),
        ("focus = true", None),
    ] {
        assert_eq!(place::named_monitor(&rule(lines), &monitors).map(|m| m.name.as_str()), wanted, "{lines}");
    }
}

#[test]
fn a_monitor_holds_its_own_pixels_and_none_beside_them() {
    let area = monitor("DP-2", 1920, 24, 1280, 696);
    for (x, y, held) in [
        (1920, 24, true),
        (3199, 719, true),
        (1919, 24, false),
        (1920, 23, false),
        (3200, 719, false),
        (3199, 720, false),
    ] {
        assert_eq!(area.contains(x, y), held, "({x}, {y})");
    }
}
