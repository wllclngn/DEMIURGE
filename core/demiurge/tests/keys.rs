use demiurge_core::Action;
use demiurge_core::config::Keybind;
use demiurge_core::keys::{ACTIONS, modifier_keysyms, name_to_keysym, parse_action, resolve};

#[test]
fn an_action_and_its_args_parse() {
    assert!(matches!(parse_action("view_tag", &Some("2".into()), 0), Ok(Action::ViewTag(1))));
    assert!(matches!(parse_action("spawn", &Some("kitty".into()), 0), Ok(Action::Spawn(cmd)) if cmd == "kitty"));
    assert!(parse_action("view_tag", &None, 3).unwrap_err().contains("keybind[3]"));
    assert!(parse_action("no_such_action", &None, 0).is_err());
}

// The action a name stands for is the one of that name.
#[test]
fn an_actions_name_is_its_own() {
    for name in ACTIONS {
        let own: String = name.split('_').map(|word| word[..1].to_uppercase() + &word[1..]).collect();
        let action = format!("{:?}", parse_action(name, &Some("1".into()), 0).unwrap());
        assert_eq!(action.split('(').next(), Some(own.as_str()), "{name}");
    }
}

// The binds that act again while their key is held, of every action a config
// can name: The ones that step the volume, the brightness or the tag in
// view, and no other.
#[test]
fn only_the_binds_that_step_repeat() {
    let mut repeat = ACTIONS.to_vec();
    repeat.retain(|name| parse_action(name, &Some("1".into()), 0).unwrap_or_else(|e| panic!("{e}")).repeats());
    assert_eq!(repeat, ["view_prev_tag", "view_next_tag", "volume_up", "volume_down", "brightness_up", "brightness_down"]);
}

// A bind is the key it is on, either of the two where that is a modifier
// alone, and what it does; or why DEMIURGE passes it over.
#[test]
fn a_bind_is_its_keys_and_what_it_does() {
    let bind = |mods: &[&str], key: &str, action: &str| {
        let bind = Keybind { mods: mods.iter().map(|m| m.to_string()).collect(), key: key.into(), action: action.into(), args: None };
        resolve(&bind, 4)
    };
    assert!(matches!(bind(&["Super"], "r", "run_prompt"), Ok((keys, Action::RunPrompt)) if keys == [0x72]));
    assert!(matches!(bind(&[], "Super", "system_menu"), Ok((keys, Action::SystemMenu)) if keys == [0xffeb, 0xffec]));
    for (mods, key, action, why) in [
        (&["Shift"][..], "Super", "system_menu", "Super bound alone takes no mods"),
        (&[], "NoSuchKey", "quit", "unknown key 'NoSuchKey'"),
        (&[], "", "quit", "unknown key ''"),
        (&[], "q", "no_such_action", "no_such_action"),
        (&[], "q", "view_tag", "view_tag"),
    ] {
        let refused = bind(mods, key, action).map(|(keys, _)| keys).unwrap_err();
        assert!(refused.contains("keybind[4]") && refused.contains(why), "{key:?}, {action:?}: {refused}");
    }
}

// A modifier's name, as `mods` has it, is its left and right keys. It is no
// key's name, and a key's name is no modifier's.
#[test]
fn a_modifiers_name_is_its_two_keys() {
    assert_eq!(modifier_keysyms("Super"), Some([0xffeb, 0xffec]));
    assert_eq!(modifier_keysyms("Alt"), Some([0xffe9, 0xffea]));
    assert_eq!(modifier_keysyms("Control"), Some([0xffe3, 0xffe4]));
    assert_eq!(modifier_keysyms("Shift"), Some([0xffe1, 0xffe2]));
    for name in ["Super", "Alt", "Control", "Shift"] {
        assert_eq!(name_to_keysym(name), None, "{name} names a key too");
    }
    for name in ["Return", "super", "Super_L", "Meta", ""] {
        assert_eq!(modifier_keysyms(name), None, "{name:?} names a modifier");
    }
}

#[test]
fn key_names_are_x11_keysyms() {
    assert_eq!(name_to_keysym("Return"), Some(0xff0d));
    assert_eq!(name_to_keysym("Tab"), Some(0xff09));
    assert_eq!(name_to_keysym("F12"), Some(0xffc9));
    assert_eq!(name_to_keysym("a"), Some(0x61));
    assert_eq!(name_to_keysym("NoSuchKey"), None);
}
