//! DNS screen: latency test and Windows DNS settings.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use eframe::egui::{self, Vec2};

use crate::config::{DNS_SERVERS, DNS_PING_TIMEOUT};
use crate::dns::{dns_ping, get_active_interface, reset_system_dns, set_system_dns};
use crate::sys::is_admin;
use crate::theme::col;
use crate::ui::app::App;
use crate::ui::widgets;
use crate::ui_bridge;

pub struct DnsState {
    pub results: Vec<Option<Option<f64>>>,
    pub testing: Option<usize>,
    pub iface: Option<String>,
    pub status: (String, String),
    pub sort: Option<usize>,
    pub reverse: bool,
    pub selected: Option<usize>,
    cancel: Arc<AtomicBool>,
}

impl Default for DnsState {
    fn default() -> Self {
        DnsState {
            results: vec![None; DNS_SERVERS.len()],
            testing: None,
            iface: None,
            status: ("Preparing first test…".to_string(), "accent".to_string()),
            sort: None,
            reverse: false,
            selected: None,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl DnsState {
    pub fn start(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
        self.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.cancel.clone();
        self.results = vec![None; DNS_SERVERS.len()];
        self.testing = None;
        self.status = ("Preparing first test…".to_string(), "accent".to_string());

        std::thread::Builder::new()
            .name("ui-dns-iface".to_string())
            .spawn(move || {
                let iface = get_active_interface();
                if !cancel.load(Ordering::SeqCst) {
                    ui_bridge::post(move |app: &mut App| {
                        app.dns.iface = iface;
                    });
                }
            })
            .ok();

        let cancel = self.cancel.clone();
        std::thread::Builder::new()
            .name("ui-dns-scan".to_string())
            .spawn(move || {
                let total = DNS_SERVERS.len();
                for (index, server) in DNS_SERVERS.iter().enumerate() {
                    if cancel.load(Ordering::SeqCst) {
                        return;
                    }
                    ui_bridge::post(move |app: &mut App| {
                        app.dns.testing = Some(index);
                        app.dns.status = (
                            format!("Testing {} of {}: {}", index + 1, total, server.0),
                            "accent".to_string(),
                        );
                    });
                    let ms = dns_ping(server.1, DNS_PING_TIMEOUT);
                    if cancel.load(Ordering::SeqCst) {
                        return;
                    }
                    ui_bridge::post(move |app: &mut App| {
                        app.dns.testing = None;
                        app.dns.results[index] = Some(ms);
                    });
                    crate::log::debug(&format!(
                        "[dns] {} ({}): {}",
                        server.0,
                        server.1,
                        ms.map(|value| format!("{value:.0} ms"))
                            .unwrap_or_else(|| "Timeout".to_string())
                    ));
                }
                ui_bridge::post(|app: &mut App| {
                    let alive = app
                        .dns
                        .results
                        .iter()
                        .filter(|entry| matches!(entry, Some(Some(_))))
                        .count();
                    app.dns.status = (
                        format!("Tests complete · {alive}/{} responded", DNS_SERVERS.len()),
                        if alive > 0 { "ok" } else { "warn" }.to_string(),
                    );
                });
            })
            .ok();
    }

    fn sort_value(&self, index: usize, key: usize) -> (u8, f64, String) {
        let server = DNS_SERVERS[index];
        match key {
            4 => match self.results[index] {
                None => (3, 0.0, String::new()),
                Some(None) => (2, 0.0, String::new()),
                Some(Some(ms)) => (0, ms, String::new()),
            },
            _ => {
                let text = match key {
                    0 => server.0,
                    1 => server.3,
                    2 => server.1,
                    _ => server.2,
                };
                (0, 0.0, text.to_lowercase())
            }
        }
    }

    fn order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..DNS_SERVERS.len()).collect();
        if let Some(key) = self.sort {
            let values: Vec<(u8, f64, String)> =
                order.iter().map(|index| self.sort_value(*index, key)).collect();
            order.sort_by(|a, b| {
                let va = &values[*a];
                let vb = &values[*b];
                va.0.cmp(&vb.0)
                    .then(va.1.partial_cmp(&vb.1).unwrap_or(std::cmp::Ordering::Equal))
                    .then(va.2.cmp(&vb.2))
            });
            if self.reverse {
                order.reverse();
            }
        }
        order
    }
}

pub fn draw(app: &mut App, ui: &mut egui::Ui) {
    app.set_footer("DNS checks run one server at a time");
    widgets::header_row(
        ui,
        "DNS latency & settings",
        "Servers are tested sequentially. Each result appears as soon as its test finishes.",
    );

    widgets::card_frame()
        .inner_margin(egui::Margin::symmetric(12.0, 8.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let iface = app
                    .dns
                    .iface
                    .clone()
                    .unwrap_or_else(|| "not detected".to_string());
                widgets::label(
                    ui,
                    &format!("Network interface: {iface}"),
                    9.5,
                    col("FG_MUTED"),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    widgets::label(
                        ui,
                        &app.dns.status.0,
                        8.5,
                        crate::theme::status_color(&app.dns.status.1),
                    );
                });
            });
        });

    let alive_best = app
        .dns
        .results
        .iter()
        .enumerate()
        .filter_map(|(index, value)| match value {
            Some(Some(ms)) => Some((*ms, index)),
            _ => None,
        })
        .fold(None, |best: Option<(f64, usize)>, item| match best {
            Some(current) if current.0 <= item.0 => Some(current),
            _ => Some(item),
        })
        .map(|(_, index)| index);

    widgets::card_frame()
        .inner_margin(egui::Margin::same(4.0))
        .show(ui, |ui| {
            let columns = [
                widgets::Column { title: "Provider", width: 150.0, left: true },
                widgets::Column { title: "Region", width: 60.0, left: false },
                widgets::Column { title: "Primary DNS", width: 130.0, left: true },
                widgets::Column { title: "Secondary DNS", width: 140.0, left: true },
                widgets::Column { title: "Latency", width: 92.0, left: false },
            ];
            let order = app.dns.order();
            let mut rows: Vec<widgets::TableRow> = Vec::new();
            for index in &order {
                let server = DNS_SERVERS[*index];
                let value = app.dns.results[*index];
                let text = if app.dns.testing == Some(*index) {
                    "Testing…".to_string()
                } else {
                    match value {
                        None => "Waiting…".to_string(),
                        Some(None) => "Timeout".to_string(),
                        Some(Some(ms)) => format!("{ms:.0} ms"),
                    }
                };
                let (fg, bg) = if alive_best == Some(*index) {
                    (col("ROW_FAST_FG"), Some(col("ROW_FAST_BG")))
                } else if matches!(value, Some(None)) {
                    (col("ROW_TIMEOUT_FG"), None)
                } else if value.is_none() {
                    (col("FG_MUTED"), None)
                } else {
                    (col("FG"), None)
                };
                rows.push(widgets::TableRow {
                    cells: vec![
                        server.0.to_string(),
                        server.3.to_string(),
                        server.1.to_string(),
                        server.2.to_string(),
                        text,
                    ],
                    fg,
                    bg,
                    key: index.to_string(),
                });
            }
            let mut selected = std::collections::BTreeSet::new();
            if let Some(index) = app.dns.selected {
                selected.insert(index.to_string());
            }
            let height = (ui.available_height() - 90.0).max(140.0);
            let out = widgets::table(
                ui,
                &columns,
                &rows,
                &selected,
                app.dns.sort,
                app.dns.reverse,
                height,
                None,
            );
            if let Some(column) = out.header {
                if app.dns.sort == Some(column) {
                    app.dns.reverse = !app.dns.reverse;
                } else {
                    app.dns.sort = Some(column);
                    app.dns.reverse = false;
                }
            }
            if let Some(key) = out.clicked {
                app.dns.selected = key.parse::<usize>().ok();
            }
        });

    widgets::hint(
        ui,
        "Testing only measures DNS response time. Applying a provider changes Windows IPv4 \
         DNS settings and may require administrator permission.",
    );

    ui.horizontal(|ui| {
        if widgets::button(ui, "← Back", widgets::Variant::Normal, true).clicked() {
            app.show_main_menu();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let can_apply = app.dns.iface.is_some() && app.dns.selected.is_some();
            ui.add_enabled_ui(can_apply, |ui| {
                if widgets::primary_button(ui, "Apply selected DNS", true).clicked() {
                    apply_selected(app);
                }
            });
            if widgets::button(ui, "Retest", widgets::Variant::Normal, true).clicked() {
                app.dns.start();
            }
            if widgets::button(ui, "Reset to automatic (DHCP)", widgets::Variant::Normal, true)
                .clicked()
            {
                reset_dns(app);
            }
        });
    });
    let _ = Vec2::ZERO;
}

fn apply_selected(app: &mut App) {
    let Some(index) = app.dns.selected else {
        app.dns.status = ("Select a DNS provider first.".to_string(), "warn".to_string());
        return;
    };
    let Some(iface) = app.dns.iface.clone() else {
        app.dns.status = (
            "Cannot apply: active interface was not detected.".to_string(),
            "error".to_string(),
        );
        return;
    };
    app.dns.status = ("Applying DNS settings…".to_string(), "accent".to_string());
    let server = DNS_SERVERS[index];
    std::thread::Builder::new()
        .name("ui-dns-apply".to_string())
        .spawn(move || {
            if !is_admin() {
                ui_bridge::post(|app: &mut App| {
                    app.dns.status = (
                        "Administrator permission is required. Restart the app as administrator \
                         to change DNS settings."
                            .to_string(),
                        "warn".to_string(),
                    );
                });
                return;
            }
            let (ok, message) = set_system_dns(&iface, server.1, Some(server.2));
            let text = if ok {
                format!("DNS changed to {} ({}) on {}.", server.0, server.1, iface)
            } else {
                format!("Could not apply DNS: {message}")
            };
            crate::log::debug(&format!("[dns] {text}"));
            ui_bridge::post(move |app: &mut App| {
                app.dns.status = (text, if ok { "ok" } else { "error" }.to_string());
            });
        })
        .ok();
}

fn reset_dns(app: &mut App) {
    let Some(iface) = app.dns.iface.clone() else {
        app.dns.status = (
            "Cannot reset: active interface was not detected.".to_string(),
            "error".to_string(),
        );
        return;
    };
    app.dns.status = ("Restoring automatic DNS (DHCP)…".to_string(), "accent".to_string());
    std::thread::Builder::new()
        .name("ui-dns-reset".to_string())
        .spawn(move || {
            if !is_admin() {
                ui_bridge::post(|app: &mut App| {
                    app.dns.status = (
                        "Administrator permission is required. Restart the app as administrator \
                         to change DNS settings."
                            .to_string(),
                        "warn".to_string(),
                    );
                });
                return;
            }
            let (ok, message) = reset_system_dns(&iface);
            let text = if ok {
                format!("Automatic DNS restored on {iface}.")
            } else {
                format!("Could not reset DNS: {message}")
            };
            crate::log::debug(&format!("[dns] {text}"));
            ui_bridge::post(move |app: &mut App| {
                app.dns.status = (text, if ok { "ok" } else { "error" }.to_string());
            });
        })
        .ok();
}
