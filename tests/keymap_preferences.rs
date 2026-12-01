//! User keymap files: base keymap selection and override precedence.
use token::keymap::preferences::user_bindings;
use token::keymap::{parse_keymap_yaml, Command, Keybinding};

fn binding(key: &str, command: Command) -> Keybinding {
    let yaml = format!(
        "bindings:\n  - {{key: {key}, command: {}}}\n",
        command.name()
    );
    parse_keymap_yaml(&yaml).unwrap().remove(0)
}

#[test]
fn keymap_command_names_share_the_bindable_registry() {
    for &command in Command::all() {
        assert_eq!(command.name().parse::<Command>().unwrap(), command);
    }
}

#[test]
fn keymap_base_presets_apply_beneath_user_bindings() {
    let token = user_bindings("bindings: []\n").unwrap();
    assert!(!token.contains(&binding("cmd+p", Command::FuzzyFileFinder)));

    let conventional = user_bindings("base: conventional\nbindings: []\n").unwrap();
    assert!(conventional.contains(&binding("cmd+p", Command::FuzzyFileFinder)));
    assert!(conventional.contains(&binding("cmd+shift+p", Command::ToggleCommandPalette)));

    let overridden = user_bindings(
        "custom: {owner: test}\nbase: conventional\nbindings:\n  - {key: cmd+p, command: SaveFile}\n",
    )
    .unwrap();
    assert!(overridden.contains(&binding("cmd+p", Command::SaveFile)));
    assert!(!overridden.contains(&binding("cmd+p", Command::FuzzyFileFinder)));
    assert!(overridden.contains(&binding("cmd+shift+p", Command::ToggleCommandPalette)));
}

#[test]
fn keymap_rejects_invalid_documents() {
    assert!(user_bindings("base: unknown\nbindings: []\n").is_err());
    assert!(user_bindings("bindings:\n  - {key: cmd+p, command: NotACommand}\n").is_err());
    assert!(user_bindings("bindings: [").is_err());
}
