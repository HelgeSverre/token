//! The `base:` selection of a user keymap and its merge with user overrides.

use serde::{Deserialize, Serialize};

use super::{Command, Keybinding, KeymapError, Keystroke, Modifiers};

pub const MAX_KEYMAP_BYTES: crate::util::ByteSize = crate::util::ByteSize::mebibytes(1);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BaseKeymap {
    #[default]
    Token,
    Conventional,
}

impl BaseKeymap {
    pub fn bindings(self) -> Vec<Keybinding> {
        let defaults = super::default_bindings();
        if self == Self::Token {
            return defaults;
        }
        super::merge_bindings(
            defaults,
            vec![
                Keybinding::new(
                    Keystroke::char_with_mods('p', Modifiers::cmd()),
                    Command::FuzzyFileFinder,
                ),
                Keybinding::new(
                    Keystroke::char_with_mods('p', Modifiers::cmd() | Modifiers::SHIFT),
                    Command::ToggleCommandPalette,
                ),
                Keybinding::new(
                    Keystroke::char_with_mods('d', Modifiers::cmd()),
                    Command::SelectNextOccurrence,
                ),
            ],
        )
    }
}

/// The effective bindings for a user keymap file: its `base` keymap with
/// the file's own bindings merged over it.
pub fn user_bindings(text: &str) -> Result<Vec<Keybinding>, KeymapError> {
    #[derive(Deserialize)]
    struct Header {
        #[serde(default)]
        base: BaseKeymap,
    }
    let header: Header =
        serde_yaml::from_str(text).map_err(|e| KeymapError::ParseError(e.to_string()))?;
    let overrides = super::parse_keymap_yaml(text)?;
    Ok(super::merge_bindings(header.base.bindings(), overrides))
}
