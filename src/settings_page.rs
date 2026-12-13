//! The Settings page.

use crate::ui::AppWindow;
use rig_core::config::{self, Config};
use rig_core::startup::Startup;

pub struct SettingsPage {
    /// `None` when Windows doesn't say where the `.exe` is.
    startup: Option<Startup>,
}

impl SettingsPage {
    pub fn new(startup: Option<Startup>) -> Self {
        Self { startup }
    }

    /// Read every time: it can also be switched off in Task Manager.
    pub fn show(&self, window: &AppWindow, config: &Config) {
        window.set_notifications(config.alerts.notifications);
        let enabled = self.startup.as_ref().is_some_and(Startup::is_enabled);
        window.set_launch_on_startup(enabled);
    }

    pub fn set_launch_on_startup(&self, window: &AppWindow, config: &Config, enabled: bool) {
        let result = match &self.startup {
            Some(startup) => startup.set_enabled(enabled).map_err(|err| err.to_string()),
            None => Err("the app's location is unknown".into()),
        };
        let note = result
            .err()
            .map(|err| format!("Couldn't change launch on startup: {err}"));
        window.set_settings_note(note.unwrap_or_default().into());
        self.show(window, config);
    }

    pub fn set_notifications(&self, window: &AppWindow, config: &mut Config, enabled: bool) {
        config.alerts.notifications = enabled;
        let saved = config::update(|config| config.alerts.notifications = enabled);
        let note = saved
            .err()
            .map(|err| format!("Couldn't save the setting: {err}"));
        window.set_settings_note(note.unwrap_or_default().into());
        self.show(window, config);
    }
}
