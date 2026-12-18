//! Windows system proxy (registry) control.

use std::ffi::c_void;

use serde_json::json;

use crate::state::ACTIVE_HTTP_PORT;
use crate::sys::{reg_set_dword, reg_set_string};

const INTERNET_SETTINGS: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
const INTERNET_OPTION_REFRESH: u32 = 37;
const INTERNET_OPTION_SETTINGS_CHANGED: u32 = 39;

#[link(name = "wininet")]
extern "system" {
    fn InternetSetOptionW(
        internet: *mut c_void,
        option: u32,
        buffer: *mut c_void,
        length: u32,
    ) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn SendMessageTimeoutW(
        hwnd: *mut c_void,
        msg: u32,
        wparam: usize,
        lparam: isize,
        flags: u32,
        timeout: u32,
        result: *mut usize,
    ) -> isize;
}

fn notify_settings_changed() {
    let mut wide: Vec<u16> = INTERNET_SETTINGS.encode_utf16().collect();
    wide.push(0);
    let mut result: usize = 0;
    unsafe {
        InternetSetOptionW(std::ptr::null_mut(), INTERNET_OPTION_SETTINGS_CHANGED, std::ptr::null_mut(), 0);
        InternetSetOptionW(std::ptr::null_mut(), INTERNET_OPTION_REFRESH, std::ptr::null_mut(), 0);
        let _ = SendMessageTimeoutW(
            0xFFFFusize as *mut c_void,
            0x001A,
            0,
            wide.as_ptr() as isize,
            0x0002,
            5000,
            &mut result,
        );
    }
}

/// Turn the Windows system proxy on (pointing at our HTTP inbound) or off.
pub fn set_proxy(enable: bool) {
    let port = ACTIVE_HTTP_PORT.load(std::sync::atomic::Ordering::SeqCst);
    reg_set_dword(INTERNET_SETTINGS, "ProxyEnable", if enable { 1 } else { 0 });
    if enable {
        reg_set_string(INTERNET_SETTINGS, "ProxyServer", &format!("127.0.0.1:{port}"));
        reg_set_string(INTERNET_SETTINGS, "ProxyOverride", "<-loopback>");
    }
    notify_settings_changed();
    if enable {
        crate::say!("  [proxy ON  127.0.0.1:{port}]");
    } else {
        crate::say!("  [proxy OFF]");
    }
}

/// The same switch, but described for the settings screen.
pub fn proxy_registry_state() -> serde_json::Value {
    let enabled = crate::sys::reg_get_dword(INTERNET_SETTINGS, "ProxyEnable").unwrap_or(0) != 0;
    let server = crate::sys::reg_get_string(INTERNET_SETTINGS, "ProxyServer").unwrap_or_default();
    json!({"enabled": enabled, "server": server})
}
