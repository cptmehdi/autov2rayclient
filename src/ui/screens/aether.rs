//! Aether screen: free WARP tunnel over WireGuard with a local SOCKS5 proxy.

use eframe::egui::{self, Vec2};

use crate::storage::{get_str, save_settings, set_setting, settings_snapshot};
use crate::theme::col;
use crate::ui::app::App;
use crate::ui::widgets;

pub struct AetherState {
    pub mode_index: usize,
}

impl Default for AetherState {
    fn default() -> Self {
        let mode = get_str("aether_mode").to_lowercase();
        AetherState {
            mode_index: if mode == "tunnel" { 1 } else { 0 },
        }
    }
}

impl AetherState {
    pub fn describe(&self) -> String {
        if crate::aether::installed() {
            "aether.exe is installed. The first connection registers a free WARP \
             device and keeps its identity in assets/aether.toml."
                .to_string()
        } else {
            format!(
                "aether.exe is missing. Put it in:\n{}",
                crate::state::assets().display()
            )
        }
    }
}

pub fn draw(app: &mut App, ui: &mut egui::Ui) {
    app.set_footer("Aether");
    widgets::header_row(ui, "Aether", "Free WARP tunnel over WireGuard");

    let mut connect = false;
    let mut back = false;

    widgets::card_frame()
        .inner_margin(egui::Margin::symmetric(18.0, 14.0))
        .show(ui, |ui| {
            widgets::wrapped(
                ui,
                "Aether is a userspace WARP client that needs no account or driver. It \
                 finds a reachable Cloudflare edge, builds an encrypted WireGuard tunnel, \
                 and serves a local SOCKS5 proxy. The first connection registers an \
                 anonymous device with Cloudflare and saves its identity locally.\n\n\
                 Proxy routes only applications that use the Windows system proxy. Tunnel \
                 routes all system traffic through a TUN interface and needs administrator \
                 privileges.",
                10.0,
                col("FG"),
            );
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                widgets::label(ui, "Device:", 9.5, col("FG"));
                let installed = crate::aether::installed();
                widgets::wrapped(
                    ui,
                    &app.aether.describe(),
                    8.5,
                    if installed { col("GREEN") } else { col("RED") },
                );
            });
            ui.add_space(4.0);

            ui.horizontal(|ui| {
                widgets::label(ui, "Connection mode:", 9.5, col("FG"));
                let modes = ["Proxy (Windows system proxy)", "Tunnel (system-wide TUN)"];
                if widgets::combo(ui, "aether-mode", &modes, &mut app.aether.mode_index, 270.0) {
                    let value = if app.aether.mode_index == 1 { "tunnel" } else { "proxy" };
                    set_setting("aether_mode", serde_json::json!(value));
                    let _ = save_settings(settings_snapshot());
                }
            });
        });

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if widgets::button(ui, "← Back", widgets::Variant::Normal, true).clicked() {
            back = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_enabled_ui(crate::aether::installed(), |ui| {
                if widgets::primary_button(ui, "Connect", true).clicked() {
                    connect = true;
                }
            });
        });
    });
    let _ = Vec2::ZERO;

    if connect {
        app.start_aether();
    }
    if back {
        app.show_main_menu();
    }
}
