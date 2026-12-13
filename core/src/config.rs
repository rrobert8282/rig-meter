//! `config.toml` in the user's config folder (`%APPDATA%\rig-meter` on Windows), written with defaults on first run.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Display;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub agents: Agents,
    pub prices: Prices,
    pub sensors: Sensors,
    pub network: Network,
    pub power: Power,
    pub alerts: Alerts,
    pub ui: Ui,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Agents {
    pub claude_projects: PathBuf,
    pub qwen_usage: PathBuf,
    pub opencode_db: PathBuf,
    /// Runs the opencode-mcp helper makes in a sandbox, which never reach `opencode_db`.
    pub opencode_runs: PathBuf,
}

impl Default for Agents {
    fn default() -> Self {
        Self {
            claude_projects: r"\\wsl.localhost\Ubuntu\home\user\.claude\projects".into(),
            qwen_usage: r"\\wsl.localhost\Ubuntu\home\user\tools\qwen-mcp\usage.jsonl".into(),
            opencode_db: r"\\wsl.localhost\Ubuntu\home\user\.local\share\opencode\opencode.db"
                .into(),
            opencode_runs: r"\\wsl.localhost\Ubuntu\home\user\tools\opencode-mcp\usage.jsonl"
                .into(),
        }
    }
}

/// API prices per model id, which may leave out a date at its end. Models that aren't here have no cost.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prices(pub BTreeMap<String, Price>);

/// USD per million tokens.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Price {
    pub input: f64,
    pub cache_write: f64,
    pub cache_read: f64,
    pub output: f64,
}

/// As published in December 2026. Cache writes are the one-hour kind, the only one Claude Code uses here.
impl Default for Prices {
    fn default() -> Self {
        let price = |input, cache_write, cache_read, output| Price {
            input,
            cache_write,
            cache_read,
            output,
        };
        Self(BTreeMap::from([
            ("claude-fable-5-2".into(), price(8.0, 16.0, 0.2, 40.0)),
            ("claude-opus-5-5".into(), price(4.0, 8.0, 0.2, 20.0)),
            ("claude-sonnet-5-5".into(), price(2.0, 4.0, 0.1, 10.0)),
            ("claude-haiku-5-5".into(), price(0.1, 0.2, 0.01, 0.5)),
        ]))
    }
}

impl Prices {
    pub fn of(&self, model: &str) -> Option<&Price> {
        self.0
            .iter()
            .filter(|(id, _)| model.starts_with(id.as_str()))
            // "claude-opus-5" also starts "claude-opus-5-5".
            .max_by_key(|(id, _)| id.len())
            .map(|(_, price)| price)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sensors {
    pub lhm_url: String,
}

impl Default for Sensors {
    fn default() -> Self {
        Self {
            lhm_url: "http://localhost:8085/data.json".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Network {
    pub ping_targets: Vec<String>,
    /// 0 runs speed tests only on demand.
    pub speedtest_minutes: u32,
    /// 0 turns the speed alert off.
    pub plan_down_mbps: u32,
    pub plan_up_mbps: u32,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            ping_targets: vec!["gateway".into(), "1.1.1.1".into()],
            speedtest_minutes: 120,
            plan_down_mbps: 0,
            plan_up_mbps: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Power {
    /// A Shelly or Tasmota plug's status, e.g. `http://192.168.1.50/rpc/Switch.GetStatus?id=0`. Empty: no plug.
    pub plug_url: String,
    /// Everything but CPU and GPU: motherboard, RAM, drives, fans, PSU losses.
    pub baseline_watts: f64,
    pub price_per_kwh: f64,
    pub currency: String,
}

impl Default for Power {
    fn default() -> Self {
        Self {
            plug_url: String::new(),
            baseline_watts: 40.0,
            price_per_kwh: 0.0,
            currency: "USD".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Alerts {
    pub temp_c: f64,
    pub disk_free_pct: f64,
    pub packet_loss_pct: f64,
    /// How long a value must stay past its threshold before the alert shows.
    pub hold_seconds: u32,
    /// Also show them as Windows notifications.
    pub notifications: bool,
}

impl Default for Alerts {
    fn default() -> Self {
        Self {
            temp_c: 90.0,
            disk_free_pct: 10.0,
            packet_loss_pct: 2.0,
            hold_seconds: 30,
            notifications: true,
        }
    }
}

/// The look, switched in the sidebar.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ui {
    pub terminal: bool,
    pub scanlines: bool,
}

/// `%APPDATA%\rig-meter`: the config file and the database.
pub fn data_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("rig-meter"))
}

pub fn default_path() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join("config.toml"))
}

/// Reads the config at `path`, creating it with defaults when it doesn't exist yet.
/// Missing keys get their defaults and unknown keys are ignored, so old files keep working.
pub fn load_or_create(path: &Path) -> Result<Config, String> {
    match fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map_err(|err| describe(path, err)),
        Err(err) if err.kind() == ErrorKind::NotFound => {
            save(path, &Config::default())?;
            Ok(Config::default())
        }
        Err(err) => Err(describe(path, err)),
    }
}

/// Changes the saved config. A file that doesn't load is left as the user wrote it.
pub fn update(change: impl FnOnce(&mut Config)) -> Result<(), String> {
    let path = default_path().ok_or("No config folder found.")?;
    let mut config = load_or_create(&path)?;
    change(&mut config);
    save(&path, &config)
}

pub fn save(path: &Path, config: &Config) -> Result<(), String> {
    let text = toml::to_string_pretty(config).expect("a config always serializes");
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|err| describe(dir, err))?;
    }
    fs::write(path, text).map_err(|err| describe(path, err))
}

fn describe(path: &Path, err: impl Display) -> String {
    format!("{}: {err}", path.display())
}
