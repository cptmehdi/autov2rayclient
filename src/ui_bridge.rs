//! The only channel between the backend threads and the window.
//!
//! Backend code never touches widgets: it posts closures (fire and forget) or
//! asks for a choice and blocks until the UI answers.

use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use crate::model::ConfigEntry;
use crate::state::{abort_requested, ui_tx};

pub type UiJob = Box<dyn FnOnce(&mut crate::ui::app::App) + Send>;

/// What the UI thread should do with a message.
pub enum UiMsg {
    /// Run this against the window on the next frame.
    Post(UiJob),
    /// Show a screen and answer once the user picks something.
    Ask(Ask),
}

/// Result channel for a modal choice.
pub enum Reply {
    Menu(Sender<Option<i32>>),
    Pair(Sender<Option<(String, String)>>),
    Text(Sender<Option<String>>),
    Bool(Sender<bool>),
}

impl Reply {
    pub fn cancel(&self) {
        match self {
            Reply::Menu(tx) => {
                let _ = tx.send(None);
            }
            Reply::Pair(tx) => {
                let _ = tx.send(None);
            }
            Reply::Text(tx) => {
                let _ = tx.send(None);
            }
            Reply::Bool(tx) => {
                let _ = tx.send(false);
            }
        }
    }
}

pub enum AskKind {
    /// Top-level mode menu (Scan / Saved / Psiphon / Aether / DNS).
    MainMenu,
    /// Scan & Connect list; answers `(mode, link)`.
    ScanConnect,
    /// Saved-config list; answers `(mode, link)`.
    SavedBrowser {
        entries: Vec<ConfigEntry>,
        title: String,
        subtitle: Option<String>,
        /// Game mode offers one "Connect Game Mode" action instead of the
        /// proxy/tunnel pair.
        game: bool,
    },
    /// Saved-config picker used by the Psiphon upstream row; answers the link.
    PickUpstream,
}

pub struct Ask {
    pub kind: AskKind,
    pub reply: Reply,
}

/// Queue a closure for the UI thread. Safe to call from any thread.
pub fn post<F>(job: F)
where
    F: FnOnce(&mut crate::ui::app::App) + Send + 'static,
{
    let sender = ui_tx();
    if let Some(sender) = sender {
        let _ = sender.send(UiMsg::Post(Box::new(job)));
    }
}

/// Convenience: queue a UI method call with plain arguments.
#[macro_export]
macro_rules! ui_call {
    ($method:ident) => {
        $crate::ui_bridge::post(|app| app.$method())
    };
    ($method:ident($($arg:expr),* $(,)?)) => {
        $crate::ui_bridge::post(move |app| app.$method($($arg),*))
    };
}

fn send_ask(ask: Ask) -> bool {
    match ui_tx() {
        Some(sender) => sender.send(UiMsg::Ask(ask)).is_ok(),
        None => false,
    }
}

/// Wait for an answer while the backend shutdown flag can still interrupt us.
fn wait<T>(rx: mpsc::Receiver<T>) -> Option<T> {
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(value) => return Some(value),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if abort_requested() {
                    return None;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
        }
    }
}

pub fn ask_main_menu() -> Option<i32> {
    let (tx, rx) = mpsc::channel();
    if !send_ask(Ask {
        kind: AskKind::MainMenu,
        reply: Reply::Menu(tx),
    }) {
        return None;
    }
    wait(rx).flatten()
}

pub fn ask_scan_connect() -> Option<(String, String)> {
    let (tx, rx) = mpsc::channel();
    if !send_ask(Ask {
        kind: AskKind::ScanConnect,
        reply: Reply::Pair(tx),
    }) {
        return None;
    }
    wait(rx).flatten()
}

pub fn ask_saved_browser(
    entries: Vec<ConfigEntry>,
    title: &str,
    subtitle: Option<String>,
    game: bool,
) -> Option<(String, String)> {
    let (tx, rx) = mpsc::channel();
    if !send_ask(Ask {
        kind: AskKind::SavedBrowser {
            entries,
            title: title.to_string(),
            subtitle,
            game,
        },
        reply: Reply::Pair(tx),
    }) {
        return None;
    }
    wait(rx).flatten()
}

pub fn ask_pick_upstream() -> Option<String> {
    let (tx, rx) = mpsc::channel();
    if !send_ask(Ask {
        kind: AskKind::PickUpstream,
        reply: Reply::Text(tx),
    }) {
        return None;
    }
    wait(rx).flatten()
}

/// Show a one-button message box.
pub fn show_error(title: &str, message: &str) {
    let title = title.to_string();
    let message = message.to_string();
    post(move |app| app.show_message(&title, &message));
}

/// Yes/no question; blocks the caller until the user answers.
pub fn confirm(title: &str, message: &str) -> bool {
    let (tx, rx) = mpsc::channel();
    let title = title.to_string();
    let message = message.to_string();
    post(move |app| app.show_confirm(&title, &message, Some(tx)));
    wait(rx).unwrap_or(false)
}
