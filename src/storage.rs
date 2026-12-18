//! JSON/text persistence: subscriptions, scan pool, settings and saved configs.

use std::fs;
use std::sync::Mutex;

use serde_json::{json, Map, Value};

use crate::log::debug;
use crate::model::ConfigEntry;
use crate::state::{saved_file, saved_tests_file, scan_pool_file, settings_file, subs_file};

pub static SETTINGS: std::sync::LazyLock<Mutex<Map<String, Value>>> =
    std::sync::LazyLock::new(|| Mutex::new(Map::new()));

pub fn default_settings() -> Map<String, Value> {
    match json!({
        "run_tcping": true,
        "run_realdelay": true,
        "run_youtube": false,
        "run_loss": false,
        "realdelay_passes": "1",
        "loss_probes": "30",
        "auto_remove_after_tcping": false,
        "auto_remove_after_realdelay": false,
        "psiphon_mode": "proxy",
        "psiphon_upstream_proxy": "",
        // Games ignore the Windows system proxy, so Aether defaults to the TUN.
        "aether_mode": "tunnel",
        "local_dns": "Automatic",
        "max_servers_enabled": false,
        "max_servers_to_scan": "",
        "theme_name": "sepia",
        "dark_mode": false,
        "follow_system_theme": true,
        "sort_column": "idx",
        "sort_reverse": false,
        "filter_tcp_enabled": false,
        "filter_tcp_value": "",
        "filter_real_enabled": false,
        "filter_real_value": "",
        "filter_loss_enabled": false,
        "filter_loss_value": "",
        "column_widths": {
            "idx": 38, "tcp": 70, "real": 82,
            "loss": 58, "youtube": 76, "name": 640,
        },
        "realdelay_timeout": "3",
        "subscription_list": [],
    }) {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

// -- settings -----------------------------------------------------------

pub fn load_settings() -> Map<String, Value> {
    let mut data = default_settings();
    if settings_file().exists() {
        match fs::read_to_string(settings_file())
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        {
            Some(Value::Object(loaded)) => {
                let keys: Vec<String> = data.keys().cloned().collect();
                for key in keys {
                    if let Some(value) = loaded.get(&key) {
                        data.insert(key, value.clone());
                    }
                }
            }
            Some(_) => {}
            None => debug("[settings] read failed"),
        }
    }
    *SETTINGS.lock().unwrap() = data.clone();
    data
}

pub fn save_settings(data: Map<String, Value>) -> (bool, String) {
    match serde_json::to_string_pretty(&Value::Object(data.clone())) {
        Ok(text) => {
            if let Err(err) = fs::write(settings_file(), text) {
                return (false, format!("save failed: {err}"));
            }
            *SETTINGS.lock().unwrap() = data;
            (true, "settings saved".to_string())
        }
        Err(err) => (false, format!("save failed: {err}")),
    }
}

/// Persist whatever the global settings map currently holds.
pub fn persist_settings() -> (bool, String) {
    let snapshot = SETTINGS.lock().unwrap().clone();
    save_settings(snapshot)
}

pub fn settings_snapshot() -> Map<String, Value> {
    SETTINGS.lock().unwrap().clone()
}

pub fn get_setting(key: &str) -> Option<Value> {
    SETTINGS.lock().unwrap().get(key).cloned()
}

pub fn set_setting(key: &str, value: Value) {
    SETTINGS.lock().unwrap().insert(key.to_string(), value);
}

pub fn get_bool(key: &str) -> bool {
    SETTINGS
        .lock()
        .unwrap()
        .get(key)
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

pub fn get_str(key: &str) -> String {
    match SETTINGS.lock().unwrap().get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(other) => other
            .as_str()
            .map(|s| s.to_string())
            .unwrap_or_else(|| other.to_string().trim_matches('"').to_string()),
        None => String::new(),
    }
}

fn is_positive_int_str(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    text.parse::<u64>().map(|value| value > 0).unwrap_or(false)
}

pub fn get_max_servers_to_scan() -> Option<usize> {
    if !get_bool("max_servers_enabled") {
        return None;
    }
    let raw = get_str("max_servers_to_scan");
    if !is_positive_int_str(&raw) {
        return None;
    }
    raw.trim().parse::<usize>().ok()
}

// -- subscriptions ------------------------------------------------------

pub fn load_sub_urls() -> Vec<String> {
    if !subs_file().exists() {
        let _ = fs::write(subs_file(), "");
        return Vec::new();
    }
    match fs::read_to_string(subs_file()) {
        Ok(text) => text
            .lines()
            .map(|line| line.trim())
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(|line| line.to_string())
            .collect(),
        Err(err) => {
            debug(&format!("[subs] read failed: {err}"));
            Vec::new()
        }
    }
}

pub fn save_sub_urls(urls: &[String]) -> (bool, String) {
    let mut text = String::new();
    for url in urls {
        text.push_str(url.trim_end());
        text.push('\n');
    }
    match fs::write(subs_file(), text) {
        Ok(()) => (
            true,
            format!(
                "saved {} link(s) to {}",
                urls.len(),
                subs_file()
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default()
            ),
        ),
        Err(err) => (false, format!("save failed: {err}")),
    }
}

// -- scan pool ----------------------------------------------------------

pub fn load_scan_pool() -> Vec<ConfigEntry> {
    if !scan_pool_file().exists() {
        return Vec::new();
    }
    match fs::read_to_string(scan_pool_file())
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
    {
        Some(Value::Array(list)) => list
            .iter()
            .filter_map(ConfigEntry::from_pool_json)
            .collect(),
        Some(_) => Vec::new(),
        None => {
            debug("[pool] read failed");
            Vec::new()
        }
    }
}

pub fn save_scan_pool(entries: &[ConfigEntry]) -> bool {
    let data = Value::Array(entries.iter().map(|entry| entry.pool_json()).collect());
    match serde_json::to_string_pretty(&data) {
        Ok(text) => match fs::write(scan_pool_file(), text) {
            Ok(()) => true,
            Err(err) => {
                debug(&format!("[pool] save failed: {err}"));
                false
            }
        },
        Err(err) => {
            debug(&format!("[pool] save failed: {err}"));
            false
        }
    }
}

// -- saved configs ------------------------------------------------------

pub fn load_saved_configs() -> Vec<String> {
    if !saved_file().exists() {
        return Vec::new();
    }
    match fs::read_to_string(saved_file()) {
        Ok(text) => text
            .lines()
            .map(|line| line.trim())
            .filter(|line| !line.is_empty() && line.contains("://"))
            .map(|line| line.to_string())
            .collect(),
        Err(_) => Vec::new(),
    }
}

pub fn save_config_to_file(link: &str) -> (bool, String) {
    if link.is_empty() || !link.contains("://") {
        return (false, "no link to save".to_string());
    }
    if load_saved_configs().iter().any(|item| item == link) {
        return (false, "already saved".to_string());
    }
    use std::io::Write;
    match fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(saved_file())
    {
        Ok(mut handle) => {
            let _ = writeln!(handle, "{}", link.trim_end());
            (
                true,
                format!(
                    "saved to {}",
                    saved_file()
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default()
                ),
            )
        }
        Err(err) => (false, format!("save failed: {err}")),
    }
}

/// Append links that are not saved yet. Returns `(added, skipped)`.
pub fn save_alive_links(links: &[String]) -> (usize, usize) {
    if links.is_empty() {
        return (0, 0);
    }
    let mut existing: Vec<String> = load_saved_configs();
    let mut added = 0;
    let mut skipped = 0;
    use std::io::Write;
    let mut handle = match fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(saved_file())
    {
        Ok(handle) => handle,
        Err(err) => {
            crate::say!("  failed to append to saved_configs.txt: {err}");
            return (0, 0);
        }
    };
    for link in links {
        if link.is_empty() || !link.contains("://") || existing.iter().any(|e| e == link) {
            skipped += 1;
            continue;
        }
        let _ = writeln!(handle, "{}", link.trim_end());
        existing.push(link.clone());
        added += 1;
    }
    (added, skipped)
}

pub fn remove_links_from_saved(to_remove: &[String]) -> usize {
    if to_remove.is_empty() {
        return 0;
    }
    let current = load_saved_configs();
    let kept: Vec<String> = current
        .iter()
        .filter(|link| !to_remove.contains(link))
        .cloned()
        .collect();
    let removed = current.len() - kept.len();
    let mut text = String::new();
    for link in &kept {
        text.push_str(link);
        text.push('\n');
    }
    if fs::write(saved_file(), text).is_err() {
        return 0;
    }
    removed
}

pub fn load_saved_tests() -> Map<String, Value> {
    if !saved_tests_file().exists() {
        return Map::new();
    }
    match fs::read_to_string(saved_tests_file())
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
    {
        Some(Value::Object(map)) => map,
        _ => {
            debug("[saved-tests] read failed");
            Map::new()
        }
    }
}

pub fn save_saved_tests(data: Map<String, Value>) -> bool {
    match serde_json::to_string_pretty(&Value::Object(data)) {
        Ok(text) => match fs::write(saved_tests_file(), text) {
            Ok(()) => true,
            Err(err) => {
                debug(&format!("[saved-tests] save failed: {err}"));
                false
            }
        },
        Err(err) => {
            debug(&format!("[saved-tests] save failed: {err}"));
            false
        }
    }
}

/// Build the tests map for a list of rows (used by the saved-config screen).
pub fn tests_snapshot(entries: &[ConfigEntry]) -> Map<String, Value> {
    let mut data = Map::new();
    for entry in entries {
        if entry.link.is_empty() {
            continue;
        }
        data.insert(entry.link.clone(), entry.tests_json());
    }
    data
}

pub fn is_positive_int_str_public(text: &str) -> bool {
    is_positive_int_str(text)
}
