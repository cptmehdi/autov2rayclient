//! Connected-session actions and the backend main loop.

use std::time::{Duration, Instant};

use crate::config::{
    HEALTH_INTERVAL, HEALTH_MAX_CONSECUTIVE_FAILS, HEALTH_RETRY_DELAY, HTTP_PORT, LIVE_TEST_PROBES,
    SOCKS_PORT, TIMEOUT,
};
use crate::connect::{connect, is_alive};
use crate::engines::{kill_orphan_singbox, kill_orphan_xray, stop_singbox, stop_xray};
use crate::latency::{
    copy_current_server, save_current_server, test_current_realdelay, test_current_speed,
    test_youtube,
};
use crate::log::debug;
use crate::menus::{ask_mode_loop, select_and_connect_saved, select_and_connect_scan};
use crate::proc::Process;
use crate::proxy::set_proxy;
use crate::psiphon::{apply_psiphon_config, launch_psiphon, stop_psiphon, stop_psiphon_upstream};
use crate::say;
use crate::state::*;
use crate::stats::{start_stats_monitor, stop_stats_monitor};
use crate::storage::{get_max_servers_to_scan, load_scan_pool, load_settings, save_scan_pool, SETTINGS};
use crate::sys::is_admin;
use crate::ui_bridge::{show_error};
use crate::{ui_call, ui_bridge};

pub const PSIPHON_INNER_PORT: u16 = 10818;

fn post_connected_status(text: &str, kind: &str) {
    let text = text.to_string();
    let kind = kind.to_string();
    ui_call!(set_connected_status(text, kind));
}

fn run_connected_actions(last_good: Option<&crate::model::Server>) -> bool {
    if TEST_NOW.swap(false, std::sync::atomic::Ordering::SeqCst) {
        post_connected_status(
            &format!("Running {LIVE_TEST_PROBES}-probe packet-loss test…"),
            "accent",
        );
        ui_call!(reset_graph(LIVE_TEST_PROBES));
        let proxy = if tun_mode() {
            None
        } else {
            Some(format!(
                "http://127.0.0.1:{}",
                ACTIVE_HTTP_PORT.load(std::sync::atomic::Ordering::SeqCst)
            ))
        };
        let mut ok = 0u32;
        let mut fail = 0u32;
        let mut rtts: Vec<f64> = Vec::new();
        for index in 0..LIVE_TEST_PROBES {
            if abort_requested() {
                ui_call!(finalize_graph("aborted"));
                return false;
            }
            let ms = crate::latency::probe_best_of(proxy.as_deref(), TIMEOUT as f64);
            match ms {
                Some(value) => {
                    ok += 1;
                    rtts.push(value);
                }
                None => fail += 1,
            }
            ui_call!(add_graph_point(index as usize, ms));
        }
        let _ = ok;
        if rtts.is_empty() {
            post_connected_status(
                &format!("Packet loss — 100% loss ({LIVE_TEST_PROBES} probes)"),
                "error",
            );
        } else {
            let avg = rtts.iter().sum::<f64>() / rtts.len() as f64;
            let lo = rtts.iter().cloned().fold(f64::INFINITY, f64::min);
            let hi = rtts.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
            let loss_pct = fail as f64 / LIVE_TEST_PROBES as f64 * 100.0;
            post_connected_status(
                &format!(
                    "Packet loss — {fail}/{LIVE_TEST_PROBES} failed ({loss_pct:.0}%)  ·  \
                     avg RTT {avg:.0} ms  ·  min {lo:.0}  max {hi:.0}"
                ),
                if loss_pct == 0.0 { "ok" } else { "warn" },
            );
        }
        ui_call!(finalize_graph("done"));
    }
    if SPEED_NOW.swap(false, std::sync::atomic::Ordering::SeqCst) {
        post_connected_status("Running speed test…", "accent");
        let (single, parallel) = test_current_speed();
        let mut parts: Vec<String> = Vec::new();
        if let Some(value) = single {
            parts.push(format!("single {value:.0} KB/s"));
        }
        if let Some(value) = parallel {
            parts.push(format!("parallel {value:.0} KB/s"));
        }
        if parts.is_empty() {
            post_connected_status("Speed test FAILED", "error");
        } else {
            post_connected_status(&format!("Speed — {}", parts.join("  ·  ")), "ok");
        }
    }
    if REALDELAY_NOW.swap(false, std::sync::atomic::Ordering::SeqCst) {
        post_connected_status("Testing real delay…", "accent");
        match test_current_realdelay() {
            Some(ms) => post_connected_status(&format!("Real delay — {ms:.0} ms"), "ok"),
            None => post_connected_status("Real delay — FAILED", "error"),
        }
    }
    if YOUTUBE_NOW.swap(false, std::sync::atomic::Ordering::SeqCst) {
        post_connected_status("Testing YouTube reachability…", "accent");
        let (ok, ms) = test_youtube();
        if ok {
            match ms {
                Some(ms) => post_connected_status(
                    &format!("YouTube — reachable  ·  {ms:.0} ms"),
                    "ok",
                ),
                None => post_connected_status("YouTube — reachable", "ok"),
            }
        } else {
            post_connected_status("YouTube — FAILED", "error");
        }
    }
    if COPY_NOW.swap(false, std::sync::atomic::Ordering::SeqCst) {
        if copy_current_server(last_good) {
            post_connected_status("Config link copied to clipboard", "ok");
        } else {
            post_connected_status("Copy failed (no link available)", "error");
        }
    }
    if SAVE_NOW.swap(false, std::sync::atomic::Ordering::SeqCst) {
        if save_current_server(last_good) {
            post_connected_status("Config saved to saved_configs.txt", "ok");
        } else {
            post_connected_status("Save failed / already saved", "warn");
        }
    }
    DISCONNECT_NOW.load(std::sync::atomic::Ordering::SeqCst)
}

fn connected_session_loop(proc: Option<&Process>, last_good: Option<&crate::model::Server>) {
    let mut consecutive_failures = 0u32;
    while !STOP.load(std::sync::atomic::Ordering::SeqCst) {
        let deadline = Instant::now() + Duration::from_secs(HEALTH_INTERVAL);
        while Instant::now() < deadline
            && !STOP.load(std::sync::atomic::Ordering::SeqCst)
            && !DISCONNECT_NOW.load(std::sync::atomic::Ordering::SeqCst)
        {
            if run_connected_actions(last_good) {
                return;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        if STOP.load(std::sync::atomic::Ordering::SeqCst)
            || DISCONNECT_NOW.load(std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }
        if let Some(proc) = proc {
            if !proc.is_alive() {
                say!("Connection process exited unexpectedly.");
                post_connected_status("Connection lost — process exited", "error");
                return;
            }
        }
        let mut healthy = false;
        for attempt in 0..HEALTH_MAX_CONSECUTIVE_FAILS {
            if abort_requested() {
                return;
            }
            if is_alive() {
                healthy = true;
                consecutive_failures = 0;
                break;
            }
            consecutive_failures += 1;
            say!(
                "  Health check {}/{HEALTH_MAX_CONSECUTIVE_FAILS} failed — retrying in {HEALTH_RETRY_DELAY}s…",
                attempt + 1
            );
            let mut waited = 0.0f64;
            while waited < HEALTH_RETRY_DELAY as f64 {
                if STOP.load(std::sync::atomic::Ordering::SeqCst)
                    || DISCONNECT_NOW.load(std::sync::atomic::Ordering::SeqCst)
                {
                    return;
                }
                if run_connected_actions(last_good) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(500));
                waited += 0.5;
            }
        }
        let _ = consecutive_failures;
        if !healthy {
            say!("Connection lost.");
            post_connected_status("Connection lost — health check failed", "error");
            return;
        }
    }
}

fn cleanup_after_session(proc: Option<&Process>) {
    if let Some(psiphon) = current_psiphon() {
        stop_psiphon(&psiphon);
    }
    stop_psiphon_upstream();
    crate::aether::stop_current_aether();
    if let Some(singbox) = current_singbox() {
        stop_singbox();
    }
    set_tun_mode(false);
    set_udp_via_tunnel(false);
    crate::state::set_local_dns(crate::state::GameDns::Auto);
    set_proxy(false);
    if let Some(proc) = proc {
        stop_xray(proc);
    }
    DISCONNECT_NOW.store(false, std::sync::atomic::Ordering::SeqCst);
    ui_call!(show_main_menu());
}

fn connect_with_popup(mode_label: &str, outbound: &serde_json::Value, tun: bool) -> Option<Process> {
    let label = format!("Connecting {mode_label}…");
    ui_call!(show_connecting_popup(label));
    let proc = connect(outbound, tun, None);
    ui_call!(close_connecting_popup());
    proc
}

fn run_scan_mode() {
    set_udp_via_tunnel(false);
    let (proc, last_good, is_tun) = select_and_connect_scan();
    if DISCONNECT_NOW.load(std::sync::atomic::Ordering::SeqCst) {
        cleanup_after_session(proc.as_ref());
        return;
    }
    if STOP.load(std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let Some(proc) = proc else {
        REASK_MODE.store(false, std::sync::atomic::Ordering::SeqCst);
        ui_call!(show_main_menu());
        return;
    };
    set_tun_mode(is_tun);
    if !is_tun {
        set_proxy(true);
    } else {
        say!("  [TUN active]");
    }
    let name = last_good
        .as_ref()
        .map(|(name, _, _)| name.clone())
        .unwrap_or_default();
    if let Some((_, out, _)) = last_good.as_ref() {
        crate::net::show_config_details(out, Some(&name), is_tun);
    }
    say!("Connected.");
    ui_call!(show_connected(name, is_tun));
    start_stats_monitor();
    connected_session_loop(Some(&proc), last_good.as_ref());
    cleanup_after_session(Some(&proc));
}

fn run_saved_mode() {
    set_udp_via_tunnel(false);
    let (proc, last_good, is_tun) = select_and_connect_saved();
    if DISCONNECT_NOW.load(std::sync::atomic::Ordering::SeqCst) {
        cleanup_after_session(proc.as_ref());
        return;
    }
    if STOP.load(std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let Some(proc) = proc else {
        ui_call!(show_main_menu());
        return;
    };
    set_tun_mode(is_tun);
    if !is_tun {
        set_proxy(true);
    } else {
        say!("  [TUN active]");
    }
    let name = last_good
        .as_ref()
        .map(|(name, _, _)| name.clone())
        .unwrap_or_default();
    if let Some((_, out, _)) = last_good.as_ref() {
        crate::net::show_config_details(out, Some(&name), is_tun);
    }
    say!("Connected.");
    ui_call!(show_connected(name, is_tun));
    start_stats_monitor();
    connected_session_loop(Some(&proc), last_good.as_ref());
    cleanup_after_session(Some(&proc));
}

fn run_psiphon_mode() {
    // Psiphon's tunnel carries TCP only, so its UDP stays direct.
    set_udp_via_tunnel(false);
    let launched = launch_psiphon();
    ui_call!(close_connecting_popup());
    let (psiphon_proc, socks_port, http_port) = match launched {
        Some(value) => value,
        None => {
            if STOP.load(std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            if DISCONNECT_NOW.swap(false, std::sync::atomic::Ordering::SeqCst) {
                stop_psiphon_upstream();
            }
            stop_psiphon_upstream();
            ui_call!(show_main_menu());
            return;
        }
    };
    if STOP.load(std::sync::atomic::Ordering::SeqCst) {
        stop_psiphon(&psiphon_proc);
        return;
    }
    if DISCONNECT_NOW.swap(false, std::sync::atomic::Ordering::SeqCst) {
        stop_psiphon(&psiphon_proc);
        stop_psiphon_upstream();
        ui_call!(show_main_menu());
        return;
    }
    if let Some(port) = http_port {
        ACTIVE_HTTP_PORT.store(port, std::sync::atomic::Ordering::SeqCst);
    }
    let mut choice = crate::storage::get_str("psiphon_mode").to_lowercase();
    // The separate game preset is gone: the tunnel itself carries the game
    // tuning now, so a saved "game" choice from an older version means Tunnel.
    if choice == "game" {
        choice = "tunnel".to_string();
    }
    if choice != "proxy" && choice != "tunnel" {
        choice = "proxy".to_string();
    }
    say!("  Psiphon mode: {choice}");
    let mut session_proc: Option<Process> = None;
    let is_tun;
    if choice != "proxy" {
        let Some(socks_port) = socks_port else {
            say!("  Psiphon did not expose a SOCKS port.");
            stop_psiphon(&psiphon_proc);
            stop_psiphon_upstream();
            ui_call!(show_main_menu());
            return;
        };
        // A TUN on top of a tunnel that is not passing traffic yet always looks
        // like "could not connect": Xray's probes time out in seconds. Wait for
        // Psiphon's own SOCKS proxy to carry a request first.
        say!("  waiting for Psiphon's SOCKS proxy to pass traffic...");
        let psiphon_proxy = format!("socks5h://127.0.0.1:{socks_port}");
        // One request per round with a total budget: retries happen inside the
        // budget, so a tunnel that needs a few more seconds still gets them
        // without a serial 3-URL timeout per round.
        let psiphon_ready = crate::latency::wait_through(&psiphon_proxy, 4.0, 18.0);
        if abort_requested() {
            stop_psiphon(&psiphon_proc);
            return;
        }
        if !psiphon_ready {
            say!("  Psiphon is up but not passing traffic; not starting the TUN.");
            stop_psiphon(&psiphon_proc);
            stop_psiphon_upstream();
            DISCONNECT_NOW.store(false, std::sync::atomic::Ordering::SeqCst);
            let title = "Psiphon".to_string();
            ui_call!(
                show_error_dialog(
                    title,
                    "The Psiphon tunnel opened its local proxy but no request got \
                     through, so the full tunnel was not started.\n\nTry again in a \
                     moment, pick a different exit country, or use Proxy mode. The \
                     activity log holds the Psiphon output."
                        .to_string()
                )
            );
            ui_call!(show_main_menu());
            return;
        }
        say!("  Psiphon is passing traffic.");
        let psiphon_out = serde_json::json!({
            "protocol": "socks",
            "settings": {"servers": [{"address": "127.0.0.1", "port": socks_port}]},
        });
        let inner_port = if psiphon_upstream().is_some() {
            Some(PSIPHON_INNER_PORT)
        } else {
            None
        };
        let proc = connect(&psiphon_out, true, inner_port);
        let Some(proc) = proc else {
            if STOP.load(std::sync::atomic::Ordering::SeqCst) {
                stop_psiphon(&psiphon_proc);
                return;
            }
            stop_psiphon(&psiphon_proc);
            stop_psiphon_upstream();
            DISCONNECT_NOW.store(false, std::sync::atomic::Ordering::SeqCst);
            ui_call!(show_main_menu());
            return;
        };
        is_tun = true;
        set_tun_mode(true);
        match inner_port {
            Some(port) => say!("  [TUN active over Psiphon, inner port {port}]"),
            None => say!("  [TUN active over Psiphon]"),
        }
        session_proc = Some(proc);
    } else {
        set_proxy(true);
        is_tun = false;
    }
    say!("Connected via Psiphon.");
    ui_call!(
        show_connected(
            if is_tun { "Psiphon (TUN)" } else { "Psiphon (Proxy)" }.to_string(),
            is_tun
        )
    );
    start_stats_monitor();
    if is_tun {
        connected_session_loop(session_proc.as_ref(), None);
        cleanup_after_session(session_proc.as_ref());
        stop_psiphon(&psiphon_proc);
    } else {
        connected_session_loop(None, None);
        cleanup_after_session(None);
        stop_psiphon(&psiphon_proc);
    }
}

fn run_aether_mode() {
    let mut mode = crate::storage::get_str("aether_mode").to_lowercase();
    if mode != "proxy" && mode != "tunnel" {
        mode = "proxy".to_string();
    }
    let is_tun = mode == "tunnel";
    ui_call!(show_connecting_popup("Starting Aether…"));
    let aether_proc = match crate::aether::launch() {
        Some(proc) => proc,
        None => {
            ui_call!(close_connecting_popup());
            if STOP.load(std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            if cancel_requested() {
                clear_cancel();
                ui_call!(show_main_menu());
                return;
            }
            let title = "Aether".to_string();
            ui_call!(
                show_error_dialog(
                    title,
                    "Could not start Aether.\n\nMake sure assets/aether.exe exists \
                     and the activity log shows no tunnel error."
                        .to_string()
                )
            );
            ui_call!(show_main_menu());
            return;
        }
    };
    if DISCONNECT_NOW.swap(false, std::sync::atomic::Ordering::SeqCst) {
        crate::aether::stop_aether(&aether_proc);
        ui_call!(close_connecting_popup());
        ui_call!(show_main_menu());
        return;
    }
    say!("Connecting through Aether ({mode})...");
    // Aether's tunnel carries UDP, so games keep their UDP traffic inside it.
    set_udp_via_tunnel(true);
    let proc = connect(&crate::aether::outbound(), is_tun, None);
    ui_call!(close_connecting_popup());
    let Some(proc) = proc else {
        crate::aether::stop_aether(&aether_proc);
        if STOP.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        DISCONNECT_NOW.store(false, std::sync::atomic::Ordering::SeqCst);
        // A cancelled attempt is not a failure, so no error dialog for it.
        if cancel_requested() {
            clear_cancel();
            ui_call!(show_main_menu());
            return;
        }
        let title = "Aether".to_string();
        ui_call!(
            show_error_dialog(
                title,
                "Could not route traffic through Aether.\n\nSee the activity log for \
                 the Xray output."
                    .to_string()
            )
        );
        ui_call!(show_main_menu());
        return;
    };
    set_tun_mode(is_tun);
    if !is_tun {
        set_proxy(true);
    } else {
        say!("  [TUN active]");
    }
    say!("Connected via Aether.");
    ui_call!(show_connected(
        if is_tun { "Aether (TUN)" } else { "Aether (Proxy)" }.to_string(),
        is_tun
    ));
    start_stats_monitor();
    connected_session_loop(Some(&proc), None);
    cleanup_after_session(Some(&proc));
}

/// The worker thread entry point; returns when the app shuts down.
pub fn main() {
    crate::log::open();
    load_settings();
    if let Some(max_servers) = get_max_servers_to_scan() {
        let mut pool = load_scan_pool();
        if pool.len() > max_servers {
            pool.truncate(max_servers);
            save_scan_pool(&pool);
            debug(&format!(
                "[pool] trimmed to {max_servers} entries on startup"
            ));
        }
    }
    set_psiphon_region(String::new());
    apply_psiphon_config("", Some(""));
    if !xray().exists() {
        show_error("xray.exe not found", &format!("Place it in:\n{}", assets().display()));
        STOP.store(true, std::sync::atomic::Ordering::SeqCst);
        return;
    }
    say!("Auto V2Ray Client started");
    say!("Running as administrator: {}", is_admin());
    kill_orphan_xray();
    kill_orphan_singbox();
    crate::engines::kill_orphan_aether();
    set_psiphon_upstream(None);
    set_psiphon_upstream_name(None);
    say!("Clearing proxy...");
    ACTIVE_HTTP_PORT.store(HTTP_PORT, std::sync::atomic::Ordering::SeqCst);
    set_proxy(false);
    // Keep the unused import honest: the session picker needs the port list.
    let _ = (SOCKS_PORT, &SETTINGS);
    while !STOP.load(std::sync::atomic::Ordering::SeqCst) {
        stop_stats_monitor();
        let mode = match ask_mode_loop() {
            Some(mode) => mode,
            None => break,
        };
        if STOP.load(std::sync::atomic::Ordering::SeqCst) {
            break;
        }
        match mode.as_str() {
            "scan_connect" => run_scan_mode(),
            "saved" => run_saved_mode(),

            "psiphon" => run_psiphon_mode(),
            "aether" => run_aether_mode(),
            _ => {}
        }
    }
    stop_stats_monitor();
    STOP.store(true, std::sync::atomic::Ordering::SeqCst);
    say!("Shutting down...");
    if let Some(proc) = current_xray() {
        stop_xray(&proc);
    }
    if let Some(proc) = current_singbox() {
        stop_singbox();
    }
    if let Some(proc) = current_psiphon() {
        stop_psiphon(&proc);
    }
    stop_psiphon_upstream();
    crate::aether::stop_current_aether();
    ACTIVE_HTTP_PORT.store(HTTP_PORT, std::sync::atomic::Ordering::SeqCst);
    set_proxy(false);
    ui_bridge::post(|app| app.request_close());
    say!("Bye.");
    crate::log::close();
    WORKER_DONE.store(true, std::sync::atomic::Ordering::SeqCst);
}
