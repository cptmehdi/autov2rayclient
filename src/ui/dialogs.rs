//! Modal dialogs: messages, settings, filters, subscriptions, appearance.

use std::collections::BTreeSet;
use std::sync::mpsc::Sender;

use eframe::egui::{self, Align2, Pos2, Sense, Vec2};
use serde_json::json;

use crate::storage::{
    get_str, load_sub_urls, save_settings, save_sub_urls, set_setting, settings_snapshot, SETTINGS,
};
use crate::theme::{self, col};
use crate::ui::app::App;
use crate::ui::widgets::{self, Variant};
use crate::updates::{
    get_local_psiphon_version, get_local_singbox_version, get_local_xray_version,
};

pub enum Dialog {
    Message {
        title: String,
        body: String,
        kind: String,
        reply: Option<Sender<bool>>,
        on_yes: Option<Box<dyn FnOnce(&mut App) + Send>>,
    },
    Settings {
        include_scan: bool,
        passes: usize,
        timeout: usize,
        probes: usize,
        max_on: bool,
        max_text: String,
        error: Option<String>,
    },
    Filters {
        scan_mode: bool,
        tcp_on: bool,
        tcp: String,
        real_on: bool,
        real: String,
        loss_on: bool,
        loss: String,
        auto_tcp: bool,
        auto_real: bool,
        status: Option<(String, String)>,
    },
    Subscriptions {
        urls: Vec<String>,
        active: BTreeSet<String>,
        input: String,
        selected: Option<usize>,
        status: Option<(String, String)>,
    },
    About,
    Connecting {
        label: String,
        /// Log line count when the popup opened, so it can show only what this
        /// attempt has produced so far.
        since: usize,
        /// Set once the attempt fails; the popup then shows it until dismissed.
        error: Option<String>,
        /// True after Cancel was pressed: the button disappears and the popup
        /// waits for the worker to actually stop.
        cancelling: bool,
        /// False for work that polls no abort flag, so it gets no dead button.
        cancellable: bool,
    },
}

const PASSES: [&str; 5] = ["1", "2", "3", "4", "5"];
const TIMEOUTS: [&str; 6] = ["100", "500", "1000", "2000", "3000", "5000"];
const PROBES: [&str; 3] = ["10", "30", "100"];

impl Dialog {
    pub fn settings(include_scan: bool) -> Dialog {
        let passes = get_str("realdelay_passes");
        let passes = PASSES
            .iter()
            .position(|value| *value == passes)
            .unwrap_or(0);
        let mut timeout_raw = get_str("realdelay_timeout");
        if let Ok(value) = timeout_raw.parse::<f64>() {
            // Old builds stored seconds; convert anything plausible.
            if (0.1..=30.0).contains(&value) {
                timeout_raw = format!("{}", (value * 1000.0) as i64);
            }
        }
        let timeout = TIMEOUTS
            .iter()
            .position(|value| *value == timeout_raw)
            .unwrap_or(4);
        let probes = PROBES
            .iter()
            .position(|value| *value == get_str("loss_probes"))
            .unwrap_or(1);
        Dialog::Settings {
            include_scan,
            passes,
            timeout,
            probes,
            max_on: crate::storage::get_bool("max_servers_enabled"),
            max_text: get_str("max_servers_to_scan"),
            error: None,
        }
    }

    pub fn filters(scan_mode: bool) -> Dialog {
        Dialog::Filters {
            scan_mode,
            tcp_on: crate::storage::get_bool("filter_tcp_enabled"),
            tcp: get_str("filter_tcp_value"),
            real_on: crate::storage::get_bool("filter_real_enabled"),
            real: get_str("filter_real_value"),
            loss_on: crate::storage::get_bool("filter_loss_enabled"),
            loss: get_str("filter_loss_value"),
            auto_tcp: crate::storage::get_bool("auto_remove_after_tcping"),
            auto_real: crate::storage::get_bool("auto_remove_after_realdelay"),
            status: None,
        }
    }

    pub fn subscriptions() -> Dialog {
        let urls = load_sub_urls();
        let mut active: BTreeSet<String> = SETTINGS
            .lock()
            .unwrap()
            .get("subscription_list")
            .and_then(|value| value.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|item| item.as_str().map(|text| text.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        if active.is_empty() && !urls.is_empty() {
            active = urls.iter().cloned().collect();
            set_setting(
                "subscription_list",
                json!(active.iter().cloned().collect::<Vec<String>>()),
            );
        }
        Dialog::Subscriptions {
            urls,
            active,
            input: String::new(),
            selected: None,
            status: None,
        }
    }

    fn title(&self) -> &str {
        match self {
            Dialog::Message { title, .. } => title,
            Dialog::Settings { .. } => "Settings",
            Dialog::Filters { .. } => "Filters",
            Dialog::Subscriptions { .. } => "Manage Subscriptions",
            Dialog::About => "About",
            Dialog::Connecting {
                error, cancelling, ..
            } => {
                if error.is_some() {
                    "Connection failed"
                } else if *cancelling {
                    "Cancelling…"
                } else {
                    "Working…"
                }
            }
        }
    }

    fn width(&self) -> f32 {
        match self {
            Dialog::Message { .. } => 420.0,
            Dialog::Settings { .. } => 500.0,
            Dialog::Filters { .. } => 500.0,
            Dialog::Subscriptions { .. } => 640.0,
            Dialog::About => 430.0,
            Dialog::Connecting { .. } => 420.0,
        }
    }
}

fn dialog_window<R>(
    ctx: &egui::Context,
    title: egui::RichText,
    width: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    let frame = egui::Frame::window(&ctx.style());
    let id = egui::Id::new("dialog-window");
    // Centre the dialog on a whole physical pixel ourselves. An anchored window
    // is re-centred from its measured size every frame, and its rect is then
    // snapped to the pixel grid; when the centre lands on a half pixel (125 %
    // display scaling does exactly that) the snap flips between two
    // neighbouring pixels every frame, which reads as the dialog shaking.
    let measured = ctx
        .memory(|memory| memory.area_rect(id))
        .map_or(Vec2::new(width, 0.0), |rect| rect.size());
    // The measured width wobbles by a few float ulps as egui converts between
    // logical and physical pixels. The centre of this window lands on a half
    // pixel at 125 % scaling, so that wobble made the pixel rounding flip
    // between two neighbouring columns every frame — the dialog "shook".
    // Quantise the size so the rounding answer is always the same.
    let size = Vec2::new(
        (measured.x * 100.0).round() / 100.0,
        (measured.y * 100.0).round() / 100.0,
    );
    let ppp = ctx.pixels_per_point().max(1.0);
    let min = (ctx.screen_rect().center() - size * 0.5) * ppp;
    let pos = egui::pos2(min.x.round() / ppp, min.y.round() / ppp);
    let response = egui::Window::new(title)
        .id(id)
        // The modal dim below is an interactive area at `Middle` order, and
        // egui raises an area to the top of its order as soon as it is
        // clicked. Clicking anywhere outside the dialog therefore lifted the
        // dark overlay over this window and left a black, unresponsive app;
        // a layer of its own keeps the dialog above that overlay.
        .order(egui::Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .fade_in(false)
        .frame(frame)
        .min_width(width)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            // Pin the content width. Left to itself the window measured its own
            // contents every frame, and any control sized from `available_width`
            // fed that measurement back in — which made dialogs tremble.
            ui.set_width(width);
            add(ui)
        });
    // `Window::show` answers Option<InnerResponse<Option<R>>>: no window, then
    // no content when the window is collapsed.
    response.and_then(|shown| shown.inner)
}

pub fn draw(app: &mut App, ctx: &egui::Context) {
    let Some(dialog) = app.dialog.take() else {
        return;
    };
    let mut dialog = dialog;
    let mut stay = true;

    // Dim the window behind the modal.
    egui::Area::new(egui::Id::new("modal-dim"))
        .order(egui::Order::Middle)
        .fixed_pos(Pos2::ZERO)
        .show(ctx, |ui| {
            let size = ctx.screen_rect().size();
            let (rect, _) = ui.allocate_exact_size(size, Sense::click_and_drag());
            ui.painter().rect_filled(
                rect,
                0.0,
                egui::Color32::from_black_alpha(if theme::is_dark() { 120 } else { 60 }),
            );
        });

    let title = dialog.title().to_string();
    let width = dialog.width();
    let mut close = false;

    match &mut dialog {
        Dialog::Message {
            body,
            kind,
            reply,
            on_yes,
            ..
        } => {
            dialog_window(
                ctx,
                egui::RichText::new(&title)
                    .font(theme::font(10.5, true))
                    .color(col("FG")),
                width,
                |ui| {
                ui.horizontal(|ui| {
                    use super::emoji::Emoji;
                    let glyph = match kind.as_str() {
                        "error" => Emoji::Error,
                        "warn" => Emoji::Warning,
                        "ok" => Emoji::Success,
                        _ => Emoji::Info,
                    };
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(25.0), Sense::hover());
                    glyph.paint(ui.painter(), rect);
                    ui.add_space(4.0);
                    widgets::wrapped(ui, &body.replace("\n\n", "\n"), 9.5, col("FG"));
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if reply.is_some() || on_yes.is_some() {
                            if widgets::primary_button(ui, "Yes", true).clicked() {
                                if let Some(tx) = reply.take() {
                                    let _ = tx.send(true);
                                }
                                close = true;
                            }
                            if widgets::button(ui, "Cancel", Variant::Normal, true).clicked() {
                                if let Some(tx) = reply.take() {
                                    let _ = tx.send(false);
                                }
                                on_yes.take();
                                close = true;
                            }
                        } else if widgets::primary_button(ui, "OK", true).clicked() {
                            close = true;
                        }
                    });
                });
            });
        }
        Dialog::Connecting {
            label,
            since,
            error,
            cancelling,
            cancellable,
        } => {
            let failed = error.is_some();
            let mut cancel = false;
            // One line of progress, taken from the shared log buffer so the
            // worker does not have to push every step through the UI channel.
            let latest = if failed {
                None
            } else {
                crate::log::since(*since)
                    .into_iter()
                    .rev()
                    .find(|line| !line.trim().is_empty())
                    .map(|line| line.trim().to_string())
            };
            let status = error.clone().or(latest);
            let mut dismiss = false;
            dialog_window(
                ctx,
                egui::RichText::new(&title)
                    .font(theme::font(10.5, true))
                    .color(col("FG")),
                width,
                |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                    if failed {
                        super::emoji::Emoji::Error.paint(ui.painter(), rect);
                    } else {
                        let phase = (app.frames as f32 / 30.0) % 1.0;
                        widgets::spinner(ui.painter(), rect.center(), 7.0, phase);
                    }
                    ui.add_space(6.0);
                    widgets::label(ui, label, 9.6, col("FG"));
                });
                if let Some(text) = status.as_deref() {
                    // Ellipsised, never wrapped: the popup must keep the width
                    // it was centred with, or it would drift as lines arrive.
                    ui.add_space(5.0);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(text)
                                .font(theme::font(8.4, false))
                                .color(if failed { col("RED") } else { col("FG_MUTED") }),
                        )
                        .truncate(),
                    );
                }
                if failed {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::primary_button(ui, "Dismiss", true).clicked() {
                                dismiss = true;
                            }
                        });
                    });
                } else if !*cancelling && *cancellable {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::button(ui, "Cancel", Variant::Normal, true).clicked() {
                                cancel = true;
                            }
                        });
                    });
                }
            });
            if cancel {
                app.cancel_connecting();
            }
            if dismiss {
                close = true;
            }
        }
        Dialog::Settings {
            include_scan,
            passes,
            timeout,
            probes,
            max_on,
            max_text,
            error,
        } => {
            let mut save = false;
            dialog_window(
                ctx,
                egui::RichText::new("Settings")
                    .font(theme::font(10.5, true))
                    .color(col("FG")),
                width,
                |ui| {
                widgets::hint(
                    ui,
                    "These values only control the pool's test buttons. Update Servers just \
                     fetches and adds new configs — no tests run automatically.",
                );
                widgets::section(ui, "REAL-DELAY ALL BUTTON");
                ui.horizontal(|ui| {
                    widgets::label(ui, "Passes per config (must survive all passes)", 9.4, col("FG"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        widgets::combo(ui, "settings-passes", &PASSES, passes, 90.0);
                    });
                });
                ui.horizontal(|ui| {
                    widgets::label(ui, "Timeout per config (milliseconds)", 9.4, col("FG"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        widgets::combo(ui, "settings-timeout", &TIMEOUTS, timeout, 90.0);
                    });
                });
                widgets::divider(ui);
                widgets::section(ui, "PACKET-LOSS ALL BUTTON");
                ui.horizontal(|ui| {
                    widgets::label(ui, "Probes per server", 9.4, col("FG"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        widgets::combo(ui, "settings-probes", &PROBES, probes, 90.0);
                    });
                });
                if *include_scan {
                    widgets::divider(ui);
                    widgets::section(ui, "SCAN POOL SIZE");
                    ui.horizontal(|ui| {
                        widgets::checkbox(ui, max_on, "Servers to scan (max pool size)");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_enabled_ui(*max_on, |ui| {
                                widgets::text_edit(ui, "settings-max", max_text, 90.0, "0");
                            });
                        });
                    });
                    widgets::hint(
                        ui,
                        "Caps the scan pool. When enabled, Update Servers stops adding new \
                         configs once this many are present, and any excess is trimmed from the \
                         end of the list.\nEnter a positive whole number (digits only). Leave \
                         empty or enter 0 for no limit.",
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if widgets::button(ui, "Add subscriptions…", Variant::Normal, true).clicked() {
                            app.dialog = Some(Dialog::subscriptions());
                        }
                        widgets::hint(ui, "Manage the list of subscription URLs.");
                    });
                }
                if let Some(message) = error.clone() {
                    widgets::wrapped(ui, &message, 8.5, col("YELLOW"));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::primary_button(ui, "Save", true).clicked() {
                            save = true;
                        }
                        if widgets::button(ui, "Cancel", Variant::Normal, true).clicked() {
                            close = true;
                        }
                    });
                });
            });
            if save {
                match save_settings_dialog(*include_scan, *passes, *timeout, *probes, *max_on, max_text) {
                    Ok(()) => close = true,
                    Err(message) => *error = Some(message),
                }
            }
        }
        Dialog::Filters {
            scan_mode,
            tcp_on,
            tcp,
            real_on,
            real,
            loss_on,
            loss,
            auto_tcp,
            auto_real,
            status,
        } => {
            let mut apply = false;
            dialog_window(
                ctx,
                egui::RichText::new("Filters")
                    .font(theme::font(10.5, true))
                    .color(col("FG")),
                width,
                |ui| {
                widgets::hint(
                    ui,
                    "Tick a metric to enable it and enter a maximum allowed value. Servers \
                     exceeding an enabled limit are removed from the pool.\n\nOnly configs that \
                     have already been tested for a metric are affected by that filter.",
                );
                filter_row(ui, "Max TCPing delay", tcp_on, tcp, "ms");
                filter_row(ui, "Max real delay", real_on, real, "ms");
                filter_row(ui, "Max packet loss", loss_on, loss, "%");
                widgets::divider(ui);
                widgets::section(ui, "AUTO-CLEANUP");
                if *scan_mode {
                    widgets::checkbox(ui, auto_tcp, "Delete invalid configs after TCPing");
                    widgets::checkbox(ui, auto_real, "Delete invalid configs after Real-Delay All");
                } else {
                    ui.add_enabled_ui(false, |ui| {
                        let mut value = *auto_tcp;
                        widgets::checkbox(ui, &mut value, "Delete invalid configs after TCPing");
                        let mut value2 = *auto_real;
                        widgets::checkbox(ui, &mut value2, "Delete invalid configs after Real-Delay All");
                    });
                }
                widgets::hint(
                    ui,
                    "These control whether timeouts are automatically removed from the pool when \
                     the corresponding All button finishes.",
                );
                if let Some((text, kind)) = status.clone() {
                    widgets::wrapped(ui, &text, 8.5, theme::status_color(&kind));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::primary_button(ui, "Apply", true).clicked() {
                            apply = true;
                        }
                        if widgets::button(ui, "Cancel", Variant::Normal, true).clicked() {
                            close = true;
                        }
                    });
                });
            });
            if apply {
                persist_filters(*scan_mode, *tcp_on, tcp, *real_on, real, *loss_on, loss, *auto_tcp, *auto_real);
                if !*scan_mode {
                    *status = Some((
                        "Filter settings apply to Scan & Connect only. Saved configs were not \
                         changed."
                            .to_string(),
                        "muted".to_string(),
                    ));
                    close = true;
                } else {
                    let tcp_value = if *tcp_on { parse_filter(tcp, false) } else { None };
                    let real_value = if *real_on { parse_filter(real, false) } else { None };
                    let loss_value = if *loss_on { parse_filter(loss, true) } else { None };
                    let invalid = [("TCPing", tcp_value == Some(f64::NAN)), ("Real delay", real_value == Some(f64::NAN)), ("Packet loss", loss_value == Some(f64::NAN))];
                    if let Some((name, _)) = invalid.iter().find(|(_, value)| *value) {
                        *status = Some((
                            format!("{name}: please enter a valid non-negative number before applying."),
                            "warn".to_string(),
                        ));
                    } else {
                        let tcp_value = tcp_value.filter(|value| !value.is_nan());
                        let real_value = real_value.filter(|value| !value.is_nan());
                        let loss_value = loss_value.filter(|value| !value.is_nan());
                        let removed = apply_filters(app, tcp_value, real_value, loss_value);
                        match removed {
                            Some(0) => {
                                *status = Some((
                                    "Filter settings saved. No configs matched the enabled \
                                     criteria."
                                        .to_string(),
                                    "warn".to_string(),
                                ));
                                close = true;
                            }
                            Some(count) => {
                                let remaining = app.list.entries.len();
                                app.list.set_status(
                                    format!(
                                        "Filters applied — removed {count} config(s), {remaining} remaining."
                                    ),
                                    "ok",
                                );
                                close = true;
                            }
                            None => {
                                *status = Some((
                                    "Filter settings saved. No filters enabled — nothing to apply."
                                        .to_string(),
                                    "muted".to_string(),
                                ));
                                close = true;
                            }
                        }
                    }
                }
            }
        }
        Dialog::Subscriptions {
            urls,
            active,
            input,
            selected,
            status,
        } => {
            let mut add = false;
            let mut remove = false;
            dialog_window(
                ctx,
                egui::RichText::new("Manage Subscriptions")
                    .font(theme::font(10.5, true))
                    .color(col("FG")),
                width,
                |ui| {
                widgets::hint(
                    ui,
                    "Add the subscription URLs Update Servers should read. A ticked row is \
                     fetched; click any row to tick or untick it.",
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    widgets::section(ui, "SUBSCRIPTIONS");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        widgets::muted(
                            ui,
                            &format!("{} of {} active", active.len(), urls.len()),
                            8.4,
                        );
                    });
                });
                ui.add_space(3.0);
                egui::Frame::none()
                    .fill(col("TREE_BG"))
                    .stroke(egui::Stroke::new(1.0_f32, col("BORDER")))
                    .rounding(12.0)
                    .inner_margin(egui::Margin::same(6.0))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("subs-list")
                            .max_height(232.0)
                            // Freeze the width (a width that follows its own content
                            // is what made the window pulse) but hug short lists.
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.spacing_mut().item_spacing.y = 2.0;
                                if urls.is_empty() {
                                    ui.add_space(8.0);
                                    widgets::muted(
                                        ui,
                                        "No subscriptions yet — paste a URL below.",
                                        8.8,
                                    );
                                    ui.add_space(8.0);
                                }
                                for index in 0..urls.len() {
                                    let url = urls[index].clone();
                                    let is_active = active.contains(&url);
                                    let is_selected = *selected == Some(index);
                                    let (rect, response) = ui.allocate_exact_size(
                                        Vec2::new(ui.available_width(), 26.0),
                                        Sense::click(),
                                    );
                                    if is_selected || response.hovered() {
                                        ui.painter().rect_filled(
                                            rect,
                                            7.0,
                                            if is_selected {
                                                col("TREE_SEL_BG")
                                            } else {
                                                col("BG_CARD_HL")
                                            },
                                        );
                                    }
                                    // Same bordered checkbox as the settings rows, so
                                    // ticked state reads at a glance. Marks are drawn,
                                    // never typed: the UI font has no tick glyph.
                                    let accent = col("ACCENT");
                                    let box_rect = egui::Rect::from_center_size(
                                        Pos2::new(rect.left() + 16.0, rect.center().y),
                                        Vec2::splat(16.0),
                                    );
                                    ui.painter().rect(
                                        box_rect,
                                        4.5,
                                        if is_active {
                                            accent
                                        } else {
                                            egui::Color32::TRANSPARENT
                                        },
                                        egui::Stroke::new(
                                            1.2_f32,
                                            if is_active { accent } else { col("BORDER") },
                                        ),
                                    );
                                    if is_active {
                                        let mark = egui::Stroke::new(1.6_f32, egui::Color32::WHITE);
                                        let c = box_rect.center();
                                        ui.painter().line_segment(
                                            [
                                                Pos2::new(c.x - 3.6, c.y + 0.3),
                                                Pos2::new(c.x - 1.1, c.y + 2.8),
                                            ],
                                            mark,
                                        );
                                        ui.painter().line_segment(
                                            [
                                                Pos2::new(c.x - 1.1, c.y + 2.8),
                                                Pos2::new(c.x + 3.8, c.y - 2.9),
                                            ],
                                            mark,
                                        );
                                    }
                                    ui.painter().text(
                                        Pos2::new(rect.left() + 32.0, rect.center().y),
                                        Align2::LEFT_CENTER,
                                        format!("{:02}", index + 1),
                                        theme::font(8.2, true),
                                        col("FG_MUTED"),
                                    );
                                    let ink = if is_active { col("FG") } else { col("FG_MUTED") };
                                    let text_x = rect.left() + 58.0;
                                    let room = (rect.right() - 12.0) - text_x;
                                    let font_id = theme::font(8.9, false);
                                    let mut shown = url.clone();
                                    let mut galley = ui.painter().layout_no_wrap(
                                        shown.clone(),
                                        font_id.clone(),
                                        ink,
                                    );
                                    if galley.size().x > room {
                                        let chars: Vec<char> = url.chars().collect();
                                        let mut keep = chars.len();
                                        while keep > 6 {
                                            keep -= 3;
                                            shown = format!(
                                                "{}…",
                                                chars[..keep].iter().collect::<String>()
                                            );
                                            galley = ui.painter().layout_no_wrap(
                                                shown.clone(),
                                                font_id.clone(),
                                                ink,
                                            );
                                            if galley.size().x <= room {
                                                break;
                                            }
                                        }
                                    }
                                    ui.painter().galley(
                                        Pos2::new(
                                            text_x,
                                            rect.center().y - galley.size().y * 0.5,
                                        ),
                                        galley,
                                        ink,
                                    );
                                    if response.hovered() {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    }
                                    if response.clicked() {
                                        *selected = Some(index);
                                        if is_active {
                                            active.remove(&url);
                                        } else {
                                            active.insert(url.clone());
                                        }
                                        set_setting(
                                            "subscription_list",
                                            json!(active.iter().cloned().collect::<Vec<String>>()),
                                        );
                                    }
                                }
                            });
                    });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    widgets::text_edit(
                        ui,
                        "subs-input",
                        input,
                        412.0,
                        "https://example.com/subscription",
                    );
                    if widgets::primary_button(ui, "Add", true).clicked() {
                        add = true;
                    }
                    if widgets::button(ui, "Remove", Variant::Danger, true).clicked() {
                        remove = true;
                    }
                });
                ui.add_space(3.0);
                if let Some((text, kind)) = status.clone() {
                    widgets::wrapped(ui, &text, 8.5, theme::status_color(&kind));
                } else {
                    widgets::muted(
                        ui,
                        "Click a row to tick it, select one, then Remove to delete it.",
                        8.4,
                    );
                }
                ui.add_space(8.0);
                widgets::divider(ui);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::primary_button(ui, "Apply", true).clicked() {
                            set_setting(
                                "subscription_list",
                                json!(active.iter().cloned().collect::<Vec<String>>()),
                            );
                            let (ok, message) = save_sub_urls(urls);
                            *status = Some((message, if ok { "ok" } else { "error" }.to_string()));
                        }
                        if widgets::button(ui, "Close", Variant::Normal, true).clicked() {
                            close = true;
                        }
                    });
                });
            });
            if add {
                let value = input.trim().to_string();
                if value.is_empty() {
                    *status = Some(("Enter a URL".to_string(), "warn".to_string()));
                } else if urls.contains(&value) {
                    *status = Some(("Already exists".to_string(), "warn".to_string()));
                } else {
                    urls.push(value.clone());
                    active.insert(value);
                    input.clear();
                    set_setting(
                        "subscription_list",
                        json!(active.iter().cloned().collect::<Vec<String>>()),
                    );
                    *status = Some((
                        format!("Added · {}/{} active", active.len(), urls.len()),
                        "ok".to_string(),
                    ));
                }
            }
            if remove {
                match *selected {
                    None => {
                        *status = Some(("Select a row first.".to_string(), "warn".to_string()));
                    }
                    Some(index) if index < urls.len() => {
                        let url = urls.remove(index);
                        active.remove(&url);
                        *selected = None;
                        set_setting(
                            "subscription_list",
                            json!(active.iter().cloned().collect::<Vec<String>>()),
                        );
                        *status = Some(("Removed 1 subscription".to_string(), "ok".to_string()));
                    }
                    Some(_) => {
                        *selected = None;
                    }
                }
            }
        }
        Dialog::About => {
            dialog_window(
                ctx,
                egui::RichText::new("About")
                    .font(theme::font(10.5, true))
                    .color(col("FG")),
                width,
                |ui| {
                ui.horizontal(|ui| {
                    let (logo_rect, _) =
                        ui.allocate_exact_size(Vec2::splat(58.0), Sense::hover());
                    crate::ui::logo::paint(ui.painter(), logo_rect);
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        widgets::display(ui, "Auto V2Ray Client", 14.0, col("FG"));
                        widgets::label(
                            ui,
                            &format!("Version {}", crate::ui::app::APP_VERSION),
                            9.0,
                            col("FG_MUTED"),
                        );
                    });
                });
                ui.add_space(10.0);
                widgets::wrapped(
                    ui,
                    "A simple Windows app to scan, test and connect V2Ray, sing-box \
                     and Psiphon configs. One window, a few clicks, a secure connection.",
                    9.4,
                    col("FG"),
                );
                ui.add_space(8.0);
                widgets::card_frame()
                    .inner_margin(egui::Margin::symmetric(12.0, 9.0))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        widgets::label_bold(ui, "SOURCE CODE", 8.0, col("FG_MUTED"));
                        ui.add_space(2.0);
                        widgets::link(
                            ui,
                            "github.com/cptmehdi/autov2rayclient",
                            crate::ui::app::REPO_URL,
                        );
                    });
                ui.add_space(8.0);
                widgets::wrapped(
                    ui,
                    &format!("Assets folder:\n{}", crate::state::assets().display()),
                    8.3,
                    col("FG_MUTED"),
                );
                widgets::muted(
                    ui,
                    &format!(
                        "Xray {}   ·   sing-box {}   ·   Psiphon {}",
                        get_local_xray_version().unwrap_or_else(|| "missing".to_string()),
                        get_local_singbox_version().unwrap_or_else(|| "missing".to_string()),
                        get_local_psiphone_version_wrapper(),
                    ),
                    8.5,
                );
                ui.add_space(4.0);
                ui.collapsing("Microsoft Fluent Emoji license", |ui| {
                    widgets::wrapped(ui, include_str!("../../fluentui-emoji-main/LICENSE"), 8.5, col("FG"));
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::primary_button(ui, "OK", true).clicked() {
                            close = true;
                        }
                    });
                });
            });
        }
    }

    if close {
        if let Dialog::Message { on_yes, .. } = &mut dialog {
            if let Some(action) = on_yes.take() {
                action(app);
            }
        }
        stay = false;
    }
    // A button inside the dialog may have opened another one (Settings →
    // Subscriptions); in that case leave the new dialog in place.
    if app.dialog.is_some() {
        return;
    }
    if stay {
        app.dialog = Some(dialog);
    }
}

fn get_local_psiphone_version_wrapper() -> String {
    get_local_psiphon_version().unwrap_or_else(|| "missing".to_string())
}

fn filter_row(ui: &mut egui::Ui, title: &str, on: &mut bool, value: &mut String, unit: &str) {
    // One fixed block for the whole right side: field + gap + unit. Sizing the
    // block (not the texts) is what keeps the three rectangles identical —
    // "%" is narrower than "ms" and used to pull its field out of line.
    const FIELD_W: f32 = 96.0;
    const GAP_W: f32 = 8.0;
    const UNIT_W: f32 = 26.0;
    ui.horizontal(|ui| {
        widgets::checkbox(ui, on, title);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (slot, _) = ui.allocate_exact_size(
                Vec2::new(FIELD_W + GAP_W + UNIT_W, 22.0),
                Sense::hover(),
            );
            let field = egui::Rect::from_min_size(slot.min, Vec2::new(FIELD_W, slot.height()));
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(field)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    ui.add_enabled_ui(*on, |ui| {
                        widgets::text_edit(ui, &format!("filter-{title}"), value, FIELD_W, "");
                    });
                },
            );
            ui.painter().text(
                Pos2::new(slot.right(), slot.center().y),
                Align2::RIGHT_CENTER,
                unit,
                theme::font(8.5, false),
                col("FG_MUTED"),
            );
        });
    });
}

fn save_settings_dialog(
    include_scan: bool,
    passes: usize,
    timeout: usize,
    probes: usize,
    max_on: bool,
    max_text: &str,
) -> Result<(), String> {
    set_setting("run_realdelay", json!(true));
    set_setting("realdelay_passes", json!(PASSES[passes]));
    set_setting("realdelay_timeout", json!(TIMEOUTS[timeout]));
    set_setting("run_youtube", json!(false));
    set_setting("run_loss", json!(true));
    set_setting("loss_probes", json!(PROBES[probes]));
    if include_scan {
        let mut max_servers = 0u64;
        if max_on {
            let raw = max_text.trim();
            if !raw.is_empty() && raw != "0" {
                if !raw.chars().all(|c| c.is_ascii_digit()) || raw.parse::<u64>().unwrap_or(0) == 0 {
                    return Err(
                        "Servers to scan must be a positive whole number (digits only).\n\nLeave \
                         empty or enter 0 for no limit, or untick the checkbox to disable the \
                         limit entirely."
                            .to_string(),
                    );
                }
                max_servers = raw.parse::<u64>().unwrap_or(0);
            }
        }
        set_setting("max_servers_enabled", json!(max_on));
        set_setting(
            "max_servers_to_scan",
            json!(if max_on { max_servers.to_string() } else { String::new() }),
        );
    }
    let (ok, message) = save_settings(settings_snapshot());
    if ok {
        Ok(())
    } else {
        Err(message)
    }
}

fn parse_filter(raw: &str, allow_zero: bool) -> Option<f64> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    match raw.parse::<f64>() {
        Ok(value) if value < 0.0 => Some(f64::NAN),
        Ok(value) if value == 0.0 && !allow_zero => None,
        Ok(value) => Some(value),
        Err(_) => Some(f64::NAN),
    }
}

#[allow(clippy::too_many_arguments)]
fn persist_filters(
    scan_mode: bool,
    tcp_on: bool,
    tcp: &str,
    real_on: bool,
    real: &str,
    loss_on: bool,
    loss: &str,
    auto_tcp: bool,
    auto_real: bool,
) {
    if !scan_mode {
        return;
    }
    set_setting("filter_tcp_enabled", json!(tcp_on));
    set_setting("filter_tcp_value", json!(tcp.trim()));
    set_setting("filter_real_enabled", json!(real_on));
    set_setting("filter_real_value", json!(real.trim()));
    set_setting("filter_loss_enabled", json!(loss_on));
    set_setting("filter_loss_value", json!(loss.trim()));
    set_setting("auto_remove_after_tcping", json!(auto_tcp));
    set_setting("auto_remove_after_realdelay", json!(auto_real));
    let _ = save_settings(settings_snapshot());
}

/// Returns `None` when no filter was enabled, otherwise how many rows went away.
fn apply_filters(
    app: &mut App,
    tcp: Option<f64>,
    real: Option<f64>,
    loss: Option<f64>,
) -> Option<usize> {
    if tcp.is_none() && real.is_none() && loss.is_none() {
        return None;
    }
    let before = app.list.entries.len();
    app.list.entries.retain(|entry| {
        if let Some(limit) = tcp {
            if entry.tcping_tested {
                match entry.tcping_ms {
                    Some(value) if value <= limit => {}
                    _ => return false,
                }
            }
        }
        if let Some(limit) = real {
            if entry.real_tested {
                match entry.real_ms {
                    Some(value) if value <= limit => {}
                    _ => return false,
                }
            }
        }
        if let Some(limit) = loss {
            if entry.loss_tested {
                match entry.loss {
                    Some(value) if value <= limit => {}
                    _ => return false,
                }
            }
        }
        true
    });
    for (index, entry) in app.list.entries.iter_mut().enumerate() {
        entry.index = index;
    }
    app.list.persist();
    Some(before - app.list.entries.len())
}
