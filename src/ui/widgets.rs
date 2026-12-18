//! Hand-painted widgets shared by every screen.

use eframe::egui::{
    self, Align, Align2, Color32, FontId, Id, Pos2, Rect, Response, RichText, Sense, Stroke, Ui,
    Vec2,
};

use crate::theme::{self, col, font};
use super::emoji::Emoji;

pub const ROW_HEIGHT: f32 = 30.0;

/// Soft drop shadow that lifts surfaces off the background. Kept light in the
/// light palettes so cards read as paper, not smudges.
pub fn elevation() -> egui::epaint::Shadow {
    egui::epaint::Shadow {
        offset: egui::vec2(0.0, 2.0),
        blur: 10.0,
        spread: 0.0,
        color: Color32::from_black_alpha(if theme::is_dark() { 64 } else { 16 }),
    }
}

/// A rounded card panel.
pub fn card_frame() -> egui::Frame {
    egui::Frame::none()
        .fill(col("BG_CARD"))
        .stroke(Stroke::new(1.0_f32, col("BORDER")))
        .rounding(14.0)
        .inner_margin(egui::Margin::same(14.0))
        .shadow(elevation())
}

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    card_frame().show(ui, add).inner
}

pub fn label(ui: &mut Ui, text: &str, size: f32, color: Color32) {
    ui.label(RichText::new(text).font(font(size, false)).color(color));
}

pub fn label_bold(ui: &mut Ui, text: &str, size: f32, color: Color32) {
    ui.label(RichText::new(text).font(font(size, true)).color(color));
}

pub fn display(ui: &mut Ui, text: &str, size: f32, color: Color32) {
    ui.label(RichText::new(text).font(theme::display(size)).color(color));
}

pub fn muted(ui: &mut Ui, text: &str, size: f32) {
    label(ui, text, size, col("FG_MUTED"));
}

pub fn wrapped(ui: &mut Ui, text: &str, size: f32, color: Color32) {
    ui.add(
        egui::Label::new(RichText::new(text).font(font(size, false)).color(color)).wrap(),
    );
}

pub fn wrapped_bold(ui: &mut Ui, text: &str, size: f32, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text).font(font(size, true)).color(color)).wrap());
}

pub fn hint(ui: &mut Ui, text: &str) {
    wrapped(ui, text, 8.3, col("FG_MUTED"));
}

pub fn divider(ui: &mut Ui) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 9.0), Sense::hover());
    let y = rect.center().y;
    ui.painter().line_segment(
        [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
        Stroke::new(1.0_f32, col("BORDER")),
    );
}

pub fn section(ui: &mut Ui, text: &str) {
    ui.add_space(2.0);
    label_bold(ui, text, 8.3, col("FG_MUTED"));
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    Normal,
    Primary,
    Danger,
    Ghost,
}

fn button_colors(variant: Variant) -> (Color32, Color32, Color32, Color32) {
    // (fill, hover fill, text, border)
    match variant {
        Variant::Primary => (
            col("BTN_PRIMARY_BG"),
            col("BTN_PRIMARY_HL"),
            col("BTN_PRIMARY_FG"),
            col("BTN_PRIMARY_BG"),
        ),
        Variant::Danger => {
            let red = col("RED");
            (red, Color32::from_rgb(185, 28, 28), Color32::WHITE, red)
        }
        Variant::Ghost => (
            Color32::TRANSPARENT,
            col("BG_CARD_HL"),
            col("FG"),
            col("BORDER"),
        ),
        Variant::Normal => (
            col("BG_CARD"),
            col("BG_CARD_HL"),
            col("FG"),
            col("BORDER"),
        ),
    }
}

/// A compact push button that follows the active palette.
pub fn button(ui: &mut Ui, text: &str, variant: Variant, compact: bool) -> Response {
    let size_pt = if compact { 8.9 } else { 9.4 };
    let text_color = button_colors(variant).2;
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        font(size_pt, variant == Variant::Primary),
        text_color,
    );
    let pad = if compact {
        Vec2::new(11.0, 5.0)
    } else {
        Vec2::new(15.0, 7.0)
    };
    let desired = Vec2::new(galley.size().x + pad.x * 2.0, galley.size().y + pad.y * 2.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    let (fill, hover_fill, fg, border) = button_colors(variant);
    let hovered = response.hovered() && ui.is_enabled();
    let fill = if hovered { hover_fill } else { fill };
    let painter = ui.painter();
    painter.rect(
        rect,
        9.0,
        fill,
        Stroke::new(1.0_f32, if hovered { hover_fill } else { border }),
    );
    let fg = if ui.is_enabled() { fg } else { col("FG_MUTED") };
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        font(size_pt, variant == Variant::Primary),
        fg,
    );
    ui.painter().galley(
        rect.center() - galley.size() / 2.0,
        galley,
        fg,
    );
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

pub fn primary_button(ui: &mut Ui, text: &str, compact: bool) -> Response {
    button(ui, text, Variant::Primary, compact)
}

/// Clickable external link: accent-coloured text that underlines on hover and
/// opens in the default browser.
pub fn link(ui: &mut Ui, text: &str, url: &str) -> Response {
    let probe = ui
        .painter()
        .layout_no_wrap(text.to_string(), font(9.2, true), col("ACCENT"));
    let (rect, response) =
        ui.allocate_exact_size(probe.size() + Vec2::new(0.0, 4.0), Sense::click());
    let hovered = response.hovered();
    let ink = if hovered { col("ACCENT_HL") } else { col("ACCENT") };
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font(9.2, true), ink);
    let pos = Pos2::new(rect.left(), rect.center().y - galley.size().y * 0.5);
    ui.painter().galley(pos, galley, ink);
    if hovered {
        ui.painter().line_segment(
            [
                Pos2::new(rect.left(), rect.bottom() - 1.5),
                Pos2::new(rect.right(), rect.bottom() - 1.5),
            ],
            Stroke::new(1.0_f32, ink),
        );
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if response.clicked() {
        crate::sys::open_url(url);
    }
    response.on_hover_text(url)
}

pub fn icon_button(ui: &mut Ui, glyph: &str, tooltip: &str) -> Response {
    chrome_button(ui, tooltip, |painter, rect, hovered| {
        painter.text(rect.center(), Align2::CENTER_CENTER, glyph, theme::icon(11.0),
            if hovered { col("ACCENT") } else { col("FG") });
    })
}

pub fn emoji_button(ui: &mut Ui, emoji: Emoji, tooltip: &str) -> Response {
    chrome_button(ui, tooltip, |painter, rect, _| emoji.paint(painter, rect.shrink(4.0)))
}

fn chrome_button(ui: &mut Ui, tooltip: &str, paint: impl FnOnce(&egui::Painter, Rect, bool)) -> Response {
    let size = Vec2::splat(26.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let hovered = response.hovered();
    let painter = ui.painter();
    painter.rect(
        rect,
        9.0,
        if hovered { col("BG_CARD_HL") } else { Color32::TRANSPARENT },
        Stroke::new(1.0_f32, if hovered { col("ACCENT_HL") } else { Color32::TRANSPARENT }),
    );
    paint(painter, rect, hovered);
    response.on_hover_text(tooltip)
}

/// Circular badge with either a country code or "IP".
pub fn badge(painter: &egui::Painter, rect: Rect, text: &str, accent: bool) {
    let center = rect.center();
    let radius = rect.width().min(rect.height()) / 2.0;
    painter.circle_filled(
        center,
        radius,
        if accent { col("BADGE_BG") } else { col("BG_CARD_HL") },
    );
    painter.circle_stroke(
        center,
        radius - 1.0,
        Stroke::new(1.5, if accent { col("ACCENT") } else { col("BADGE_RING") }),
    );
    painter.text(
        center,
        Align2::CENTER_CENTER,
        text,
        theme::display(if text.len() > 2 { 12.0 } else { 14.0 }),
        if accent { col("ACCENT") } else { col("FG_MUTED") },
    );
}

/// Rotating arc used while work is running.
pub fn spinner(painter: &egui::Painter, center: Pos2, radius: f32, phase: f32) {
    let steps = 8;
    for step in 0..steps {
        let t = (step as f32 / steps as f32 + phase) % 1.0;
        let angle = t * std::f32::consts::TAU;
        let alpha = (40.0 + 180.0 * (1.0 - t)) as u8;
        let dir = egui::vec2(angle.cos(), angle.sin());
        painter.circle_filled(
            center + dir * radius,
            1.7,
            Color32::from_rgba_unmultiplied(70, 130, 200, alpha),
        );
    }
}

/// A large clickable tile with an icon, title and one-line description.
pub fn card_tile(
    ui: &mut Ui,
    glyph: Emoji,
    title: &str,
    description: &str,
    size: Vec2,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let hovered = response.hovered();
    let fill = if hovered { col("BG_CARD_HL") } else { col("BG_CARD") };
    let border = if hovered { col("ACCENT_HL") } else { col("BORDER") };
    // Hovered tiles sit a little higher off the page than resting ones.
    let mut shadow = elevation();
    if hovered {
        shadow.blur = 16.0;
        shadow.color = Color32::from_black_alpha(if theme::is_dark() { 96 } else { 26 });
    }
    ui.painter().add(shadow.as_shape(rect, 12.0));
    ui.painter()
        .rect(rect, 12.0, fill, Stroke::new(1.0_f32, border));
    let painter = ui.painter();
    // Content scales with the box, so a taller tile is a genuinely bigger
    // card instead of a small one with empty space under it.
    let scale = (size.y / 76.0).clamp(1.0, 1.5);
    glyph.paint(painter, Rect::from_min_size(
        rect.left_top() + egui::vec2(14.0 * scale, 15.0 * scale),
        Vec2::splat(23.0 * scale),
    ));
    painter.text(
        rect.left_top() + egui::vec2(44.0 * scale, 13.0 * scale),
        Align2::LEFT_TOP,
        title,
        font(10.2 * scale, true),
        col("FG"),
    );
    let galley = painter.layout(
        description.to_string(),
        font(8.4 * scale, false),
        col("FG_MUTED"),
        rect.width() - 52.0 * scale,
    );
    painter.galley(
        rect.left_top() + egui::vec2(44.0 * scale, 32.0 * scale),
        galley,
        col("FG_MUTED"),
    );
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

/// Header block: big title plus a muted subtitle.
pub fn header_row(ui: &mut Ui, title: &str, subtitle: &str) {
    display(ui, title, 19.0, col("FG"));
    if !subtitle.is_empty() {
        wrapped(ui, subtitle, 9.3, col("FG_MUTED"));
    }
    ui.add_space(2.0);
}

/// Dropdown that reports when the choice changed. The open list is drawn as its
/// own pane, so it wears the same surface as the cards and the context menus
/// instead of egui's flat popup.
pub fn combo(ui: &mut Ui, id: &str, options: &[&str], selected: &mut usize, width: f32) -> bool {
    combo_with_flags(ui, id, options, selected, width, |_| "")
}

pub fn combo_with_flags<'a>(ui: &mut Ui, id: &str, options: &[&str], selected: &mut usize, width: f32, code_at: impl Fn(usize) -> &'a str) -> bool {
    let label_pos = |ui: &Ui, rect: Rect, index: usize| {
        let left = rect.left_center() + egui::vec2(10.0, 0.0);
        let code = code_at(index);
        let icon = Rect::from_center_size(left + egui::vec2(8.0, 0.0), Vec2::splat(16.0));
        if !code.is_empty() && crate::ui::flags::paint(ui.painter(), icon, code) {
            left + egui::vec2(22.0, 0.0)
        } else { left }
    };
    let combo_id = Id::new(id);
    let open_id = combo_id.with("open");
    let mut open = ui
        .data(|data| data.get_temp::<bool>(open_id))
        .unwrap_or(false);
    let current = options.get(*selected).copied().unwrap_or("");
    let height = 26.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let hovered = response.hovered();
    // The closed button keeps egui's own widget colours, so only the list is new.
    let widgets = ui.style().visuals.widgets.clone();
    let (fill, stroke) = if hovered || open {
        (widgets.hovered.bg_fill, widgets.hovered.bg_stroke)
    } else {
        (widgets.inactive.bg_fill, widgets.inactive.bg_stroke)
    };
    let rounding = widgets.inactive.rounding;
    ui.painter().rect(rect, rounding, fill, stroke);
    ui.painter().text(
        label_pos(ui, rect, *selected),
        Align2::LEFT_CENTER,
        current,
        font(9.2, false),
        col("FG"),
    );
    ui.painter().text(
        rect.right_center() - egui::vec2(10.0, 0.0),
        Align2::RIGHT_CENTER,
        "▾",
        font(9.0, false),
        col("FG_MUTED"),
    );
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let mut opened_this_frame = false;
    if response.clicked() {
        open = !open;
        opened_this_frame = open;
        ui.data_mut(|data| data.insert_temp(open_id, open));
    }
    let mut changed = false;
    if open {
        let wide = width.max(rect.width());
        let mut picked: Option<usize> = None;
        let area = egui::Area::new(combo_id.with("list"))
            .order(egui::Order::Foreground)
            .fixed_pos(Pos2::new(rect.left(), rect.bottom() + 4.0))
            .constrain(true)
            .show(ui.ctx(), |ui| {
                let pane_rounding = 8.0;
                let frame = egui::Frame::none()
                    .rounding(pane_rounding)
                    .inner_margin(egui::Margin::symmetric(6.0, 6.0))
                    .fill(col("BG_CARD"))
                    .stroke(Stroke::new(1.0_f32, col("BORDER")));
                frame.show(ui, |ui| {
                    ui.set_min_width(wide);
                    ui.set_max_width(wide);
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                    for (index, option) in options.iter().enumerate() {
                        let (row, row_response) =
                            ui.allocate_exact_size(Vec2::new(wide, 26.0), Sense::click());
                        if row_response.hovered() {
                            ui.painter().rect(row, 9.0, col("BG_CARD_HL"), Stroke::NONE);
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        let active = index == *selected;
                        let caption = if active {
                            format!("✓  {option}")
                        } else {
                            (*option).to_string()
                        };
                        ui.painter().text(
                            label_pos(ui, row, index),
                            Align2::LEFT_CENTER,
                            &caption,
                            font(9.2, false),
                            if active { col("ACCENT") } else { col("FG") },
                        );
                        if row_response.clicked() {
                            picked = Some(index);
                        }
                    }
                });
            });
        let list_rect = area.response.rect;
        let pressed_away = ui.ctx().input(|input| {
            input.pointer.any_pressed()
                && input
                    .pointer
                    .interact_pos()
                    .map(|pos| !list_rect.contains(pos))
                    .unwrap_or(false)
        });
        if let Some(index) = picked {
            if index != *selected {
                *selected = index;
                changed = true;
            }
            ui.data_mut(|data| data.insert_temp(open_id, false));
        } else if (pressed_away && !opened_this_frame)
            || ui.ctx().input(|input| input.key_pressed(egui::Key::Escape))
        {
            ui.data_mut(|data| data.insert_temp(open_id, false));
        }
    }
    changed
}

/// Small iOS-style switch.
pub fn toggle(ui: &mut Ui, on: &mut bool) -> bool {
    let size = Vec2::new(42.0, 23.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        return true;
    }
    let track = if *on { col("ACCENT") } else { col("BORDER") };
    ui.painter().rect_filled(rect, 11.5, track);
    let knob_x = if *on { rect.right() - 11.5 } else { rect.left() + 11.5 };
    ui.painter().circle_filled(
        Pos2::new(knob_x, rect.center().y),
        9.0,
        if ui.is_enabled() { Color32::WHITE } else { col("BG") },
    );
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    false
}

pub fn text_edit(ui: &mut Ui, id: &str, value: &mut String, width: f32, hint_text: &str) -> Response {
    ui.add(
        egui::TextEdit::singleline(value)
            .id(Id::new(id))
            .desired_width(width)
            .hint_text(hint_text)
            .font(font(9.2, false)),
    )
}

/// A checkbox drawn by hand: a bordered rounded square with an accent fill and
/// a tick that springs in, plus a soft ring on hover. egui's stock checkbox is
/// a flat glyph with no border, which disappeared against the card background.
/// The whole row (box + label) is the click target.
pub fn checkbox(ui: &mut Ui, value: &mut bool, text: &str) -> bool {
    let enabled = ui.is_enabled();
    let ink = if enabled { col("FG") } else { col("FG_MUTED") };
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), font(9.2, false), ink);
    let side = 18.0;
    let gap = 9.0;
    let height = (galley.size().y + 6.0).max(side + 4.0);
    let width = side + gap + galley.size().x + 2.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let mut changed = false;
    if response.clicked() {
        *value = !*value;
        changed = true;
    }
    let hovered = response.hovered() && enabled;
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    // Springs between states instead of snapping.
    let t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("check"), *value && enabled, 0.16);
    let box_rect = Rect::from_center_size(
        Pos2::new(rect.left() + side * 0.5, rect.center().y),
        Vec2::splat(side),
    );
    let accent = col("ACCENT");
    let border = if t > 0.5 {
        accent
    } else if hovered {
        accent.gamma_multiply(0.65)
    } else {
        col("BORDER")
    };
    let fill = if t > 0.0 {
        Color32::from_rgba_unmultiplied(
            accent.r(),
            accent.g(),
            accent.b(),
            (235.0 * t) as u8,
        )
    } else if hovered {
        col("BG_CARD_HL")
    } else {
        Color32::TRANSPARENT
    };
    let painter = ui.painter();
    if hovered && t < 0.5 {
        painter.rect_stroke(
            box_rect.expand(2.5),
            8.0,
            Stroke::new(1.0_f32, accent.gamma_multiply(0.22)),
        );
    }
    painter.rect(box_rect, 5.0, fill, Stroke::new(1.3_f32, border));
    if t > 0.02 {
        let mark = Stroke::new(
            1.8_f32,
            Color32::from_rgba_unmultiplied(255, 255, 255, (255.0 * t) as u8),
        );
        let c = box_rect.center();
        painter.line_segment(
            [Pos2::new(c.x - 4.0, c.y + 0.4), Pos2::new(c.x - 1.2, c.y + 3.1)],
            mark,
        );
        painter.line_segment(
            [Pos2::new(c.x - 1.2, c.y + 3.1), Pos2::new(c.x + 4.2, c.y - 3.2)],
            mark,
        );
    }
    painter.galley(
        Pos2::new(
            box_rect.right() + gap,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        ink,
    );
    changed
}

pub struct Column {
    pub title: &'static str,
    pub width: f32,
    pub left: bool,
}

pub struct TableRow {
    pub cells: Vec<String>,
    pub fg: Color32,
    pub bg: Option<Color32>,
    pub key: String,
}

pub struct TableOut {
    pub header: Option<usize>,
    pub clicked: Option<String>,
    pub double: Option<String>,
    pub context: Option<(String, Pos2)>,
    pub hovered: Option<String>,
}

/// Fixed-height, scrollable table with painted rows.
pub fn table(
    ui: &mut Ui,
    columns: &[Column],
    rows: &[TableRow],
    selected: &std::collections::BTreeSet<String>,
    sort_column: Option<usize>,
    sort_reverse: bool,
    height: f32,
    // Row that should be scrolled into view (keyboard navigation).
    scroll_to: Option<&str>,
) -> TableOut {
    let mut out = TableOut {
        header: None,
        clicked: None,
        double: None,
        context: None,
        hovered: None,
    };
    let total: f32 = columns.iter().map(|c| c.width).sum();
    let width = ui.available_width().max(total);
    let (head_rect, _) = ui.allocate_exact_size(Vec2::new(width, 26.0), Sense::hover());
    ui.painter().rect_filled(head_rect, 6.0, col("TREE_HEAD_BG"));
    let mut x = head_rect.left();
    for (index, column) in columns.iter().enumerate() {
        let rect = Rect::from_min_size(
            Pos2::new(x, head_rect.top()),
            Vec2::new(column.width, head_rect.height()),
        );
        let response = ui.interact(rect, Id::new(("th", index, head_rect.top() as i32)), Sense::click());
        let active = sort_column == Some(index);
        let label = if active {
            format!("{}  {}", column.title, if sort_reverse { "▼" } else { "▲" })
        } else {
            column.title.to_string()
        };
        let text_pos = if column.left {
            Pos2::new(rect.left() + 8.0, rect.center().y)
        } else {
            rect.center()
        };
        let align = if column.left { Align2::LEFT_CENTER } else { Align2::CENTER_CENTER };
        ui.painter().text(
            text_pos,
            align,
            label,
            font(8.3, true),
            if active { col("ACCENT") } else { col("FG_MUTED") },
        );
        if response.hovered() {
            ui.painter().rect_filled(rect, 4.0, theme::rgba("TREE_HEAD_HOVER", 120));
            if active || true {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if response.clicked() {
                out.header = Some(index);
            }
        }
        x += column.width;
    }

    let body_height = height.max(80.0);
    egui::ScrollArea::vertical()
        .id_salt("table-body")
        .max_height(body_height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_width(width);
            if rows.is_empty() {
                // The blank body is one big target so a right-click anywhere in
                // an empty list still opens the row context menu.
                let (rect, response) = ui.allocate_exact_size(
                    Vec2::new(width, (body_height - 8.0).max(80.0)),
                    Sense::click(),
                );
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    "Nothing to show yet.",
                    font(9.0, false),
                    col("FG_MUTED"),
                );
                if response.secondary_clicked() {
                    if let Some(pos) = response.interact_pointer_pos() {
                        out.context = Some((String::new(), pos));
                    }
                }
                return;
            }
            let mut last_bottom = ui.cursor().top();
            for row in rows {
                let (rect, response) = ui.allocate_exact_size(
                    Vec2::new(width, ROW_HEIGHT),
                    Sense::click(),
                );
                last_bottom = rect.bottom();
                let selected_row = selected.contains(&row.key);
                let fill = if selected_row {
                    col("TREE_SEL_BG")
                } else if let Some(bg) = row.bg {
                    bg
                } else if response.hovered() {
                    theme::rgba("TREE_HEAD_HOVER", 90)
                } else {
                    Color32::TRANSPARENT
                };
                if fill != Color32::TRANSPARENT {
                    ui.painter().rect_filled(rect, 5.0, fill);
                }
                if response.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    out.hovered = Some(row.key.clone());
                }
                let mut cell_x = rect.left();
                for (index, column) in columns.iter().enumerate() {
                    let cell = Rect::from_min_size(
                        Pos2::new(cell_x, rect.top()),
                        Vec2::new(column.width, rect.height()),
                    );
                    let text = row.cells.get(index).cloned().unwrap_or_default();
                    let color = if selected_row { col("FG") } else { row.fg };
                    let (pos, align) = if column.left {
                        (Pos2::new(cell.left() + 8.0, cell.center().y), Align2::LEFT_CENTER)
                    } else {
                        (cell.center(), Align2::CENTER_CENTER)
                    };
                    ui.painter().text(pos, align, text, font(8.9, false), color);
                    cell_x += column.width;
                }
                if scroll_to == Some(row.key.as_str()) {
                    ui.scroll_to_rect(rect, Some(Align::Center));
                }
                if response.clicked() {
                    out.clicked = Some(row.key.clone());
                }
                if response.double_clicked() {
                    out.double = Some(row.key.clone());
                }
                if response.secondary_clicked() {
                    if let Some(pos) = response.interact_pointer_pos() {
                        out.context = Some((row.key.clone(), pos));
                    }
                }
            }
            ui.add_space(4.0);
            // Blank space under the last row is still part of the list: a
            // right-click there opens the same menu as a row does.
            let clip = ui.clip_rect();
            let top = last_bottom.max(clip.top());
            if clip.bottom() - top > 6.0 {
                let area = Rect::from_min_max(Pos2::new(clip.left(), top), clip.right_bottom());
                let response = ui.interact(area, Id::new("table-blank"), Sense::click());
                if response.secondary_clicked() {
                    if let Some(pos) = response.interact_pointer_pos() {
                        out.context = Some((String::new(), pos));
                    }
                }
            }
        });
    out
}

/// Packet-loss graph mirroring the original painter.
pub fn graph(ui: &mut Ui, points: &[(usize, Option<f64>)], total: usize, height: f32) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let painter = ui.painter();
    painter.rect(rect, 12.0, col("GRAPH_BG"), Stroke::new(1.0_f32, col("BORDER")));
    let pad_l = 52.0;
    let pad_r = 18.0;
    let pad_t = 16.0;
    let pad_b = 28.0;
    let x0 = rect.left() + pad_l;
    let x1 = (rect.right() - pad_r).max(x0 + 10.0);
    let y0 = rect.top() + pad_t;
    let y1 = (rect.bottom() - pad_b).max(y0 + 10.0);

    let mut max_ms = 0.0f64;
    for (_, ms) in points {
        if let Some(ms) = ms {
            max_ms = max_ms.max(*ms);
        }
    }
    let max_ms = max_ms.max(50.0) * 1.25;

    for step in 0..5 {
        let y = y0 + (y1 - y0) * step as f32 / 4.0;
        painter.line_segment(
            [Pos2::new(x0, y), Pos2::new(x1, y)],
            Stroke::new(1.0_f32, col("GRAPH_GRID")),
        );
        painter.text(
            Pos2::new(rect.left() + 6.0, y),
            Align2::LEFT_CENTER,
            format!("{}ms", (max_ms * (4 - step) as f64 / 4.0) as i64),
            font(7.5, false),
            col("FG_MUTED"),
        );
    }
    painter.line_segment(
        [Pos2::new(x0, y1), Pos2::new(x1, y1)],
        Stroke::new(1.0_f32, col("GRAPH_AXIS")),
    );
    painter.text(
        Pos2::new(x0, y1 + 12.0),
        Align2::LEFT_CENTER,
        "0",
        font(7.5, false),
        col("FG_MUTED"),
    );
    painter.text(
        Pos2::new(x1, y1 + 12.0),
        Align2::RIGHT_CENTER,
        format!("{total} probes"),
        font(7.5, false),
        col("FG_MUTED"),
    );

    if points.is_empty() {
        // Centred on the plot, not on the y-axis: anchoring at x0 pushed the
        // sentence out past the left edge of the graph card.
        painter.text(
            Pos2::new((x0 + x1) / 2.0, (y0 + y1) / 2.0),
            Align2::CENTER_CENTER,
            "Run packet loss test to see graph",
            font(9.0, false),
            col("FG_MUTED"),
        );
        return;
    }

    let span = (total.max(1) - 1) as f32;
    let mut last_ok: Option<Pos2> = None;
    for (index, ms) in points {
        let x = x0 + (x1 - x0) * (*index as f32) / span.max(1.0);
        match ms {
            Some(ms) => {
                let y = y1 - (y1 - y0) * (*ms).min(max_ms) as f32 / max_ms as f32;
                let point = Pos2::new(x, y);
                if let Some(previous) = last_ok {
                    painter.line_segment(
                        [previous, point],
                        Stroke::new(2.0_f32, col("GRAPH_OK_LINE")),
                    );
                }
                painter.circle_filled(point, 2.6, col("GRAPH_OK"));
                last_ok = Some(point);
            }
            None => {
                let y = y1 - 6.0;
                let color = col("GRAPH_FAIL");
                painter.line_segment(
                    [Pos2::new(x - 3.0, y - 3.0), Pos2::new(x + 3.0, y + 3.0)],
                    Stroke::new(2.0_f32, color),
                );
                painter.line_segment(
                    [Pos2::new(x - 3.0, y + 3.0), Pos2::new(x + 3.0, y - 3.0)],
                    Stroke::new(2.0_f32, color),
                );
                last_ok = None;
            }
        }
    }
    painter.circle_filled(Pos2::new(x0 + 6.0, y0 + 6.0), 3.2, col("GRAPH_OK"));
    painter.text(
        Pos2::new(x0 + 16.0, y0 + 7.0),
        Align2::LEFT_CENTER,
        "Success",
        font(7.5, false),
        col("FG_MUTED"),
    );
    painter.text(
        Pos2::new(x1, y0 + 7.0),
        Align2::RIGHT_CENTER,
        "Failed ✕",
        font(7.5, false),
        col("GRAPH_FAIL"),
    );
}

pub type MenuAction = Box<dyn FnOnce(&mut crate::ui::app::App) + Send>;


pub struct PopupItem {
    pub kind: PopupKind,
}

pub enum PopupKind {
    Separator,
    Title(String),
    Entry {
        label: String,
        enabled: bool,
        checked: bool,
        /// Draw a real checkbox instead of a bare check mark (switches).
        checkbox: bool,
        danger: bool,
        action: Option<MenuAction>,
        /// Fly-out opened by hovering or clicking this row.
        submenu: Vec<PopupItem>,
    },
}

impl PopupItem {
    pub fn sep() -> PopupItem {
        PopupItem { kind: PopupKind::Separator }
    }

    pub fn title(text: &str) -> PopupItem {
        PopupItem { kind: PopupKind::Title(text.to_string()) }
    }

    pub fn item(
        label: &str,
        action: impl FnOnce(&mut crate::ui::app::App) + Send + 'static,
    ) -> PopupItem {
        PopupItem {
            kind: PopupKind::Entry {
                label: label.to_string(),
                enabled: true,
                checked: false,
                checkbox: false,
                danger: false,
                action: Some(Box::new(action)),
                submenu: Vec::new(),
            },
        }
    }

    /// Give this row a fly-out menu instead of an immediate action.
    pub fn submenu(mut self, items: Vec<PopupItem>) -> PopupItem {
        if let PopupKind::Entry { submenu, .. } = &mut self.kind {
            *submenu = items;
        }
        self
    }

    pub fn checked(mut self, value: bool) -> PopupItem {
        if let PopupKind::Entry { checked, .. } = &mut self.kind {
            *checked = value;
        }
        self
    }

    /// Mark this row as a checkbox: an outlined square, ticked when on.
    pub fn checkbox(mut self, value: bool) -> PopupItem {
        if let PopupKind::Entry {
            checked, checkbox, ..
        } = &mut self.kind
        {
            *checked = value;
            *checkbox = true;
        }
        self
    }

    pub fn danger(mut self) -> PopupItem {
        if let PopupKind::Entry { danger, .. } = &mut self.kind {
            *danger = true;
        }
        self
    }

    pub fn disabled(mut self) -> PopupItem {
        if let PopupKind::Entry { enabled, .. } = &mut self.kind {
            *enabled = false;
        }
        self
    }
}

pub struct Popup {
    pub pos: Pos2,
    pub items: Vec<PopupItem>,
    /// Frames this popup has been on screen; the click that opens it must not
    /// count as a click outside it.
    shown: u32,
    /// Index of the row whose fly-out is currently open.
    open_sub: Option<usize>,
    /// Top of that row, remembered so the fly-out keeps its place while the
    /// pointer travels across to it (a hover-only anchor dropped it instantly).
    sub_top: f32,
}

/// Neutral menu palette, shared by the pane and every fly-out.
/// Menu surface, border, hover band, divider, text and muted text. Taken from
/// the active palette so the menus belong to the theme like every other
/// surface, rather than being a neutral grey aside.
fn menu_colors() -> (Color32, Color32, Color32, Color32, Color32, Color32) {
    (
        col("BG_CARD"),
        col("BORDER"),
        col("BG_CARD_HL"),
        col("BORDER"),
        col("FG"),
        col("FG_MUTED"),
    )
}

/// Paints one menu row. Marks are drawn, never typed: the UI font has no
/// tick/checkbox glyphs and painted them as tofu. Returns the row rect.
#[allow(clippy::too_many_arguments)]
fn entry_row(
    ui: &mut Ui,
    text: &str,
    enabled: bool,
    checked: bool,
    checkbox: bool,
    danger: bool,
    ink: Color32,
    muted_ink: Color32,
    hover_fill: Color32,
    chevron: bool,
) -> (Response, Rect) {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 27.0), Sense::click());
    let color = if danger {
        col("RED")
    } else if enabled {
        ink
    } else {
        muted_ink
    };
    if response.hovered() && enabled {
        ui.painter().rect(rect, 4.0, hover_fill, Stroke::NONE);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let center = Pos2::new(rect.left() + 15.0, rect.center().y);
    let tick = |painter: &egui::Painter, c: Pos2, ink: Color32| {
        painter.line_segment(
            [Pos2::new(c.x - 3.3, c.y + 0.2), Pos2::new(c.x - 0.8, c.y + 2.7)],
            Stroke::new(1.6_f32, ink),
        );
        painter.line_segment(
            [Pos2::new(c.x - 0.8, c.y + 2.7), Pos2::new(c.x + 3.6, c.y - 2.9)],
            Stroke::new(1.6_f32, ink),
        );
    };
    if checkbox {
        let box_rect = Rect::from_center_size(center, Vec2::splat(10.5));
        ui.painter().rect(
            box_rect,
            3.0,
            if checked {
                col("ACCENT")
            } else {
                Color32::TRANSPARENT
            },
            Stroke::new(1.2_f32, if checked { col("ACCENT") } else { muted_ink }),
        );
        if checked {
            tick(ui.painter(), box_rect.center(), Color32::WHITE);
        }
    } else if checked {
        tick(ui.painter(), center, ink);
    }
    // A submenu row carries its chevron on the left, because its list opens to
    // the left: the arrow points the way the menu grows.
    let indent = if checked || checkbox {
        17.0
    } else if chevron {
        15.0
    } else {
        0.0
    };
    ui.painter().text(
        rect.left_center() + egui::vec2(13.0 + indent, 0.0),
        Align2::LEFT_CENTER,
        text,
        font(9.0, false),
        color,
    );
    if chevron {
        let c = Pos2::new(rect.left() + 12.0, rect.center().y);
        let painter = ui.painter();
        painter.line_segment(
            [Pos2::new(c.x + 2.0, c.y - 3.8), Pos2::new(c.x - 1.8, c.y)],
            Stroke::new(1.4_f32, muted_ink),
        );
        painter.line_segment(
            [Pos2::new(c.x - 1.8, c.y), Pos2::new(c.x + 2.0, c.y + 3.8)],
            Stroke::new(1.4_f32, muted_ink),
        );
    }
    (response, rect)
}

/// Width a popup menu needs for its widest row.
pub fn menu_width(ctx: &egui::Context, items: &[PopupItem]) -> f32 {
    let widest = items
        .iter()
        .filter_map(|item| match &item.kind {
            PopupKind::Entry { label, .. } => Some(label.clone()),
            PopupKind::Title(text) => Some(text.clone()),
            PopupKind::Separator => None,
        })
        .map(|text| {
            ctx.fonts(|fonts| {
                fonts
                    .layout_no_wrap(text, font(9.4, false), Color32::BLACK)
                    .size()
                    .x
            })
        })
        .fold(0.0_f32, f32::max);
    let chevron = items.iter().any(|item| {
        matches!(&item.kind, PopupKind::Entry { submenu, .. } if !submenu.is_empty())
    });
    (widest + 46.0 + if chevron { 14.0 } else { 0.0 }).clamp(142.0, 254.0)
}


impl Popup {
    pub fn new(pos: Pos2, items: Vec<PopupItem>) -> Popup {
        Popup {
            pos,
            items,
            shown: 0,
            open_sub: None,
            sub_top: 0.0,
        }
    }

    /// Draws the menu and returns true when it should close.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
    ) -> (bool, Option<Box<dyn FnOnce(&mut crate::ui::app::App) + Send>>) {
        let mut clicked_action: Option<MenuAction> = None;
        let mut close = false;
        let mut open_sub = self.open_sub;
        let mut sub_top = self.sub_top;
        let opened_this_frame = self.shown == 0;
        self.shown = self.shown.saturating_add(1);
        let width = menu_width(ctx, &self.items);
        let area = egui::Area::new(Id::new("popup-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(self.pos)
            .show(ctx, |ui| {
                let dark = theme::is_dark();
                // Menus wear a neutral surface in the Windows style instead of
                // the tinted card colour, so text contrast is the same in every
                // palette: charcoal on charcoal, paper on paper.
                let (surface, edge, hover_fill, divider, ink, muted_ink) = menu_colors();
                let frame = egui::Frame::none()
                    .fill(surface)
                    .stroke(Stroke::new(1.0_f32, edge))
                    .rounding(7.0)
                    .inner_margin(egui::Margin::symmetric(4.0, 4.0))
                    .shadow(egui::epaint::Shadow {
                        offset: egui::vec2(0.0, 4.0),
                        blur: 14.0,
                        spread: 0.0,
                        color: Color32::from_black_alpha(if dark { 140 } else { 36 }),
                    });
                frame.show(ui, |ui| {
                        ui.set_min_width(width);
                        ui.set_max_width(width);
                        ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
                        for (index, item) in self.items.iter_mut().enumerate() {
                            match &mut item.kind {
                                PopupKind::Separator => {
                                    let width = ui.available_width();
                                    let (rect, _) = ui
                                        .allocate_exact_size(Vec2::new(width, 7.0), Sense::hover());
                                    ui.painter().line_segment(
                                        [
                                            Pos2::new(rect.left() + 6.0, rect.center().y),
                                            Pos2::new(rect.right() - 6.0, rect.center().y),
                                        ],
                                        Stroke::new(1.0_f32, divider),
                                    );
                                }
                                PopupKind::Title(text) => {
                                    ui.add_space(2.0);
                                    let (rect, _) = ui.allocate_exact_size(
                                        Vec2::new(ui.available_width(), 18.0),
                                        Sense::hover(),
                                    );
                                    ui.painter().text(
                                        rect.left_center() + egui::vec2(13.0, 0.0),
                                        Align2::LEFT_CENTER,
                                        text,
                                        font(8.0, true),
                                        muted_ink,
                                    );
                                }
                                PopupKind::Entry {
                                    label: text,
                                    enabled,
                                    checked,
                                    checkbox,
                                    danger,
                                    action,
                                    submenu,
                                } => {
                                    let has_sub = !submenu.is_empty();
                                    let (response, rect) = entry_row(
                                        ui,
                                        text,
                                        *enabled,
                                        *checked,
                                        *checkbox,
                                        *danger,
                                        ink,
                                        muted_ink,
                                        hover_fill,
                                        has_sub,
                                    );
                                    if has_sub && response.hovered() && *enabled {
                                        open_sub = Some(index);
                                        sub_top = rect.top();
                                    } else if !has_sub && response.hovered() {
                                        open_sub = None;
                                    }
                                    if response.clicked() && *enabled {
                                        if has_sub {
                                            open_sub = Some(index);
                                            sub_top = rect.top();
                                        } else if action.is_some() {
                                            clicked_action = action.take();
                                            close = true;
                                        }
                                    }
                                }
                            }
                        }
                    });
            });

        self.open_sub = open_sub;
        self.sub_top = sub_top;
        let menu_rect = area.response.rect;
        let mut sub_rect: Option<Rect> = None;
        if let Some(index) = self.open_sub {
            let (surface, edge, hover_fill, divider, ink, muted_ink) = menu_colors();
            let child_width = match self.items.get(index).map(|item| &item.kind) {
                Some(PopupKind::Entry { submenu, .. }) if !submenu.is_empty() => {
                    menu_width(ctx, submenu)
                }
                _ => 0.0,
            };
            if child_width > 0.0 {
                // The list opens to the left of the menu, top aligned with its
                // row: the row carries its chevron on the left, so a leftward
                // fly-out reads naturally and stays well inside the window.
                let screen = ctx.screen_rect();
                let x = (menu_rect.left() + 4.0 - child_width).max(screen.left() + 4.0);
                let y = (self.sub_top - 5.0).clamp(screen.top() + 2.0, screen.bottom() - 60.0);
                let child = egui::Area::new(Id::new("popup-submenu"))
                    .order(egui::Order::Tooltip)
                    .fixed_pos(Pos2::new(x, y))
                    .show(ctx, |ui| {
                        let frame = egui::Frame::none()
                            .fill(surface)
                            .stroke(Stroke::new(1.0_f32, edge))
                            .rounding(7.0)
                            .inner_margin(egui::Margin::symmetric(4.0, 4.0))
                            .shadow(egui::epaint::Shadow {
                                offset: egui::vec2(0.0, 4.0),
                                blur: 14.0,
                                spread: 0.0,
                                color: Color32::from_black_alpha(if theme::is_dark() {
                                    140
                                } else {
                                    36
                                }),
                            });
                        let mut picked: Option<MenuAction> = None;
                        frame.show(ui, |ui| {
                            ui.set_width(child_width);
                            ui.spacing_mut().item_spacing = Vec2::new(0.0, 1.0);
                            if let Some(PopupKind::Entry { submenu, .. }) =
                                self.items.get_mut(index).map(|item| &mut item.kind)
                            {
                                for item in submenu.iter_mut() {
                                    match &mut item.kind {
                                        PopupKind::Separator => {
                                            let width = ui.available_width();
                                            let (rect, _) = ui.allocate_exact_size(
                                                Vec2::new(width, 7.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().line_segment(
                                                [
                                                    Pos2::new(rect.left() + 6.0, rect.center().y),
                                                    Pos2::new(rect.right() - 6.0, rect.center().y),
                                                ],
                                                Stroke::new(1.0_f32, divider),
                                            );
                                        }
                                        PopupKind::Title(text) => {
                                            let (rect, _) = ui.allocate_exact_size(
                                                Vec2::new(ui.available_width(), 18.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().text(
                                                rect.left_center() + egui::vec2(13.0, 0.0),
                                                Align2::LEFT_CENTER,
                                                text,
                                                font(8.0, true),
                                                muted_ink,
                                            );
                                        }
                                        PopupKind::Entry {
                                            label,
                                            enabled,
                                            checked,
                                            checkbox,
                                            danger,
                                            action,
                                            ..
                                        } => {
                                            let (response, _) = entry_row(
                                                ui,
                                                label,
                                                *enabled,
                                                *checked,
                                                *checkbox,
                                                *danger,
                                                ink,
                                                muted_ink,
                                                hover_fill,
                                                false,
                                            );
                                            if response.clicked() && *enabled && action.is_some()
                                            {
                                                picked = action.take();
                                            }
                                        }
                                    }
                                }
                            }
                        });
                        picked
                    });
                sub_rect = Some(child.response.rect);
                if let Some(action) = child.inner {
                    clicked_action = Some(action);
                    close = true;
                }
                // Leaving both the row and its fly-out folds the fly-out away;
                // hovering the fly-out itself keeps it open.
                let row_rect = Rect::from_min_size(
                    Pos2::new(menu_rect.left(), self.sub_top),
                    Vec2::new(menu_rect.width(), 27.0),
                );
                if let Some(pos) = ctx.pointer_latest_pos() {
                    let inside_child = sub_rect.map(|rect| rect.contains(pos)).unwrap_or(false);
                    if !row_rect.contains(pos) && !inside_child {
                        self.open_sub = None;
                    }
                }
            }
        }
        let pressed_outside = ctx.input(|input| {
            input.pointer.any_pressed()
                && input
                    .pointer
                    .interact_pos()
                    .map(|pos| {
                        !menu_rect.contains(pos)
                            && !sub_rect.map(|rect| rect.contains(pos)).unwrap_or(false)
                    })
                    .unwrap_or(false)
        });
        // Press and release can land in one frame (fast clicks); the press then
        // belongs to the button that opened the menu, not to "outside".
        if pressed_outside && !opened_this_frame {
            close = true;
        }
        (close, clicked_action)
    }
}

/// Small transient toast shown at the bottom of the window.
pub fn toast(ctx: &egui::Context, text: &str, kind: &str) {
    let color = theme::status_color(kind);
    egui::Area::new(Id::new("toast"))
        .order(egui::Order::Tooltip)
        .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -60.0))
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(col("BG_CARD"))
                .stroke(Stroke::new(1.0_f32, color))
                .rounding(10.0)
                .inner_margin(egui::Margin::symmetric(14.0, 8.0))
                .show(ui, |ui| {
                    ui.label(RichText::new(text).font(font(9.0, false)).color(color));
                });
        });
}

/// Font helper for headings inside dialogs.
pub fn dialog_title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(font(10.5, true)).color(col("FG")));
}

pub fn status_pill(ui: &mut Ui, text: &str, kind: &str) {
    let color = theme::status_color(kind);
    let galley = ui.painter().layout_no_wrap(
        text.to_string(),
        font(8.6, true),
        color,
    );
    let desired = Vec2::new(
        (galley.size().x + 22.0).max(74.0),
        24.0,
    );
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    ui.painter().rect_filled(rect, 12.0, col("BG_CARD_HL"));
    ui.painter().galley(
        rect.center() - galley.size() / 2.0,
        galley,
        color,
    );
}

/// Keep Align referenced so the column helper stays honest about alignment.
pub const _ALIGN: Align = Align::Min;

pub fn font_for(size: f32, bold: bool) -> FontId {
    font(size, bold)
}
