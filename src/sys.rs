//! Windows helpers: admin check, DPI, registry, clipboard, hidden subprocesses.

use std::io::Read;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;

/// Decodes URL-safe or standard base64 text (padding optional).
pub fn b64decode(text: &str) -> Result<String, ()> {
    let mut cleaned = text.trim().replace('-', "+").replace('_', "/");
    while cleaned.len() % 4 != 0 {
        cleaned.push('=');
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(cleaned.as_bytes())
        .map_err(|_| ())?;
    Ok(String::from_utf8_lossy(&bytes).to_string())
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD, REG_SZ,
    };

    pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    pub fn wide(text: &str) -> Vec<u16> {
        OsStr::new(text).encode_wide().chain(Some(0)).collect()
    }

    pub fn hidden(command: &mut Command) -> &mut Command {
        command.creation_flags(CREATE_NO_WINDOW)
    }

    pub(crate) fn open_key(subkey: &str, access: u32) -> Option<HKEY> {
        let path = wide(subkey);
        let mut key: HKEY = std::ptr::null_mut();
        let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, access, &mut key) };
        if status == ERROR_SUCCESS {
            Some(key)
        } else {
            None
        }
    }

    pub fn reg_set_dword(subkey: &str, name: &str, value: u32) -> bool {
        let Some(key) = open_key(subkey, KEY_SET_VALUE) else {
            return false;
        };
        let name_w = wide(name);
        let bytes = value.to_le_bytes();
        let status = unsafe {
            RegSetValueExW(
                key,
                name_w.as_ptr(),
                0,
                REG_DWORD,
                bytes.as_ptr(),
                bytes.len() as u32,
            )
        };
        unsafe { RegCloseKey(key) };
        status == ERROR_SUCCESS
    }

    pub fn reg_set_string(subkey: &str, name: &str, value: &str) -> bool {
        let Some(key) = open_key(subkey, KEY_SET_VALUE) else {
            return false;
        };
        let name_w = wide(name);
        let data = wide(value);
        let status = unsafe {
            RegSetValueExW(
                key,
                name_w.as_ptr(),
                0,
                REG_SZ,
                data.as_ptr() as *const u8,
                (data.len() * 2) as u32,
            )
        };
        unsafe { RegCloseKey(key) };
        status == ERROR_SUCCESS
    }

    pub fn reg_get_dword(subkey: &str, name: &str) -> Option<u32> {
        let key = open_key(subkey, KEY_QUERY_VALUE)?;
        let name_w = wide(name);
        let mut kind = 0u32;
        let mut data = [0u8; 4];
        let mut size = data.len() as u32;
        let status = unsafe {
            RegQueryValueExW(
                key,
                name_w.as_ptr(),
                std::ptr::null(),
                &mut kind,
                data.as_mut_ptr(),
                &mut size,
            )
        };
        unsafe { RegCloseKey(key) };
        if status == ERROR_SUCCESS && size >= 4 {
            Some(u32::from_le_bytes(data))
        } else {
            None
        }
    }

    pub fn reg_get_string(subkey: &str, name: &str) -> Option<String> {
        let key = open_key(subkey, KEY_QUERY_VALUE)?;
        let name_w = wide(name);
        let mut kind = 0u32;
        let mut buffer = [0u8; 512];
        let mut size = buffer.len() as u32;
        let status = unsafe {
            RegQueryValueExW(
                key,
                name_w.as_ptr(),
                std::ptr::null(),
                &mut kind,
                buffer.as_mut_ptr(),
                &mut size,
            )
        };
        unsafe { RegCloseKey(key) };
        if status != ERROR_SUCCESS || size < 2 {
            return None;
        }
        let units: Vec<u16> = buffer[..size as usize]
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let text: String = String::from_utf16_lossy(&units);
        Some(text.trim_end_matches('\0').to_string())
    }
}

#[cfg(windows)]
pub use win::*;

/// Is the process running with administrator rights?
pub fn is_admin() -> bool {
    #[cfg(windows)]
    {
        unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Opt into per-monitor DPI awareness (must run before any window exists).
pub fn enable_per_monitor_dpi() {
    #[cfg(windows)]
    unsafe {
        // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 == -4
        let v2 = -4isize as usize as *mut core::ffi::c_void;
        let v1 = -3isize as usize as *mut core::ffi::c_void;
        if windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(v2) != 0 {
            return;
        }
        let _ = windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(v1);
    }
}

/// Does Windows use the dark app theme right now?
pub fn is_system_dark() -> bool {
    #[cfg(windows)]
    {
        const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
        match reg_get_dword(KEY, "AppsUseLightTheme") {
            Some(value) => value == 0,
            None => false,
        }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub fn copy_to_clipboard(text: &str) -> bool {
    match arboard::Clipboard::new() {
        Ok(mut clipboard) => clipboard.set_text(text.to_string()).is_ok(),
        Err(_) => false,
    }
}

pub fn clipboard_text() -> String {
    match arboard::Clipboard::new() {
        Ok(mut clipboard) => clipboard.get_text().unwrap_or_default(),
        Err(_) => String::new(),
    }
}

/// Run a command with no console window and collect its combined output.
pub fn run_hidden(args: &[&str], timeout_secs: u64) -> (i32, String) {
    if args.is_empty() {
        return (-1, String::new());
    }
    let mut command = Command::new(args[0]);
    command.args(&args[1..]);
    run_capture(&mut command, timeout_secs)
}

pub fn run_capture(command: &mut Command, timeout_secs: u64) -> (i32, String) {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    hidden(command);

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => return (-1, err.to_string()),
    };
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_thread = thread::spawn(move || {
        let mut buffer = String::new();
        if let Some(mut pipe) = stdout {
            let _ = pipe.read_to_string(&mut buffer);
        }
        buffer
    });
    let err_thread = thread::spawn(move || {
        let mut buffer = String::new();
        if let Some(mut pipe) = stderr {
            let _ = pipe.read_to_string(&mut buffer);
        }
        buffer
    });

    let deadline = Instant::now() + Duration::from_secs(timeout_secs.max(1));
    let mut status = -1;
    loop {
        match child.try_wait() {
            Ok(Some(finished)) => {
                status = finished.code().unwrap_or(-1);
                break;
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    status = -1;
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => break,
        }
    }
    let mut text = out_thread.join().unwrap_or_default();
    text.push_str(&err_thread.join().unwrap_or_default());
    (status, text)
}

/// `YYYY-MM-DD HH:MM:SS` in UTC (the log banner only needs a readable stamp).
pub fn timestamp() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (now / 86_400) as i64;
    let seconds = now % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}",
        seconds / 3600,
        (seconds % 3600) / 60,
        seconds % 60
    )
}

fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Ask for elevation and restart the app (`runas`). Returns true when the
/// elevated copy was launched, so the caller can exit quietly.
pub fn elevate_and_restart() -> bool {
    #[cfg(windows)]
    {
        if std::env::var("AV2R_SKIP_ELEVATION").is_ok() || is_admin() {
            return false;
        }
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        let to_wide = |text: &str| -> Vec<u16> {
            OsStr::new(text).encode_wide().chain(Some(0)).collect()
        };
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        let exe_w = to_wide(&exe.to_string_lossy());
        let verb = to_wide("runas");
        let params = to_wide("");
        let result = unsafe {
            windows_sys::Win32::UI::Shell::ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                exe_w.as_ptr(),
                params.as_ptr(),
                std::ptr::null(),
                1,
            )
        };
        result as isize > 32
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Open a URL in the default browser. Returns true when Windows accepted it.
pub fn open_url(url: &str) -> bool {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        let to_wide = |text: &str| -> Vec<u16> {
            OsStr::new(text).encode_wide().chain(Some(0)).collect()
        };
        let verb = to_wide("open");
        let target = to_wide(url);
        let result = unsafe {
            windows_sys::Win32::UI::Shell::ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            )
        };
        result as isize > 32
    }
    #[cfg(not(windows))]
    {
        let _ = url;
        false
    }
}

/// Hide the console window when the executable is started from a terminal.
/// Primary monitor work area (taskbar excluded) in egui points.
#[cfg(windows)]
pub fn work_area_points() -> Option<(f32, f32, f32, f32)> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETWORKAREA};
    unsafe {
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let ok = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            &mut rect as *mut RECT as *mut std::ffi::c_void,
            0,
        );
        if ok == 0 {
            return None;
        }
        let dpi = GetDpiForSystem();
        let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
        Some((
            rect.left as f32 / scale,
            rect.top as f32 / scale,
            (rect.right - rect.left) as f32 / scale,
            (rect.bottom - rect.top) as f32 / scale,
        ))
    }
}

#[cfg(not(windows))]
pub fn work_area_points() -> Option<(f32, f32, f32, f32)> {
    None
}
/// Ask DWM for Windows 11 style rounded corners on the frameless window.
#[cfg(windows)]
pub fn enable_round_corners(title: &str) -> bool {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW;
    // DWMWA_WINDOW_CORNER_PREFERENCE = 33, DWMWCP_ROUND = 2.
    const CORNER_PREFERENCE: u32 = 33;
    const ROUND: i32 = 2;
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), win::wide(title).as_ptr());
        if hwnd.is_null() {
            return false;
        }
        DwmSetWindowAttribute(
            hwnd,
            CORNER_PREFERENCE,
            &ROUND as *const i32 as *const std::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        ) == 0
    }
}

#[cfg(not(windows))]
pub fn enable_round_corners(_title: &str) -> bool {
    false
}
pub fn hide_console() {
    #[cfg(windows)]
    unsafe {
        let window = windows_sys::Win32::System::Console::GetConsoleWindow();
        if !window.is_null() {
            windows_sys::Win32::System::Console::FreeConsole();
        }
    }
}

/// `taskkill /F /IM <image>` — used to clear orphans from a previous run.
pub fn taskkill(image: &str) {
    let _ = run_hidden(&["taskkill", "/F", "/IM", image], 5);
}
