//! Xray/sing-box config building and the `connect` routine.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use crate::config::{
    BROWSER_USER_AGENT, DOMAIN_STRATEGY, HTTP_PORT, MUX_CONCURRENCY, REALDELAY_ACCEPT_ATTEMPTS,
    REALDELAY_ACCEPT_MIN_PASS, SINGBOX_TUN_ADAPTER_NAME, SINGBOX_TUN_ADDRESS, SOCKS_PORT,
    STATS_API_PORT, TIMEOUT, USE_MUX,
};
use crate::engines::{
    check_singbox_config, kill_orphan_singbox, kill_orphan_xray, print_xray_tail, run_singbox,
    run_xray, stop_singbox, stop_xray, write_singbox_tun_config,
};
use crate::latency::probe_best_of;
use crate::log::debug;
use crate::net::{get_addr, port_in_use, sockopt_base, sockopt_iran, wait_port};
use crate::proc::Process;
use crate::say;
use crate::state::{
    abort_requested, set_current_xray, set_tun_mode, singbox, singbox_log, singbox_tun_config,
    xray_debug_log,
};
use crate::sys::run_hidden;
use crate::ui_bridge::post;

/// Clone an outbound for use as the single "proxy" outbound.
///
/// *allow_mux* is false under the TUN: Xray's mux carries TCP only, and the
/// tunnel pushes every app's UDP (QUIC/HTTP-3, DNS, games, calls) into this same
/// outbound. Muxing there loses that traffic and stalls the shared session, so
/// those configs break in tunnel mode while proxy mode (TCP only) stays fine.
pub fn prepare_outbound(outbound: &Value, allow_mux: bool) -> Result<Value, String> {
    let mut map: Map<String, Value> = match outbound.clone() {
        Value::Object(map) => map,
        _ => return Err("outbound is not an object".to_string()),
    };
    map.insert("tag".to_string(), json!("proxy"));
    let protocol = map
        .get("protocol")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .to_string();
    if protocol == "wireguard" {
        // WireGuard dials its peer inside the outbound; streams and mux do not
        // apply to it.
        return Ok(Value::Object(map));
    }
    if USE_MUX && allow_mux && matches!(protocol.as_str(), "vmess" | "vless" | "trojan") {
        map.insert(
            "mux".to_string(),
            json!({"enabled": true, "concurrency": MUX_CONCURRENCY}),
        );
    }
    let mut stream = match map.get("streamSettings").cloned() {
        Some(Value::Object(stream)) => stream,
        _ => Map::new(),
    };
    let security = stream
        .get("security")
        .and_then(|value| value.as_str())
        .unwrap_or("none")
        .to_string();
    if !stream.contains_key("sockopt") {
        stream.insert(
            "sockopt".to_string(),
            if security == "tls" || security == "reality" {
                sockopt_iran()
            } else {
                sockopt_base()
            },
        );
    }
    map.insert("streamSettings".to_string(), Value::Object(stream));
    Ok(Value::Object(map))
}

fn stats_blocks() -> Value {
    json!({
        "stats": {},
        "api": {"tag": "api", "services": ["StatsService"]},
        "policy": {"system": {
            "statsInboundUplink": true,
            "statsInboundDownlink": true,
            "statsOutboundUplink": true,
            "statsOutboundDownlink": true,
        }},
    })
}

fn stats_api_inbound() -> Value {
    json!({
        "tag": "api",
        "listen": "127.0.0.1",
        "port": STATS_API_PORT,
        "protocol": "dokodemo-door",
        "settings": {"address": "127.0.0.1"},
    })
}

/// Full proxy config: SOCKS + HTTP inbounds, stats API, IR bypass.
pub fn proxy_cfg(outbound: &Value) -> Value {
    let mut cfg = json!({
        "log": {"loglevel": "debug", "error": xray_debug_log()},
        "inbounds": [
            {"tag": "socks", "listen": "127.0.0.1", "port": SOCKS_PORT,
             "protocol": "socks", "settings": {"udp": true}},
            {"tag": "http", "listen": "127.0.0.1", "port": HTTP_PORT, "protocol": "http"},
            stats_api_inbound(),
        ],
        "outbounds": [outbound.clone(), {"tag": "direct", "protocol": "freedom"}],
        "routing": {
            "domainStrategy": DOMAIN_STRATEGY,
            "rules": [
                {"type": "field", "inboundTag": ["api"], "outboundTag": "api"},
                {"type": "field", "domain": ["geosite:category-ir"], "outboundTag": "direct"},
                {"type": "field", "ip": ["geoip:ir"], "outboundTag": "direct"},
                {"type": "field", "network": "tcp,udp", "outboundTag": "proxy"},
            ],
        },
    });
    if let (Some(target), Some(extra)) = (cfg.as_object_mut(), Some(stats_blocks())) {
        if let Value::Object(extra) = extra {
            for (key, value) in extra {
                target.insert(key, value);
            }
        }
    }
    cfg
}

/// SOCKS-only config used underneath the sing-box TUN interface.
///
/// UDP is sent straight out for a tunnel that carries TCP only, because
/// proxying it would blackhole it. Aether's WireGuard tunnel carries UDP, so
/// game traffic goes through it instead (see `set_udp_via_tunnel`).
pub fn socks_only_cfg(outbound: &Value, socks_port: u16, with_stats: bool) -> Value {
    let mut inbounds = vec![json!({
        "tag": "socks",
        "listen": "127.0.0.1",
        "port": socks_port,
        "protocol": "socks",
        "settings": {"udp": true},
    })];
    let mut rules = vec![
        json!({"type": "field", "domain": ["geosite:category-ir"], "outboundTag": "direct"}),
        json!({"type": "field", "ip": ["geoip:ir"], "outboundTag": "direct"}),
        json!({"type": "field", "network": "tcp,udp", "outboundTag": "proxy"}),
    ];
    if with_stats {
        inbounds.push(stats_api_inbound());
        rules.insert(
            0,
            json!({"type": "field", "inboundTag": ["api"], "outboundTag": "api"}),
        );
    }
    // UDP goes straight out for a TCP-only tunnel (Psiphon). Aether carries
    // UDP, so game traffic takes the proxy rule with the rest of the traffic.
    // DNS is hijacked by sing-box before it ever reaches these rules.
    if !crate::state::udp_via_tunnel() {
        rules.insert(
            if with_stats { 1 } else { 0 },
            json!({"type": "field", "network": "udp", "outboundTag": "direct"}),
        );
    }
    let mut cfg = json!({
        "log": {"loglevel": "warning", "error": xray_debug_log()},
        "inbounds": inbounds,
        "outbounds": [outbound.clone(), {"tag": "direct", "protocol": "freedom"}],
        "routing": {"domainStrategy": "AsIs", "rules": rules},
    });
    if with_stats {
        if let (Some(target), Value::Object(extra)) = (cfg.as_object_mut(), stats_blocks()) {
            for (key, value) in extra {
                target.insert(key, value);
            }
        }
    }
    cfg
}

fn remove_if_exists(path: &std::path::Path) {
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
}

/// Why the current attempt failed, filled by the step that gave up so the
/// popup can show a reason instead of closing silently.
static FAILURE: Mutex<Option<String>> = Mutex::new(None);

fn set_reason(reason: impl Into<String>) {
    *FAILURE.lock().unwrap() = Some(reason.into());
}

/// Close the popup, or leave it up with the failure reason.
fn finish(result: Option<Process>) -> Option<Process> {
    let reason = FAILURE.lock().unwrap().take();
    match (&result, reason) {
        (None, Some(reason)) => post(move |app| app.fail_connecting_popup(reason)),
        _ => post(|app| app.close_connecting_popup()),
    }
    result
}

/// Connect through *outbound*. Returns the running xray process on success.
pub fn connect(outbound: &Value, tun: bool, inner_socks_port: Option<u16>) -> Option<Process> {
    // Shown first: even a config we cannot prepare should report its reason in
    // the same popup the user is watching.
    post(move |app| {
        app.show_connecting_popup(if tun {
            "Setting up tunnel…"
        } else {
            "Connecting proxy…"
        })
    });
    *FAILURE.lock().unwrap() = None;

    let out = match prepare_outbound(outbound, !tun) {
        Ok(out) => out,
        Err(err) => {
            say!("  cannot use this config: {err}");
            set_reason(err);
            return finish(None);
        }
    };
    // WireGuard has to complete a handshake before any probe can succeed, so a
    // 1 s probe timeout kills the tunnel before it has a chance to come up.
    let protocol = out
        .get("protocol")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .to_lowercase();
    // WireGuard has to handshake, and a local SOCKS hop (Aether, Psiphon)
    // carries a remote tunnel whose first packet is slower than a direct
    // config's; a 1 s probe kills both before they can answer.
    let probe_timeout = if protocol == "wireguard" || protocol == "socks" {
        TIMEOUT.max(8) as f64
    } else {
        TIMEOUT as f64
    };

    let result = connect_inner(&out, tun, inner_socks_port, probe_timeout);
    finish(result)
}

/// Bring up the game-tuned TUN with no proxy server at all.
///
/// Xray still runs, but its only outbound is `freedom`, so no packet leaves the
/// machine through a remote endpoint: what applies is the local interface
/// tuning only (small MTU, LAN bypassed, DNS hijacked, UDP direct). That is the
/// case a proxy cannot fix — a game that breaks because its traffic is being
/// proxied — and it never needs a config or a server.
pub fn connect_local_tun() -> Option<Process> {
    post(|app| app.show_connecting_popup("Starting local tunnel…"));
    *FAILURE.lock().unwrap() = None;
    let outbound = json!({"tag": "proxy", "protocol": "freedom"});
    let result = connect_tun(&outbound, None, TIMEOUT as f64);
    finish(result)
}

fn connect_inner(
    out: &Value,
    tun: bool,
    inner_socks_port: Option<u16>,
    probe_timeout: f64,
) -> Option<Process> {
    if tun {
        connect_tun(out, inner_socks_port, probe_timeout)
    } else {
        connect_proxy(out, probe_timeout)
    }
}

fn connect_proxy(out: &Value, probe_timeout: f64) -> Option<Process> {
    let cfg = proxy_cfg(out);
    remove_if_exists(&xray_debug_log());
    if port_in_use(SOCKS_PORT) || port_in_use(HTTP_PORT) {
        kill_orphan_xray();
        std::thread::sleep(Duration::from_secs(1));
    }
    let proc = match run_xray(&cfg, "config.json", false, true) {
        Some(proc) => proc,
        None => {
            set_reason("Xray did not start with this config");
            return None;
        }
    };
    let alive = || proc.is_alive();
    if !wait_port(HTTP_PORT, Some(&alive), 6) {
        if abort_requested() {
            stop_xray(&proc);
            return None;
        }
        say!("  connect failed: HTTP port never opened");
        set_reason(format!("Xray started but its HTTP port {HTTP_PORT} never opened"));
        stop_xray(&proc);
        return None;
    }
    let proxy = format!("http://127.0.0.1:{HTTP_PORT}");
    say!("  verifying tunnel...");
    let mut passes = 0;
    for attempt in 0..REALDELAY_ACCEPT_ATTEMPTS {
        if abort_requested() {
            stop_xray(&proc);
            return None;
        }
        match probe_best_of(Some(&proxy), probe_timeout) {
            Some(ms) => {
                passes += 1;
                say!(
                    "    probe {}/{}: OK ({ms:.0} ms)",
                    attempt + 1,
                    REALDELAY_ACCEPT_ATTEMPTS
                );
                // Another success cannot be undone, so the verdict is already
                // decided; the remaining probe would only add waiting time.
                if passes >= REALDELAY_ACCEPT_MIN_PASS {
                    break;
                }
            }
            None => say!(
                "    probe {}/{}: FAILED",
                attempt + 1,
                REALDELAY_ACCEPT_ATTEMPTS
            ),
        }
    }
    if passes < REALDELAY_ACCEPT_MIN_PASS {
        say!(
            "  tunnel not stable ({passes}/{REALDELAY_ACCEPT_ATTEMPTS})"
        );
        set_reason(format!(
            "Proxy failed its probes ({passes}/{REALDELAY_ACCEPT_ATTEMPTS} passed)"
        ));
        print_xray_tail(15);
        stop_xray(&proc);
        return None;
    }
    Some(proc)
}

fn connect_tun(out: &Value, inner_socks_port: Option<u16>, probe_timeout: f64) -> Option<Process> {
    let socks_port = inner_socks_port.unwrap_or(SOCKS_PORT);
    let custom_port = inner_socks_port.is_some();
    let cfg = socks_only_cfg(out, socks_port, !custom_port);
    remove_if_exists(&xray_debug_log());
    remove_if_exists(&singbox_log());
    remove_if_exists(&singbox_tun_config());
    if port_in_use(socks_port) {
        if custom_port {
            say!("  inner SOCKS port {socks_port} is already in use");
            set_reason(format!("Inner SOCKS port {socks_port} is already in use"));
            return None;
        }
        kill_orphan_xray();
        std::thread::sleep(Duration::from_millis(500));
    }
    say!("  starting Xray SOCKS proxy on 127.0.0.1:{socks_port}...");
    let xray_proc = match run_xray(&cfg, "config.json", false, true) {
        Some(proc) => proc,
        None => {
            set_reason("Xray SOCKS proxy did not start");
            return None;
        }
    };
    let xray_alive = || xray_proc.is_alive();
    if !wait_port(socks_port, Some(&xray_alive), 10) {
        if abort_requested() {
            stop_xray(&xray_proc);
            return None;
        }
        match xray_proc.exit_code() {
            Some(code) => {
                say!("  Xray SOCKS proxy failed to start (exit code {code})");
                say!("  see {}", xray_debug_log().display());
            }
            None => say!(
                "  Xray SOCKS proxy failed to start (port {socks_port} not bound after 10 s)"
            ),
        }
        set_reason(format!(
            "Xray SOCKS proxy never opened port {socks_port}"
        ));
        stop_xray(&xray_proc);
        return None;
    }
    let proxy = format!("socks5h://127.0.0.1:{socks_port}");
    // A tunnelled hop (Psiphon over SSH, remote servers under load) regularly
    // needs more than the 1 s probe budget used for direct configs.
    let verify_timeout = probe_timeout.max(8.0);
    say!("  verifying SOCKS proxy (timeout {verify_timeout}s)...");
    let mut passes = 0;
    for attempt in 0..REALDELAY_ACCEPT_ATTEMPTS {
        if abort_requested() {
            stop_xray(&xray_proc);
            return None;
        }
        match probe_best_of(Some(&proxy), verify_timeout) {
            Some(ms) => {
                passes += 1;
                say!(
                    "    probe {}/{}: OK ({ms:.0} ms)",
                    attempt + 1,
                    REALDELAY_ACCEPT_ATTEMPTS
                );
                // Another success cannot be undone, so the verdict is already
                // decided; the remaining probe would only add waiting time.
                if passes >= REALDELAY_ACCEPT_MIN_PASS {
                    break;
                }
            }
            None => say!(
                "    probe {}/{}: FAILED",
                attempt + 1,
                REALDELAY_ACCEPT_ATTEMPTS
            ),
        }
    }
    if passes < REALDELAY_ACCEPT_MIN_PASS {
        say!("  SOCKS proxy not stable ({passes}/{REALDELAY_ACCEPT_ATTEMPTS})");
        set_reason(format!(
            "SOCKS proxy failed its probes ({passes}/{REALDELAY_ACCEPT_ATTEMPTS} passed)"
        ));
        print_xray_tail(15);
        stop_xray(&xray_proc);
        return None;
    }

    say!("  starting sing-box TUN interface...");
    kill_orphan_singbox();
    std::thread::sleep(Duration::from_millis(250));
    let server_host = match get_addr(out) {
        Ok((host, _)) => Some(host),
        Err(_) => None,
    };
    // Every address the server can resolve to has to stay outside the tunnel.
    // Excluding only the first one left Xray dialing an address that the TUN
    // then captured, so hostname-based configs looped back into their own
    // proxy and the tunnel never came up.
    let mut server_ips: Vec<String> = Vec::new();
    if let Some(host) = server_host.as_ref() {
        if host.parse::<std::net::IpAddr>().is_ok() {
            server_ips.push(host.clone());
        } else {
            use std::net::ToSocketAddrs;
            match (host.as_str(), 443u16).to_socket_addrs() {
                Ok(addrs) => {
                    for addr in addrs {
                        let ip = addr.ip().to_string();
                        if !server_ips.contains(&ip) {
                            server_ips.push(ip);
                        }
                    }
                    if server_ips.is_empty() {
                        say!("  could not resolve VPN host {host}");
                    } else {
                        say!("  resolved VPN host {host} -> {}", server_ips.join(", "));
                    }
                }
                Err(_) => say!("  could not resolve VPN host {host}"),
            }
        }
    }
    // Variants in order of preference. The first one is the modern config; the
    // rest keep working with older sing-box builds that reject the process
    // matcher or the DoH resolver entries, instead of failing the connection.
    // A resolver picked (or switched off) in Game Mode is used whatever `doh`
    // says, so only the process-bypass fallback is worth a second attempt
    // there.
    let variants: &[(bool, bool)] = if matches!(crate::state::local_dns(), crate::state::GameDns::Auto)
    {
        &[(true, true), (true, false), (false, true), (false, false)]
    } else {
        &[(true, true), (true, false)]
    };
    let mut checked: (bool, Vec<String>) = (false, Vec::new());
    let mut last_write_ok = false;
    for &(doh, exclude) in variants {
        if !write_singbox_tun_config(&server_ips, socks_port, exclude, doh) {
            break;
        }
        last_write_ok = true;
        checked = check_singbox_config(&singbox_tun_config());
        let dns_label = match crate::state::local_dns() {
            crate::state::GameDns::Provider { name, .. } => format!("{name} DNS"),
            crate::state::GameDns::Off => "system DNS, not managed".to_string(),
            crate::state::GameDns::Auto => format!("{} DNS", if doh { "DoH" } else { "DoT" }),
        };
        let bypass = if exclude { ", process bypass" } else { "" };
        if checked.0 {
            say!("  TUN config accepted ({dns_label}{bypass})");
            break;
        }
        say!("  sing-box rejected the TUN config ({dns_label}{bypass}), trying a simpler one");
    }
    if !last_write_ok {
        set_reason("Could not write the sing-box TUN config");
        stop_xray(&xray_proc);
        return None;
    }
    let (ok, lines) = checked;
    if !ok {
        say!("  sing-box config check FAILED:");
        for line in &lines {
            say!("    {line}");
        }
        set_reason(match lines.first() {
            Some(line) => format!("sing-box rejected the TUN config: {}", line.trim()),
            None => "sing-box rejected the TUN config".to_string(),
        });
        stop_xray(&xray_proc);
        return None;
    }
    let Some((singbox_proc, sb_lines)) = run_singbox(&singbox_tun_config()) else {
        say!("  sing-box failed to start");
        set_reason("sing-box did not start");
        stop_xray(&xray_proc);
        return None;
    };
    // sing-box logs to a file, so its stdout cannot report readiness. Polling
    // the adapter stops this wait as soon as the interface is up instead of
    // always blocking for the full 8 s on every connect.
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if abort_requested() {
            singbox_proc.stop();
            stop_xray(&xray_proc);
            return None;
        }
        if !singbox_proc.is_alive() || tun_adapter_up() {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    if !singbox_proc.is_alive() {
        say!("  sing-box exited unexpectedly. Output was:");
        let captured = sb_lines.lock().unwrap().clone();
        let start = captured.len().saturating_sub(25);
        for line in &captured[start..] {
            say!("    {line}");
        }
        set_reason(match captured.last() {
            Some(line) if !line.trim().is_empty() => {
                format!("sing-box exited at startup: {}", line.trim())
            }
            _ => "sing-box exited right after starting".to_string(),
        });
        stop_xray(&xray_proc);
        return None;
    }
    say!("  TUN interface is active");
    set_tun_mode(true);
    std::thread::sleep(Duration::from_millis(150));
    let _ = run_hidden(&["ipconfig", "/flushdns"], 3);

    let mut os_ip: Option<String> = None;
    for attempt in 0..2 {
        if abort_requested() {
            break;
        }
        match probe_exit_ip(None) {
            Some((ip, country)) => {
                say!("  OS exit IP    : {ip}  ({country})");
                os_ip = Some(ip);
                break;
            }
            None => {
                if attempt < 1 {
                    say!(
                        "  exit IP attempt {}/2 failed, retrying…",
                        attempt + 1
                    );
                    std::thread::sleep(Duration::from_secs(1));
                } else {
                    say!("  OS exit IP    : verify failed");
                }
            }
        }
    }
    if abort_requested() {
        // Cancelled after the TUN came up: take it back down instead of
        // reporting a connection nobody asked for.
        set_tun_mode(false);
        singbox_proc.stop();
        stop_xray(&xray_proc);
        return None;
    }
    if os_ip.is_none() {
        let proxy2 = format!("socks5h://127.0.0.1:{SOCKS_PORT}");
        match probe_exit_ip(Some(&proxy2)) {
            Some((ip, country)) => {
                say!("  SOCKS exit IP : {ip}  ({country})");
                say!(
                    "  WARNING: TUN may not be routing system traffic correctly \
                     (direct fetch failed)."
                );
                say!("  See sing-box log: {}", singbox_log().display());
            }
            None => say!(
                "  SOCKS fallback also failed. See {}",
                singbox_log().display()
            ),
        }
    }
    // Keep the sing-box handle reachable for shutdown.
    crate::state::set_current_singbox(Some(singbox_proc));
    Some(xray_proc)
}

/// True once sing-box has put the TUN adapter up with its address, which is
/// the earliest point that lets the exit-IP check run.
fn tun_adapter_up() -> bool {
    let address = SINGBOX_TUN_ADDRESS.split('/').next().unwrap_or_default();
    let (code, output) = run_hidden(
        &[
            "netsh",
            "interface",
            "ipv4",
            "show",
            "addresses",
            SINGBOX_TUN_ADAPTER_NAME,
        ],
        2,
    );
    code == 0 && output.contains(address)
}

fn probe_exit_ip(proxy: Option<&str>) -> Option<(String, String)> {
    let client = crate::net::client(4, proxy);
    let response = client
        .get("https://ipwho.is/")
        .header(reqwest::header::USER_AGENT, BROWSER_USER_AGENT)
        .send()
        .ok()?;
    let data: Value = response.json().ok()?;
    let ip = data
        .get("ip")
        .and_then(|value| value.as_str())
        .unwrap_or("?")
        .to_string();
    let country = data
        .get("country")
        .and_then(|value| value.as_str())
        .unwrap_or("?")
        .to_string();
    Some((ip, country))
}

/// Health probe used by the connected-session loop.
pub fn is_alive() -> bool {
    if crate::state::tun_mode() {
        for _ in 0..3 {
            if abort_requested() {
                return true;
            }
            let client = crate::net::client(10, None);
            let ok = client
                .get("http://www.gstatic.com/generate_204")
                .header(reqwest::header::USER_AGENT, BROWSER_USER_AGENT)
                .send()
                .map(|response| response.status().is_success())
                .unwrap_or(false);
            if ok {
                return true;
            }
            std::thread::sleep(Duration::from_millis(400));
        }
        return false;
    }
    let proxy = format!("http://127.0.0.1:{}", crate::net::active_http_port());
    for _ in 0..3 {
        if abort_requested() {
            return true;
        }
        if probe_best_of(Some(&proxy), 8.0).is_some() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    false
}

/// Clear the tracked xray handle (used after a session ends).
pub fn forget_xray() {
    let _ = set_current_xray(None);
}

/// Force stop of everything the connect path may have started.
pub fn stop_tunnel() {
    stop_singbox();
    if let Some(process) = crate::state::current_xray() {
        stop_xray(&process);
    }
    set_current_xray(None);
    set_tun_mode(false);
}

/// Startup sanity check: geometry of the sing-box binary is required for TUN.
pub fn singbox_available() -> bool {
    singbox().exists()
}

/// Used by the debug log when a tunnel dies unexpectedly.
pub fn log_xray_debug_tail() {
    debug("[xray] connection lost");
}
