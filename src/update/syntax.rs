//! Syntax highlighting update handlers
//!
//! Handles syntax-related messages for the Elm architecture.

use crate::commands::Cmd;
#[cfg(debug_assertions)]
use crate::debug_overlay::SyntaxEventType;
use crate::messages::SyntaxMsg;
use crate::model::AppModel;
use std::time::Instant;

/// Debounce delay in milliseconds
/// Kept short since we preserve old highlights during the wait (no FOUC)
pub const SYNTAX_DEBOUNCE_MS: u64 = 30;

/// Handle syntax-related messages
pub(super) fn update_syntax(model: &mut AppModel, msg: SyntaxMsg) -> Option<Cmd> {
    match msg {
        SyntaxMsg::ParseReady {
            document_id,
            revision,
        } => {
            tracing::debug!(
                "update_syntax: ParseReady received for doc={} rev={}",
                document_id.0,
                revision
            );

            // Check if document still exists and revision matches
            let doc = match model.editor_area.documents.get(&document_id) {
                Some(d) => d,
                None => {
                    tracing::warn!(
                        "update_syntax: Document {} not found for ParseReady",
                        document_id.0
                    );
                    return None;
                }
            };

            // Skip if document has been edited since debounce started
            if doc.revision != revision {
                tracing::debug!(
                    "Skipping stale parse request: doc revision {} != request revision {}",
                    doc.revision,
                    revision
                );

                #[cfg(debug_assertions)]
                if let Some(ref mut overlay) = model.debug_overlay {
                    overlay.record_syntax_event(
                        SyntaxEventType::ParseStale,
                        document_id.0,
                        revision,
                        format!("ParseReady stale (doc rev {})", doc.revision),
                    );
                }

                return None;
            }

            // Plain text only uses this worker for indentation folding. Beyond
            // that existing budget there is no analysis to do: avoid copying the
            // entire document just to return empty highlights and fold regions.
            if !doc.language.has_highlighting()
                && doc.buffer.len_bytes() > crate::syntax::folding::MAX_FOLD_SCAN_SIZE.as_usize()
            {
                let doc = model.editor_area.documents.get_mut(&document_id)?;
                doc.syntax_highlights = None;
                doc.syntax_tree = None;
                doc.outline = None;
                doc.folds = None;
                return Some(Cmd::Batch(vec![
                    Cmd::ClearSyntaxState { document_id },
                    Cmd::redraw_editor(),
                ]));
            }

            // Snapshot the document content for parsing
            let snapshot_started = Instant::now();
            let source = doc.buffer.clone();
            let snapshot_ms = snapshot_started.elapsed().as_secs_f64() * 1000.0;
            let language = doc.language;

            #[cfg(debug_assertions)]
            if let Some(ref mut overlay) = model.debug_overlay {
                overlay.record_syntax_event(
                    SyntaxEventType::ParseStarted,
                    document_id.0,
                    revision,
                    format!("ParseReady → RunParse ({} chars)", source.len_chars()),
                );
            }

            Some(Cmd::RunSyntaxParse {
                document_id,
                revision,
                source,
                shared_source: None,
                language,
                snapshot_ms,
                fold_policy: (doc.text_policy_generation, doc.text_settings.tabs),
            })
        }

        SyntaxMsg::ParseCompleted {
            document_id,
            revision,
            highlights,
            syntax_tree,
            outline,
            folds,
            timing: _,
            replace_line_ranges,
        } => {
            tracing::debug!(
                "update_syntax: ParseCompleted received for doc={} rev={}",
                document_id.0,
                revision
            );

            // Check if document still exists and revision matches
            let doc = match model.editor_area.documents.get_mut(&document_id) {
                Some(d) => d,
                None => {
                    tracing::warn!(
                        "update_syntax: Document {} not found, discarding ParseCompleted",
                        document_id.0
                    );
                    return None;
                }
            };

            // Skip if document has been edited since parse started
            if doc.revision != revision || doc.language != highlights.language {
                tracing::debug!(
                    "Discarding stale parse results: doc revision {} != result revision {}",
                    doc.revision,
                    revision
                );

                #[cfg(debug_assertions)]
                if let Some(ref mut overlay) = model.debug_overlay {
                    overlay.record_syntax_event(
                        SyntaxEventType::ParseStale,
                        document_id.0,
                        revision,
                        format!("ParseCompleted stale (doc rev {})", doc.revision),
                    );
                }

                return None;
            }

            // Store the highlights and record debug info
            #[cfg(debug_assertions)]
            let (line_count, token_count) = {
                let lc = highlights.lines.len();
                let tc: usize = highlights.lines.values().map(|lh| lh.tokens.len()).sum();
                (lc, tc)
            };

            if let (Some(existing), Some(ranges)) =
                (doc.syntax_highlights.as_mut(), replace_line_ranges)
            {
                for range in ranges {
                    existing.lines.retain(|line, _| !range.contains(line));
                }
                existing.lines.extend(highlights.lines);
                existing.revision = highlights.revision;
                existing.language = highlights.language;
            } else {
                doc.syntax_highlights = Some(highlights);
            }
            doc.syntax_tree = syntax_tree;
            doc.outline = outline;
            let folds_changed = folds
                .as_ref()
                .is_some_and(|folds| folds.stamp.policy_generation == doc.text_policy_generation);
            if folds_changed {
                doc.folds = folds;
            }
            tracing::debug!(
                "Applied syntax highlights for document {:?}, revision {}",
                document_id,
                revision
            );

            #[cfg(debug_assertions)]
            if let Some(ref mut overlay) = model.debug_overlay {
                overlay.record_syntax_event(
                    SyntaxEventType::HighlightsApplied,
                    document_id.0,
                    revision,
                    format!("{} lines, {} tokens", line_count, token_count),
                );
            }

            if folds_changed {
                super::folding::install(model, document_id);
            }
            Some(Cmd::redraw_editor())
        }

        SyntaxMsg::LanguageChanged {
            document_id,
            language,
        } => {
            let mut cmds = apply_language(model, document_id, language)?;
            let doc = model.editor_area.documents.get_mut(&document_id)?;

            // Diagnostics are language-server-specific
            // (lsp-integration.md's "cleared on ... language change") —
            // stale errors for the old language must not linger under
            // the new one.
            let had_marks = !doc.diagnostics.is_empty();
            doc.diagnostics.clear();
            let file_path = doc.file_path.clone();

            #[cfg(debug_assertions)]
            let revision = doc.revision;

            // Marks-lane activation changes gutter width — see
            // `AppModel::resync_viewports`'s doc comment.
            if had_marks {
                model.resync_viewports();
            }

            #[cfg(debug_assertions)]
            if let Some(ref mut overlay) = model.debug_overlay {
                overlay.record_syntax_event(
                    SyntaxEventType::HighlightsCleared,
                    document_id.0,
                    revision,
                    format!("Language changed to {:?}", language),
                );
            }

            // Drop any retained diagnostics for this URI so a later
            // didOpen (below, or a future close/reopen) can't pull
            // stale-language diagnostics back in
            // (`LspManager::lsp_open_document`'s retained-publish
            // pull otherwise would).
            cmds.push(Cmd::LspClearDiagnostics { document_id });
            // Re-sync with the language server under the new language:
            // close against whatever server was tracking it (a no-op if
            // none was), then reopen — may route to a different
            // server/root than before.
            if let Some(file_path) = file_path {
                cmds.push(Cmd::LspDidClose { document_id });
                cmds.push(Cmd::LspEnsureServer {
                    language,
                    file_path: file_path.clone(),
                });
                cmds.push(Cmd::LspDidOpen {
                    document_id,
                    file_path,
                    language,
                });
            }
            Some(Cmd::Batch(cmds))
        }
    }
}

/// Switch a document's language: drop every artefact of the old one
/// (highlights, tree, outline — `refresh_outline_if_stale` would otherwise
/// keep a same-revision stale outline) and the worker's cached parser
/// state, then parse immediately if the new language highlights. LSP
/// re-sync is the caller's business (`SyntaxMsg::LanguageChanged` does it;
/// Save As already swaps the LSP identity itself).
pub(crate) fn apply_language(
    model: &mut AppModel,
    document_id: crate::model::editor_area::DocumentId,
    language: crate::syntax::LanguageId,
) -> Option<Vec<Cmd>> {
    let doc = model.editor_area.documents.get_mut(&document_id)?;
    doc.language = language;
    doc.syntax_highlights = None;
    doc.syntax_tree = None;
    doc.outline = None;
    doc.folds = None;
    let revision = doc.revision;
    let mut cmds = vec![Cmd::ClearSyntaxState { document_id }];
    cmds.push(Cmd::DebouncedSyntaxParse {
        document_id,
        revision,
        delay_ms: 0,
    });
    Some(cmds)
}

/// Re-plan the focused document's highlight window once the view has scrolled
/// out of it.
pub(super) fn follow_highlight_window(model: &AppModel) -> Option<Cmd> {
    let doc = model.editor_area.focused_document()?;
    let document_id = doc.id?;
    let window = doc.syntax_highlights.as_ref()?.window.as_deref()?;
    let visible = crate::syntax::window::visible_lines_of(model, document_id);
    crate::syntax::window::needs_replan(window, &visible, doc.buffer.len_lines()).then_some(
        Cmd::DebouncedSyntaxParse {
            document_id,
            revision: doc.revision,
            delay_ms: 0,
        },
    )
}

/// Schedule a syntax parse for a document (call after document edits)
///
/// This returns a `Cmd::DebouncedSyntaxParse` that should be included
/// in the command returned from the document edit handler.
pub fn schedule_syntax_parse(
    model: &mut AppModel,
    document_id: crate::model::editor_area::DocumentId,
) -> Option<Cmd> {
    let doc = model.editor_area.documents.get(&document_id)?;

    let revision = doc.revision;

    #[cfg(debug_assertions)]
    if let Some(ref mut overlay) = model.debug_overlay {
        overlay.record_syntax_event(
            SyntaxEventType::ParseScheduled,
            document_id.0,
            revision,
            format!("Debounce {}ms", SYNTAX_DEBOUNCE_MS),
        );
    }

    Some(Cmd::DebouncedSyntaxParse {
        document_id,
        revision,
        delay_ms: SYNTAX_DEBOUNCE_MS,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::{LanguageId, ParserState, SyntaxHighlights};

    #[test]
    fn test_schedule_syntax_parse_for_supported_language() {
        let mut model = AppModel::new(800, 600, 1.0);
        // Get the document ID from the model
        let doc_id = model.document().id.expect("Document should have an ID");

        // Set language to something with highlighting
        model
            .editor_area
            .documents
            .get_mut(&doc_id)
            .unwrap()
            .language = LanguageId::Rust;

        let cmd = schedule_syntax_parse(&mut model, doc_id);
        assert!(cmd.is_some(), "Should return a command for Rust files");

        if let Some(Cmd::DebouncedSyntaxParse {
            document_id,
            revision: _,
            delay_ms,
        }) = cmd
        {
            assert_eq!(document_id, doc_id);
            assert_eq!(delay_ms, SYNTAX_DEBOUNCE_MS);
        } else {
            panic!("Expected DebouncedSyntaxParse command");
        }
    }

    #[test]
    fn test_schedule_syntax_parse_includes_plain_text_folding() {
        let mut model = AppModel::new(800, 600, 1.0);
        let doc_id = model.document().id.expect("Document should have an ID");
        // Default is PlainText, so no parse should be scheduled
        let cmd = schedule_syntax_parse(&mut model, doc_id);
        assert!(
            matches!(cmd, Some(Cmd::DebouncedSyntaxParse { .. })),
            "Plain text still needs indentation folding"
        );
    }

    #[test]
    fn large_plain_text_skips_snapshot_only_above_folding_budget() {
        let mut model = AppModel::new(800, 600, 1.0);
        let document_id = model.document().id.unwrap();
        let limit = crate::syntax::folding::MAX_FOLD_SCAN_SIZE.as_usize();
        model.document_mut().buffer = ropey::Rope::from_str(&"x".repeat(limit));
        let request = || SyntaxMsg::ParseReady {
            document_id,
            revision: 0,
        };
        assert!(matches!(
            update_syntax(&mut model, request()),
            Some(Cmd::RunSyntaxParse { .. })
        ));
        model
            .document_mut()
            .buffer
            .append(ropey::Rope::from_str("x"));
        assert!(matches!(
            update_syntax(&mut model, request()),
            Some(Cmd::Batch(_))
        ));
        model.document_mut().language = LanguageId::Rust;
        assert!(matches!(
            update_syntax(&mut model, request()),
            Some(Cmd::RunSyntaxParse { .. })
        ));
    }

    #[test]
    fn test_parse_ready_triggers_run_syntax_parse() {
        let mut model = AppModel::new(800, 600, 1.0);
        let doc_id = model.document().id.expect("Document should have an ID");

        // Set up a Rust document
        {
            let doc = model.editor_area.documents.get_mut(&doc_id).unwrap();
            doc.language = LanguageId::Rust;
            doc.buffer = ropey::Rope::from("fn main() {}");
            doc.revision = 5;
        }

        let cmd = update_syntax(
            &mut model,
            SyntaxMsg::ParseReady {
                document_id: doc_id,
                revision: 5,
            },
        );

        assert!(cmd.is_some(), "ParseReady should produce a command");
        if let Some(Cmd::RunSyntaxParse {
            document_id,
            revision,
            source,
            language,
            ..
        }) = cmd
        {
            assert_eq!(document_id, doc_id);
            assert_eq!(revision, 5);
            assert_eq!(source.to_string(), "fn main() {}");
            assert_eq!(language, LanguageId::Rust);
        } else {
            panic!("Expected RunSyntaxParse command");
        }
    }

    #[test]
    fn parse_ready_snapshot_is_immutable_after_later_edits() {
        let mut model = AppModel::new(800, 600, 1.0);
        let document_id = model.document().id.unwrap();
        model.document_mut().language = LanguageId::Rust;
        model.document_mut().buffer = ropey::Rope::from_str("old");

        let Some(Cmd::RunSyntaxParse { source, .. }) = update_syntax(
            &mut model,
            SyntaxMsg::ParseReady {
                document_id,
                revision: 0,
            },
        ) else {
            panic!("expected syntax request");
        };
        model.document_mut().buffer.insert(3, " new");

        assert_eq!(source.to_string(), "old");
        assert_eq!(model.document().buffer.to_string(), "old new");
    }

    #[test]
    fn test_parse_ready_skips_stale_revision() {
        let mut model = AppModel::new(800, 600, 1.0);
        let doc_id = model.document().id.expect("Document should have an ID");

        // Set up document with revision 10
        {
            let doc = model.editor_area.documents.get_mut(&doc_id).unwrap();
            doc.language = LanguageId::Rust;
            doc.revision = 10;
        }

        // Send ParseReady with old revision 5
        let cmd = update_syntax(
            &mut model,
            SyntaxMsg::ParseReady {
                document_id: doc_id,
                revision: 5,
            },
        );

        assert!(cmd.is_none(), "Stale ParseReady should produce no command");
    }

    #[test]
    fn test_parse_completed_stores_highlights() {
        let mut model = AppModel::new(800, 600, 1.0);
        let doc_id = model.document().id.expect("Document should have an ID");

        // Set up document with specific revision
        {
            let doc = model.editor_area.documents.get_mut(&doc_id).unwrap();
            doc.language = LanguageId::Rust;
            doc.revision = 7;
        }

        // Create mock highlights
        let highlights = SyntaxHighlights::new(LanguageId::Rust, 7);

        let cmd = update_syntax(
            &mut model,
            SyntaxMsg::ParseCompleted {
                document_id: doc_id,
                revision: 7,
                highlights: highlights.clone(),
                syntax_tree: None,
                outline: None,
                folds: None,
                timing: Box::default(),
                replace_line_ranges: None,
            },
        );

        // Should trigger redraw
        assert!(cmd.is_some());
        assert!(cmd.as_ref().unwrap().needs_redraw());

        // Highlights should be stored
        let doc = model.editor_area.documents.get(&doc_id).unwrap();
        assert!(doc.syntax_highlights.is_some());
    }

    #[test]
    fn test_parse_completed_discards_stale_results() {
        let mut model = AppModel::new(800, 600, 1.0);
        let doc_id = model.document().id.expect("Document should have an ID");

        // Set up document with revision 10
        {
            let doc = model.editor_area.documents.get_mut(&doc_id).unwrap();
            doc.language = LanguageId::Rust;
            doc.revision = 10;
        }

        // Send completed results for old revision 5
        let highlights = SyntaxHighlights::new(LanguageId::Rust, 5);
        let cmd = update_syntax(
            &mut model,
            SyntaxMsg::ParseCompleted {
                document_id: doc_id,
                revision: 5,
                highlights,
                syntax_tree: None,
                outline: None,
                folds: None,
                timing: Box::default(),
                replace_line_ranges: None,
            },
        );

        // Should produce no command (stale)
        assert!(cmd.is_none(), "Stale results should be discarded");

        // Highlights should NOT be stored
        let doc = model.editor_area.documents.get(&doc_id).unwrap();
        assert!(doc.syntax_highlights.is_none());
    }

    #[test]
    fn test_full_syntax_update_flow() {
        // Simulate the complete flow: edit -> schedule -> ready -> parse -> completed
        let mut model = AppModel::new(800, 600, 1.0);
        let doc_id = model.document().id.expect("Document should have an ID");

        // Set up a JavaScript document
        {
            let doc = model.editor_area.documents.get_mut(&doc_id).unwrap();
            doc.language = LanguageId::JavaScript;
            doc.buffer = ropey::Rope::from("let x = 1;");
            doc.revision = 1;
        }

        // Step 1: Schedule a parse (this would be called after an edit)
        let schedule_cmd = schedule_syntax_parse(&mut model, doc_id);
        assert!(schedule_cmd.is_some());

        // Step 2: ParseReady comes in (after debounce)
        let run_cmd = update_syntax(
            &mut model,
            SyntaxMsg::ParseReady {
                document_id: doc_id,
                revision: 1,
            },
        );
        assert!(matches!(run_cmd, Some(Cmd::RunSyntaxParse { .. })));

        // Step 3: Simulate actual parsing
        let mut parser_state = ParserState::new();
        let source = model.document().buffer.to_string();
        let highlights =
            parser_state.parse_and_highlight(&source, LanguageId::JavaScript, doc_id, 1);
        let syntax_tree = parser_state
            .get_cached_tree(doc_id)
            .map(|(tree, language)| {
                crate::syntax::SyntaxTreeSnapshot::new(1, language, tree.clone())
            });

        // Step 4: ParseCompleted comes back
        let redraw_cmd = update_syntax(
            &mut model,
            SyntaxMsg::ParseCompleted {
                document_id: doc_id,
                revision: 1,
                highlights,
                syntax_tree,
                outline: None,
                folds: None,
                timing: Box::default(),
                replace_line_ranges: None,
            },
        );
        assert!(redraw_cmd.is_some());
        assert!(redraw_cmd.as_ref().unwrap().needs_redraw());

        // Verify highlights are stored
        let doc = model.editor_area.documents.get(&doc_id).unwrap();
        assert!(doc.syntax_highlights.is_some());
        assert!(doc.syntax_tree.is_some());
        assert!(!doc.syntax_highlights.as_ref().unwrap().lines.is_empty());
    }

    #[test]
    fn test_insert_newline_at_start_clears_and_reparses() {
        use crate::messages::{DocumentMsg, Msg};
        use crate::update::update;

        // Create model with Rust content
        let mut model = AppModel::new(800, 600, 1.0);
        let doc_id = model.document().id.expect("Document should have an ID");

        // Set up a Rust document with some code
        {
            let doc = model.editor_area.documents.get_mut(&doc_id).unwrap();
            doc.language = LanguageId::Rust;
            doc.buffer = ropey::Rope::from("fn main() {}");
            doc.revision = 0;
        }

        // Parse initially
        let mut parser_state = ParserState::new();
        let source = model.document().buffer.to_string();
        let highlights = parser_state.parse_and_highlight(&source, LanguageId::Rust, doc_id, 0);

        // Store initial highlights
        {
            let doc = model.editor_area.documents.get_mut(&doc_id).unwrap();
            doc.syntax_highlights = Some(highlights);
        }

        // Verify we have highlights on line 0
        assert!(
            model
                .document()
                .syntax_highlights
                .as_ref()
                .unwrap()
                .lines
                .contains_key(&0),
            "Should have highlights on line 0 before edit"
        );

        // Cursor is at start (0, 0)
        assert_eq!(model.editor().primary_cursor().line, 0);
        assert_eq!(model.editor().primary_cursor().column, 0);

        // Insert newline at start of file
        let cmd = update(&mut model, Msg::Document(DocumentMsg::InsertNewline));

        // After the edit:
        // 1. Document should have a new revision
        assert_eq!(
            model.document().revision,
            1,
            "Revision should be incremented"
        );

        // 2. Old highlights should be preserved until new ones arrive (prevents FOUC)
        assert!(
            model.document().syntax_highlights.is_some(),
            "Old highlights should be preserved after edit until new ones arrive"
        );

        // 3. The command should include a syntax parse request
        let cmd = cmd.expect("Should return a command");
        let has_syntax_parse = match &cmd {
            Cmd::Batch(cmds) => cmds
                .iter()
                .any(|c| matches!(c, Cmd::DebouncedSyntaxParse { revision: 1, .. })),
            Cmd::DebouncedSyntaxParse { revision: 1, .. } => true,
            _ => false,
        };
        assert!(
            has_syntax_parse,
            "Should schedule syntax parse with new revision"
        );

        // 4. Buffer should have newline at start
        assert_eq!(
            model.document().buffer.to_string(),
            "\nfn main() {}",
            "Buffer should have newline at start"
        );

        // 5. Cursor should be on line 1, column 0
        assert_eq!(model.editor().primary_cursor().line, 1);
        assert_eq!(model.editor().primary_cursor().column, 0);

        // Now simulate the parse completing
        // Use a fresh parser state (like the actual worker thread does)
        let mut fresh_parser_state = ParserState::new();
        let new_source = model.document().buffer.to_string();
        let new_highlights =
            fresh_parser_state.parse_and_highlight(&new_source, LanguageId::Rust, doc_id, 1);

        // Verify the new highlights have tokens on line 1 (where fn main is now)
        assert!(
            new_highlights.lines.contains_key(&1),
            "New highlights should have tokens on line 1"
        );
        assert!(
            !new_highlights.lines.contains_key(&0)
                || new_highlights.lines.get(&0).unwrap().tokens.is_empty(),
            "Line 0 should be empty or have no tokens (it's just a newline)"
        );

        // Apply the new highlights
        let redraw_cmd = update_syntax(
            &mut model,
            SyntaxMsg::ParseCompleted {
                document_id: doc_id,
                revision: 1,
                highlights: new_highlights,
                syntax_tree: None,
                outline: None,
                folds: None,
                timing: Box::default(),
                replace_line_ranges: None,
            },
        );
        assert!(redraw_cmd.is_some());
        assert!(redraw_cmd.as_ref().unwrap().needs_redraw());

        // Final verification: highlights are stored and aligned correctly
        let doc = model.editor_area.documents.get(&doc_id).unwrap();
        assert!(doc.syntax_highlights.is_some());

        let final_highlights = doc.syntax_highlights.as_ref().unwrap();
        assert!(
            final_highlights.lines.contains_key(&1),
            "Final highlights should have tokens on line 1"
        );
    }

    #[test]
    fn language_changed_clears_the_outline_and_requests_plain_text_folding() {
        let mut model = AppModel::new(800, 600, 1.0);
        let doc_id = model.document().id.unwrap();
        let doc = model.editor_area.documents.get_mut(&doc_id).unwrap();
        doc.language = LanguageId::Rust;
        doc.outline = Some(crate::outline::OutlineData::empty(0));

        let cmd = update_syntax(
            &mut model,
            SyntaxMsg::LanguageChanged {
                document_id: doc_id,
                language: LanguageId::PlainText,
            },
        );

        assert!(model.document().outline.is_none());
        let Some(Cmd::Batch(cmds)) = cmd else {
            panic!("expected a Batch, got {cmd:?}");
        };
        assert!(cmds
            .iter()
            .any(|c| matches!(c, Cmd::ClearSyntaxState { document_id } if *document_id == doc_id)));
        assert!(
            cmds.iter()
                .any(|c| matches!(c, Cmd::DebouncedSyntaxParse { .. })),
            "plain text still needs indentation folding: {cmds:?}"
        );
    }

    #[test]
    fn scrolling_out_of_the_highlight_window_requests_a_new_one() {
        let mut model = AppModel::new(800, 600, 1.0);
        let document_id = model.document().id.unwrap();
        {
            let doc = model.document_mut();
            doc.language = LanguageId::Sql;
            doc.buffer = ropey::Rope::from_str(&"select 1;\n".repeat(900_000));
        }
        let plan = crate::syntax::window::plan_for(&model, document_id).expect("windowed");
        assert_eq!(plan.window.anchor, 0);
        let covered = plan.window.lines.clone();
        let mut highlights = SyntaxHighlights::new(LanguageId::Sql, 0);
        highlights.window = Some(Box::new(plan.window));
        model.document_mut().syntax_highlights = Some(highlights);
        assert!(follow_highlight_window(&model).is_none(), "view is covered");

        model.editor_mut().viewport.top_line = covered.end + 10;
        assert!(matches!(
            follow_highlight_window(&model),
            Some(Cmd::DebouncedSyntaxParse { delay_ms: 0, .. })
        ));
        let replanned = crate::syntax::window::plan_for(&model, document_id).unwrap();
        assert!(replanned.window.lines.contains(&(covered.end + 10)));
    }
}
