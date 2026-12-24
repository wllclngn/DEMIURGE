// Keybind compilation: Keysyms, modifier predicates, tag indexing and
// skipped entries.

use demiurge_core::config::Keybind;
use demiurge_core::Action;
use demiurge_core::keys::name_to_keysym;
use demiurge::keys::compile;
use smithay::input::keyboard::xkb;

fn kb(mods: &[&str], key: &str, action: &str, args: Option<&str>) -> Keybind {
    Keybind {
        mods: mods.iter().map(|s| s.to_string()).collect(),
        key: key.to_string(),
        action: action.to_string(),
        args: args.map(|s| s.to_string()),
    }
}

// A bind is its key, the modifiers held with it and no other, and its
// action, whose tag is counted from one in the config and from zero here.
#[test]
fn compiles_known_bindings() {
    let binds = compile(&[
        kb(&["Super"], "Return", "spawn", Some("kitty")),
        kb(&["Super"], "2", "view_tag", Some("2")),
        kb(&["Super", "Shift"], "1", "move_to_tag", Some("1")),
    ]);
    let held: Vec<(u32, [bool; 4])> = binds.iter().map(|b| (b.keysym, [b.sup, b.alt, b.ctrl, b.shift])).collect();
    assert_eq!(held, [(0xff0d, [true, false, false, false]), (0x0032, [true, false, false, false]), (0x0031, [true, false, false, true])]);
    assert!(matches!(&binds[0].action, Action::Spawn(command) if command == "kitty"));
    assert!(matches!(binds[1].action, Action::ViewTag(1)));
    assert!(matches!(binds[2].action, Action::MoveToTag(0)));
}

// A key's name in a bind is the one xkbcommon knows it by. A letter's is
// either of its two, and Enter and Space are Return's and space's besides.
#[test]
fn a_keys_name_is_xkbcommons() {
    let letters = ('a'..='z').chain('0'..='9').map(String::from);
    let others = "F1 F2 F3 F4 F5 F6 F7 F8 F9 F10 F11 F12 Return Escape Tab BackSpace Delete space Up Down Left Right Home End \
                  Page_Up Page_Down Print grave equal minus XF86AudioMute XF86AudioLowerVolume XF86AudioRaiseVolume XF86AudioMicMute \
                  XF86MonBrightnessUp XF86MonBrightnessDown XF86AudioPlay XF86AudioNext XF86AudioPrev";
    for name in letters.chain(others.split_whitespace().map(String::from)) {
        let own = xkb::keysym_from_name(&name, xkb::KEYSYM_NO_FLAGS).raw();
        assert_eq!(name_to_keysym(&name), Some(own), "{name}");
    }
    for letter in 'a'..='z' {
        assert_eq!(name_to_keysym(&letter.to_uppercase().to_string()), name_to_keysym(&letter.to_string()), "{letter}");
    }
    assert_eq!((name_to_keysym("Enter"), name_to_keysym("Space")), (name_to_keysym("Return"), name_to_keysym("space")));
}

#[test]
fn unknown_key_is_skipped() {
    let binds = compile(&[
        kb(&["Super"], "NoSuchKey", "quit", None),
        kb(&["Super"], "q", "quit", None),
    ]);
    assert_eq!(binds.len(), 1);
    assert_eq!(binds[0].keysym, 0x0071);
}

#[test]
fn unknown_action_is_skipped() {
    let binds = compile(&[kb(&["Super"], "q", "bogus_action", None)]);
    assert!(binds.is_empty());
}

// A modifier bound alone is its two keys, each with the modifier it holds
// once it is down, and takes no mods beside it.
#[test]
fn a_modifier_bound_alone_is_both_its_keys() {
    let binds = compile(&[kb(&[], "Super", "system_menu", None), kb(&["Super"], "q", "quit", None)]);
    assert_eq!(binds.iter().map(|b| (b.keysym, b.alone)).collect::<Vec<_>>(), [(0xffeb, true), (0xffec, true), (0x0071, false)]);
    assert!(binds[..2].iter().all(|b| b.sup && !b.alt && !b.ctrl && !b.shift), "Super alone is not Super held and nothing else");
    assert!(binds[..2].iter().all(|b| matches!(b.action, Action::SystemMenu)));

    let binds = compile(&[kb(&[], "Alt", "quit", None), kb(&[], "Control", "quit", None), kb(&[], "Shift", "quit", None)]);
    let held: Vec<(u32, [bool; 4])> = binds.iter().map(|b| (b.keysym, [b.sup, b.alt, b.ctrl, b.shift])).collect();
    assert_eq!(
        held,
        [
            (0xffe9, [false, true, false, false]),
            (0xffea, [false, true, false, false]),
            (0xffe3, [false, false, true, false]),
            (0xffe4, [false, false, true, false]),
            (0xffe1, [false, false, false, true]),
            (0xffe2, [false, false, false, true]),
        ]
    );

    assert!(compile(&[kb(&["Shift"], "Super", "system_menu", None)]).is_empty(), "a modifier bound alone took a mod beside it");
}

#[test]
fn hex_keysym_parses() {
    let binds = compile(&[kb(&[], "0xff09", "mru_next", None)]);
    assert_eq!(binds.len(), 1);
    assert_eq!(binds[0].keysym, 0xff09);
}
