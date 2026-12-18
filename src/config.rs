//! Constants: timeouts, ports, test URLs, DNS providers, paths to binaries.

pub const TEST_URLS: [&str; 3] = [
    "http://www.gstatic.com/generate_204",
    "https://www.gstatic.com/generate_204",
    "http://cp.cloudflare.com/generate_204",
];

/// (url, expected status)
pub const YOUTUBE_TEST_URLS: [(&str, u16); 1] = [("https://www.youtube.com/generate_204", 204)];

pub const YOUTUBE_TIMEOUT: u64 = 3;

pub const TIMEOUT: u64 = 1;

pub const BROWSER_TEST_TIMEOUT: u64 = 3;

pub const REALDELAY_ACCEPT_ATTEMPTS: usize = 3;

pub const REALDELAY_ACCEPT_MIN_PASS: usize = 2;

pub const LOSS_ATTEMPTS: usize = 30;

pub const LIVE_TEST_PROBES: usize = 100;

pub const STATS_API_PORT: u16 = 10085;

pub const STATS_INTERVAL: u64 = 5;

pub const STATS_QUERY_TIMEOUT: u64 = 3;

pub const DNS_PING_TIMEOUT: f64 = 2.5;


/// (name, primary, secondary, region)
pub const DNS_SERVERS: [(&str, &str, &str, &str); 11] = [
    ("Shecan", "178.22.122.100", "185.51.200.2", "IR"),
    ("Electro", "78.157.42.100", "78.157.42.101", "IR"),
    ("DNS Pro", "87.107.110.109", "87.107.110.110", "IR"),
    ("Yandex", "77.88.8.8", "77.88.8.1", "RU"),
    ("Level 3", "4.2.2.1", "4.2.2.2", "US"),
    ("Google", "8.8.8.8", "8.8.4.4", "US"),
    ("Cloudflare", "1.1.1.1", "1.0.0.1", "US"),
    ("Quad9", "9.9.9.9", "149.112.112.112", "US"),
    ("UltraDNS", "156.154.70.1", "156.154.71.1", "US"),
    ("OpenDNS", "208.67.222.222", "208.67.220.220", "US"),
    ("AdGuard", "94.140.14.14", "94.140.15.15", "EU"),
];

pub const SPEED_URL_1: &str = "https://cachefly.cachefly.net/1mb.test";

pub const SPEED_BYTES_1: usize = 262144;

pub const SPEED_TIMEOUT_1: u64 = 10;

pub const SPEED_SAMPLES: usize = 1;

pub const SPEED_URL_P: &str = "https://cachefly.cachefly.net/1mb.test";

pub const SPEED_BYTES_P: usize = 131072;

pub const SPEED_STREAMS: usize = 2;

pub const SPEED_TIMEOUT_P: u64 = 10;

pub const SPEED_MIN_KBPS: f64 = 50.0;

pub const USE_MUX: bool = true;

pub const MUX_CONCURRENCY: u64 = 8;

pub const TCP_TIMEOUT: f64 = 3.0;

pub const TCP_WORKERS: usize = 200;

pub const TEST_BASE_PORT: u16 = 20000;

pub const SOCKS_PORT: u16 = 10808;

pub const HTTP_PORT: u16 = 10809;

pub const HEALTH_INTERVAL: u64 = 60;

pub const ALLOW_INSECURE: bool = true;

pub const HEALTH_MAX_CONSECUTIVE_FAILS: usize = 3;

pub const HEALTH_RETRY_DELAY: f64 = 8.0;

pub const SINGBOX_TUN_ADAPTER_NAME: &str = "singbox-tun";

pub const SINGBOX_TUN_ADDRESS: &str = "172.20.0.1/30";

/// Every tunnel here is tuned for online games: the tunnel stacks
/// tunneling-over-TCP, and 1500 there fragments badly on game traffic.
pub const SINGBOX_TUN_MTU: u64 = 1380;

pub const SINGBOX_TUN_STACK: &str = "gvisor";

pub const REALITY_SNI_CANDIDATES: [&str; 4] = [
    "shaparak.ir",
    "www.microsoft.com",
    "hls-svod.itunes.apple.com",
    "www.google.com",
];

pub const FRAGMENT_ENABLED: bool = true;

pub const FRAGMENT_PACKETS: &str = "tlshello";

pub const FRAGMENT_LENGTH: &str = "100-200";

pub const FRAGMENT_INTERVAL: &str = "10-20";

pub const TCP_KEEPALIVE_IDLE: u64 = 30;

pub const TCP_KEEPALIVE_INTERVAL: u64 = 10;

pub const TCP_USER_TIMEOUT: u64 = 15000;

pub const DOMAIN_STRATEGY: &str = "AsIs";

pub const SS_METHODS: [&str; 22] = [
    "aes-128-gcm",
    "aes-256-gcm",
    "chacha20-poly1305",
    "chacha20-ietf-poly1305",
    "xchacha20-poly1305",
    "xchacha20-ietf-poly1305",
    "2022-blake3-aes-128-gcm",
    "2022-blake3-aes-256-gcm",
    "2022-blake3-chacha20-poly1305",
    "aes-128-cfb",
    "aes-192-cfb",
    "aes-256-cfb",
    "aes-128-ctr",
    "aes-192-ctr",
    "aes-256-ctr",
    "chacha20-ietf",
    "chacha20",
    "rc4-md5",
    "none",
    "plain",
    "xchacha20",
    "aes-192-gcm",
];

/// (url, ip key, country key, city key, isp key, country-code key)
pub const IP_INFO_APIS: [(&str, &str, Option<&str>, Option<&str>, Option<&str>, Option<&str>); 8] = [
    (
        "http://ip-api.com/json/",
        "query",
        Some("country"),
        Some("city"),
        Some("isp"),
        Some("countryCode"),
    ),
    (
        "https://ipwho.is/",
        "ip",
        Some("country"),
        Some("city"),
        Some("connection.isp"),
        Some("country_code"),
    ),
    (
        "https://ipapi.co/json/",
        "ip",
        Some("country_name"),
        Some("city"),
        Some("org"),
        Some("country_code"),
    ),
    (
        "https://freeipapi.com/api/json",
        "ipAddress",
        Some("countryName"),
        Some("cityName"),
        None,
        Some("countryCode"),
    ),
    (
        "https://ipinfo.io/json",
        "ip",
        Some("country"),
        Some("city"),
        Some("org"),
        Some("country"),
    ),
    ("https://api.ipify.org?format=json", "ip", None, None, None, None),
    ("https://api.myip.com", "ip", Some("country"), None, None, Some("cc")),
    (
        "https://ifconfig.me/all.json",
        "ip_addr",
        None,
        None,
        None,
        None,
    ),
];

pub const IP_INFO_TIMEOUT: u64 = 5;

pub const PSIPHON_STARTUP_TIMEOUT: u64 = 30;

/// (label, code)
pub const PSIPHON_REGIONS: [(&str, &str); 15] = [
    ("Auto (fastest)", ""),
    ("United States", "US"),
    ("United Kingdom", "GB"),
    ("Germany", "DE"),
    ("Netherlands", "NL"),
    ("France", "FR"),
    ("Sweden", "SE"),
    ("Switzerland", "CH"),
    ("Canada", "CA"),
    ("Japan", "JP"),
    ("Singapore", "SG"),
    ("India", "IN"),
    ("Australia", "AU"),
    ("Turkey", "TR"),
    ("United Arab Emirates", "AE"),
];

pub const XRAY_REPO_API: &str = "https://api.github.com/repos/XTLS/Xray-core/releases/latest";

pub const XRAY_ASSET_NAME: &str = "Xray-windows-64.zip";

pub const PSIPHON_BIN_REPO: &str = "Psiphon-Labs/psiphon-tunnel-core-binaries";

pub const PSIPHON_BIN_PATH: &str = "windows/psiphon-tunnel-core-i686.exe";

pub const SINGBOX_REPO_API: &str =
    "https://api.github.com/repos/SagerNet/sing-box/releases/latest";

pub const FAST_LATENCY_MS: f64 = 250.0;

pub const INTERNET_SETTINGS: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";

pub fn github_token() -> String {
    std::env::var("GITHUB_TOKEN").unwrap_or_default()
}

pub fn psiphon_bin_api() -> String {
    format!(
        "https://api.github.com/repos/{PSIPHON_BIN_REPO}/contents/{PSIPHON_BIN_PATH}"
    )
}

pub const BROWSER_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) \
     AppleWebKit/537.36 (KHTML, like Gecko) Chrome/122.0.0.0 Safari/537.36";
