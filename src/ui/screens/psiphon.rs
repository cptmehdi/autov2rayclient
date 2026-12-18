//! Psiphon screen: region, mode and upstream proxy.

use eframe::egui::{self, Vec2};

use crate::config::PSIPHON_REGIONS;
use crate::psiphon::{upstream_alive, upstream_label};
use crate::state::{psiphon_region, set_psiphon_region};
use crate::storage::{get_str, save_settings, set_setting, settings_snapshot, load_saved_configs};
use crate::theme::col;
use crate::ui::app::{App, Screen};
use crate::ui::widgets;
use crate::ui_bridge;

pub struct PsiphonState {
    pub region_index: usize,
    pub mode_index: usize,
    pub upstream_text: String,
    pub status: (String, String),
    pub error: Option<String>,
}

impl Default for PsiphonState {
    fn default() -> Self {
        let region = psiphon_region();
        let region_index = PSIPHON_REGIONS
            .iter()
            .position(|(_, code)| *code == region)
            .unwrap_or(0);
        set_psiphon_region(PSIPHON_REGIONS[region_index].1.to_string());
        let mode = get_str("psiphon_mode").to_lowercase();
        PsiphonState {
            region_index,
            mode_index: match mode.as_str() {
                "game" | "tunnel" => 1,
                _ => 0,
            },
            upstream_text: get_str("psiphon_upstream_proxy"),
            status: (String::new(), "muted".to_string()),
            error: None,
        }
    }
}

impl PsiphonState {
    pub fn refresh_status(&mut self) {
        if let Some(error) = self.error.take() {
            self.status = (error, "error".to_string());
            return;
        }
        if upstream_alive() {
            let name = upstream_label().unwrap_or_else(|| "config".to_string());
            self.status = (
                format!(
                    "Active upstream Xray running ({name}) on 127.0.0.1:{}",
                    crate::config::HTTP_PORT
                ),
                "ok".to_string(),
            );
        } else if self.status.1 == "ok" {
            self.status = (String::new(), "muted".to_string());
        }
    }
}

pub fn draw(app: &mut App, ui: &mut egui::Ui) {
    app.set_footer("Psiphon");
    widgets::header_row(ui, "Psiphon", "Launch the Psiphon tunnel core");

    let mut connect = false;
    let mut back = false;
    let mut pick = false;
    let mut clear = false;

    widgets::card_frame()
        .inner_margin(egui::Margin::symmetric(18.0, 14.0))
        .show(ui, |ui| {
            widgets::wrapped(
                ui,
                "Connect through Psiphon tunnel core. Psiphon finds its own entry nodes and \
                 does not use the subscription configs.\n\nProxy routes only applications that \
                 use the Windows system proxy. Tunnel routes all system traffic through a \
                 sing-box TUN interface and needs administrator privileges; it is tuned for \
                 online games (small MTU, local network bypassed, UDP sent direct).",
                10.0,
                col("FG"),
            );
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                widgets::label(ui, "Exit country:", 9.5, col("FG"));
                let labels: Vec<&str> = PSIPHON_REGIONS.iter().map(|(name, _)| *name).collect();
                if widgets::combo_with_flags(ui, "psiphon-region", &labels, &mut app.psiphon.region_index, 250.0,
                    |i| PSIPHON_REGIONS.get(i).map_or("", |region| region.1))
                {
                    set_psiphon_region(PSIPHON_REGIONS[app.psiphon.region_index].1.to_string());
                }
            });
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                widgets::label(ui, "Connection mode:", 9.5, col("FG"));
                let modes = ["Proxy (Windows system proxy)", "Tunnel (system-wide TUN)"];
                if widgets::combo(ui, "psiphon-mode", &modes, &mut app.psiphon.mode_index, 300.0) {
                    let value = match app.psiphon.mode_index {
                        1 => "tunnel",
                        _ => "proxy",
                    };
                    set_setting("psiphon_mode", serde_json::json!(value));
                    let _ = save_settings(settings_snapshot());
                }
            });
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                widgets::label(ui, "Upstream proxy (optional):", 9.5, col("FG"));
                let width = (ui.available_width() - 6.0).max(120.0);
                let response = widgets::text_edit(
                    ui,
                    "psiphon-upstream",
                    &mut app.psiphon.upstream_text,
                    width,
                    "http://host:port  ·  socks5://host:port",
                );
                if response.lost_focus() {
                    set_setting(
                        "psiphon_upstream_proxy",
                        serde_json::json!(app.psiphon.upstream_text.trim()),
                    );
                    let _ = save_settings(settings_snapshot());
                }
            });
            widgets::hint(
                ui,
                "Route Psiphon's own connection through a proxy. Formats: http://host:port · \
                 socks5://host:port · http://user:pass@host:port. Leave empty to connect directly.",
            );
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                widgets::muted(ui, "Or launch a saved config as upstream:", 8.5);
                if widgets::button(ui, "Pick config…", widgets::Variant::Normal, true).clicked() {
                    pick = true;
                }
                if widgets::button(ui, "Clear", widgets::Variant::Normal, true).clicked() {
                    clear = true;
                }
            });

            let (text, kind) = app.psiphon.status.clone();
            if !text.is_empty() {
                widgets::wrapped(ui, &text, 8.3, crate::theme::status_color(&kind));
            }
        });

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if widgets::button(ui, "← Back", widgets::Variant::Normal, true).clicked() {
            back = true;
        }
        // Navigation left, actions flush right - every screen's action row.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::primary_button(ui, "Connect", true).clicked() {
                connect = true;
            }
        });
    });
    let _ = Vec2::ZERO;

    if pick {
        if load_saved_configs().is_empty() {
            app.psiphon.status = (
                "No saved configs. Run Scan & Connect, then save a config first.".to_string(),
                "warn".to_string(),
            );
        } else {
            app.upstream.begin_pick();
            app.screen = Screen::Upstream;
            app.set_status("Pick upstream config", "accent");
        }
    }
    if clear {
        crate::psiphon::stop_psiphon_upstream();
        set_setting("psiphon_upstream_proxy", serde_json::json!(""));
        let _ = save_settings(settings_snapshot());
        app.psiphon.upstream_text.clear();
        app.psiphon.refresh_status();
    }
    if connect {
        let upstream = app.psiphon.upstream_text.clone();
        app.start_psiphon(upstream);
    }
    if back {
        crate::psiphon::stop_psiphon_upstream();
        if get_str("psiphon_upstream_proxy") == format!("http://127.0.0.1:{}", crate::config::HTTP_PORT)
        {
            set_setting("psiphon_upstream_proxy", serde_json::json!(""));
            let _ = save_settings(settings_snapshot());
        }
        app.show_main_menu();
    }
}

/// Launch a saved config as the upstream Xray instance (called by the picker).
pub fn start_upstream(app: &mut App, link: &str) {
    let (name, outbound) = match crate::parse::parse(link) {
        Ok(value) => value,
        Err(err) => {
            app.psiphon.error = Some(format!("Parse error: {err}"));
            app.screen = Screen::Psiphon;
            app.psiphon.refresh_status();
            return;
        }
    };
    crate::psiphon::stop_psiphon_upstream();
    app.show_connecting_popup_uncancellable(&format!("Launching Xray ({name})…"));
    app.screen = Screen::Psiphon;
    let server = crate::model::Server::from((name, outbound, link.to_string()));
    std::thread::Builder::new()
        .name("ui-psiphon-upstream".to_string())
        .spawn(move || {
            let (process, message) = crate::psiphon::launch_psiphon_upstream_xray(&server);
            let ok = process.is_some();
            if let Some(process) = process {
                crate::state::set_psiphon_upstream(Some(process));
                crate::state::set_psiphon_upstream_name(Some(server.0.clone()));
                let url = format!("http://127.0.0.1:{}", crate::config::HTTP_PORT);
                crate::storage::set_setting("psiphon_upstream_proxy", serde_json::json!(url));
                let _ = crate::storage::save_settings(crate::storage::settings_snapshot());
            }
            ui_bridge::post(move |app: &mut App| {
                app.close_connecting_popup();
                app.psiphon.upstream_text = if ok {
                    format!("http://127.0.0.1:{}", crate::config::HTTP_PORT)
                } else {
                    app.psiphon.upstream_text.clone()
                };
                app.psiphon.error = if ok { None } else { Some(message) };
                app.psiphon.refresh_status();
            });
        })
        .ok();
}
