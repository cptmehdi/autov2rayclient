//! Share links and subscription text to Xray outbound JSON.

use std::collections::HashMap;

use serde_json::{json, Map, Value};
use url::Url;

use crate::config::{ALLOW_INSECURE, REALITY_SNI_CANDIDATES, SS_METHODS};
use crate::net::sockopt_iran;
use crate::sys::b64decode;

fn unquote(text: &str) -> String {
    percent_encoding::percent_decode_str(text)
        .decode_utf8_lossy()
        .to_string()
}

/// Pull every share link out of pasted text (base64 blobs included).
pub fn parse_imported_text(text: &str) -> Vec<String> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let mut text = text.to_string();
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.len() > 80 && !text.contains("://") {
        if let Ok(decoded) = b64decode(&compact) {
            if decoded.contains("://") {
                text = decoded;
            }
        }
    }
    let mut links: Vec<String> = Vec::new();
    for scheme in ["vmess://", "vless://", "trojan://", "ss://"] {
        let mut index = 0usize;
        while let Some(found) = text[index..].find(scheme) {
            let start = index + found;
            let mut end = start;
            let bytes = text.as_bytes();
            while end < bytes.len() && !(bytes[end] as char).is_whitespace() {
                end += 1;
            }
            let candidate = text[start..end]
                .trim_end()
                .trim_end_matches('"')
                .trim_end_matches('\'')
                .trim_end_matches(')')
                .trim_end_matches(']')
                .to_string();
            if !candidate.is_empty() && !links.contains(&candidate) {
                links.push(candidate);
            }
            index = if end > start { end } else { start + 1 };
            if index >= text.len() {
                break;
            }
        }
    }
    links
}

fn qmap(url: &Url) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for (key, value) in url.query_pairs() {
        map.entry(key.to_string())
            .or_insert_with(|| value.to_string());
    }
    map
}

fn qget(map: &HashMap<String, String>, key: &str) -> String {
    map.get(key).cloned().unwrap_or_default()
}

fn qget_or(map: &HashMap<String, String>, key: &str, default: &str) -> String {
    match map.get(key) {
        Some(value) if !value.is_empty() => value.clone(),
        _ => default.to_string(),
    }
}

/// Build the `streamSettings` block for a transport/security pair.
pub fn stream(net: &str, sec: &str, q: &HashMap<String, String>) -> Result<Value, String> {
    let security = if sec.is_empty() { "none" } else { sec };
    if !matches!(net, "tcp" | "ws" | "grpc" | "httpupgrade" | "xhttp") {
        return Err(format!("unsupported transport {net}"));
    }
    let mut out = Map::new();
    out.insert("network".into(), json!(net));
    out.insert("security".into(), json!(security));
    let host = q.get("host").cloned().unwrap_or_default();
    let path = qget_or(q, "path", "/");
    match net {
        "ws" => {
            let mut ws = Map::new();
            ws.insert("path".into(), json!(path));
            if host.is_empty() {
                ws.insert("headers".into(), json!({}));
            } else {
                ws.insert("headers".into(), json!({"Host": host}));
            }
            out.insert("wsSettings".into(), Value::Object(ws));
        }
        "grpc" => {
            out.insert(
                "grpcSettings".into(),
                json!({"serviceName": q.get("serviceName").cloned().unwrap_or_default()}),
            );
        }
        "httpupgrade" => {
            out.insert(
                "httpupgradeSettings".into(),
                json!({"path": path, "host": host}),
            );
        }
        "xhttp" => {
            out.insert(
                "xhttpSettings".into(),
                json!({"path": path, "host": host, "mode": qget_or(q, "mode", "auto")}),
            );
        }
        _ => {}
    }
    match security {
        "tls" => {
            let sni = match q.get("sni") {
                Some(value) if !value.is_empty() => value.clone(),
                _ => host,
            };
            let fingerprint = qget_or(q, "fp", "chrome");
            let mut tls = Map::new();
            tls.insert("serverName".into(), json!(sni));
            tls.insert("fingerprint".into(), json!(fingerprint));
            tls.insert("allowInsecure".into(), json!(ALLOW_INSECURE));
            if let Some(alpn) = q.get("alpn").filter(|value| !value.is_empty()) {
                tls.insert("alpn".into(), json!(alpn.split(',').collect::<Vec<_>>()));
            }
            out.insert("tlsSettings".into(), Value::Object(tls));
            out.insert("sockopt".into(), sockopt_iran());
        }
        "reality" => {
            let sni = match q.get("sni") {
                Some(value) if !value.is_empty() => value.clone(),
                _ => REALITY_SNI_CANDIDATES[0].to_string(),
            };
            out.insert(
                "realitySettings".into(),
                json!({
                    "serverName": sni,
                    "fingerprint": qget_or(q, "fp", "chrome"),
                    "publicKey": qget(q, "pbk"),
                    "shortId": qget(q, "sid"),
                    "spiderX": qget(q, "spx"),
                }),
            );
            out.insert("sockopt".into(), sockopt_iran());
        }
        "none" => {}
        other => return Err(format!("unsupported security {other}")),
    }
    Ok(Value::Object(out))
}

fn parse_vmess(link: &str) -> Result<(String, Value), String> {
    let decoded = b64decode(&link[8..]).map_err(|_| "invalid vmess payload".to_string())?;
    let data: Value =
        serde_json::from_str(&decoded).map_err(|err| format!("invalid vmess json: {err}"))?;
    let text = |key: &str| -> String {
        match data.get(key) {
            Some(Value::String(value)) => value.clone(),
            Some(Value::Number(number)) => number.to_string(),
            _ => String::new(),
        }
    };
    let mut q: HashMap<String, String> = HashMap::new();
    let path = text("path");
    q.insert(
        "path".into(),
        if path.is_empty() { "/".into() } else { path.clone() },
    );
    q.insert("host".into(), text("host"));
    q.insert("sni".into(), text("sni"));
    q.insert("fp".into(), text("fp"));
    q.insert("alpn".into(), text("alpn"));
    q.insert("serviceName".into(), text("path"));

    let security = if data.get("tls").and_then(|v| v.as_str()) == Some("tls") {
        "tls"
    } else {
        "none"
    };
    let network = {
        let net = text("net");
        if net.is_empty() {
            "tcp".to_string()
        } else {
            net
        }
    };
    let address = text("add");
    let port: u64 = text("port").parse().unwrap_or(0);
    let alter_id: u64 = text("aid").parse().unwrap_or(0);
    let cipher = {
        let scy = text("scy");
        if scy.is_empty() { "auto".to_string() } else { scy }
    };
    let name = {
        let ps = text("ps");
        if ps.is_empty() {
            address.clone()
        } else {
            ps
        }
    };
    let outbound = json!({
        "protocol": "vmess",
        "settings": {"vnext": [{
            "address": address,
            "port": port,
            "users": [{"id": text("id"), "alterId": alter_id, "security": cipher}],
        }]},
        "streamSettings": stream(&network, security, &q)?,
    });
    Ok((name, outbound))
}

fn parse_vless(url: &Url, q: &HashMap<String, String>) -> (String, Value) {
    let host = url.host_str().unwrap_or_default().to_string();
    let name = {
        let frag = url.fragment().unwrap_or_default();
        if frag.is_empty() {
            host.clone()
        } else {
            unquote(frag)
        }
    };
    let mut user = Map::new();
    user.insert("id".into(), json!(url.username()));
    user.insert("encryption".into(), json!(qget_or(q, "encryption", "none")));
    if let Some(flow) = q.get("flow").filter(|value| !value.is_empty()) {
        user.insert("flow".into(), json!(flow));
    }
    let network = qget_or(q, "type", "tcp");
    let security = qget_or(q, "security", "none");
    let stream_settings = stream(&network, &security, q).unwrap_or_else(|_| json!({}));
    (
        name,
        json!({
            "protocol": "vless",
            "settings": {"vnext": [{
                "address": host,
                "port": url.port().unwrap_or(443),
                "users": [Value::Object(user)],
            }]},
            "streamSettings": stream_settings,
        }),
    )
}

fn parse_trojan(url: &Url, q: &HashMap<String, String>) -> (String, Value) {
    let host = url.host_str().unwrap_or_default().to_string();
    let name = {
        let frag = url.fragment().unwrap_or_default();
        if frag.is_empty() {
            host.clone()
        } else {
            unquote(frag)
        }
    };
    let network = qget_or(q, "type", "tcp");
    let security = qget_or(q, "security", "tls");
    let stream_settings = stream(&network, &security, q).unwrap_or_else(|_| json!({}));
    (
        name,
        json!({
            "protocol": "trojan",
            "settings": {"servers": [{
                "address": host,
                "port": url.port().unwrap_or(443),
                "password": unquote(url.username()),
            }]},
            "streamSettings": stream_settings,
        }),
    )
}

fn normalize_ss_plugin(name: &str) -> Option<&'static str> {
    match name.to_lowercase().as_str() {
        "obfs-local" | "simple-obfs" | "obfs" => Some("obfs-local"),
        "v2ray-plugin" => Some("v2ray-plugin"),
        _ => None,
    }
}

fn parse_ss(link: &str) -> Result<(String, Value), String> {
    let (mut link_body, name_from_frag) = match link.split_once('#') {
        Some((body, frag)) => (body.to_string(), Some(unquote(frag))),
        None => (link.to_string(), None),
    };
    let mut q: HashMap<String, String> = HashMap::new();
    if let Some((body, query)) = link_body.clone().split_once('?') {
        link_body = body.to_string();
        for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
            q.entry(key.to_string())
                .or_insert_with(|| value.to_string());
        }
    }
    let body = if link_body.to_lowercase().starts_with("ss://") {
        link_body[5..].to_string()
    } else {
        link_body.clone()
    };
    let (userinfo, hostport) = if let Some((userinfo, hostport)) = body.rsplit_once('@') {
        let userinfo = if userinfo.contains(':') {
            userinfo.to_string()
        } else {
            b64decode(userinfo).map_err(|_| "invalid ss userinfo".to_string())?
        };
        (userinfo, hostport.to_string())
    } else {
        let decoded = b64decode(&body).map_err(|_| "invalid ss link".to_string())?;
        match decoded.rsplit_once('@') {
            Some((userinfo, hostport)) => (userinfo.to_string(), hostport.to_string()),
            None => return Err("invalid ss link".to_string()),
        }
    };
    let (method, password) = match userinfo.split_once(':') {
        Some(pair) => pair,
        None => return Err("invalid ss userinfo".to_string()),
    };
    let method = unquote(method).to_lowercase();
    let password = unquote(password);
    if !SS_METHODS.contains(&method.as_str()) {
        return Err(format!("cipher {method} not supported by Xray"));
    }
    let (host, port_text) = if hostport.starts_with('[') {
        match hostport.rsplit_once("]:") {
            Some((host, port)) => (host.trim_start_matches('[').to_string(), port.to_string()),
            None => return Err("invalid ss address".to_string()),
        }
    } else {
        match hostport.rsplit_once(':') {
            Some((host, port)) => (host.to_string(), port.to_string()),
            None => return Err("invalid ss address".to_string()),
        }
    };
    let port: u64 = port_text
        .parse()
        .map_err(|_| "invalid ss port".to_string())?;
    let name = name_from_frag.unwrap_or_else(|| format!("{host}:{port}"));

    let mut server = Map::new();
    server.insert("address".into(), json!(host));
    server.insert("port".into(), json!(port));
    server.insert("method".into(), json!(method));
    server.insert("password".into(), json!(password));

    let mut has_plugin = false;
    let plugin_raw = qget_or(&q, "plugin", "");
    if !plugin_raw.is_empty() {
        let mut parts = plugin_raw.split(';');
        let first = parts.next().unwrap_or_default();
        if let Some(plugin_name) = normalize_ss_plugin(first) {
            server.insert("plugin".into(), json!(plugin_name));
            let rest: Vec<&str> = parts.collect();
            if !rest.is_empty() {
                server.insert("pluginOpts".into(), json!(rest.join(";")));
            }
            has_plugin = true;
        }
    }
    let mut out = Map::new();
    out.insert("protocol".into(), json!("shadowsocks"));
    out.insert(
        "settings".into(),
        json!({"servers": [Value::Object(server)]}),
    );

    let net = qget_or(&q, "type", "").to_lowercase();
    let sec = qget_or(&q, "security", "").to_lowercase();
    if !has_plugin && (!net.is_empty() || (!sec.is_empty() && sec != "none")) {
        let mut tq: HashMap<String, String> = HashMap::new();
        tq.insert("host".into(), qget_or(&q, "host", ""));
        tq.insert("path".into(), qget_or(&q, "path", "/"));
        tq.insert(
            "sni".into(),
            qget_or(&q, "sni", &qget_or(&q, "host", "")),
        );
        tq.insert("fp".into(), qget_or(&q, "fp", ""));
        tq.insert("alpn".into(), qget_or(&q, "alpn", ""));
        tq.insert("serviceName".into(), qget_or(&q, "serviceName", ""));
        tq.insert("mode".into(), qget_or(&q, "mode", "auto"));
        let transport = if net.is_empty() { "tcp" } else { net.as_str() };
        let security = if sec.is_empty() { "none" } else { sec.as_str() };
        if let Ok(stream_settings) = stream(transport, security, &tq) {
            out.insert("streamSettings".into(), stream_settings);
        }
    }
    Ok((name, Value::Object(out)))
}

/// Parse any supported share link into `(name, xray outbound)`.
pub fn parse(link: &str) -> Result<(String, Value), String> {
    let scheme = link
        .split_once("://")
        .map(|(scheme, _)| scheme.to_lowercase())
        .ok_or_else(|| "unknown scheme".to_string())?;
    match scheme.as_str() {
        "vmess" => parse_vmess(link),
        "ss" => parse_ss(link),
        "vless" | "trojan" => {
            let url = Url::parse(link).map_err(|err| format!("invalid link: {err}"))?;
            let q = qmap(&url);
            Ok(if scheme == "vless" {
                parse_vless(&url, &q)
            } else {
                parse_trojan(&url, &q)
            })
        }
        _ => Err("unknown scheme".to_string()),
    }
}
