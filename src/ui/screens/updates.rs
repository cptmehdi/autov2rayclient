//! Updates screen: installed versions and one-click downloads.

use eframe::egui::{self, Vec2};

use crate::state::abort_requested;
use crate::theme::col;
use crate::ui::app::App;
use crate::ui::widgets;
use crate::ui_bridge;
use crate::updates::{
    get_local_psiphon_sha, get_local_psiphon_version, get_local_singbox_version,
    get_local_xray_version, get_remote_psiphon_info, get_remote_singbox_info,
    get_remote_xray_info, update_psiphon, update_singbox, update_xray, RemoteInfo,
};

const NAMES: [&str; 3] = ["Xray", "sing-box", "Psiphon"];

pub struct Row {
    pub current: String,
    pub latest: String,
    pub status: (String, String),
}

impl Default for Row {
    fn default() -> Self {
        Row {
            current: "—".to_string(),
            latest: "—".to_string(),
            status: (String::new(), "muted".to_string()),
        }
    }
}

pub struct UpdatesState {
    pub rows: [Row; 3],
    pub remote: [Option<RemoteInfo>; 3],
    pub busy: bool,
    pub status: (String, String),
}

impl Default for UpdatesState {
    fn default() -> Self {
        UpdatesState {
            rows: [Row::default(), Row::default(), Row::default()],
            remote: [None, None, None],
            busy: false,
            status: (
                "Click “Check for updates” to look for newer versions.".to_string(),
                "muted".to_string(),
            ),
        }
    }
}

impl UpdatesState {
    pub fn refresh_current(&mut self) {
        let values = [
            get_local_xray_version(),
            get_local_singbox_version(),
            get_local_psiphon_version(),
        ];
        for (index, value) in values.into_iter().enumerate() {
            self.rows[index].current = value.unwrap_or_else(|| "MISSING".to_string());
        }
    }

    pub fn needs(&self) -> Vec<usize> {
        let mut needs = Vec::new();
        for index in 0..2 {
            if let Some(info) = &self.remote[index] {
                let current = if index == 0 {
                    get_local_xray_version()
                } else {
                    get_local_singbox_version()
                };
                if let Some(version) = &info.version {
                    if current.as_deref() != Some(version.as_str()) {
                        needs.push(index);
                    }
                }
            }
        }
        if let Some(info) = &self.remote[2] {
            let remote_sha = info.sha.clone().unwrap_or_default();
            let remote_sha = remote_sha.chars().take(12).collect::<String>();
            let local = get_local_psiphon_sha().unwrap_or_default();
            if local.is_empty() || !local.starts_with(&remote_sha) {
                needs.push(2);
            }
        }
        needs
    }
}

pub fn draw(app: &mut App, ui: &mut egui::Ui) {
    app.set_footer("Updates");
    widgets::header_row(
        ui,
        "Updates",
        "Check installed components and download the latest releases",
    );

    let mut check = false;
    let mut update = false;
    let mut back = false;

    widgets::card_frame()
        .inner_margin(egui::Margin::symmetric(18.0, 14.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                widgets::label_bold(ui, "Component", 8.3, col("FG_MUTED"));
                ui.add_space(78.0);
                widgets::label_bold(ui, "Installed", 8.3, col("FG_MUTED"));
                ui.add_space(72.0);
                widgets::label_bold(ui, "Latest", 8.3, col("FG_MUTED"));
                ui.add_space(78.0);
                widgets::label_bold(ui, "Status", 8.3, col("FG_MUTED"));
            });
            widgets::divider(ui);
            for index in 0..3 {
                let row = &app.updates.rows[index];
                ui.horizontal(|ui| {
                    let color = if row.current == "MISSING" {
                        col("RED")
                    } else {
                        col("FG")
                    };
                    widgets::label(ui, NAMES[index], 9.5, col("FG"));
                    ui.add_space(52.0);
                    widgets::label(ui, &row.current, 9.5, color);
                    ui.add_space(46.0);
                    widgets::label(ui, &row.latest, 9.5, col("FG_MUTED"));
                    ui.add_space(56.0);
                    widgets::label(
                        ui,
                        &row.status.0,
                        8.5,
                        crate::theme::status_color(&row.status.1),
                    );
                });
            }
            widgets::divider(ui);
            widgets::wrapped(
                ui,
                &app.updates.status.0,
                8.5,
                crate::theme::status_color(&app.updates.status.1),
            );
        });

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let busy = app.updates.busy;
        if widgets::button(ui, "← Back", widgets::Variant::Normal, true).clicked() {
            back = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let needs = app.updates.needs();
            ui.add_enabled_ui(!busy && !needs.is_empty(), |ui| {
                if widgets::primary_button(ui, "Update now", true).clicked() {
                    update = true;
                }
            });
            ui.add_enabled_ui(!busy, |ui| {
                if widgets::primary_button(ui, "Check for updates", true).clicked() {
                    check = true;
                }
            });
        });
    });
    let _ = Vec2::ZERO;

    if check {
        start_check(app);
    }
    if update {
        start_update(app);
    }
    if back {
        app.show_main_menu();
    }
}

fn start_check(app: &mut App) {
    if app.updates.busy {
        return;
    }
    app.updates.busy = true;
    app.busy = true;
    app.updates.status = (
        "Checking GitHub for latest releases…".to_string(),
        "accent".to_string(),
    );
    std::thread::Builder::new()
        .name("ui-updates-check".to_string())
        .spawn(|| {
            let xray = get_remote_xray_info();
            ui_bridge::post(move |app: &mut App| match &xray {
                Ok(info) => {
                    app.updates.rows[0].latest = format!("v{}", info.version.clone().unwrap_or_default());
                    app.updates.rows[0].status = (String::new(), "muted".to_string());
                    app.updates.remote[0] = Some(info.clone());
                }
                Err(_) => {
                    app.updates.rows[0].latest = "check failed".to_string();
                    app.updates.rows[0].status = (String::new(), "error".to_string());
                }
            });
            let singbox = get_remote_singbox_info();
            ui_bridge::post(move |app: &mut App| match &singbox {
                Ok(info) => {
                    app.updates.rows[1].latest = format!("v{}", info.version.clone().unwrap_or_default());
                    app.updates.remote[1] = Some(info.clone());
                }
                Err(_) => {
                    app.updates.rows[1].latest = "check failed".to_string();
                }
            });
            let psiphon = get_remote_psiphon_info();
            ui_bridge::post(move |app: &mut App| {
                match &psiphon {
                    Ok(info) => {
                        app.updates.rows[2].latest =
                            format!("sha {}", info.sha.clone().unwrap_or_else(|| "?".to_string()));
                        app.updates.remote[2] = Some(info.clone());
                    }
                    Err(_) => {
                        app.updates.rows[2].latest = "check failed".to_string();
                    }
                }
                app.updates.busy = false;
                app.busy = false;
                let needs = app.updates.needs();
                if needs.is_empty() {
                    app.updates.status = ("Everything is up to date.".to_string(), "ok".to_string());
                } else {
                    let names: Vec<&str> = needs.iter().map(|index| NAMES[*index]).collect();
                    app.updates.status = (
                        format!(
                            "Updates available for {}. Click “Update now” to install.",
                            names.join(", ")
                        ),
                        "accent".to_string(),
                    );
                }
            });
        })
        .ok();
}

fn start_update(app: &mut App) {
    let needs = app.updates.needs();
    if needs.is_empty() || app.updates.busy {
        return;
    }
    app.updates.busy = true;
    app.busy = true;
    app.updates.status = ("Starting update…".to_string(), "accent".to_string());
    let remote = app.updates.remote.clone();
    std::thread::Builder::new()
        .name("ui-updates-run".to_string())
        .spawn(move || {
            let mut failed = false;
            for index in needs {
                if abort_requested() {
                    break;
                }
                let Some(info) = remote[index].clone() else {
                    continue;
                };
                let name = NAMES[index].to_string();
                ui_bridge::post(move |app: &mut App| {
                    app.updates.status = (format!("Downloading {name}…"), "accent".to_string());
                });
                let result = if index == 0 {
                    update_xray(&info)
                } else if index == 1 {
                    update_singbox(&info)
                } else {
                    update_psiphon(&info)
                };
                let ok = matches!(result, Ok(true));
                if !ok {
                    failed = true;
                }
                ui_bridge::post(move |app: &mut App| {
                    app.updates.rows[index].status = if ok {
                        ("updated".to_string(), "ok".to_string())
                    } else {
                        ("update failed".to_string(), "error".to_string())
                    };
                });
            }
            ui_bridge::post(move |app: &mut App| {
                app.updates.busy = false;
                app.busy = false;
                app.updates.refresh_current();
                app.updates.status = if failed {
                    ("Finished with errors — see status column.".to_string(), "error".to_string())
                } else {
                    ("All components updated.".to_string(), "ok".to_string())
                };
                app.updates.remote = [None, None, None];
            });
        })
        .ok();
}
