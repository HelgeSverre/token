//! Editor configuration persistence
//!
//! Stores user preferences in `~/.config/token-editor/config.yaml`

use serde::{Deserialize, Serialize};

mod formatters;
pub use formatters::{default_formatters, FormatterConfig};
mod language_servers;
pub use language_servers::{LspConfig, LspServerConfig};

/// Editor configuration that persists across sessions
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EditorConfig {
    /// Fallbacks for text documents; matching .editorconfig rules take precedence.
    #[serde(default)]
    pub text: crate::model::TextPreferences,
    #[serde(default = "default_true")]
    pub editorconfig: bool,
    #[serde(default)]
    pub session: SessionConfig,
    /// Selected theme id (e.g., "default-dark", "fleet-dark")
    #[serde(default = "default_theme")]
    pub theme: String,

    /// Monospaced family for code, terminal grids, explorer, tabs and all inputs.
    #[serde(default = "default_editor_font")]
    pub editor_font: String,

    /// Family for application chrome and UI labels.
    #[serde(default = "default_ui_font")]
    pub ui_font: String,

    /// Cursor blink interval in milliseconds (default: 600)
    #[serde(default = "default_cursor_blink_ms")]
    pub cursor_blink_ms: u64,

    /// Automatically surround selected text when typing brackets/quotes (default: true)
    #[serde(default = "default_true")]
    pub auto_surround: bool,

    /// Highlight matching bracket when cursor is adjacent to one (default: true)
    #[serde(default = "default_true")]
    pub bracket_matching: bool,

    /// Show scrollbars in editor panes (default: true)
    ///
    /// When false, no scrollbars are rendered and no space is reserved for them.
    #[serde(default = "default_true")]
    pub show_scrollbar: bool,

    /// Show vertical guides at inferred indentation steps (default: true).
    #[serde(default = "default_true")]
    pub indent_guides: bool,
    /// Reload unmodified text files when their contents change on disk.
    #[serde(default = "default_true")]
    pub auto_reload: bool,

    /// Reveal the active file in the explorer without moving keyboard focus.
    #[serde(default = "default_true")]
    pub explorer_auto_reveal: bool,

    /// Keep the Outline selection on the symbol under the caret (default: false).
    #[serde(default)]
    pub outline_follow_caret: bool,

    /// When the document tab bar is shown (default: always).
    #[serde(default)]
    pub tab_bar: TabBarVisibility,

    /// Status bar font size in logical px (default: 12, editor text is 14)
    #[serde(default = "default_status_bar_font_size")]
    pub status_bar_font_size: f32,

    /// Language server settings (see `LspConfig`).
    #[serde(default)]
    pub lsp: LspConfig,

    /// External whole-document formatters, keyed by language.
    #[serde(default = "default_formatters")]
    pub formatters: std::collections::HashMap<crate::syntax::LanguageId, FormatterConfig>,

    /// Format before manual saves (default: false), using a configured command or LSP.
    /// Formatter failures save unformatted and display a warning.
    #[serde(default)]
    pub format_on_save: bool,
    /// Automatic saving of file-backed documents, off until enabled.
    #[serde(default)]
    pub auto_save: AutoSaveConfig,
}

/// When the document tab bar takes up space.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabBarVisibility {
    /// Always shown.
    #[default]
    Always,
    /// Hidden while the window holds a single tab; shown once a second
    /// tab or a split exists.
    Multiple,
}

/// Independent automatic save triggers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoSaveMode {
    #[default]
    Off,
    OnFocusLoss,
    AfterDelay,
    OnFocusLossAndDelay,
}

impl AutoSaveMode {
    pub fn on_focus_loss(self) -> bool {
        matches!(self, Self::OnFocusLoss | Self::OnFocusLossAndDelay)
    }

    pub fn after_delay(self) -> bool {
        matches!(self, Self::AfterDelay | Self::OnFocusLossAndDelay)
    }
}

/// Auto-save uses document idle time, independently of cursor movement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoSaveConfig {
    pub mode: AutoSaveMode,
    pub delay_ms: u64,
    pub format_on_save: bool,
}

impl Default for AutoSaveConfig {
    fn default() -> Self {
        Self {
            mode: AutoSaveMode::Off,
            delay_ms: 1000,
            format_on_save: false,
        }
    }
}

impl AutoSaveConfig {
    /// Keep invalid/extreme YAML values from spinning or overflowing deadlines.
    pub fn delay(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.delay_ms.clamp(100, 86_400_000))
    }
}

/// Session metadata never includes unsaved text or undo history.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionConfig {
    #[serde(default = "default_true")]
    pub restore: bool,
    #[serde(default = "default_true")]
    pub save_on_exit: bool,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            restore: true,
            save_on_exit: true,
        }
    }
}

fn default_theme() -> String {
    "default-dark".to_string()
}

fn default_cursor_blink_ms() -> u64 {
    600
}

fn default_true() -> bool {
    true
}

fn default_status_bar_font_size() -> f32 {
    12.0
}

fn default_editor_font() -> String {
    "JetBrains Mono".into()
}

fn default_ui_font() -> String {
    "Inter".into()
}

impl Default for EditorConfig {
    fn default() -> Self {
        Self {
            text: Default::default(),
            editorconfig: true,
            session: SessionConfig::default(),
            theme: default_theme(),
            editor_font: default_editor_font(),
            ui_font: default_ui_font(),
            cursor_blink_ms: default_cursor_blink_ms(),
            auto_surround: true,
            bracket_matching: true,
            show_scrollbar: true,
            indent_guides: true,
            auto_reload: true,
            explorer_auto_reveal: true,
            outline_follow_caret: false,
            tab_bar: TabBarVisibility::default(),
            status_bar_font_size: default_status_bar_font_size(),
            lsp: LspConfig::default(),
            formatters: default_formatters(),
            format_on_save: false,
            auto_save: AutoSaveConfig::default(),
        }
    }
}

impl EditorConfig {
    /// Status bar font size clamped to a usable range, in logical px.
    pub fn status_bar_font_size_clamped(&self) -> f32 {
        self.status_bar_font_size.clamp(8.0, 24.0)
    }
}

impl EditorConfig {
    /// Read the configuration file. A missing file (or config directory)
    /// yields the defaults; an unreadable or invalid file is an error naming
    /// the problem, so callers can keep the configuration they already have.
    pub fn reload() -> Result<Self, String> {
        match crate::config_paths::config_file() {
            Some(path) => Self::read_from(&path),
            None => Ok(Self::default()),
        }
    }

    fn read_from(path: &std::path::Path) -> Result<Self, String> {
        match std::fs::read_to_string(path) {
            Ok(content) => serde_yaml::from_str(&content).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }

    /// Save config to disk
    ///
    /// Creates the config directory if it doesn't exist. Unknown YAML keys are
    /// preserved; malformed existing files are left untouched. YAML comments
    /// and formatting are not retained by the serializer.
    pub fn save(&self) -> Result<(), String> {
        let path = crate::config_paths::config_file()
            .ok_or_else(|| "No config directory available".to_string())?;
        self.save_to(&path)
    }

    /// Save to an explicit path — factored out of `save()` so tests can
    /// exercise real file I/O against a scratch dir without mutating the
    /// process-global `XDG_CONFIG_HOME` (mirrors `CommandHistory::save_to`,
    /// which has the same race-under-parallel-tests concern).
    fn save_to(&self, path: &std::path::Path) -> Result<(), String> {
        // Ensure parent directory exists
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create config directory: {}", e))?;
        }

        let mut value =
            serde_yaml::to_value(self).map_err(|e| format!("Failed to serialize config: {}", e))?;
        match std::fs::read_to_string(path) {
            Ok(content) => {
                let old: serde_yaml::Value = serde_yaml::from_str(&content).map_err(|e| {
                    format!(
                        "Refusing to overwrite invalid config at {}: {e}",
                        path.display()
                    )
                })?;
                if !old.is_null() {
                    // Serializing the old typed config tells us which keys are
                    // known, including omitted optional fields and dynamic map
                    // entries. Their removal must not be mistaken for an unknown
                    // key that should be copied back.
                    let known: Self = serde_yaml::from_value(old.clone()).map_err(|e| {
                        format!(
                            "Refusing to overwrite invalid config at {}: {e}",
                            path.display()
                        )
                    })?;
                    let known = serde_yaml::to_value(known)
                        .map_err(|e| format!("Failed to serialize existing config: {e}"))?;
                    keep_unknown(&mut value, old, &known);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(format!(
                    "Failed to read config at {}: {error}",
                    path.display()
                ))
            }
        }
        let content = serde_yaml::to_string(&value)
            .map_err(|e| format!("Failed to serialize config: {e}"))?;

        std::fs::write(path, content)
            .map_err(|e| format!("Failed to write config to {}: {}", path.display(), e))?;

        tracing::info!("Saved config to {}", path.display());
        Ok(())
    }

    /// Update theme and save
    pub fn set_theme(&mut self, theme_id: &str) -> Result<(), String> {
        self.theme = theme_id.to_string();
        self.save()
    }
}

/// Copy unknown mapping keys recursively, but never resurrect removed known
/// settings or merge arbitrary user-owned values such as LSP settings objects.
fn keep_unknown(new: &mut serde_yaml::Value, old: serde_yaml::Value, known: &serde_yaml::Value) {
    let (serde_yaml::Value::Mapping(new), serde_yaml::Value::Mapping(old)) = (new, old) else {
        return;
    };
    for (key, value) in old {
        let known_value = known.as_mapping().and_then(|map| map.get(&key));
        if let Some(new_value) = new.get_mut(&key) {
            keep_unknown(
                new_value,
                value,
                known_value.unwrap_or(&serde_yaml::Value::Null),
            );
        } else if known_value.is_none() {
            new.insert(key, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_preserves_unknown_keys_and_updates_known_values() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yaml");
        let original = "theme: old\nfuture: {nested: [one, two]}\nlsp:\n  servers:\n    rust-analyzer:\n      enabled: true\n      future_option: {answer: 42}\ncompletion:\n  inline:\n    future_setting: enabled\n";
        std::fs::write(&path, original).unwrap();
        let mut config: EditorConfig = serde_yaml::from_str(original).unwrap();
        config.theme = "new".into();
        config.lsp.servers.get_mut("rust-analyzer").unwrap().enabled = Some(false);
        config.save_to(&path).unwrap();
        let saved: serde_yaml::Value =
            serde_yaml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let old: serde_yaml::Value = serde_yaml::from_str(original).unwrap();
        assert_eq!(saved["theme"], "new");
        assert_eq!(saved["future"], old["future"]);
        assert_eq!(
            saved["lsp"]["servers"]["rust-analyzer"]["future_option"],
            old["lsp"]["servers"]["rust-analyzer"]["future_option"]
        );
        assert_eq!(saved["lsp"]["servers"]["rust-analyzer"]["enabled"], false);
        assert_eq!(saved["completion"]["inline"]["future_setting"], "enabled");
    }

    #[test]
    fn reading_reports_invalid_files_and_defaults_missing_ones() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yaml");
        assert_eq!(
            EditorConfig::read_from(&path).unwrap().theme,
            EditorConfig::default().theme
        );
        std::fs::write(&path, "theme: nord\n").unwrap();
        assert_eq!(EditorConfig::read_from(&path).unwrap().theme, "nord");
        std::fs::write(&path, "cursor_blink_ms: fast\n").unwrap();
        let error = EditorConfig::read_from(&path).unwrap_err();
        assert!(error.contains("cursor_blink_ms"), "{error}");
    }

    #[test]
    fn records_written_by_the_removed_settings_page_still_load() {
        let config: EditorConfig = serde_yaml::from_str(
            "lsp:\n  catalog_version: 1\n  servers:\n    ty:\n      preset_id: ty\n      command: ty\n      args: [server]\n      languages: [python]\nformatters:\n  python:\n    preset_id: ruff\n    command: ruff\n",
        )
        .unwrap();
        assert_eq!(config.lsp.servers["ty"].command.as_deref(), Some("ty"));
        assert_eq!(
            config.formatters[&crate::syntax::LanguageId::Python].command,
            "ruff"
        );
    }

    #[test]
    fn obsolete_completion_hover_and_inlay_keys_load_and_survive_saving() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yaml");
        let original = "theme: fleet-dark\nhover_on_mouse: false\nhover_delay_ms: 150\nlsp:\n  inlay_hints: true\ncompletion:\n  enabled: true\n  words: disabled\n  menu: {enabled: wrong}\n  inline: {enabled: true, provider: local}\n  providers:\n    local: {transport: ollama, model: code, api_key_env: KEY}\n";
        std::fs::write(&path, original).unwrap();
        let config: EditorConfig = serde_yaml::from_str(original).unwrap();
        assert_eq!(config.theme, "fleet-dark");
        config.save_to(&path).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        let reloaded: EditorConfig = serde_yaml::from_str(&saved).unwrap();
        assert_eq!(reloaded.theme, "fleet-dark");
        let saved: serde_yaml::Value = serde_yaml::from_str(&saved).unwrap();
        assert_eq!(saved["hover_on_mouse"], false);
        assert_eq!(saved["lsp"]["inlay_hints"], true);
        assert_eq!(saved["completion"]["providers"]["local"]["model"], "code");
    }

    #[test]
    fn save_does_not_restore_removed_known_options_or_map_entries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yaml");
        let original = "lsp:\n  servers:\n    rust-analyzer:\n      initialization_options: {old: true}\n      settings: {removed: true, retained: false}\n    pyright:\n      enabled: false\n";
        std::fs::write(&path, original).unwrap();
        let mut config: EditorConfig = serde_yaml::from_str(original).unwrap();
        config.lsp.servers.remove("pyright");
        let server = config.lsp.servers.get_mut("rust-analyzer").unwrap();
        server.initialization_options = None;
        server.settings = Some(serde_json::json!({"retained": true}));
        config.save_to(&path).unwrap();
        let saved: EditorConfig =
            serde_yaml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(!saved.lsp.servers.contains_key("pyright"));
        let server = &saved.lsp.servers["rust-analyzer"];
        assert!(server.initialization_options.is_none());
        assert_eq!(server.settings, Some(serde_json::json!({"retained": true})));
    }

    #[test]
    fn save_leaves_invalid_and_unreadable_configs_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yaml");
        for original in ["theme: [", "[not, a, mapping]", "cursor_blink_ms: invalid"] {
            std::fs::write(&path, original).unwrap();
            assert!(EditorConfig::default().save_to(&path).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        }
        assert!(EditorConfig::default().save_to(dir.path()).is_err());
        std::fs::write(&path, "# Empty config\n").unwrap();
        EditorConfig::default().save_to(&path).unwrap();
        assert!(
            serde_yaml::from_str::<EditorConfig>(&std::fs::read_to_string(path).unwrap()).is_ok()
        );
    }

    #[test]
    fn format_on_save_parses_and_defaults_off() {
        let parsed: EditorConfig = serde_yaml::from_str("format_on_save: true\n").unwrap();
        assert!(parsed.format_on_save);
        let defaulted: EditorConfig = serde_yaml::from_str("theme: default-dark\n").unwrap();
        assert!(!defaulted.format_on_save);
    }

    #[test]
    fn save_to_round_trips_the_lsp_master_switch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yaml");
        let config = EditorConfig {
            lsp: LspConfig {
                enabled: false,
                ..LspConfig::default()
            },
            ..EditorConfig::default()
        };
        config.save_to(&path).unwrap();

        let content = std::fs::read_to_string(&path).unwrap();
        let reloaded: EditorConfig = serde_yaml::from_str(&content).unwrap();
        assert!(!reloaded.lsp.enabled);
    }

    #[test]
    fn save_to_round_trips_a_per_server_override() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.yaml");
        let mut config = EditorConfig::default();
        config.lsp.servers.insert(
            "rust-analyzer".to_owned(),
            LspServerConfig {
                enabled: Some(false),
                ..Default::default()
            },
        );
        config.save_to(&path).unwrap();

        let content = std::fs::read_to_string(&path).unwrap();
        let reloaded: EditorConfig = serde_yaml::from_str(&content).unwrap();
        assert_eq!(reloaded.lsp.servers["rust-analyzer"].enabled, Some(false));
    }
}
