//! Connected screen: live stats and the packet-loss graph.

use eframe::egui::{self, Sense, Vec2};

use crate::net::show_connected_ip;
use crate::state::{
    COPY_NOW, DISCONNECT_NOW, REALDELAY_NOW, SAVE_NOW, SPEED_NOW, TEST_NOW, YOUTUBE_NOW,
};
use crate::theme::col;
use crate::ui::app::App;
use crate::ui::widgets;
use crate::ui_bridge;

pub struct ConnectedState {
    pub name: String,
    pub is_tun: bool,
    pub results: (String, String),
    pub graph: Vec<(usize, Option<f64>)>,
    pub graph_total: usize,
    pub graph_state: String,
    pub ip_text: String,
    pub location: String,
    country_code: Option<String>,
    session: u64,
    ip_fetched: bool,
    stats: (f64, f64),
}

impl Default for ConnectedState {
    fn default() -> Self {
        ConnectedState {
            name: String::new(),
            is_tun: false,
            results: (
                "Ready. Use the action buttons below.".to_string(),
                "muted".to_string(),
            ),
            graph: Vec::new(),
            graph_total: 100,
            graph_state: "idle".to_string(),
            ip_text: "Fetching exit IP…".to_string(),
            location: "Location: —".to_string(),
            country_code: None,
            session: 0,
            ip_fetched: false,
            stats: (0.0, 0.0),
        }
    }
}

impl ConnectedState {
    pub fn reset(&mut self, name: String, is_tun: bool) {
        self.name = if name.is_empty() { "—".to_string() } else { name };
        self.is_tun = is_tun;
        self.results = (
            "Ready. Use the action buttons below.".to_string(),
            "muted".to_string(),
        );
        self.graph.clear();
        self.graph_total = 100;
        self.graph_state = "idle".to_string();
        self.ip_fetched = false;
        self.session = self.session.wrapping_add(1);
        self.country_code = None;
        self.location = "Location: —".to_string();
        self.ip_text = "Fetching exit IP…".to_string();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnect_drops_previous_exit_country() {
        let mut conn = ConnectedState::default();
        conn.reset("first".into(), false);
        let first = conn.session;
        conn.country_code = Some("DE".into());
        conn.location = "Location: Germany".into();
        conn.ip_fetched = true;
        conn.reset("second".into(), true);
        assert!(conn.country_code.is_none());
        assert!(!conn.location.contains("Germany"));
        assert!(!conn.ip_fetched);
        assert_ne!(conn.session, first);
    }
}

/// Flag plus exit location, on one line.
///
/// The flag only takes space when one really exists, and the text wraps in
/// whatever width is left: an unknown country code used to leave an empty
/// square that pushed the location sideways, and a long ISP name used to run
/// straight out of the card.
fn location_row(ui: &mut egui::Ui, code: Option<&str>, location: &str) {
    ui.horizontal(|ui| {
        if let Some(code) = code.filter(|code| crate::ui::flags::known(code)) {
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            if crate::ui::flags::paint(ui.painter(), rect, code) {
                response.on_hover_text(code.to_uppercase());
            }
        }
        ui.add(
            egui::Label::new(
                egui::RichText::new(location)
                    .font(crate::theme::font(8.5, false))
                    .color(col("FG_MUTED")),
            )
            .wrap(),
        );
    });
}

pub fn draw(app: &mut App, ui: &mut egui::Ui) {
    app.set_footer(&format!("Connected · {}", app.conn.name));
    let name = app.conn.name.clone();
    let is_tun = app.conn.is_tun;

    let (up, down) = crate::state::stats_rate();
    app.conn.stats = (up, down);
    // Reserved against the bottom edge first, so the live rates stay on screen
    // whatever the cards above need.
    egui::TopBottomPanel::bottom("connected-rates")
        .show_separator_line(false)
        .frame(egui::Frame::none().inner_margin(egui::Margin {
            left: 0.0,
            right: 0.0,
            top: 6.0,
            bottom: 0.0,
        }))
        .show_inside(ui, |ui| {
            widgets::muted(
                ui,
                &format!(
                    "↑ {:.1} KB/s   ↓ {:.1} KB/s",
                    up / 1024.0,
                    down / 1024.0
                ),
                8.5,
            );
        });

    // The body scrolls: a long server name, a wrapped location and a two-line
    // status add more height than the fixed window has, which used to cut the
    // action tiles off the bottom edge.
    egui::ScrollArea::vertical()
        .id_salt("connected-body")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // Frame::show sizes a card to its contents, so every card pins its
            // inner width to this column. Without that the server card shrank
            // to its longest line and its labels no longer lined up with the
            // graph and the action tiles.
            let full = ui.available_width();

            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    widgets::display(ui, "Connected", 19.0, col("FG"));
                    widgets::wrapped(
                        ui,
                        if is_tun {
                            "Tunnel (system-wide TUN)"
                        } else {
                            "Proxy (Windows system proxy)"
                        },
                        9.3,
                        col("FG_MUTED"),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::button(ui, "⏻  Disconnect", widgets::Variant::Danger, true)
                        .clicked()
                    {
                        DISCONNECT_NOW.store(true, std::sync::atomic::Ordering::SeqCst);
                        std::thread::Builder::new()
                            .name("ui-disconnect".to_string())
                            .spawn(|| crate::psiphon::stop_psiphon_upstream())
                            .ok();
                    }
                });
            });
            ui.add_space(4.0);

            if !app.conn.ip_fetched {
                app.conn.ip_fetched = true;
                let session = app.conn.session;
                std::thread::Builder::new()
                    .name("ui-connected-ip".to_string())
                    .spawn(move || {
                        let info = show_connected_ip();
                        ui_bridge::post(move |app: &mut App| match info {
                            _ if app.conn.session != session => (),
                            Some(info) => {
                                let ip_text = format!("Exit IP: {}", info.ip);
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
                                app.conn.location = if parts.is_empty() {
                                    "Location: —".to_string()
                                } else {
                                    format!("Location: {}", parts.join(" · "))
                                };
                                app.conn.country_code = info.country_code;
                                app.conn.ip_text = ip_text;
                            }
                            None => {
                                app.conn.ip_text = "Exit IP: —".to_string();
                                app.conn.location = "Location: —".to_string();
                            }
                        });
                    })
                    .ok();
            }

            widgets::card_frame()
                .inner_margin(egui::Margin::symmetric(16.0, 12.0))
                .show(ui, |ui| {
                    ui.set_min_width((full - 32.0).max(0.0));
                    widgets::label(ui, "Server", 8.3, col("FG_MUTED"));
                    widgets::wrapped_bold(ui, &name, 11.0, col("FG"));
                    widgets::wrapped(ui, &app.conn.ip_text, 8.5, col("FG_MUTED"));
                    location_row(ui, app.conn.country_code.as_deref(), &app.conn.location);
                    widgets::wrapped(
                        ui,
                        &app.conn.results.0,
                        8.5,
                        crate::theme::status_color(&app.conn.results.1),
                    );
                });
            ui.add_space(6.0);

            widgets::card_frame()
                .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                .show(ui, |ui| {
                    ui.set_min_width((full - 28.0).max(0.0));
                    widgets::label_bold(ui, "PACKET-LOSS GRAPH", 8.3, col("FG_MUTED"));
                    widgets::graph(ui, &app.conn.graph, app.conn.graph_total, 150.0);
                });
            ui.add_space(4.0);

            widgets::label_bold(ui, "Actions", 9.5, col("FG"));
            // Three tiles plus the two grid gaps must add up to the column
            // exactly, or the last tile runs past the cards above it.
            let gap = 8.0;
            let width = ui.available_width();
            let tile = Vec2::new(((width - gap * 2.0) / 3.0).max(80.0), 58.0);
            egui::Grid::new("connected-actions")
                .num_columns(3)
                .spacing(Vec2::new(gap, gap))
                .show(ui, |ui| {
                    use crate::ui::emoji::Emoji;
                    let actions = [
                        (Emoji::Chart, "Test", "100-probe loss graph"),
                        (Emoji::Rocket, "Speed", "Download throughput"),
                        (Emoji::Timer, "Delay", "HTTP latency probe"),
                        (Emoji::Tv, "YouTube", "Reachability check"),
                        (Emoji::Copy, "Copy", "Copy config link"),
                        (Emoji::Save, "Save", "Add to saved configs"),
                    ];
                    for (index, (glyph, title, desc)) in actions.into_iter().enumerate() {
                        if widgets::card_tile(ui, glyph, title, desc, tile).clicked() {
                            match index {
                                0 => TEST_NOW.store(true, std::sync::atomic::Ordering::SeqCst),
                                1 => SPEED_NOW.store(true, std::sync::atomic::Ordering::SeqCst),
                                2 => REALDELAY_NOW.store(true, std::sync::atomic::Ordering::SeqCst),
                                3 => YOUTUBE_NOW.store(true, std::sync::atomic::Ordering::SeqCst),
                                4 => COPY_NOW.store(true, std::sync::atomic::Ordering::SeqCst),
                                _ => SAVE_NOW.store(true, std::sync::atomic::Ordering::SeqCst),
                            }
                        }
                        if index % 3 == 2 {
                            ui.end_row();
                        }
                    }
                });
        });
}
