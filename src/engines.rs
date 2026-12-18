//! Process control for xray.exe, sing-box.exe and the Psiphon core.

use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{json, Value};

use crate::config::{
        SINGBOX_TUN_ADAPTER_NAME, SINGBOX_TUN_ADDRESS, SINGBOX_TUN_MTU,
    SINGBOX_TUN_STACK, SOCKS_PORT,
};
use crate::log::debug;
use crate::proc::Process;
use crate::say;
use crate::state::{
    abort_requested, assets, local_dns, set_current_singbox, set_current_xray, singbox,
    singbox_log, singbox_tun_config, xray, GameDns,
};
use crate::sys::{hidden, taskkill};

/// Spawn `xray run -c <file>` for *cfg*, writing the config into `assets/`.
pub fn run_xray(cfg: &Value, filename: &str, capture_log: bool, track: bool) -> Option<Process> {
    if abort_requested() {
        return None;
    }
    let path = assets().join(filename);
    if let Ok(text) = serde_json::to_string_pretty(cfg) {
        let _ = std::fs::write(&path, text);
    }
    let exe = xray();
    let mut command = Command::new(&exe);
    command
        .arg("run")
        .arg("-c")
        .arg(&path)
        .current_dir(assets())
        .stdin(Stdio::null());
    if capture_log {
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
    } else {
        command.stdout(Stdio::null()).stderr(Stdio::null());
    }
    hidden(&mut command);
    match command.spawn() {
        Ok(child) => {
            let process = Process::new(child);
            if track {
                set_current_xray(Some(process.clone()));
            }
            Some(process)
        }
        Err(err) => {
            say!("  failed to start xray: {err}");
            debug(&format!("[xray] spawn failed: {err}"));
            None
        }
    }
}

pub fn stop_xray(process: &Process) {
    process.stop();
}

/// Kill whatever is tracked in the current-xray slot.
pub fn stop_current_xray() {
    if let Some(process) = crate::state::current_xray() {
        process.stop();
    }
    crate::state::set_current_xray(None);
}

pub fn kill_orphan_xray() {
    taskkill("xray.exe");
}

pub fn kill_orphan_singbox() {
    taskkill("sing-box.exe");
}

pub fn kill_orphan_psiphon() {
    taskkill("psiphon-tunnel-core-i686.exe");
}

pub fn kill_orphan_aether() {
    taskkill("aether.exe");
}

/// Start sing-box with *config_path*; the log lines stay readable for callers.
pub fn run_singbox(config_path: &std::path::Path) -> Option<(Process, Arc<Mutex<Vec<String>>>)> {
    if abort_requested() {
        return None;
    }
    let exe = singbox();
    if !exe.exists() {
        say!("  sing-box.exe not found at: {}", exe.display());
        return None;
    }
    if !config_path.exists() {
        say!("  sing-box config not found at: {}", config_path.display());
        return None;
    }
    let mut command = Command::new(&exe);
    command
        .arg("run")
        .arg("-c")
        .arg(config_path)
        .current_dir(assets())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hidden(&mut command);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            say!("  failed to start sing-box: {err}");
            return None;
        }
    };
    let captured = Arc::new(Mutex::new(Vec::new()));
    let sink = captured.clone();
    let mut readers: Vec<Box<dyn Read + Send>> = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        readers.push(Box::new(stdout));
    }
    if let Some(stderr) = child.stderr.take() {
        readers.push(Box::new(stderr));
    }
    for reader in readers {
        let sink = sink.clone();
        thread::spawn(move || {
            let lines = BufReader::new(reader).lines();
            for line in lines.map_while(Result::ok) {
                let line = line.trim_end().to_string();
                debug(&format!("[singbox] {line}"));
                let lower = line.to_lowercase();
                if lower.contains("error") || lower.contains("failed") || lower.contains("warn") {
                    say!("    [singbox] {line}");
                }
                let mut guard = sink.lock().unwrap();
                guard.push(line);
                if guard.len() > 200 {
                    guard.remove(0);
                }
            }
        });
    }
    let process = Process::new(child);
    set_current_singbox(Some(process.clone()));
    Some((process, captured))
}

pub fn stop_singbox() {
    if let Some(process) = crate::state::current_singbox() {
        process.stop();
    }
    crate::state::set_current_singbox(None);
}

pub fn stop_psiphon_process(process: &Process) {
    process.stop();
}

/// Resolver block for the TUN. DNS runs *through the proxy*, so it can only
/// use a port the provider actually lets out. Plain DoT is hard-wired to 853,
/// which plenty of servers filter — those configs then had no working resolver
/// inside the tunnel and looked dead. DoH on 443 is allowed everywhere.
/// `None` means sing-box gets no resolver at all: DNS is left to Windows.
fn dns_block(doh: bool) -> Option<Value> {
    // Game Mode has no server to carry DNS, so a resolver picked there is
    // queried at its own address instead.
    match local_dns() {
        GameDns::Off => return None,
        GameDns::Provider {
            primary,
            secondary,
            ..
        } => {
            return Some(json!({
                "servers": [
                    {"type": "udp", "tag": "proxy-dns-1", "server": primary,
                     "detour": "xray-socks"},
                    {"type": "udp", "tag": "proxy-dns-2", "server": secondary,
                     "detour": "xray-socks"},
                ],
                "final": "proxy-dns-1",
            }))
        }
        GameDns::Auto => {}
    }
    Some(if doh {
        json!({
            "servers": [
                {"type": "https", "tag": "proxy-dns-1", "server": "1.1.1.1",
                 "server_port": 443, "path": "/dns-query",
                 "tls": {"server_name": "cloudflare-dns.com"},
                 "detour": "xray-socks"},
                {"type": "https", "tag": "proxy-dns-2", "server": "8.8.8.8",
                 "server_port": 443, "path": "/dns-query",
                 "tls": {"server_name": "dns.google"},
                 "detour": "xray-socks"},
                {"type": "tls", "tag": "proxy-dot-1", "server": "1.1.1.1",
                 "server_port": 853, "detour": "xray-socks"},
            ],
            "final": "proxy-dns-1",
        })
    } else {
        json!({
            "servers": [
                {"type": "tls", "tag": "proxy-dns-1", "server": "1.1.1.1",
                 "server_port": 853, "detour": "xray-socks"},
                {"type": "tls", "tag": "proxy-dns-2", "server": "8.8.8.8",
                 "server_port": 853, "detour": "xray-socks"},
            ],
            "final": "proxy-dns-1",
        })
    })
}

/// Write the sing-box TUN config that pulls everything through xray's SOCKS.
pub fn write_singbox_tun_config(
    server_addresses: &[String],
    socks_port: u16,
    exclude_tunnel_processes: bool,
    doh_dns: bool,
) -> bool {
    let mut exclude = vec!["127.0.0.0/8".to_string()];
    // Every tunnel here is tuned for games, so local networks stay off it: LAN
    // games, voice chat and router access keep working while everything else
    // is routed.
    for range in ["192.168.0.0/16", "10.0.0.0/8", "172.16.0.0/12", "169.254.0.0/16"] {
        exclude.push(range.to_string());
    }
    // Every address the server can answer on, not just the first: a hostname
    // that resolves round-robin would otherwise put the tunnel client's own
    // connection back inside the tunnel.
    for address in server_addresses {
        match address.parse::<std::net::IpAddr>() {
            Ok(ip) => {
                if ip.is_ipv6() {
                    exclude.push(format!("{address}/128"));
                } else {
                    exclude.push(format!("{address}/32"));
                }
                debug(&format!("[singbox] excluding VPN server {address} from TUN"));
            }
            Err(_) => debug(&format!("[singbox] VPN server is a hostname ({address})")),
        }
    }
    if server_addresses.is_empty() {
        debug("[singbox] no VPN server address to exclude from the TUN");
    }
    // The tunnel client's own sockets must never re-enter the tunnel: with
    // auto_route, Psiphon's packets to its servers would otherwise loop through
    // sing-box and Xray forever and nothing would reach the internet. Older
    // sing-box builds reject the process matcher, so callers retry without it.
    // With no resolver block there is nothing to hijack DNS into, so the
    // queries simply take the normal route and Windows' own DNS answers them.
    let dns = dns_block(doh_dns);
    let rules = match (exclude_tunnel_processes, dns.is_some()) {
        (true, true) => json!([
            {"process_name": ["psiphon-tunnel-core-i686.exe", "aether.exe", "xray.exe", "sing-box.exe"],
             "action": "route", "outbound": "direct"},
            {"action": "sniff"},
            {"protocol": "dns", "action": "hijack-dns"},
        ]),
        (true, false) => json!([
            {"process_name": ["psiphon-tunnel-core-i686.exe", "aether.exe", "xray.exe", "sing-box.exe"],
             "action": "route", "outbound": "direct"},
            {"action": "sniff"},
        ]),
        (false, true) => json!([
            {"action": "sniff"},
            {"protocol": "dns", "action": "hijack-dns"},
        ]),
        (false, false) => json!([
            {"action": "sniff"},
        ]),
    };
    let mtu = SINGBOX_TUN_MTU;
    let tun = json!({
        "type": "tun",
        "tag": "tun-in",
        "interface_name": SINGBOX_TUN_ADAPTER_NAME,
        "address": [SINGBOX_TUN_ADDRESS],
        "mtu": mtu,
        "auto_route": true,
        "strict_route": false,
        "stack": SINGBOX_TUN_STACK,
        "route_exclude_address": exclude,
    });
    let mut outbounds = vec![
        json!({"type": "socks", "tag": "xray-socks", "server": "127.0.0.1",
               "server_port": socks_port, "version": "5",
               "domain_resolver": "proxy-dns-1"}),
        json!({"type": "direct", "tag": "direct", "domain_resolver": "proxy-dns-1"}),
    ];
    let mut route = json!({
        "auto_detect_interface": true,
        "rules": rules,
        "final": "xray-socks",
    });
    if dns.is_some() {
        route["default_domain_resolver"] = json!("proxy-dns-1");
    } else {
        // No resolver to point at: let sing-box use the system one.
        for outbound in &mut outbounds {
            if let Some(object) = outbound.as_object_mut() {
                object.remove("domain_resolver");
            }
        }
    }
    let mut cfg = json!({
        "log": {"level": "info", "output": singbox_log(), "timestamp": true},
        "inbounds": [tun],
        "outbounds": outbounds,
        "route": route,
    });
    if let Some(dns) = dns {
        cfg["dns"] = dns;
    }
    let path = singbox_tun_config();
    match serde_json::to_string_pretty(&cfg) {
        Ok(text) => match std::fs::write(&path, text) {
            Ok(()) => {
                debug(&format!("[singbox] wrote {}", path.display()));
                true
            }
            Err(err) => {
                say!("  failed to write sing-box config: {err}");
                false
            }
        },
        Err(err) => {
            say!("  failed to write sing-box config: {err}");
            false
        }
    }
}

/// `sing-box check -c <config>` validation used before starting TUN.
pub fn check_singbox_config(path: &std::path::Path) -> (bool, Vec<String>) {
    let status = crate::sys::run_hidden(
        &[
            &singbox().to_string_lossy().to_string(),
            "check",
            "-c",
            &path.to_string_lossy().to_string(),
        ],
        10,
    );
    let lines: Vec<String> = status
        .1
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.to_string())
        .collect();
    (status.0 == 0, lines)
}

/// Last lines of xray's own debug log, shown when a connection fails.
pub fn print_xray_tail(limit: usize) {
    let path = crate::state::xray_debug_log();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    let mut tail: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    if tail.len() > limit {
        tail = tail.split_off(tail.len() - limit);
    }
    if tail.is_empty() {
        return;
    }
    say!(
        "  last {} lines of {}:",
        tail.len(),
        path.file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default()
    );
    for line in tail {
        say!("    {line}");
    }
}

/// Default SOCKS port helper (kept next to the engine code that uses it).
pub fn default_socks_port() -> u16 {
    SOCKS_PORT
}
