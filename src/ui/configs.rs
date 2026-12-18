//! Config list (scan pool / saved) and the upstream picker.

use std::collections::BTreeSet;
use std::time::Instant;

use eframe::egui::{self, Pos2};
use serde_json::json;

use crate::config::{BROWSER_TEST_TIMEOUT, FAST_LATENCY_MS};
use crate::latency::{manual_test_single, realdelay_single, tcping_all, youtube_test_single};
use crate::model::{ConfigEntry, Server};
use crate::net::{fetch_links, outbound_has_tls};
use crate::parse::{parse, parse_imported_text};
use crate::state::abort_requested;
use crate::storage::{
    get_max_servers_to_scan, load_saved_configs, load_saved_tests, load_scan_pool,
    save_alive_links, save_saved_tests, save_scan_pool, set_setting, tests_snapshot, SETTINGS,
};
use crate::sys::copy_to_clipboard;
use crate::theme::col;
use crate::ui::app::{App, Screen};
use crate::ui::widgets::{self, PopupItem};
use crate::ui_bridge::{self, Reply};

const COLUMN_KEYS: [&str; 7] = ["idx", "tcp", "real", "loss", "youtube", "tls", "name"];

// -- keyboard ----------------------------------------------------------

/// Shortcuts belong to the list only while no modal, menu or text field owns
/// the keyboard.
fn list_has_keyboard(app: &App, ctx: &egui::Context) -> bool {
    app.dialog.is_none() && app.popup.is_none() && !ctx.wants_keyboard_input()
}

/// Consumes a matching key press and reports whether Shift was held with it.
///
/// Rows are painted by hand, so egui's built-in widget shortcuts never apply;
/// consuming the events here also stops the scroll area from reacting to the
/// same arrow keys.
fn take_key(ctx: &egui::Context, key: egui::Key, ctrl: bool) -> Option<bool> {
    ctx.input_mut(|input| {
        let mut shift = None;
        input.events.retain(|event| {
            if let egui::Event::Key {
                key: pressed,
                pressed: true,
                modifiers,
                ..
            } = event
            {
                let has_ctrl = modifiers.ctrl || modifiers.command || modifiers.mac_cmd;
                if *pressed == key && has_ctrl == ctrl && !modifiers.alt {
                    shift = Some(modifiers.shift);
                    return false;
                }
            }
            true
        });
        shift
    })
}

fn move_current(app: &mut App, delta: isize, extend: bool) {
    let keys: Vec<String> = app
        .list
        .order()
        .into_iter()
        .map(|index| app.list.entries[index].link.clone())
        .collect();
    let Some(last) = keys.len().checked_sub(1) else {
        return;
    };
    let position = app
        .list
        .current
        .as_ref()
        .and_then(|current| keys.iter().position(|key| key == current));
    let target = match position {
        Some(position) => (position as isize + delta).clamp(0, last as isize) as usize,
        None if delta < 0 => last,
        None => 0,
    };
    select_row(&mut app.list.current, &mut app.list.selected, keys[target].clone(), extend);
}

fn move_upstream(app: &mut App, delta: isize, extend: bool) {
    let keys: Vec<String> = app
        .upstream
        .entries
        .iter()
        .map(|entry| entry.link.clone())
        .collect();
    let Some(last) = keys.len().checked_sub(1) else {
        return;
    };
    let position = app
        .upstream
        .current
        .as_ref()
        .and_then(|current| keys.iter().position(|key| key == current));
    let target = match position {
        Some(position) => (position as isize + delta).clamp(0, last as isize) as usize,
        None if delta < 0 => last,
        None => 0,
    };
    select_row(
        &mut app.upstream.current,
        &mut app.upstream.selected,
        keys[target].clone(),
        extend,
    );
}

fn select_row(
    current: &mut Option<String>,
    selected: &mut BTreeSet<String>,
    key: String,
    extend: bool,
) {
    *current = Some(key.clone());
    if !extend {
        selected.clear();
    }
    selected.insert(key);
}

pub struct ListState {
    pub entries: Vec<ConfigEntry>,
    pub selected: BTreeSet<String>,
    pub current: Option<String>,
    pub sort_col: usize,
    pub sort_reverse: bool,
    pub scan: bool,
    /// Game mode: the list connects with the online-game TUN preset.
    pub game: bool,
    pub allow_save: bool,
    pub allow_filters: bool,
    pub persist_imports: bool,
    pub title: String,
    pub subtitle: String,
    pub status: (String, String),
    pub busy: bool,
    pub reply: Option<Reply>,
    pub last_click: Option<(String, Option<Instant>)>,
}

impl Default for ListState {
    fn default() -> Self {
        let mut sort_col = 0usize;
        let mut sort_reverse = false;
        if let Some(data) = SETTINGS.lock().ok() {
            if let Some(name) = data.get("sort_column").and_then(|v| v.as_str()) {
                if let Some(index) = COLUMN_KEYS.iter().position(|key| *key == name) {
                    sort_col = index;
                }
            }
            sort_reverse = data
                .get("sort_reverse")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
        }
        ListState {
            entries: Vec::new(),
            selected: BTreeSet::new(),
            current: None,
            sort_col,
            sort_reverse,
            scan: true,
            game: false,
            allow_save: true,
            allow_filters: true,
            persist_imports: false,
            title: "Scan & Connect".to_string(),
            subtitle: String::new(),
            status: (String::new(), "muted".to_string()),
            busy: false,
            reply: None,
            last_click: None,
        }
    }
}

fn rows_from_links(links: Vec<String>, tests: Option<&serde_json::Map<String, serde_json::Value>>) -> Vec<ConfigEntry> {
    let mut entries = Vec::with_capacity(links.len());
    for link in links {
        let Ok((name, outbound)) = parse(&link) else {
            crate::log::debug("[list] saved parse failed");
            continue;
        };
        let mut entry = ConfigEntry::new(name, Some(outbound), link.clone());
        if let Some(tests) = tests {
            if let Some(data) = tests.get(&link) {
                entry.apply_tests_json(data);
            }
        }
        entry.index = entries.len();
        entries.push(entry);
    }
    entries
}

impl ListState {
    pub fn begin_scan(&mut self, reply: Reply) {
        let mut entries: Vec<ConfigEntry> = Vec::new();
        for mut entry in load_scan_pool() {
            if entry.link.is_empty() {
                continue;
            }
            let Ok((name, outbound)) = parse(&entry.link) else {
                continue;
            };
            entry.name = name;
            entry.ob = Some(outbound);
            entry.index = entries.len();
            entries.push(entry);
        }
        self.entries = entries;
        self.reply = Some(reply);
        self.scan = true;
        self.game = false;
        self.allow_save = true;
        self.allow_filters = true;
        self.persist_imports = false;
        self.title = "Scan & Connect".to_string();
        self.subtitle = format!(
            "{} config(s) in pool — scan, test, import, or connect",
            self.entries.len()
        );
        self.selected.clear();
        self.current = self.entries.first().map(|entry| entry.link.clone());
        self.status = (String::new(), "muted".to_string());
        self.busy = false;
        if let Some(first) = self.entries.first() {
            self.selected.insert(first.link.clone());
        }
    }

    pub fn begin_saved(
        &mut self,
        entries: Vec<ConfigEntry>,
        title: String,
        subtitle: Option<String>,
        game: bool,
        reply: Reply,
    ) {
        let mut entries = entries;
        for (index, entry) in entries.iter_mut().enumerate() {
            entry.index = index;
        }
        let count = entries.len();
        self.entries = entries;
        self.reply = Some(reply);
        self.scan = false;
        self.game = game;
        self.allow_save = false;
        self.allow_filters = false;
        self.persist_imports = true;
        self.title = title;
        self.subtitle = subtitle.unwrap_or_else(|| {
            format!("{count} saved config(s) — test, remove, or connect")
        });
        self.selected.clear();
        self.current = self.entries.first().map(|entry| entry.link.clone());
        if let Some(first) = self.entries.first() {
            self.selected.insert(first.link.clone());
        }
        self.status = if count == 0 {
            (
                "No saved configs yet — run Scan & Connect, then use “Save” from the row \
                 context menu."
                    .to_string(),
                "muted".to_string(),
            )
        } else {
            (String::new(), "muted".to_string())
        };
        self.busy = false;
    }

    pub fn order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.entries.len()).collect();
        let key = self.sort_col;
        order.sort_by(|a, b| {
            let ea = &self.entries[*a];
            let eb = &self.entries[*b];
            let ordering = match key {
                1 => metric(ea.tcping_ms).partial_cmp(&metric(eb.tcping_ms)),
                2 => metric(ea.real_ms).partial_cmp(&metric(eb.real_ms)),
                3 => metric(ea.loss).partial_cmp(&metric(eb.loss)),
                4 => metric(ea.yt_ms).partial_cmp(&metric(eb.yt_ms)),
                5 => Some(tls_flag(ea).cmp(&tls_flag(eb))),
                6 => Some(ea.name.to_lowercase().cmp(&eb.name.to_lowercase())),
                _ => Some(ea.index.cmp(&eb.index)),
            };
            ordering.unwrap_or(std::cmp::Ordering::Equal)
        });
        if self.sort_reverse {
            order.reverse();
        }
        order
    }

    pub fn persist(&self) {
        if self.scan {
            save_scan_pool(&self.entries);
        } else {
            save_saved_tests(tests_snapshot(&self.entries));
        }
    }

    fn entries_for(&self, links: &[String]) -> Vec<ConfigEntry> {
        self.entries
            .iter()
            .filter(|entry| links.iter().any(|link| link == &entry.link))
            .cloned()
            .collect()
    }

    fn selected_links(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|entry| self.selected.contains(&entry.link))
            .map(|entry| entry.link.clone())
            .collect()
    }

    pub fn set_status(&mut self, text: String, kind: &str) {
        self.status = (text, kind.to_string());
    }

    pub fn finish(&mut self, value: Option<(String, String)>) {
        if let Some(reply) = self.reply.take() {
            match reply {
                Reply::Pair(tx) => {
                    let _ = tx.send(value);
                }
                other => other.cancel(),
            }
        }
    }

    // -- test result application ---------------------------------------

    pub fn apply_tcping(&mut self, values: Vec<(String, Option<f64>)>) {
        let mut responded = 0;
        for (link, ms) in &values {
            if ms.is_some() {
                responded += 1;
            }
            if let Some(entry) = self.entries.iter_mut().find(|entry| &entry.link == link) {
                entry.tcping_tested = true;
                entry.tcping_ms = *ms;
            }
        }
        let removed = self.auto_remove("tcping");
        self.persist();
        let total = values.len();
        let mut message = format!("TCPing complete — {responded}/{total} responded (selected).");
        if removed > 0 {
            message.push_str(&format!("  ·  auto-removed {removed} timeout(s)"));
        }
        self.set_status(message, "ok");
        self.busy = false;
    }

    pub fn apply_realdelay(&mut self, link: &str, ms: Option<f64>) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.link == link) {
            entry.real_tested = true;
            entry.real_ms = ms;
        }
        self.persist();
    }

    pub fn finish_realdelay(&mut self, total: usize) {
        let removed = self.auto_remove("realdelay");
        self.persist();
        let mut message = format!("Real-delay complete ({total} selected).");
        if removed > 0 {
            message.push_str(&format!("  ·  auto-removed {removed} timeout(s)"));
        }
        self.set_status(message, "ok");
        self.busy = false;
    }

    pub fn apply_loss(&mut self, link: &str, loss: Option<f64>, latency: Option<f64>) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.link == link) {
            entry.real_tested = true;
            entry.loss_tested = true;
            entry.loss = loss;
            if entry.real_ms.is_none() {
                if let Some(latency) = latency {
                    entry.real_ms = Some(latency);
                }
            }
        }
        self.persist();
    }

    pub fn apply_youtube(&mut self, link: &str, ok: bool, ms: Option<f64>) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.link == link) {
            entry.yt_tested = true;
            entry.yt_ok = Some(ok);
            entry.yt_ms = if ok { ms } else { None };
        }
        self.persist();
    }

    pub fn finish_simple(&mut self, message: String) {
        self.persist();
        self.set_status(message, "ok");
        self.busy = false;
    }

    fn auto_remove(&mut self, stage: &str) -> usize {
        if !self.scan {
            return 0;
        }
        let settings = SETTINGS.lock().unwrap();
        let enabled = match stage {
            "tcping" => settings
                .get("auto_remove_after_tcping")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            "realdelay" => settings
                .get("auto_remove_after_realdelay")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            _ => false,
        };
        drop(settings);
        if !enabled {
            return 0;
        }
        let before = self.entries.len();
        match stage {
            "tcping" => self
                .entries
                .retain(|entry| !(entry.tcping_tested && entry.tcping_ms.is_none())),
            _ => self
                .entries
                .retain(|entry| !(entry.real_tested && entry.real_ms.is_none())),
        }
        let removed = before - self.entries.len();
        for (index, entry) in self.entries.iter_mut().enumerate() {
            entry.index = index;
        }
        removed
    }

    fn invalid_entries(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|entry| {
                (entry.tcping_tested && entry.tcping_ms.is_none())
                    || (entry.real_tested && entry.real_ms.is_none())
                    || (entry.loss_tested && entry.loss.map(|loss| loss >= 100.0).unwrap_or(false))
                    || (entry.yt_tested && entry.yt_ok == Some(false))
            })
            .map(|entry| entry.link.clone())
            .collect()
    }
}

fn metric(value: Option<f64>) -> f64 {
    value.unwrap_or(1.0e18)
}

fn tls_flag(entry: &ConfigEntry) -> u8 {
    match &entry.ob {
        Some(outbound) if outbound_has_tls(outbound) => 1,
        _ => 0,
    }
}

fn metric_text(value: Option<f64>, tested: bool) -> String {
    match value {
        Some(ms) => format!("{ms:.0} ms"),
        None if tested => "Timeout".to_string(),
        None => "—".to_string(),
    }
}

// -- drawing -----------------------------------------------------------

pub fn draw_list(app: &mut App, ui: &mut egui::Ui) {
    let title = app.list.title.clone();
    let subtitle = app.list.subtitle.clone();
    app.set_footer(&format!("{} config(s)", app.list.entries.len()));

    let mut open_settings = false;
    let mut open_filters = false;
    let mut back = false;
    let mut update_servers = false;
    let mut connect: Option<&'static str> = None;
    let mut delete_invalid = false;
    let mut clear_all = false;

    let mut copy = false;
    let mut save = false;
    let mut delete_rows = false;
    let mut scroll_to: Option<String> = None;
    if list_has_keyboard(app, ui.ctx()) {
        let ctx = ui.ctx();
        if take_key(ctx, egui::Key::A, true).is_some() {
            app.list.selected = app
                .list
                .entries
                .iter()
                .map(|entry| entry.link.clone())
                .collect();
        }
        if take_key(ctx, egui::Key::C, true).is_some() {
            copy = true;
        }
        if app.list.allow_save && take_key(ctx, egui::Key::S, true).is_some() {
            save = true;
        }
        if app.list.allow_filters && take_key(ctx, egui::Key::F, true).is_some() {
            open_filters = true;
        }
        if take_key(ctx, egui::Key::Delete, false).is_some()
            || take_key(ctx, egui::Key::Backspace, false).is_some()
        {
            delete_rows = true;
        }
        if app.list.current.is_some() && take_key(ctx, egui::Key::Enter, false).is_some() {
            connect = Some(if app.list.game { "game" } else { "proxy" });
        }
        if take_key(ctx, egui::Key::Escape, false).is_some() {
            back = true;
        }
        if let Some(shift) = take_key(ctx, egui::Key::ArrowDown, false) {
            move_current(app, 1, shift);
            scroll_to = app.list.current.clone();
        }
        if let Some(shift) = take_key(ctx, egui::Key::ArrowUp, false) {
            move_current(app, -1, shift);
            scroll_to = app.list.current.clone();
        }
        if let Some(shift) = take_key(ctx, egui::Key::End, false) {
            move_current(app, isize::MAX / 2, shift);
            scroll_to = app.list.current.clone();
        }
        if let Some(shift) = take_key(ctx, egui::Key::Home, false) {
            move_current(app, isize::MIN / 2, shift);
            scroll_to = app.list.current.clone();
        }
    }

    ui.horizontal(|ui| {
        ui.vertical(|ui| ui.add(egui::Label::new(
            egui::RichText::new(&title).font(crate::theme::display(19.0)).color(col("FG")),
        )));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::button(ui, "⚙  Settings", widgets::Variant::Normal, true).clicked() {
                open_settings = true;
            }
            if app.list.allow_filters
                && widgets::button(ui, "▼  Filters", widgets::Variant::Normal, true).clicked()
            {
                open_filters = true;
            }
        });
    });
    if !subtitle.is_empty() {
        widgets::wrapped(ui, &subtitle, 9.3, col("FG_MUTED"));
    }
    ui.add_space(2.0);

    let order = app.list.order();
    let columns = [
        widgets::Column { title: "#", width: 42.0, left: false },
        widgets::Column { title: "TCP", width: 76.0, left: false },
        widgets::Column { title: "Delay", width: 86.0, left: false },
        widgets::Column { title: "Loss", width: 62.0, left: false },
        widgets::Column { title: "YT", width: 78.0, left: false },
        widgets::Column { title: "TLS", width: 44.0, left: false },
        widgets::Column { title: "Name", width: 380.0, left: true },
    ];

    let mut rows: Vec<widgets::TableRow> = Vec::with_capacity(order.len());
    for (position, index) in order.iter().enumerate() {
        let entry = &app.list.entries[*index];
        let tcp = metric_text(entry.tcping_ms, entry.tcping_tested);
        let real = metric_text(entry.real_ms, entry.real_tested);
        let loss = match entry.loss {
            Some(loss) => format!("{loss:.0}%"),
            None if entry.loss_tested => "Timeout".to_string(),
            None => "—".to_string(),
        };
        let youtube = match (entry.yt_ok, entry.yt_ms) {
            (Some(true), Some(ms)) => format!("{ms:.0} ms"),
            (Some(false), _) => "Timeout".to_string(),
            _ if entry.yt_tested => "Timeout".to_string(),
            _ => "—".to_string(),
        };
        let tls = if tls_flag(entry) == 1 { "✓".to_string() } else { String::new() };
        let fast = entry.real_ms.map(|ms| ms <= FAST_LATENCY_MS).unwrap_or(false);
        let timed_out = [&tcp, &real, &loss, &youtube]
            .iter()
            .any(|value| value.contains("Timeout"));
        let fg = if timed_out {
            col("ROW_TIMEOUT_FG")
        } else if fast {
            col("ROW_FAST_FG")
        } else {
            col("FG")
        };
        rows.push(widgets::TableRow {
            cells: vec![
                (position + 1).to_string(),
                tcp,
                real,
                loss,
                youtube,
                tls,
                entry.name.clone(),
            ],
            fg,
            bg: if fast { Some(col("ROW_FAST_BG")) } else { None },
            key: entry.link.clone(),
        });
    }

    let mut context: Option<Pos2> = None;
    let mut double: Option<String> = None;
    let mut clicked: Option<String> = None;
    let mut header: Option<usize> = None;
    // The footer is reserved against the bottom of the screen first, so the
    // table takes exactly the height that is left. Sizing the table from a
    // guessed footer height left the danger row hanging off the bottom edge.
    let (text, kind) = app.list.status.clone();
    // Square top corners: the footer continues the table card, so the two read
    // as one panel instead of buttons floating on the page background.
    egui::TopBottomPanel::bottom("list-footer")
        .frame(
            egui::Frame::none()
                .fill(col("BG_CARD"))
                .stroke(egui::Stroke::new(1.0_f32, col("BORDER")))
                .rounding(egui::Rounding {
                    nw: 0.0,
                    ne: 0.0,
                    sw: 14.0,
                    se: 14.0,
                })
                .inner_margin(egui::Margin::symmetric(10.0, 8.0)),
        )
        .show_inside(ui, |ui| {
            if !text.is_empty() {
                widgets::wrapped(ui, &text, 8.4, crate::theme::status_color(&kind));
            }
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                if widgets::button(ui, "← Back", widgets::Variant::Normal, true).clicked() {
                    back = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if app.list.game {
                        // The game preset always tunnels, so there is nothing
                        // to choose between here.
                        if widgets::primary_button(ui, "Connect Game Mode", true).clicked() {
                            connect = Some("game");
                        }
                    } else {
                        if widgets::primary_button(ui, "Connect Tunnel", true).clicked() {
                            connect = Some("tunnel");
                        }
                        if widgets::primary_button(ui, "Connect Proxy", true).clicked() {
                            connect = Some("proxy");
                        }
                    }
                    if app.list.scan
                        && widgets::primary_button(ui, "Update Servers", true).clicked()
                    {
                        update_servers = true;
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if widgets::button(ui, "Clear All", widgets::Variant::Danger, true).clicked() {
                        clear_all = true;
                    }
                    if widgets::button(ui, "Delete Invalid", widgets::Variant::Danger, true)
                        .clicked()
                    {
                        delete_invalid = true;
                    }
                });
            });
        });
    egui::Frame::none()
        .fill(col("BG_CARD"))
        .rounding(egui::Rounding {
            nw: 14.0,
            ne: 14.0,
            sw: 0.0,
            se: 0.0,
        })
        .inner_margin(egui::Margin::same(4.0))
        .show(ui, |ui| {
            let height = ui.available_height().max(140.0);
            let out = widgets::table(
                ui,
                &columns,
                &rows,
                &app.list.selected,
                Some(app.list.sort_col),
                app.list.sort_reverse,
                height,
                scroll_to.as_deref(),
            );
            header = out.header;
            clicked = out.clicked;
            double = out.double;
            context = out.context.map(|(_, pos)| pos);
        });

    if let Some(column) = header {
        if app.list.sort_col == column {
            app.list.sort_reverse = !app.list.sort_reverse;
        } else {
            app.list.sort_col = column;
            app.list.sort_reverse = false;
        }
        if app.list.scan {
            set_setting(
                "sort_column",
                json!(COLUMN_KEYS.get(column).copied().unwrap_or("idx")),
            );
            set_setting("sort_reverse", json!(app.list.sort_reverse));
            let _ = crate::storage::persist_settings();
        }
    }
    let (ctrl, shift) = ui.input(|input| {
        (
            input.modifiers.ctrl || input.modifiers.command || input.modifiers.mac_cmd,
            input.modifiers.shift,
        )
    });
    if let Some(key) = clicked {
        select_clicked(app, key, ctrl, shift);
    }
    if let Some(key) = double {
        app.list.current = Some(key);
        connect = Some("proxy");
    }


    if let Some(pos) = context {
        list_context_menu(app, pos);
    }
    if open_settings {
        app.open_settings(app.list.scan);
    }
    if open_filters {
        app.open_filters();
    }
    if update_servers {
        start_update_servers(app);
    }
    if let Some(mode) = connect {
        connect_selected(app, mode);
    }
    if copy {
        copy_selected(app);
    }
    if save {
        save_selected(app);
    }
    if delete_rows {
        delete_selected(app);
    }
    if back {
        app.list.finish(None);
        app.list.status = (String::new(), "muted".to_string());
    }
    if delete_invalid {
        delete_invalid_entries(app);
    }
    if clear_all {
        clear_all_entries(app);
    }
}

/// Click semantics for the config list: a plain click replaces the selection,
/// Ctrl toggles one row, and Shift extends from the current row.
fn select_clicked(app: &mut App, key: String, ctrl: bool, shift: bool) {
    if ctrl {
        if !app.list.selected.remove(&key) {
            app.list.selected.insert(key.clone());
        }
    } else if shift {
        let keys: Vec<String> = app
            .list
            .order()
            .into_iter()
            .map(|index| app.list.entries[index].link.clone())
            .collect();
        let anchor = app
            .list
            .current
            .as_ref()
            .and_then(|current| keys.iter().position(|candidate| candidate == current));
        let target = keys.iter().position(|candidate| *candidate == key);
        match (anchor, target) {
            (Some(anchor), Some(target)) if anchor != target => {
                let (start, end) = if anchor < target {
                    (anchor, target)
                } else {
                    (target, anchor)
                };
                app.list.selected = keys[start..=end].iter().cloned().collect();
            }
            _ => {
                app.list.selected.clear();
                app.list.selected.insert(key.clone());
            }
        }
    } else {
        app.list.selected.clear();
        app.list.selected.insert(key.clone());
    }
    app.list.current = Some(key);
}

fn list_context_menu(app: &mut App, pos: Pos2) {
    let mut items: Vec<PopupItem> = Vec::new();
    items.push(PopupItem::item("TCPing", |app: &mut App| start_tcping(app)));
    items.push(PopupItem::item("Real-Delay", |app: &mut App| start_realdelay(app)));
    items.push(PopupItem::item("Packet-Loss Test", |app: &mut App| start_loss(app)));
    items.push(PopupItem::item("YouTube Test", |app: &mut App| start_youtube(app)));
    items.push(PopupItem::sep());
    items.push(PopupItem::item("Copy", |app: &mut App| copy_selected(app)));
    if app.list.allow_save {
        items.push(PopupItem::item("Save", |app: &mut App| save_selected(app)));
    }
    items.push(PopupItem::sep());
    items.push(PopupItem::item("Select All", |app: &mut App| {
        app.list.selected = app.list.entries.iter().map(|entry| entry.link.clone()).collect();
    }));
    items.push(PopupItem::item("Import configs from clipboard", |app: &mut App| {
        import_clipboard(app)
    }));
    items.push(PopupItem::sep());
    items.push(PopupItem::item("Delete", |app: &mut App| delete_selected(app)).danger());
    app.show_popup(pos, items);
}

fn connect_selected(app: &mut App, mode: &str) {
    let Some(link) = app.list.current.clone() else {
        app.list.set_status("Select a row first.".to_string(), "warn");
        return;
    };
    if link.is_empty() {
        app.list
            .set_status("This row has no config link.".to_string(), "warn");
        return;
    }
    app.list.persist();
    app.list.finish(Some((mode.to_string(), link)));
}

// -- tests -------------------------------------------------------------

fn servers_for(app: &App, links: &[String]) -> Vec<Server> {
    app.list
        .entries_for(links)
        .into_iter()
        .map(|entry| entry.server())
        .collect()
}

fn start_tcping(app: &mut App) {
    if app.list.busy {
        app.list.set_status("A task is already running.".to_string(), "warn");
        return;
    }
    let links = app.list.selected_links();
    if links.is_empty() {
        app.list
            .set_status("Select at least one row first.".to_string(), "warn");
        return;
    }
    let servers = servers_for(app, &links);
    app.list.busy = true;
    app.list
        .set_status(format!("TCPing {} selected config(s)…", links.len()), "accent");
    std::thread::Builder::new()
        .name("ui-tcping".to_string())
        .spawn(move || {
            let ranked = tcping_all(&servers);
            let values: Vec<(String, Option<f64>)> = links
                .iter()
                .enumerate()
                .map(|(index, link)| {
                    let ms = ranked
                        .iter()
                        .find(|(_, position)| *position == index)
                        .map(|(ms, _)| *ms);
                    (link.clone(), ms)
                })
                .collect();
            ui_bridge::post(move |app: &mut App| app.list.apply_tcping(values));
        })
        .ok();
}

fn start_realdelay(app: &mut App) {
    if app.list.busy {
        app.list.set_status("A task is already running.".to_string(), "warn");
        return;
    }
    let links = app.list.selected_links();
    if links.is_empty() {
        app.list
            .set_status("Select at least one row first.".to_string(), "warn");
        return;
    }
    let servers = servers_for(app, &links);
    app.list.busy = true;
    let total = links.len();
    std::thread::Builder::new()
        .name("ui-realdelay".to_string())
        .spawn(move || {
            for (index, server) in servers.iter().enumerate() {
                if abort_requested() {
                    break;
                }
                let link = links[index].clone();
                let name = server.0.clone();
                ui_bridge::post(move |app: &mut App| {
                    app.list
                        .set_status(format!("Real-delay {}/{}: {name}…", index + 1, total), "accent");
                });
                let ms = realdelay_single(server, None);
                ui_bridge::post(move |app: &mut App| app.list.apply_realdelay(&link, ms));
            }
            ui_bridge::post(move |app: &mut App| app.list.finish_realdelay(total));
        })
        .ok();
}

fn start_loss(app: &mut App) {
    if app.list.busy {
        app.list.set_status("A task is already running.".to_string(), "warn");
        return;
    }
    let links = app.list.selected_links();
    if links.is_empty() {
        app.list
            .set_status("Select at least one row first.".to_string(), "warn");
        return;
    }
    let servers = servers_for(app, &links);
    let probes = crate::storage::get_str("loss_probes")
        .parse::<usize>()
        .unwrap_or(30)
        .max(1);
    app.list.busy = true;
    let total = links.len();
    std::thread::Builder::new()
        .name("ui-loss".to_string())
        .spawn(move || {
            for (index, server) in servers.iter().enumerate() {
                if abort_requested() {
                    break;
                }
                let link = links[index].clone();
                let name = server.0.clone();
                ui_bridge::post(move |app: &mut App| {
                    app.list.set_status(
                        format!(
                            "Packet-loss ({probes} probes) {}/{}: {name}…",
                            index + 1,
                            total
                        ),
                        "accent",
                    );
                });
                let result = manual_test_single(
                    server,
                    false,
                    Some(BROWSER_TEST_TIMEOUT as f64),
                    Some(probes),
                );
                let loss = result.get("loss_pct").and_then(|value| value.as_f64());
                let latency = result.get("latency_ms").and_then(|value| value.as_f64());
                let failed = result.get("error").is_some();
                ui_bridge::post(move |app: &mut App| {
                    if failed {
                        app.list.apply_loss(&link, None, None);
                    } else {
                        app.list.apply_loss(&link, loss, latency);
                    }
                });
            }
            ui_bridge::post(move |app: &mut App| {
                app.list
                    .finish_simple(format!("Packet-loss complete ({total} selected)."));
            });
        })
        .ok();
}

fn start_youtube(app: &mut App) {
    if app.list.busy {
        app.list.set_status("A task is already running.".to_string(), "warn");
        return;
    }
    let links = app.list.selected_links();
    if links.is_empty() {
        app.list
            .set_status("Select at least one row first.".to_string(), "warn");
        return;
    }
    let servers = servers_for(app, &links);
    app.list.busy = true;
    let total = links.len();
    std::thread::Builder::new()
        .name("ui-youtube".to_string())
        .spawn(move || {
            for (index, server) in servers.iter().enumerate() {
                if abort_requested() {
                    break;
                }
                let link = links[index].clone();
                let name = server.0.clone();
                ui_bridge::post(move |app: &mut App| {
                    app.list
                        .set_status(format!("YouTube {}/{}: {name}…", index + 1, total), "accent");
                });
                let result = youtube_test_single(server);
                let ok = result
                    .get("youtube_ok")
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false);
                let ms = result.get("youtube_ms").and_then(|value| value.as_f64());
                let failed = result.get("error").is_some();
                ui_bridge::post(move |app: &mut App| {
                    if failed {
                        app.list.apply_youtube(&link, false, None);
                    } else {
                        app.list.apply_youtube(&link, ok, ms);
                    }
                });
            }
            ui_bridge::post(move |app: &mut App| {
                app.list
                    .finish_simple(format!("YouTube complete ({total} selected)."));
            });
        })
        .ok();
}

// -- clipboard / import ------------------------------------------------

fn copy_selected(app: &mut App) {
    let links = app.list.selected_links();
    if links.is_empty() {
        app.list
            .set_status("Select at least one row first.".to_string(), "warn");
        return;
    }
    if copy_to_clipboard(&links.join("\n")) {
        app.list.set_status(
            format!("Copied {} config link(s) to clipboard.", links.len()),
            "ok",
        );
    } else {
        app.list.set_status("Copy failed.".to_string(), "error");
    }
}

fn save_selected(app: &mut App) {
    let links = app.list.selected_links();
    if links.is_empty() {
        app.list
            .set_status("Select at least one row first.".to_string(), "warn");
        return;
    }
    let (added, skipped) = save_alive_links(&links);
    let mut message = format!("Saved {added} selected config(s) to saved_configs.txt");
    if skipped > 0 {
        message.push_str(&format!("  ·  {skipped} duplicate(s) skipped"));
    }
    app.list.set_status(message, "ok");
}

fn import_clipboard(app: &mut App) {
    if app.list.busy {
        app.list.set_status("A task is already running.".to_string(), "warn");
        return;
    }
    let text = crate::sys::clipboard_text();
    if text.trim().is_empty() {
        app.list
            .set_status("Clipboard is empty or unavailable.".to_string(), "warn");
        return;
    }
    let links = parse_imported_text(&text);
    if links.is_empty() {
        app.list
            .set_status("No config links found in clipboard.".to_string(), "warn");
        return;
    }
    let mut added: Vec<ConfigEntry> = Vec::new();
    for link in links {
        if app.list.entries.iter().any(|entry| entry.link == link) {
            continue;
        }
        let Ok((name, outbound)) = parse(&link) else {
            continue;
        };
        let mut entry = ConfigEntry::new(name, Some(outbound), link);
        entry.index = app.list.entries.len() + added.len();
        added.push(entry);
    }
    if added.is_empty() {
        app.list.set_status(
            "No new configs (all duplicates or unparseable).".to_string(),
            "warn",
        );
        return;
    }
    let mut saved = 0;
    if app.list.allow_save || app.list.persist_imports {
        let links: Vec<String> = added.iter().map(|entry| entry.link.clone()).collect();
        saved = save_alive_links(&links).0;
    }
    for entry in added.iter_mut() {
        entry.index = app.list.entries.len();
        app.list.entries.push(entry.clone());
    }
    app.list.persist();
    let count = added.len();
    if saved > 0 {
        app.list.set_status(
            format!("Imported {count} config(s) and saved them to saved_configs.txt."),
            "ok",
        );
    } else {
        app.list
            .set_status(format!("Imported {count} config(s) from clipboard."), "ok");
    }
}

fn start_update_servers(app: &mut App) {
    if app.list.busy {
        app.list.set_status("A task is already running.".to_string(), "warn");
        return;
    }
    app.list.busy = true;
    app.list.set_status("Fetching subscriptions…".to_string(), "accent");
    let existing: BTreeSet<String> = app.list.entries.iter().map(|entry| entry.link.clone()).collect();
    let count = app.list.entries.len();
    std::thread::Builder::new()
        .name("ui-update-servers".to_string())
        .spawn(move || {
            let max_servers = get_max_servers_to_scan();
            let links = fetch_links();
            let mut parsed: Vec<ConfigEntry> = Vec::new();
            for link in links {
                if existing.contains(&link) {
                    continue;
                }
                if let Some(limit) = max_servers {
                    if count + parsed.len() >= limit {
                        break;
                    }
                }
                if let Ok((name, outbound)) = parse(&link) {
                    parsed.push(ConfigEntry::new(name, Some(outbound), link));
                }
            }
            if parsed.is_empty() {
                let message = match max_servers {
                    Some(limit) if count >= limit => format!(
                        "Pool already at the configured limit ({limit}). Increase “Servers to \
                         scan” in Settings to add more."
                    ),
                    _ => "No new configs found.".to_string(),
                };
                ui_bridge::post(move |app: &mut App| {
                    app.list.set_status(message, "warn");
                    app.list.busy = false;
                });
                return;
            }
            ui_bridge::post(move |app: &mut App| {
                for entry in parsed.iter_mut() {
                    entry.index = app.list.entries.len();
                    app.list.entries.push(entry.clone());
                }
                let mut trimmed = 0;
                if let Some(limit) = max_servers {
                    if app.list.entries.len() > limit {
                        trimmed = app.list.entries.len() - limit;
                        app.list.entries.truncate(limit);
                        for (index, entry) in app.list.entries.iter_mut().enumerate() {
                            entry.index = index;
                        }
                    }
                }
                app.list.persist();
                let mut message = format!("Added {} new config(s) to pool.", parsed.len());
                if trimmed > 0 {
                    message.push_str(&format!(
                        "  ·  trimmed {trimmed} excess config(s) to respect the {} limit.",
                        max_servers.unwrap_or(0)
                    ));
                }
                message.push_str("  Right-click a row to test, save, or delete.");
                app.list.busy = false;
                app.list.set_status(message, "ok");
            });
        })
        .ok();
}

// -- deletion -----------------------------------------------------------

fn delete_selected(app: &mut App) {
    let links = app.list.selected_links();
    if links.is_empty() {
        app.list
            .set_status("Select at least one row first.".to_string(), "warn");
        return;
    }
    let count = links.len();
    app.confirm(
        "Delete selected configs",
        &format!("Delete {count} selected config(s)?\n\nThis cannot be undone."),
        move |app: &mut App| {
            let before = app.list.entries.len();
            app.list.entries.retain(|entry| !links.contains(&entry.link));
            for (index, entry) in app.list.entries.iter_mut().enumerate() {
                entry.index = index;
            }
            if !app.list.scan {
                crate::storage::remove_links_from_saved(&links);
            }
            app.list.selected.clear();
            app.list.persist();
            let deleted = before - app.list.entries.len();
            app.list.set_status(
                format!("Deleted {deleted} config(s) — {} remaining.", app.list.entries.len()),
                "ok",
            );
            if app.list.entries.is_empty() {
                app.list.finish(None);
            }
        },
    );
}

fn delete_invalid_entries(app: &mut App) {
    let links = app.list.invalid_entries();
    if links.is_empty() {
        app.list.set_status(
            "No invalid configs found (run tests first).".to_string(),
            "warn",
        );
        return;
    }
    let count = links.len();
    app.confirm(
        "Delete invalid configs",
        &format!(
            "Delete {count} invalid config(s)?\n\nThese were tested and either timed out or \
             failed YouTube."
        ),
        move |app: &mut App| {
            app.list.entries.retain(|entry| !links.contains(&entry.link));
            for (index, entry) in app.list.entries.iter_mut().enumerate() {
                entry.index = index;
            }
            if !app.list.scan {
                crate::storage::remove_links_from_saved(&links);
            }
            app.list.persist();
            app.list.set_status(
                format!(
                    "Deleted {count} invalid config(s) — {} remaining.",
                    app.list.entries.len()
                ),
                "ok",
            );
            if app.list.entries.is_empty() {
                app.list.finish(None);
            }
        },
    );
}

fn clear_all_entries(app: &mut App) {
    let count = app.list.entries.len();
    if count == 0 {
        app.list.set_status("Nothing to clear.".to_string(), "warn");
        return;
    }
    app.confirm(
        "Clear all configs",
        &format!("Remove all {count} config(s)?\n\nThis cannot be undone."),
        |app: &mut App| {
            app.list.entries.clear();
            app.list.selected.clear();
            if app.list.scan {
                save_scan_pool(&[]);
            } else {
                let _ = std::fs::write(crate::state::saved_file(), "");
                let _ = save_saved_tests(serde_json::Map::new());
            }
            app.list.persist();
            app.list.set_status("All configs cleared.".to_string(), "ok");
        },
    );
}

// -- upstream picker ----------------------------------------------------

pub enum UpstreamDone {
    Back,
    BackToPsiphon,
    Psiphon(String),
}

pub struct UpstreamState {
    pub entries: Vec<ConfigEntry>,
    pub selected: BTreeSet<String>,
    pub current: Option<String>,
    pub status: (String, String),
    pub busy: bool,
    pub reply: Option<Reply>,
    pub pick_for_psiphon: bool,
}

impl Default for UpstreamState {
    fn default() -> Self {
        UpstreamState {
            entries: Vec::new(),
            selected: BTreeSet::new(),
            current: None,
            status: (String::new(), "muted".to_string()),
            busy: false,
            reply: None,
            pick_for_psiphon: false,
        }
    }
}

impl UpstreamState {
    fn load(&mut self) {
        let tests = load_saved_tests();
        self.entries = rows_from_links(load_saved_configs(), Some(&tests));
        for (index, entry) in self.entries.iter_mut().enumerate() {
            entry.index = index;
        }
        self.selected.clear();
        self.current = self.entries.first().map(|entry| entry.link.clone());
        if let Some(first) = self.entries.first() {
            self.selected.insert(first.link.clone());
        }
        self.status = (String::new(), "muted".to_string());
        self.busy = false;
    }

    pub fn begin(&mut self, reply: Reply) {
        self.load();
        self.reply = Some(reply);
        self.pick_for_psiphon = false;
    }

    pub fn begin_pick(&mut self) {
        self.load();
        self.reply = None;
        self.pick_for_psiphon = true;
    }

    fn finish(&mut self, link: Option<String>) -> UpstreamDone {
        if self.pick_for_psiphon {
            self.pick_for_psiphon = false;
            return match link {
                Some(link) => UpstreamDone::Psiphon(link),
                None => UpstreamDone::BackToPsiphon,
            };
        }
        if let Some(reply) = self.reply.take() {
            match reply {
                Reply::Text(tx) => {
                    let _ = tx.send(link);
                }
                other => other.cancel(),
            }
        }
        UpstreamDone::Back
    }
}

pub fn draw_upstream(app: &mut App, ui: &mut egui::Ui) {
    let count = app.upstream.entries.len();
    app.set_footer(&format!("{count} saved config(s)"));
    widgets::header_row(
        ui,
        "Pick upstream config",
        &format!("{count} saved config(s) — run a real-delay test or connect one"),
    );

    let columns = [
        widgets::Column { title: "#", width: 44.0, left: false },
        widgets::Column { title: "Delay", width: 110.0, left: false },
        widgets::Column { title: "TLS", width: 50.0, left: false },
        widgets::Column { title: "Name", width: 460.0, left: true },
    ];
    let mut rows: Vec<widgets::TableRow> = Vec::new();
    for (index, entry) in app.upstream.entries.iter().enumerate() {
        let text = metric_text(entry.real_ms, entry.real_tested);
        let tls = if tls_flag(entry) == 1 { "✓".to_string() } else { String::new() };
        let fast = entry.real_ms.map(|ms| ms <= FAST_LATENCY_MS).unwrap_or(false);
        let fg = if text == "Timeout" {
            col("ROW_TIMEOUT_FG")
        } else if fast {
            col("ROW_FAST_FG")
        } else {
            col("FG")
        };
        rows.push(widgets::TableRow {
            cells: vec![
                (index + 1).to_string(),
                text,
                tls,
                entry.name.clone(),
            ],
            fg,
            bg: if fast { Some(col("ROW_FAST_BG")) } else { None },
            key: entry.link.clone(),
        });
    }

    let mut clicked = None;
    let mut double = None;
    let mut test = false;
    let mut back = false;
    let mut connect = false;
    let mut scroll_to: Option<String> = None;
    if list_has_keyboard(app, ui.ctx()) {
        let ctx = ui.ctx();
        if take_key(ctx, egui::Key::A, true).is_some() {
            app.upstream.selected = app
                .upstream
                .entries
                .iter()
                .map(|entry| entry.link.clone())
                .collect();
        }
        if take_key(ctx, egui::Key::Escape, false).is_some() {
            back = true;
        }
        if app.upstream.current.is_some() && take_key(ctx, egui::Key::Enter, false).is_some() {
            connect = true;
        }
        if let Some(shift) = take_key(ctx, egui::Key::ArrowDown, false) {
            move_upstream(app, 1, shift);
            scroll_to = app.upstream.current.clone();
        }
        if let Some(shift) = take_key(ctx, egui::Key::ArrowUp, false) {
            move_upstream(app, -1, shift);
            scroll_to = app.upstream.current.clone();
        }
        if let Some(shift) = take_key(ctx, egui::Key::End, false) {
            move_upstream(app, isize::MAX / 2, shift);
            scroll_to = app.upstream.current.clone();
        }
        if let Some(shift) = take_key(ctx, egui::Key::Home, false) {
            move_upstream(app, isize::MIN / 2, shift);
            scroll_to = app.upstream.current.clone();
        }
    }
    widgets::card_frame()
        .inner_margin(egui::Margin::same(4.0))
        .show(ui, |ui| {
            let height = (ui.available_height() - 90.0).max(140.0);
            let out = widgets::table(
                ui,
                &columns,
                &rows,
                &app.upstream.selected,
                None,
                false,
                height,
                scroll_to.as_deref(),
            );
            clicked = out.clicked;
            double = out.double;
        });
    if let Some(key) = clicked {
        app.upstream.current = Some(key.clone());
        app.upstream.selected.clear();
        app.upstream.selected.insert(key);
    }

    let (text, kind) = app.upstream.status.clone();
    if !text.is_empty() {
        widgets::wrapped(ui, &text, 8.4, crate::theme::status_color(&kind));
    }

    ui.horizontal(|ui| {
        if widgets::button(ui, "← Back", widgets::Variant::Normal, true).clicked() {
            back = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::primary_button(ui, "Connect Proxy", true).clicked() {
                connect = true;
            }
            if widgets::button(ui, "Real-Delay", widgets::Variant::Normal, true).clicked() {
                test = true;
            }
        });
    });

    if let Some(key) = double {
        app.upstream.current = Some(key);
        connect = true;
    }
    if connect {
        let link = app.upstream.current.clone();
        if let Some(link) = link {
            match app.upstream.finish(Some(link)) {
                UpstreamDone::Back => app.show_main_menu(),
                UpstreamDone::BackToPsiphon => app.show_psiphon_screen(),
                UpstreamDone::Psiphon(link) => {
                    crate::ui::screens::psiphon::start_upstream(app, &link)
                }
            }
        } else {
            app.upstream.status = ("Select a row first.".to_string(), "warn".to_string());
        }
    }
    if back {
        match app.upstream.finish(None) {
            UpstreamDone::Back => app.show_main_menu(),
            UpstreamDone::BackToPsiphon => app.show_psiphon_screen(),
            UpstreamDone::Psiphon(link) => {
                crate::ui::screens::psiphon::start_upstream(app, &link)
            }
        }
    }
    if test {
        start_upstream_test(app);
    }
}

fn start_upstream_test(app: &mut App) {
    if app.upstream.busy {
        app.upstream.status = (
            "A test is already running, please wait…".to_string(),
            "warn".to_string(),
        );
        return;
    }
    let selected: Vec<ConfigEntry> = app
        .upstream
        .entries
        .iter()
        .filter(|entry| app.upstream.selected.contains(&entry.link))
        .cloned()
        .collect();
    if selected.is_empty() {
        app.upstream.status = ("Select at least one row first.".to_string(), "warn".to_string());
        return;
    }
    app.upstream.busy = true;
    let total = selected.len();
    let servers: Vec<Server> = selected.iter().map(|entry| entry.server()).collect();
    let links: Vec<String> = selected.iter().map(|entry| entry.link.clone()).collect();
    std::thread::Builder::new()
        .name("ui-upstream-test".to_string())
        .spawn(move || {
            for (index, server) in servers.iter().enumerate() {
                if abort_requested() {
                    break;
                }
                let link = links[index].clone();
                let name = server.0.clone();
                ui_bridge::post(move |app: &mut App| {
                    app.upstream.status = (
                        format!("Real-delay {}/{}: {name}…", index + 1, total),
                        "accent".to_string(),
                    );
                });
                let ms = realdelay_single(server, None);
                ui_bridge::post(move |app: &mut App| {
                    if let Some(entry) = app
                        .upstream
                        .entries
                        .iter_mut()
                        .find(|entry| entry.link == link)
                    {
                        entry.real_tested = true;
                        entry.real_ms = ms;
                    }
                });
            }
            ui_bridge::post(move |app: &mut App| {
                app.upstream.busy = false;
                app.upstream.status = (
                    format!("Real-delay complete ({total} selected)."),
                    "ok".to_string(),
                );
            });
        })
        .ok();
}

/// The ups
pub const _SCREEN: Screen = Screen::Upstream;
