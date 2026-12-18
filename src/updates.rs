//! Version checks and downloads for xray, sing-box and Psiphon.

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::config::{
    github_token, psiphon_bin_api, SINGBOX_REPO_API, XRAY_ASSET_NAME, XRAY_REPO_API,
};
use crate::say;
use crate::state::{abort_requested, assets, psiphon_path, singbox, xray};
use crate::sys::run_capture;

#[derive(Clone, Debug, Default)]
pub struct RemoteInfo {
    pub version: Option<String>,
    pub sha: Option<String>,
    pub asset_name: String,
    pub download_url: String,
}

fn github_client() -> reqwest::blocking::Client {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::ACCEPT,
        reqwest::header::HeaderValue::from_static("application/vnd.github+json"),
    );
    let token = github_token();
    if !token.is_empty() {
        if let Ok(value) = reqwest::header::HeaderValue::from_str(&format!("Bearer {token}")) {
            headers.insert(reqwest::header::AUTHORIZATION, value);
        }
    }
    reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("AutoV2RayClient")
        .default_headers(headers)
        .build()
        .unwrap_or_else(|_| reqwest::blocking::Client::new())
}

fn github_get_json(url: &str) -> Result<Value, String> {
    let response = github_client()
        .get(url)
        .send()
        .map_err(|err| format!("request failed: {err}"))?;
    let status = response.status();
    let text = response.text().unwrap_or_default();
    if status.as_u16() == 403 && text.to_lowercase().contains("rate limit") {
        return Err("GitHub API rate limit reached.".to_string());
    }
    if !status.is_success() {
        return Err(format!("HTTP {status}"));
    }
    serde_json::from_str(&text).map_err(|err| format!("invalid JSON: {err}"))
}

/// First `x.y.z` looking token in *text*.
fn find_version(text: &str) -> Option<String> {
    for token in text.split(|c: char| !(c.is_ascii_digit() || c == '.')) {
        let parts: Vec<&str> = token.split('.').collect();
        if parts.len() >= 3
            && parts
                .iter()
                .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
        {
            return Some(parts[..3].join("."));
        }
    }
    None
}

pub fn get_local_xray_version() -> Option<String> {
    let exe = xray();
    if !exe.exists() {
        return None;
    }
    let mut command = std::process::Command::new(&exe);
    command.arg("-version");
    let (_, output) = run_capture(&mut command, 10);
    if let Some(version) = find_version(&output) {
        return Some(version);
    }
    output
        .lines()
        .map(|line| line.trim())
        .find(|line| !line.is_empty())
        .map(|line| line.to_string())
}

pub fn get_local_psiphon_version() -> Option<String> {
    let exe = psiphon_path();
    if !exe.exists() {
        return None;
    }
    let mut command = std::process::Command::new(&exe);
    command.arg("--version");
    let (_, output) = run_capture(&mut command, 8);
    find_version(&output)
}

pub fn get_local_singbox_version() -> Option<String> {
    let exe = singbox();
    if !exe.exists() {
        return None;
    }
    let mut command = std::process::Command::new(&exe);
    command.arg("version");
    let (_, output) = run_capture(&mut command, 10);
    find_version(&output)
}

pub fn get_remote_xray_info() -> Result<RemoteInfo, String> {
    let data = github_get_json(XRAY_REPO_API)?;
    let tag = data
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .trim_start_matches('v')
        .to_string();
    let empty = Vec::new();
    let assets = data
        .get("assets")
        .and_then(|v| v.as_array())
        .unwrap_or(&empty);
    let mut chosen = assets
        .iter()
        .find(|asset| asset.get("name").and_then(|v| v.as_str()) == Some(XRAY_ASSET_NAME));
    if chosen.is_none() {
        chosen = assets.iter().find(|asset| {
            let name = asset
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_lowercase();
            name.contains("windows")
                && (name.contains("64") || name.contains("amd64"))
                && name.ends_with(".zip")
        });
    }
    let chosen = chosen.ok_or_else(|| format!("No suitable Windows asset for {XRAY_ASSET_NAME}"))?;
    Ok(RemoteInfo {
        version: Some(tag),
        sha: None,
        asset_name: chosen
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        download_url: chosen
            .get("browser_download_url")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
    })
}

pub fn get_remote_psiphon_info() -> Result<RemoteInfo, String> {
    let mut data = github_get_json(&psiphon_bin_api())?;
    if let Some(list) = data.as_array() {
        if let Some(found) = list.iter().find(|item| {
            item.get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_lowercase()
                .ends_with(".exe")
        }) {
            data = found.clone();
        }
    }
    let download_url = data
        .get("download_url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Could not resolve Psiphon binary URL.".to_string())?
        .to_string();
    let sha = data
        .get("sha")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .chars()
        .take(12)
        .collect();
    Ok(RemoteInfo {
        version: None,
        sha: Some(sha),
        asset_name: "psiphon-tunnel-core-i686.exe".to_string(),
        download_url,
    })
}

pub fn get_remote_singbox_info() -> Result<RemoteInfo, String> {
    let data = github_get_json(SINGBOX_REPO_API)?;
    let tag = data
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .trim_start_matches('v')
        .to_string();
    let empty = Vec::new();
    let assets = data
        .get("assets")
        .and_then(|v| v.as_array())
        .unwrap_or(&empty);
    let chosen = assets
        .iter()
        .find(|asset| {
            let name = asset
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_lowercase();
            name.contains("windows") && name.contains("amd64") && name.ends_with(".zip")
        })
        .ok_or_else(|| "No suitable Windows sing-box asset".to_string())?;
    Ok(RemoteInfo {
        version: Some(tag),
        sha: None,
        asset_name: chosen
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        download_url: chosen
            .get("browser_download_url")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
    })
}

/// Git's blob hash — the identifier GitHub's contents API reports.
pub fn git_blob_sha(path: &Path) -> Option<String> {
    let data = std::fs::read(path).ok()?;
    let mut hasher = sha1::Sha1::new();
    use sha1::Digest;
    hasher.update(format!("blob {}\0", data.len()).as_bytes());
    hasher.update(&data);
    Some(format!("{:x}", hasher.finalize()))
}

pub fn get_local_psiphon_sha() -> Option<String> {
    git_blob_sha(&psiphon_path())
}

fn download_bytes(url: &str, description: &str) -> Result<Vec<u8>, String> {
    say!("  downloading {description}...");
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .user_agent("AutoV2RayClient")
        .build()
        .map_err(|err| err.to_string())?;
    let mut response = client.get(url).send().map_err(|err| err.to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let total = response.content_length().unwrap_or(0) as usize;
    let mut buffer: Vec<u8> = Vec::with_capacity(total);
    let mut last_pct = -1i32;
    let mut chunk = vec![0u8; 65536];
    loop {
        if abort_requested() {
            return Err("Aborted by user".to_string());
        }
        let read = response.read(&mut chunk).map_err(|err| err.to_string())?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if total > 0 {
            let pct = (buffer.len() * 100 / total) as i32;
            if pct != last_pct && pct % 5 == 0 {
                say!("    {pct}%  ({}/{} KB)", buffer.len() / 1024, total / 1024);
                last_pct = pct;
            }
        }
    }
    Ok(buffer)
}

fn replace_binary(source: &Path, destination: &Path) -> Result<(), String> {
    let backup = PathBuf::from(format!("{}.old", destination.display()));
    let _ = std::fs::remove_file(&backup);
    if destination.exists() {
        std::fs::rename(destination, &backup)
            .map_err(|err| format!("could not move old binary: {err}"))?;
    }
    match std::fs::copy(source, destination) {
        Ok(_) => {
            let _ = std::fs::remove_file(&backup);
            Ok(())
        }
        Err(err) => {
            if !destination.exists() && backup.exists() {
                let _ = std::fs::rename(&backup, destination);
            }
            Err(format!(
                "Permission denied replacing {}: {err}",
                destination
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_default()
            ))
        }
    }
}

/// Extract `member` from a zip payload into a scratch directory under assets.
fn extract_member(bytes: Vec<u8>, member_name: &str) -> Result<PathBuf, String> {
    let cursor = Cursor::new(bytes);
    let mut archive =
        zip::ZipArchive::new(cursor).map_err(|err| format!("invalid archive: {err}"))?;
    let mut target: Option<String> = None;
    for index in 0..archive.len() {
        let file = archive
            .by_index(index)
            .map_err(|err| format!("archive read failed: {err}"))?;
        let name = file.name().to_string();
        let base = name.rsplit('/').next().unwrap_or("").to_lowercase();
        if base == member_name {
            target = Some(name);
            break;
        }
    }
    let target = target
        .ok_or_else(|| format!("{member_name} not found inside the archive"))?;
    let scratch = assets().join(format!(
        "tmp-{}-{}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&scratch).map_err(|err| err.to_string())?;
    let mut file = archive
        .by_name(&target)
        .map_err(|err| format!("archive read failed: {err}"))?;
    let destination = scratch.join(member_name);
    let mut out = std::fs::File::create(&destination).map_err(|err| err.to_string())?;
    let mut buffer = Vec::new();
    file.read_to_end(&mut buffer).map_err(|err| err.to_string())?;
    out.write_all(&buffer).map_err(|err| err.to_string())?;
    Ok(destination)
}

pub fn update_xray(remote: &RemoteInfo) -> Result<bool, String> {
    say!(
        "  remote Xray: v{}  ({})",
        remote.version.clone().unwrap_or_default(),
        remote.asset_name
    );
    let data = download_bytes(
        &remote.download_url,
        &format!("Xray v{}", remote.version.clone().unwrap_or_default()),
    )?;
    if abort_requested() {
        return Ok(false);
    }
    let extracted = extract_member(data, "xray.exe")?;
    say!("  installing xray.exe...");
    replace_binary(&extracted, &xray())?;
    let _ = std::fs::remove_dir_all(extracted.parent().unwrap_or(Path::new(".")));
    say!(
        "  Xray updated to v{}",
        remote.version.clone().unwrap_or_default()
    );
    Ok(true)
}

pub fn update_psiphon(remote: &RemoteInfo) -> Result<bool, String> {
    say!(
        "  remote Psiphon binary sha: {}",
        remote.sha.clone().unwrap_or_default()
    );
    let data = download_bytes(&remote.download_url, "Psiphon tunnel core")?;
    if abort_requested() {
        return Ok(false);
    }
    let scratch = assets().join(format!(
        "tmp-{}-{}",
        std::process::id(),
        rand::random::<u32>()
    ));
    std::fs::create_dir_all(&scratch).map_err(|err| err.to_string())?;
    let temp_path = scratch.join("psiphon-tunnel-core-i686.exe");
    std::fs::write(&temp_path, &data).map_err(|err| err.to_string())?;
    say!("  installing psiphon-tunnel-core-i686.exe...");
    let result = replace_binary(&temp_path, &psiphon_path());
    let _ = std::fs::remove_dir_all(&scratch);
    result?;
    say!(
        "  Psiphon updated (sha {})",
        remote.sha.clone().unwrap_or_default()
    );
    Ok(true)
}

pub fn update_singbox(remote: &RemoteInfo) -> Result<bool, String> {
    say!(
        "  remote sing-box: v{}  ({})",
        remote.version.clone().unwrap_or_default(),
        remote.asset_name
    );
    let data = download_bytes(
        &remote.download_url,
        &format!("sing-box v{}", remote.version.clone().unwrap_or_default()),
    )?;
    if abort_requested() {
        return Ok(false);
    }
    let extracted = extract_member(data, "sing-box.exe")?;
    say!("  installing sing-box.exe...");
    replace_binary(&extracted, &singbox())?;
    let _ = std::fs::remove_dir_all(extracted.parent().unwrap_or(Path::new(".")));
    say!(
        "  sing-box updated to v{}",
        remote.version.clone().unwrap_or_default()
    );
    Ok(true)
}
