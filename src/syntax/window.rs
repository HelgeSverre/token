//! Viewport-windowed highlighting for documents too large to analyse whole.
//!
//! A full tree-sitter parse costs roughly 30x the document size in memory and
//! tens to hundreds of milliseconds per MiB, so past a budget the editor
//! parses only the text around the viewport and re-plans as the view moves.
//! Nothing is refused: every file opens and edits the same way, and the part
//! on screen is still highlighted. Whole-document features that need the full
//! tree (outline, syntax folds, syntax-aware selection) are unavailable there.

use std::ops::Range;

use ropey::Rope;

use crate::util::ByteSize;

/// Largest document that is parsed whole.
pub const FULL_ANALYSIS_BUDGET: ByteSize = ByteSize::mebibytes(8);
/// Text parsed per window. Bounds the cost of one re-plan even when single
/// lines are megabytes long.
const WINDOW_BUDGET: ByteSize = ByteSize::mebibytes(1);
/// Lines kept on each side of the viewport so small scrolls need no re-plan.
const MARGIN_LINES: usize = 300;

/// The lines a windowed parse covered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightWindow {
    pub lines: Range<usize>,
    /// First visible line the window was planned around. A view still at the
    /// anchor is never re-planned, which stops a window that cannot cover the
    /// viewport (very long lines) from being requested forever.
    pub anchor: usize,
}

/// A window and the byte range of the document to parse for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowPlan {
    pub window: HighlightWindow,
    pub bytes: Range<usize>,
}

/// Whether `document` is highlighted by window instead of whole.
pub fn is_windowed(document: &crate::model::Document) -> bool {
    document.language.has_highlighting()
        && document.buffer.len_bytes() > FULL_ANALYSIS_BUDGET.as_usize()
}

/// Plan the window for a view showing `visible` lines of `rope`.
///
/// The visible lines come first; what is left of the byte budget extends the
/// window below and then above them. A first line longer than the whole
/// budget is cut at the budget.
pub fn plan(rope: &Rope, visible: Range<usize>) -> WindowPlan {
    let budget = WINDOW_BUDGET.as_usize();
    let line_count = rope.len_lines();
    let anchor = visible.start.min(line_count.saturating_sub(1));
    let line_start = |line: usize| rope.line_to_byte(line.min(line_count));

    let start_byte = line_start(anchor);
    let wanted_end = visible
        .end
        .max(anchor + 1)
        .saturating_add(MARGIN_LINES)
        .min(line_count);
    let mut end = anchor;
    while end < wanted_end && line_start(end + 1) - start_byte <= budget {
        end += 1;
    }
    if end == anchor {
        // One line exceeds the budget: parse its head.
        let cut = rope.char_to_byte(rope.byte_to_char(start_byte + budget));
        return WindowPlan {
            window: HighlightWindow {
                lines: anchor..anchor + 1,
                anchor,
            },
            bytes: start_byte..cut,
        };
    }
    let end_byte = line_start(end);

    let mut start = anchor;
    let lowest = anchor.saturating_sub(MARGIN_LINES);
    while start > lowest && end_byte - line_start(start - 1) <= budget {
        start -= 1;
    }
    WindowPlan {
        window: HighlightWindow {
            lines: start..end,
            anchor,
        },
        bytes: line_start(start)..end_byte,
    }
}

/// Lines of `document_id` on screen: the focused editor when it shows the
/// document, otherwise any editor that does.
pub fn visible_lines_of(
    model: &crate::model::AppModel,
    document_id: crate::model::editor_area::DocumentId,
) -> std::ops::Range<usize> {
    let area = &model.editor_area;
    let Some(document) = area.documents.get(&document_id) else {
        return 0..0;
    };
    area.focused_editor()
        .filter(|editor| editor.document_id == Some(document_id))
        .or_else(|| {
            area.editors
                .values()
                .find(|editor| editor.document_id == Some(document_id))
        })
        .map_or(0..0, |editor| {
            editor.viewport_map(document).visible_doc_lines()
        })
}

/// The part of `document_id` to parse, when it is too large to parse whole.
pub fn plan_for(
    model: &crate::model::AppModel,
    document_id: crate::model::editor_area::DocumentId,
) -> Option<WindowPlan> {
    let doc = model.editor_area.documents.get(&document_id)?;
    is_windowed(doc).then(|| plan(&doc.buffer, visible_lines_of(model, document_id)))
}

/// Whether a view showing `visible` has left `window` and needs a new plan.
pub fn needs_replan(window: &HighlightWindow, visible: &Range<usize>, line_count: usize) -> bool {
    let bottom = visible.end.min(line_count);
    visible.start != window.anchor
        && (visible.start < window.lines.start || bottom > window.lines.end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_surrounds_the_viewport_with_a_margin() {
        let rope = Rope::from_str(&"select 1;\n".repeat(10_000));
        let plan = plan(&rope, 5_000..5_040);
        assert_eq!(plan.window.anchor, 5_000);
        assert_eq!(plan.window.lines, 4_700..5_340);
        assert_eq!(plan.bytes, 47_000..53_400);
        assert!(!needs_replan(&plan.window, &(5_100..5_140), 10_000));
        assert!(needs_replan(&plan.window, &(5_320..5_360), 10_000));
        assert!(needs_replan(&plan.window, &(4_600..4_640), 10_000));
    }

    #[test]
    fn window_is_clamped_to_the_document_and_the_byte_budget() {
        let rope = Rope::from_str(&"x\n".repeat(10));
        let at_end = plan(&rope, 8..60);
        assert_eq!(at_end.window.lines, 0..11);
        assert_eq!(at_end.bytes, 0..20);
        assert!(!needs_replan(&at_end.window, &(9..60), 11));

        // 4 KiB lines: the budget, not the margin, bounds the window.
        let line = format!("{}\n", "y".repeat(4095));
        let rope = Rope::from_str(&line.repeat(2_000));
        let plan = plan(&rope, 1_000..1_040);
        assert!(plan.bytes.len() <= WINDOW_BUDGET.as_usize());
        assert!(plan.window.lines.contains(&1_000) && plan.window.lines.contains(&1_039));
        assert_eq!(plan.window.lines.len(), 256);
    }

    #[test]
    fn a_line_longer_than_the_budget_is_cut_on_a_character_boundary() {
        let rope = Rope::from_str(&format!("a\n{}\nb\n", "é".repeat(WINDOW_BUDGET.as_usize())));
        let plan = plan(&rope, 1..2);
        assert_eq!(plan.window.lines, 1..2);
        assert_eq!(plan.bytes.start, 2);
        assert!(plan.bytes.len() <= WINDOW_BUDGET.as_usize());
        assert!(rope
            .byte_slice(plan.bytes.clone())
            .to_string()
            .chars()
            .all(|c| c == 'é'));
        // The view cannot be covered, but it is at the anchor: no re-plan loop.
        assert!(!needs_replan(&plan.window, &(1..4), 4));
    }

    #[test]
    fn fragment_highlights_are_reported_in_document_lines() {
        let mut parser = crate::syntax::ParserState::new();
        let highlights = parser.highlight_fragment(
            "select 1;\nselect 'x';\n".into(),
            crate::syntax::LanguageId::Sql,
            7_000,
            3,
        );
        let mut lines: Vec<_> = highlights.lines.keys().copied().collect();
        lines.sort_unstable();
        assert_eq!(lines, [7_000, 7_001]);
        assert_eq!(highlights.revision, 3);
        // Nothing stays cached for the next, unrelated fragment.
        assert!(parser
            .get_cached_tree(crate::model::editor_area::DocumentId(u64::MAX))
            .is_none());
    }

    #[test]
    fn only_highlighted_languages_past_the_budget_are_windowed() {
        let mut document = crate::model::Document::with_text("select 1;\n");
        document.language = crate::syntax::LanguageId::Sql;
        assert!(!is_windowed(&document));
        document.buffer = Rope::from_str(&"select 1;\n".repeat(900_000));
        assert!(is_windowed(&document));
        document.language = crate::syntax::LanguageId::PlainText;
        assert!(!is_windowed(&document));
    }
}
