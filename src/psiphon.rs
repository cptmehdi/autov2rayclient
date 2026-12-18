//! Psiphon launcher, regions and upstream proxy support.

use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::config::{HTTP_PORT, PSIPHON_STARTUP_TIMEOUT, SOCKS_PORT, TIMEOUT};
use crate::connect::{prepare_outbound, proxy_cfg};
use crate::engines::{kill_orphan_xray, run_xray, stop_xray};
use crate::latency::probe_best_of;
use crate::log::debug;
use crate::model::Server;
use crate::net::{port_in_use, wait_port};
use crate::proc::Process;
use crate::say;
use crate::state::{
    abort_requested, assets, current_xray, psiphon_config_path, psiphon_path, psiphon_region,
    psiphon_upstream, psiphon_upstream_name, set_current_psiphon, set_psiphon_upstream,
    set_psiphon_upstream_name, STOP, xray_debug_log,
};
use crate::storage::{get_str, persist_settings, set_setting};
use crate::sys::hidden;

fn read_psiphon_config() -> Value {
    std::fs::read_to_string(psiphon_config_path())
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

fn write_psiphon_config(cfg: &Value) -> bool {
    match serde_json::to_string_pretty(cfg) {
        Ok(text) => match std::fs::write(psiphon_config_path(), text) {
            Ok(()) => true,
            Err(err) => {
                debug(&format!("[psiphon] config write failed: {err}"));
                false
            }
        },
        Err(err) => {
            debug(&format!("[psiphon] config write failed: {err}"));
            false
        }
    }
}

/// Rewrite `psiphon.config` with the chosen region and upstream proxy.
pub fn apply_psiphon_config(region: &str, upstream_proxy: Option<&str>) -> bool {
    let mut cfg = read_psiphon_config();
    let Some(map) = cfg.as_object_mut() else {
        return false;
    };
    map.remove("ServerEntries");
    if region.is_empty() {
        map.remove("EgressRegion");
    } else {
        map.insert("EgressRegion".to_string(), json!(region));
    }
    let proxy = match upstream_proxy {
        Some(value) => value.to_string(),
        None => get_str("psiphon_upstream_proxy"),
    };
    let proxy = proxy.trim().to_string();
    if proxy.is_empty() {
        map.remove("UpstreamProxyURL");
    } else {
        map.insert("UpstreamProxyURL".to_string(), json!(proxy));
    }
    write_psiphon_config(&cfg)
}

pub fn stop_psiphon(process: &Process) {
    process.stop();
    set_current_psiphon(None);
}

pub fn stop_current_psiphon() {
    if let Some(process) = crate::state::current_psiphon() {
        process.stop();
    }
    set_current_psiphon(None);
}

/// Start xray in front of Psiphon so Psiphon's own traffic goes through it.
pub fn launch_psiphon_upstream_xray(config: &Server) -> (Option<Process>, String) {
    let name = config.0.clone();
    let out = match prepare_outbound(&config.1, true) {
        Ok(out) => out,
        Err(err) => return (None, format!("prepare outbound failed: {err}")),
    };
    let cfg = proxy_cfg(&out);
    let log = xray_debug_log();
    if log.exists() {
        let _ = std::fs::remove_file(&log);
    }
    if port_in_use(SOCKS_PORT) || port_in_use(HTTP_PORT) {
        let tracked_alive = current_xray().map(|process| process.is_alive()).unwrap_or(false);
        if tracked_alive {
            return (
                None,
                "Another Xray instance is already running on 10808/10809 — stop it first"
                    .to_string(),
            );
        }
        kill_orphan_xray();
        std::thread::sleep(Duration::from_secs(1));
        if port_in_use(SOCKS_PORT) || port_in_use(HTTP_PORT) {
            return (
                None,
                format!("port {SOCKS_PORT}/{HTTP_PORT} still in use"),
            );
        }
    }
    let Some(process) = run_xray(&cfg, "psiphon_upstream_xray.json", false, false) else {
        return (None, "Xray failed to start".to_string());
    };
    let alive = || process.is_alive();
    if !wait_port(HTTP_PORT, Some(&alive), 10) {
        stop_xray(&process);
        return (None, "Xray failed to open HTTP port".to_string());
    }
    match probe_best_of(Some(&format!("http://127.0.0.1:{HTTP_PORT}")), TIMEOUT as f64) {
        Some(ms) => (Some(process), format!("upstream ready ({ms:.0} ms) — {name}")),
        None => {
            stop_xray(&process);
            (None, "Xray proxy probe failed".to_string())
        }
    }
}

pub fn stop_psiphon_upstream() {
    let process = psiphon_upstream();
    let had_upstream = process.is_some();
    set_psiphon_upstream(None);
    set_psiphon_upstream_name(None);
    if let Some(process) = process {
        stop_xray(&process);
    }
    if had_upstream {
        let current = get_str("psiphon_upstream_proxy");
        if current == format!("http://127.0.0.1:{HTTP_PORT}") {
            set_setting("psiphon_upstream_proxy", json!(""));
            persist_settings();
        }
    }
}

/// Launch the Psiphon tunnel core and wait for its proxy ports.
///
/// Returns `(process, socks port, http port)`.
pub fn launch_psiphon() -> Option<(Process, Option<u16>, Option<u16>)> {
    let exe = psiphon_path();
    if !exe.exists() {
        say!("  Psiphon binary not found: {}", exe.display());
        return None;
    }
    if !psiphon_config_path().exists() {
        say!(
            "  Psiphon config not found: {}",
            psiphon_config_path().display()
        );
        return None;
    }
    let region = psiphon_region();
    let upstream_proxy = get_str("psiphon_upstream_proxy").trim().to_string();
    apply_psiphon_config(&region, Some(&upstream_proxy));
    if !region.is_empty() {
        say!("  exit country: {region}");
    } else {
        say!("  auto-select (fastest)");
    }
    if upstream_proxy.is_empty() {
        say!("  direct connection (no upstream proxy)");
    } else {
        say!("  upstream proxy: {upstream_proxy}");
    }

    say!("Launching Psiphon...");
    let mut command = Command::new(&exe);
    command
        .arg("--config")
        .arg(psiphon_config_path())
        .current_dir(assets())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hidden(&mut command);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            say!("  failed to launch Psiphon: {err}");
            return None;
        }
    };

    let socks = Arc::new(Mutex::new(None::<u16>));
    let http = Arc::new(Mutex::new(None::<u16>));
    let connected_region = Arc::new(Mutex::new(None::<String>));
    let mut readers: Vec<Box<dyn Read + Send>> = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        readers.push(Box::new(stdout));
    }
    if let Some(stderr) = child.stderr.take() {
        readers.push(Box::new(stderr));
    }
    for reader in readers {
        let socks = socks.clone();
        let http = http.clone();
        let region_seen = connected_region.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(reader).lines().map_while(Result::ok) {
                if STOP.load(std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                let line = line.trim().to_string();
                if line.is_empty() {
                    continue;
                }
                debug(&format!("[psiphon] {line}"));
                let Ok(value) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                let notice = value
                    .get("noticeType")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let data = value.get("data").cloned().unwrap_or_else(|| json!({}));
                match notice {
                    "ListeningSocksProxyPort" => {
                        if let Some(port) = data.get("port").and_then(|v| v.as_u64()) {
                            *socks.lock().unwrap() = Some(port as u16);
                        }
                    }
                    "ListeningHttpProxyPort" => {
                        if let Some(port) = data.get("port").and_then(|v| v.as_u64()) {
                            *http.lock().unwrap() = Some(port as u16);
                        }
                    }
                    "ConnectedServerRegion" => {
                        let region = data
                            .get("serverRegion")
                            .and_then(|v| v.as_str())
                            .unwrap_or("?")
                            .to_string();
                        say!("  tunnel ready (region: {region})");
                        *region_seen.lock().unwrap() = Some(region);
                    }
                    _ => {}
                }
            }
        });
    }

    let process = Process::new(child);
    say!("  waiting for tunnel (up to {PSIPHON_STARTUP_TIMEOUT}s)...");
    let deadline = Instant::now() + Duration::from_secs(PSIPHON_STARTUP_TIMEOUT);
    let mut ready = false;
    while Instant::now() < deadline {
        if abort_requested() {
            process.stop();
            return None;
        }
        if !process.is_alive() {
            say!("  Psiphon exited unexpectedly.");
            process.stop();
            return None;
        }
        // Both parts matter. Psiphon announces its local proxy ports at
        // startup, *before* it has dialed a server, so the ports alone say
        // nothing about the tunnel; ConnectedServerRegion is the notice that
        // the handshake actually finished. Breaking on the ports made the
        // caller probe a tunnel that was still being established.
        if http.lock().unwrap().is_some() && connected_region.lock().unwrap().is_some() {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    if !ready {
        if http.lock().unwrap().is_none() {
            say!("  Psiphon never opened a proxy port.");
            process.stop();
            return None;
        }
        say!("  warning: tunnel not fully confirmed, continuing anyway.");
    }
    // Short settle only: the caller probes Psiphon's proxy for real traffic,
    // which is a better readiness signal than a blanket 3 s wait.
    std::thread::sleep(Duration::from_millis(300));
    let http_port = *http.lock().unwrap();
    let socks_port = *socks.lock().unwrap();
    say!(
        "  Psiphon ready on 127.0.0.1:{}",
        http_port.map(|p| p.to_string()).unwrap_or_else(|| "?".into())
    );
    set_current_psiphon(Some(process.clone()));
    Some((process, socks_port, http_port))
}

/// Saved-config picker support: is a Psiphon upstream xray currently running?
pub fn upstream_alive() -> bool {
    psiphon_upstream()
        .map(|process| process.is_alive())
        .unwrap_or(false)
}

pub fn upstream_label() -> Option<String> {
    psiphon_upstream_name()
}
