//! The unified overlay surface: one component (chrome, header, sectioned
//! list, footer) driving every palette/picker/popup in the editor.
//!
//! Phase 1 ([docs/feature/overlay-surface.md](../../docs/feature/overlay-surface.md))
//! implements `Anchor::Centered`, `Header`, `Body::List`, and `Footer` —
//! enough to render the command palette. Tabs, `ListWithPanel`, `Zones`,
//! and `Fields` land with the phases that consume them.
//!
//! `layout()` is the single source of truth shared by rendering and
//! hit-testing.

#[path = "settings_page.rs"]
mod settings_page;
pub use settings_page::visible_count as settings_visible_count;

pub(crate) fn settings_field_options(
    spec: &OverlaySpec,
    layout: &OverlayLayout,
    row_index: usize,
) -> Option<super::TextFieldOptions> {
    let Body::List { sections, .. } = &spec.body else {
        return None;
    };
    let rows = flatten_rows(sections);
    layout.settings_items.iter().find_map(|(display, rect)| {
        let DisplayRow::Row(row, index) = rows.get(*display)? else {
            return None;
        };
        (index.0 == row_index)
            .then(|| settings_page::field_options(row, *rect, layout.scale_factor))
            .flatten()
    })
}

use super::frame::{FontRole, Frame, RoundedRectMaskCache, TextPainter};
use super::geometry::WidgetRect;
use super::helpers::EllipsisSide;
use super::scrollbar::{
    render_scrollbar, ScrollbarColors, ScrollbarGeometry, ScrollbarState, SCROLLBAR_WIDTH_LOGICAL,
};
use crate::layout::{
    Content, Dir, ElementDecl, FloatAnchor, FloatDecl, LayoutSnapshot, Padding, RowListDecl,
    Sizing, SizingAxes, UiKey, UiTree,
};
use crate::model::editor_area::Rect;
#[cfg(test)]
use crate::theme::OverlayTheme;

/// Logical-px chrome constants for `Anchor::Centered`, per the Visual
/// Language spec in overlay-surface.md. All rendered as
/// `round(v * scale_factor)`, with a 1px floor for strokes.
pub(super) mod dims {
    pub const RADIUS: f32 = 10.0;
    /// `Anchor::Cursor` chrome radius (Visual Language > Chrome).
    pub const RADIUS_CURSOR: f32 = 8.0;
    pub const HEADER_PAD_X: f32 = 16.0;
    pub const PAD_Y: f32 = 12.0;
    pub const ROW_HEIGHT: f32 = 30.0;
    pub const ROW_INSET: f32 = 6.0;
    pub const ROW_RADIUS: f32 = 6.0;
    /// Completion row height/pad/radius (Visual Language > Rows: "Completion").
    pub const ROW_HEIGHT_CURSOR: f32 = 24.0;
    pub const ROW_INSET_CURSOR: f32 = 4.0;
    pub const ROW_RADIUS_CURSOR: f32 = 5.0;
    pub const ROW_ICON_W: f32 = 18.0;
    pub const ROW_TEXT_PAD_X: f32 = 8.0;
    pub const FOOTER_HEIGHT: f32 = 30.0;
    // The centered-Y, cursor-gap, and cursor-width-floor constants moved to
    // `layout::anchor::dims` with the placement functions.
    /// Gap between chips within one chord step's keycap accessory.
    pub const CHIP_GAP: f32 = 4.0;
    /// Message text metrics (drop overlay): the stacking line
    /// height (17px clears the 13px glyphs) and the monospace cell width
    /// backing `cell_measure` — the painter-free fallback used by tests
    /// and painterless contexts. The real render/hit-test paths measure
    /// through the glyph cache (`layout::PainterMeasure`) instead; at 1x
    /// the two agree (0.6·13 = 7.8 rounds to 8).
    pub const ZONE_LINE_H: f32 = 17.0;
    pub const ZONE_CELL_W: f32 = 8.0;
    /// Theme-swatch dots (theme picker): diameter, intra-strip gap, and the
    /// gap between the strip and the ✓ active mark.
    pub const SWATCH_D: f32 = 7.0;
    pub const SWATCH_GAP: f32 = 3.0;
    pub const SWATCH_CHECK_GAP: f32 = 6.0;
    /// Gap between chord steps in a keycap accessory (Visual Language >
    /// Keycaps: "6px gap between steps").
    pub const CHIP_STEP_GAP: f32 = 6.0;
    /// Top/bottom panel padding for `Fields`/`Message` bodies, which have no
    /// header row to anchor against.
    pub const PANEL_PAD_Y: f32 = 12.0;
    /// Tab bar region height (Search Everywhere only — overlay-surface.md
    /// Regions: "TabBar (optional, 32h)").
    pub const TAB_BAR_HEIGHT: f32 = 32.0;
    pub const TAB_PAD_X: f32 = 12.0;
    pub const TAB_UNDERLINE_H: f32 = 2.0;
    /// Label row height in a `Fields` body (one line of `SIZE_INPUT` text).
    pub const FIELD_LABEL_H: f32 = 20.0;
    /// Gap between a field's label and its input box.
    pub const FIELD_LABEL_GAP: f32 = 4.0;
    /// Gap between successive fields in a `Fields` body.
    pub const FIELD_SPACING: f32 = 12.0;
}

/// The three-size type scale (input / rows / metadata), in logical px.
pub const SIZE_INPUT: f32 = 14.0;
pub const SIZE_ROW: f32 = 13.0;
pub const SIZE_META: f32 = 11.0;

/// Minimal-reveal scroll-window math for a flat list of selectable rows —
/// shared by every list-body modal context (command palette, file finder,
/// recent files, theme picker). Moved here from the now-deleted
/// `view::selectable_list` (Phase 3: that module's *rendering* helpers had
/// no consumers outside `modal.rs` once every context migrated to
/// `OverlaySurface`, but this scroll math is the one piece every context
/// still needs — it becomes the only path, per overlay-surface.md
/// Behaviour).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectableListViewport {
    pub selected_index: usize,
    pub scroll_offset: usize,
    pub visible_count: usize,
    pub items_after: usize,
}

impl SelectableListViewport {
    /// Computes a viewport assuming no prior scroll position (window starts at
    /// the top). Kept for callers that don't track scroll state across
    /// renders; prefer [`Self::compute_from`] when a previous scroll offset is
    /// available, since it implements minimal-reveal scrolling instead of
    /// always pinning to an edge.
    #[cfg(test)]
    pub fn compute(total_items: usize, selected_index: usize, max_visible_items: usize) -> Self {
        Self::compute_from(total_items, selected_index, max_visible_items, 0)
    }

    /// Minimal-reveal scrolling: the visible window is only moved when
    /// `selected_index` falls outside `[previous_scroll_offset,
    /// previous_scroll_offset + max_visible_items)`. When it does, the window
    /// moves by the minimum amount needed to bring the selection back into
    /// view — scrolling up just enough if the selection moved above the
    /// window, or down just enough if it moved below — rather than
    /// unconditionally recomputing from scratch and pinning the selection to
    /// an edge.
    pub fn compute_from(
        total_items: usize,
        selected_index: usize,
        max_visible_items: usize,
        previous_scroll_offset: usize,
    ) -> Self {
        let selected_index = selected_index.min(total_items.saturating_sub(1));
        let visible_count = total_items.min(max_visible_items);

        let max_scroll_offset = total_items.saturating_sub(max_visible_items);
        let mut scroll_offset = previous_scroll_offset.min(max_scroll_offset);

        if selected_index < scroll_offset {
            // Selection moved above the visible window: scroll up just enough.
            scroll_offset = selected_index;
        } else if selected_index >= scroll_offset + max_visible_items {
            // Selection moved below the visible window: scroll down just enough.
            scroll_offset = selected_index + 1 - max_visible_items;
        }

        let items_after = total_items.saturating_sub(scroll_offset + max_visible_items);

        Self {
            selected_index,
            scroll_offset,
            visible_count,
            items_after,
        }
    }
}

#[inline]
fn scaled(v: f32, scale_factor: f64) -> usize {
    (v as f64 * scale_factor).round().max(1.0) as usize
}

#[inline]
fn size_px(logical: f32, scale_factor: f64) -> f32 {
    (logical as f64 * scale_factor) as f32
}

/// Horizontal padding inside the header, in physical px — exposed so
/// `view::caret` can position the IME caret rect inside the header without
/// duplicating the layout constant.
pub fn header_pad_x(scale_factor: f64) -> usize {
    scaled(dims::HEADER_PAD_X, scale_factor)
}

/// A modal width rule: percent of window width, clamped to a logical-px
/// min/max, then clamped again to leave a margin against the window edges.
/// (Moved to `layout::anchor` so the layout engine and this surface share
/// one implementation; re-exported here for existing consumers.)
pub use crate::layout::anchor::WidthRule;

/// The open Settings form dropdown's panel, visible rows and option count.
pub fn settings_select_popup_extent(
    spec: &OverlaySpec,
    layout: &OverlayLayout,
) -> Option<(crate::view::geometry::WidgetRect, usize, usize)> {
    settings_page::select_popup_extent(spec, layout)
}

/// The state mark beside a Settings record. Each state has its own shape, so
/// the marks stay distinguishable without relying on color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordMark {
    /// Filled dot: the process is up.
    Running,
    /// Ring: configured and waiting for a matching file.
    Idle,
    /// Square: cannot run (not installed, or it failed).
    Attention,
    /// Dash: switched off.
    Off,
}

pub struct SettingsRecord<'a> {
    pub id: &'a str,
    pub detail: String,
    pub enabled: bool,
    /// Live state for records that have one (language servers).
    pub status: Option<(RecordMark, &'static str)>,
}

/// One cell of a form's health strip: a caption, its current value and an
/// optional state mark.
pub struct HealthCell<'a> {
    pub label: &'static str,
    pub value: std::borrow::Cow<'a, str>,
    pub mark: Option<RecordMark>,
}

pub struct SettingsCollection<'a> {
    /// At-a-glance state of the open entry, drawn beneath the form's title.
    pub health: Vec<HealthCell<'a>>,
    pub enable_label: Option<&'static str>,
    pub select_cursor: usize,
    pub select_scroll: usize,
    pub hovered: Option<crate::messages::SettingsCollectionAction>,
    pub title: &'static str,
    pub description: &'static str,
    pub records: Vec<SettingsRecord<'a>>,
    pub selected: Option<&'a str>,
    pub scroll: usize,
    pub advanced: bool,
    pub enabled: bool,
    pub open_select: Option<usize>,
}

// One spec is built per frame and never stored in bulk, so the Settings
// variant's size costs nothing worth an allocation.
#[allow(clippy::large_enum_variant)]
pub enum Anchor<'a> {
    /// Preferences page with category navigation and optional subpage breadcrumb.
    Settings {
        width: WidthRule,
        subpage: bool,
        hovered_choice: Option<(usize, usize)>,
        actions_row: Option<usize>,
        /// Rows whose value differs from its default, with the default choice.
        changed: &'a [(usize, usize)],
        collection: Option<SettingsCollection<'a>>,
    },
    /// Centered X; Y follows the Chrome table's `min(h/4, Y)` class. Dims
    /// the backdrop at `dim_alpha`.
    Centered { width: WidthRule, dim_alpha: u8 },
    /// Anchored to a pixel point (physical px — the text caret rect from
    /// `view::caret::active_text_input_rect`). `(x, y)` is the caret's
    /// top-left corner and `h` its line height, so flipping above can clear
    /// the caret's own line instead of just its bottom edge. Flips above
    /// the anchor line when there isn't `panel_h` of space below; clamps to
    /// the window edges; no backdrop dim (Visual Language > Chrome).
    Cursor {
        x: usize,
        y: usize,
        h: usize,
        prefer_below: bool,
        width: WidthRule,
    },
    /// Content-sized context menu, sharing cursor placement and edge clamping.
    Menu {
        x: usize,
        y: usize,
        h: usize,
        prefer_below: bool,
        width: WidthRule,
    },
}

impl Anchor<'_> {
    fn width(&self) -> &WidthRule {
        match self {
            Anchor::Centered { width, .. }
            | Anchor::Cursor { width, .. }
            | Anchor::Menu { width, .. }
            | Anchor::Settings { width, .. } => width,
        }
    }
}

/// A Search Everywhere tab's match-count state (overlay-surface.md Search
/// Everywhere tabs table): rendered as `""` | `"142"` | animated `"···"` |
/// `"—"`. `Unavailable` also dims the label, is unclickable, and is
/// skipped by ⇥.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabCount {
    Hidden,
    N(usize),
    Pending,
    Unavailable,
}

impl TabCount {
    pub fn label(self) -> String {
        match self {
            TabCount::Hidden => String::new(),
            TabCount::N(n) => n.to_string(),
            TabCount::Pending => "\u{22ef}".to_string(), // ⋯
            TabCount::Unavailable => "\u{2014}".to_string(), // —
        }
    }

    pub fn is_available(self) -> bool {
        !matches!(self, TabCount::Unavailable)
    }
}

pub struct TabBar<'a> {
    pub tabs: &'a [(&'a str, TabCount)],
    pub active: usize,
}

pub struct Header<'a> {
    pub glyph: Option<char>,
    pub text: &'a str,
    pub placeholder: &'a str,
    /// Char index of the caret; `None` means a display-only header (no
    /// input, e.g. a future title-only context).
    pub caret: Option<usize>,
    /// Selected char range `(start, end)` in the full text's char space,
    /// ordered, end-exclusive; drawn as a wash behind the text.
    pub selection: Option<(usize, usize)>,
    /// Right-aligned dim text, e.g. `"workspace: token"`.
    pub scope: Option<&'a str>,
}

pub enum RowIcon {
    None,
    Glyph { ch: char, color: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChoicePresentation {
    Buttons,
    /// A shell command shown verbatim, with one button that copies it.
    Command,
    Checkbox,
    Disclosure,
    Select,
}

pub enum Accessory<'a> {
    SettingInput {
        content: &'a crate::editable::EditableState<crate::editable::StringBuffer>,
        focused: bool,
        browse: bool,
        line_height: usize,
        char_width: f32,
    },
    /// A configuration value that remains visible in compact forms.
    SettingValue {
        text: &'a str,
        action: Option<&'a str>,
    },
    None,
    /// Explicit preset choices. `None` active preserves off-preset config values.
    Choices {
        labels: &'a [&'a str],
        active: Option<usize>,
        presentation: ChoicePresentation,
    },
    DimText(&'a str),
    Check,
    /// Keycap chips for a keybinding: outer = chord steps, inner = the
    /// chips within a step (one per modifier, one for the key). Built by
    /// `binding_chips`; more than 4 chips total should fall back to
    /// `DimText` before reaching here (Visual Language > Keycaps).
    Keycaps(&'a [Vec<Chip>]),
    /// A strip of small color dots (theme picker palette preview), with the
    /// ✓ active mark appended when `active` — one accessory slot, so the
    /// check rides along instead of competing for it.
    Swatches {
        colors: &'a [u32],
        active: bool,
    },
}

/// One keycap chip's label (e.g. `"⌘"`, `"⇧"`, `"T"`, `"F12"`).
#[derive(Debug, Clone)]
pub struct Chip {
    pub label: String,
}

/// Split a platform keybinding display string (e.g. `"⇧⌘N"`, `"⌘K ⌘C"`) into
/// chord steps of chips — one chip per leading modifier glyph, one chip for
/// the trailing key (kept together regardless of how many glyphs it has, so
/// `"F12"` is one chip, not four). Space separates chord steps.
pub fn binding_chips(binding: &str) -> Vec<Vec<Chip>> {
    const MODIFIERS: [char; 4] = ['⌃', '⌥', '⇧', '⌘'];
    binding
        .split(' ')
        .filter(|step| !step.is_empty())
        .map(|step| {
            let mut chips: Vec<Chip> = step
                .chars()
                .take_while(|c| MODIFIERS.contains(c))
                .map(|c| Chip {
                    label: c.to_string(),
                })
                .collect();
            let mut key: String = step.chars().skip_while(|c| MODIFIERS.contains(c)).collect();
            // Windows/Linux display uses textual modifiers rather than glyphs.
            while let Some(prefix) = ["Ctrl+", "Alt+", "Shift+", "Win+"]
                .into_iter()
                .find(|prefix| key.starts_with(prefix))
            {
                chips.push(Chip {
                    label: prefix.trim_end_matches('+').to_owned(),
                });
                key = key[prefix.len()..].to_owned();
            }
            if !key.is_empty() {
                chips.push(Chip { label: key });
            }
            chips
        })
        .collect()
}

/// Total chip count across all chord steps — callers use this against the
/// >4-chip fallback threshold (Visual Language > Keycaps).
pub fn chip_count(steps: &[Vec<Chip>]) -> usize {
    steps.iter().map(Vec::len).sum()
}

/// Scroll cap for cursor-anchored list popups (the usages popup).
pub const MAX_VISIBLE_POPUP_ROWS: usize = 8;

pub struct Row<'a> {
    pub icon: RowIcon,
    pub label: &'a str,
    /// Nucleo char indices into `label`; coalesced into runs at paint time.
    pub match_indices: &'a [u32],
    /// Dim inline text (path, description); truncates before the label.
    pub detail: Option<&'a str>,
    pub accessory: Accessory<'a>,
}

pub struct Section<'a> {
    pub title: Option<&'a str>,
    pub rows: &'a [Row<'a>],
}

/// Index into the flattened concatenation of all section rows — section
/// headers are not addressable, so Up/Down naturally skip them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlatIndex(pub usize);

impl FlatIndex {
    /// Next selectable row, wrapping at the end. `total` excludes headers.
    pub fn next(self, total: usize) -> FlatIndex {
        if total == 0 {
            return FlatIndex(0);
        }
        FlatIndex((self.0 + 1) % total)
    }

    /// Previous selectable row, wrapping at the start.
    pub fn prev(self, total: usize) -> FlatIndex {
        if total == 0 {
            return FlatIndex(0);
        }
        FlatIndex((self.0 + total - 1) % total)
    }
}

pub struct Footer<'a> {
    pub leading: &'a str,
    pub trailing: &'a str,
}

/// One labeled input field in a `Body::Fields` context (Go to Line,
/// Find/Replace). The caller renders the actual editable text/selection via
/// `TextFieldRenderer` into the `WidgetRect` this layout produces —
/// `Field::text`/`caret` describe the label styling only (focused vs. dim).
pub struct Field<'a> {
    pub label: &'a str,
    /// Right-aligned text on the label row: a match count, a validation
    /// error. Painted dim, or in the error colour when `trailing_is_error`.
    pub trailing: Option<&'a str>,
    pub trailing_is_error: bool,
}

impl<'a> Field<'a> {
    pub const fn labeled(label: &'a str) -> Self {
        Self {
            label,
            trailing: None,
            trailing_is_error: false,
        }
    }
}

pub enum Body<'a> {
    List {
        sections: &'a [Section<'a>],
        selected: FlatIndex,
        /// Selectable-row offset for lists; physical pixels for Settings forms.
        scroll: usize,
        max_visible: usize,
    },
    /// Goto line, Find/Replace: labeled input fields. Field content is
    /// painted by the caller (`TextFieldRenderer`) into the geometry this
    /// layout produces (`OverlayLayout::fields`); this variant only owns the
    /// label text and which field is focused (bright vs. dim label).
    Fields {
        fields: &'a [Field<'a>],
        focused: usize,
    },
    /// Drop overlay: one notification, centered when it fits on a line and
    /// wrapped otherwise.
    Message(&'a str),
}

impl<'a> Body<'a> {
    /// Total selectable rows across all sections (headers excluded); 0 for
    /// non-list bodies.
    pub fn total_rows(&self) -> usize {
        match self {
            Body::List { sections, .. } => sections.iter().map(|s| s.rows.len()).sum(),
            Body::Fields { .. } | Body::Message(_) => 0,
        }
    }
}

pub struct OverlaySpec<'a> {
    pub anchor: Anchor<'a>,
    /// Search Everywhere only — `None` for every other context.
    pub tabs: Option<TabBar<'a>>,
    /// `None` for `Fields`/`Message` contexts, which have no header row —
    /// input-as-header is a `Body::List` convention (Visual Language >
    /// Header/input).
    pub header: Option<Header<'a>>,
    pub body: Body<'a>,
    pub footer: Option<Footer<'a>>,
    /// The row currently under the mouse in a `Body::List` — hover wash, no
    /// text lift (Visual Language "Pointer"); distinct from `selected`,
    /// which is keyboard-authoritative. Ignored for other body kinds.
    pub hover_row: Option<FlatIndex>,
}

/// One entry in the flattened, on-screen row list: either a section header
/// (not selectable) or a row paired with its `FlatIndex`.
enum DisplayRow<'a> {
    SectionHeader(&'a str),
    /// An untitled section boundary (context-menu separators): occupies a
    /// display slot, rendered as a centered hairline, never selectable.
    Separator,
    Row(&'a Row<'a>, FlatIndex),
}

fn flatten_rows<'a>(sections: &'a [Section<'a>]) -> Vec<DisplayRow<'a>> {
    let mut out = Vec::new();
    let mut flat_i = 0;
    for (i, section) in sections.iter().enumerate() {
        match section.title {
            Some(title) => out.push(DisplayRow::SectionHeader(title)),
            // Untitled non-first sections are visual separators — without
            // a slot they rendered no break at all (context-menu spec:
            // groups get a visible boundary).
            None if i > 0 => out.push(DisplayRow::Separator),
            None => {}
        }
        for row in section.rows {
            out.push(DisplayRow::Row(row, FlatIndex(flat_i)));
            flat_i += 1;
        }
    }
    out
}

/// Resolve `scroll` (a `FlatIndex`-space row offset, e.g. from
/// `SelectableListViewport`) into a display-row-space window: the first
/// visible display slot and the visible count. Section headers occupy
/// display slots but not `FlatIndex` slots, so scroll must be re-anchored
/// to the display row that actually carries that `FlatIndex` rather than
/// applied as a raw offset into `display_rows` — otherwise every header
/// above the window shifts the selected row out of view by one slot.
fn resolve_visible_window(
    display_rows: &[DisplayRow],
    scroll: usize,
    max_visible: usize,
) -> (usize, usize) {
    let visible = display_rows.len().min(max_visible);
    let scroll_display = display_rows
        .iter()
        .position(|dr| matches!(dr, DisplayRow::Row(_, FlatIndex(i)) if *i == scroll))
        .unwrap_or(scroll);
    let start = list_window_start(scroll_display, scroll, display_rows.len(), visible);
    (start, visible)
}

/// At the top, include the first section heading when there is also room for a
/// selectable row. A one-slot window must prioritize the selectable row.
fn list_window_start(
    row_display: usize,
    scroll: usize,
    display_len: usize,
    visible: usize,
) -> usize {
    let desired = if scroll == 0 && row_display < visible {
        0
    } else {
        row_display
    };
    desired.min(display_len.saturating_sub(visible))
}

/// Row-count shape of one section, without the borrowed `Row` data —
/// enough for `resolve_scroll_for_selection` to know how many display
/// slots a section's header consumes, mirroring [`Section`] for callers
/// (`update::ui`'s selection movement) that only need counts.
#[derive(Clone, Copy)]
pub struct SectionShape {
    pub has_title: bool,
    pub len: usize,
}

pub(crate) fn section_positions(shapes: &[SectionShape]) -> (Vec<usize>, usize) {
    let mut display_len = 0;
    let mut positions = Vec::new();
    for (index, shape) in shapes.iter().enumerate() {
        if shape.has_title || index > 0 {
            display_len += 1;
        }
        for _ in 0..shape.len {
            positions.push(display_len);
            display_len += 1;
        }
    }
    (positions, display_len)
}

/// Convert a scrollbar's display-row position (including headings) to a list offset.
pub fn resolve_scroll_for_display(
    shapes: &[SectionShape],
    position: usize,
    capacity: usize,
) -> usize {
    let (positions, total) = section_positions(shapes);
    scroll_for_display(&positions, total, total.min(capacity), position)
}

fn scroll_for_display(positions: &[usize], total: usize, visible: usize, position: usize) -> usize {
    if positions.is_empty() {
        return 0;
    }
    let target = position.min(total.saturating_sub(visible));
    if target == 0 {
        return 0;
    }
    let last = positions.len() - 1;
    let candidate = positions.partition_point(|&row| row < target).min(last);
    if list_window_start(positions[candidate], candidate, total, visible) < target {
        (candidate + 1).min(last)
    } else {
        candidate
    }
}

/// Header-aware equivalent of [`SelectableListViewport::compute_from`]:
/// minimal-reveal scrolling computed in *display-row* space (accounting
/// for section header slots) but expressed, like every `scroll` field, as
/// a `FlatIndex`-space row offset — so `update::ui`'s list-movement
/// helpers and [`resolve_visible_window`] (used by `layout`/`render`)
/// agree on what's visible even when sections add headers to the window.
/// With a single untitled section this reduces to exactly
/// `compute_from`'s result.
pub fn resolve_scroll_for_selection(
    shapes: &[SectionShape],
    selected: usize,
    max_visible: usize,
    previous_scroll: usize,
) -> usize {
    let (flat_to_display, display_len) = section_positions(shapes);
    if flat_to_display.is_empty() {
        return 0;
    }
    let last_flat = flat_to_display.len() - 1;
    let visible = display_len.min(max_visible);

    let selected = selected.min(last_flat);
    if selected == 0 {
        return 0;
    }
    let selected_display = flat_to_display[selected];

    let prev_display = flat_to_display[previous_scroll.min(last_flat)];
    let start = list_window_start(prev_display, previous_scroll, display_len, visible);

    let target_display = if selected_display < start {
        selected_display
    } else if selected_display >= start + visible {
        selected_display + 1 - visible
    } else {
        start
    };

    scroll_for_display(&flat_to_display, display_len, visible, target_display)
}

/// Coalesce ascending, deduplicated nucleo match char-indices into
/// contiguous `[start, end)` runs, so match highlighting can paint one
/// blend region per run instead of one per matched character.
pub fn coalesce_match_indices(indices: &[u32]) -> Vec<(u32, u32)> {
    let mut runs = Vec::new();
    let mut iter = indices.iter().copied();
    let Some(mut start) = iter.next() else {
        return runs;
    };
    let mut end = start + 1;
    for idx in iter {
        if idx == end {
            end = idx + 1;
        } else {
            runs.push((start, end));
            start = idx;
            end = idx + 1;
        }
    }
    runs.push((start, end));
    runs
}

/// The list-context header's query text, clipped to `max_width` — full text
/// when it fits, otherwise head-ellipsized so the *tail* (nearest the caret,
/// which sits at/after the end while typing) stays visible instead of
/// running off the panel. Returns `(visible, kept_from)`, `kept_from` being
/// the char index into the original `text` where the kept tail begins (0
/// when untruncated) — the caller uses it to re-express the caret's column
/// against the possibly-shorter visible string.
fn visible_header_text(
    painter: &mut TextPainter,
    size: f32,
    text: &str,
    max_width: f32,
) -> (String, usize) {
    let visible = painter.truncate_sized(text, size, max_width, EllipsisSide::Start);
    if matches!(visible, std::borrow::Cow::Borrowed(value) if value == text) {
        return (visible.into_owned(), 0);
    }
    let total_chars = text.chars().count();
    let kept_chars = visible.chars().count().saturating_sub(1); // minus the ellipsis
    (visible.into_owned(), total_chars.saturating_sub(kept_chars))
}

/// Geometry for one `Field` in a `Body::Fields` layout: the label row above
/// an input box. The caller paints actual field content (text, selection,
/// caret) into `input` via `TextFieldRenderer`.
#[derive(Clone, Copy, Debug)]
pub struct FieldLayout {
    pub label: WidgetRect,
    pub input: WidgetRect,
}

/// Solved Clay geometry for a centered or cursor-anchored surface: panel
/// chrome, header, list rows, fields, zones, footer, and scrollbar thumb.
/// Rendering and hit-testing consume this same snapshot.
pub struct OverlayLayout {
    scale_factor: f64,
    snapshot: LayoutSnapshot,
    /// Solved choice-chip rectangles, shared by painting and hit testing.
    choices: Vec<(FlatIndex, Vec<WidgetRect>)>,
    pub panel: WidgetRect,
    /// `None` unless `spec.tabs` is `Some` (Search Everywhere only).
    pub tab_bar: Option<WidgetRect>,
    /// One rect per tab, in `spec.tabs` order. Empty unless `spec.tabs` is
    /// `Some`.
    pub tab_rects: Vec<WidgetRect>,
    /// `None` when `spec.header` is `None` (`Fields`/`Message` bodies).
    pub header: Option<WidgetRect>,
    pub row_height: usize,
    /// One rect per visible display row (headers included), in list order.
    /// Empty for non-`List` bodies.
    pub rows: Vec<WidgetRect>,
    /// Pixel-scrolled form body; painting and hit testing share its clipped range.
    pub settings_viewport: Option<crate::layout::RowListView>,
    pub settings_records_viewport: Option<crate::layout::RowListView>,
    pub settings_records_scrollbar: Option<ScrollbarGeometry>,
    /// Visible form rows retain signed origins for partially scrolled text areas.
    pub(crate) settings_items: Vec<(usize, Rect)>,
    pub(crate) settings_positions: Vec<std::ops::Range<usize>>,
    /// Window the layout was solved for, so nested popups anchor in the same
    /// space as their owner.
    pub(crate) window: (usize, usize),
    /// One entry per `Body::Fields` field, in order. Empty otherwise.
    pub fields: Vec<FieldLayout>,
    /// The text rect of a `Body::Message` body.
    pub message: Option<WidgetRect>,
    pub footer: Option<WidgetRect>,
    pub scrollbar: Option<ScrollbarGeometry>,
    /// The wrapped lines and height of a `Body::Message` body, measured once
    /// in `layout_measured` and consumed by `render_message`.
    pub(crate) message_plan: Option<MessagePlan>,
}

fn float_decl(anchor: &Anchor) -> FloatDecl {
    let width = *anchor.width();
    let float_anchor = match anchor {
        Anchor::Centered { .. } | Anchor::Settings { .. } => FloatAnchor::WindowCentered,
        Anchor::Cursor {
            x,
            y,
            h,
            prefer_below,
            ..
        }
        | Anchor::Menu {
            x,
            y,
            h,
            prefer_below,
            ..
        } => FloatAnchor::Caret {
            x: *x as f32,
            y: *y as f32,
            line_h: *h as f32,
            prefer_below: *prefer_below,
        },
    };
    FloatDecl {
        anchor: float_anchor,
        z: 10,
        width: Some(width),
    }
}

fn widget_rect(rect: Rect) -> WidgetRect {
    let (x, y, w, h) = crate::layout::snapshot::snap(rect);
    WidgetRect { x, y, w, h }
}

fn solved_rect(snapshot: &LayoutSnapshot, key: UiKey) -> Option<WidgetRect> {
    snapshot.rect(key).map(widget_rect)
}

fn solved_content_rect(snapshot: &LayoutSnapshot, key: UiKey) -> Option<WidgetRect> {
    snapshot.content_rect(key).map(widget_rect)
}

fn spacer(t: &mut UiTree, height: usize) {
    t.leaf(ElementDecl {
        sizing: SizingAxes::new(Sizing::GROW, Sizing::Fixed(height as f32)),
        ..Default::default()
    });
}

/// The painter-free fallback measure: monospace cells at the historical
/// zone constants (8px cell, 17px line at 1x). Used by tests and any
/// context without a painter; the real render and hit-test paths measure
/// through the glyph cache (`layout::PainterMeasure`) instead.
pub fn cell_measure(scale_factor: f64) -> crate::layout::CellMeasure {
    crate::layout::CellMeasure {
        char_width: scaled(dims::ZONE_CELL_W, scale_factor) as f32,
        line_height: scaled(dims::ZONE_LINE_H, scale_factor) as f32,
    }
}

/// `layout_measured` with the monospace-cell fallback measure. Prefer
/// `layout_measured` with a `PainterMeasure` wherever a painter is in
/// reach — real advances wrap zone text where it actually fits.
pub fn layout(
    spec: &OverlaySpec,
    window_width: usize,
    window_height: usize,
    scale_factor: f64,
) -> OverlayLayout {
    layout_measured(
        spec,
        window_width,
        window_height,
        scale_factor,
        &mut cell_measure(scale_factor),
    )
}

/// Layout an `OverlaySpec` against the (physical-px) window size. This is
/// the one layout function the doc calls for — paint and hit-testing both
/// consume it. `measure` drives message wrapping (`Body::Message`).
pub fn layout_measured(
    spec: &OverlaySpec,
    window_width: usize,
    window_height: usize,
    scale_factor: f64,
    measure: &mut dyn crate::layout::TextMeasure,
) -> OverlayLayout {
    let mut width = *spec.anchor.width();
    if matches!(spec.anchor, Anchor::Menu { .. }) {
        width.min = (menu_content_width(spec, scale_factor, measure) as f32 / scale_factor as f32)
            .ceil()
            .clamp(width.min, width.max);
    }
    let is_cursor = matches!(&spec.anchor, Anchor::Cursor { .. } | Anchor::Menu { .. });
    let panel_w =
        crate::layout::anchor::resolve_width(&width, is_cursor, window_width, scale_factor);

    let header_h = spec
        .header
        .as_ref()
        .map(|_| scaled(SIZE_INPUT, scale_factor) + 2 * scaled(dims::PAD_Y, scale_factor));
    let row_h = scaled(
        if is_cursor {
            dims::ROW_HEIGHT_CURSOR
        } else {
            dims::ROW_HEIGHT
        },
        scale_factor,
    );
    let footer_h = spec
        .footer
        .as_ref()
        .map(|_| scaled(dims::FOOTER_HEIGHT, scale_factor));
    let tab_bar_h = spec
        .tabs
        .as_ref()
        .map(|_| scaled(dims::TAB_BAR_HEIGHT, scale_factor));
    let display_rows = match &spec.body {
        Body::List { sections, .. } => flatten_rows(sections),
        Body::Fields { .. } | Body::Message(_) => Vec::new(),
    };
    let list_info = match &spec.body {
        Body::List {
            scroll,
            max_visible,
            ..
        } => {
            let (start, visible) = resolve_visible_window(&display_rows, *scroll, *max_visible);
            // Empty lists still reserve one row for their empty-state text.
            let visible = visible.max(usize::from(display_rows.is_empty()));
            Some((start, visible, display_rows.len(), *max_visible))
        }
        Body::Fields { .. } | Body::Message(_) => None,
    };
    // Text wrapping is content measurement; the solved boxes below consume
    // its heights instead of re-deriving their stack manually.
    let message_plan = match &spec.body {
        Body::Message(text) => Some(plan_message(text, panel_w, scale_factor, measure)),
        Body::List { .. } | Body::Fields { .. } => None,
    };

    let mut tree = UiTree::new();
    tree.node(ElementDecl::default(), |t| {
        t.node(
            ElementDecl {
                key: Some(UiKey::OverlayPanel),
                dir: Dir::Column,
                sizing: SizingAxes::new(Sizing::FIT, Sizing::FIT),
                clip: true,
                float: Some(FloatDecl {
                    width: Some(width),
                    ..float_decl(&spec.anchor)
                }),
                ..Default::default()
            },
            |t| match &spec.body {
                Body::List { .. } => {
                    if let (Some(tabs), Some(height)) = (&spec.tabs, tab_bar_h) {
                        t.node(
                            ElementDecl {
                                key: Some(UiKey::OverlayTabBar),
                                dir: Dir::Row,
                                sizing: SizingAxes::new(Sizing::GROW, Sizing::Fixed(height as f32)),
                                ..Default::default()
                            },
                            |t| {
                                let tab_width = panel_w / tabs.tabs.len().max(1);
                                for index in 0..tabs.tabs.len() {
                                    t.leaf(ElementDecl {
                                        key: Some(UiKey::OverlayTab(index)),
                                        sizing: SizingAxes::new(
                                            Sizing::Fixed(tab_width as f32),
                                            Sizing::GROW,
                                        ),
                                        ..Default::default()
                                    });
                                }
                            },
                        );
                    }
                    if let Some(height) = header_h {
                        t.leaf(ElementDecl {
                            key: Some(UiKey::OverlayHeader),
                            sizing: SizingAxes::new(Sizing::GROW, Sizing::Fixed(height as f32)),
                            ..Default::default()
                        });
                    }
                    let visible = list_info.map(|(_, visible, _, _)| visible).unwrap_or(0);
                    t.leaf(ElementDecl {
                        key: Some(UiKey::OverlayRows),
                        sizing: SizingAxes::new(
                            Sizing::GROW,
                            Sizing::Fixed((visible * row_h) as f32),
                        ),
                        content: Content::RowList(RowListDecl {
                            row_height: row_h as f32,
                            count: visible,
                            scroll_offset: 0,
                        }),
                        ..Default::default()
                    });
                    if let Some(height) = footer_h {
                        t.leaf(ElementDecl {
                            key: Some(UiKey::OverlayFooter),
                            sizing: SizingAxes::new(Sizing::GROW, Sizing::Fixed(height as f32)),
                            ..Default::default()
                        });
                    }
                }
                Body::Fields { fields, .. } => {
                    let label_h = scaled(dims::FIELD_LABEL_H, scale_factor);
                    let label_gap = scaled(dims::FIELD_LABEL_GAP, scale_factor);
                    let input_h =
                        scaled(SIZE_INPUT, scale_factor) + 2 * scaled(dims::PAD_Y, scale_factor);
                    let field_spacing = scaled(dims::FIELD_SPACING, scale_factor);
                    let pad_y = scaled(dims::PANEL_PAD_Y, scale_factor);
                    let pad_x = scaled(dims::HEADER_PAD_X, scale_factor);

                    spacer(t, pad_y);
                    t.node(
                        ElementDecl {
                            dir: Dir::Column,
                            sizing: SizingAxes::new(Sizing::GROW, Sizing::FIT),
                            padding: Padding::xy(pad_x as f32, 0.0),
                            gap: field_spacing as f32,
                            ..Default::default()
                        },
                        |t| {
                            for index in 0..fields.len() {
                                t.node(
                                    ElementDecl {
                                        dir: Dir::Column,
                                        sizing: SizingAxes::new(Sizing::GROW, Sizing::FIT),
                                        gap: label_gap as f32,
                                        ..Default::default()
                                    },
                                    |t| {
                                        t.leaf(ElementDecl {
                                            key: Some(UiKey::OverlayFieldLabel(index)),
                                            sizing: SizingAxes::new(
                                                Sizing::GROW,
                                                Sizing::Fixed(label_h as f32),
                                            ),
                                            ..Default::default()
                                        });
                                        t.leaf(ElementDecl {
                                            key: Some(UiKey::OverlayFieldInput(index)),
                                            sizing: SizingAxes::new(
                                                Sizing::GROW,
                                                Sizing::Fixed(input_h as f32),
                                            ),
                                            ..Default::default()
                                        });
                                    },
                                );
                            }
                        },
                    );
                    spacer(t, pad_y);
                    if let Some(height) = footer_h {
                        t.leaf(ElementDecl {
                            key: Some(UiKey::OverlayFooter),
                            sizing: SizingAxes::new(Sizing::GROW, Sizing::Fixed(height as f32)),
                            ..Default::default()
                        });
                    }
                }
                Body::Message(_) => {
                    let pad_y = scaled(dims::PANEL_PAD_Y, scale_factor);
                    let pad_x = scaled(dims::HEADER_PAD_X, scale_factor);
                    let (_, _, height) = message_plan
                        .as_ref()
                        .expect("messages always have a measured plan");
                    spacer(t, pad_y);
                    t.leaf(ElementDecl {
                        key: Some(UiKey::OverlayMessage),
                        sizing: SizingAxes::new(Sizing::GROW, Sizing::Fixed(*height as f32)),
                        padding: Padding::xy(pad_x as f32, 0.0),
                        ..Default::default()
                    });
                    spacer(t, pad_y);
                }
            },
        );
    });

    let snapshot = tree.solve(
        Rect::new(0.0, 0.0, window_width as f32, window_height as f32),
        scale_factor,
        measure,
    );
    let panel = solved_rect(&snapshot, UiKey::OverlayPanel)
        .expect("overlay tree always declares its panel");
    let tab_bar = solved_rect(&snapshot, UiKey::OverlayTabBar);
    let tab_rects = spec
        .tabs
        .as_ref()
        .map(|tabs| {
            (0..tabs.tabs.len())
                .map(|index| {
                    solved_rect(&snapshot, UiKey::OverlayTab(index))
                        .expect("overlay tree declares every requested tab")
                })
                .collect()
        })
        .unwrap_or_default();
    let header = solved_rect(&snapshot, UiKey::OverlayHeader);
    let rows: Vec<WidgetRect> = snapshot
        .row_list(UiKey::OverlayRows)
        .map(|rows| {
            rows.drawn_range()
                .map(|index| {
                    widget_rect(
                        rows.row_rect(index)
                            .expect("drawn overlay row always has a solved rectangle"),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    let fields = match &spec.body {
        Body::Fields { fields, .. } => (0..fields.len())
            .map(|index| FieldLayout {
                label: solved_rect(&snapshot, UiKey::OverlayFieldLabel(index))
                    .expect("overlay tree declares every field label"),
                input: solved_rect(&snapshot, UiKey::OverlayFieldInput(index))
                    .expect("overlay tree declares every field input"),
            })
            .collect(),
        Body::List { .. } | Body::Message(_) => Vec::new(),
    };
    let message = solved_content_rect(&snapshot, UiKey::OverlayMessage);
    let footer = solved_rect(&snapshot, UiKey::OverlayFooter);
    let scrollbar = list_info.and_then(|(start, visible, total, max_visible)| {
        if total <= max_visible {
            return None;
        }
        let track = solved_rect(&snapshot, UiKey::OverlayRows)?;
        Some(list_scrollbar(
            track,
            ScrollbarState::new(total, visible, start),
            scale_factor,
        ))
    });

    let mut choices = Vec::new();
    if let Some((start, _, _, _)) = list_info {
        for (entry, rect) in display_rows.iter().skip(start).zip(&rows) {
            if let DisplayRow::Row(row, index) = entry {
                if let Accessory::Choices { labels, .. } = &row.accessory {
                    choices.push((*index, choice_rects(*rect, labels.len(), scale_factor)));
                }
            }
        }
    }
    let mut result = OverlayLayout {
        scale_factor,
        snapshot,
        choices,
        panel,
        tab_bar,
        tab_rects,
        header,
        row_height: row_h,
        rows,
        settings_viewport: None,
        settings_records_viewport: None,
        settings_records_scrollbar: None,
        settings_items: Vec::new(),
        settings_positions: Vec::new(),
        window: (window_width, window_height),
        fields,
        message,
        footer,
        scrollbar,
        message_plan,
    };
    if matches!(spec.anchor, Anchor::Settings { .. }) {
        settings_page::layout(spec, &mut result, window_width, window_height, scale_factor);
    }
    result
}

/// Where a point landed within a rendered `OverlaySpec`/`OverlayLayout` —
/// consumed by `hit_test::hit_test_modal`, which builds the exact same spec
/// the renderer draws and calls `layout()` + this function against it (one
/// layout, two consumers, so a click is always tested against the geometry
/// actually painted).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayHit {
    SettingsRecordsScrollbar,
    SettingsAction(crate::messages::SettingsCollectionAction),
    Close,
    Input {
        row: FlatIndex,
        position: crate::editable::Position,
    },
    Scrollbar,
    /// Outside the panel entirely (dismiss on click).
    Outside,
    /// A selectable row (`Body::List` only).
    Row(FlatIndex),
    Choice {
        row: FlatIndex,
        choice: usize,
    },
    /// An available tab (`Unavailable` tabs are unclickable — the click
    /// lands as `Inside` instead, per Visual Language > TabCount states).
    Tab(usize),
    /// Inside the panel but not on a specific row (header, footer, section
    /// header, padding, a `Fields`/`Message` body) — consumed, no action.
    Inside,
}

/// Hit-test a point (physical px) against a laid-out `OverlaySpec`.
pub fn hit_test(spec: &OverlaySpec, layout: &OverlayLayout, x: usize, y: usize) -> OverlayHit {
    if matches!(&spec.anchor, Anchor::Settings {collection: Some(collection), ..} if collection.open_select.is_some())
    {
        return settings_page::hit_test(spec, layout, x, y);
    }
    if layout
        .settings_records_scrollbar
        .as_ref()
        .is_some_and(|bar| bar.needed && bar.hits_track(x as f32, y as f32))
    {
        return OverlayHit::SettingsRecordsScrollbar;
    }
    if layout
        .scrollbar
        .as_ref()
        .is_some_and(|bar| bar.needed && bar.hits_track(x as f32, y as f32))
    {
        return OverlayHit::Scrollbar;
    }
    if matches!(spec.anchor, Anchor::Settings { .. }) {
        return settings_page::hit_test(spec, layout, x, y);
    }
    for (row, choices) in &layout.choices {
        for (choice, rect) in choices.iter().enumerate() {
            if x >= rect.x && x < rect.x + rect.w && y >= rect.y && y < rect.y + rect.h {
                return OverlayHit::Choice { row: *row, choice };
            }
        }
    }
    match layout.snapshot.hit(x as f32, y as f32) {
        Some(UiKey::OverlayTab(index)) => {
            let available = spec
                .tabs
                .as_ref()
                .and_then(|tabs| tabs.tabs.get(index))
                .map(|(_, count)| count.is_available())
                .unwrap_or(false);
            if available {
                OverlayHit::Tab(index)
            } else {
                OverlayHit::Inside
            }
        }
        Some(UiKey::OverlayRows) => {
            let Body::List {
                sections,
                scroll,
                max_visible,
                ..
            } = &spec.body
            else {
                return OverlayHit::Inside;
            };
            let display_rows = flatten_rows(sections);
            let (start, _) = resolve_visible_window(&display_rows, *scroll, *max_visible);
            let Some(slot) = layout
                .snapshot
                .row_list(UiKey::OverlayRows)
                .and_then(|rows| rows.row_at_y(y as f32))
            else {
                return OverlayHit::Inside;
            };
            match display_rows.get(start + slot) {
                Some(DisplayRow::Row(_, flat_index)) => OverlayHit::Row(*flat_index),
                Some(DisplayRow::SectionHeader(_) | DisplayRow::Separator) | None => {
                    OverlayHit::Inside
                }
            }
        }
        Some(
            UiKey::OverlayPanel
            | UiKey::OverlayTabBar
            | UiKey::OverlayHeader
            | UiKey::OverlayFieldLabel(_)
            | UiKey::OverlayFieldInput(_)
            | UiKey::OverlayMessage
            | UiKey::OverlayFooter,
        ) => OverlayHit::Inside,
        Some(
            UiKey::EditorTabBar(_)
            | UiKey::EditorTab(_, _)
            | UiKey::PreviewPane(_)
            | UiKey::PreviewHeader(_)
            | UiKey::PreviewContent(_)
            | UiKey::Dock(_)
            | UiKey::DockHeader(_)
            | UiKey::DockTab(_, _)
            | UiKey::DockPanelAction(_, _)
            | UiKey::PanelContent(_)
            | UiKey::PanelRows(_)
            | UiKey::FloatingPanel(_)
            | UiKey::FloatingPanelHeader(_)
            | UiKey::FloatingPanelAction(_, _)
            | UiKey::FloatingPanelContent(_)
            | UiKey::FloatingPanelFooter(_)
            | UiKey::Sidebar
            | UiKey::EditorArea
            | UiKey::StatusBar,
        )
        | Some(UiKey::TerminalTabs | UiKey::TerminalTabViewport | UiKey::TerminalAction(_))
        | None => OverlayHit::Outside,
    }
}

/// Resolved colors pulled once from `OverlayTheme` per render call.
struct Palette {
    scrollbar: ScrollbarColors,
    panel_bg: u32,
    hairline: u32,
    text_primary: u32,
    text_bright: u32,
    text_dim: u32,
    accent: u32,
    accent_bright: u32,
    match_on_selection: u32,
    selection_wash: u32,
    recessed_wash: u32,
    keycap_bg: u32,
    keycap_border: u32,
    keycap_fg: u32,
    panel_secondary: u32,
    severity_warning: u32,
    severity_error_text: u32,
    severity_warning_text: u32,
}

impl Palette {
    fn from_theme(theme: &crate::theme::Theme) -> Self {
        let scrollbar = ScrollbarColors::from(&theme.scrollbar);
        let theme = &theme.overlay;
        Self {
            scrollbar,
            panel_bg: theme.panel_background.to_argb_u32(),
            hairline: theme.hairline.to_argb_u32(),
            text_primary: theme.text_primary.to_argb_u32(),
            text_bright: theme.text_bright.to_argb_u32(),
            text_dim: theme.text_dim.to_argb_u32(),
            accent: theme.accent.to_argb_u32(),
            accent_bright: theme.accent_bright.to_argb_u32(),
            match_on_selection: theme.match_on_selection.to_argb_u32(),
            selection_wash: theme.selection_wash.to_argb_u32(),
            recessed_wash: theme.recessed_wash.to_argb_u32(),
            keycap_bg: theme.keycap_bg.to_argb_u32(),
            keycap_border: theme.keycap_border.to_argb_u32(),
            keycap_fg: theme.keycap_fg.to_argb_u32(),
            panel_secondary: theme.panel_secondary.to_argb_u32(),
            severity_warning: theme.severity_warning.to_argb_u32(),
            severity_error_text: theme.severity_error_text.to_argb_u32(),
            severity_warning_text: theme.severity_warning_text.to_argb_u32(),
        }
    }
}

/// Dim the backdrop without blending pixels the following opaque panel fill
/// will overwrite. Keep a conservative inset so rounded/antialiased edges
/// still see the dimmed background. Translucent panels need the full backdrop.
/// The caller must paint this panel under the same clip after this call.
fn render_backdrop(
    frame: &mut Frame,
    panel: WidgetRect,
    radius: usize,
    panel_color: u32,
    dim_alpha: u8,
) {
    if dim_alpha == 0 {
        return;
    }
    if panel_color >> 24 != 255 {
        return frame.dim(dim_alpha);
    }

    let (width, height) = (frame.width(), frame.height());
    let x0 = panel.x.saturating_add(radius).min(width);
    let y0 = panel.y.saturating_add(radius).min(height);
    let x1 = panel
        .x
        .saturating_add(panel.w.saturating_sub(radius))
        .min(width);
    let y1 = panel
        .y
        .saturating_add(panel.h.saturating_sub(radius))
        .min(height);
    if x0 >= x1 || y0 >= y1 {
        return frame.dim(dim_alpha);
    }

    // Four disjoint bands leave only the panel's guaranteed opaque interior
    // untouched. The existing rectangle primitive applies the active clip.
    let color = u32::from(dim_alpha) << 24;
    for (x, y, w, h) in [
        (0, 0, width, y0),
        (0, y1, width, height - y1),
        (0, y0, x0, y1 - y0),
        (x1, y0, width - x1, y1 - y0),
    ] {
        frame.blend_rect_px(x, y, w, h, color);
    }
}

/// Render an `Anchor::Centered` `OverlaySpec`: backdrop dim, shadow, panel,
/// header, list rows (sections, match highlighting, accessories,
/// truncation, scrollbar), footer.
#[allow(clippy::too_many_arguments)]
pub fn render(
    frame: &mut Frame,
    painter: &mut TextPainter,
    mask_cache: &mut RoundedRectMaskCache,
    theme: &crate::theme::Theme,
    spec: &OverlaySpec,
    window_width: usize,
    window_height: usize,
    scale_factor: f64,
    cursor_visible: bool,
) {
    render_with_underlay(
        frame,
        painter,
        mask_cache,
        theme,
        spec,
        window_width,
        window_height,
        scale_factor,
        cursor_visible,
        None,
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_with_underlay(
    frame: &mut Frame,
    painter: &mut TextPainter,
    mask_cache: &mut RoundedRectMaskCache,
    theme: &crate::theme::Theme,
    spec: &OverlaySpec,
    window_width: usize,
    window_height: usize,
    scale_factor: f64,
    cursor_visible: bool,
    underlay: Option<&mut Vec<super::frame::SavedRegion>>,
) {
    // Measure through the glyph cache so zone wrapping uses real advances;
    // the borrow ends before painting begins.
    let layout = {
        let mut measure = crate::layout::PainterMeasure::new(painter);
        layout_measured(
            spec,
            window_width,
            window_height,
            scale_factor,
            &mut measure,
        )
    };
    if let Some(underlay) = underlay {
        debug_assert!(matches!(
            spec.anchor,
            Anchor::Cursor { .. } | Anchor::Menu { .. }
        ));
        let pad = Frame::shadow_extent(scale_factor);
        let panel = layout.panel;
        underlay.push(frame.save_region(Rect::new(
            panel.x.saturating_sub(pad) as f32,
            panel.y.saturating_sub(pad) as f32,
            (panel.w + 2 * pad) as f32,
            (panel.h + 2 * pad) as f32,
        )));
    }
    let colors = Palette::from_theme(theme);
    if matches!(spec.anchor, Anchor::Settings { .. }) {
        settings_page::render(
            frame,
            painter,
            mask_cache,
            &colors,
            theme,
            spec,
            &layout,
            scale_factor,
            cursor_visible,
        );
        return;
    }
    let radius = match &spec.anchor {
        Anchor::Centered { .. } | Anchor::Settings { .. } => scaled(dims::RADIUS, scale_factor),
        Anchor::Cursor { .. } | Anchor::Menu { .. } => scaled(dims::RADIUS_CURSOR, scale_factor),
    };

    if let Anchor::Centered { dim_alpha, .. } = &spec.anchor {
        render_backdrop(frame, layout.panel, radius, colors.panel_bg, *dim_alpha);
    }
    frame.draw_shadow_rings(
        layout.panel.x,
        layout.panel.y,
        layout.panel.w,
        layout.panel.h,
        radius,
        scale_factor,
        mask_cache,
    );
    frame.fill_rounded_rect(
        layout.panel.x,
        layout.panel.y,
        layout.panel.w,
        layout.panel.h,
        radius,
        colors.panel_bg,
        mask_cache,
    );
    // 1px light hairline edge — the dark edge the panel reads against comes
    // from the shadow rings above, never from this border (Visual Language:
    // Chrome > Border).
    frame.stroke_rounded_rect(
        layout.panel.x,
        layout.panel.y,
        layout.panel.w,
        layout.panel.h,
        radius,
        colors.hairline,
        mask_cache,
    );

    if let Some(tab_bar) = &spec.tabs {
        render_tab_bar(
            frame,
            painter,
            &colors,
            tab_bar,
            &layout,
            scale_factor,
            radius,
            mask_cache,
        );
    }

    if let Some(header) = &spec.header {
        render_header(
            frame,
            painter,
            &colors,
            header,
            &layout,
            scale_factor,
            cursor_visible,
        );
    }
    match &spec.body {
        Body::List { .. } => render_list(
            frame,
            painter,
            mask_cache,
            &colors,
            spec,
            &layout,
            scale_factor,
        ),
        Body::Fields { fields, focused } => render_fields(
            frame,
            painter,
            &colors,
            fields,
            *focused,
            &layout,
            scale_factor,
        ),
        Body::Message(_) => render_message(frame, painter, &colors, &layout, scale_factor),
    }
    if let (Some(footer_spec), Some(footer_rect)) = (&spec.footer, layout.footer) {
        render_footer(
            frame,
            painter,
            &colors,
            footer_spec,
            footer_rect,
            scale_factor,
            radius,
            colors.recessed_wash,
            mask_cache,
        );
    }
}

/// X position for a caret at char column `col` of `text`, measured from
/// `base_x` — i.e. the width of `text` truncated to `col` chars, not the
/// width of the whole string. `col` beyond `text`'s length clamps to the end
/// (mirrors `str::chars().take(col)` behavior).
fn caret_x_for_column(
    painter: &mut TextPainter,
    base_x: usize,
    text: &str,
    col: usize,
    size: f32,
) -> usize {
    let before: String = text.chars().take(col).collect();
    base_x + painter.measure_sized(&before, size, 0.0) as usize
}

#[allow(clippy::too_many_arguments)]
/// Render the Search Everywhere tab bar: recessed wash background, per-tab
/// label + count suffix, active tab lifted with a 2px accent underline,
/// `Unavailable` tabs dimmed (Visual Language > Regions/TabBar).
fn render_tab_bar(
    frame: &mut Frame,
    painter: &mut TextPainter,
    colors: &Palette,
    tab_bar: &TabBar,
    layout: &OverlayLayout,
    scale_factor: f64,
    radius: usize,
    mask_cache: &mut RoundedRectMaskCache,
) {
    let Some(bar) = layout.tab_bar else { return };
    // The tab bar sits flush against the panel's top edge — a plain
    // `fill_rect_px` would square off the panel's antialiased top corners
    // (Visual Language > Chrome radius).
    frame.fill_rect_top_rounded(
        bar.x,
        bar.y,
        bar.w,
        bar.h,
        radius,
        colors.recessed_wash,
        mask_cache,
    );
    frame.fill_rect_px(
        bar.x,
        bar.y + bar.h.saturating_sub(1),
        bar.w,
        1,
        colors.hairline,
    );

    let size = size_px(SIZE_META, scale_factor);
    let underline_h = scaled(dims::TAB_UNDERLINE_H, scale_factor);
    let pad_x = scaled(dims::TAB_PAD_X, scale_factor);

    for (i, rect) in layout.tab_rects.iter().enumerate() {
        let Some(&(label, count)) = tab_bar.tabs.get(i) else {
            continue;
        };
        let is_active = i == tab_bar.active;
        let text = match count.label() {
            suffix if suffix.is_empty() => label.to_string(),
            suffix => format!("{label}  {suffix}"),
        };
        let color = if !count.is_available() {
            // Unavailable tabs dim further than a merely-inactive one
            // (Visual Language > TabCount states: "Unavailable also dims
            // the label") — same alpha-reduction idiom the scrollbar wash
            // below uses.
            let alpha = (colors.text_dim >> 24) & 0xFF;
            (((alpha * 60 / 100) & 0xFF) << 24) | (colors.text_dim & 0x00FF_FFFF)
        } else if is_active {
            colors.text_primary
        } else {
            colors.text_dim
        };
        let text_h = painter.line_height_for_size(size);
        let text_y = rect.y + (rect.h.saturating_sub(text_h)) / 2;
        painter.draw_sized(frame, rect.x + pad_x, text_y, &text, size, 1.0, color);

        if is_active {
            frame.fill_rect_px(
                rect.x,
                rect.y + rect.h.saturating_sub(underline_h),
                rect.w,
                underline_h,
                colors.accent,
            );
        }
    }
}

fn render_header(
    frame: &mut Frame,
    painter: &mut TextPainter,
    colors: &Palette,
    header: &Header,
    layout: &OverlayLayout,
    scale_factor: f64,
    cursor_visible: bool,
) {
    let size = size_px(SIZE_INPUT, scale_factor);
    let pad_x = scaled(dims::HEADER_PAD_X, scale_factor);
    let Some(r) = layout.header else { return };
    // Editable headers (search, Settings, pickers) share the code font with
    // every other text input. Non-editable headings retain UI typography.
    let mut painter = painter.with_font(if header.caret.is_none() {
        FontRole::Ui
    } else {
        FontRole::Code
    });

    // Bottom hairline separating the header from the list.
    frame.fill_rect_px(r.x, r.y + r.h.saturating_sub(1), r.w, 1, colors.hairline);

    let text_h = painter.line_height_for_size(size);
    let text_y = r.y + (r.h.saturating_sub(text_h)) / 2;
    let mut x = r.x + pad_x;

    if let Some(glyph) = header.glyph {
        let w = painter.draw_sized(
            frame,
            x,
            text_y,
            &glyph.to_string(),
            size,
            0.0,
            colors.text_dim,
        );
        x += w.ceil() as usize + pad_x / 2;
    }

    // How much horizontal room is left for the query text (and its caret)
    // before it would run under the right-aligned `scope` text or off the
    // panel entirely. Everything drawn from here on is clipped to this
    // band too, as a hard backstop — `visible_header_text` should already
    // keep drawing within it, but a long paste/IME composition must never
    // paint outside the rounded panel regardless.
    let scope_w = header
        .scope
        .map(|s| {
            let scope_size = size_px(SIZE_META, scale_factor);
            painter.measure_sized(s, scope_size, 0.0).ceil() as usize + pad_x
        })
        .unwrap_or(0);
    let content_w = (r.x + r.w).saturating_sub(x + scope_w + pad_x / 2);
    frame.push_clip(crate::model::editor_area::Rect {
        x: x as f32,
        y: r.y as f32,
        width: content_w as f32,
        height: r.h as f32,
    });

    let (visible, kept_from) = if header.text.is_empty() {
        painter.draw_sized(
            frame,
            x,
            text_y,
            header.placeholder,
            size,
            0.0,
            colors.text_dim,
        );
        (String::new(), 0)
    } else {
        let (visible, kept_from) =
            visible_header_text(&mut painter, size, header.text, content_w as f32);
        // Selection wash first, so the text paints over it. Columns are in
        // the full text's char space — re-express against the visible
        // string the same way the caret is.
        if let Some((sel_start, sel_end)) = header.selection {
            if sel_end > sel_start {
                let to_visible =
                    |col: usize| col.saturating_sub(kept_from) + usize::from(kept_from > 0);
                let x0 = caret_x_for_column(&mut painter, x, &visible, to_visible(sel_start), size);
                let x1 = caret_x_for_column(&mut painter, x, &visible, to_visible(sel_end), size);
                if x1 > x0 {
                    frame.fill_rect_px(x0, text_y, x1 - x0, text_h, colors.selection_wash);
                }
            }
        }
        painter.draw_sized(frame, x, text_y, &visible, size, 0.0, colors.text_primary);
        (visible, kept_from)
    };

    if let Some(col) = header.caret {
        if cursor_visible {
            // The caret's column is in the *full* text's char space;
            // re-express it against the (possibly head-truncated) visible
            // string so it never lands off-screen.
            let visible_col = col.saturating_sub(kept_from) + usize::from(kept_from > 0);
            let caret_x = caret_x_for_column(&mut painter, x, &visible, visible_col, size);
            let caret_w = scaled(1.5, scale_factor);
            frame.fill_rect_px(caret_x, text_y, caret_w, text_h, colors.accent_bright);
        }
    }

    frame.pop_clip();

    if let Some(scope) = header.scope {
        let scope_size = size_px(SIZE_META, scale_factor);
        let w = painter.measure_sized(scope, scope_size, 0.0).ceil() as usize;
        let scope_x = r.x + r.w.saturating_sub(pad_x + w);
        let scope_y = r.y + (r.h.saturating_sub(painter.line_height_for_size(scope_size))) / 2;
        painter.draw_sized(
            frame,
            scope_x,
            scope_y,
            scope,
            scope_size,
            0.0,
            colors.text_dim,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_list(
    frame: &mut Frame,
    painter: &mut TextPainter,
    mask_cache: &mut RoundedRectMaskCache,
    colors: &Palette,
    spec: &OverlaySpec,
    layout: &OverlayLayout,
    scale_factor: f64,
) {
    let Body::List {
        sections,
        selected,
        scroll,
        max_visible,
    } = &spec.body
    else {
        return;
    };
    let display_rows = flatten_rows(sections);
    let (start, _visible) = resolve_visible_window(&display_rows, *scroll, *max_visible);

    let is_cursor = matches!(spec.anchor, Anchor::Cursor { .. } | Anchor::Menu { .. });
    let keycap_scale = keycap_scale(spec, scale_factor);
    let row_size = size_px(SIZE_ROW, scale_factor);
    let meta_size = size_px(SIZE_META, scale_factor);
    let inset = scaled(
        if is_cursor {
            dims::ROW_INSET_CURSOR
        } else {
            dims::ROW_INSET
        },
        scale_factor,
    );
    let row_radius = scaled(
        if is_cursor {
            dims::ROW_RADIUS_CURSOR
        } else {
            dims::ROW_RADIUS
        },
        scale_factor,
    );
    let icon_w = list_icon_width(sections, scale_factor);
    let text_pad = scaled(dims::ROW_TEXT_PAD_X, scale_factor);

    for (slot, rect) in layout.rows.iter().enumerate() {
        let Some(display_row) = display_rows.get(start + slot) else {
            continue;
        };
        match display_row {
            DisplayRow::SectionHeader(title) => {
                let text_y = rect.y
                    + (rect
                        .h
                        .saturating_sub(painter.line_height_for_size(meta_size)))
                        / 2;
                painter.draw_sized(
                    frame,
                    rect.x + text_pad,
                    text_y,
                    &title.to_uppercase(),
                    meta_size,
                    1.0,
                    colors.text_dim,
                );
            }
            DisplayRow::Separator => {
                let text_pad = scaled(dims::ROW_TEXT_PAD_X, scale_factor);
                let y = rect.y + rect.h / 2;
                frame.fill_rect_px(
                    rect.x + text_pad,
                    y,
                    rect.w.saturating_sub(2 * text_pad),
                    1,
                    colors.hairline,
                );
            }
            DisplayRow::Row(row, flat_index) => {
                let is_selected = *flat_index == *selected;
                if is_selected {
                    frame.fill_rounded_rect(
                        rect.x + inset,
                        rect.y,
                        rect.w.saturating_sub(inset * 2),
                        rect.h,
                        row_radius,
                        colors.selection_wash,
                        mask_cache,
                    );
                } else if spec.hover_row == Some(*flat_index) {
                    // Hover is not selection — 12% wash, no text lift
                    // (Visual Language > Pointer).
                    let hover_wash = (0x1F << 24) | (colors.accent & 0x00FF_FFFF);
                    frame.blend_rect_px(
                        rect.x + inset,
                        rect.y,
                        rect.w.saturating_sub(inset * 2),
                        rect.h,
                        hover_wash,
                    );
                }
                let text_color = if is_selected {
                    colors.text_bright
                } else {
                    colors.text_primary
                };
                let match_color = if is_selected {
                    colors.match_on_selection
                } else {
                    colors.accent_bright
                };

                let mut x = rect.x + inset + text_pad;
                match row.icon {
                    RowIcon::Glyph { ch, color } => {
                        let text_y = rect.y
                            + (rect
                                .h
                                .saturating_sub(painter.line_height_for_size(row_size)))
                                / 2;
                        let mut buf = [0u8; 4];
                        painter.draw_sized(
                            frame,
                            x,
                            text_y,
                            ch.encode_utf8(&mut buf),
                            row_size,
                            0.0,
                            color,
                        );
                    }
                    RowIcon::None => {}
                }
                x += icon_w;

                // Reserve the accessory's measured width so it never truncates.
                let choice_rects = layout
                    .choices
                    .iter()
                    .find(|(id, _)| id == flat_index)
                    .map(|(_, rects)| rects.as_slice())
                    .unwrap_or_default();
                let accessory_w = choice_rects.first().map_or_else(
                    || {
                        if let Accessory::Keycaps(steps) = &row.accessory {
                            keycaps_width(painter, steps, keycap_scale)
                        } else {
                            accessory_width(painter, &row.accessory, meta_size, scale_factor)
                        }
                    },
                    |first| (rect.x + rect.w).saturating_sub(inset + text_pad + first.x),
                );
                let label_right = (rect.x + rect.w.saturating_sub(inset + text_pad + accessory_w))
                    .saturating_sub(if accessory_w > 0 { text_pad } else { 0 });
                let available = label_right.saturating_sub(x);
                let text_y = rect.y
                    + (rect
                        .h
                        .saturating_sub(painter.line_height_for_size(row_size)))
                        / 2;

                // Truncation priority: detail truncates first (head-first);
                // only if the label still doesn't fit at full width does it
                // tail-ellipsize. The accessory (above) never truncates.
                let full_label_w = painter.measure_sized(row.label, row_size, 0.0);
                if full_label_w <= available as f32 {
                    draw_label_with_matches(
                        frame,
                        painter,
                        x,
                        text_y,
                        row.label,
                        row_size,
                        row.match_indices,
                        text_color,
                        match_color,
                    );
                    if let Some(detail) = row.detail {
                        let gap = text_pad as f32;
                        let leftover = available as f32 - full_label_w - gap;
                        if leftover > 0.0 {
                            let detail_x = x + full_label_w.round() as usize + text_pad;
                            let detail = painter.truncate_sized(
                                detail,
                                meta_size,
                                leftover,
                                EllipsisSide::Start,
                            );
                            painter.draw_sized(
                                frame,
                                detail_x,
                                text_y,
                                &detail,
                                meta_size,
                                0.0,
                                colors.text_dim,
                            );
                        }
                    }
                } else {
                    let label = painter.truncate_sized(
                        row.label,
                        row_size,
                        available as f32,
                        EllipsisSide::End,
                    );
                    draw_label_with_matches(
                        frame,
                        painter,
                        x,
                        text_y,
                        &label,
                        row_size,
                        row.match_indices,
                        text_color,
                        match_color,
                    );
                }

                if let Accessory::None = row.accessory {
                } else {
                    let acc_x = rect.x + rect.w.saturating_sub(inset + text_pad + accessory_w);
                    let acc_y = rect.y
                        + (rect
                            .h
                            .saturating_sub(painter.line_height_for_size(meta_size)))
                            / 2;
                    match &row.accessory {
                        Accessory::Choices { labels, active, .. } => {
                            for (index, (label, chip)) in
                                labels.iter().zip(choice_rects).enumerate()
                            {
                                if chip.w == 0 || chip.h == 0 {
                                    continue;
                                }
                                let selected = *active == Some(index);
                                frame.fill_rounded_rect(
                                    chip.x,
                                    chip.y,
                                    chip.w,
                                    chip.h,
                                    scaled(4.0, scale_factor),
                                    if selected {
                                        colors.accent
                                    } else {
                                        colors.keycap_border
                                    },
                                    mask_cache,
                                );
                                if !selected && chip.w > 2 && chip.h > 2 {
                                    frame.fill_rounded_rect(
                                        chip.x + 1,
                                        chip.y + 1,
                                        chip.w - 2,
                                        chip.h - 2,
                                        scaled(4.0, scale_factor).saturating_sub(1),
                                        colors.keycap_bg,
                                        mask_cache,
                                    );
                                }
                                let pad = scaled(4.0, scale_factor).min(chip.w / 2);
                                let label = painter.truncate_sized(
                                    label,
                                    meta_size,
                                    chip.w.saturating_sub(pad * 2) as f32,
                                    EllipsisSide::End,
                                );
                                if painter.measure_sized(&label, meta_size, 0.0)
                                    <= chip.w.saturating_sub(pad * 2) as f32
                                    && painter.line_height_for_size(meta_size) <= chip.h
                                {
                                    painter.draw_sized(
                                        frame,
                                        chip.x + pad,
                                        chip.y
                                            + (chip.h - painter.line_height_for_size(meta_size))
                                                / 2,
                                        &label,
                                        meta_size,
                                        0.0,
                                        if selected {
                                            colors.text_bright
                                        } else {
                                            colors.keycap_fg
                                        },
                                    );
                                }
                            }
                        }
                        Accessory::SettingInput { .. } => {}
                        Accessory::DimText(text) | Accessory::SettingValue { text, .. } => {
                            painter.draw_sized(
                                frame,
                                acc_x,
                                acc_y,
                                text,
                                meta_size,
                                0.0,
                                colors.text_dim,
                            );
                        }
                        Accessory::Check => {
                            painter.draw_sized(
                                frame,
                                acc_x,
                                acc_y,
                                "\u{2713}",
                                meta_size,
                                0.0,
                                colors.accent_bright,
                            );
                        }
                        Accessory::Keycaps(steps) => {
                            let chip_h = super::frame::keycap_height(painter, keycap_scale);
                            let chip_y = rect.y + (rect.h.saturating_sub(chip_h)) / 2;
                            let chip_gap = scaled(dims::CHIP_GAP, keycap_scale);
                            let step_gap = scaled(dims::CHIP_STEP_GAP, keycap_scale);
                            let mut cx = acc_x;
                            for (i, step) in steps.iter().enumerate() {
                                if i > 0 {
                                    cx += step_gap;
                                }
                                for (j, chip) in step.iter().enumerate() {
                                    if j > 0 {
                                        cx += chip_gap;
                                    }
                                    let w = super::frame::draw_keycap(
                                        frame,
                                        painter,
                                        mask_cache,
                                        cx,
                                        chip_y,
                                        &chip.label,
                                        colors.keycap_bg,
                                        colors.keycap_border,
                                        colors.keycap_fg,
                                        keycap_scale,
                                    );
                                    cx += w;
                                }
                            }
                        }
                        Accessory::Swatches {
                            colors: dots,
                            active,
                        } => {
                            let d = scaled(dims::SWATCH_D, scale_factor);
                            let gap = scaled(dims::SWATCH_GAP, scale_factor);
                            let dot_y = rect.y + (rect.h.saturating_sub(d)) / 2;
                            let mut cx = acc_x;
                            for &dot in *dots {
                                // Hairline ring first, swatch inset 1px on
                                // top — keeps a swatch that matches the
                                // panel background visible.
                                frame.fill_rounded_rect(
                                    cx,
                                    dot_y,
                                    d,
                                    d,
                                    d / 2,
                                    colors.hairline,
                                    mask_cache,
                                );
                                if d > 2 {
                                    frame.fill_rounded_rect(
                                        cx + 1,
                                        dot_y + 1,
                                        d - 2,
                                        d - 2,
                                        (d - 2) / 2,
                                        dot,
                                        mask_cache,
                                    );
                                }
                                cx += d + gap;
                            }
                            if *active {
                                let check_x =
                                    cx - gap + scaled(dims::SWATCH_CHECK_GAP, scale_factor);
                                painter.draw_sized(
                                    frame,
                                    check_x,
                                    acc_y,
                                    "\u{2713}",
                                    meta_size,
                                    0.0,
                                    colors.accent_bright,
                                );
                            }
                        }
                        Accessory::None => {}
                    }
                }
            }
        }
    }

    render_list_scrollbar(frame, layout, colors);
}

/// Overlay surfaces share the editor scrollbar's width, geometry and paint primitive.
fn list_scrollbar(body: WidgetRect, state: ScrollbarState, scale: f64) -> ScrollbarGeometry {
    let width = scaled(SCROLLBAR_WIDTH_LOGICAL as f32, scale).min(body.w);
    ScrollbarGeometry::vertical(
        Rect::new(
            (body.x + body.w - width) as f32,
            body.y as f32,
            width as f32,
            body.h as f32,
        ),
        &state,
    )
}

fn render_list_scrollbar(frame: &mut Frame, layout: &OverlayLayout, colors: &Palette) {
    if let Some(bar) = &layout.scrollbar {
        render_scrollbar(frame, bar, false, &colors.scrollbar);
    }
}

/// Equal-width chips shrink within the accessory budget on narrow windows.
/// Labels may truncate, but every choice keeps its own exact hit target.
fn choice_rects(row: WidgetRect, count: usize, scale: f64) -> Vec<WidgetRect> {
    if count == 0 {
        return Vec::new();
    }
    let pad = scaled(dims::ROW_INSET + dims::ROW_TEXT_PAD_X, scale).min(row.w / 2);
    let budget = row.w.saturating_sub(pad * 2) * 2 / 3;
    let gap = scaled(dims::CHIP_GAP, scale).min(budget / count);
    let width = scaled(72.0, scale).min(budget.saturating_sub(gap * (count - 1)) / count);
    let height = scaled(22.0, scale).min(row.h);
    let total = width * count + gap * (count - 1);
    let start = row.x + row.w.saturating_sub(pad + total);
    (0..count)
        .map(|i| WidgetRect {
            x: start + i * (width + gap),
            y: row.y + (row.h - height) / 2,
            w: width,
            h: height,
        })
        .collect()
}

fn list_icon_width(sections: &[Section<'_>], scale_factor: f64) -> usize {
    if sections
        .iter()
        .flat_map(|section| section.rows)
        .any(|row| !matches!(row.icon, RowIcon::None))
    {
        scaled(dims::ROW_ICON_W, scale_factor)
    } else {
        0
    }
}

fn keycap_scale(spec: &OverlaySpec, scale_factor: f64) -> f64 {
    scale_factor
        * if matches!(spec.anchor, Anchor::Menu { .. }) {
            0.8
        } else {
            1.0
        }
}

/// Measure the same label, accessory and padding that `render_list` paints.
fn menu_content_width(
    spec: &OverlaySpec,
    scale_factor: f64,
    measure: &mut dyn crate::layout::TextMeasure,
) -> usize {
    let Body::List { sections, .. } = &spec.body else {
        return 0;
    };
    let row_style = crate::layout::TextStyle::sized(size_px(SIZE_ROW, scale_factor));
    let meta_style = crate::layout::TextStyle::sized(size_px(SIZE_META, scale_factor));
    let pad = scaled(dims::ROW_TEXT_PAD_X, scale_factor);
    let edges = 2 * (scaled(dims::ROW_INSET_CURSOR, scale_factor) + pad);
    let icon_w = list_icon_width(sections, scale_factor);
    sections
        .iter()
        .flat_map(|section| section.rows)
        .map(|row| {
            let accessory = match &row.accessory {
                Accessory::Keycaps(steps) => {
                    keycaps_width(measure, steps, keycap_scale(spec, scale_factor))
                }
                Accessory::DimText(text) => measure.width(text, meta_style).ceil() as usize,
                _ => 0, // Context menus only carry shortcut hints.
            };
            edges
                + icon_w
                + measure.width(row.label, row_style).ceil() as usize
                + accessory
                + if accessory > 0 { pad } else { 0 }
        })
        .max()
        .unwrap_or(edges)
}

fn accessory_width(
    painter: &mut TextPainter,
    accessory: &Accessory,
    meta_size: f32,
    scale_factor: f64,
) -> usize {
    match accessory {
        // Choice widths are solved with the row, not independently measured.
        Accessory::Choices { .. } => 0,
        Accessory::None => 0,
        Accessory::SettingInput { .. } => 0,
        Accessory::DimText(text) | Accessory::SettingValue { text, .. } => {
            painter.measure_sized(text, meta_size, 0.0).ceil() as usize
        }
        Accessory::Check => painter.measure_sized("\u{2713}", meta_size, 0.0).ceil() as usize,
        Accessory::Keycaps(steps) => keycaps_width(painter, steps, scale_factor),
        Accessory::Swatches { colors, active } => {
            let d = scaled(dims::SWATCH_D, scale_factor);
            let gap = scaled(dims::SWATCH_GAP, scale_factor);
            let mut w = colors.len() * d + colors.len().saturating_sub(1) * gap;
            if *active {
                w += scaled(dims::SWATCH_CHECK_GAP, scale_factor)
                    + painter.measure_sized("\u{2713}", meta_size, 0.0).ceil() as usize;
            }
            w
        }
    }
}

/// Total width of a row of keycap chips: chip widths plus the intra-step and
/// inter-step gaps (Visual Language > Keycaps).
fn keycaps_width(
    measure: &mut dyn crate::layout::TextMeasure,
    steps: &[Vec<Chip>],
    scale_factor: f64,
) -> usize {
    let chip_gap = scaled(dims::CHIP_GAP, scale_factor);
    let step_gap = scaled(dims::CHIP_STEP_GAP, scale_factor);
    let mut w = 0;
    for (i, step) in steps.iter().enumerate() {
        if i > 0 {
            w += step_gap;
        }
        for (j, chip) in step.iter().enumerate() {
            if j > 0 {
                w += chip_gap;
            }
            w += super::frame::keycap_width(measure, &chip.label, scale_factor);
        }
    }
    w
}

/// Draw `label` with matched-character runs (from `match_indices`,
/// coalesced) painted in `match_color`, everything else in `base_color`.
#[allow(clippy::too_many_arguments)]
fn draw_label_with_matches(
    frame: &mut Frame,
    painter: &mut TextPainter,
    x: usize,
    y: usize,
    label: &str,
    size: f32,
    match_indices: &[u32],
    base_color: u32,
    match_color: u32,
) {
    if match_indices.is_empty() {
        painter.draw_sized(frame, x, y, label, size, 0.0, base_color);
        return;
    }
    let runs = coalesce_match_indices(match_indices);
    let mut current_x = x as f32;
    let mut buf = [0u8; 4];
    for (i, ch) in label.chars().enumerate() {
        let i = i as u32;
        let matched = runs.iter().any(|(s, e)| i >= *s && i < *e);
        let color = if matched { match_color } else { base_color };
        let w = painter.draw_sized(
            frame,
            current_x.round() as usize,
            y,
            ch.encode_utf8(&mut buf),
            size,
            0.0,
            color,
        );
        current_x += w;
    }
}

#[allow(clippy::too_many_arguments)]
fn render_footer(
    frame: &mut Frame,
    painter: &mut TextPainter,
    colors: &Palette,
    footer: &Footer,
    rect: WidgetRect,
    scale_factor: f64,
    radius: usize,
    background: u32,
    mask_cache: &mut RoundedRectMaskCache,
) {
    frame.fill_rect_px(rect.x, rect.y, rect.w, 1, colors.hairline);
    // The footer sits flush against the panel's bottom edge — see
    // `render_tab_bar`'s matching top-corner note.
    frame.fill_rect_bottom_rounded(
        rect.x,
        rect.y + 1,
        rect.w,
        rect.h.saturating_sub(1),
        radius,
        background,
        mask_cache,
    );

    let size = size_px(SIZE_META, scale_factor);
    let pad_x = scaled(dims::HEADER_PAD_X, scale_factor);
    let text_y = rect.y + (rect.h.saturating_sub(painter.line_height_for_size(size))) / 2;
    let room = rect.w.saturating_sub(pad_x * 2);
    let leading = fit_with_ellipsis(painter, footer.leading, size, room);
    let leading_w = painter.measure_sized(&leading, size, 0.0).ceil() as usize;
    if leading_w > room {
        return;
    }

    painter.draw_sized(
        frame,
        rect.x + pad_x,
        text_y,
        &leading,
        size,
        0.0,
        colors.text_dim,
    );

    let trailing_w = painter.measure_sized(footer.trailing, size, 0.0).ceil() as usize;
    // Secondary hints yield to navigation hints on narrow windows.
    if leading_w + scaled(8.0, scale_factor) + trailing_w > room {
        return;
    }
    let trailing_x = rect.x + rect.w.saturating_sub(pad_x + trailing_w);
    painter.draw_sized(
        frame,
        trailing_x,
        text_y,
        footer.trailing,
        size,
        0.0,
        colors.text_dim,
    );
}

/// `text`, or its longest prefix plus "…" that measures within `room`.
fn fit_with_ellipsis(painter: &mut TextPainter, text: &str, size: f32, room: usize) -> String {
    if painter.measure_sized(text, size, 0.0).ceil() as usize <= room {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    for keep in (1..chars.len()).rev() {
        let candidate: String = chars[..keep].iter().collect::<String>() + "\u{2026}";
        if painter.measure_sized(&candidate, size, 0.0).ceil() as usize <= room {
            return candidate;
        }
    }
    "\u{2026}".to_owned()
}

/// Draw the field labels for a `Body::Fields` context (Go to Line,
/// Find/Replace). Field content (text, selection, caret) is painted by the
/// caller via `TextFieldRenderer` into `layout.fields[i].input` — this only
/// draws the label above it, bright when focused, dim otherwise.
fn render_fields(
    frame: &mut Frame,
    painter: &mut TextPainter,
    colors: &Palette,
    fields: &[Field],
    focused: usize,
    layout: &OverlayLayout,
    scale_factor: f64,
) {
    let size = size_px(SIZE_INPUT, scale_factor);
    for (i, field) in fields.iter().enumerate() {
        let Some(field_layout) = layout.fields.get(i) else {
            continue;
        };
        let color = if i == focused {
            colors.text_bright
        } else {
            colors.text_dim
        };
        let r = field_layout.label;
        let text_y = r.y + (r.h.saturating_sub(painter.line_height_for_size(size))) / 2;
        painter.draw_sized(frame, r.x, text_y, field.label, size, 0.0, color);
        if let Some(trailing) = field.trailing {
            let meta = size_px(SIZE_META, scale_factor);
            let meta_y = r.y + (r.h.saturating_sub(painter.line_height_for_size(meta))) / 2;
            // Never run into the label: shorten with an ellipsis to the
            // room left of it.
            let label_w = painter.measure_sized(field.label, size, 0.0).ceil() as usize;
            let room =
                r.w.saturating_sub(label_w + scaled(dims::HEADER_PAD_X, scale_factor));
            let text = fit_with_ellipsis(painter, trailing, meta, room);
            let w = painter.measure_sized(&text, meta, 0.0).ceil() as usize;
            let color = if field.trailing_is_error {
                colors.severity_error_text
            } else {
                colors.text_dim
            };
            let x = r.x + r.w.saturating_sub(w);
            painter.draw_sized(frame, x, meta_y, &text, meta, 0.0, color);
        }
    }
}

/// Cap on wrapped message lines; a longer message ends with an ellipsis line.
const MAX_MESSAGE_LINES: usize = 14;

/// `(lines, truncated, height)` for a wrapped `Body::Message`.
pub(crate) type MessagePlan = (Vec<String>, bool, usize);

fn plan_message(
    text: &str,
    panel_w: usize,
    scale_factor: f64,
    measure: &mut dyn crate::layout::TextMeasure,
) -> MessagePlan {
    let pad_x = scaled(dims::HEADER_PAD_X, scale_factor);
    let line_h = scaled(dims::ZONE_LINE_H, scale_factor);
    let content_w = panel_w.saturating_sub(2 * pad_x) as f32;
    // Minimum useful wrap width — the historical 8-cell floor.
    let min_wrap_w = size_px(8.0 * dims::ZONE_CELL_W, scale_factor);
    let style = crate::layout::TextStyle::sized(size_px(SIZE_INPUT, scale_factor));
    let mut lines: Vec<String> =
        crate::layout::text::wrap_to_width(text, style, content_w.max(min_wrap_w), measure)
            .into_iter()
            .map(|line| text[line.range].to_owned())
            .collect();
    let truncated = lines.len() > MAX_MESSAGE_LINES;
    lines.truncate(MAX_MESSAGE_LINES);
    let height = (lines.len() + usize::from(truncated)).max(1) * line_h;
    (lines, truncated, height)
}

/// Render a `Body::Message` context from the plan measured in
/// `layout_measured`: one line is centered in its rect, more are stacked.
fn render_message(
    frame: &mut Frame,
    painter: &mut TextPainter,
    colors: &Palette,
    layout: &OverlayLayout,
    scale_factor: f64,
) {
    let (Some((lines, truncated, _)), Some(rect)) = (layout.message_plan.as_ref(), layout.message)
    else {
        return;
    };
    // Hard backstop: nothing may paint outside the panel.
    frame.set_clip(crate::model::editor_area::Rect {
        x: layout.panel.x as f32,
        y: layout.panel.y as f32,
        width: layout.panel.w as f32,
        height: layout.panel.h as f32,
    });
    let size = size_px(SIZE_INPUT, scale_factor);
    let line_h = scaled(dims::ZONE_LINE_H, scale_factor);
    let glyph_h = painter.line_height_for_size(size);
    let inset = line_h.saturating_sub(glyph_h) / 2;
    if let ([line], false) = (lines.as_slice(), *truncated) {
        let text_w = painter.measure_sized(line, size, 0.0).ceil() as usize;
        let x = rect.x + rect.w.saturating_sub(text_w) / 2;
        let y = rect.y + rect.h.saturating_sub(glyph_h) / 2;
        painter.draw_sized(frame, x, y + inset, line, size, 0.0, colors.text_primary);
    } else {
        for (index, line) in lines.iter().enumerate() {
            let y = rect.y + index * line_h + inset;
            painter.draw_sized(frame, rect.x, y, line, size, 0.0, colors.text_primary);
        }
        if *truncated {
            let y = rect.y + lines.len() * line_h;
            painter.draw_sized(frame, rect.x, y, "\u{2026}", size, 0.0, colors.text_primary);
        }
    }
    frame.clear_clip();
}

#[cfg(test)]
mod tests {
    use super::*;
    use fontdue::Font;

    #[test]
    fn backdrop_culling_preserves_opaque_and_translucent_panel_compositing() {
        let panel = WidgetRect {
            x: 4,
            y: 3,
            w: 24,
            h: 18,
        };
        for (color, clip) in [
            (0xFF345678, None),
            (0x80345678, None),
            (0xFF345678, Some(Rect::new(2.0, 4.0, 17.0, 14.0))),
        ] {
            let initial: Vec<u32> = (0..32 * 24u32)
                .map(|i| i.wrapping_mul(0x01234567))
                .collect();
            let mut actual = initial.clone();
            let mut expected = initial;
            for (buffer, optimized) in [(&mut actual, true), (&mut expected, false)] {
                let mut frame = Frame::new(buffer, 32, 24);
                let mut masks = RoundedRectMaskCache::new();
                if let Some(clip) = clip {
                    frame.push_clip(Rect::new(1.0, 1.0, 30.0, 22.0));
                    frame.push_clip(clip);
                }
                if optimized {
                    render_backdrop(&mut frame, panel, 3, color, 130);
                } else {
                    frame.dim(130);
                }
                frame.draw_shadow_rings(panel.x, panel.y, panel.w, panel.h, 3, 1.0, &mut masks);
                frame.fill_rounded_rect(panel.x, panel.y, panel.w, panel.h, 3, color, &mut masks);
            }
            assert_eq!(actual, expected, "color={color:08x}, clip={clip:?}");
        }
    }

    fn test_painter<'a>(
        font: &'a Font,
        glyph_cache: &'a mut super::super::GlyphCache,
    ) -> TextPainter<'a> {
        TextPainter::new(font, glyph_cache, 14.0, 11.0, 8.0, 18)
    }

    /// Regression: the tab bar and footer used to `fill_rect_px` a plain
    /// square band flush against the panel's rounded top/bottom edges,
    /// overwriting the antialiased corners `fill_rounded_rect` left
    /// transparent (Visual Language > Chrome radius 10). With tabs+footer
    /// present, the four panel corners must read the same as with neither.
    #[test]
    fn tab_bar_and_footer_do_not_square_the_panel_corners() {
        let font = Font::from_bytes(
            include_bytes!("../../assets/JetBrainsMono.ttf") as &[u8],
            fontdue::FontSettings::default(),
        )
        .expect("test font should load");
        let mut glyph_cache = super::super::GlyphCache::default();
        let theme = OverlayTheme::default_dark();

        let mut render_corners = |tabs: bool, footer: bool| -> [u32; 4] {
            let (w, h) = (1200usize, 800usize);
            let mut buffer = vec![0u32; w * h];
            let mut frame = Frame::new(&mut buffer, w, h);
            let mut painter = test_painter(&font, &mut glyph_cache);
            let mut mask_cache = RoundedRectMaskCache::new();

            let tab_list = [("All", TabCount::Hidden)];
            let sections = [Section {
                title: None,
                rows: &[],
            }];
            let spec = OverlaySpec {
                anchor: Anchor::Centered {
                    width: WidthRule {
                        pct: 0.5,
                        min: 480.0,
                        max: 640.0,
                    },
                    dim_alpha: 0x66,
                },
                tabs: tabs.then_some(TabBar {
                    tabs: &tab_list,
                    active: 0,
                }),
                header: Some(Header {
                    glyph: None,
                    text: "",
                    placeholder: "",
                    caret: Some(0),
                    selection: None,
                    scope: None,
                }),
                body: Body::List {
                    sections: &sections,
                    selected: FlatIndex(0),
                    scroll: 0,
                    max_visible: 8,
                },
                footer: footer.then_some(Footer {
                    leading: "",
                    trailing: "",
                }),
                hover_row: None,
            };

            render(
                &mut frame,
                &mut painter,
                &mut mask_cache,
                &crate::theme::Theme {
                    overlay: theme.clone(),
                    ..Default::default()
                },
                &spec,
                w,
                h,
                1.0,
                true,
            );

            let l = layout(&spec, w, h, 1.0);
            [
                frame.get_pixel(l.panel.x, l.panel.y),
                frame.get_pixel(l.panel.x + l.panel.w - 1, l.panel.y),
                frame.get_pixel(l.panel.x, l.panel.y + l.panel.h - 1),
                frame.get_pixel(l.panel.x + l.panel.w - 1, l.panel.y + l.panel.h - 1),
            ]
        };

        let without_chrome = render_corners(false, false);
        let with_chrome = render_corners(true, true);

        assert_eq!(
            with_chrome, without_chrome,
            "tab bar/footer must not paint over the panel's rounded corners"
        );
    }

    #[test]
    fn viewport_clamps_selection_without_scroll() {
        let viewport = SelectableListViewport::compute(3, 10, 8);
        assert_eq!(viewport.selected_index, 2);
        assert_eq!(viewport.scroll_offset, 0);
        assert_eq!(viewport.visible_count, 3);
        assert_eq!(viewport.items_after, 0);
    }

    #[test]
    fn viewport_scrolls_to_keep_selection_visible() {
        let viewport = SelectableListViewport::compute(15, 12, 8);
        assert_eq!(viewport.selected_index, 12);
        assert_eq!(viewport.scroll_offset, 5);
        assert_eq!(viewport.visible_count, 8);
        assert_eq!(viewport.items_after, 2);
    }

    /// M12 regression: moving the selection down one row at a time should
    /// only nudge the scroll offset by exactly one row at a time, once the
    /// selection actually leaves the visible window — never jump/pin
    /// unconditionally.
    #[test]
    fn compute_from_scrolls_down_minimally_one_row_at_a_time() {
        let total = 20;
        let max_visible = 8;
        let mut offset = 0usize;
        let mut changes = 0;

        for selected in 0..total {
            let viewport =
                SelectableListViewport::compute_from(total, selected, max_visible, offset);
            if viewport.scroll_offset != offset {
                changes += 1;
                assert_eq!(
                    viewport.scroll_offset,
                    offset + 1,
                    "scroll offset should move by exactly one row when the selection \
                     leaves the window from below"
                );
            }
            offset = viewport.scroll_offset;
        }

        // Once selection reaches the last item, the window should be pinned
        // just enough to show it (20 - 8 = 12), and it should only have
        // scrolled once per row past the initial page.
        assert_eq!(offset, total - max_visible);
        assert_eq!(changes, total - max_visible);
    }

    /// M12 regression: after scrolling down to the bottom, moving the
    /// selection back up should also only move the window by the minimum
    /// amount needed — and once it settles back within a stable window,
    /// further moves within that window must not change scroll_offset at all.
    #[test]
    fn compute_from_scrolls_up_minimally_and_holds_steady_within_window() {
        let total = 20;
        let max_visible = 8;

        // Start from the bottom-pinned window (as if the user had scrolled
        // all the way down previously).
        let bottom = SelectableListViewport::compute_from(total, total - 1, max_visible, 0);
        assert_eq!(bottom.scroll_offset, 12);

        // Move the selection up one row at a time and ensure the offset only
        // decreases by exactly one row at a time, right when selection
        // leaves the window from above.
        let mut offset = bottom.scroll_offset;
        let mut changes = 0;
        for selected in (0..total).rev() {
            let viewport =
                SelectableListViewport::compute_from(total, selected, max_visible, offset);
            if viewport.scroll_offset != offset {
                changes += 1;
                assert_eq!(
                    viewport.scroll_offset,
                    offset - 1,
                    "scroll offset should move by exactly one row when the selection \
                     leaves the window from above"
                );
            }
            offset = viewport.scroll_offset;
        }
        assert_eq!(offset, 0);
        assert_eq!(changes, total - max_visible);

        // Within a stable window, moving selection but staying inside the
        // visible range must not touch scroll_offset at all.
        let steady = SelectableListViewport::compute_from(total, 12, max_visible, 10);
        assert_eq!(steady.scroll_offset, 10, "selection stays within window");
    }

    /// M12 regression: this is the exact bug scenario. After the window has
    /// scrolled down to the bottom, jumping the selection directly to a row
    /// far above the window must scroll up by only the minimum amount needed
    /// (so the selection lands at the top edge of the window), not reset the
    /// window all the way back to the start the way the old
    /// "recompute from scratch and pin to an edge" logic did.
    #[test]
    fn compute_from_jump_above_window_scrolls_minimally_not_to_start() {
        let total = 20;
        let max_visible = 8;

        // Window pinned at the bottom: [12, 20).
        let previous_offset = 12;

        // Jump the selection up to row 5, which is above the window but far
        // from the very top of the list.
        let viewport = SelectableListViewport::compute_from(total, 5, max_visible, previous_offset);

        // Minimal reveal: offset should move to exactly the selected row so
        // that it sits at the top edge of the new window, not jump to 0.
        assert_eq!(viewport.scroll_offset, 5);
        assert_ne!(
            viewport.scroll_offset, 0,
            "must not unconditionally pin to the start of the list"
        );
    }

    #[test]
    fn flat_index_wraps_in_both_directions() {
        assert_eq!(FlatIndex(0).prev(3), FlatIndex(2));
        assert_eq!(FlatIndex(2).next(3), FlatIndex(0));
        assert_eq!(FlatIndex(1).next(3), FlatIndex(2));
        assert_eq!(FlatIndex(1).prev(3), FlatIndex(0));
    }

    #[test]
    fn flat_index_navigation_ignores_section_headers() {
        // Headers aren't part of the FlatIndex space at all, so "skip
        // headers" falls out of flattening rather than needing special
        // Up/Down handling.
        let rows_a = [Row {
            icon: RowIcon::None,
            label: "a",
            match_indices: &[],
            detail: None,
            accessory: Accessory::None,
        }];
        let rows_b = [Row {
            icon: RowIcon::None,
            label: "b",
            match_indices: &[],
            detail: None,
            accessory: Accessory::None,
        }];
        let sections = [
            Section {
                title: Some("Group A"),
                rows: &rows_a,
            },
            Section {
                title: Some("Group B"),
                rows: &rows_b,
            },
        ];
        let display = flatten_rows(&sections);
        // 2 headers + 2 rows = 4 display entries, but only 2 selectable.
        assert_eq!(display.len(), 4);
        let total_selectable: usize = sections.iter().map(|s| s.rows.len()).sum();
        assert_eq!(total_selectable, 2);
        assert_eq!(FlatIndex(0).next(total_selectable), FlatIndex(1));
        assert_eq!(FlatIndex(1).next(total_selectable), FlatIndex(0));
    }

    #[test]
    fn untitled_non_first_sections_flatten_to_separator_rows() {
        let row = |label| Row {
            icon: RowIcon::None,
            label,
            match_indices: &[],
            detail: None,
            accessory: Accessory::None,
        };
        let rows_a = [row("a")];
        let rows_b = [row("b")];
        let sections = [
            Section {
                title: None,
                rows: &rows_a,
            },
            Section {
                title: None,
                rows: &rows_b,
            },
        ];
        let display = flatten_rows(&sections);
        // First untitled section emits no boundary; the second emits a
        // Separator slot — context-menu separators must occupy a display
        // row or they render no gap at all.
        assert_eq!(display.len(), 3);
        assert!(matches!(display[0], DisplayRow::Row(_, FlatIndex(0))));
        assert!(matches!(display[1], DisplayRow::Separator));
        assert!(matches!(display[2], DisplayRow::Row(_, FlatIndex(1))));
    }

    #[test]
    fn coalesce_merges_consecutive_indices_into_runs() {
        assert_eq!(
            coalesce_match_indices(&[0, 1, 2, 5, 6, 9]),
            vec![(0, 3), (5, 7), (9, 10)]
        );
        assert_eq!(coalesce_match_indices(&[]), vec![]);
        assert_eq!(coalesce_match_indices(&[4]), vec![(4, 5)]);
    }

    fn test_painter_and_frame() -> (fontdue::Font, super::super::GlyphCache) {
        let font = fontdue::Font::from_bytes(
            include_bytes!("../../assets/JetBrainsMono.ttf") as &[u8],
            fontdue::FontSettings::default(),
        )
        .expect("test font should load");
        (font, super::super::GlyphCache::default())
    }

    #[test]
    fn swatches_accessory_width_counts_dots_gaps_and_check() {
        let (font, mut cache) = test_painter_and_frame();
        let mut painter = TextPainter::new(&font, &mut cache, 13.0, 10.0, 8.0, 16);
        let dots = [0xFF112233u32, 0xFF445566, 0xFF778899, 0xFFAABBCC];

        let plain = accessory_width(
            &mut painter,
            &Accessory::Swatches {
                colors: &dots,
                active: false,
            },
            SIZE_META,
            1.0,
        );
        // 4 dots of 7px + 3 gaps of 3px at 1x.
        assert_eq!(plain, 4 * 7 + 3 * 3);

        let with_check = accessory_width(
            &mut painter,
            &Accessory::Swatches {
                colors: &dots,
                active: true,
            },
            SIZE_META,
            1.0,
        );
        let check_w = painter.measure_sized("\u{2713}", SIZE_META, 0.0).ceil() as usize;
        assert_eq!(with_check, plain + 6 + check_w);
    }

    #[test]
    fn truncate_tail_keeps_short_text_unchanged() {
        let (font, mut cache) = test_painter_and_frame();
        let mut painter = TextPainter::new(&font, &mut cache, 13.0, 10.0, 8.0, 16);
        let out = painter.truncate_sized("short", 13.0, 1000.0, EllipsisSide::End);
        assert_eq!(out, "short");
        assert!(matches!(out, std::borrow::Cow::Borrowed(_)));
    }

    #[test]
    fn truncate_tail_ellipsizes_multibyte_text_on_char_boundaries() {
        let (font, mut cache) = test_painter_and_frame();
        let mut painter = TextPainter::new(&font, &mut cache, 13.0, 10.0, 8.0, 16);
        let text = "日本語テキストとても長い文字列です";
        let out = painter.truncate_sized(text, 13.0, 40.0, EllipsisSide::End);
        assert!(out.ends_with('\u{2026}'));
        assert!(out.chars().count() < text.chars().count());
        assert!(painter.measure_sized(&out, 13.0, 0.0) <= 40.0);
        assert_eq!(
            painter.truncate_sized(text, 13.0, 0.0, EllipsisSide::End),
            ""
        );
    }

    #[test]
    fn truncate_head_prepends_ellipsis_and_keeps_tail() {
        let (font, mut cache) = test_painter_and_frame();
        let mut painter = TextPainter::new(&font, &mut cache, 13.0, 10.0, 8.0, 16);
        let out = painter.truncate_sized("src/view/geometry.rs", 13.0, 60.0, EllipsisSide::Start);
        assert!(out.starts_with('\u{2026}'));
        assert!(out.ends_with(".rs"));
        assert!(painter.measure_sized(&out, 13.0, 0.0) <= 60.0);
        for side in [EllipsisSide::Start, EllipsisSide::End] {
            let ellipsis = painter.measure_sized("…", 13.0, 0.0);
            assert_eq!(
                painter.truncate_sized("日本語.rs", 13.0, ellipsis - 1.0, side),
                ""
            );
        }
    }

    #[test]
    fn layout_panel_width_clamps_between_min_and_max() {
        let sections: [Section; 0] = [];
        let spec = OverlaySpec {
            tabs: None,
            anchor: Anchor::Centered {
                width: WidthRule {
                    pct: 0.5,
                    min: 300.0,
                    max: 500.0,
                },
                dim_alpha: 0x66,
            },
            header: Some(Header {
                glyph: None,
                text: "",
                placeholder: "",
                caret: Some(0),
                selection: None,
                scope: None,
            }),
            body: Body::List {
                sections: &sections,
                selected: FlatIndex(0),
                scroll: 0,
                max_visible: 8,
            },
            footer: None,
            hover_row: None,
        };
        let l = layout(&spec, 500, 800, 1.0);
        assert_eq!(l.panel.w, 300, "must clamp up to the logical-px minimum");

        let l2 = layout(&spec, 4000, 800, 1.0);
        assert_eq!(l2.panel.w, 500, "must clamp down to the logical-px maximum");
    }

    #[test]
    fn layout_panel_y_scales_with_scale_factor() {
        // dims::Y (64 logical px) must scale to physical px like every other
        // chrome constant — on a tall-enough window this is the value that
        // wins the `.min(window_height / 4)` clamp.
        let sections: [Section; 0] = [];
        let spec = OverlaySpec {
            tabs: None,
            anchor: Anchor::Centered {
                width: WidthRule {
                    pct: 0.5,
                    min: 300.0,
                    max: 500.0,
                },
                dim_alpha: 0x66,
            },
            header: Some(Header {
                glyph: None,
                text: "",
                placeholder: "",
                caret: Some(0),
                selection: None,
                scope: None,
            }),
            body: Body::List {
                sections: &sections,
                selected: FlatIndex(0),
                scroll: 0,
                max_visible: 8,
            },
            footer: None,
            hover_row: None,
        };
        let l = layout(&spec, 2000, 4000, 2.0);
        assert_eq!(
            l.panel.y, 128,
            "64 logical px * 2.0 scale = 128 physical px"
        );
    }

    #[test]
    fn layout_scrollbar_only_appears_past_max_visible() {
        let rows: Vec<Row> = (0..20)
            .map(|_| Row {
                icon: RowIcon::None,
                label: "row",
                match_indices: &[],
                detail: None,
                accessory: Accessory::None,
            })
            .collect();
        let sections = [Section {
            title: None,
            rows: &rows,
        }];
        let spec = OverlaySpec {
            tabs: None,
            anchor: Anchor::Centered {
                width: WidthRule {
                    pct: 0.5,
                    min: 300.0,
                    max: 500.0,
                },
                dim_alpha: 0x66,
            },
            header: Some(Header {
                glyph: None,
                text: "",
                placeholder: "",
                caret: Some(0),
                selection: None,
                scope: None,
            }),
            body: Body::List {
                sections: &sections,
                selected: FlatIndex(0),
                scroll: 0,
                max_visible: 10,
            },
            footer: None,
            hover_row: None,
        };
        let l = layout(&spec, 1000, 800, 1.0);
        assert!(l.scrollbar.is_some());
        assert_eq!(l.rows.len(), 10);
    }

    #[test]
    fn resolve_visible_window_reanchors_past_section_headers() {
        // `scroll` is in FlatIndex (row-only) space, e.g. from
        // SelectableListViewport. A titled section ahead of the selected
        // row must not shift the window by one slot per header, or the
        // selected row scrolls off-screen (regression for the bug where
        // `layout()`/`render_list()` applied `scroll` directly as a
        // `display_rows` offset).
        let rows: Vec<Row> = (0..5)
            .map(|_| Row {
                icon: RowIcon::None,
                label: "row",
                match_indices: &[],
                detail: None,
                accessory: Accessory::None,
            })
            .collect();
        let sections = [Section {
            title: Some("Group"),
            rows: &rows,
        }];
        let display_rows = flatten_rows(&sections);
        // display_rows = [header, row0, row1, row2, row3, row4] (6 slots).
        assert_eq!(display_rows.len(), 6);

        // scroll = 3 (FlatIndex space) must land on display slot 4 (row3),
        // not display slot 3 (row2), because of the header ahead of it.
        let (start, visible) = resolve_visible_window(&display_rows, 3, 2);
        assert_eq!(visible, 2);
        assert!(matches!(
            display_rows[start],
            DisplayRow::Row(_, FlatIndex(3))
        ));
    }

    #[test]
    fn resolve_scroll_for_selection_keeps_last_row_of_sectioned_list_visible() {
        // Regression: two 8-row titled sections (16 rows, 2 headers) with
        // max_visible 10 — the same shape as Recent Files'
        // Pinned/Today/Yesterday/Earlier grouping or the Theme Picker's
        // User/Built-in split. Walking Down through every row must always
        // land the selection inside the display window that
        // `resolve_visible_window` will actually paint.
        let shapes = [
            SectionShape {
                has_title: true,
                len: 8,
            },
            SectionShape {
                has_title: true,
                len: 8,
            },
        ];
        let mut scroll = 0usize;
        for selected in 0..16 {
            scroll = resolve_scroll_for_selection(&shapes, selected, 10, scroll);
            // Rebuild the display-row skeleton the view would render for
            // this scroll/selection and assert the selected FlatIndex's
            // display slot actually falls inside the visible window.
            let mut display_len = 0usize;
            let mut flat_to_display = Vec::new();
            for shape in &shapes {
                if shape.has_title {
                    display_len += 1;
                }
                for _ in 0..shape.len {
                    flat_to_display.push(display_len);
                    display_len += 1;
                }
            }
            let visible = display_len.min(10);
            let scroll_display = flat_to_display[scroll];
            let start = scroll_display.min(display_len.saturating_sub(visible));
            let selected_display = flat_to_display[selected];
            assert!(
                selected_display >= start && selected_display < start + visible,
                "selected {selected} (display {selected_display}) not in window [{start}, {})",
                start + visible
            );
        }
    }

    #[test]
    fn settings_section_heading_and_selection_share_window_bounds() {
        let rows: Vec<Row> = (0..12)
            .map(|_| Row {
                icon: RowIcon::None,
                label: "Setting",
                match_indices: &[],
                detail: None,
                accessory: Accessory::None,
            })
            .collect();
        let sections = [
            Section {
                title: Some("Appearance"),
                rows: &rows[..5],
            },
            Section {
                title: Some("Editor"),
                rows: &rows[5..],
            },
        ];
        let display = flatten_rows(&sections);
        let shapes = [
            SectionShape {
                has_title: true,
                len: 5,
            },
            SectionShape {
                has_title: true,
                len: 7,
            },
        ];
        assert_eq!(resolve_visible_window(&display, 0, 10).0, 0);
        for max_visible in 1..=14 {
            for previous in 0..12 {
                for selected in 0..12 {
                    let scroll =
                        resolve_scroll_for_selection(&shapes, selected, max_visible, previous);
                    let (start, visible) = resolve_visible_window(&display, scroll, max_visible);
                    assert!(
                        display[start..start + visible].iter().any(
                            |r| matches!(r, DisplayRow::Row(_, FlatIndex(i)) if *i == selected)
                        ),
                        "selected={selected} previous={previous} visible={max_visible}"
                    );
                }
            }
        }
    }

    #[test]
    fn resolve_scroll_for_selection_matches_compute_from_without_sections() {
        // Single untitled section (Command Palette / File Finder shape):
        // must reduce to exactly SelectableListViewport::compute_from.
        let shapes = [SectionShape {
            has_title: false,
            len: 15,
        }];
        let mut scroll_a = 0usize;
        let mut scroll_b = 0usize;
        for selected in [0, 5, 9, 12, 8, 14, 0] {
            scroll_a = resolve_scroll_for_selection(&shapes, selected, 8, scroll_a);
            scroll_b =
                SelectableListViewport::compute_from(15, selected, 8, scroll_b).scroll_offset;
            assert_eq!(scroll_a, scroll_b);
        }
    }

    #[test]
    fn header_caret_tracks_column_not_text_end() {
        let (font, mut cache) = test_painter_and_frame();
        let mut painter = TextPainter::new(&font, &mut cache, 13.0, 10.0, 8.0, 16);
        // Regression: the caret used to always draw at
        // `x + measure(text)` regardless of the cursor's actual column, so
        // moving the caret left/Home never moved it on screen.
        let text = "abcd";
        let at_start = caret_x_for_column(&mut painter, 100, text, 0, SIZE_INPUT);
        let at_mid = caret_x_for_column(&mut painter, 100, text, 2, SIZE_INPUT);
        let at_end = caret_x_for_column(&mut painter, 100, text, 4, SIZE_INPUT);
        assert!(at_start < at_mid);
        assert!(at_mid < at_end);
        assert_eq!(at_start, 100, "column 0 caret sits flush at the text start");
    }

    #[test]
    fn header_caret_renders_on_empty_input() {
        let (font, mut cache) = test_painter_and_frame();
        let mut painter = TextPainter::new(&font, &mut cache, 13.0, 10.0, 8.0, 16);
        // Regression: caret drawing lived in the `else` branch of
        // `header.text.is_empty()`, so an empty palette input drew no
        // caret at all.
        let caret_x = caret_x_for_column(&mut painter, 100, "", 0, SIZE_INPUT);
        assert_eq!(caret_x, 100);
    }

    #[test]
    fn visible_header_text_keeps_short_text_unchanged() {
        let (font, mut cache) = test_painter_and_frame();
        let mut painter = TextPainter::new(&font, &mut cache, 13.0, 10.0, 8.0, 16);
        let (visible, kept_from) = visible_header_text(&mut painter, SIZE_INPUT, "short", 1000.0);
        assert_eq!(visible, "short");
        assert_eq!(kept_from, 0);
    }

    #[test]
    fn visible_header_text_head_truncates_a_long_query_keeping_the_tail() {
        let (font, mut cache) = test_painter_and_frame();
        let mut painter = TextPainter::new(&font, &mut cache, 13.0, 10.0, 8.0, 16);
        let text = "a".repeat(200);
        let (visible, kept_from) = visible_header_text(&mut painter, SIZE_INPUT, &text, 80.0);
        assert!(visible.starts_with('\u{2026}'));
        assert!(kept_from > 0);
        assert!(visible.chars().count() < text.chars().count());
    }

    /// Regression: a long/pasted query used to spill `draw_sized` text past
    /// the panel's right edge with no clipping or truncation. Rendering the
    /// full header (list-context input, e.g. the command palette) with a
    /// long query must paint the same dimmed backdrop right of the panel as
    /// an empty query does — nothing extra from the overflowing text.
    #[test]
    fn long_header_query_stays_within_the_panel() {
        let font = fontdue::Font::from_bytes(
            include_bytes!("../../assets/JetBrainsMono.ttf") as &[u8],
            fontdue::FontSettings::default(),
        )
        .expect("test font should load");
        let mut glyph_cache = super::super::GlyphCache::default();
        let theme = OverlayTheme::default_dark();
        let (w, h) = (1200usize, 800usize);

        let mut render_row_right_of_panel = |query: &str| -> Vec<u32> {
            let mut painter = TextPainter::new(&font, &mut glyph_cache, 14.0, 11.0, 8.0, 18);
            let mut buffer = vec![0u32; w * h];
            let mut frame = Frame::new(&mut buffer, w, h);
            let mut mask_cache = RoundedRectMaskCache::new();

            let sections: [Section; 0] = [];
            let spec = OverlaySpec {
                anchor: Anchor::Centered {
                    width: WidthRule {
                        pct: 0.5,
                        min: 480.0,
                        max: 640.0,
                    },
                    dim_alpha: 0x66,
                },
                tabs: None,
                header: Some(Header {
                    glyph: Some('\u{276F}'),
                    text: query,
                    placeholder: "",
                    caret: Some(query.chars().count()),
                    selection: None,
                    scope: None,
                }),
                body: Body::List {
                    sections: &sections,
                    selected: FlatIndex(0),
                    scroll: 0,
                    max_visible: 8,
                },
                footer: None,
                hover_row: None,
            };

            render(
                &mut frame,
                &mut painter,
                &mut mask_cache,
                &crate::theme::Theme {
                    overlay: theme.clone(),
                    ..Default::default()
                },
                &spec,
                w,
                h,
                1.0,
                true,
            );

            let l = layout(&spec, w, h, 1.0);
            let panel_right = l.panel.x + l.panel.w;
            let header = l.header.unwrap();
            (header.y..header.y + header.h)
                .flat_map(|y| (panel_right..w).map(move |x| (x, y)))
                .map(|(x, y)| frame.get_pixel(x, y))
                .collect()
        };

        let baseline = render_row_right_of_panel("");
        let with_long_query = render_row_right_of_panel(&"x".repeat(200));

        assert_eq!(
            with_long_query, baseline,
            "a long query must not paint past the panel's right edge"
        );
    }

    #[test]
    fn binding_chips_splits_modifiers_and_key_into_separate_chips() {
        let steps = binding_chips("\u{21e7}\u{2318}T"); // ⇧⌘T
        assert_eq!(steps.len(), 1, "single keystroke is one chord step");
        let labels: Vec<&str> = steps[0].iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, vec!["\u{21e7}", "\u{2318}", "T"]);
    }

    #[test]
    fn binding_chips_keeps_multi_glyph_function_keys_as_one_chip() {
        let steps = binding_chips("F12");
        assert_eq!(steps.len(), 1);
        assert_eq!(
            steps[0].len(),
            1,
            "F12 is one chip regardless of glyph count"
        );
        assert_eq!(steps[0][0].label, "F12");
    }

    #[test]
    fn binding_chips_splits_chords_into_separate_steps() {
        let steps = binding_chips("\u{2318}K \u{2318}C"); // ⌘K ⌘C
        assert_eq!(steps.len(), 2, "space-separated chord has two steps");
        assert_eq!(steps[0].len(), 2); // ⌘, K
        assert_eq!(steps[1].len(), 2); // ⌘, C
    }

    #[test]
    fn shortcut_hints_split_textual_platform_modifiers_and_preserve_plus_key() {
        let steps = binding_chips("Ctrl+Shift+K Alt+F12");
        assert_eq!(
            steps
                .iter()
                .map(|step| step
                    .iter()
                    .map(|chip| chip.label.as_str())
                    .collect::<Vec<_>>())
                .collect::<Vec<_>>(),
            vec![vec!["Ctrl", "Shift", "K"], vec!["Alt", "F12"]]
        );
        let plus = binding_chips("Ctrl++");
        assert_eq!(
            plus[0]
                .iter()
                .map(|chip| chip.label.as_str())
                .collect::<Vec<_>>(),
            vec!["Ctrl", "+"]
        );
    }

    #[test]
    fn chip_count_sums_across_chord_steps_for_the_dim_text_fallback() {
        // ⇧⌥⌘H: 3 modifiers + 1 key = 4 chips, at the fallback threshold.
        let steps = binding_chips("\u{21e7}\u{2325}\u{2318}H");
        assert_eq!(chip_count(&steps), 4);

        // A two-step chord where the first step alone has 3 chips crosses
        // the >4-chip fallback threshold (Visual Language > Keycaps: "more
        // than 4 chips total falls back to Accessory::DimText").
        let over_threshold = binding_chips("\u{21e7}\u{2318}K \u{2318}C");
        assert_eq!(chip_count(&over_threshold), 5);
        assert!(chip_count(&over_threshold) > 4);
    }

    fn list_spec<'a>(sections: &'a [Section<'a>]) -> OverlaySpec<'a> {
        OverlaySpec {
            tabs: None,
            anchor: Anchor::Centered {
                width: WidthRule {
                    pct: 0.5,
                    min: 300.0,
                    max: 500.0,
                },
                dim_alpha: 0x66,
            },
            header: Some(Header {
                glyph: None,
                text: "",
                placeholder: "",
                caret: Some(0),
                selection: None,
                scope: None,
            }),
            body: Body::List {
                sections,
                selected: FlatIndex(0),
                scroll: 0,
                max_visible: 10,
            },
            footer: None,
            hover_row: None,
        }
    }

    #[test]
    fn hit_test_outside_panel_returns_outside() {
        let rows: Vec<Row> = (0..3)
            .map(|_| Row {
                icon: RowIcon::None,
                label: "row",
                match_indices: &[],
                detail: None,
                accessory: Accessory::None,
            })
            .collect();
        let sections = [Section {
            title: None,
            rows: &rows,
        }];
        let spec = list_spec(&sections);
        let l = layout(&spec, 1000, 800, 1.0);
        assert_eq!(hit_test(&spec, &l, 0, 0), OverlayHit::Outside);
    }

    #[test]
    fn settings_choice_geometry_matches_hits_with_headers_scroll_and_scale() {
        let rows: Vec<Row> = (0..16)
            .map(|_| Row {
                icon: RowIcon::None,
                label: "Setting",
                match_indices: &[],
                detail: None,
                accessory: Accessory::Choices {
                    labels: &["Off", "Slow", "Normal", "Fast"],
                    active: None,
                    presentation: ChoicePresentation::Buttons,
                },
            })
            .collect();
        let sections = [Section {
            title: Some("Editor"),
            rows: &rows,
        }];
        for scale in [1.0, 1.5, 2.0] {
            for width in [180, 500, 1200] {
                let mut spec = list_spec(&sections);
                spec.body = Body::List {
                    sections: &sections,
                    selected: FlatIndex(8),
                    scroll: 6,
                    max_visible: 10,
                };
                let layout = layout(&spec, width, 900, scale);
                assert!(!layout.choices.is_empty());
                for (flat, chips) in &layout.choices {
                    assert!(flat.0 >= 6);
                    assert_eq!(chips.len(), 4);
                    for (index, chip) in chips.iter().enumerate() {
                        assert!(
                            chip.x >= layout.panel.x
                                && chip.x + chip.w <= layout.panel.x + layout.panel.w
                        );
                        assert!(chip.w > 0 && chip.h > 0);
                        assert_eq!(
                            hit_test(&spec, &layout, chip.x + chip.w / 2, chip.y + chip.h / 2),
                            OverlayHit::Choice {
                                row: *flat,
                                choice: index
                            }
                        );
                    }
                    for pair in chips.windows(2) {
                        assert!(pair[0].x + pair[0].w <= pair[1].x);
                    }
                }
            }
        }
    }

    #[test]
    fn hit_test_row_returns_its_flat_index() {
        let rows: Vec<Row> = (0..3)
            .map(|_| Row {
                icon: RowIcon::None,
                label: "row",
                match_indices: &[],
                detail: None,
                accessory: Accessory::None,
            })
            .collect();
        let sections = [Section {
            title: None,
            rows: &rows,
        }];
        let spec = list_spec(&sections);
        let l = layout(&spec, 1000, 800, 1.0);
        let second_row = l.rows[1];
        let x = second_row.x + 1;
        let y = second_row.y + 1;
        assert_eq!(hit_test(&spec, &l, x, y), OverlayHit::Row(FlatIndex(1)));
    }

    #[test]
    fn hit_test_section_header_returns_inside_not_a_row() {
        let rows: Vec<Row> = (0..2)
            .map(|_| Row {
                icon: RowIcon::None,
                label: "row",
                match_indices: &[],
                detail: None,
                accessory: Accessory::None,
            })
            .collect();
        let sections = [Section {
            title: Some("Group"),
            rows: &rows,
        }];
        let spec = list_spec(&sections);
        let l = layout(&spec, 1000, 800, 1.0);
        // Slot 0 is the section header, not a selectable row.
        let header_row = l.rows[0];
        let x = header_row.x + 1;
        let y = header_row.y + 1;
        assert_eq!(hit_test(&spec, &l, x, y), OverlayHit::Inside);
    }

    #[test]
    fn hit_test_tabs_uses_solved_keys_and_respects_availability() {
        let sections: [Section; 0] = [];
        let tabs = [
            ("All", TabCount::Hidden),
            ("Symbols", TabCount::Unavailable),
        ];
        let mut spec = list_spec(&sections);
        spec.tabs = Some(TabBar {
            tabs: &tabs,
            active: 0,
        });
        let layout = layout(&spec, 1000, 800, 1.0);

        let available = layout.tab_rects[0];
        assert_eq!(
            hit_test(&spec, &layout, available.x + 1, available.y + 1),
            OverlayHit::Tab(0)
        );
        let unavailable = layout.tab_rects[1];
        assert_eq!(
            hit_test(&spec, &layout, unavailable.x + 1, unavailable.y + 1),
            OverlayHit::Inside
        );
    }

    #[test]
    fn layout_fields_stacks_label_then_input_per_field() {
        let fields = [Field::labeled("Find:"), Field::labeled("Replace:")];
        let spec = OverlaySpec {
            tabs: None,
            anchor: Anchor::Centered {
                width: WidthRule {
                    pct: 0.5,
                    min: 300.0,
                    max: 500.0,
                },
                dim_alpha: 0x66,
            },
            header: None,
            body: Body::Fields {
                fields: &fields,
                focused: 0,
            },
            footer: None,
            hover_row: None,
        };
        let l = layout(&spec, 1000, 800, 1.0);
        assert!(l.header.is_none());
        assert_eq!(l.fields.len(), 2);
        // Each field's input sits below its own label...
        assert!(l.fields[0].input.y > l.fields[0].label.y);
        // ...and the second field sits fully below the first.
        assert!(l.fields[1].label.y >= l.fields[0].input.y + l.fields[0].input.h);
    }

    // =========================================================================
    // Anchor::Cursor (Phase 5)
    // =========================================================================

    fn one_row() -> Row<'static> {
        Row {
            icon: RowIcon::None,
            label: "foo",
            match_indices: &[],
            detail: None,
            accessory: Accessory::None,
        }
    }

    #[test]
    fn cursor_anchor_positions_below_the_anchor_line_when_it_fits() {
        let rows = [one_row(), one_row()];
        let sections = [Section {
            title: None,
            rows: &rows,
        }];
        let spec = OverlaySpec {
            tabs: None,
            anchor: Anchor::Cursor {
                x: 100,
                y: 200,
                h: 0,
                prefer_below: true,
                width: WidthRule {
                    pct: 0.0,
                    min: 0.0,
                    max: 300.0,
                },
            },
            header: None,
            body: Body::List {
                sections: &sections,
                selected: FlatIndex(0),
                scroll: 0,
                max_visible: 8,
            },
            footer: None,
            hover_row: None,
        };
        let l = layout(&spec, 1000, 800, 1.0);
        assert!(l.panel.y > 200, "panel should sit below the anchor line");
        assert!(l.panel.y < 200 + l.panel.h + 10);
    }

    #[test]
    fn cursor_anchor_flips_above_when_below_space_is_too_small() {
        let rows = [one_row(), one_row(), one_row()];
        let sections = [Section {
            title: None,
            rows: &rows,
        }];
        // Anchor near the bottom of an 800px-tall window: no room below for
        // a multi-row popup, but plenty of room above.
        let spec = OverlaySpec {
            tabs: None,
            anchor: Anchor::Cursor {
                x: 100,
                y: 780,
                h: 20, // caret line height: line spans 780..800
                prefer_below: true,
                width: WidthRule {
                    pct: 0.0,
                    min: 0.0,
                    max: 300.0,
                },
            },
            header: None,
            body: Body::List {
                sections: &sections,
                selected: FlatIndex(0),
                scroll: 0,
                max_visible: 8,
            },
            footer: None,
            hover_row: None,
        };
        let l = layout(&spec, 1000, 800, 1.0);
        assert!(
            l.panel.y + l.panel.h <= 780,
            "panel should flip above the anchor line: panel.y={} h={}",
            l.panel.y,
            l.panel.h
        );
    }

    #[test]
    fn cursor_anchor_with_zero_height_flips_above_a_click_near_the_bottom_edge() {
        // A right-click point (context-menu.md's `h: 0` usage — no caret
        // line to flip around, just the click point itself) near the
        // bottom of an 800px window: the popup must still flip above
        // rather than clipping off the bottom edge. Confirms `h: 0`
        // degenerates the flip check to the click point, as the doc
        // claims (`Anchor` "usage note, not a code change").
        let rows = [one_row(), one_row(), one_row()];
        let sections = [Section {
            title: None,
            rows: &rows,
        }];
        let spec = OverlaySpec {
            tabs: None,
            anchor: Anchor::Cursor {
                x: 100,
                y: 790,
                h: 0,
                prefer_below: true,
                width: WidthRule {
                    pct: 0.0,
                    min: 0.0,
                    max: 300.0,
                },
            },
            header: None,
            body: Body::List {
                sections: &sections,
                selected: FlatIndex(0),
                scroll: 0,
                max_visible: 8,
            },
            footer: None,
            hover_row: None,
        };
        let l = layout(&spec, 1000, 800, 1.0);
        assert!(
            l.panel.y + l.panel.h <= 790,
            "panel should flip above the click point: panel.y={} h={}",
            l.panel.y,
            l.panel.h
        );
    }

    #[test]
    fn cursor_anchor_clamps_to_window_edges_when_neither_direction_fits() {
        // Anchor line close enough to both the top and bottom that a
        // small popup fits neither strictly above nor strictly below;
        // it must still clamp inside the window rather than picking an
        // out-of-bounds position.
        let rows = [one_row(), one_row(), one_row()];
        let sections = [Section {
            title: None,
            rows: &rows,
        }];
        let spec = OverlaySpec {
            tabs: None,
            anchor: Anchor::Cursor {
                x: 100,
                y: 10, // near the top: no room above, and "prefer_below" is off
                h: 0,
                prefer_below: false,
                width: WidthRule {
                    pct: 0.0,
                    min: 0.0,
                    max: 300.0,
                },
            },
            header: None,
            body: Body::List {
                sections: &sections,
                selected: FlatIndex(0),
                scroll: 0,
                max_visible: 8,
            },
            footer: None,
            hover_row: None,
        };
        let l = layout(&spec, 1000, 800, 1.0);
        // No room above (y=10 < panel_h), so it must fall through to
        // "fits_below" even though prefer_below is false — never picking a
        // position that would clip off the top of the window.
        assert!(l.panel.y + l.panel.h <= 800);
        assert!(l.panel.y < 800);
    }

    #[test]
    fn cursor_anchor_clamps_when_popup_is_taller_than_the_window() {
        // Pathological case: the popup can't fit anywhere. The best a
        // clamp can do is pin it to the top of the window rather than
        // pushing it further off-screen.
        let rows: Vec<Row> = (0..50).map(|_| one_row()).collect();
        let sections = [Section {
            title: None,
            rows: &rows,
        }];
        let spec = OverlaySpec {
            tabs: None,
            anchor: Anchor::Cursor {
                x: 100,
                y: 400,
                h: 0,
                prefer_below: true,
                width: WidthRule {
                    pct: 0.0,
                    min: 0.0,
                    max: 300.0,
                },
            },
            header: None,
            body: Body::List {
                sections: &sections,
                selected: FlatIndex(0),
                scroll: 0,
                max_visible: 50,
            },
            footer: None,
            hover_row: None,
        };
        let l = layout(&spec, 1000, 800, 1.0);
        assert_eq!(l.panel.y, 0, "clamps to the top when it can't fit anywhere");
    }

    #[test]
    fn cursor_anchor_width_floor_never_exceeds_a_narrow_window() {
        // The 200px cursor-width floor is wider than a 150px-wide window;
        // the panel must still be clamped to fit inside it rather than
        // overflowing the right edge.
        let rows = [one_row()];
        let sections = [Section {
            title: None,
            rows: &rows,
        }];
        let spec = OverlaySpec {
            tabs: None,
            anchor: Anchor::Cursor {
                x: 10,
                y: 100,
                h: 0,
                prefer_below: true,
                width: WidthRule {
                    pct: 0.0,
                    min: 0.0,
                    max: 300.0,
                },
            },
            header: None,
            body: Body::List {
                sections: &sections,
                selected: FlatIndex(0),
                scroll: 0,
                max_visible: 8,
            },
            footer: None,
            hover_row: None,
        };
        let l = layout(&spec, 150, 800, 1.0);
        assert!(l.panel.w <= 150, "panel width {} exceeds window", l.panel.w);
        assert!(
            l.panel.x + l.panel.w <= 150,
            "panel overflows the right edge: x={} w={}",
            l.panel.x,
            l.panel.w
        );
    }

    #[test]
    fn cursor_anchor_clamps_x_to_the_right_window_edge() {
        let rows = [one_row()];
        let sections = [Section {
            title: None,
            rows: &rows,
        }];
        let spec = OverlaySpec {
            tabs: None,
            anchor: Anchor::Cursor {
                x: 990, // near the right edge of a 1000px window
                y: 100,
                h: 0,
                prefer_below: true,
                width: WidthRule {
                    pct: 0.0,
                    min: 0.0,
                    max: 300.0,
                },
            },
            header: None,
            body: Body::List {
                sections: &sections,
                selected: FlatIndex(0),
                scroll: 0,
                max_visible: 8,
            },
            footer: None,
            hover_row: None,
        };
        let l = layout(&spec, 1000, 800, 1.0);
        assert!(l.panel.x + l.panel.w <= 1000);
    }

    #[test]
    fn cursor_anchor_width_floors_at_200_logical_px() {
        let rows = [one_row()];
        let sections = [Section {
            title: None,
            rows: &rows,
        }];
        let spec = OverlaySpec {
            tabs: None,
            anchor: Anchor::Cursor {
                x: 100,
                y: 100,
                h: 0,
                prefer_below: true,
                // A width rule that would clamp far below the 200px floor.
                width: WidthRule {
                    pct: 0.0,
                    min: 10.0,
                    max: 50.0,
                },
            },
            header: None,
            body: Body::List {
                sections: &sections,
                selected: FlatIndex(0),
                scroll: 0,
                max_visible: 8,
            },
            footer: None,
            hover_row: None,
        };
        let l = layout(&spec, 1000, 800, 2.0);
        assert!(
            l.panel.w >= 400,
            "200 logical px at 2x scale = 400 physical"
        );
    }

    #[test]
    fn cursor_anchor_uses_the_completion_row_height() {
        let rows = [one_row()];
        let sections = [Section {
            title: None,
            rows: &rows,
        }];
        let list_body = || Body::List {
            sections: &sections,
            selected: FlatIndex(0),
            scroll: 0,
            max_visible: 8,
        };
        let cursor_spec = OverlaySpec {
            tabs: None,
            anchor: Anchor::Cursor {
                x: 0,
                y: 0,
                h: 0,
                prefer_below: true,
                width: WidthRule {
                    pct: 0.0,
                    min: 0.0,
                    max: 300.0,
                },
            },
            header: None,
            body: list_body(),
            footer: None,
            hover_row: None,
        };
        let centered_spec = OverlaySpec {
            tabs: None,
            anchor: Anchor::Centered {
                width: WidthRule {
                    pct: 0.5,
                    min: 300.0,
                    max: 500.0,
                },
                dim_alpha: 0x66,
            },
            header: None,
            body: list_body(),
            footer: None,
            hover_row: None,
        };
        let cursor_layout = layout(&cursor_spec, 1000, 800, 1.0);
        let centered_layout = layout(&centered_spec, 1000, 800, 1.0);
        assert_eq!(cursor_layout.row_height, 24);
        assert_eq!(centered_layout.row_height, 30);
    }

    #[test]
    fn flat_index_navigation_and_dismiss_key_pass_through() {
        // Regression for the routing contract: Up/Down/Enter/Esc/Tab are the
        // only keys a cursor overlay should ever claim; every other key
        // (including plain character input) must be classified as
        // "pass through to the editor" by the caller. This is exercised at
        // the `runtime::input` integration-test level; here we just pin the
        // FlatIndex math those handlers dispatch through.
        assert_eq!(FlatIndex(0).next(3), FlatIndex(1));
        assert_eq!(FlatIndex(2).next(3), FlatIndex(0));
    }

    // =========================================================================
    // Body::Message (drop overlay)
    // =========================================================================

    #[test]
    fn message_wrapping_follows_the_measure_not_a_fixed_cell() {
        // A proportional measure (narrow 'i's) fits more text per line than
        // the 8px-cell fallback.
        struct NarrowI;
        impl crate::layout::TextMeasure for NarrowI {
            fn width(&mut self, text: &str, _style: crate::layout::TextStyle) -> f32 {
                text.chars().map(|c| if c == 'i' { 3.0 } else { 8.0 }).sum()
            }
            fn line_height(&mut self, _style: crate::layout::TextStyle) -> f32 {
                17.0
            }
        }

        let text = "iiiiiiii iiiiiiii iiiiiiii iiiiiiii";
        let mut cells = cell_measure(1.0);
        let cell_lines = plan_message(text, 200, 1.0, &mut cells).0;
        let mut narrow = NarrowI;
        let narrow_lines = plan_message(text, 200, 1.0, &mut narrow).0;
        assert!(
            narrow_lines.len() < cell_lines.len(),
            "narrow glyphs must pack more per line: {narrow_lines:?} vs {cell_lines:?}"
        );
    }

    #[test]
    fn message_plan_keeps_one_line_when_it_fits_and_caps_long_text() {
        let line_h = scaled(dims::ZONE_LINE_H, 1.0);
        let mut measure = cell_measure(1.0);
        let (lines, truncated, height) = plan_message("Drop files here", 320, 1.0, &mut measure);
        assert_eq!(lines, vec!["Drop files here".to_owned()]);
        assert!(!truncated);
        assert_eq!(height, line_h);

        let long = "Drop these files into a narrow target that requires wrapping";
        let (lines, truncated, height) = plan_message(long, 160, 1.0, &mut measure);
        assert!(lines.len() > 1, "test message must wrap");
        assert!(!truncated);
        assert_eq!(height, lines.len() * line_h);

        let endless = "word ".repeat(400);
        let (lines, truncated, height) = plan_message(&endless, 160, 1.0, &mut measure);
        assert_eq!(lines.len(), MAX_MESSAGE_LINES);
        assert!(truncated);
        assert_eq!(height, (MAX_MESSAGE_LINES + 1) * line_h);
    }

    #[test]
    fn layout_message_sizes_panel_around_the_measured_plan() {
        let long = "word ".repeat(60);
        for text in ["Drop to open: file.rs", long.as_str()] {
            let spec = OverlaySpec {
                tabs: None,
                anchor: Anchor::Centered {
                    width: WidthRule {
                        pct: 0.5,
                        min: 300.0,
                        max: 500.0,
                    },
                    dim_alpha: 0x80,
                },
                header: None,
                body: Body::Message(text),
                footer: None,
                hover_row: None,
            };
            let l = layout(&spec, 1000, 800, 1.0);
            assert!(l.fields.is_empty());
            assert!(l.rows.is_empty());
            let rect = l.message.expect("message rect");
            let (lines, truncated, height) = l.message_plan.as_ref().expect("message plan");
            assert!(rect.w > 0);
            assert_eq!(rect.h, *height);
            let line_h = scaled(dims::ZONE_LINE_H, 1.0);
            assert!(rect.h >= (lines.len() + usize::from(*truncated)) * line_h);
            assert!(rect.y >= l.panel.y && rect.y + rect.h <= l.panel.y + l.panel.h);
            // The layout plan is the one a fresh measurement of the panel yields.
            let mut measure = cell_measure(1.0);
            assert_eq!(plan_message(text, l.panel.w, 1.0, &mut measure).0, *lines);
        }
    }
}
