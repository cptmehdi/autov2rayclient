//! Runtime theme state: palette lookup, fonts and egui visuals.

use std::sync::Mutex;

use eframe::egui::{self, Color32, FontFamily, FontId, Stroke, TextStyle};

use crate::storage::{get_bool, get_str, set_setting};
use crate::themes;

#[allow(unused_imports)]
use crate::sys::reg_get_dword;

pub const UI_FAMILY: &str = "ui";
pub const DISPLAY_FAMILY: &str = "display";
pub const MONO_FAMILY: &str = "mono";
pub const ICON_FAMILY: &str = "icons";

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

#[derive(Clone)]
pub struct ThemeState {
    pub pack: String,
    pub dark: bool,
}

static STATE: Mutex<ThemeState> = Mutex::new(ThemeState {
    pack: String::new(),
    dark: false,
});

fn lock() -> std::sync::MutexGuard<'static, ThemeState> {
    STATE.lock().unwrap()
}

pub fn system_dark() -> bool {
    crate::sys::reg_get_dword(PERSONALIZE, "AppsUseLightTheme")
        .map(|value| value == 0)
        .unwrap_or(false)
}

/// Read pack + light/dark choice from settings (honouring follow-system).
pub fn load_saved() {
    let mut name = get_str("theme_name");
    if themes::pack(&name).is_none() {
        name = "sepia".to_string();
    }
    let mut dark = get_bool("dark_mode");
    if get_bool("follow_system_theme") {
        dark = system_dark();
        set_setting("dark_mode", serde_json::json!(dark));
    }
    let mut state = lock();
    state.pack = name;
    state.dark = dark;
}

pub fn is_dark() -> bool {
    lock().dark
}

pub fn pack_name() -> String {
    lock().pack.clone()
}

pub fn set_theme(name: Option<&str>, dark: Option<bool>) {
    let mut state = lock();
    if let Some(name) = name {
        if themes::pack(name).is_some() {
            state.pack = name.to_string();
        }
    }
    if let Some(dark) = dark {
        state.dark = dark;
    }
}

pub fn toggle_dark() {
    let dark = !is_dark();
    set_theme(None, Some(dark));
    crate::storage::set_setting("dark_mode", serde_json::json!(dark));
    if get_bool("follow_system_theme") {
        crate::storage::set_setting("follow_system_theme", serde_json::json!(false));
    }
    crate::storage::persist_settings();
}

/// Persist a pack choice.
pub fn persist_theme(name: &str, dark: bool) {
    crate::storage::set_setting("theme_name", serde_json::json!(name));
    crate::storage::set_setting("dark_mode", serde_json::json!(dark));
    crate::storage::set_setting("follow_system_theme", serde_json::json!(false));
    set_theme(Some(name), Some(dark));
    crate::storage::persist_settings();
}

pub fn hex(text: &str) -> Color32 {
    let value = text.trim_start_matches('#');
    let value = if value.len() == 3 {
        value.chars().flat_map(|c| [c, c]).collect::<String>()
    } else {
        value.to_string()
    };
    if value.len() < 6 {
        return Color32::BLACK;
    }
    let parse = |range: std::ops::Range<usize>| {
        u8::from_str_radix(&value[range], 16).unwrap_or(0)
    };
    // Palettes may use #rrggbbaa for translucent surfaces.
    if value.len() >= 8 {
        Color32::from_rgba_unmultiplied(parse(0..2), parse(2..4), parse(4..6), parse(6..8))
    } else {
        Color32::from_rgb(parse(0..2), parse(2..4), parse(4..6))
    }
}

/// The active colour for *key*.
pub fn col(key: &str) -> Color32 {
    let state = lock();
    let palette = themes::palette(&state.pack, state.dark);
    hex(palette.hex(key))
}

pub fn rgba(key: &str, alpha: u8) -> Color32 {
    let base = col(key);
    Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), alpha)
}

/// Fill for the app's panels.
pub fn panel_fill() -> Color32 {
    col("BG")
}

pub fn mix(first: Color32, second: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let blend = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    Color32::from_rgb(
        blend(first.r(), second.r()),
        blend(first.g(), second.g()),
        blend(first.b(), second.b()),
    )
}

pub fn status_color(kind: &str) -> Color32 {
    match kind {
        "ok" => col("GREEN"),
        "error" => col("RED"),
        "warn" => col("YELLOW"),
        "accent" => col("ACCENT"),
        _ => col("FG_MUTED"),
    }
}

/// Point sizes in the original app; egui works in pixels at 96 dpi.
fn px(size_pt: f32) -> f32 {
    (size_pt.max(6.0) * 4.0 / 3.0).round()
}

pub fn font(size: f32, bold: bool) -> FontId {
    FontId::new(
        px(size),
        FontFamily::Name(if bold { "ui-bold" } else { UI_FAMILY }.into()),
    )
}

pub fn display(size: f32) -> FontId {
    FontId::new(px(size), FontFamily::Name(DISPLAY_FAMILY.into()))
}

pub fn mono(size: f32) -> FontId {
    FontId::new(px(size), FontFamily::Name(MONO_FAMILY.into()))
}

pub fn icon(size: f32) -> FontId {
    FontId::new(px(size), FontFamily::Name(ICON_FAMILY.into()))
}

fn load_font(path: &str) -> Option<Vec<u8>> {
    let full = format!(r"C:\Windows\Fonts\{path}");
    std::fs::read(full).ok()
}

/// Register the Segoe UI Variable / Fluent Icons / mono faces.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let ui = load_font("SegUIVar.ttf");
    // Segoe UI Variable carries no dingbats, so ✓ ☑ ◂ ← ✕ all painted as tofu.
    let symbols = load_font("seguisym.ttf");
    let icons = load_font("SegoeIcons.ttf");
    let mono = load_font("consola.ttf").or_else(|| load_font("cour.ttf"));

    let mut family = |name: &str, data: Vec<u8>| {
        fonts
            .font_data
            .insert(name.to_string(), egui::FontData::from_owned(data).into());
    };
    if let Some(data) = ui.clone() {
        family("segui", data);
    }
    if let Some(data) = symbols {
        family("segui-symbol", data);
    }
    if let Some(data) = mono {
        family("consola", data);
    }
    if let Some(data) = icons {
        family("fluent-icons", data);
    }

    let mut regular: Vec<String> = Vec::new();
    if fonts.font_data.contains_key("segui") {
        regular.push("segui".to_string());
    }
    if fonts.font_data.contains_key("segui-symbol") {
        regular.push("segui-symbol".to_string());
    }
    for name in [UI_FAMILY, DISPLAY_FAMILY, "ui-bold"] {
        let mut list = regular.clone();
        list.extend(
            fonts
                .families
                .get(&FontFamily::Proportional)
                .cloned()
                .unwrap_or_default(),
        );
        fonts
            .families
            .insert(FontFamily::Name(name.into()), list);
    }
    let mono_list = if fonts.font_data.contains_key("consola") {
        vec!["consola".to_string()]
    } else {
        fonts
            .families
            .get(&FontFamily::Monospace)
            .cloned()
            .unwrap_or_default()
    };
    fonts
        .families
        .insert(FontFamily::Name(MONO_FAMILY.into()), mono_list);
    let icon_list = if fonts.font_data.contains_key("fluent-icons") {
        vec!["fluent-icons".to_string()]
    } else {
        fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default()
    };
    fonts
        .families
        .insert(FontFamily::Name(ICON_FAMILY.into()), icon_list);
    ctx.set_fonts(fonts);
}

/// Apply the active palette to egui's widget visuals.
pub fn apply(ctx: &egui::Context) {
    let mut visuals = if is_dark() {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    let bg = col("BG");
    let card = col("BG_CARD");
    let fg = col("FG");
    let muted = col("FG_MUTED");
    let accent = col("ACCENT");
    let accent_hl = col("ACCENT_HL");
    let border = col("BORDER");

    visuals.override_text_color = Some(fg);
    visuals.panel_fill = bg;
    visuals.window_fill = card;
    // Dialog title bars take visuals.widgets.open.weak_bg_fill, which is a
    // hard-coded gray in the built-in themes and clashes with every pack.
    visuals.widgets.open.weak_bg_fill = card;
    visuals.widgets.open.bg_fill = card;
    visuals.extreme_bg_color = col("LOG_BG");
    visuals.faint_bg_color = col("TREE_HEAD_BG");
    visuals.window_stroke = Stroke::new(1.0_f32, border);
    visuals.selection.bg_fill = col("TREE_SEL_BG_STRONG");
    visuals.selection.stroke = Stroke::new(1.0_f32, accent);
    visuals.hyperlink_color = accent;
    visuals.widgets.noninteractive.bg_fill = card;
    visuals.widgets.noninteractive.weak_bg_fill = card;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, fg);
    visuals.widgets.inactive.bg_fill = mix(card, fg, 0.04);
    visuals.widgets.inactive.weak_bg_fill = mix(card, fg, 0.04);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, fg);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, border);
    visuals.widgets.hovered.bg_fill = mix(card, accent, 0.12);
    visuals.widgets.hovered.weak_bg_fill = mix(card, accent, 0.12);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, fg);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, accent_hl);
    visuals.widgets.active.bg_fill = mix(card, accent, 0.20);
    visuals.widgets.active.weak_bg_fill = mix(card, accent, 0.20);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, accent);
    visuals.widgets.open.bg_fill = card;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, accent);
    let _ = (muted, bg);
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.text_styles = [
        (TextStyle::Heading, display(15.0)),
        (TextStyle::Body, font(9.6, false)),
        (TextStyle::Button, font(9.2, false)),
        (TextStyle::Small, font(8.4, false)),
        (TextStyle::Monospace, mono(8.8)),
    ]
    .into();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size.y = 26.0;
    style.visuals.window_rounding = egui::Rounding::same(10.0);
    style.visuals.menu_rounding = egui::Rounding::same(8.0);
    // Snappier hover/press feedback than egui's default 0.08 s ramp feels
    // laggy at this window size.
    style.animation_time = 0.12;
    ctx.set_style(style);
    // Tighter edge feathering keeps hairlines and rounded corners crisp on the
    // 1x-and-up DPI this app targets, instead of the default 1 px blur.
    ctx.tessellation_options_mut(|options| {
        options.feathering_size_in_pixels = 0.6;
    });
}