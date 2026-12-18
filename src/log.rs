//! Log file, console tee and the in-memory app log buffer.

use std::collections::VecDeque;
use std::fs::File;
use std::io::Write;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};

use crate::state::{log_file, LOG_TOTAL_LINES};

pub const LOG_BUFFER_MAX: usize = 5000;

static LOG_BUFFER: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
static LOG_HANDLE: Mutex<Option<File>> = Mutex::new(None);
static STARTED: OnceLock<()> = OnceLock::new();

/// Open `assets/app.log` (truncated) and print the banner.
pub fn open() {
    STARTED.get_or_init(|| {
        if let Ok(file) = File::create(log_file()) {
            let mut handle = file;
            let _ = writeln!(handle, "{}", "=".repeat(62));
            let _ = writeln!(
                handle,
                "  Auto V2Ray Client  |  started {}",
                crate::sys::timestamp()
            );
            let _ = writeln!(handle, "{}", "=".repeat(62));
            let _ = handle.flush();
            *LOG_HANDLE.lock().unwrap() = Some(handle);
        }
    });
}

pub fn close() {
    let mut guard = LOG_HANDLE.lock().unwrap();
    if let Some(mut handle) = guard.take() {
        let _ = handle.flush();
    }
}

/// Writes a line to the log file only.
pub fn debug(msg: &str) {
    let mut guard = LOG_HANDLE.lock().unwrap();
    if let Some(handle) = guard.as_mut() {
        let _ = writeln!(handle, "{msg}");
        let _ = handle.flush();
    }
}

/// Writes a line to the console, the log file and the activity buffer.
pub fn line(msg: &str) {
    println!("{msg}");
    debug(msg);
    let mut buffer = LOG_BUFFER.lock().unwrap();
    for text in msg.split('\n') {
        if text.is_empty() {
            continue;
        }
        buffer.push_back(text.trim_end_matches('\r').to_string());
        LOG_TOTAL_LINES.fetch_add(1, Ordering::SeqCst);
    }
    while buffer.len() > LOG_BUFFER_MAX {
        buffer.pop_front();
    }
}

/// Snapshot the cursor and its new lines together, even as the buffer rolls over.
pub fn read_since(mark: usize, limit: usize) -> (usize, Vec<String>) {
    let buffer = LOG_BUFFER.lock().unwrap();
    let end = total();
    let count = end.saturating_sub(mark).min(limit);
    let start = buffer.len().saturating_sub(count);
    (end, buffer.range(start..).cloned().collect())
}

/// Monotonic count of lines ever written; use it as a mark with [`since`].
pub fn total() -> usize {
    LOG_TOTAL_LINES.load(Ordering::SeqCst)
}

/// Lines written after *mark* (from [`total`]), oldest first.
pub fn since(mark: usize) -> Vec<String> {
    read_since(mark, LOG_BUFFER_MAX).1
}

pub fn clear() {
    LOG_BUFFER.lock().unwrap().clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_only_returns_new_activity_after_rollover_and_clear() {
        let start = total();
        line(&"old\n".repeat(LOG_BUFFER_MAX));
        let (mark, lines) = read_since(start, 2);
        assert_eq!(lines, ["old", "old"]);
        line("new");
        let (mark, lines) = read_since(mark, 2);
        assert_eq!(lines, ["new"]);
        assert!(read_since(mark, 2).1.is_empty());
        clear();
        line("after clear");
        assert_eq!(read_since(mark, 2).1, ["after clear"]);
    }
}

/// `print!`-style macro that also feeds the activity log.
#[macro_export]
macro_rules! say {
    () => { $crate::log::line("") };
    ($($arg:tt)*) => { $crate::log::line(&format!($($arg)*)) };
}
