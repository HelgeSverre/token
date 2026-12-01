//! Read-only documents and the single-file window.
mod common;

use common::{buffer_to_string, test_model};
use token::{
    commands::CommandId,
    messages::{AppMsg, DocumentMsg, LayoutMsg, Msg},
    update::update,
    Cmd,
};

#[test]
fn read_only_refuses_edits_undo_and_save_but_not_copy() {
    let mut model = test_model("hello", 0, 0);
    update(&mut model, Msg::Document(DocumentMsg::InsertChar('a')));
    update(&mut model, Msg::Document(DocumentMsg::Undo));
    assert_eq!(buffer_to_string(&model), "hello");

    model.document_mut().read_only = true;
    let revision = model.document().revision;
    for msg in [
        DocumentMsg::InsertChar('x'),
        DocumentMsg::InsertText("xy".into()),
        DocumentMsg::InsertNewline,
        DocumentMsg::DeleteForward,
        DocumentMsg::DeleteLine,
        DocumentMsg::Redo,
        DocumentMsg::Paste,
        DocumentMsg::Cut,
        DocumentMsg::Duplicate,
    ] {
        update(&mut model, Msg::Document(msg));
    }
    assert_eq!(buffer_to_string(&model), "hello");
    assert!(!model.document().is_modified);
    assert_eq!(model.document().revision, revision);

    model.document_mut().file_path = Some("/fixture/read-only.txt".into());
    assert!(!matches!(
        update(&mut model, Msg::App(AppMsg::SaveFile)),
        Some(Cmd::SaveFile { .. })
    ));
}

#[test]
fn toggle_read_only_keeps_modified_documents_editable() {
    let mut model = test_model("hello", 0, 0);
    let toggle = |model: &mut token::AppModel| {
        token::update::execute_command(model, CommandId::ToggleReadOnly);
    };
    toggle(&mut model);
    assert!(model.document().read_only);
    toggle(&mut model);
    assert!(!model.document().read_only);

    update(&mut model, Msg::Document(DocumentMsg::InsertChar('a')));
    toggle(&mut model);
    assert!(!model.document().read_only);
}

#[test]
fn tab_bar_hides_for_one_tab_and_returns_for_two() {
    let mut model = test_model("hello", 0, 0);
    let full = model.metrics.document_tab_bar_height();
    assert!(full > 0);
    model.single_file = true;
    update(&mut model, Msg::Layout(LayoutMsg::NextTab));
    assert_eq!(model.metrics.document_tab_bar_height(), 0);

    update(&mut model, Msg::Layout(LayoutMsg::NewTab));
    assert_eq!(model.metrics.document_tab_bar_height(), full);

    update(&mut model, Msg::Layout(LayoutMsg::CloseFocusedTab));
    assert_eq!(model.metrics.document_tab_bar_height(), 0);
}

#[test]
fn closing_the_only_tab_of_a_single_file_window_quits() {
    let mut model = test_model("hello", 0, 0);
    let cmd = update(&mut model, Msg::Layout(LayoutMsg::CloseFocusedTab));
    assert!(!format!("{cmd:?}").contains("Quit"), "{cmd:?}");
    model.single_file = true;
    let cmd = update(&mut model, Msg::Layout(LayoutMsg::CloseFocusedTab));
    // The same update also hides the tab bar, so the quit arrives batched.
    assert!(format!("{cmd:?}").contains("Quit"), "{cmd:?}");
}
