use cherrypie::api::Tag;
use cherrypie::config::{self, Config};
use cherrypie::rules::{self, CompiledRule};

fn make_config(toml_str: &str) -> Config {
    config::parse(toml_str).unwrap()
}

// What a rule of these lines compiles to.
fn rule(lines: &str) -> CompiledRule {
    rules::compile(&make_config(&format!("[[rule]]\n{lines}"))).unwrap().remove(0)
}

// MATCHING

// A window's class, title, role, process and type.
type Window = [&'static str; 5];

// A window matches where every matcher the rule names does: Each a regex but
// the window's type, one of a few names in any case. One the rule does not
// name lets any window through.
#[test]
fn a_rule_matches_by_all_it_names() {
    let table: [(&str, &[Window], &[Window]); 9] = [
        ("class = '^kitty$'", &[["kitty", "", "", "", ""]], &[["kitty-terminal", "", "", "", ""], ["xkitty", "", "", "", ""]]),
        ("class = 'chrom.*'", &[["chromium", "", "", "", ""], ["chromium-browser", "", "", "", ""]], &[["firefox", "", "", "", ""]]),
        ("title = '.*GIMP.*'", &[["", "GIMP 2.10", "", "", ""]], &[["", "gimp", "", "", ""]]),
        ("role = 'browser'", &[["", "", "browser", "", ""]], &[["", "", "editor", "", ""]]),
        ("process = 'python3?\\.?'", &[["", "", "", "python3", ""], ["", "", "", "python", ""]], &[["", "", "", "ruby", ""]]),
        ("type = 'dialog'", &[["", "", "", "", "dialog"], ["", "", "", "", "DIALOG"]], &[["", "", "", "", "normal"]]),
        (
            "class = 'firefox'\ntitle = '.*YouTube.*'",
            &[["firefox", "YouTube - Firefox", "", "", ""]],
            &[["firefox", "Google - Firefox", "", "", ""], ["chromium", "YouTube", "", "", ""]],
        ),
        (
            "class = 'kitty'\nprocess = 'montauk'",
            &[["kitty", "", "", "montauk", ""]],
            &[["kitty", "", "", "htop", ""], ["alacritty", "", "", "montauk", ""]],
        ),
        ("class = 'kitty'", &[["kitty", "any title", "any role", "any process", "normal"]], &[]),
    ];
    for (lines, matched, passed_over) in table {
        let rule = rule(lines);
        for (windows, wanted) in [(matched, true), (passed_over, false)] {
            for w in windows {
                assert_eq!(rule.matches(w[0], w[1], w[2], w[3], w[4]), wanted, "{lines} on {w:?}");
            }
        }
    }
}

#[test]
fn multiple_rules_independent() {
    let cfg = make_config("[[rule]]\nclass = 'kitty'\n\n[[rule]]\nclass = 'firefox'\n");
    let compiled = rules::compile(&cfg).unwrap();

    assert!(compiled[0].matches("kitty", "", "", "", ""));
    assert!(!compiled[0].matches("firefox", "", "", "", ""));
    assert!(compiled[1].matches("firefox", "", "", "", ""));
    assert!(!compiled[1].matches("kitty", "", "", "", ""));
}

#[test]
fn invalid_regex_rejected() {
    for lines in ["class = '[invalid'", "process = '(unclosed'"] {
        let Err(said) = rules::compile(&make_config(&format!("[[rule]]\n{lines}"))) else { panic!("{lines} compiled") };
        assert!(said.contains("bad regex"), "{lines}: {said}");
    }
}

#[test]
fn no_rules_compile_to_none() {
    assert!(rules::compile(&make_config("rule = []")).unwrap().is_empty());
}

// ACTIONS

#[test]
fn all_actions_preserved() {
    let r = rule(
        r#"
        class = "test"
        workspace = 5
        monitor = 1
        fullscreen = true
        above = true
        focus = true
        position = [10, 20]
        size = [640, 480]
        "#,
    );

    assert_eq!(r.workspace, Some(Tag::Index(5)));
    assert_eq!((r.fullscreen, r.above, r.focus), (Some(true), Some(true), Some(true)));
    assert_eq!(format!("{:?} {:?} {:?}", r.monitor, r.position, r.size), "Some(Index(1)) Some(Absolute(10, 20)) Some(Absolute(640, 480))");
}

#[test]
fn every_named_position_compiles() {
    let named = [
        ("center", "Center"),
        ("top-left", "TopLeft"),
        ("top-right", "TopRight"),
        ("bottom-left", "BottomLeft"),
        ("bottom-right", "BottomRight"),
        ("left", "Left"),
        ("right", "Right"),
        ("top", "Top"),
        ("bottom", "Bottom"),
    ];
    assert_eq!(named.map(|(name, _)| name), config::NAMED_POSITIONS);
    for (name, wanted) in named {
        let r = rule(&format!("class = 'test'\nposition = '{name}'"));
        assert_eq!(format!("{:?}", r.position), format!("Some(Named({wanted}))"));
    }
}

// A side in pixels and one in percent of the monitor's, each its own.
#[test]
fn a_flexible_place_compiles_side_by_side() {
    let r = rule("class = 'test'\nposition = ['25%', '-40']\nsize = ['800', '90%']");
    assert_eq!(format!("{:?}", r.position), "Some(Flexible(Percent(0.25), Pixels(-40)))");
    assert_eq!(format!("{:?}", r.size), "Some(Flexible(Pixels(800), Percent(0.9)))");
}

#[test]
fn a_monitor_compiles_by_its_name() {
    assert_eq!(format!("{:?}", rule("class = 'test'\nmonitor = 'Z'").monitor), "Some(Name(\"Z\"))");
}
