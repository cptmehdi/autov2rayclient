//! Live traffic statistics read from the Xray stats API.

use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::config::{STATS_API_PORT, STATS_INTERVAL, STATS_QUERY_TIMEOUT};
use crate::state::{STATS_LAST, STATS_RATE, STATS_STOP, STOP};
use crate::sys::run_capture;

static STATS_THREAD: Mutex<Option<thread::JoinHandle<()>>> = Mutex::new(None);

fn query_xray_stats() -> (Option<u64>, Option<u64>) {
    let exe = crate::state::xray();
    if !exe.exists() {
        return (None, None);
    }
    let exe = exe.to_string_lossy().to_string();
    let server = format!("--server=127.0.0.1:{STATS_API_PORT}");
    let attempts: [&[&str]; 4] = [
        &["api", "statsquery", &server],
        &["api", "statsquery", &server, "-reset=false"],
        &["api", "stats", &server],
        &["api", "stats", &server, "-reset=false"],
    ];
    for args in attempts {
        let mut command = std::process::Command::new(&exe);
        command.args(args);
        let (_, output) = run_capture(&mut command, STATS_QUERY_TIMEOUT);
        let (up, down) = parse_stats_out(&output);
        if up.is_some() && down.is_some() {
            return (up, down);
        }
    }
    (None, None)
}

fn parse_stats_out(output: &str) -> (Option<u64>, Option<u64>) {
    if output.trim().is_empty() {
        return (None, None);
    }
    let Ok(data) = serde_json::from_str::<Value>(output) else {
        return (None, None);
    };
    let Some(Value::Array(stat)) = data.get("stat") else {
        return (None, None);
    };
    let mut up = None;
    let mut down = None;
    for entry in stat {
        let name = entry.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let value = match entry.get("value") {
            Some(Value::Number(number)) => number.as_u64(),
            Some(Value::String(text)) => text.parse::<u64>().ok(),
            _ => None,
        };
        let Some(value) = value else { continue };
        if name == "outbound>>>proxy>>>traffic>>>uplink" {
            up = Some(value);
        } else if name == "outbound>>>proxy>>>traffic>>>downlink" {
            down = Some(value);
        }
    }
    (up, down)
}

fn stats_worker() {
    let (up, down) = query_xray_stats();
    let (up, down) = if up.is_none() || down.is_none() {
        thread::sleep(Duration::from_millis(1500));
        query_xray_stats()
    } else {
        (up, down)
    };
    let (Some(up), Some(down)) = (up, down) else {
        return;
    };
    {
        let mut last = STATS_LAST.lock().unwrap();
        *last = (
            up,
            down,
            crate::state::unix_millis(),
        );
    }
    *STATS_RATE.lock().unwrap() = (0.0, 0.0);

    while !STATS_STOP.load(Ordering::SeqCst) && !STOP.load(Ordering::SeqCst) {
        let deadline = Instant::now() + Duration::from_secs(STATS_INTERVAL);
        while Instant::now() < deadline {
            if STATS_STOP.load(Ordering::SeqCst) || STOP.load(Ordering::SeqCst) {
                return;
            }
            thread::sleep(Duration::from_millis(200));
        }
        let (up, down) = query_xray_stats();
        let (Some(up), Some(down)) = (up, down) else {
            continue;
        };
        let now = crate::state::unix_millis();
        let (last_up, last_down, last_time) = {
            let last = STATS_LAST.lock().unwrap();
            *last
        };
        let dt = (now.saturating_sub(last_time)) as f64 / 1000.0;
        if dt <= 0.0 {
            continue;
        }
        let delta_up = up.saturating_sub(last_up) as f64;
        let delta_down = down.saturating_sub(last_down) as f64;
        *STATS_RATE.lock().unwrap() = (delta_up / dt, delta_down / dt);
        let mut last = STATS_LAST.lock().unwrap();
        *last = (up, down, now);
    }
}

pub fn start_stats_monitor() {
    stop_stats_monitor();
    STATS_STOP.store(false, Ordering::SeqCst);
    *STATS_RATE.lock().unwrap() = (0.0, 0.0);
    let handle = thread::Builder::new()
        .name("stats-monitor".to_string())
        .spawn(stats_worker)
        .ok();
    *STATS_THREAD.lock().unwrap() = handle;
}

pub fn stop_stats_monitor() {
    STATS_STOP.store(true, Ordering::SeqCst);
    let handle = STATS_THREAD.lock().unwrap().take();
    if let Some(handle) = handle {
        let _ = handle.join();
    }
}
