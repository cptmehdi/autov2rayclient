//! Mode menus: the top menu and the scan/saved pickers the backend loops through.

use crate::connect::connect;
use crate::log::debug;
use crate::model::{ConfigEntry, Server};
use crate::parse::parse;
use crate::proc::Process;
use crate::say;
use crate::state::{abort_requested, DISCONNECT_NOW, REASK_MODE, STOP};
use crate::storage::{load_saved_configs, load_saved_tests};
use crate::ui_bridge;
use crate::ui_call;

fn stopped() -> bool {
    STOP.load(std::sync::atomic::Ordering::SeqCst)
}

pub fn ask_mode_loop() -> Option<String> {
    while !stopped() {
        DISCONNECT_NOW.store(false, std::sync::atomic::Ordering::SeqCst);
        // A cancel stops at the attempt it was pressed on; clear it before the
        // next choice so it cannot abort that one too.
        crate::state::clear_cancel();
        let top = ui_bridge::ask_main_menu()?;
        match top {
            1 => return Some("scan_connect".to_string()),
            4 => return Some("psiphon".to_string()),
            5 => return Some("aether".to_string()),
            6 => return Some("saved".to_string()),
            7 => {
                ui_call!(show_dns_screen());
                continue;
            }
            _ => continue,
        }
    }
    None
}

pub fn select_and_connect_scan() -> (Option<Process>, Option<Server>, bool) {
    while !stopped() && !abort_requested() {
        let Some((mode_str, link)) = ui_bridge::ask_scan_connect() else {
            REASK_MODE.store(true, std::sync::atomic::Ordering::SeqCst);
            return (None, None, false);
        };
        let (name, outbound) = match parse(&link) {
            Ok(value) => value,
            Err(err) => {
                say!("  parse error: {err}");
                continue;
            }
        };
        let tun = mode_str == "tunnel";
        say!("Connecting to {name} ({mode_str} mode)...");
        ui_call!(show_connecting_popup(format!("Connecting {mode_str}…")));
        let proc = connect(&outbound, tun, None);
        ui_call!(close_connecting_popup());
        if let Some(proc) = proc {
            return (Some(proc), Some((name, outbound, link)), tun);
        }
        if stopped() || abort_requested() {
            break;
        }
        say!("  connection failed. Pick another from the pool...");
    }
    REASK_MODE.store(true, std::sync::atomic::Ordering::SeqCst);
    (None, None, false)
}

fn saved_entries() -> Vec<ConfigEntry> {
    let links = load_saved_configs();
    let tests = load_saved_tests();
    debug(&format!("[saved] loaded {} saved config(s)", links.len()));
    let mut display = Vec::with_capacity(links.len());
    let mut parse_failed = 0;
    for link in links {
        match parse(&link) {
            Ok((name, outbound)) => {
                let mut entry = ConfigEntry::new(name, Some(outbound), link.clone());
                if let Some(data) = tests.get(&link) {
                    entry.apply_tests_json(data);
                }
                entry.index = display.len();
                display.push(entry);
            }
            Err(err) => {
                parse_failed += 1;
                debug(&format!("[saved] parse failed: {err}"));
            }
        }
    }
    if parse_failed > 0 {
        say!("  {parse_failed} saved link(s) failed to parse");
    }
    display
}

pub fn select_and_connect_saved() -> (Option<Process>, Option<Server>, bool) {
    while !stopped() && !abort_requested() {
        let display = saved_entries();
        let Some((mode_str, link)) =
            ui_bridge::ask_saved_browser(display, "Saved configs", None, false)
        else {
            REASK_MODE.store(true, std::sync::atomic::Ordering::SeqCst);
            return (None, None, false);
        };
        let tun = mode_str == "tunnel";
        let (name, outbound) = match parse(&link) {
            Ok(value) => value,
            Err(err) => {
                say!("  parse error: {err}");
                continue;
            }
        };
        say!("Connecting to {name} ({mode_str} mode)...");
        ui_call!(show_connecting_popup(format!("Connecting {mode_str}…")));
        let proc = connect(&outbound, tun, None);
        ui_call!(close_connecting_popup());
        if let Some(proc) = proc {
            return (Some(proc), Some((name, outbound, link)), tun);
        }
        if stopped() || abort_requested() {
            break;
        }
        say!("  connection failed. Pick another from the list...");
    }
    REASK_MODE.store(true, std::sync::atomic::Ordering::SeqCst);
    (None, None, false)
}
