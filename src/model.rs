//! Shared row model for the scan pool and the saved-config list.

use serde_json::{json, Value};

/// One config row: the parsed outbound plus its test results.
#[derive(Clone, Debug, Default)]
pub struct ConfigEntry {
    pub name: String,
    pub ob: Option<Value>,
    pub link: String,
    pub tcping_ms: Option<f64>,
    pub tcping_tested: bool,
    pub real_ms: Option<f64>,
    pub real_tested: bool,
    pub loss: Option<f64>,
    pub loss_tested: bool,
    pub yt_ms: Option<f64>,
    pub yt_ok: Option<bool>,
    pub yt_tested: bool,
    pub index: usize,
}

impl ConfigEntry {
    pub fn new(name: impl Into<String>, ob: Option<Value>, link: impl Into<String>) -> Self {
        ConfigEntry {
            name: name.into(),
            ob,
            link: link.into(),
            ..Default::default()
        }
    }

    /// Row used by the pool file and the saved-tests file.
    pub fn pool_json(&self) -> Value {
        json!({
            "link": self.link,
            "tcping_ms": self.tcping_ms,
            "tcping_tested": self.tcping_tested,
            "real_ms": self.real_ms,
            "loss": self.loss,
            "yt_ms": self.yt_ms,
            "yt_ok": self.yt_ok,
            "real_tested": self.real_tested,
            "loss_tested": self.loss_tested,
            "yt_tested": self.yt_tested,
        })
    }

    /// Entry stored in `saved_tests.json`, keyed by link.
    pub fn tests_json(&self) -> Value {
        json!({
            "tcping_ms": self.tcping_ms,
            "tcping_tested": self.tcping_tested,
            "real_ms": self.real_ms,
            "real_tested": self.real_tested,
            "loss": self.loss,
            "loss_tested": self.loss_tested,
            "yt_ms": self.yt_ms,
            "yt_ok": self.yt_ok,
            "yt_tested": self.yt_tested,
        })
    }

    /// Read test results from a `saved_tests.json` object.
    pub fn apply_tests_json(&mut self, data: &Value) {
        let get = |key: &str| data.get(key).and_then(|v| v.as_f64());
        let flag = |key: &str| data.get(key).and_then(|v| v.as_bool()).unwrap_or(false);
        self.tcping_ms = get("tcping_ms");
        self.tcping_tested = flag("tcping_tested");
        self.real_ms = get("real_ms");
        self.real_tested = flag("real_tested");
        self.loss = get("loss");
        self.loss_tested = flag("loss_tested");
        self.yt_ms = get("yt_ms");
        self.yt_ok = data.get("yt_ok").and_then(|v| v.as_bool());
        self.yt_tested = flag("yt_tested");
    }

    pub fn from_pool_json(entry: &Value) -> Option<ConfigEntry> {
        let link = entry.get("link").and_then(|v| v.as_str())?.to_string();
        if link.is_empty() || !link.contains("://") {
            return None;
        }
        let mut item = ConfigEntry {
            link,
            ..Default::default()
        };
        item.apply_tests_json(entry);
        Some(item)
    }

    /// The `(name, outbound, link)` tuple the test helpers take.
    pub fn server(&self) -> Server {
        (
            self.name.clone(),
            self.ob.clone().unwrap_or(Value::Null),
            self.link.clone(),
        )
    }
}

/// `(name, outbound, link)` — the shape every test/connect helper works with.
pub type Server = (String, Value, String);

/// A Vec of rows shared between the UI screen and whatever worker edits it.
pub type Entries = std::sync::Arc<std::sync::Mutex<Vec<ConfigEntry>>>;

pub fn entries(items: Vec<ConfigEntry>) -> Entries {
    std::sync::Arc::new(std::sync::Mutex::new(items))
}
