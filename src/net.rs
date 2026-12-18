//! HTTP/IP helpers: public IP lookup, subscription fetching, ports, addresses,
//! sockopt presets.

use std::io::Read;
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::config::{
    BROWSER_USER_AGENT, FRAGMENT_ENABLED, FRAGMENT_INTERVAL, FRAGMENT_LENGTH, FRAGMENT_PACKETS,
    IP_INFO_APIS, IP_INFO_TIMEOUT, SINGBOX_TUN_ADAPTER_NAME, SOCKS_PORT, TCP_KEEPALIVE_IDLE,
    TCP_KEEPALIVE_INTERVAL, TCP_USER_TIMEOUT,
};
use crate::log::debug;
use crate::say;
use crate::state::{
    abort_requested, sub_cache, tun_mode, ACTIVE_HTTP_PORT, CURRENT_HTTP_PORT_DEFAULT,
};
use crate::storage::{load_sub_urls, settings_snapshot};
use crate::sys::b64decode;

/// Build an HTTP client for *proxy* (`socks5h://…` / `http://…`) or direct.
pub fn client(timeout_secs: u64, proxy: Option<&str>) -> reqwest::blocking::Client {
    let mut builder = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(timeout_secs.max(1)))
        .danger_accept_invalid_certs(true)
        .redirect(reqwest::redirect::Policy::limited(10))
        .user_agent(BROWSER_USER_AGENT);
    match proxy {
        Some(url) if !url.is_empty() => {
            if let Ok(parsed) = reqwest::Proxy::all(url) {
                builder = builder.proxy(parsed);
            }
        }
        _ => {
            builder = builder.no_proxy();
        }
    }
    match builder.build() {
        Ok(client) => client,
        Err(err) => {
            debug(&format!("[http] client build failed: {err}"));
            reqwest::blocking::Client::new()
        }
    }
}

/// Shared client for plain, proxied-by-argument and direct requests.
pub fn request_text(url: &str, timeout_secs: u64, proxy: Option<&str>) -> Option<String> {
    let response = client(timeout_secs, proxy).get(url).send().ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.text().ok()
}

fn dig(value: &Value, key: &str) -> Option<Value> {
    if key.is_empty() {
        return None;
    }
    let mut current = value;
    for part in key.split('.') {
        current = current.get(part)?;
        if current.is_null() {
            return None;
        }
    }
    Some(current.clone())
}

fn as_text(value: Option<Value>) -> Option<String> {
    match value {
        Some(Value::String(text)) => {
            let trimmed = text.trim().to_string();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        }
        Some(Value::Number(number)) => Some(number.to_string()),
        _ => None,
    }
}

#[derive(Clone, Debug, Default)]
pub struct IpInfo {
    pub ip: String,
    pub country: Option<String>,
    pub country_code: Option<String>,
    pub city: Option<String>,
    pub isp: Option<String>,
}

fn query_one(
    url: &str,
    ip_key: &str,
    country_key: Option<&str>,
    city_key: Option<&str>,
    isp_key: Option<&str>,
    country_code_key: Option<&str>,
    proxy: Option<String>,
) -> Option<IpInfo> {
    let response = client(IP_INFO_TIMEOUT, proxy.as_deref())
        .get(url)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .ok()?;
    if !response.status().is_success() {
        debug(&format!(
            "[ip] provider {url} failed: HTTP {}",
            response.status()
        ));
        return None;
    }
    let data: Value = response.json().ok()?;
    let ip = as_text(dig(&data, ip_key))?;
    let mut country = country_key.and_then(|key| as_text(dig(&data, key)));
    let mut country_code =
        country_code_key.and_then(|key| as_text(dig(&data, key)));
    if country_code.is_none() {
        if let Some(ref text) = country {
            if text.trim().len() == 2 {
                country_code = Some(text.trim().to_uppercase());
                country = None;
            }
        }
    }
    Some(IpInfo {
        ip,
        country,
        country_code: country_code.map(|code| code.trim().to_uppercase()),
        city: city_key.and_then(|key| as_text(dig(&data, key))),
        isp: isp_key.and_then(|key| as_text(dig(&data, key))),
    })
}

/// Query every provider in parallel and return the first useful answer.
pub fn query_ip_info(proxy: Option<String>) -> Option<IpInfo> {
    let (tx, rx) = mpsc::channel::<Option<IpInfo>>();
    let mut handles = Vec::new();
    for (url, ip_key, country_key, city_key, isp_key, code_key) in IP_INFO_APIS.iter() {
        let tx = tx.clone();
        let proxy = proxy.clone();
        let url = *url;
        let ip_key = *ip_key;
        handles.push(thread::spawn(move || {
            let info = query_one(
                url, ip_key, *country_key, *city_key, *isp_key, *code_key, proxy,
            );
            let _ = tx.send(info);
        }));
    }
    drop(tx);

    let deadline = Instant::now() + Duration::from_secs(IP_INFO_TIMEOUT) + Duration::from_millis(1250);
    let mut best_location: Option<IpInfo> = None;
    let mut best_ip_only: Option<IpInfo> = None;
    let mut pending = handles.len();
    while pending > 0 && Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(remaining.min(Duration::from_millis(250))) {
            Ok(Some(info)) => {
                pending -= 1;
                if info.country.is_some() {
                    return Some(info);
                }
                if (info.city.is_some() || info.isp.is_some() || info.country_code.is_some())
                    && best_location.is_none()
                {
                    best_location = Some(info.clone());
                }
                if best_ip_only.is_none() {
                    best_ip_only = Some(info);
                }
            }
            Ok(None) => pending -= 1,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    best_location.or(best_ip_only)
}

pub fn fmt_ip_info(info: &IpInfo) -> String {
    let mut parts = vec![info.ip.clone()];
    for value in [&info.country, &info.city, &info.isp].into_iter().flatten() {
        parts.push(value.clone());
    }
    parts.join("  |  ")
}

/// Exit-IP report for the connected screen.
pub fn show_connected_ip() -> Option<IpInfo> {
    let info = if tun_mode() {
        let direct = query_ip_info(None);
        match direct {
            Some(info) => Some(info),
            None => {
                let proxy = format!("socks5h://127.0.0.1:{SOCKS_PORT}");
                let info = query_ip_info(Some(proxy));
                if info.is_some() {
                    say!(
                        "  (direct lookup failed; used SOCKS fallback — \
                         TUN may not be routing system traffic correctly)"
                    );
                }
                info
            }
        }
    } else {
        let proxy = format!("http://127.0.0.1:{}", active_http_port());
        query_ip_info(Some(proxy))
    };
    match info {
        Some(info) => {
            say!("  Connected via: {}", fmt_ip_info(&info));
            Some(info)
        }
        None => {
            say!("  Could not determine exit IP.");
            None
        }
    }
}

pub fn active_http_port() -> u16 {
    ACTIVE_HTTP_PORT.load(std::sync::atomic::Ordering::SeqCst)
}

pub fn reset_active_http_port() {
    ACTIVE_HTTP_PORT.store(CURRENT_HTTP_PORT_DEFAULT, std::sync::atomic::Ordering::SeqCst);
}

pub fn set_active_http_port(port: u16) {
    ACTIVE_HTTP_PORT.store(port, std::sync::atomic::Ordering::SeqCst);
}

pub fn show_config_details(outbound: &Value, name: Option<&str>, tun: bool) {
    let protocol = outbound
        .get("protocol")
        .and_then(|v| v.as_str())
        .unwrap_or("?");
    let settings = outbound.get("settings").cloned().unwrap_or(Value::Null);
    let mut server: Option<(String, u16)> = None;
    if let Some(vnext) = settings.get("vnext").and_then(|v| v.as_array()) {
        if let Some(first) = vnext.first() {
            server = Some((
                first
                    .get("address")
                    .and_then(|v| v.as_str())
                    .unwrap_or("?")
                    .to_string(),
                first.get("port").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
            ));
        }
    } else if let Some(servers) = settings.get("servers").and_then(|v| v.as_array()) {
        if let Some(first) = servers.first() {
            server = Some((
                first
                    .get("address")
                    .and_then(|v| v.as_str())
                    .unwrap_or("?")
                    .to_string(),
                first.get("port").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
            ));
        }
    }
    let line = "-".repeat(62);
    say!();
    say!("{line}");
    say!("  Config details");
    say!("{line}");
    if let Some(name) = name {
        say!("  name     : {name}");
    }
    say!("  protocol : {protocol}");
    if let Some((address, port)) = server {
        say!("  address  : {address}:{port}");
    }
    let stream = outbound.get("streamSettings").cloned().unwrap_or(Value::Null);
    say!(
        "  network  : {}    security: {}",
        stream.get("network").and_then(|v| v.as_str()).unwrap_or("tcp"),
        stream.get("security").and_then(|v| v.as_str()).unwrap_or("none")
    );
    say!(
        "  mux      : {}",
        if outbound.get("mux").is_some() { "on" } else { "off" }
    );
    if tun {
        say!("  tunnel   : sing-box TUN ({SINGBOX_TUN_ADAPTER_NAME})  — all system traffic");
    }
    say!("{line}");
    say!();
}

fn fetch_one(url: &str) -> Vec<String> {
    let Some(text) = request_text(url, 15, None) else {
        return Vec::new();
    };
    let mut raw = text.trim().to_string();
    if !raw.chars().take(20).collect::<String>().contains("://") {
        if let Ok(decoded) = b64decode(&raw) {
            raw = decoded;
        }
    }
    raw.lines()
        .map(|line| line.trim().to_string())
        .filter(|line| line.contains("://"))
        .collect()
}

/// Download every active subscription and merge the links.
pub fn fetch_links() -> Vec<String> {
    say!("Fetching subscriptions...");
    let mut all_links: Vec<String> = Vec::new();
    let mut any_success = false;
    let mut sub_urls = load_sub_urls();

    let active: Vec<String> = settings_snapshot()
        .get("subscription_list")
        .and_then(|value| value.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|item| item.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    if !active.is_empty() {
        sub_urls.retain(|url| active.contains(url));
    }

    for url in &sub_urls {
        if abort_requested() {
            break;
        }
        let links = fetch_one(url);
        if !links.is_empty() {
            any_success = true;
        }
        for link in links {
            if !all_links.contains(&link) {
                all_links.push(link);
            }
        }
    }

    if !any_success && sub_cache().exists() {
        if let Ok(mut raw) = std::fs::read_to_string(sub_cache()) {
            if !raw.chars().take(20).collect::<String>().contains("://") {
                if let Ok(decoded) = b64decode(&raw) {
                    raw = decoded;
                }
            }
            for link in raw
                .lines()
                .map(|line| line.trim().to_string())
                .filter(|line| line.contains("://"))
            {
                if !all_links.contains(&link) {
                    all_links.push(link);
                }
            }
            say!("  offline -> {} from cache", all_links.len());
        }
    }

    if any_success && !all_links.is_empty() {
        let _ = std::fs::write(sub_cache(), all_links.join("\n"));
    }
    say!("  {} unique links", all_links.len());
    all_links
}

pub fn port_in_use(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok()
}

/// Wait until something listens on `port`, giving up when *alive* says the
/// process behind it has exited.
pub fn wait_port(port: u16, alive: Option<&dyn Fn() -> bool>, timeout_secs: u64) -> bool {
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    while Instant::now() < deadline {
        if abort_requested() {
            return false;
        }
        if let Some(alive) = alive {
            if !alive() {
                return false;
            }
        }
        if TcpStream::connect_timeout(&addr, Duration::from_millis(500)).is_ok() {
            return true;
        }
        thread::sleep(Duration::from_millis(200));
    }
    false
}

/// Resolve `host:port` for an outbound (vnext / servers / WireGuard peer).
pub fn get_addr(outbound: &Value) -> Result<(String, u16), ()> {
    let settings = outbound.get("settings").ok_or(())?;
    if let Some(vnext) = settings.get("vnext").and_then(|v| v.as_array()) {
        if let Some(first) = vnext.first() {
            return Ok((
                first
                    .get("address")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
                first.get("port").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
            ));
        }
    }
    if let Some(servers) = settings.get("servers").and_then(|v| v.as_array()) {
        if let Some(first) = servers.first() {
            return Ok((
                first
                    .get("address")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
                first.get("port").and_then(|v| v.as_u64()).unwrap_or(0) as u16,
            ));
        }
    }
    if let Some(peers) = settings.get("peers").and_then(|v| v.as_array()) {
        if let Some(endpoint) = peers
            .first()
            .and_then(|peer| peer.get("endpoint"))
            .and_then(|value| value.as_str())
        {
            let (host, port_text) = if let Some(rest) = endpoint.strip_prefix('[') {
                match rest.split_once(']') {
                    Some((host, rest)) => (host.to_string(), rest.trim_start_matches(':').to_string()),
                    None => (String::new(), String::new()),
                }
            } else {
                match endpoint.rsplit_once(':') {
                    Some((host, port)) => (host.to_string(), port.to_string()),
                    None => (String::new(), String::new()),
                }
            };
            if !host.is_empty() {
                if let Ok(port) = port_text.parse::<u16>() {
                    return Ok((host, port));
                }
            }
        }
    }
    Err(())
}

pub fn outbound_has_tls(outbound: &Value) -> bool {
    match outbound.get("streamSettings") {
        Some(stream) if stream.is_object() => matches!(
            stream
                .get("security")
                .and_then(|v| v.as_str())
                .unwrap_or("none")
                .to_lowercase()
                .as_str(),
            "tls" | "reality"
        ),
        _ => false,
    }
}

pub fn sockopt_base() -> Value {
    json!({
        "tcpKeepAliveIdle": TCP_KEEPALIVE_IDLE,
        "tcpKeepAliveInterval": TCP_KEEPALIVE_INTERVAL,
        "tcpUserTimeout": TCP_USER_TIMEOUT,
    })
}

pub fn sockopt_iran() -> Value {
    let mut opt = sockopt_base();
    if FRAGMENT_ENABLED {
        if let Value::Object(ref mut map) = opt {
            map.insert(
                "fragment".to_string(),
                json!({
                    "packets": FRAGMENT_PACKETS,
                    "length": FRAGMENT_LENGTH,
                    "interval": FRAGMENT_INTERVAL,
                }),
            );
        }
    }
    opt
}

/// Raw TCP connect timing in milliseconds.
pub fn tcping(host: &str, port: u16, timeout_ms: u64) -> Option<f64> {
    let start = Instant::now();
    let addrs: Vec<SocketAddr> = (host, port).to_socket_addrs().ok()?.collect();
    for addr in addrs {
        if TcpStream::connect_timeout(&addr, Duration::from_millis(timeout_ms)).is_ok() {
            return Some(start.elapsed().as_secs_f64() * 1000.0);
        }
    }
    None
}

/// Read up to `want_bytes` from `url`, returning how many bytes arrived.
pub fn download_counted(
    proxy: Option<&str>,
    url: &str,
    want_bytes: usize,
    timeout_secs: u64,
) -> Option<usize> {
    let mut response = client(timeout_secs, proxy).get(url).send().ok()?;
    if !response.status().is_success() {
        return None;
    }
    let mut total = 0usize;
    let mut chunk = vec![0u8; 16384];
    loop {
        if abort_requested() {
            return None;
        }
        match response.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                total += read;
                if total >= want_bytes {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    if (total as f64) < want_bytes as f64 * 0.5 {
        return None;
    }
    Some(total)
}

/// Download up to `want_bytes` from `url` and report the achieved rate.
pub fn download_rate_kbps(
    proxy: Option<&str>,
    url: &str,
    want_bytes: usize,
    timeout_secs: u64,
) -> Option<f64> {
    let start = Instant::now();
    let total = download_counted(proxy, url, want_bytes, timeout_secs)?;
    let elapsed = start.elapsed().as_secs_f64();
    if elapsed <= 0.0 {
        return None;
    }
    Some(total as f64 / 1024.0 / elapsed)
}

