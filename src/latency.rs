//! TCPing, real-delay, packet-loss, YouTube and speed tests.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use serde_json::{json, Map, Value};

use crate::config::{
    BROWSER_TEST_TIMEOUT, BROWSER_USER_AGENT, LOSS_ATTEMPTS, SPEED_BYTES_1, SPEED_BYTES_P,
    SPEED_MIN_KBPS, SPEED_SAMPLES, SPEED_STREAMS, SPEED_TIMEOUT_1, SPEED_TIMEOUT_P, SPEED_URL_1,
    SPEED_URL_P, TCP_TIMEOUT, TCP_WORKERS, TEST_BASE_PORT, TEST_URLS, TIMEOUT, YOUTUBE_TEST_URLS,
    YOUTUBE_TIMEOUT,
};
use crate::connect::prepare_outbound;
use crate::engines::{run_xray, stop_xray};
use crate::log::debug;
use crate::model::Server;
use crate::net::{
    active_http_port, client, download_counted, download_rate_kbps, get_addr, tcping, wait_port,
};
use crate::say;
use crate::state::{abort_requested, tun_mode};
use crate::storage::{get_str, save_config_to_file};
use crate::sys::copy_to_clipboard;

/// Run *f* over *items* with a bounded number of threads, keeping order.
pub fn parallel_map<T, R, F>(items: &[T], workers: usize, f: F) -> Vec<R>
where
    T: Sync,
    R: Send,
    F: Fn(&T) -> R + Sync,
{
    let count = items.len();
    if count == 0 {
        return Vec::new();
    }
    let workers = workers.clamp(1, count);
    let results: Mutex<Vec<Option<R>>> = Mutex::new((0..count).map(|_| None).collect());
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, Ordering::SeqCst);
                if index >= count {
                    break;
                }
                let value = f(&items[index]);
                results.lock().unwrap()[index] = Some(value);
            });
        }
    });
    results
        .into_inner()
        .unwrap()
        .into_iter()
        .flatten()
        .collect()
}

/// TCP handshake time for the given servers: `(ms, index)` sorted fastest first.
pub fn tcping_all(servers: &[Server]) -> Vec<(f64, usize)> {
    let probes: Vec<Option<f64>> = parallel_map(servers, TCP_WORKERS, |server| {
        if abort_requested() {
            return None;
        }
        let Ok((host, port)) = get_addr(&server.1) else {
            return None;
        };
        tcping(&host, port, (TCP_TIMEOUT * 1000.0) as u64)
    });
    let mut results: Vec<(f64, usize)> = probes
        .into_iter()
        .enumerate()
        .filter_map(|(index, probe)| probe.map(|ms| (ms, index)))
        .collect();
    results.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    results
}

/// One xray instance per batch of configs, each on its own SOCKS port.
pub fn build_batch_cfg(servers: &[Server], port_base: u16) -> Value {
    let mut inbounds = Vec::new();
    let mut outbounds = Vec::new();
    let mut rules = Vec::new();
    for (index, (_, outbound, _)) in servers.iter().enumerate() {
        inbounds.push(json!({
            "tag": format!("in{index}"),
            "listen": "127.0.0.1",
            "port": port_base as u64 + index as u64,
            "protocol": "socks",
            "settings": {"udp": false},
        }));
        let mut tagged = match outbound.clone() {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        tagged.insert("tag".to_string(), json!(format!("out{index}")));
        outbounds.push(Value::Object(tagged));
        rules.push(json!({
            "type": "field",
            "inboundTag": [format!("in{index}")],
            "outboundTag": format!("out{index}"),
        }));
    }
    json!({
        "log": {"loglevel": "none"},
        "inbounds": inbounds,
        "outbounds": outbounds,
        "routing": {"rules": rules},
    })
}

fn probe_once(proxy: &str, url: &str, timeout_secs: f64) -> Option<f64> {
    if abort_requested() {
        return None;
    }
    let timeout = timeout_secs.max(0.3);
    let started = Instant::now();
    let response = client(f64::ceil(timeout) as u64 + 1, Some(proxy))
        .get(url)
        .timeout(std::time::Duration::from_secs_f64(timeout))
        .send();
    if abort_requested() {
        return None;
    }
    match response {
        Ok(response) => {
            let elapsed = started.elapsed().as_secs_f64() * 1000.0;
            if response.status().is_success() {
                Some(elapsed)
            } else {
                debug(&format!(
                    "[probe] {url} returned HTTP {}",
                    response.status()
                ));
                None
            }
        }
        Err(err) => {
            debug(&format!("[probe] {url} failed: {err}"));
            None
        }
    }
}

fn probe_direct(url: &str, timeout_secs: f64) -> Option<f64> {
    let started = Instant::now();
    let response = client(f64::ceil(timeout_secs) as u64 + 1, None)
        .get(url)
        .timeout(std::time::Duration::from_secs_f64(timeout_secs.max(0.3)))
        .send()
        .ok()?;
    if response.status().is_success() {
        Some(started.elapsed().as_secs_f64() * 1000.0)
    } else {
        None
    }
}

/// First responsive test URL for this proxy (`None` = direct connection).
pub fn probe_best_of(proxy: Option<&str>, timeout_secs: f64) -> Option<f64> {
    for url in TEST_URLS {
        if abort_requested() {
            return None;
        }
        let result = match proxy {
            Some(proxy) => probe_once(proxy, url, timeout_secs),
            None => probe_direct(url, timeout_secs),
        };
        if result.is_some() {
            return result;
        }
    }
    None
}

/// Poll one URL through *proxy* until a request gets through or the budget
/// runs out. `probe_best_of` costs three timeouts per round (it walks every
/// test URL), which makes a readiness check take far longer than the wait it
/// is supposed to watch; this spends one timeout per round and repeats.
pub fn wait_through(proxy: &str, round_timeout: f64, budget_secs: f64) -> bool {
    let deadline = Instant::now() + std::time::Duration::from_secs_f64(budget_secs);
    while Instant::now() < deadline {
        if abort_requested() {
            return false;
        }
        if probe_once(proxy, TEST_URLS[0], round_timeout).is_some() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(400));
    }
    false
}

pub fn youtube_probe_with_latency(proxy: &str) -> (bool, Option<f64>) {
    for (url, expected) in YOUTUBE_TEST_URLS {
        if abort_requested() {
            return (false, None);
        }
        let started = Instant::now();
        let response = client(YOUTUBE_TIMEOUT + 2, Some(proxy))
            .get(url)
            .header(reqwest::header::USER_AGENT, BROWSER_USER_AGENT)
            .timeout(std::time::Duration::from_secs(YOUTUBE_TIMEOUT))
            .send();
        let Ok(response) = response else { continue };
        let elapsed = started.elapsed().as_secs_f64() * 1000.0;
        if abort_requested() {
            return (false, None);
        }
        let status = response.status().as_u16();
        if status != expected && !(expected == 200 && response.status().is_success()) {
            continue;
        }
        return (true, Some(elapsed));
    }
    (false, None)
}

fn prepared(server: &Server) -> Server {
    let outbound = prepare_outbound(&server.1, true).unwrap_or_else(|_| {
        let mut map = match server.1.clone() {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        map.insert("tag".to_string(), json!("proxy"));
        Value::Object(map)
    });
    (server.0.clone(), outbound, server.2.clone())
}

/// A free loopback port for a throwaway test proxy.
pub fn pick_test_port(base: u16) -> u16 {
    for port in base..base.saturating_add(50) {
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
    base
}

/// Packet-loss (and optionally YouTube) probe over a hidden xray instance.
pub fn manual_test_single(
    server: &Server,
    include_youtube: bool,
    timeout: Option<f64>,
    probes: Option<usize>,
) -> Value {
    if abort_requested() {
        return json!({"error": "aborted"});
    }
    let timeout = timeout.unwrap_or(TIMEOUT as f64);
    let attempts = probes.unwrap_or(LOSS_ATTEMPTS).max(1);
    let prepared = prepared(server);
    let port = pick_test_port(TEST_BASE_PORT);
    let cfg = build_batch_cfg(std::slice::from_ref(&prepared), port);
    let Some(process) = run_xray(&cfg, "manual_test_single.json", false, false) else {
        return json!({"error": "xray failed to start"});
    };
    let proxy = format!("socks5h://127.0.0.1:{port}");
    let alive = || process.is_alive();
    if !wait_port(port, Some(&alive), 12) {
        stop_xray(&process);
        return json!({"error": "xray failed to start"});
    }

    let indices: Vec<usize> = (0..attempts).collect();
    let results: Vec<Option<f64>> = parallel_map(&indices, 4, |_| {
        if abort_requested() {
            return None;
        }
        probe_best_of(Some(&proxy), timeout)
    });
    stop_xray(&process);
    if abort_requested() {
        return json!({"error": "aborted"});
    }
    let rtts: Vec<f64> = results.into_iter().flatten().collect();
    let loss_pct = (attempts - rtts.len()) as f64 / attempts as f64 * 100.0;
    let mut out = Map::new();
    out.insert("loss_pct".into(), json!(loss_pct));
    out.insert(
        "latency_ms".into(),
        if rtts.is_empty() {
            Value::Null
        } else {
            json!(rtts.iter().sum::<f64>() / rtts.len() as f64)
        },
    );
    out.insert(
        "min_ms".into(),
        if rtts.is_empty() {
            Value::Null
        } else {
            json!(rtts.iter().cloned().fold(f64::INFINITY, f64::min))
        },
    );
    out.insert(
        "max_ms".into(),
        if rtts.is_empty() {
            Value::Null
        } else {
            json!(rtts.iter().cloned().fold(f64::NEG_INFINITY, f64::max))
        },
    );
    if include_youtube {
        let (ok, ms) = youtube_probe_with_latency(&proxy);
        out.insert("youtube_ok".into(), json!(ok));
        out.insert("youtube_ms".into(), json!(ms));
    }
    Value::Object(out)
}

pub fn youtube_test_single(server: &Server) -> Value {
    if abort_requested() {
        return json!({"error": "aborted"});
    }
    let prepared = prepared(server);
    let port = pick_test_port(TEST_BASE_PORT);
    let cfg = build_batch_cfg(std::slice::from_ref(&prepared), port);
    let Some(process) = run_xray(&cfg, "manual_youtube_single.json", false, false) else {
        return json!({"error": "xray failed to start"});
    };
    let proxy = format!("socks5h://127.0.0.1:{port}");
    let alive = || process.is_alive();
    if !wait_port(port, Some(&alive), 12) {
        stop_xray(&process);
        return json!({"error": "xray failed to start"});
    }
    let (ok, ms) = youtube_probe_with_latency(&proxy);
    stop_xray(&process);
    json!({"youtube_ok": ok, "youtube_ms": ms})
}

/// Real-delay probe for one config (milliseconds, `None` = failed).
pub fn realdelay_single(server: &Server, timeout: Option<f64>) -> Option<f64> {
    if abort_requested() {
        return None;
    }
    let timeout = timeout.unwrap_or_else(|| {
        let raw = get_str("realdelay_timeout");
        match raw.trim().parse::<f64>() {
            Ok(value) => {
                let seconds = if value > 60.0 {
                    value / 1000.0
                } else if value <= 10.0 {
                    value
                } else {
                    value / 1000.0
                };
                seconds.clamp(1.0, 30.0)
            }
            Err(_) => BROWSER_TEST_TIMEOUT as f64,
        }
    });
    let prepared = prepared(server);
    let port = pick_test_port(TEST_BASE_PORT);
    let cfg = build_batch_cfg(std::slice::from_ref(&prepared), port);
    let Some(process) = run_xray(&cfg, "realdelay_single.json", false, false) else {
        return None;
    };
    let proxy = format!("socks5h://127.0.0.1:{port}");
    let alive = || process.is_alive();
    if !wait_port(port, Some(&alive), 12) {
        stop_xray(&process);
        return None;
    }
    let result = probe_best_of(Some(&proxy), timeout);
    stop_xray(&process);
    result
}

fn speed_proxy() -> Option<String> {
    if tun_mode() {
        None
    } else {
        Some(format!("http://127.0.0.1:{}", active_http_port()))
    }
}

fn parallel_kbps(proxy: Option<&str>, streams: usize) -> Option<f64> {
    let started = Instant::now();
    let jobs: Vec<usize> = (0..streams).collect();
    let results: Vec<Option<usize>> = parallel_map(&jobs, streams, |_| {
        download_counted(proxy, SPEED_URL_P, SPEED_BYTES_P, SPEED_TIMEOUT_P)
    });
    let elapsed = started.elapsed().as_secs_f64();
    let total: usize = results.into_iter().flatten().sum();
    if elapsed <= 0.0 || total == 0 {
        return None;
    }
    Some(total as f64 / 1024.0 / elapsed)
}

/// `(single stream, parallel streams)` in KB/s.
pub fn speed_probe(proxy: Option<&str>) -> (Option<f64>, Option<f64>) {
    let mut best_single = 0.0f64;
    for _ in 0..SPEED_SAMPLES {
        if abort_requested() {
            return (None, None);
        }
        if let Some(kbps) = download_rate_kbps(proxy, SPEED_URL_1, SPEED_BYTES_1, SPEED_TIMEOUT_1) {
            if kbps > best_single {
                best_single = kbps;
            }
        }
    }
    if best_single < SPEED_MIN_KBPS {
        return (if best_single > 0.0 { Some(best_single) } else { None }, None);
    }
    let parallel = parallel_kbps(proxy, SPEED_STREAMS);
    match parallel {
        Some(value) if value >= SPEED_MIN_KBPS => (Some(best_single), Some(value)),
        other => (Some(best_single), other),
    }
}

pub fn test_current_speed() -> (Option<f64>, Option<f64>) {
    let proxy = speed_proxy();
    let total_kb = (SPEED_BYTES_1 * SPEED_SAMPLES + SPEED_BYTES_P * SPEED_STREAMS) / 1024;
    say!("Speed test (~{total_kb} KB download)...");
    let (single, parallel) = speed_probe(proxy.as_deref());
    match single {
        Some(value) => say!("  single-stream:   {value:7.0} KB/s"),
        None => say!("  single-stream FAILED"),
    }
    match parallel {
        Some(value) => say!("  parallel-stream: {value:7.0} KB/s"),
        None => say!("  parallel-stream: FAILED"),
    }
    (single, parallel)
}

pub fn test_current_realdelay() -> Option<f64> {
    let proxy = speed_proxy();
    say!("Real-delay test...");
    let ms = probe_best_of(proxy.as_deref(), BROWSER_TEST_TIMEOUT as f64);
    match ms {
        Some(value) => {
            say!("  real delay: {value:.0} ms");
            Some(value)
        }
        None => {
            say!("  FAILED");
            None
        }
    }
}

pub fn test_youtube() -> (bool, Option<f64>) {
    let proxy = speed_proxy();
    say!("YouTube test...");
    for (url, expected) in YOUTUBE_TEST_URLS {
        if abort_requested() {
            return (false, None);
        }
        let started = Instant::now();
        let mut request = client(YOUTUBE_TIMEOUT + 2, proxy.as_deref())
            .get(url)
            .header(reqwest::header::USER_AGENT, BROWSER_USER_AGENT)
            .timeout(std::time::Duration::from_secs(YOUTUBE_TIMEOUT));
        let Ok(response) = request.send() else {
            continue;
        };
        let elapsed = started.elapsed().as_secs_f64() * 1000.0;
        if response.status().as_u16() == expected || (expected == 200 && response.status().is_success())
        {
            say!("  OK: {elapsed:.0} ms");
            return (true, Some(elapsed));
        }
    }
    say!("  FAILED");
    (false, None)
}

pub fn copy_current_server(last_good: Option<&Server>) -> bool {
    let Some(server) = last_good else {
        return false;
    };
    if server.2.is_empty() {
        return false;
    }
    if copy_to_clipboard(&server.2) {
        say!("Copied: {}", server.0);
        return true;
    }
    false
}

pub fn save_current_server(last_good: Option<&Server>) -> bool {
    let Some(server) = last_good else {
        return false;
    };
    if server.2.is_empty() {
        return false;
    }
    let (ok, message) = save_config_to_file(&server.2);
    if ok {
        say!("Saved: {}", server.0);
        return true;
    }
    say!("  {message}");
    false
}
