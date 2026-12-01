//! Small form controls used by the native component gallery.
//! Callers own interaction state.

use super::geometry::WidgetRect;
use super::{Frame, TextPainter};
use crate::model::Rect;
use crate::theme::Theme;

pub fn render_select(
    frame: &mut Frame,
    painter: &mut TextPainter,
    theme: &Theme,
    rect: WidgetRect,
    label: &str,
    open: bool,
    scale: f64,
) {
    let colors = &theme.overlay;
    frame.draw_bordered_rect(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        colors.recessed_wash.to_argb_u32(),
        if open { colors.accent } else { colors.hairline }.to_argb_u32(),
    );
    let px = |n: f64| (n * scale).round() as usize;
    let size = (13.0 * scale) as f32;
    // Text, then a chevron box on the trailing edge; the label never runs
    // under the chevron.
    let chevron_box = px(28.0);
    let label = painter.truncate_sized(
        label,
        size,
        rect.w.saturating_sub(px(10.0) + chevron_box) as f32,
        super::helpers::EllipsisSide::End,
    );
    frame.push_clip(Rect::new(
        rect.x as f32,
        rect.y as f32,
        rect.w as f32,
        rect.h as f32,
    ));
    let line_height = painter.line_height_for_size(size);
    let text_y = rect.y + rect.h.saturating_sub(line_height) / 2;
    painter.draw_sized(
        frame,
        rect.x + px(10.0),
        text_y,
        &label,
        size,
        0.0,
        colors.text_primary.to_argb_u32(),
    );
    draw_chevron_down(
        frame,
        rect.x + rect.w.saturating_sub(chevron_box / 2),
        rect.y + rect.h / 2,
        scale,
        if open {
            colors.text_primary
        } else {
            colors.text_dim
        }
        .to_argb_u32(),
    );
    frame.pop_clip();
}

/// A downward chevron centred on (`cx`, `cy`): two diagonal strokes, four
/// logical pixels each way, drawn as scaled squares so it stays crisp at any
/// display scale without a font glyph.
fn draw_chevron_down(frame: &mut Frame, cx: usize, cy: usize, scale: f64, color: u32) {
    let half = ((4.0 * scale).round() as usize).max(2);
    let thick = ((1.5 * scale).round() as usize).max(1);
    let top = cy.saturating_sub(half.div_ceil(2));
    for step in 0..=half {
        let y = top + step;
        frame.fill_rect_px((cx + step).saturating_sub(half), y, thick, thick, color);
        frame.fill_rect_px(cx + half - step, y, thick, thick, color);
    }
}

pub fn render_field_surface(frame: &mut Frame, theme: &Theme, rect: WidgetRect, focused: bool) {
    let colors = &theme.overlay;
    frame.draw_bordered_rect(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        colors.recessed_wash.to_argb_u32(),
        if focused {
            colors.accent
        } else {
            colors.hairline
        }
        .to_argb_u32(),
    );
}
