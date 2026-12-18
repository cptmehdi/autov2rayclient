//! DNS latency measurement and Windows DNS changes.

use std::net::UdpSocket;
use std::time::{Duration, Instant};

use crate::config::DNS_PING_TIMEOUT;
use crate::sys::run_hidden;

fn dns_query_packet(txid: u16, domain: &str) -> Vec<u8> {
    let mut packet = Vec::with_capacity(64);
    packet.extend_from_slice(&txid.to_be_bytes());
    packet.extend_from_slice(&0x0100u16.to_be_bytes()); // recursion desired
    packet.extend_from_slice(&1u16.to_be_bytes()); // qdcount
    packet.extend_from_slice(&0u16.to_be_bytes()); // ancount
    packet.extend_from_slice(&0u16.to_be_bytes()); // nscount
    packet.extend_from_slice(&0u16.to_be_bytes()); // arcount
    for label in domain.split('.') {
        if label.is_empty() {
            continue;
        }
        let bytes = label.as_bytes();
        let length = bytes.len().min(63);
        packet.push(length as u8);
        packet.extend_from_slice(&bytes[..length]);
    }
    packet.push(0);
    packet.extend_from_slice(&1u16.to_be_bytes()); // type A
    packet.extend_from_slice(&1u16.to_be_bytes()); // class IN
    packet
}

/// Round-trip time of a UDP DNS query, in milliseconds.
pub fn dns_ping(server: &str, timeout_secs: f64) -> Option<f64> {
    let timeout = if timeout_secs > 0.0 {
        timeout_secs
    } else {
        DNS_PING_TIMEOUT
    };
    let txid: u16 = rand::random();
    let packet = dns_query_packet(txid, "example.com");
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket
        .set_read_timeout(Some(Duration::from_secs_f64(timeout)))
        .ok()?;
    let start = Instant::now();
    socket.send_to(&packet, (server, 53)).ok()?;
    let mut buffer = [0u8; 512];
    let (read, _) = socket.recv_from(&mut buffer).ok()?;
    let elapsed = start.elapsed().as_secs_f64() * 1000.0;
    if read >= 2 {
        let response_id = u16::from_be_bytes([buffer[0], buffer[1]]);
        if response_id == txid {
            return Some(elapsed);
        }
    }
    None
}

/// Alias with the module's own default timeout.
pub fn dns_ping_default(server: &str) -> Option<f64> {
    dns_ping(server, DNS_PING_TIMEOUT)
}

pub fn get_active_interface() -> Option<String> {
    let (code, output) = run_hidden(
        &[
            "powershell",
            "-NoProfile",
            "-Command",
            "(Get-NetIPConfiguration | Where-Object \
             {$_.IPv4DefaultGateway -ne $null} | \
             Select-Object -First 1 -ExpandProperty InterfaceAlias)",
        ],
        10,
    );
    if code == 0 {
        let last = output
            .lines()
            .map(|line| line.trim())
            .filter(|line| !line.is_empty())
            .next_back();
        if let Some(name) = last {
            return Some(name.to_string());
        }
    }
    None
}

pub fn set_system_dns(interface: &str, primary: &str, secondary: Option<&str>) -> (bool, String) {
    let (code, output) = run_hidden(
        &[
            "netsh",
            "interface",
            "ipv4",
            "set",
            "dns",
            &format!("name={interface}"),
            "static",
            primary,
            "primary",
        ],
        10,
    );
    if code != 0 {
        return (false, output.trim().to_string());
    }
    if let Some(secondary) = secondary {
        let (code2, output2) = run_hidden(
            &[
                "netsh",
                "interface",
                "ipv4",
                "add",
                "dns",
                &format!("name={interface}"),
                secondary,
                "index=2",
            ],
            10,
        );
        if code2 != 0 {
            return (
                true,
                format!("primary set; secondary failed: {}", output2.trim()),
            );
        }
    }
    (true, output.trim().to_string())
}

pub fn reset_system_dns(interface: &str) -> (bool, String) {
    let (code, output) = run_hidden(
        &[
            "netsh",
            "interface",
            "ipv4",
            "set",
            "dns",
            &format!("name={interface}"),
            "source=dhcp",
        ],
        10,
    );
    (code == 0, output.trim().to_string())
}
