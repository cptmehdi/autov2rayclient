//! Main window: chrome, screen router, backend bridge and entry point.

use std::collections::VecDeque;
use std::sync::mpsc::Receiver;
use std::time::Instant;

use eframe::egui::{self, Align2, Pos2, Sense, Stroke, Vec2};
use serde_json::Value;

use crate::log;
use crate::say;
use crate::state::{DISCONNECT_NOW, STOP, WORKER_DONE};
use crate::storage::{save_settings, set_setting, settings_snapshot};
use crate::theme;
use crate::ui::configs::{ListState, UpstreamState};
use crate::ui::dialogs::Dialog;
use crate::ui::screens;
use crate::ui::widgets::{self, Popup, PopupItem, Variant};
use crate::ui_bridge::{AskKind, Reply, UiMsg};

pub const APP_NAME: &str = "Auto V2Ray Client";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO_URL: &str = "https://github.com/cptmehdi/autov2rayclient";
pub const WINDOW_WIDTH: f32 = 860.0;
pub const WINDOW_HEIGHT: f32 = 720.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Main,
    Updates,
    Activity,
    Dns,
    Psiphon,
    Aether,
    Connected,
    Configs,
    Upstream,
}

pub struct App {
    pub screen: Screen,
    pub status: (String, String),
    pub footer: String,
    pub busy: bool,
    pub frames: u64,
    pub quit: bool,
    pub closing: bool,
    /// The blocking menu ask from the backend, answered when a mode is picked.
    pub menu_pending: Option<Reply>,
    pub connected: Option<(String, bool)>,
    pub menu: screens::main_menu::MainMenuState,
    pub activity: screens::activity::ActivityState,
    pub updates: screens::updates::UpdatesState,
    pub psiphon: screens::psiphon::PsiphonState,
    pub aether: screens::aether::AetherState,
    pub dns: screens::dns::DnsState,
    pub conn: screens::connected::ConnectedState,
    pub list: ListState,
    pub upstream: UpstreamState,
    pub dialog: Option<Dialog>,
    pub popup: Option<Popup>,
    pub toast: Option<(String, String, Instant)>,
    pub theme_dirty: bool,
    pub corners: bool,
    pub log_lines: VecDeque<String>,
    log_seen: usize,
    rx: Receiver<UiMsg>,
    worker_alive: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, rx: Receiver<UiMsg>, worker: bool) -> App {
        theme::install_fonts(&cc.egui_ctx);
        crate::storage::load_settings();
        theme::load_saved();
        theme::apply(&cc.egui_ctx);
        cc.egui_ctx.set_pixels_per_point(cc.egui_ctx.pixels_per_point().max(1.0));
        let app = App {
            screen: Screen::Main,
            status: ("Starting…".to_string(), "accent".to_string()),
            footer: "Ready".to_string(),
            busy: false,
            frames: 0,
            quit: false,
            closing: false,
            menu_pending: None,
            connected: None,
            menu: Default::default(),
            activity: Default::default(),
            updates: Default::default(),
            psiphon: Default::default(),
            aether: Default::default(),
            dns: Default::default(),
            conn: Default::default(),
            list: Default::default(),
            upstream: Default::default(),
            dialog: None,
            popup: None,
            toast: None,
            theme_dirty: false,
            corners: false,
            log_lines: VecDeque::with_capacity(600),
            log_seen: 0,
            rx,
            worker_alive: worker,
        };
        app
    }

    pub fn set_worker_alive(&mut self, alive: bool) {
        self.worker_alive = alive;
    }

    // -- small helpers --------------------------------------------------

    pub fn set_status(&mut self, text: &str, kind: &str) {
        self.status = (text.to_string(), kind.to_string());
    }

    pub fn set_footer(&mut self, text: &str) {
        self.footer = text.to_string();
    }

    pub fn toast(&mut self, text: &str, kind: &str) {
        self.toast = Some((text.to_string(), kind.to_string(), Instant::now()));
    }

    pub fn show_popup(&mut self, pos: Pos2, items: Vec<PopupItem>) {
        self.popup = Some(Popup::new(pos, items));
    }

    pub fn copy_to_clipboard(&self, ctx: &egui::Context, text: &str) -> bool {
        ctx.copy_text(text.to_string());
        true
    }

    pub fn clipboard_text(&mut self, ctx: &egui::Context) -> String {
        ctx.output_mut(|out| std::mem::take(&mut out.copied_text))
    }

    // -- asks ------------------------------------------------------------

    fn open_ask(&mut self, ask: crate::ui_bridge::Ask) {
        match ask.kind {
            AskKind::MainMenu => {
                self.menu_pending = Some(ask.reply);
                self.screen = Screen::Main;
                self.busy = false;
                self.set_status("Ready", "accent");
            }
            AskKind::ScanConnect => {
                self.list.begin_scan(ask.reply);
                self.screen = Screen::Configs;
                self.busy = false;
                self.set_status("Scan & Connect", "accent");
            }
            AskKind::SavedBrowser {
                entries,
                title,
                subtitle,
                game,
            } => {
                self.list.begin_saved(entries, title, subtitle, game, ask.reply);
                self.screen = Screen::Configs;
                self.busy = false;
                self.set_status("Saved configs", "accent");
            }
            AskKind::PickUpstream => {
                self.upstream.begin(ask.reply);
                self.screen = Screen::Upstream;
                self.busy = false;
                self.set_status("Pick upstream config", "accent");
            }
        }
    }

    pub fn answer_menu(&mut self, value: Option<i32>) {
        if let Some(reply) = self.menu_pending.take() {
            match reply {
                Reply::Menu(tx) => {
                    let _ = tx.send(value);
                }
                other => other.cancel(),
            }
        }
    }

    pub fn choose_scan(&mut self) {
        self.answer_menu(Some(1));
        self.busy = true;
    }

    pub fn choose_saved(&mut self) {
        self.answer_menu(Some(6));
        self.busy = true;
    }

    pub fn start_psiphon(&mut self, upstream: String) {
        set_setting("psiphon_upstream_proxy", Value::String(upstream.trim().to_string()));
        let _ = save_settings(settings_snapshot());
        self.show_connecting_popup("Starting Psiphon…");
        self.answer_menu(Some(4));
        self.busy = true;
    }

    pub fn start_aether(&mut self) {
        let mode = if self.aether.mode_index == 1 { "tunnel" } else { "proxy" };
        set_setting("aether_mode", Value::String(mode.to_string()));
        let _ = save_settings(settings_snapshot());
        self.show_connecting_popup("Starting Aether…");
        self.answer_menu(Some(5));
        self.busy = true;
    }


    // -- backend-facing screen switches ---------------------------------

    pub fn show_main_menu(&mut self) {
        self.screen = Screen::Main;
        self.busy = false;
        self.set_status("Ready", "accent");
        self.set_footer("Select a mode to continue");
    }

    pub fn show_updates_screen(&mut self) {
        self.updates.refresh_current();
        self.screen = Screen::Updates;
        self.set_status("Updates", "accent");
    }

    pub fn show_activity_screen(&mut self) {
        self.screen = Screen::Activity;
        self.set_status("Activity", "accent");
    }

    pub fn show_dns_screen(&mut self) {
        self.dns.start();
        self.screen = Screen::Dns;
        self.set_status("DNS tools", "accent");
    }

    pub fn show_psiphon_screen(&mut self) {
        self.psiphon.error = None;
        self.psiphon.refresh_status();
        self.screen = Screen::Psiphon;
        self.set_status("Psiphon", "accent");
    }

    pub fn show_aether_screen(&mut self) {
        self.screen = Screen::Aether;
        self.set_status("Aether", "accent");
    }

    pub fn show_connected(&mut self, name: String, is_tun: bool) {
        self.connected = Some((name.clone(), is_tun));
        self.conn.reset(name, is_tun);
        self.screen = Screen::Connected;
        self.busy = true;
        self.set_status("Connected", "ok");
    }

    pub fn show_connecting_popup(&mut self, text: impl Into<String>) {
        // A cancel belongs to the attempt that was on screen, never to this
        // new one.
        crate::state::clear_cancel();
        self.busy = true;
        self.dialog = Some(Dialog::Connecting {
            label: text.into(),
            // Everything logged from now on belongs to this attempt and is
            // shown as the popup's progress line.
            since: log::total(),
            error: None,
            cancelling: false,
            cancellable: true,
        });
    }

    /// Same popup for work that never checks the abort flag (e.g. launching
    /// the Psiphon upstream proxy): it gets no Cancel button that would do
    /// nothing.
    pub fn show_connecting_popup_uncancellable(&mut self, text: impl Into<String>) {
        self.show_connecting_popup(text);
        if let Some(Dialog::Connecting { cancellable, .. }) = &mut self.dialog {
            *cancellable = false;
        }
    }

    /// Cancel button on the connecting popup: flips the flag the worker polls.
    /// The popup stays until that attempt has actually stopped.
    pub fn cancel_connecting(&mut self) {
        if let Some(Dialog::Connecting {
            cancelling,
            cancellable,
            ..
        }) = &mut self.dialog
        {
            if *cancellable && !*cancelling {
                crate::state::request_cancel();
                *cancelling = true;
            }
        }
    }

    /// Leave the connecting popup up in its failed state so the reason is read
    /// where the attempt happened, not buried in the activity log.
    pub fn fail_connecting_popup(&mut self, reason: impl Into<String>) {
        if let Some(Dialog::Connecting { error, .. }) = &mut self.dialog {
            *error = Some(reason.into());
            self.busy = false;
        }
    }

    pub fn close_connecting_popup(&mut self) {
        match &self.dialog {
            // A failure stays on screen until the user dismisses it.
            Some(Dialog::Connecting { error: Some(_), .. }) => {}
            Some(Dialog::Connecting { .. }) => self.dialog = None,
            _ => {}
        }
    }

    pub fn show_error_dialog(&mut self, title: String, message: String) {
        self.dialog = Some(Dialog::Message {
            title,
            body: message,
            kind: "error".to_string(),
            reply: None,
            on_yes: None,
        });
    }

    /// Ask a yes/no question and run *on_yes* when the user agrees.
    pub fn confirm(
        &mut self,
        title: &str,
        message: &str,
        on_yes: impl FnOnce(&mut App) + Send + 'static,
    ) {
        self.dialog = Some(Dialog::Message {
            title: title.to_string(),
            body: message.to_string(),
            kind: "warn".to_string(),
            reply: None,
            on_yes: Some(Box::new(on_yes)),
        });
    }

    pub fn show_message(&mut self, title: &str, message: &str) {
        self.dialog = Some(Dialog::Message {
            title: title.to_string(),
            body: message.to_string(),
            kind: "error".to_string(),
            reply: None,
            on_yes: None,
        });
    }

    pub fn show_confirm(
        &mut self,
        title: &str,
        message: &str,
        reply: Option<std::sync::mpsc::Sender<bool>>,
    ) {
        self.dialog = Some(Dialog::Message {
            title: title.to_string(),
            body: message.to_string(),
            kind: "warn".to_string(),
            reply,
            on_yes: None,
        });
    }

    pub fn request_close(&mut self) {
        self.quit = true;
    }

    // -- connected-screen hooks -----------------------------------------

    pub fn set_connected_status(&mut self, text: String, kind: String) {
        self.conn.results = (text, kind);
    }

    pub fn reset_graph(&mut self, total: usize) {
        self.conn.graph.clear();
        self.conn.graph_total = total.max(1);
        self.conn.graph_state = "running".to_string();
    }

    pub fn add_graph_point(&mut self, index: usize, ms: Option<f64>) {
        self.conn.graph.push((index, ms));
    }

    pub fn finalize_graph(&mut self, state: impl Into<String>) {
        self.conn.graph_state = state.into();
    }

    // -- log -------------------------------------------------------------

    fn pull_log(&mut self) {
        let (total, lines) = log::read_since(self.log_seen, 600);
        for line in lines {
            self.log_lines.push_back(line);
            if self.log_lines.len() > 600 {
                self.log_lines.pop_front();
            }
        }
        self.log_seen = total;
    }

    fn drain_bridge(&mut self) {
        loop {
            let message = match self.rx.try_recv() {
                Ok(message) => message,
                Err(_) => break,
            };
            match message {
                UiMsg::Post(job) => job(self),
                UiMsg::Ask(ask) => self.open_ask(ask),
            }
        }
    }

    // -- shutdown --------------------------------------------------------

    pub fn shutdown(&mut self) {
        if self.closing {
            return;
        }
        self.closing = true;
        self.quit = true;
        STOP.store(true, std::sync::atomic::Ordering::SeqCst);
        DISCONNECT_NOW.store(true, std::sync::atomic::Ordering::SeqCst);
        crate::proxy::set_proxy(false);
        if let Some(proc) = crate::state::current_xray() {
            crate::engines::stop_xray(&proc);
        }
        if let Some(proc) = crate::state::current_singbox() {
            crate::engines::stop_singbox();
        }
        if let Some(proc) = crate::state::current_psiphon() {
            crate::psiphon::stop_psiphon(&proc);
        }
        crate::psiphon::stop_psiphon_upstream();
        crate::state::ACTIVE_HTTP_PORT
            .store(crate::config::HTTP_PORT, std::sync::atomic::Ordering::SeqCst);
        crate::engines::kill_orphan_xray();
        crate::engines::kill_orphan_singbox();
        crate::engines::kill_orphan_psiphon();
        say!("Bye.");
    }

    // -- chrome ----------------------------------------------------------

    fn header(&mut self, ctx: &egui::Context) {
        let frame = egui::Frame::none()
            .fill(theme::panel_fill())
            .stroke(Stroke::new(1.0_f32, theme::col("BORDER")))
            .inner_margin(egui::Margin::symmetric(18.0, 10.0));
        egui::TopBottomPanel::top("header")
            .exact_height(62.0)
            .frame(frame)
            .show(ctx, |ui| {
                // The window is frameless, so the header is its title bar:
                // pressing anywhere on it and dragging moves the window.
                let drag = ui.interact(
                    ui.max_rect(),
                    egui::Id::new("header-drag"),
                    Sense::click_and_drag(),
                );
                if drag.drag_started() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                let rect = ui.max_rect();
                let mut child = ui.child_ui(
                    rect,
                    egui::Layout::left_to_right(egui::Align::Center),
                    None,
                );
                let (logo_rect, _) =
                    child.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                crate::ui::logo::paint(child.painter(), logo_rect);
                child.add_space(8.0);
                child.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    widgets::display(ui, APP_NAME, 12.5, theme::col("FG"));
                    widgets::label(ui, "Secure connection manager", 8.3, theme::col("FG_MUTED"));
                });

                let on_main = self.screen == Screen::Main;
                // Trailing group sits flush right, in reverse: the Qt layout
                // used a stretch followed by spinner, pill, theme, menu, min, close.
                child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close = widgets::icon_button(ui, "\u{E8BB}", "Close");
                    if close.clicked() {
                        self.close_from_chrome();
                    }
                    let min = widgets::icon_button(ui, "\u{E921}", "Minimise");
                    if min.clicked() {
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                    if on_main {
                        let menu = widgets::icon_button(ui, "\u{E712}", "Menu");
                        if menu.clicked() {
                            self.open_header_menu(ui.ctx(), menu.rect);
                        }
                        use super::emoji::Emoji;
                        let glyph = if theme::is_dark() { Emoji::Sun } else { Emoji::Moon };
                        let theme_btn =
                            widgets::emoji_button(ui, glyph, "Switch light / dark theme");
                        if theme_btn.clicked() {
                            theme::toggle_dark();
                            self.theme_dirty = true;
                        }
                    }
                    if self.busy {
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                        let phase = (self.frames as f32 / 40.0) % 1.0;
                        widgets::spinner(ui.painter(), rect.center(), 6.0, phase);
                    }
                    let (status, kind) = self.status.clone();
                    widgets::status_pill(ui, &status, &kind);
                });
            });
    }
    fn close_from_chrome(&mut self) {
        self.set_status("Closing…", "error");
        STOP.store(true, std::sync::atomic::Ordering::SeqCst);
        DISCONNECT_NOW.store(true, std::sync::atomic::Ordering::SeqCst);
        if self.menu_pending.is_some() {
            self.answer_menu(None);
        }
        self.shutdown();
    }

    fn footer(&mut self, ctx: &egui::Context) {
        let frame = egui::Frame::none()
            .fill(theme::panel_fill())
            .stroke(Stroke::new(1.0_f32, theme::col("BORDER")))
            .inner_margin(egui::Margin::symmetric(18.0, 6.0));
        egui::TopBottomPanel::bottom("footer")
            .exact_height(46.0)
            .frame(frame)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    widgets::muted(ui, &self.footer, 8.3);
                    let on_main = self.screen == Screen::Main;
                    if on_main {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::button(ui, "Exit", Variant::Danger, true).clicked() {
                                self.close_from_chrome();
                            }
                        });
                    }
                });
            });
    }

    fn open_header_menu(&mut self, ctx: &egui::Context, anchor: egui::Rect) {
        let mut items: Vec<PopupItem> = Vec::new();
        items.push(PopupItem::item("Scan & Connect", |app: &mut App| app.choose_scan()));
        items.push(PopupItem::item("Saved configs", |app: &mut App| app.choose_saved()));
        items.push(PopupItem::item("Psiphon", |app: &mut App| app.show_psiphon_screen()));
        items.push(PopupItem::item("Aether (free)", |app: &mut App| app.show_aether_screen()));
        items.push(PopupItem::sep());
        items.push(PopupItem::item("DNS latency", |app: &mut App| app.show_dns_screen()));
        items.push(PopupItem::item("Updates", |app: &mut App| app.show_updates_screen()));
        items.push(PopupItem::item("Activity log", |app: &mut App| app.show_activity_screen()));
        items.push(PopupItem::sep());
        // Themes hang off their own row as a fly-out, the way the Windows shell
        // nests "Sort by": palettes first, then the two mode switches after a
        // divider.
        let mut theme_items: Vec<PopupItem> = Vec::new();
        let current_pack = theme::pack_name();
        for name in crate::themes::packs() {
            let label = crate::themes::pack_label(name);
            let checked = name == current_pack;
            theme_items.push(
                PopupItem::item(&label, move |app: &mut App| {
                    theme::persist_theme(&name, theme::is_dark());
                    app.theme_dirty = true;
                })
                .checked(checked),
            );
        }
        theme_items.push(PopupItem::sep());
        theme_items.push(
            PopupItem::item("Dark mode", |app: &mut App| {
                theme::toggle_dark();
                app.theme_dirty = true;
            })
            .checked(theme::is_dark()),
        );
        let follow_system = crate::storage::get_bool("follow_system_theme");
        theme_items.push(
            PopupItem::item("Follow Windows theme", |app: &mut App| {
                let next = !crate::storage::get_bool("follow_system_theme");
                if next {
                    // Persisting a palette clears the follow flag on purpose (a
                    // manual pick stops following Windows), so apply the system
                    // appearance first and set the flag afterwards. Doing it the
                    // other way round left the row permanently unticked.
                    let pack = theme::pack_name();
                    theme::persist_theme(&pack, theme::system_dark());
                }
                set_setting("follow_system_theme", Value::Bool(next));
                let _ = crate::storage::persist_settings();
                app.theme_dirty = true;
            })
            .checked(follow_system),
        );
        items.push(PopupItem::item("Themes", |_app: &mut App| {}).submenu(theme_items));
        items.push(PopupItem::sep());
        items.push(PopupItem::item("Settings…", |app: &mut App| app.open_settings(true)));
        items.push(PopupItem::item("Subscriptions…", |app: &mut App| app.open_subscriptions()));
        items.push(PopupItem::item("About", |app: &mut App| app.open_about()));
        items.push(PopupItem::sep());
        items.push(PopupItem::item("Exit", |app: &mut App| app.close_from_chrome()).danger());
        // Drop the menu under the "···" button, right-aligned to it and
        // clamped inside the window: opening at the pointer let egui shove
        // it sideways over the header and against the screen edge. The fly-out
        // is its own window, so it may hang past the app's right edge.
        let width = widgets::menu_width(ctx, &items);
        let x = (anchor.right() - width).clamp(8.0, WINDOW_WIDTH - width - 8.0);
        // Clear the 62px header: the menu button sits vertically centred in
        // it, so anchor.bottom() alone still overlapped the header edge.
        let y = (anchor.bottom() + 6.0).max(70.0);
        self.show_popup(Pos2::new(x, y), items);
    }

    // -- dialogs ---------------------------------------------------------

    pub fn open_settings(&mut self, include_scan: bool) {
        self.dialog = Some(Dialog::settings(include_scan));
    }

    pub fn open_filters(&mut self) {
        self.dialog = Some(Dialog::filters(self.list.scan));
    }

    pub fn open_subscriptions(&mut self) {
        self.dialog = Some(Dialog::subscriptions());
    }

    pub fn open_about(&mut self) {
        self.dialog = Some(Dialog::About);
    }

    // -- frame -----------------------------------------------------------

    fn draw_screen(&mut self, ui: &mut egui::Ui) {
        match self.screen {
            Screen::Main => screens::main_menu::draw(self, ui),
            Screen::Updates => screens::updates::draw(self, ui),
            Screen::Activity => screens::activity::draw(self, ui),
            Screen::Dns => screens::dns::draw(self, ui),
            Screen::Psiphon => screens::psiphon::draw(self, ui),
            Screen::Aether => screens::aether::draw(self, ui),
            Screen::Connected => screens::connected::draw(self, ui),
            Screen::Configs => crate::ui::configs::draw_list(self, ui),
            Screen::Upstream => crate::ui::configs::draw_upstream(self, ui),
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frames = self.frames.wrapping_add(1);
        if !self.corners && self.frames >= 3 {
            self.corners = crate::sys::enable_round_corners(APP_NAME);
        }
        self.drain_bridge();
        self.pull_log();

        if self.quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        if self.theme_dirty {
            theme::apply(ctx);
            self.theme_dirty = false;
        }

        if WORKER_DONE.load(std::sync::atomic::Ordering::SeqCst) && !self.closing {
            self.set_status("Session ended", "warn");
            self.shutdown();
        }
        let _ = self.worker_alive;

        if let Some((_, _, at)) = self.toast.clone() {
            if at.elapsed().as_secs_f32() > 3.5 {
                self.toast = None;
            }
        }

        self.header(ctx);
        self.footer(ctx);

        let frame = egui::Frame::none()
            .fill(theme::panel_fill())
            .inner_margin(egui::Margin::symmetric(22.0, 12.0));
        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            self.draw_screen(ui);
        });

        crate::ui::dialogs::draw(self, ctx);
        if let Some(mut popup) = self.popup.take() {
            let (close, action) = popup.show(ctx);
            if let Some(action) = action {
                action(self);
            }
            if close {
                self.popup = None;
            } else {
                self.popup = Some(popup);
            }
        }

        if let Some((text, kind, _)) = self.toast.clone() {
            widgets::toast(ctx, &text, &kind);
        }

        ctx.request_repaint_after(std::time::Duration::from_millis(60));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shutdown();
    }
}

/// Build the channel pair used by the window and the backend thread.
pub fn channel() -> (
    std::sync::mpsc::Sender<UiMsg>,
    std::sync::mpsc::Receiver<UiMsg>,
) {
    std::sync::mpsc::channel()
}
