//! Mutable process-wide state shared between the worker threads and the UI.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU16, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::config::HTTP_PORT;
use crate::ui_bridge::UiMsg;

/// Set when the app is closing.
pub static STOP: AtomicBool = AtomicBool::new(false);

/// Set by the backend thread just before it returns, so the window can close.
pub static WORKER_DONE: AtomicBool = AtomicBool::new(false);
/// Set when the user leaves a connected session.
pub static DISCONNECT_NOW: AtomicBool = AtomicBool::new(false);
/// Set by the connecting popup's Cancel button. It only aborts the attempt
/// that was on screen; every new attempt clears it.
pub static CANCEL_CONNECT: AtomicBool = AtomicBool::new(false);
pub static TEST_NOW: AtomicBool = AtomicBool::new(false);
pub static SPEED_NOW: AtomicBool = AtomicBool::new(false);
pub static REALDELAY_NOW: AtomicBool = AtomicBool::new(false);
pub static YOUTUBE_NOW: AtomicBool = AtomicBool::new(false);
pub static COPY_NOW: AtomicBool = AtomicBool::new(false);
pub static SAVE_NOW: AtomicBool = AtomicBool::new(false);
pub static REASK_MODE: AtomicBool = AtomicBool::new(false);
pub static TUN_MODE: AtomicBool = AtomicBool::new(false);
/// Game mode tunes the TUN path for online games (smaller MTU, LAN bypass,
/// UDP sent direct).
pub static STATS_STOP: AtomicBool = AtomicBool::new(false);
pub static ACTIVE_HTTP_PORT: AtomicU16 = AtomicU16::new(HTTP_PORT);

/// `(up, down, last timestamp millis)`
pub static STATS_LAST: Mutex<(u64, u64, u64)> = Mutex::new((0, 0, 0));
/// bytes/second
pub static STATS_RATE: Mutex<(f64, f64)> = Mutex::new((0.0, 0.0));

use crate::proc::Process;

pub static CURRENT_XRAY: Mutex<Option<Process>> = Mutex::new(None);
pub static CURRENT_SINGBOX: Mutex<Option<Process>> = Mutex::new(None);
pub static CURRENT_PSIPHON: Mutex<Option<Process>> = Mutex::new(None);
pub static CURRENT_AETHER: Mutex<Option<Process>> = Mutex::new(None);
pub static PSIPHON_UPSTREAM_XRAY: Mutex<Option<Process>> = Mutex::new(None);
pub static PSIPHON_UPSTREAM_NAME: Mutex<Option<String>> = Mutex::new(None);

pub fn current_xray() -> Option<Process> {
    CURRENT_XRAY.lock().unwrap().clone()
}

pub fn set_current_xray(process: Option<Process>) {
    *CURRENT_XRAY.lock().unwrap() = process;
}

pub fn current_singbox() -> Option<Process> {
    CURRENT_SINGBOX.lock().unwrap().clone()
}

pub fn set_current_singbox(process: Option<Process>) {
    *CURRENT_SINGBOX.lock().unwrap() = process;
}

pub fn current_psiphon() -> Option<Process> {
    CURRENT_PSIPHON.lock().unwrap().clone()
}

pub fn set_current_psiphon(process: Option<Process>) {
    *CURRENT_PSIPHON.lock().unwrap() = process;
}

pub fn current_aether() -> Option<Process> {
    CURRENT_AETHER.lock().unwrap().clone()
}

pub fn set_current_aether(process: Option<Process>) {
    *CURRENT_AETHER.lock().unwrap() = process;
}

pub fn psiphon_upstream() -> Option<Process> {
    PSIPHON_UPSTREAM_XRAY.lock().unwrap().clone()
}

pub fn set_psiphon_upstream(process: Option<Process>) {
    *PSIPHON_UPSTREAM_XRAY.lock().unwrap() = process;
}

pub fn psiphon_upstream_name() -> Option<String> {
    PSIPHON_UPSTREAM_NAME.lock().unwrap().clone()
}

pub fn set_psiphon_upstream_name(name: Option<String>) {
    *PSIPHON_UPSTREAM_NAME.lock().unwrap() = name;
}

/// Selected Psiphon egress region code (empty = auto).
pub static PSIPHON_REGION: Mutex<String> = Mutex::new(String::new());

pub fn psiphon_region() -> String {
    PSIPHON_REGION.lock().unwrap().clone()
}

pub fn set_psiphon_region(region: String) {
    *PSIPHON_REGION.lock().unwrap() = region;
}

/// Where the backend stores the menu answer the UI produced.
pub static TOP_ANSWER: Mutex<Option<i32>> = Mutex::new(None);

/// Channel to the UI thread; installed by the window once it exists.
pub static UI_TX: Mutex<Option<std::sync::mpsc::Sender<UiMsg>>> = Mutex::new(None);

pub fn ui_tx() -> Option<std::sync::mpsc::Sender<UiMsg>> {
    UI_TX.lock().unwrap().clone()
}

pub fn set_ui_tx(sender: Option<std::sync::mpsc::Sender<UiMsg>>) {
    *UI_TX.lock().unwrap() = sender;
}

/// Address of the UI-visible spinner/activity state, mirrored for the backend.
pub static LOG_TOTAL_LINES: AtomicUsize = AtomicUsize::new(0);

/// Number of the currently running DNS scan, so stale screens stop updating.
pub static DNS_TOKEN: AtomicI64 = AtomicI64::new(0);

/// Original HTTP port, restored whenever a session ends.
pub const CURRENT_HTTP_PORT_DEFAULT: u16 = HTTP_PORT;

pub fn abort_requested() -> bool {
    STOP.load(Ordering::SeqCst)
        || DISCONNECT_NOW.load(Ordering::SeqCst)
        || CANCEL_CONNECT.load(Ordering::SeqCst)
}

/// Cancel button pressed on the connecting popup.
pub fn request_cancel() {
    CANCEL_CONNECT.store(true, Ordering::SeqCst);
}

pub fn cancel_requested() -> bool {
    CANCEL_CONNECT.load(Ordering::SeqCst)
}

/// Forget a cancel once its attempt has wound down, so the next connect is
/// not aborted before it starts.
pub fn clear_cancel() {
    CANCEL_CONNECT.store(false, Ordering::SeqCst);
}

pub fn tun_mode() -> bool {
    TUN_MODE.load(Ordering::SeqCst)
}

pub fn set_tun_mode(value: bool) {
    TUN_MODE.store(value, Ordering::SeqCst);
}

/// Resolver picked for the game-tuned tunnel.
#[derive(Clone, PartialEq, Eq)]
pub enum GameDns {
    /// Built-in DoH/DoT resolvers run inside the tunnel.
    Auto,
    /// No resolver of its own: sing-box leaves DNS alone and Windows resolves.
    Off,
    /// A provider from the DNS list, queried at its own address.
    Provider {
        name: String,
        primary: String,
        secondary: String,
    },
}

pub static LOCAL_DNS: Mutex<GameDns> = Mutex::new(GameDns::Auto);

pub fn local_dns() -> GameDns {
    LOCAL_DNS.lock().unwrap().clone()
}

pub fn set_local_dns(value: GameDns) {
    *LOCAL_DNS.lock().unwrap() = value;
}

/// True while the tunnel behind the TUN can carry UDP (Aether's WireGuard).
/// Psiphon's tunnel is TCP only, so UDP stays direct there.
pub static UDP_VIA_TUNNEL: AtomicBool = AtomicBool::new(false);

pub fn udp_via_tunnel() -> bool {
    UDP_VIA_TUNNEL.load(Ordering::SeqCst)
}

pub fn set_udp_via_tunnel(value: bool) {
    UDP_VIA_TUNNEL.store(value, Ordering::SeqCst);
}

pub fn set_stop(value: bool) {
    STOP.store(value, Ordering::SeqCst);
}

pub fn set_disconnect(value: bool) {
    DISCONNECT_NOW.store(value, Ordering::SeqCst);
}

pub fn unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Random accessor for tests that need a plain float reading.
pub fn stats_rate() -> (f64, f64) {
    *STATS_RATE.lock().unwrap()
}

/// Project root: the directory that owns `assets/`.
///
/// The Python build derived this from `__file__`; here the first ancestor of
/// the current directory / executable that contains an `assets` folder wins,
/// which keeps working for `cargo run`, `target/release/…` and a copied exe.
pub fn root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        if let Ok(explicit) = std::env::var("AV2R_ROOT") {
            let path = PathBuf::from(explicit);
            if path.join("assets").is_dir() {
                return path;
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            if cwd.join("assets").is_dir() {
                return cwd;
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            for ancestor in exe.ancestors().skip(1) {
                if ancestor.join("assets").is_dir() {
                    return ancestor.to_path_buf();
                }
            }
            if let Some(dir) = exe.parent() {
                return dir.to_path_buf();
            }
        }
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    })
}

pub fn assets() -> PathBuf {
    static ASSETS: OnceLock<PathBuf> = OnceLock::new();
    ASSETS
        .get_or_init(|| {
            let dir = root().join("assets");
            let _ = std::fs::create_dir_all(&dir);
            dir
        })
        .clone()
}

pub fn asset(name: &str) -> PathBuf {
    assets().join(name)
}

pub fn xray() -> PathBuf {
    asset("xray.exe")
}

pub fn singbox() -> PathBuf {
    asset("sing-box.exe")
}

pub fn singbox_tun_config() -> PathBuf {
    asset("singbox_tun.json")
}

pub fn singbox_log() -> PathBuf {
    asset("singbox.log")
}

pub fn sub_cache() -> PathBuf {
    asset("sub_cache.txt")
}

pub fn saved_file() -> PathBuf {
    asset("saved_configs.txt")
}

pub fn saved_tests_file() -> PathBuf {
    asset("saved_tests.json")
}

pub fn subs_file() -> PathBuf {
    asset("subscriptions.txt")
}

pub fn scan_pool_file() -> PathBuf {
    asset("scan_pool.json")
}

pub fn settings_file() -> PathBuf {
    asset("settings.json")
}

pub fn aether_path() -> PathBuf {
    asset("aether.exe")
}

pub fn aether_config_path() -> PathBuf {
    asset("aether.toml")
}

pub fn xray_debug_log() -> PathBuf {
    asset("xray_debug.log")
}

pub fn log_file() -> PathBuf {
    asset("app.log")
}

pub fn psiphon_path() -> PathBuf {
    asset("psiphon-tunnel-core-i686.exe")
}

pub fn psiphon_config_path() -> PathBuf {
    asset("psiphon.config")
}
