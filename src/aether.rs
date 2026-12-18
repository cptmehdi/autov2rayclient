//! Aether: a userspace WARP client that exposes a local SOCKS5 proxy.
//!
//! The app starts `assets/aether.exe` with the WireGuard transport and no
//! prompts. Aether finds a reachable edge, builds the tunnel and listens on
//! 127.0.0.1:1819. Xray then dials that SOCKS port, so proxy mode keeps the
//! usual system-proxy wiring and tunnel mode gets the normal sing-box TUN.
//! Aether keeps its WARP identity in `assets/aether.toml`.

use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::log::debug;
use crate::proc::Process;
use crate::say;
use crate::state::{abort_requested, aether_config_path, aether_path, assets, set_current_aether};
use crate::sys::hidden;

/// Where Aether serves its SOCKS5 proxy.
pub const AETHER_SOCKS_PORT: u16 = 1819;

const STARTUP_TIMEOUT: u64 = 60;

/// Start `aether.exe` and wait until its SOCKS proxy accepts connections.
pub fn launch() -> Option<Process> {
    let exe = aether_path();
    if !exe.exists() {
        say!("  aether.exe not found: {}", exe.display());
        return None;
    }
    if crate::net::port_in_use(AETHER_SOCKS_PORT) {
        say!("  port {AETHER_SOCKS_PORT} is already in use");
        return None;
    }
    say!("Launching Aether (WireGuard)...");
    let mut command = Command::new(&exe);
    command
        .arg("--config")
        .arg(aether_config_path())
        .arg("--wg")
        .arg("-4")
        .arg("--scan")
        .arg("balanced")
        .arg("--quick-reconnect")
        .arg("--bind")
        .arg(format!("127.0.0.1:{AETHER_SOCKS_PORT}"))
        .current_dir(assets())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hidden(&mut command);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            say!("  failed to launch Aether: {err}");
            return None;
        }
    };

    let mut readers: Vec<Box<dyn Read + Send>> = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        readers.push(Box::new(stdout));
    }
    if let Some(stderr) = child.stderr.take() {
        readers.push(Box::new(stderr));
    }
    for reader in readers {
        std::thread::spawn(move || {
            for line in BufReader::new(reader).lines().map_while(Result::ok) {
                let line = line.trim_end().to_string();
                if line.is_empty() {
                    continue;
                }
                debug(&format!("[aether] {line}"));
                let lower = line.to_lowercase();
                if lower.contains("error") || lower.contains("fail") || lower.contains("warn") {
                    say!("    [aether] {line}");
                }
            }
        });
    }

    let process = Process::new(child);
    // Aether opens its SOCKS listener before the scan has found a gateway, so
    // an open port means nothing. Readiness is a real request that gets
    // through the proxy, the same data-plane check the tunnel itself makes.
    let proxy = format!("socks5h://127.0.0.1:{AETHER_SOCKS_PORT}");
    say!("  waiting for the tunnel to pass traffic (up to {STARTUP_TIMEOUT}s)...");
    let deadline = Instant::now() + Duration::from_secs(STARTUP_TIMEOUT);
    let mut ready = false;
    while Instant::now() < deadline {
        if abort_requested() {
            process.stop();
            return None;
        }
        if !process.is_alive() {
            say!("  Aether exited unexpectedly.");
            return None;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        let round = left.min(Duration::from_secs(5)).as_secs_f64().max(1.0);
        if crate::latency::wait_through(&proxy, 4.0, round) {
            ready = true;
            break;
        }
    }
    if !ready {
        say!("  Aether did not pass traffic.");
        process.stop();
        return None;
    }
    say!("  Aether ready on 127.0.0.1:{AETHER_SOCKS_PORT}");
    set_current_aether(Some(process.clone()));
    Some(process)
}

pub fn stop_aether(process: &Process) {
    process.stop();
    set_current_aether(None);
}

pub fn stop_current_aether() {
    if let Some(process) = crate::state::current_aether() {
        process.stop();
    }
    set_current_aether(None);
}

/// The Xray outbound that dials Aether's local SOCKS5 proxy.
pub fn outbound() -> Value {
    json!({
        "protocol": "socks",
        "settings": {"servers": [{"address": "127.0.0.1", "port": AETHER_SOCKS_PORT}]},
    })
}

pub fn installed() -> bool {
    aether_path().exists()
}
