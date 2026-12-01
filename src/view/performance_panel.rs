//! One Performance body for docked and floating hosts. Its private boxes use
//! local layout handles; only host chrome needs globally addressable keys.

#[cfg(debug_assertions)]
use crate::layout::{
    snapshot::snap, CellMeasure, Dir, ElementDecl, LayoutNodeId, RowListView, ScrollDecl, Sizing,
    SizingAxes, UiTree,
};
use crate::model::editor_area::Rect;
use crate::model::AppModel;
use crate::perf::PerfStats;
#[cfg(debug_assertions)]
use crate::theme::Color;

#[cfg(debug_assertions)]
use super::scrollbar::{render_scrollbar, ScrollbarColors, ScrollbarGeometry, ScrollbarState};
use super::{Frame, TextPainter};

#[cfg(debug_assertions)]
use super::FontRole;
#[cfg(debug_assertions)]
use crate::perf::{CompletedPerfView, ObservationMode, PerfStage};

#[cfg(debug_assertions)]
#[derive(Clone, Copy)]
enum BreakdownRow {
    Stage(PerfStage),
    Untracked,
}

#[cfg(debug_assertions)]
struct BodyLayout {
    summary: Rect,
    stage_heading: Rect,
    stage_rows: Rect,
    footer: Rect,
    scroll: RowListView,
    scrollbar_track: Option<Rect>,
}

#[cfg(debug_assertions)]
fn band(height: f32) -> ElementDecl {
    ElementDecl {
        sizing: SizingAxes::new(Sizing::GROW, Sizing::Fixed(height)),
        ..Default::default()
    }
}

#[cfg(debug_assertions)]
impl BodyLayout {
    fn new(model: &AppModel, viewport: Rect, row_count: usize) -> Self {
        let scale = model.metrics.scale_factor as f32;
        let pad = model.metrics.padding_large as f32;
        let line = model.line_height as f32;
        let row = stage_row_height(model) as f32;
        let summary_height = line + pad;
        let heading_height = line + model.metrics.padding_small as f32;
        let rows_height = row * row_count.max(1) as f32;
        let footer_height = line * 2.0 + pad;
        let content_height =
            (summary_height + heading_height + rows_height + footer_height).ceil() as usize;
        let scroll = RowListView::from_pixel_scroll(
            viewport,
            1.0,
            content_height,
            model.ui.performance_scroll_px,
        );
        let scrollbar_track = (scroll.max_scroll_pixels() > 0).then(|| {
            let width = (10.0 * scale).min(viewport.width.max(0.0));
            Rect::new(
                viewport.x + viewport.width - width,
                viewport.y,
                width,
                viewport.height,
            )
        });
        let content_viewport = Rect::new(
            viewport.x,
            viewport.y,
            (viewport.width - scrollbar_track.map_or(0.0, |track| track.width)).max(0.0),
            viewport.height,
        );
        let mut tree = UiTree::new();
        let (_, (summary, stage_heading, stage_rows, footer)) = tree.node_with(
            ElementDecl {
                dir: Dir::Column,
                sizing: SizingAxes::grow(),
                clip: true,
                scroll: Some(ScrollDecl {
                    offset_y: scroll.scroll_offset_pixels() as f32,
                    ..Default::default()
                }),
                ..Default::default()
            },
            |tree| {
                (
                    tree.leaf(band(summary_height)),
                    tree.leaf(band(heading_height)),
                    tree.leaf(band(rows_height)),
                    tree.leaf(band(footer_height)),
                )
            },
        );
        let mut measure = CellMeasure {
            char_width: model.char_width,
            line_height: model.line_height as f32,
        };
        let solved = tree.solve(content_viewport, model.metrics.scale_factor, &mut measure);
        // Every band shares the same horizontal inset.
        let rect = |id: LayoutNodeId| {
            let band = solved
                .local_rect(id)
                .expect("the body tree declares every local section");
            Rect::new(
                band.x + pad,
                band.y,
                (band.width - pad * 2.0).max(0.0),
                band.height,
            )
        };
        Self {
            summary: rect(summary),
            stage_heading: rect(stage_heading),
            stage_rows: rect(stage_rows),
            footer: rect(footer),
            scroll,
            scrollbar_track,
        }
    }
}

#[cfg(debug_assertions)]
fn stage_row_height(model: &AppModel) -> usize {
    model.line_height + model.metrics.padding_small
}

#[cfg(debug_assertions)]
fn stage_color(stage: PerfStage, background: Color) -> u32 {
    let argb = stage.color();
    Color::rgb((argb >> 16) as u8, (argb >> 8) as u8, argb as u8)
        .with_min_contrast(background, 4.5)
        .to_argb_u32()
}

#[cfg(debug_assertions)]
pub fn scroll_limit(model: &AppModel, viewport: Rect, perf: &PerfStats) -> usize {
    let view = perf.completed_view();
    let row_count = visible_stages(view).len() + usize::from(view.untracked_mean().is_some());
    BodyLayout::new(model, viewport, row_count)
        .scroll
        .max_scroll_pixels()
}

#[cfg(not(debug_assertions))]
pub fn scroll_limit(_model: &AppModel, _viewport: Rect, _perf: &PerfStats) -> usize {
    0
}

#[cfg(debug_assertions)]
fn visible_stages(view: CompletedPerfView<'_>) -> Vec<PerfStage> {
    PerfStage::ALL
        .into_iter()
        .filter(|stage| {
            view.samples()
                .any(|sample| !sample.stages[stage.index()].is_zero())
        })
        .collect()
}

#[cfg(debug_assertions)]
pub fn render(
    frame: &mut Frame,
    painter: &mut TextPainter,
    model: &AppModel,
    viewport: Rect,
    perf: &PerfStats,
) {
    // Hosts reach this from redraw paths whose painters sit in different
    // roles; the panel is chrome, so it owns its font rather than inherit one.
    let mut painter = painter.with_font(FontRole::Code);
    let painter = &mut *painter;
    let view = perf.completed_view();
    let stages = visible_stages(view);
    let has_untracked = view.untracked_mean().is_some();
    let layout = BodyLayout::new(model, viewport, stages.len() + usize::from(has_untracked));
    let fg = model.theme.sidebar.foreground.to_argb_u32();
    let muted = model.theme.tab_bar.inactive_foreground.to_argb_u32();
    let border = model.theme.sidebar.border.to_argb_u32();
    let stage_colors =
        PerfStage::ALL.map(|stage| stage_color(stage, model.theme.sidebar.background));
    // Scrolled sections sit above the window's first row once the offset
    // exceeds the body's own y, so every vertical position here is signed.
    let lh = model.line_height as isize;
    frame.push_clip(viewport);
    frame.fill_rect(viewport, model.theme.sidebar.background.to_argb_u32());

    let half_pad = (model.metrics.padding_large / 2) as isize;
    let gap = model.char_width.ceil() as usize;

    // One line for the whole frame; the stages below are the detail.
    let (sx, sy, sw, _) = snap_signed(layout.summary);
    let sy = sy + half_pad;
    let summary = format!(
        "{} · avg {} · p95 {}",
        format_ms(view.latest().map(|sample| sample.frame_time)),
        format_ms_compact(view.frame_mean()),
        format_ms_compact(view.frame_p95()),
    );
    let frames = format!("{} frames", view.sample_count());
    let frames_width = painter.measure_width(&frames).ceil() as usize;
    let summary = painter.truncate_to_width(&summary, sw.saturating_sub(frames_width + gap) as f32);
    label(frame, painter, sx, sy, &summary, fg);
    right_label(frame, painter, sx + sw, sy, &frames, muted);

    // Stage name, history, latest and mean share one row per stage.
    let (rx, ry, rw, _) = snap_signed(layout.stage_rows);
    let value_width = painter.measure_width("000.00").ceil() as usize + gap * 2;
    let values_x = (rx + rw).saturating_sub(value_width * 2);
    let name_width = (rw * 2 / 5).min(gap * 11).min(values_x.saturating_sub(rx));
    let spark_x = rx + name_width + gap;
    let spark_width = values_x.saturating_sub(spark_x + gap);
    let show_history = spark_width >= gap * 4;

    let (_, hy, _, _) = snap_signed(layout.stage_heading);
    label(frame, painter, rx, hy, "STAGE · ms", muted);
    right_label(frame, painter, rx + rw - value_width, hy, "LAST", muted);
    right_label(frame, painter, rx + rw, hy, "MEAN", muted);

    let row_height = stage_row_height(model).max(1);
    if stages.is_empty() && !has_untracked {
        label(frame, painter, rx, ry, "No stage samples yet", muted);
    }
    let rows = stages
        .into_iter()
        .map(BreakdownRow::Stage)
        .chain(has_untracked.then_some(BreakdownRow::Untracked));
    for (i, row) in rows.enumerate() {
        let row_y = ry + (i * row_height) as isize;
        if row_y + (row_height as isize) < viewport.y as isize
            || row_y > (viewport.y + viewport.height) as isize
        {
            continue;
        }
        let (name, color, latest, mean) = match row {
            BreakdownRow::Stage(stage) => (
                if show_history {
                    stage.short_label()
                } else {
                    stage.label()
                },
                stage_colors[stage.index()],
                view.latest().map(|sample| sample.stages[stage.index()]),
                view.stage_mean(stage),
            ),
            BreakdownRow::Untracked => (
                "Untracked",
                muted,
                view.latest().and_then(|sample| sample.untracked),
                view.untracked_mean().map(|(duration, _)| duration),
            ),
        };
        let name_room = if show_history {
            name_width
        } else {
            values_x.saturating_sub(rx + gap)
        };
        let name = painter.truncate_to_width(name, name_room as f32);
        painter.draw_signed(frame, rx, row_y, &name, color);
        if show_history {
            frame.draw_sparkline(
                spark_x,
                row_y + (model.metrics.padding_small / 2) as isize,
                spark_width,
                model
                    .line_height
                    .saturating_sub(model.metrics.padding_small),
                view.samples().map(|sample| match row {
                    BreakdownRow::Stage(stage) => Some(sample.stages[stage.index()]),
                    BreakdownRow::Untracked => sample.untracked,
                }),
                color,
                model.theme.sidebar.background.to_argb_u32(),
            );
        }
        right_label(
            frame,
            painter,
            rx + rw - value_width,
            row_y,
            &format_stage_ms(latest),
            fg,
        );
        right_label(
            frame,
            painter,
            rx + rw,
            row_y,
            &format_stage_ms(mean),
            muted,
        );
    }

    let (fx, fy, fw, _) = snap_signed(layout.footer);
    let fy = fy + half_pad;
    fill_signed(frame, fx, fy - half_pad, fw, 1, border);
    let (hits, misses) = view.lifetime_cache_counts();
    let cache = match (view.lifetime_cache_hit_rate(), view.latest()) {
        (Some(rate), Some(sample)) if hits + misses > 0 => format!(
            "Glyph cache {rate:.1}% · {} entries · {misses} misses",
            sample.cache_entries
        ),
        _ => "Glyph cache · no lookups yet".to_owned(),
    };
    let cache = painter.truncate_to_width(&cache, fw as f32);
    label(frame, painter, fx, fy, &cache, muted);
    let mixed = view.latest().is_some_and(|latest| {
        view.samples()
            .any(|sample| sample.observation_mode != latest.observation_mode)
    });
    let note = match view.latest().map(|sample| sample.observation_mode) {
        None => "Awaiting rendered frame",
        Some(_) if mixed => "Mixed capture modes",
        Some(ObservationMode::Hidden) => "Latest frame captured hidden",
        Some(ObservationMode::DockOpen | ObservationMode::FloatingOpen) => "Panel paint included",
    };
    let note = painter.truncate_to_width(note, fw as f32);
    label(frame, painter, fx, fy + lh, &note, muted);
    if let Some(track) = layout.scrollbar_track {
        let state = ScrollbarState::new(
            layout.scroll.content_height_pixels(),
            viewport.height.max(0.0) as usize,
            layout.scroll.scroll_offset_pixels(),
        );
        render_scrollbar(
            frame,
            &ScrollbarGeometry::vertical(track, &state),
            false,
            &ScrollbarColors::from(&model.theme.scrollbar),
        );
    }
    frame.pop_clip();
}

#[cfg(not(debug_assertions))]
pub fn render(
    _frame: &mut Frame,
    _painter: &mut TextPainter,
    _model: &AppModel,
    _viewport: Rect,
    _perf: &PerfStats,
) {
}

#[cfg(debug_assertions)]
fn ms(duration: std::time::Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

#[cfg(debug_assertions)]
fn format_ms(duration: Option<std::time::Duration>) -> String {
    duration.map_or_else(|| "—".to_owned(), |d| format!("{:.2} ms", ms(d)))
}

/// Unit-less, one-decimal milliseconds for cells too narrow for `format_ms`.
#[cfg(debug_assertions)]
fn format_ms_compact(duration: Option<std::time::Duration>) -> String {
    duration.map_or_else(|| "—".to_owned(), |d| format!("{:.1}", ms(d)))
}

/// Unit-less milliseconds for the stage columns, whose heading names the unit.
#[cfg(debug_assertions)]
fn format_stage_ms(duration: Option<std::time::Duration>) -> String {
    duration.map_or_else(|| "—".to_owned(), |d| format!("{:.2}", ms(d)))
}

#[cfg(debug_assertions)]
fn label(frame: &mut Frame, painter: &mut TextPainter, x: usize, y: isize, text: &str, color: u32) {
    painter
        .with_font(FontRole::Code)
        .draw_signed(frame, x, y, text, color);
}

/// Snap a scrolled rect without clamping its top: `snap` pins a negative y to
/// the frame's first row, which displaces everything scrolled above it.
#[cfg(debug_assertions)]
fn snap_signed(rect: Rect) -> (usize, isize, usize, usize) {
    let (x, _, width, _) = snap(rect);
    let top = rect.y.round() as isize;
    let bottom = (rect.y + rect.height).round() as isize;
    (x, top, width, (bottom - top).max(0) as usize)
}

#[cfg(debug_assertions)]
fn fill_signed(frame: &mut Frame, x: usize, y: isize, width: usize, height: usize, color: u32) {
    frame.fill_rect(
        Rect::new(x as f32, y as f32, width as f32, height as f32),
        color,
    );
}

#[cfg(debug_assertions)]
fn right_label(
    frame: &mut Frame,
    painter: &mut TextPainter,
    right: usize,
    y: isize,
    text: &str,
    color: u32,
) {
    let mut ui = painter.with_font(FontRole::Code);
    let width = ui.measure_width(text).round().max(0.0) as usize;
    ui.draw_signed(frame, right.saturating_sub(width), y, text, color);
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;
    use crate::view::GlyphCache;

    #[test]
    fn scrollable_body_reserves_a_gutter_at_wide_and_narrow_widths() {
        let mut model = AppModel::new(400, 600, 1.0);
        model.line_height = 20;
        for width in [250.0, 400.0] {
            let layout = BodyLayout::new(&model, Rect::new(0.0, 0.0, width, 500.0), 40);
            let track = layout.scrollbar_track.expect("body should scroll");
            assert!(layout.stage_rows.x + layout.stage_rows.width <= track.x);
            assert!(layout.footer.x + layout.footer.width <= track.x);
        }
    }

    #[test]
    fn paints_the_same_whatever_font_role_the_host_painter_is_in() {
        let code = fontdue::Font::from_bytes(
            include_bytes!("../../assets/JetBrainsMono.ttf") as &[u8],
            fontdue::FontSettings::default(),
        )
        .unwrap();
        let ui = fontdue::Font::from_bytes(
            include_bytes!("../../assets/Inter-Regular.ttf") as &[u8],
            fontdue::FontSettings::default(),
        )
        .unwrap();
        let model = AppModel::new(400, 600, 1.0);
        let perf = PerfStats::default();
        let viewport = Rect::new(0.0, 0.0, 300.0, 400.0);
        let paint = |role| {
            let (mut code_cache, mut ui_cache) = (GlyphCache::default(), GlyphCache::default());
            let mut painter = TextPainter::new(&code, &mut code_cache, 14.0, 11.0, 8.0, 18)
                .with_ui_font(&ui, &mut ui_cache, role);
            let mut buffer = vec![0u32; 300 * 400];
            render(
                &mut Frame::new(&mut buffer, 300, 400),
                &mut painter,
                &model,
                viewport,
                &perf,
            );
            buffer
        };
        assert!(paint(FontRole::Code) == paint(FontRole::Ui));
    }

    #[test]
    fn a_short_viewport_never_paints_outside_itself() {
        let code = fontdue::Font::from_bytes(
            include_bytes!("../../assets/JetBrainsMono.ttf") as &[u8],
            fontdue::FontSettings::default(),
        )
        .unwrap();
        let ui = fontdue::Font::from_bytes(
            include_bytes!("../../assets/Inter-Regular.ttf") as &[u8],
            fontdue::FontSettings::default(),
        )
        .unwrap();
        let mut perf = PerfStats::default();
        for _ in 0..8 {
            perf.record_stage_elapsed(PerfStage::TabBar, std::time::Duration::from_micros(300));
            perf.record_frame_time();
        }
        let mut model = AppModel::new(400, 600, 1.0);
        for scroll in [0, 40, 10_000] {
            model.ui.performance_scroll_px = scroll;
            for height in [60.0, 150.0, 300.0] {
                let viewport = Rect::new(20.0, 100.0, 260.0, height);
                let (mut code_cache, mut ui_cache) = (GlyphCache::default(), GlyphCache::default());
                let mut painter = TextPainter::new(&code, &mut code_cache, 14.0, 11.0, 8.0, 18)
                    .with_ui_font(&ui, &mut ui_cache, FontRole::Ui);
                const SENTINEL: u32 = 0xFF01_0203;
                let mut buffer = vec![SENTINEL; 300 * 600];
                render(
                    &mut Frame::new(&mut buffer, 300, 600),
                    &mut painter,
                    &model,
                    viewport,
                    &perf,
                );
                for (index, pixel) in buffer.iter().enumerate() {
                    let (x, y) = ((index % 300) as f32, (index / 300) as f32);
                    if !viewport.contains(x, y) {
                        assert_eq!(
                            *pixel, SENTINEL,
                            "painted outside at ({x}, {y}) height={height} scroll={scroll}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn scrolled_body_paints_the_same_near_the_window_top_as_further_down() {
        // Sections scrolled above the window's first row used to snap to y=0
        // and paint over the rows and footer below them.
        let code = fontdue::Font::from_bytes(
            include_bytes!("../../assets/JetBrainsMono.ttf") as &[u8],
            fontdue::FontSettings::default(),
        )
        .unwrap();
        let ui = fontdue::Font::from_bytes(
            include_bytes!("../../assets/Inter-Regular.ttf") as &[u8],
            fontdue::FontSettings::default(),
        )
        .unwrap();
        let mut perf = PerfStats::default();
        for frame in 0..12_u64 {
            // Samples are published only for frames that were started.
            perf.start_frame();
            for (index, stage) in PerfStage::ALL.into_iter().take(14).enumerate() {
                let micros = 100 + 37 * index as u64 + 53 * (frame % 5);
                perf.record_stage_elapsed(stage, std::time::Duration::from_micros(micros));
            }
            perf.record_frame_time();
        }
        let mut model = AppModel::new(340, 1500, 1.0);
        // The compact body is sized from text metrics, which a model has only
        // once a renderer measured its font.
        model.line_height = 18;
        model.char_width = 8.0;
        const WIDTH: usize = 340;
        const HEIGHT: usize = 1500;
        let (near_top, lower) = (30.0, 1200.0);
        let paint = |model: &AppModel, y: f32| {
            let viewport = Rect::new(20.0, y, 300.0, 100.0);
            let (mut code_cache, mut ui_cache) = (GlyphCache::default(), GlyphCache::default());
            let mut painter = TextPainter::new(&code, &mut code_cache, 14.0, 11.0, 8.0, 18)
                .with_ui_font(&ui, &mut ui_cache, FontRole::Ui);
            let mut buffer = vec![0u32; WIDTH * HEIGHT];
            render(
                &mut Frame::new(&mut buffer, WIDTH, HEIGHT),
                &mut painter,
                model,
                viewport,
                &perf,
            );
            let top = y as usize * WIDTH;
            buffer[top..top + 100 * WIDTH].to_vec()
        };
        let limit = scroll_limit(&model, Rect::new(20.0, near_top, 300.0, 100.0), &perf);
        assert!(
            limit > 200,
            "fixture must scroll well past its own y: {limit}"
        );
        assert!(limit < lower as usize, "the lower copy must stay on screen");
        for scroll in [0, 20, 31, 140, limit / 2, limit] {
            model.ui.performance_scroll_px = scroll;
            let (a, b) = (paint(&model, near_top), paint(&model, lower));
            if let Some(index) = a.iter().zip(&b).position(|(a, b)| a != b) {
                panic!(
                    "scroll={scroll}: differs at ({}, {})",
                    index % WIDTH,
                    index / WIDTH
                );
            }
        }
    }

    #[test]
    fn stage_columns_show_sub_millisecond_values_without_a_unit() {
        assert_eq!(
            format_stage_ms(Some(std::time::Duration::from_micros(453))),
            "0.45"
        );
        assert_eq!(format_stage_ms(None), "—");
    }
}
