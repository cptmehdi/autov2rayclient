//! Main menu screen with the public-IP card.

use std::time::{Duration, Instant};

use eframe::egui::{self, Pos2, Rect, Sense, Vec2};

use crate::net::{query_ip_info, IpInfo};
use crate::theme::{self, col};
use crate::ui::app::{App, Screen};
use crate::ui::widgets;
use crate::ui_bridge;

#[derive(Default)]
pub struct MainMenuState {
    pub info: Option<IpInfo>,
    pub busy: bool,
    pub checked: Option<Instant>,
    pub details: String,
}

pub fn draw(app: &mut App, ui: &mut egui::Ui) {
    app.set_footer("Select a mode to continue");
    widgets::display(ui, "What would you like to do?", 20.0, col("FG"));
    widgets::wrapped(
        ui,
        "Connect securely, check your public IP, or tune your network.",
        9.5,
        col("FG_MUTED"),
    );
    ui.add_space(6.0);

    if app.menu.checked.is_none() && !app.menu.busy {
        spawn_ip_refresh(app);
    } else if !app.menu.busy
        && app
            .menu
            .checked
            .map(|when| when.elapsed() > Duration::from_secs(60))
            .unwrap_or(false)
    {
        spawn_ip_refresh(app);
    }

    ip_card(app, ui);
    ui.add_space(8.0);

    let width = ui.available_width();
    let spacing = 12.0;
    let tile_height = 124.0;
    let cards = cards();
    let mut index = 0;
    while index < cards.len() {
        let count = (cards.len() - index).min(3);
        // A lone card on the last row spans the whole width instead of leaving
        // a ragged gap under the three-column grid.
        let tile_width = if count == 1 {
            width
        } else {
            (width - spacing * (count as f32 - 1.0)) / count as f32
        };
        let tile = Vec2::new(tile_width, tile_height);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            for (glyph, title, desc, action) in &cards[index..index + count] {
                let response = widgets::card_tile(ui, *glyph, title, desc, tile);
                if response.clicked() {
                    apply_action(app, *action);
                }
            }
        });
        index += count;
        if index < cards.len() {
            ui.add_space(spacing);
        }
    }
}

fn ip_card(app: &mut App, ui: &mut egui::Ui) {
    let full = ui.available_width();
    widgets::card_frame()
        .inner_margin(egui::Margin::symmetric(14.0, 10.0))
        .show(ui, |ui| {
            // Frame::show sizes to its content, so pin the inner width to the
            // full column: the card must line up with the tile grid below.
            ui.set_min_width((full - 30.0).max(0.0));
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(64.0), Sense::hover());
                let code = app
                    .menu
                    .info
                    .as_ref()
                    .and_then(|info| info.country_code.clone())
                    .map(|code| code.trim().to_uppercase())
                    .filter(|code| code.len() == 2 && code.chars().all(|c| c.is_ascii_alphabetic()))
                    .unwrap_or_else(|| "IP".to_string());
                let accent = code != "IP";
                if !accent || !crate::ui::flags::paint(ui.painter(), rect, &code) {
                    widgets::badge(ui.painter(), rect, &code, accent);
                }
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    widgets::label_bold(ui, "YOUR PUBLIC IP", 8.0, col("FG_MUTED"));
                    let ip_text = match &app.menu.info {
                        Some(info) => info.ip.clone(),
                        None if app.menu.busy => "Checking your IP address…".to_string(),
                        None => "Public IP unavailable".to_string(),
                    };
                    widgets::display(ui, &ip_text, 14.5, col("FG"));
                    widgets::wrapped(ui, &app.menu.details, 8.5, col("FG_MUTED"));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let refresh = ui.add_enabled_ui(!app.menu.busy, |ui| {
                        widgets::button(ui, "↻  Refresh", widgets::Variant::Normal, true)
                    });
                    if refresh.inner.clicked() {
                        spawn_ip_refresh(app);
                    }
                });
            });
        });
}


fn spawn_ip_refresh(app: &mut App) {
    app.menu.busy = true;
    app.menu.details = "Trying multiple public-IP providers…".to_string();
    std::thread::Builder::new()
        .name("ui-ip-refresh".to_string())
        .spawn(|| {
            let info = query_ip_info(None);
            ui_bridge::post(move |app: &mut App| {
                app.menu.busy = false;
                app.menu.checked = Some(Instant::now());
                app.menu.details = match &info {
                    Some(info) => {
                        let mut parts: Vec<String> = Vec::new();
                        if let Some(country) = info
                            .country
                            .clone()
                            .or_else(|| info.country_code.clone())
                            .filter(|value| !value.is_empty())
                        {
                            parts.push(country);
                        }
                        if let Some(city) = info.city.clone().filter(|v| !v.is_empty()) {
                            parts.push(city);
                        }
                        if let Some(isp) = info.isp.clone().filter(|v| !v.is_empty()) {
                            parts.push(isp);
                        }
                        if parts.is_empty() {
                            "Public IP detected".to_string()
                        } else {
                            parts.join("  ·  ")
                        }
                    }
                    None => "Check your internet connection, then refresh.".to_string(),
                };
                app.menu.info = info;
            });
        })
        .ok();
    let _ = (Pos2::new(0.0, 0.0), Rect::NOTHING, theme::is_dark);
}

#[derive(Clone, Copy)]
enum Action {
    Scan,
    Psiphon,
    Saved,
    Aether,
    Dns,
    Updates,
}

fn cards() -> Vec<(crate::ui::emoji::Emoji, &'static str, &'static str, Action)> {
    use crate::ui::emoji::Emoji;
    vec![
        (
            Emoji::Scan,
            "Scan & Connect",
            "Manage the pool, scan, import, connect",
            Action::Scan,
        ),
        (
            Emoji::Lock,
            "Psiphon",
            "Launch Psiphon and connect",
            Action::Psiphon,
        ),
        (
            Emoji::Save,
            "Saved",
            "Manage and connect saved configs",
            Action::Saved,
        ),
        (
            Emoji::Cloud,
            "Aether",
            "Free WARP tunnel over WireGuard",
            Action::Aether,
        ),
        (
            Emoji::Globe,
            "DNS",
            "Measure and choose DNS providers",
            Action::Dns,
        ),
        (
            Emoji::Update,
            "Updates",
            "Check Xray, sing-box and Psiphon",
            Action::Updates,
        ),
    ]
}

fn apply_action(app: &mut App, action: Action) {
    match action {
        Action::Scan => app.choose_scan(),
        Action::Saved => app.choose_saved(),
        Action::Psiphon => app.show_psiphon_screen(),
        Action::Aether => app.show_aether_screen(),
        Action::Dns => app.show_dns_screen(),
        Action::Updates => app.show_updates_screen(),
    }
}

/// Keep the screen enum referenced for the router's sake.
pub const _SCREEN_HINT: Screen = Screen::Main;
