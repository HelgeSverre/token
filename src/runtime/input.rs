//! Keyboard input handling
//!
//! This module handles keyboard input that requires special imperative logic
//! beyond what the declarative keymap system can express.
//!
//! Most keybindings are handled by the keymap system in `src/keymap/`.
//! This file handles:
//! - Modal input routing (when a modal dialog is active)
//! - CSV cell editing input routing
//! - Option double-tap for multi-cursor creation
//! - Navigation with selection collapse (moving clears selection first)
//! - Character input (regular typing)

use std::time::{Duration, Instant};

use winit::keyboard::{Key, NamedKey};

use token::commands::Cmd;
use token::messages::{
    CsvMsg, Direction, DocumentMsg, EditorMsg, LayoutMsg, ModalMsg, Msg, OutlineMsg, ProblemsMsg,
    TerminalMsg, UiMsg, WorkspaceMsg,
};
use token::model::{AppModel, FocusTarget, ModalState};
use token::panel::{DockPosition, PanelId};
use token::terminal::{translate_key, TerminalKeyModifiers};
use token::update::update;

/// Bundles the four keyboard modifier flags (Ctrl, Shift, Alt, Logo/Cmd) that
/// are threaded through nearly every keyboard-handling function in this module.
///
/// Replaces the previous pattern of passing `ctrl: bool, shift: bool, alt: bool,
/// logo: bool` as four separate parameters everywhere.
#[derive(Debug, Clone, Copy, Default)]
pub struct KeyModifiers {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub logo: bool,
}

/// Detects Option key double-tap gesture for multi-cursor mode.
///
/// Two bare Option presses within 300ms set `double_tapped` to true.
/// It resets when the key is released.
#[derive(Default)]
pub struct OptionKeyGesture {
    last_press: Option<Instant>,
    pub double_tapped: bool,
}

impl OptionKeyGesture {
    /// Call when the Option key is pressed (non-repeat).
    pub fn on_press(&mut self) {
        let now = Instant::now();
        if let Some(last) = self.last_press {
            if now.duration_since(last) < Duration::from_millis(300) {
                self.double_tapped = true;
            }
        }
        self.last_press = Some(now);
    }

    /// Call when the Option key is released.
    pub fn on_release(&mut self) {
        self.double_tapped = false;
    }

    /// A shortcut is not a bare tap. Keep an already activated gesture alive
    /// for its arrow keys, but don't let this key seed another double-tap.
    pub fn on_other_key(&mut self) {
        self.last_press = None;
    }
}

/// Capture precedes every shortcut dispatcher, including debug shortcuts.
pub(super) fn handle_settings_capture_key(
    model: &mut AppModel,
    key: &Key,
    physical_key: winit::keyboard::PhysicalKey,
    modifiers: KeyModifiers,
) -> Option<Cmd> {
    if !matches!(&model.ui.active_modal, Some(ModalState::Settings(state)) if state.keymap.capture.is_some())
    {
        return None;
    }
    // An IME commit is text, not a single shortcut key.
    if matches!(key, Key::Character(text) if text.chars().count() != 1) {
        return Some(Cmd::Redraw);
    }
    token::keymap::keystroke_from_winit(
        key,
        physical_key,
        modifiers.ctrl,
        modifiers.shift,
        modifiers.alt,
        modifiers.logo,
    )
    .and_then(|stroke| {
        #[cfg(target_os = "macos")]
        if let Some(reason) = super::macos_menu::reserved_capture_key(stroke) {
            return update(
                model,
                Msg::Ui(UiMsg::Settings(
                    token::messages::SettingsMsg::CaptureRejected(reason),
                )),
            );
        }
        #[cfg(debug_assertions)]
        if matches!(stroke.key, token::keymap::KeyCode::F(2 | 7 | 8 | 9)) {
            return update(
                model,
                Msg::Ui(UiMsg::Settings(
                    token::messages::SettingsMsg::CaptureRejected(
                        "This function key is reserved by debug tools; choose another key".into(),
                    ),
                )),
            );
        }
        update(
            model,
            Msg::Ui(UiMsg::Settings(token::messages::SettingsMsg::CaptureKey(
                stroke,
            ))),
        )
    })
    .or(Some(Cmd::Redraw))
}

/// Handle keyboard input for special cases not covered by keymap.
///
/// Called as a fallback for modals, CSV cells, Option double-tap gestures,
/// and unmatched or non-simple keymap actions.
pub fn handle_key(
    model: &mut AppModel,
    key: Key,
    physical_key: winit::keyboard::PhysicalKey,
    modifiers: KeyModifiers,
    option_double_tapped: bool,
) -> Option<Cmd> {
    if let Some(cmd) = handle_settings_capture_key(model, &key, physical_key, modifiers) {
        return Some(cmd);
    }
    let KeyModifiers {
        ctrl,
        shift,
        alt,
        logo,
    } = modifiers;

    // Cancel splitter drag with Escape (highest priority)
    if model.ui.splitter_drag.is_some() {
        if let Key::Named(NamedKey::Escape) = key {
            return update(model, Msg::Layout(LayoutMsg::CancelSplitterDrag));
        }
    }

    // Focus capture: route keys to modal when active
    if model.ui.has_modal() {
        return handle_modal_key(model, key, physical_key, modifiers);
    }
    if model.ui.focus == FocusTarget::FindBar {
        return handle_find_key(model, key, physical_key, modifiers);
    }

    // Cursor-anchored popups (usages, context menu) are not modals, but while
    // one is open it navigates on Up/Down/Enter and every other key dismisses
    // it without reaching the editor.
    if model.ui.cursor_overlay.is_some() {
        if let Some(cmd) = handle_cursor_overlay_key(model, &key, modifiers) {
            return cmd;
        }
    }

    if let Some(action) = find_editor_key(model, &key, modifiers) {
        return update(model, Msg::Ui(action));
    }

    if is_usages_dock_focused(model) {
        return handle_usages_dock_key(model, &key).or(Some(Cmd::Redraw));
    }

    // Focus capture: route keys to CSV cell editor when editing
    if model.is_csv_editing() {
        return handle_csv_edit_key(model, key, modifiers);
    }

    // Focus capture: route keys exclusively to sidebar when it has focus
    // Keys that sidebar doesn't handle are consumed (not passed to editor)
    if is_sidebar_focused(model) {
        return handle_sidebar_key(model, &key, ctrl).or(Some(Cmd::Redraw));
    }

    // Focus capture: route keys to outline panel when right dock outline has focus
    if is_outline_dock_focused(model) {
        return handle_outline_dock_key(model, &key).or(Some(Cmd::Redraw));
    }

    // Focus capture: route keys to problems panel when bottom dock problems has focus
    if is_problems_dock_focused(model) {
        return handle_problems_dock_key(model, &key).or(Some(Cmd::Redraw));
    }
    // Focus capture: route keys to terminal panel when bottom dock terminal has focus
    if is_terminal_dock_focused(model) {
        return handle_terminal_dock_key(model, &key, modifiers).or(Some(Cmd::Redraw));
    }

    // Binary placeholder: Enter opens file with default app
    if let Key::Named(NamedKey::Enter) = key {
        if let Some(path) = get_binary_placeholder_path(model) {
            return update(model, Msg::Layout(LayoutMsg::OpenWithDefaultApp(path)));
        }
    }

    match key {
        // =====================================================================
        // Multi-cursor: Option double-tap + Arrow
        // This is a temporal gesture (300ms window) that can't be expressed
        // in the keymap, so it's handled here.
        // =====================================================================
        Key::Named(NamedKey::ArrowUp) if alt && option_double_tapped => {
            update(model, Msg::Editor(EditorMsg::AddCursorAbove))
        }
        Key::Named(NamedKey::ArrowDown) if alt && option_double_tapped => {
            update(model, Msg::Editor(EditorMsg::AddCursorBelow))
        }

        // =====================================================================
        // Navigation with selection collapse
        //
        // These navigation commands clear the selection before moving.
        // The keymap handles the movement itself, but can't clear selection first.
        // TODO: Move this logic into the editor's movement handlers.
        // =====================================================================

        // Document navigation (Ctrl+Home/End) - clears selection
        Key::Named(NamedKey::Home) if ctrl && !shift => {
            model.editor_mut().clear_selection();
            update(model, Msg::Editor(EditorMsg::MoveCursorDocumentStart))
        }
        Key::Named(NamedKey::End) if ctrl && !shift => {
            model.editor_mut().clear_selection();
            update(model, Msg::Editor(EditorMsg::MoveCursorDocumentEnd))
        }

        // Line navigation (Cmd+Arrow on macOS) - clears selection
        Key::Named(NamedKey::ArrowLeft) if logo && !shift => {
            model.editor_mut().clear_selection();
            update(model, Msg::Editor(EditorMsg::MoveCursorLineStart))
        }
        Key::Named(NamedKey::ArrowRight) if logo && !shift => {
            model.editor_mut().clear_selection();
            update(model, Msg::Editor(EditorMsg::MoveCursorLineEnd))
        }

        // Line navigation (Home/End keys) - clears selection
        Key::Named(NamedKey::Home) if !shift && !ctrl => {
            model.editor_mut().clear_selection();
            update(model, Msg::Editor(EditorMsg::MoveCursorLineStart))
        }
        Key::Named(NamedKey::End) if !shift && !ctrl => {
            model.editor_mut().clear_selection();
            update(model, Msg::Editor(EditorMsg::MoveCursorLineEnd))
        }

        // Word navigation (Alt+Arrow) - clears selection
        // Note: option_double_tapped case is handled above
        Key::Named(NamedKey::ArrowLeft) if alt && !shift && !option_double_tapped => {
            model.editor_mut().clear_selection();
            update(
                model,
                Msg::Editor(EditorMsg::MoveCursorWord(Direction::Left)),
            )
        }
        Key::Named(NamedKey::ArrowRight) if alt && !shift && !option_double_tapped => {
            model.editor_mut().clear_selection();
            update(
                model,
                Msg::Editor(EditorMsg::MoveCursorWord(Direction::Right)),
            )
        }

        // PageUp/Down with selection - jump to selection edge first
        Key::Named(NamedKey::PageUp) if !shift => {
            if !model.editor().active_selection().is_empty() {
                let start = model.editor().active_selection().start();
                model.editor_mut().active_cursor_mut().line = start.line;
                model.editor_mut().active_cursor_mut().column = start.column;
                model.editor_mut().clear_selection();
            }
            update(model, Msg::Editor(EditorMsg::PageUp))
        }
        Key::Named(NamedKey::PageDown) if !shift => {
            if !model.editor().active_selection().is_empty() {
                let end = model.editor().active_selection().end();
                model.editor_mut().active_cursor_mut().line = end.line;
                model.editor_mut().active_cursor_mut().column = end.column;
                model.editor_mut().clear_selection();
            }
            update(model, Msg::Editor(EditorMsg::PageDown))
        }

        // Arrow Up/Down with selection - jump to selection edge, then move
        Key::Named(NamedKey::ArrowUp) if !shift && !alt && !ctrl && !logo => {
            if !model.editor().active_selection().is_empty() {
                let start = model.editor().active_selection().start();
                model.editor_mut().active_cursor_mut().line = start.line;
                model.editor_mut().active_cursor_mut().column = start.column;
                model.editor_mut().clear_selection();
                update(model, Msg::Editor(EditorMsg::MoveCursor(Direction::Up)))
            } else {
                // No selection - let keymap handle it
                None
            }
        }
        Key::Named(NamedKey::ArrowDown) if !shift && !alt && !ctrl && !logo => {
            if !model.editor().active_selection().is_empty() {
                let end = model.editor().active_selection().end();
                model.editor_mut().active_cursor_mut().line = end.line;
                model.editor_mut().active_cursor_mut().column = end.column;
                model.editor_mut().clear_selection();
                update(model, Msg::Editor(EditorMsg::MoveCursor(Direction::Down)))
            } else {
                // No selection - let keymap handle it
                None
            }
        }

        // =====================================================================
        // Character input
        // Regular typing flows through here, not the keymap.
        // =====================================================================
        Key::Named(NamedKey::Space) if !(ctrl || logo) => {
            update(model, Msg::Document(DocumentMsg::InsertChar(' ')))
        }

        Key::Character(ref s) if !(ctrl || logo) => {
            let mut chars = s.chars();
            match (chars.next(), chars.next()) {
                (Some(ch), None) => update(model, Msg::Document(DocumentMsg::InsertChar(ch))),
                (None, _) => None,
                // A composed/multi-character key payload is one text insertion,
                // not a sequence of keys that can commit dropdown candidates.
                _ => update(model, Msg::Document(DocumentMsg::InsertText(s.to_string()))),
            }
        }

        _ => None,
    }
}

/// Handle keys for the usages popup and the context menu.
pub(crate) fn handle_cursor_overlay_key(
    model: &mut AppModel,
    key: &Key,
    modifiers: KeyModifiers,
) -> Option<Option<Cmd>> {
    let overlay = model.ui.cursor_overlay?;
    let kind = overlay.kind;
    let KeyModifiers {
        ctrl,
        shift,
        alt,
        logo,
    } = modifiers;
    if kind == token::model::CursorOverlayKind::References {
        // The usages popup dismisses-and-consumes on *any* key that isn't
        // Up/Down/Enter/Escape, including a modified one (Shift+letter for
        // uppercase typing must not reach the document either) —
        // context-menu.md's "flat list with no query" routing policy.
        let len = model.ui.reference_list.as_ref().map_or(0, Vec::len);
        if !(ctrl || shift || alt || logo) {
            match key {
                Key::Named(NamedKey::ArrowUp) => {
                    if let (Some(state), true) = (model.ui.cursor_overlay.as_mut(), len > 0) {
                        state.selected = (state.selected + len - 1) % len;
                    }
                    return Some(Some(Cmd::Redraw));
                }
                Key::Named(NamedKey::ArrowDown) => {
                    if let (Some(state), true) = (model.ui.cursor_overlay.as_mut(), len > 0) {
                        state.selected = (state.selected + 1) % len;
                    }
                    return Some(Some(Cmd::Redraw));
                }
                Key::Named(NamedKey::Enter) => {
                    let index = model.ui.cursor_overlay?.selected;
                    return Some(update(
                        model,
                        Msg::Lsp(token::messages::LspMsg::ActivateReference { index }),
                    ));
                }
                _ => {}
            }
        }
        // Escape and every unclaimed key: dismiss-and-consume.
        model.ui.cursor_overlay = None;
        model.ui.reference_list = None;
        return Some(Some(Cmd::Redraw));
    }
    {
        // Context menu, same as the usages popup: *any* key that isn't
        // Up/Down/Enter/Escape dismisses-and-consumes, including a modified
        // one — context-menu.md "Key & Mouse Routing".
        if !(ctrl || shift || alt || logo) {
            match key {
                Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown) => {
                    if let (Some(menu), Some(overlay)) =
                        (&model.ui.context_menu, &mut model.ui.cursor_overlay)
                    {
                        overlay.selected = menu.next_selection(
                            overlay.selected,
                            matches!(key, Key::Named(NamedKey::ArrowDown)),
                        );
                    }
                    return Some(Some(Cmd::Redraw));
                }
                Key::Named(NamedKey::Enter) => {
                    let index = model.ui.cursor_overlay?.selected;
                    return Some(update(
                        model,
                        Msg::ContextMenu(token::messages::ContextMenuMsg::ActivateItem { index }),
                    ));
                }
                Key::Named(NamedKey::Escape) => {
                    model.ui.cursor_overlay = None;
                    model.ui.context_menu = None;
                    return Some(Some(Cmd::Redraw));
                }
                _ => {}
            }
        }
        model.ui.cursor_overlay = None;
        model.ui.context_menu = None;
        Some(Some(Cmd::Redraw))
    }
}

/// A text-editing action expressed independently of which target (modal input
/// vs. CSV cell editor) it will be dispatched to.
///
/// `handle_modal_key` and `handle_csv_edit_key` handle a near-identical set of
/// keystrokes for cursor movement, selection, clipboard, and character entry;
/// they differ only in which `Msg` variant each action maps to. This enum
/// captures "what the keystroke means" once, so that meaning isn't duplicated
/// across both match blocks.
#[derive(Debug, Clone, PartialEq)]
enum TextEditingKeyAction {
    MoveLeft { extend: bool },
    MoveRight { extend: bool },
    MoveWordLeft { extend: bool },
    MoveWordRight { extend: bool },
    MoveHome { extend: bool },
    MoveEnd { extend: bool },
    SelectAll,
    Copy,
    Cut,
    Paste,
    DeleteWordBackward,
    DeleteBackward,
    DeleteForward,
    InsertText(String),
}

/// Classify a keystroke into a `TextEditingKeyAction`, if it maps to one of
/// the movement/selection/clipboard/insertion behaviors shared by the modal
/// input and CSV cell editor.
///
/// Keys with target-specific behavior (Escape, Enter, Tab, Up/Down, Cmd+Z,
/// alt+Delete word-forward) are intentionally NOT handled here - those are
/// matched directly in `handle_modal_key` / `handle_csv_edit_key` before
/// falling back to this classifier.
fn classify_text_editing_key(key: &Key, modifiers: KeyModifiers) -> Option<TextEditingKeyAction> {
    use TextEditingKeyAction::*;

    let KeyModifiers {
        ctrl,
        shift,
        alt,
        logo,
    } = modifiers;

    match key {
        // Word navigation with selection (Shift+Option+Arrow)
        Key::Named(NamedKey::ArrowLeft) if shift && alt => Some(MoveWordLeft { extend: true }),
        Key::Named(NamedKey::ArrowRight) if shift && alt => Some(MoveWordRight { extend: true }),

        // Word navigation (Option/Alt + Arrow)
        Key::Named(NamedKey::ArrowLeft) if alt => Some(MoveWordLeft { extend: false }),
        Key::Named(NamedKey::ArrowRight) if alt => Some(MoveWordRight { extend: false }),

        // Cursor left/right with selection (Shift+Arrow)
        Key::Named(NamedKey::ArrowLeft) if shift => Some(MoveLeft { extend: true }),
        Key::Named(NamedKey::ArrowRight) if shift => Some(MoveRight { extend: true }),

        // Cursor left/right
        Key::Named(NamedKey::ArrowLeft) => Some(MoveLeft { extend: false }),
        Key::Named(NamedKey::ArrowRight) => Some(MoveRight { extend: false }),

        // Home/End with selection (Shift+Home/End)
        Key::Named(NamedKey::Home) if shift => Some(MoveHome { extend: true }),
        Key::Named(NamedKey::End) if shift => Some(MoveEnd { extend: true }),

        // Home/End (also Cmd+Left/Right on Mac)
        Key::Named(NamedKey::Home) => Some(MoveHome { extend: false }),
        Key::Named(NamedKey::End) => Some(MoveEnd { extend: false }),

        // Select all (Cmd+A)
        Key::Character(s) if logo && s.eq_ignore_ascii_case("a") => Some(SelectAll),

        // Copy (Cmd+C)
        Key::Character(s) if logo && s.eq_ignore_ascii_case("c") => Some(Copy),

        // Cut (Cmd+X)
        Key::Character(s) if logo && s.eq_ignore_ascii_case("x") => Some(Cut),

        // Paste (Cmd+V)
        Key::Character(s) if logo && s.eq_ignore_ascii_case("v") => Some(Paste),

        // Word deletion (Option/Alt + Backspace)
        Key::Named(NamedKey::Backspace) if alt => Some(DeleteWordBackward),

        // Backspace: delete character
        Key::Named(NamedKey::Backspace) => Some(DeleteBackward),

        // Delete key: delete forward
        // (alt+Delete word-forward-deletion, where supported, is special-cased
        // by the caller before this classifier runs)
        Key::Named(NamedKey::Delete) => Some(DeleteForward),

        // Character input (only when no Ctrl/Cmd modifiers)
        Key::Character(s) if !(ctrl || logo) => Some(InsertText(s.to_string())),

        // Space (without modifiers)
        Key::Named(NamedKey::Space) if !(ctrl || logo) => Some(InsertText(" ".to_string())),

        _ => None,
    }
}

/// Dispatch a `TextEditingKeyAction` to the modal input's `ModalMsg` variants.
fn dispatch_modal_text_edit(model: &mut AppModel, action: TextEditingKeyAction) -> Option<Cmd> {
    use TextEditingKeyAction::*;

    // Caret stays solid while in motion, same as the editor's
    // per-edit/per-move reset.
    model.ui.reset_cursor_blink();

    match action {
        MoveLeft { extend: false } => {
            update(model, Msg::Ui(UiMsg::Modal(ModalMsg::MoveCursorLeft)))
        }
        MoveLeft { extend: true } => update(
            model,
            Msg::Ui(UiMsg::Modal(ModalMsg::MoveCursorLeftWithSelection)),
        ),
        MoveRight { extend: false } => {
            update(model, Msg::Ui(UiMsg::Modal(ModalMsg::MoveCursorRight)))
        }
        MoveRight { extend: true } => update(
            model,
            Msg::Ui(UiMsg::Modal(ModalMsg::MoveCursorRightWithSelection)),
        ),
        MoveWordLeft { extend: false } => {
            update(model, Msg::Ui(UiMsg::Modal(ModalMsg::MoveCursorWordLeft)))
        }
        MoveWordLeft { extend: true } => update(
            model,
            Msg::Ui(UiMsg::Modal(ModalMsg::MoveCursorWordLeftWithSelection)),
        ),
        MoveWordRight { extend: false } => {
            update(model, Msg::Ui(UiMsg::Modal(ModalMsg::MoveCursorWordRight)))
        }
        MoveWordRight { extend: true } => update(
            model,
            Msg::Ui(UiMsg::Modal(ModalMsg::MoveCursorWordRightWithSelection)),
        ),
        MoveHome { extend: false } => {
            update(model, Msg::Ui(UiMsg::Modal(ModalMsg::MoveCursorHome)))
        }
        MoveHome { extend: true } => update(
            model,
            Msg::Ui(UiMsg::Modal(ModalMsg::MoveCursorHomeWithSelection)),
        ),
        MoveEnd { extend: false } => update(model, Msg::Ui(UiMsg::Modal(ModalMsg::MoveCursorEnd))),
        MoveEnd { extend: true } => update(
            model,
            Msg::Ui(UiMsg::Modal(ModalMsg::MoveCursorEndWithSelection)),
        ),
        SelectAll => update(model, Msg::Ui(UiMsg::Modal(ModalMsg::SelectAll))),
        Copy => update(model, Msg::Ui(UiMsg::Modal(ModalMsg::Copy))),
        Cut => update(model, Msg::Ui(UiMsg::Modal(ModalMsg::Cut))),
        Paste => update(model, Msg::Ui(UiMsg::Modal(ModalMsg::Paste))),
        DeleteWordBackward => update(model, Msg::Ui(UiMsg::Modal(ModalMsg::DeleteWordBackward))),
        DeleteBackward => update(model, Msg::Ui(UiMsg::Modal(ModalMsg::DeleteBackward))),
        DeleteForward => update(model, Msg::Ui(UiMsg::Modal(ModalMsg::DeleteForward))),
        InsertText(s) => {
            let mut cmd = None;
            for ch in s.chars() {
                cmd = update(model, Msg::Ui(UiMsg::Modal(ModalMsg::InsertChar(ch)))).or(cmd);
            }
            cmd
        }
    }
}

/// Dispatch a `TextEditingKeyAction` to the CSV cell editor's `CsvMsg` variants.
fn dispatch_csv_text_edit(model: &mut AppModel, action: TextEditingKeyAction) -> Option<Cmd> {
    use TextEditingKeyAction::*;

    match action {
        MoveLeft { extend: false } => update(model, Msg::Csv(CsvMsg::EditCursorLeft)),
        MoveLeft { extend: true } => update(model, Msg::Csv(CsvMsg::EditCursorLeftWithSelection)),
        MoveRight { extend: false } => update(model, Msg::Csv(CsvMsg::EditCursorRight)),
        MoveRight { extend: true } => update(model, Msg::Csv(CsvMsg::EditCursorRightWithSelection)),
        MoveWordLeft { extend: false } => update(model, Msg::Csv(CsvMsg::EditCursorWordLeft)),
        MoveWordLeft { extend: true } => {
            update(model, Msg::Csv(CsvMsg::EditCursorWordLeftWithSelection))
        }
        MoveWordRight { extend: false } => update(model, Msg::Csv(CsvMsg::EditCursorWordRight)),
        MoveWordRight { extend: true } => {
            update(model, Msg::Csv(CsvMsg::EditCursorWordRightWithSelection))
        }
        MoveHome { extend: false } => update(model, Msg::Csv(CsvMsg::EditCursorHome)),
        MoveHome { extend: true } => update(model, Msg::Csv(CsvMsg::EditCursorHomeWithSelection)),
        MoveEnd { extend: false } => update(model, Msg::Csv(CsvMsg::EditCursorEnd)),
        MoveEnd { extend: true } => update(model, Msg::Csv(CsvMsg::EditCursorEndWithSelection)),
        SelectAll => update(model, Msg::Csv(CsvMsg::EditSelectAll)),
        Copy => update(model, Msg::Csv(CsvMsg::EditCopy)),
        Cut => update(model, Msg::Csv(CsvMsg::EditCut)),
        Paste => update(model, Msg::Csv(CsvMsg::EditPaste)),
        DeleteWordBackward => update(model, Msg::Csv(CsvMsg::EditDeleteWordBackward)),
        DeleteBackward => update(model, Msg::Csv(CsvMsg::EditDeleteBackward)),
        DeleteForward => update(model, Msg::Csv(CsvMsg::EditDeleteForward)),
        InsertText(s) => {
            let mut cmd = None;
            for ch in s.chars() {
                cmd = update(model, Msg::Csv(CsvMsg::EditInsertChar(ch))).or(cmd);
            }
            cmd
        }
    }
}

/// Find navigation precedes ordinary editor bindings, but not popup dismissal.
pub(super) fn find_editor_key(
    model: &AppModel,
    key: &Key,
    modifiers: KeyModifiers,
) -> Option<UiMsg> {
    if model.ui.has_modal()
        || model.ui.focus != FocusTarget::Editor
        || model.find_bar_inset().is_none()
    {
        return None;
    }
    match key {
        Key::Named(NamedKey::Escape) => Some(UiMsg::CloseFind),
        Key::Named(NamedKey::F3) => Some(UiMsg::Modal(if modifiers.shift {
            ModalMsg::FindPrevious
        } else {
            ModalMsg::FindNext
        })),
        _ => None,
    }
}

/// Find fields capture text input, but never turn the editor into a modal.
fn handle_find_key(
    model: &mut AppModel,
    key: Key,
    physical_key: winit::keyboard::PhysicalKey,
    modifiers: KeyModifiers,
) -> Option<Cmd> {
    let KeyModifiers {
        shift,
        alt,
        ctrl,
        logo,
    } = modifiers;
    let primary = if cfg!(target_os = "macos") {
        logo
    } else {
        ctrl
    };
    // Find/Replace option toggles (find-enhancements.md Phase 5): ⌥⌘C
    // case, ⌥⌘W whole word, ⌥⌘R regex, ⌥⌘L selection scope. Matched on
    // the physical key because Option composes the logical character
    // on macOS ("ç", "∑", "®", "¬").
    if primary && alt {
        use winit::keyboard::{KeyCode, PhysicalKey};
        let toggle = match physical_key {
            PhysicalKey::Code(KeyCode::KeyC) => Some(ModalMsg::ToggleFindReplaceCaseSensitive),
            PhysicalKey::Code(KeyCode::KeyW) => Some(ModalMsg::ToggleFindReplaceWholeWord),
            PhysicalKey::Code(KeyCode::KeyR) => Some(ModalMsg::ToggleFindReplaceRegex),
            PhysicalKey::Code(KeyCode::KeyL) => Some(ModalMsg::ToggleFindReplaceSelectionOnly),
            _ => None,
        };
        if let Some(msg) = toggle {
            return update(model, Msg::Ui(UiMsg::Modal(msg)));
        }
    }

    let msg = match key {
        Key::Named(NamedKey::Escape) => return update(model, Msg::Ui(UiMsg::CloseFind)),
        Key::Named(NamedKey::Enter)
            if primary && model.ui.find_bar.as_ref().is_some_and(|s| s.replace_mode) =>
        {
            ModalMsg::ReplaceAll
        }
        Key::Named(NamedKey::Enter) if shift => ModalMsg::FindPrevious,
        Key::Named(NamedKey::Enter) => {
            if model.ui.find_bar.as_ref().is_some_and(|s| {
                s.replace_mode && s.focused_field == token::model::FindReplaceField::Replace
            }) {
                ModalMsg::ReplaceAndFindNext
            } else {
                ModalMsg::FindNext
            }
        }
        Key::Named(NamedKey::F3) if shift => ModalMsg::FindPrevious,
        Key::Named(NamedKey::F3) => ModalMsg::FindNext,
        Key::Named(NamedKey::Tab) => {
            if model.ui.find_bar.as_ref().is_some_and(|s| s.replace_mode) {
                ModalMsg::ToggleFindReplaceField
            } else {
                model.ui.focus_editor();
                return Some(Cmd::Redraw);
            }
        }
        _ => {
            return classify_text_editing_key(&key, modifiers)
                .and_then(|action| dispatch_modal_text_edit(model, action))
                .or(Some(Cmd::Redraw))
        }
    };
    update(model, Msg::Ui(UiMsg::Modal(msg)))
}

/// Handle keyboard input when a modal is active.
///
/// This captures focus and routes keys to the modal instead of the editor.
fn handle_modal_key(
    model: &mut AppModel,
    key: Key,
    _physical_key: winit::keyboard::PhysicalKey,
    modifiers: KeyModifiers,
) -> Option<Cmd> {
    let KeyModifiers {
        shift, alt, logo, ..
    } = modifiers;

    if matches!(&model.ui.active_modal, Some(ModalState::Settings(state)) if state.editing_field())
    {
        let primary = if cfg!(target_os = "macos") {
            logo
        } else {
            modifiers.ctrl
        };
        let message = match &key {
            Key::Named(NamedKey::ArrowUp) if !alt && !primary => {
                Some(token::messages::SettingsMsg::MoveFieldCursor {
                    down: false,
                    extend: shift,
                })
            }
            Key::Named(NamedKey::ArrowDown) if !alt && !primary => {
                Some(token::messages::SettingsMsg::MoveFieldCursor {
                    down: true,
                    extend: shift,
                })
            }
            Key::Character(text) if primary && text.eq_ignore_ascii_case("z") => {
                Some(token::messages::SettingsMsg::UndoField { redo: shift })
            }
            _ => None,
        };
        if let Some(message) = message {
            return update(model, Msg::Ui(UiMsg::Settings(message)));
        }
    }

    match key {
        // Escape: close modal
        Key::Named(NamedKey::Escape) => update(model, Msg::Ui(UiMsg::Modal(ModalMsg::Close))),

        // Cmd+.: toggle pin on the selected row (Recent Files only —
        // ModalMsg::TogglePin is a no-op for every other modal).
        Key::Character(ref s) if logo && s.as_str() == "." => {
            update(model, Msg::Ui(UiMsg::Modal(ModalMsg::TogglePin)))
        }

        // Enter: confirm modal action
        Key::Named(NamedKey::Enter) => update(model, Msg::Ui(UiMsg::Modal(ModalMsg::Confirm))),

        // Tab/Shift+Tab: Search Everywhere tab cycling on the command
        // palette (overlay-surface.md Phase 4); Find/Replace field toggle
        // otherwise (a no-op elsewhere, same guard
        // `ModalMsg::ToggleFindReplaceField`'s handler already has).
        Key::Named(NamedKey::Tab) if !shift => {
            if matches!(
                model.ui.active_modal,
                Some(ModalState::CommandPalette(_) | ModalState::Settings(_))
            ) {
                update(model, Msg::Ui(UiMsg::Modal(ModalMsg::NextTab)))
            } else {
                Some(Cmd::Redraw)
            }
        }
        Key::Named(NamedKey::Tab) if shift => {
            if matches!(
                model.ui.active_modal,
                Some(ModalState::CommandPalette(_) | ModalState::Settings(_))
            ) {
                update(model, Msg::Ui(UiMsg::Modal(ModalMsg::PrevTab)))
            } else {
                Some(Cmd::Redraw)
            }
        }

        // Arrow Up/Down for navigation in modal lists (only without modifiers)
        Key::Named(NamedKey::ArrowUp) if !shift && !alt => {
            update(model, Msg::Ui(UiMsg::Modal(ModalMsg::SelectPrevious)))
        }
        Key::Named(NamedKey::ArrowDown) if !shift && !alt => {
            update(model, Msg::Ui(UiMsg::Modal(ModalMsg::SelectNext)))
        }

        // PageUp/PageDown page the command palette by a full visible page
        // (Home/End stay bound to the input caret via
        // `classify_text_editing_key` below — overlay-surface.md Key routing).
        Key::Named(NamedKey::PageUp) if !shift && !alt => {
            update(model, Msg::Ui(UiMsg::Modal(ModalMsg::PageUp)))
        }
        Key::Named(NamedKey::PageDown) if !shift && !alt => {
            update(model, Msg::Ui(UiMsg::Modal(ModalMsg::PageDown)))
        }

        // Movement / selection / clipboard / insertion shared with CSV cell editing
        _ => match classify_text_editing_key(&key, modifiers) {
            Some(action) => dispatch_modal_text_edit(model, action),
            // Block all other keys when modal is active (consume but don't act)
            None => Some(Cmd::Redraw),
        },
    }
}

/// Handle keyboard input when editing a CSV cell
///
/// This captures focus and routes keys to the cell editor instead of the normal editor.
fn handle_csv_edit_key(model: &mut AppModel, key: Key, modifiers: KeyModifiers) -> Option<Cmd> {
    let KeyModifiers {
        ctrl,
        shift,
        alt,
        logo,
    } = modifiers;

    match key {
        // Escape: cancel edit
        Key::Named(NamedKey::Escape) => update(model, Msg::Csv(CsvMsg::CancelEdit)),

        // Enter: confirm edit and move down
        Key::Named(NamedKey::Enter) => {
            let cmd = update(model, Msg::Csv(CsvMsg::ConfirmEdit));
            update(model, Msg::Csv(CsvMsg::MoveDown));
            cmd
        }

        // Tab: confirm edit and move to next cell
        Key::Named(NamedKey::Tab) => {
            update(model, Msg::Csv(CsvMsg::ConfirmEdit));
            update(model, Msg::Csv(CsvMsg::NextCell))
        }

        // === Undo/Redo (Cmd+Z / Cmd+Shift+Z) ===
        Key::Character(ref s) if logo && s.eq_ignore_ascii_case("z") => {
            if shift {
                update(model, Msg::Csv(CsvMsg::EditRedo))
            } else {
                update(model, Msg::Csv(CsvMsg::EditUndo))
            }
        }

        // Arrow Up/Down: confirm edit and navigate (CSV-specific: no equivalent
        // in modal input, which uses SelectPrevious/SelectNext instead)
        Key::Named(NamedKey::ArrowUp) => {
            update(model, Msg::Csv(CsvMsg::ConfirmEdit));
            update(model, Msg::Csv(CsvMsg::MoveUp))
        }
        Key::Named(NamedKey::ArrowDown) => {
            update(model, Msg::Csv(CsvMsg::ConfirmEdit));
            update(model, Msg::Csv(CsvMsg::MoveDown))
        }

        // Word deletion forward (Option+Delete) - CSV-specific, modal input has
        // no DeleteWordForward equivalent
        Key::Named(NamedKey::Delete) if alt => {
            update(model, Msg::Csv(CsvMsg::EditDeleteWordForward))
        }

        // CSV-specific: unlike modal input, Ctrl/Cmd+Left/Right is not bound to
        // any cell-editing movement action here, so it falls through to the
        // catch-all instead of reaching the shared movement classification
        // (which does not itself check ctrl/logo for arrow-key movement).
        Key::Named(NamedKey::ArrowLeft) | Key::Named(NamedKey::ArrowRight) if ctrl || logo => {
            Some(Cmd::Redraw)
        }

        // Movement / selection / clipboard / insertion shared with modal editing
        _ => match classify_text_editing_key(&key, modifiers) {
            Some(action) => dispatch_csv_text_edit(model, action),
            // Block all other keys when editing (consume but don't act)
            None => Some(Cmd::Redraw),
        },
    }
}

// =============================================================================
// Sidebar Focus Handling
// =============================================================================

/// Check if the sidebar file tree has keyboard focus
fn is_sidebar_focused(model: &AppModel) -> bool {
    use token::model::FocusTarget;
    matches!(model.ui.focus, FocusTarget::Dock(DockPosition::Left))
}

/// Handle keyboard input when sidebar file tree is focused
fn handle_sidebar_key(model: &mut AppModel, key: &Key, ctrl: bool) -> Option<Cmd> {
    match key {
        // Arrow Up/Down: navigate file tree
        Key::Named(NamedKey::ArrowUp) => {
            update(model, Msg::Workspace(WorkspaceMsg::SelectPrevious))
        }
        Key::Named(NamedKey::ArrowDown) => update(model, Msg::Workspace(WorkspaceMsg::SelectNext)),

        // Arrow Right: expand folder or move into children
        Key::Named(NamedKey::ArrowRight) => {
            if let Some(workspace) = &model.workspace {
                if let Some(path) = &workspace.selected_item {
                    if path.is_dir() && !workspace.is_expanded(path) {
                        // Expand the folder
                        let path_clone = path.clone();
                        return update(
                            model,
                            Msg::Workspace(WorkspaceMsg::ExpandFolder(path_clone)),
                        );
                    }
                }
            }
            // If already expanded or is a file, move to next item
            update(model, Msg::Workspace(WorkspaceMsg::SelectNext))
        }

        // Arrow Left: collapse folder or jump to parent
        // Standard file tree behavior:
        // - On expanded folder: collapse it
        // - On collapsed folder or file: jump to parent folder
        Key::Named(NamedKey::ArrowLeft) => {
            if let Some(workspace) = &model.workspace {
                if let Some(path) = &workspace.selected_item {
                    if path.is_dir() && workspace.is_expanded(path) {
                        // Collapse the folder
                        let path_clone = path.clone();
                        return update(
                            model,
                            Msg::Workspace(WorkspaceMsg::CollapseFolder(path_clone)),
                        );
                    }
                }
            }
            // If already collapsed or is a file, jump to parent folder
            update(model, Msg::Workspace(WorkspaceMsg::SelectParent))
        }

        // Enter: open file or toggle folder
        Key::Named(NamedKey::Enter) => update(model, Msg::Workspace(WorkspaceMsg::OpenOrToggle)),

        // Space: toggle folder expansion (files do nothing)
        Key::Named(NamedKey::Space) => {
            if let Some(workspace) = &model.workspace {
                if let Some(path) = workspace.selected_item.clone() {
                    if path.is_dir() {
                        return update(model, Msg::Workspace(WorkspaceMsg::ToggleFolder(path)));
                    }
                }
            }
            Some(Cmd::Redraw)
        }

        // Escape: return focus to editor
        Key::Named(NamedKey::Escape) => {
            model.ui.focus_editor();
            Some(Cmd::Redraw)
        }

        // Cmd+R / Ctrl+R: refresh file tree
        Key::Character(ref s) if (ctrl || cfg!(target_os = "macos")) && s == "r" => {
            update(model, Msg::Workspace(WorkspaceMsg::Refresh))
        }

        // Don't consume other keys - let them fall through to normal handling
        _ => None,
    }
}

fn is_panel_dock_focused(model: &AppModel, panel_id: PanelId) -> bool {
    model
        .dock_layout
        .active_panel_position(panel_id)
        .is_some_and(|position| model.ui.focused_dock() == Some(position))
}

/// Check if the outline panel has keyboard focus.
pub(crate) fn is_outline_dock_focused(model: &AppModel) -> bool {
    is_panel_dock_focused(model, PanelId::Outline)
}

/// Handle keyboard input when outline panel is focused
fn handle_outline_dock_key(model: &mut AppModel, key: &Key) -> Option<Cmd> {
    match key {
        Key::Named(NamedKey::ArrowUp) => update(model, Msg::Outline(OutlineMsg::SelectPrevious)),
        Key::Named(NamedKey::ArrowDown) => update(model, Msg::Outline(OutlineMsg::SelectNext)),
        Key::Named(NamedKey::ArrowRight) => update(model, Msg::Outline(OutlineMsg::ExpandSelected)),
        Key::Named(NamedKey::ArrowLeft) => {
            update(model, Msg::Outline(OutlineMsg::CollapseSelected))
        }
        Key::Named(NamedKey::Enter) => update(model, Msg::Outline(OutlineMsg::OpenSelected)),
        Key::Named(NamedKey::Escape) => {
            model.ui.focus_editor();
            Some(Cmd::Redraw)
        }
        _ => None,
    }
}

/// Check if the problems panel has keyboard focus.
pub(crate) fn is_problems_dock_focused(model: &AppModel) -> bool {
    is_panel_dock_focused(model, PanelId::PROBLEMS)
}

pub(crate) fn is_usages_dock_focused(model: &AppModel) -> bool {
    is_panel_dock_focused(model, PanelId::Usages)
}

fn handle_usages_dock_key(model: &mut AppModel, key: &Key) -> Option<Cmd> {
    use token::messages::UsagesMsg;
    let message = match key {
        Key::Named(NamedKey::ArrowUp) => UsagesMsg::Select {
            delta: -1,
            page: false,
        },
        Key::Named(NamedKey::ArrowDown) => UsagesMsg::Select {
            delta: 1,
            page: false,
        },
        Key::Named(NamedKey::PageUp) => UsagesMsg::Select {
            delta: -1,
            page: true,
        },
        Key::Named(NamedKey::PageDown) => UsagesMsg::Select {
            delta: 1,
            page: true,
        },
        Key::Named(NamedKey::ArrowLeft) => UsagesMsg::SetExpanded(false),
        Key::Named(NamedKey::ArrowRight) => UsagesMsg::SetExpanded(true),
        Key::Named(NamedKey::Enter) => UsagesMsg::OpenSelected,
        Key::Named(NamedKey::Escape) => {
            model.ui.focus_editor();
            return Some(Cmd::Redraw);
        }
        _ => return None,
    };
    update(model, Msg::Usages(message))
}

/// Handle keyboard input when the problems panel is focused. Left/Right/
/// Enter on a `File` row toggle its group; Enter on a `Diagnostic` row
/// jumps to it (outline's collapsible-node key pattern, flattened).
fn handle_problems_dock_key(model: &mut AppModel, key: &Key) -> Option<Cmd> {
    use token::update::problems::{problems_rows, ProblemsRow};

    match key {
        Key::Named(NamedKey::ArrowUp) => update(model, Msg::Problems(ProblemsMsg::SelectPrevious)),
        Key::Named(NamedKey::ArrowDown) => update(model, Msg::Problems(ProblemsMsg::SelectNext)),
        Key::Named(NamedKey::ArrowLeft) | Key::Named(NamedKey::ArrowRight) => {
            let is_file_row = model
                .problems_panel
                .selected_index
                .and_then(|idx| problems_rows(model).get(idx).cloned())
                .is_some_and(|row| matches!(row, ProblemsRow::File { .. }));
            if is_file_row {
                update(model, Msg::Problems(ProblemsMsg::ToggleGroup))
            } else {
                None
            }
        }
        Key::Named(NamedKey::Enter) => {
            let selected_row = model
                .problems_panel
                .selected_index
                .and_then(|idx| problems_rows(model).get(idx).cloned());
            match selected_row {
                Some(ProblemsRow::File { .. }) => {
                    update(model, Msg::Problems(ProblemsMsg::ToggleGroup))
                }
                Some(ProblemsRow::Diagnostic { .. }) => {
                    update(model, Msg::Problems(ProblemsMsg::OpenSelected))
                }
                None => None,
            }
        }
        Key::Named(NamedKey::Escape) => {
            model.ui.focus_editor();
            Some(Cmd::Redraw)
        }
        _ => None,
    }
}

/// Check if the terminal panel has keyboard focus.
pub(crate) fn is_terminal_dock_focused(model: &AppModel) -> bool {
    is_panel_dock_focused(model, PanelId::TERMINAL)
}

/// Handle keyboard input when the terminal panel is focused.
fn handle_terminal_dock_key(
    model: &mut AppModel,
    key: &Key,
    modifiers: KeyModifiers,
) -> Option<Cmd> {
    let copy_modifier = if cfg!(target_os = "macos") {
        modifiers.logo && !modifiers.ctrl && !modifiers.alt
    } else {
        modifiers.ctrl && modifiers.shift && !modifiers.alt
    };
    if copy_modifier && matches!(key, Key::Character(s) if s.eq_ignore_ascii_case("c")) {
        return update(model, Msg::Terminal(TerminalMsg::CopySelection));
    }
    if matches!(key, Key::Named(NamedKey::Escape)) {
        model.ui.focus_editor();
        return Some(Cmd::Redraw);
    }

    if modifiers.logo {
        if let Key::Character(s) = key {
            if s.eq_ignore_ascii_case("v") {
                return Some(Cmd::RequestClipboardPaste);
            }
        }
    }

    if modifiers.shift {
        match key {
            Key::Named(NamedKey::PageUp) => {
                let lines = model
                    .terminal
                    .active_session()
                    .map(|session| session.size.0.saturating_sub(1).max(1))?;
                return update(model, Msg::Terminal(TerminalMsg::ScrollUp(lines)));
            }
            Key::Named(NamedKey::PageDown) => {
                let lines = model
                    .terminal
                    .active_session()
                    .map(|session| session.size.0.saturating_sub(1).max(1))?;
                return update(model, Msg::Terminal(TerminalMsg::ScrollDown(lines)));
            }
            _ => {}
        }
    }

    let session_id = model.terminal.active_session().map(|session| session.id)?;
    let terminal_modifiers = TerminalKeyModifiers {
        ctrl: modifiers.ctrl,
        shift: modifiers.shift,
        alt: modifiers.alt,
        logo: modifiers.logo,
    };
    let bytes = translate_key(key, terminal_modifiers)?;

    update(
        model,
        Msg::Terminal(TerminalMsg::WriteToPty { session_id, bytes }),
    )
}

/// If the focused editor is a binary placeholder tab, return its path
fn get_binary_placeholder_path(model: &AppModel) -> Option<std::path::PathBuf> {
    let editor = model.editor_area.focused_editor()?;
    if let token::model::TabContent::BinaryPlaceholder(ref state) = editor.tab_content {
        Some(state.path.clone())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn settings_form_keyboard_edits_multiline_draft_without_touching_document() {
        let mut model = AppModel::new(1000, 800, 1.0);
        let before = model.document().buffer.to_string();
        update(
            &mut model,
            Msg::Ui(UiMsg::ToggleModal(token::model::ModalId::Settings)),
        );
        update(
            &mut model,
            Msg::Ui(UiMsg::Modal(ModalMsg::SetInput(
                "rust-analyzer executable".into(),
            ))),
        );
        update(
            &mut model,
            Msg::Ui(UiMsg::Modal(ModalMsg::ChooseSetting { row: 0, choice: 0 })),
        );
        let arguments_row = match &model.ui.active_modal {
            Some(ModalState::Settings(state)) => state
                .filtered_rows()
                .position(|(name, _)| name == "Arguments (JSON / YAML list)")
                .expect("the server form exposes its multiline arguments field"),
            _ => panic!("expected Settings"),
        };
        update(
            &mut model,
            Msg::Ui(UiMsg::Modal(ModalMsg::ActivateRow(arguments_row))),
        );
        update(
            &mut model,
            Msg::Ui(UiMsg::Modal(ModalMsg::SetInput("one\nthree".into()))),
        );
        let plain = KeyModifiers::default();
        let primary = KeyModifiers {
            logo: cfg!(target_os = "macos"),
            ctrl: !cfg!(target_os = "macos"),
            ..plain
        };
        let mut press = |key, modifiers, expected: &str| {
            handle_key(
                &mut model,
                key,
                PhysicalKey::Code(KeyCode::KeyA),
                modifiers,
                false,
            );
            assert!(
                matches!(&model.ui.active_modal, Some(ModalState::Settings(state)) if state.input() == expected && state.selected_index() == arguments_row)
            );
            assert_eq!(model.document().buffer.to_string(), before);
        };
        press(Key::Named(NamedKey::ArrowUp), plain, "one\nthree");
        press(Key::Character("!".into()), plain, "one!\nthree");
        press(Key::Character("z".into()), primary, "one\nthree");
        press(
            Key::Character("z".into()),
            KeyModifiers {
                shift: true,
                ..primary
            },
            "one!\nthree",
        );
        press(Key::Named(NamedKey::Enter), plain, "one!\n\nthree");
        press(
            Key::Named(NamedKey::ArrowDown),
            KeyModifiers {
                shift: true,
                ..plain
            },
            "one!\n\nthree",
        );
        press(Key::Named(NamedKey::Backspace), plain, "one!\nthree");
    }

    #[test]
    fn shortcut_keys_do_not_turn_alt_chords_into_double_taps() {
        let mut gesture = super::OptionKeyGesture::default();
        gesture.on_press();
        gesture.on_other_key(); // Alt+K, not a bare Alt tap.
        gesture.on_release();
        gesture.on_press();
        assert!(!gesture.double_tapped);
        gesture.on_release();
        gesture.on_press(); // A real second bare tap.
        assert!(gesture.double_tapped);
        gesture.on_other_key(); // Its arrow key keeps the gesture active.
        assert!(gesture.double_tapped);
        gesture.on_release();
        assert!(!gesture.double_tapped);
    }

    #[test]
    fn settings_keymap_capture_consumes_shortcuts_and_ime_text_without_editing() {
        use token::keymap::preferences::KeymapSnapshot;
        use token::settings::keymap::Capture;
        let mut model = AppModel::new(800, 600, 1.0);
        model.ui.open_modal(ModalState::Settings(
            token::settings::SettingsState::default(),
        ));
        update(
            &mut model,
            Msg::Ui(UiMsg::Modal(ModalMsg::ActivateTab(
                token::settings::CategoryId::Keymap.index(),
            ))),
        );
        let Some(ModalState::Settings(state)) = &mut model.ui.active_modal else {
            panic!("settings")
        };
        state.keymap.snapshot = Some(KeymapSnapshot::parse(None).unwrap());
        state.keymap.capture = Some(Capture {
            original: None,
            command: token::keymap::Command::SaveFile,
            strokes: Vec::new(),
            literal_next: false,
        });
        let before = model.document().buffer.to_string();
        for key in [
            Key::Character("q".into()),
            Key::Named(NamedKey::F24),
            Key::Named(NamedKey::Tab),
            Key::Character("多字".into()),
        ] {
            assert!(matches!(
                handle_key(
                    &mut model,
                    key,
                    PhysicalKey::Code(KeyCode::KeyQ),
                    KeyModifiers {
                        logo: true,
                        ..KeyModifiers::default()
                    },
                    false
                ),
                Some(Cmd::Redraw)
            ));
        }
        let Some(ModalState::Settings(state)) = &model.ui.active_modal else {
            panic!("settings")
        };
        let capture = state.keymap.capture.as_ref().unwrap();
        assert_eq!(
            capture.strokes.len(),
            3,
            "multi-character commits are not shortcut keys"
        );
        assert_eq!(capture.strokes[0].key, token::keymap::KeyCode::Char('q'));
        assert_eq!(capture.strokes[1].key, token::keymap::KeyCode::F(24));
        assert_eq!(capture.strokes[2].key, token::keymap::KeyCode::Tab);
        assert_eq!(model.document().buffer.to_string(), before);
        assert!(state.input().is_empty());
        #[cfg(debug_assertions)]
        {
            handle_key(
                &mut model,
                Key::Named(NamedKey::F2),
                PhysicalKey::Code(KeyCode::F2),
                KeyModifiers::default(),
                false,
            );
            let Some(ModalState::Settings(state)) = &model.ui.active_modal else {
                panic!("settings")
            };
            assert_eq!(state.keymap.capture.as_ref().unwrap().strokes.len(), 3);
            assert!(state.keymap.status.contains("reserved by debug tools"));
        }
    }

    use std::sync::mpsc;

    use super::*;
    use token::model::FocusTarget;
    use token::terminal::{PtyHandle, TerminalSession};
    use winit::keyboard::{KeyCode, PhysicalKey};

    #[cfg(any(test, debug_assertions))]
    fn focused_terminal_model() -> (AppModel, mpsc::Receiver<Vec<u8>>) {
        let mut model = AppModel::new(800, 600, 1.0);
        model.dock_layout.bottom.activate(PanelId::TERMINAL);
        model.ui.focus_dock(DockPosition::Bottom);

        let (pty, pty_rx) = PtyHandle::new_for_test();
        let (msg_tx, _msg_rx) = mpsc::channel();
        model
            .terminal
            .sessions
            .push(TerminalSession::new(7, 24, 80, pty, msg_tx));

        (model, pty_rx)
    }

    #[test]
    fn option_command_letters_toggle_find_options_in_the_bar() {
        use token::model::FindReplaceState;
        let mut model = AppModel::new(800, 600, 1.0);
        model.ui.open_find(FindReplaceState::default());
        let mods = KeyModifiers {
            ctrl: !cfg!(target_os = "macos"),
            shift: false,
            alt: true,
            logo: cfg!(target_os = "macos"),
        };
        let press = |model: &mut AppModel, logical: &str, code: KeyCode| {
            handle_key(
                model,
                Key::Character(logical.into()),
                PhysicalKey::Code(code),
                mods,
                false,
            );
        };
        // Option composes the logical character on macOS; the physical key decides.
        press(&mut model, "ç", KeyCode::KeyC);
        press(&mut model, "∑", KeyCode::KeyW);
        press(&mut model, "®", KeyCode::KeyR);
        let Some(state) = &model.ui.find_bar else {
            panic!("Find bar should stay open");
        };
        assert!(state.case_sensitive && state.whole_word && state.use_regex);
        assert!(!state.selection_only, "no selection: ⌥⌘L leaves scope off");

        press(&mut model, "ç", KeyCode::KeyC);
        let Some(state) = &model.ui.find_bar else {
            panic!("Find bar should stay open");
        };
        assert!(!state.case_sensitive, "second press toggles back");
        // A plain letter still types into the query.
        handle_key(
            &mut model,
            Key::Character("x".into()),
            PhysicalKey::Code(KeyCode::KeyX),
            KeyModifiers {
                ctrl: false,
                shift: false,
                alt: false,
                logo: false,
            },
            false,
        );
        let Some(state) = &model.ui.find_bar else {
            panic!("Find bar should stay open");
        };
        assert_eq!(state.query(), "x");
    }

    fn move_panel(model: &mut AppModel, panel_id: PanelId, from: DockPosition, to: DockPosition) {
        let source = model.dock_layout.dock_mut(from);
        source.panel_ids.retain(|&panel| panel != panel_id);
        source.active_index = (!source.panel_ids.is_empty()).then_some(0);
        let target = model.dock_layout.dock_mut(to);
        target.register_panel(panel_id);
        target.activate(panel_id);
        model.ui.focus_dock(to);
    }

    #[test]
    fn focused_panel_detection_follows_panels_between_docks() {
        let mut outline_model = AppModel::new(800, 600, 1.0);
        move_panel(
            &mut outline_model,
            PanelId::OUTLINE,
            DockPosition::Right,
            DockPosition::Bottom,
        );
        assert!(is_outline_dock_focused(&outline_model));

        let mut problems_model = AppModel::new(800, 600, 1.0);
        move_panel(
            &mut problems_model,
            PanelId::PROBLEMS,
            DockPosition::Bottom,
            DockPosition::Right,
        );
        assert!(is_problems_dock_focused(&problems_model));
    }

    #[test]
    fn usages_panel_keyboard_navigation_captures_text_and_follows_left_dock() {
        let mut model = AppModel::new(800, 600, 1.0);
        model.document_mut().buffer = "unchanged".into();
        model.usages_panel.items = vec![token::update::navigation::LocationItem {
            path: "/source.rs".into(),
            position: lsp_types::Position::new(0, 0),
            preview: "usage".into(),
            route_hint: None,
        }];
        model.usages_panel.selected_index = Some(1);
        move_panel(
            &mut model,
            PanelId::Usages,
            DockPosition::Bottom,
            DockPosition::Left,
        );
        let physical = winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::KeyA);
        handle_key(
            &mut model,
            Key::Character("x".into()),
            physical,
            KeyModifiers::default(),
            false,
        );
        assert_eq!(model.document().buffer.to_string(), "unchanged");
        handle_key(
            &mut model,
            Key::Named(NamedKey::ArrowDown),
            physical,
            KeyModifiers::default(),
            false,
        );
        assert_eq!(model.usages_panel.selected_index, Some(2));
        handle_key(
            &mut model,
            Key::Named(NamedKey::ArrowLeft),
            physical,
            KeyModifiers::default(),
            false,
        );
        assert_eq!(model.usages_panel.selected_index, Some(1));
        assert_eq!(model.usages_panel.rows().len(), 2);
        handle_key(
            &mut model,
            Key::Named(NamedKey::Escape),
            physical,
            KeyModifiers::default(),
            false,
        );
        assert_eq!(model.ui.focus, token::model::FocusTarget::Editor);
    }

    #[test]
    fn problems_dock_enter_on_a_diagnostic_row_jumps_through_the_editor() {
        use token::messages::Msg;
        use token::update::update;

        let dir = std::env::temp_dir().join("problems-input-jump-test");
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("target.rs");
        std::fs::write(&target, "a\nb\nc\n").unwrap();
        // The panel is current-file scoped: open the diagnosed file first,
        // then focus the dock (opening focuses the editor).
        let mut model = AppModel::with_document(
            800,
            600,
            1.0,
            token::model::Document::from_file(target.clone()).unwrap(),
        );
        model.dock_layout.bottom.activate(PanelId::PROBLEMS);
        model.ui.focus_dock(DockPosition::Bottom);
        model.lsp.diagnostics.insert(
            target.clone(),
            vec![lsp_types::Diagnostic {
                range: lsp_types::Range {
                    start: lsp_types::Position {
                        line: 2,
                        character: 0,
                    },
                    end: lsp_types::Position {
                        line: 2,
                        character: 1,
                    },
                },
                severity: Some(lsp_types::DiagnosticSeverity::ERROR),
                message: "boom".to_owned(),
                ..Default::default()
            }],
        );
        assert!(is_problems_dock_focused(&model));

        // Row 0 = File, row 1 = Diagnostic; select the diagnostic directly
        // (mirrors clicking it) rather than round-tripping SelectNext.
        update(&mut model, Msg::Problems(ProblemsMsg::SelectNext));
        update(&mut model, Msg::Problems(ProblemsMsg::SelectNext));
        assert_eq!(model.problems_panel.selected_index, Some(1));

        let cmd = handle_key(
            &mut model,
            Key::Named(NamedKey::Enter),
            PhysicalKey::Code(KeyCode::Enter),
            KeyModifiers::default(),
            false,
        );
        assert!(cmd.is_some());

        assert_eq!(
            model.document().file_path.as_deref(),
            Some(target.as_path())
        );
        assert_eq!(model.editor().active_cursor().line, 2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn problems_dock_escape_returns_focus_to_the_editor() {
        let mut model = AppModel::new(800, 600, 1.0);
        model.dock_layout.bottom.activate(PanelId::PROBLEMS);
        model.ui.focus_dock(DockPosition::Bottom);

        handle_key(
            &mut model,
            Key::Named(NamedKey::Escape),
            PhysicalKey::Code(KeyCode::Escape),
            KeyModifiers::default(),
            false,
        );

        assert_eq!(model.ui.focus, FocusTarget::Editor);
    }

    #[cfg(any(test, debug_assertions))]
    #[test]
    fn terminal_character_key_writes_utf8_to_active_session() {
        let (mut model, pty_rx) = focused_terminal_model();

        let cmd = handle_key(
            &mut model,
            Key::Character("å".into()),
            PhysicalKey::Code(KeyCode::KeyA),
            KeyModifiers::default(),
            false,
        );

        assert!(matches!(cmd, Some(Cmd::Redraw)));
        assert_eq!(pty_rx.try_recv().unwrap(), "å".as_bytes());
    }

    #[cfg(any(test, debug_assertions))]
    #[test]
    fn terminal_key_input_follows_terminal_to_the_right_dock() {
        let (mut model, pty_rx) = focused_terminal_model();
        move_panel(
            &mut model,
            PanelId::TERMINAL,
            DockPosition::Bottom,
            DockPosition::Right,
        );

        let cmd = handle_key(
            &mut model,
            Key::Character("x".into()),
            PhysicalKey::Code(KeyCode::KeyX),
            KeyModifiers::default(),
            false,
        );

        assert!(matches!(cmd, Some(Cmd::Redraw)));
        assert_eq!(pty_rx.try_recv().unwrap(), b"x");
    }

    #[cfg(any(test, debug_assertions))]
    #[test]
    fn terminal_ctrl_c_writes_control_byte_to_active_session() {
        let (mut model, pty_rx) = focused_terminal_model();
        use alacritty_terminal::index::{Column, Line, Point, Side};
        use alacritty_terminal::selection::SelectionType;
        let session = model.terminal.active_session_mut().unwrap();
        session.apply_bytes(b"selected");
        session.start_selection(
            Point::new(Line(0), Column(0)),
            Side::Left,
            SelectionType::Semantic,
        );

        let copy = handle_key(
            &mut model,
            Key::Character("c".into()),
            PhysicalKey::Code(KeyCode::KeyC),
            KeyModifiers {
                logo: cfg!(target_os = "macos"),
                ctrl: !cfg!(target_os = "macos"),
                shift: !cfg!(target_os = "macos"),
                ..KeyModifiers::default()
            },
            false,
        );
        assert!(matches!(copy, Some(Cmd::CopyToClipboard(text)) if text == "selected"));
        assert!(
            pty_rx.try_recv().is_err(),
            "copy must not send text or control bytes to the shell"
        );

        let cmd = handle_key(
            &mut model,
            Key::Character("c".into()),
            PhysicalKey::Code(KeyCode::KeyC),
            KeyModifiers {
                ctrl: true,
                ..KeyModifiers::default()
            },
            false,
        );

        assert!(matches!(cmd, Some(Cmd::Redraw)));
        assert_eq!(pty_rx.try_recv().unwrap(), vec![0x03]);
    }

    #[cfg(any(test, debug_assertions))]
    #[test]
    fn terminal_cmd_v_requests_clipboard_paste() {
        let (mut model, pty_rx) = focused_terminal_model();

        let cmd = handle_key(
            &mut model,
            Key::Character("v".into()),
            PhysicalKey::Code(KeyCode::KeyV),
            KeyModifiers {
                logo: true,
                ..KeyModifiers::default()
            },
            false,
        );

        assert!(matches!(cmd, Some(Cmd::RequestClipboardPaste)));
        assert!(pty_rx.try_recv().is_err());
    }

    #[cfg(any(test, debug_assertions))]
    #[test]
    fn terminal_escape_returns_focus_to_editor() {
        let (mut model, pty_rx) = focused_terminal_model();

        let cmd = handle_key(
            &mut model,
            Key::Named(NamedKey::Escape),
            PhysicalKey::Code(KeyCode::Escape),
            KeyModifiers::default(),
            false,
        );

        assert!(matches!(cmd, Some(Cmd::Redraw)));
        assert!(matches!(model.ui.focus, FocusTarget::Editor));
        assert!(pty_rx.try_recv().is_err());
    }

    #[test]
    fn terminal_option_backspace_writes_meta_delete_to_active_session() {
        let (mut model, pty_rx) = focused_terminal_model();

        let cmd = handle_key(
            &mut model,
            Key::Named(NamedKey::Backspace),
            PhysicalKey::Code(KeyCode::Backspace),
            KeyModifiers {
                alt: true,
                ..KeyModifiers::default()
            },
            false,
        );

        assert!(matches!(cmd, Some(Cmd::Redraw)));
        assert_eq!(pty_rx.try_recv().unwrap(), b"\x1b\x7f".to_vec());
    }

    // =========================================================================
    // Cursor-anchored popups (overlay-surface.md Phase 5)
    // =========================================================================

    /// References is a flat list with no query (context-menu.md's routing
    /// policy) — any key that isn't Up/Down/Enter/Escape dismisses the
    /// popup *and* consumes the keystroke: a typed character must never
    /// reach the document.
    #[test]
    fn references_overlay_dismisses_and_consumes_a_typed_character() {
        let mut model = AppModel::new(800, 600, 1.0);
        model.ui.reference_list = Some(vec![]);
        model.ui.cursor_overlay = Some(token::model::CursorOverlayState::new(
            token::model::CursorOverlayKind::References,
        ));
        model.document_mut().buffer = ropey::Rope::from("");

        let cmd = handle_key(
            &mut model,
            Key::Character("x".into()),
            PhysicalKey::Code(KeyCode::KeyX),
            KeyModifiers::default(),
            false,
        );

        assert!(cmd.is_some(), "the popup still claims the key (consumed)");
        assert!(
            model.ui.cursor_overlay.is_none(),
            "an unclaimed key dismisses the popup"
        );
        assert_eq!(
            model.document().buffer.to_string(),
            "",
            "the typed character must not reach the document"
        );
    }

    #[test]
    fn references_overlay_up_down_wrap_the_selection_and_stay_open() {
        let path_a = std::path::PathBuf::from("/tmp/a.rs");
        let mut model = AppModel::new(800, 600, 1.0);
        model.ui.reference_list = Some(vec![
            token::update::navigation::LocationItem {
                path: path_a.clone(),
                position: lsp_types::Position {
                    line: 0,
                    character: 0,
                },
                preview: "a".to_owned(),
                route_hint: None,
            },
            token::update::navigation::LocationItem {
                path: path_a,
                position: lsp_types::Position {
                    line: 5,
                    character: 0,
                },
                preview: "b".to_owned(),
                route_hint: None,
            },
        ]);
        model.ui.cursor_overlay = Some(token::model::CursorOverlayState::new(
            token::model::CursorOverlayKind::References,
        ));

        let cmd = handle_key(
            &mut model,
            Key::Named(NamedKey::ArrowUp),
            PhysicalKey::Code(KeyCode::ArrowUp),
            KeyModifiers::default(),
            false,
        );

        assert!(cmd.is_some());
        assert!(model.ui.cursor_overlay.is_some(), "popup stays open");
        assert_eq!(
            model.ui.cursor_overlay.unwrap().selected,
            1,
            "Up wraps from 0 to the last row"
        );
    }

    fn menu_model() -> AppModel {
        menu_model_with_clipboard(false)
    }

    fn menu_model_with_clipboard(clipboard_has_content: bool) -> AppModel {
        let mut model = AppModel::new(800, 600, 1.0);
        model.document_mut().buffer = ropey::Rope::from("");
        model.document_mut().file_path = Some("/tmp/menu.txt".into());
        let menu = token::context_menu::ContextMenuState::new(
            &model,
            &token::context_menu::ContextMenuTarget::Editor {
                group_id: model.editor_area.focused_group_id,
                clipboard_has_content,
            },
            (0, 0, 0),
        );
        let mut overlay =
            token::model::CursorOverlayState::new(token::model::CursorOverlayKind::ContextMenu);
        overlay.selected = menu.initial_selection();
        model.ui.cursor_overlay = Some(overlay);
        model.ui.context_menu = Some(menu);
        model
    }

    /// Context menu key routing (context-menu.md "Key & Mouse Routing"): a context menu has no
    /// query to narrow, so any key that isn't Up/Down/Enter/Escape must
    /// dismiss *and* consume — never leak into the document, even a
    /// modified key like Shift+X.
    #[test]
    fn context_menu_dismisses_and_consumes_a_typed_character() {
        let mut model = menu_model();

        let cmd = handle_key(
            &mut model,
            Key::Character("x".into()),
            PhysicalKey::Code(KeyCode::KeyX),
            KeyModifiers::default(),
            false,
        );

        assert!(cmd.is_some(), "the menu still claims the key (consumed)");
        assert!(model.ui.cursor_overlay.is_none(), "dismissed");
        assert!(model.ui.context_menu.is_none(), "dismissed");
        assert_eq!(model.document().buffer.to_string(), "");
    }

    #[test]
    fn context_menu_dismisses_and_consumes_a_modified_key() {
        let mut model = menu_model();

        let cmd = handle_key(
            &mut model,
            Key::Character("c".into()),
            PhysicalKey::Code(KeyCode::KeyC),
            KeyModifiers {
                logo: true,
                ..Default::default()
            },
            false,
        );

        assert!(cmd.is_some());
        assert!(
            model.ui.cursor_overlay.is_none(),
            "Cmd+C must dismiss too, not fall through to Copy"
        );
    }

    #[test]
    fn context_menu_up_down_skip_disabled_rows_and_wrap() {
        let mut model = menu_model_with_clipboard(true);
        // Only Paste (2) and Reveal in File Explorer (5) are enabled.
        assert_eq!(model.ui.cursor_overlay.unwrap().selected, 2);
        for (key, code, expected) in [
            (NamedKey::ArrowDown, KeyCode::ArrowDown, 5),
            (NamedKey::ArrowDown, KeyCode::ArrowDown, 2),
            (NamedKey::ArrowUp, KeyCode::ArrowUp, 5),
            (NamedKey::ArrowUp, KeyCode::ArrowUp, 2),
        ] {
            let cmd = handle_key(
                &mut model,
                Key::Named(key),
                PhysicalKey::Code(code),
                KeyModifiers::default(),
                false,
            );
            assert!(cmd.is_some());
            assert_eq!(model.ui.cursor_overlay.unwrap().selected, expected);
        }
    }

    #[test]
    fn context_menu_enter_on_a_disabled_row_does_not_close_the_menu() {
        let mut model = menu_model();
        // Force selection onto the disabled row (nav always skips it, but
        // a stale/edge-case selected index must still be a no-op).
        model.ui.cursor_overlay.as_mut().unwrap().selected = 0;

        let cmd = handle_key(
            &mut model,
            Key::Named(NamedKey::Enter),
            PhysicalKey::Code(KeyCode::Enter),
            KeyModifiers::default(),
            false,
        );
        assert!(cmd.is_some());
        assert!(
            model.ui.context_menu.is_some(),
            "activating a disabled row must not close the menu"
        );
    }

    #[test]
    fn context_menu_escape_dismisses() {
        let mut model = menu_model();
        let cmd = handle_key(
            &mut model,
            Key::Named(NamedKey::Escape),
            PhysicalKey::Code(KeyCode::Escape),
            KeyModifiers::default(),
            false,
        );
        assert!(cmd.is_some());
        assert!(model.ui.cursor_overlay.is_none());
        assert!(model.ui.context_menu.is_none());
    }

    #[cfg(any(test, debug_assertions))]
    #[test]
    fn terminal_shift_page_up_scrolls_scrollback_without_writing_to_pty() {
        let (mut model, pty_rx) = focused_terminal_model();
        let output: Vec<u8> = (0..60)
            .flat_map(|line| format!("line {line}\r\n").into_bytes())
            .collect();
        model
            .terminal
            .active_session_mut()
            .unwrap()
            .apply_bytes(&output);

        let cmd = handle_key(
            &mut model,
            Key::Named(NamedKey::PageUp),
            PhysicalKey::Code(KeyCode::PageUp),
            KeyModifiers {
                shift: true,
                ..KeyModifiers::default()
            },
            false,
        );

        assert!(cmd.as_ref().is_some_and(Cmd::needs_redraw));
        assert_eq!(model.terminal.active_session().unwrap().scroll_offset, 23);
        assert!(pty_rx.try_recv().is_err());
    }

    #[cfg(any(test, debug_assertions))]
    #[test]
    fn terminal_shift_page_down_scrolls_toward_bottom_without_writing_to_pty() {
        let (mut model, pty_rx) = focused_terminal_model();
        model.terminal.active_session_mut().unwrap().scroll_offset = 10;

        let cmd = handle_key(
            &mut model,
            Key::Named(NamedKey::PageDown),
            PhysicalKey::Code(KeyCode::PageDown),
            KeyModifiers {
                shift: true,
                ..KeyModifiers::default()
            },
            false,
        );

        assert!(cmd.as_ref().is_some_and(Cmd::needs_redraw));
        assert_eq!(model.terminal.active_session().unwrap().scroll_offset, 0);
        assert!(pty_rx.try_recv().is_err());
    }

    #[test]
    fn modal_text_edit_resets_cursor_blink() {
        use token::messages::UiMsg;
        use token::model::ModalId;

        let mut model = AppModel::new(800, 600, 1.0);
        update(
            &mut model,
            Msg::Ui(UiMsg::ToggleModal(ModalId::CommandPalette)),
        );
        model.ui.cursor_visible = false;

        dispatch_modal_text_edit(&mut model, TextEditingKeyAction::MoveLeft { extend: false });

        assert!(
            model.ui.cursor_visible,
            "modal caret must go solid on caret motion, like the editor"
        );
    }
}
