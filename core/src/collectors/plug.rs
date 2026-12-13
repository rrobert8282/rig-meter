//! A smart plug that measures what the PC draws at the wall, read over the local network.

use super::http;
use serde_json::Value;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(2);

pub struct Plug {
    url: String,
    agent: ureq::Agent,
}

impl Plug {
    /// `None` without a URL: there's no plug.
    pub fn new(url: &str) -> Option<Self> {
        (!url.is_empty()).then(|| Self {
            url: url.to_owned(),
            agent: http::agent(TIMEOUT),
        })
    }

    /// Watts right now, or `None` when the plug doesn't answer.
    pub fn read(&self) -> Option<f64> {
        parse(&http::get(&self.agent, &self.url).ok()?)
    }
}

/// The watts in a plug's status: `apower` from a Shelly (`power` from its first generation), or Tasmota's
/// `StatusSNS.ENERGY.Power`.
pub fn parse(text: &str) -> Option<f64> {
    let status: Value = serde_json::from_str(text).ok()?;
    ["/apower", "/power", "/StatusSNS/ENERGY/Power"]
        .iter()
        .find_map(|path| status.pointer(path)?.as_f64())
}
