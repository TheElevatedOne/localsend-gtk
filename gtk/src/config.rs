//! `settings.toml`: the user's settings, written by the settings page.

use crate::util;
use anyhow::Context;
use localsend::model::discovery::DeviceType;
use localsend::multicast::{DEFAULT_MULTICAST_GROUP, DEFAULT_PORT};
use localsend::util::interface::InterfaceFilter;
use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const DEFAULT_WINDOW_SIZE: (i32, i32) = (940, 680);

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickSave {
    #[default]
    Off,
    /// Only requests from favorite devices are accepted automatically.
    Favorites,
    On,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SendMode {
    #[default]
    Single,
    Multiple,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Mobile,
    #[default]
    Desktop,
    Web,
    Headless,
    Server,
}

impl DeviceKind {
    pub const ALL: [DeviceKind; 5] = [
        Self::Mobile,
        Self::Desktop,
        Self::Web,
        Self::Headless,
        Self::Server,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Mobile => "Mobile",
            Self::Desktop => "Desktop",
            Self::Web => "Web",
            Self::Headless => "Headless",
            Self::Server => "Server",
        }
    }

    pub fn core(self) -> DeviceType {
        match self {
            Self::Mobile => DeviceType::Mobile,
            Self::Desktop => DeviceType::Desktop,
            Self::Web => DeviceType::Web,
            Self::Headless => DeviceType::Headless,
            Self::Server => DeviceType::Server,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Settings {
    /// Device name shown to other devices.
    pub alias: String,
    pub device_type: DeviceKind,
    pub device_model: String,

    /// Port of the HTTP server and of the multicast discovery.
    pub port: u16,
    pub multicast_group: String,
    /// Serve HTTPS with this device's certificate (and require client
    /// certificates). Off means plain HTTP.
    pub https: bool,
    /// Only use network interfaces with a matching address (`*` wildcards).
    pub network_whitelist: Vec<String>,
    /// Skip network interfaces with a matching address (`*` wildcards).
    pub network_blacklist: Vec<String>,
    /// Timeout of each register request of a device scan, in milliseconds.
    pub discovery_timeout_ms: u64,

    /// Where received files are saved; empty means the Downloads folder.
    pub destination: Option<PathBuf>,
    pub quick_save: QuickSave,
    /// PIN that senders have to enter; empty means none.
    pub receive_pin: String,
    /// Close the progress page when a transfer finishes.
    pub auto_finish: bool,
    pub save_to_history: bool,
    pub verify_checksums: bool,

    pub send_mode: SendMode,
    pub create_checksums: bool,
    pub share_via_link_auto_accept: bool,
    pub receive_via_link_auto_accept: bool,

    pub show_tray_icon: bool,
    /// Closing the window hides it to the tray instead of quitting.
    pub minimize_to_tray: bool,

    /// Language code of `i18n::LOCALES`; none means the system's language.
    pub locale: Option<String>,
    /// Show the settings most people never change.
    pub advanced: bool,
    /// Open the window with the size it had when it was closed.
    pub save_window_size: bool,
    pub window_width: i32,
    pub window_height: i32,
    pub window_maximized: bool,
    /// The version that last showed its "What's new"; empty on a first start.
    pub last_version: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            alias: util::random_alias(),
            device_type: DeviceKind::Desktop,
            device_model: "Linux".to_string(),
            port: DEFAULT_PORT,
            multicast_group: DEFAULT_MULTICAST_GROUP.to_string(),
            https: true,
            network_whitelist: Vec::new(),
            network_blacklist: Vec::new(),
            discovery_timeout_ms: 500,
            destination: None,
            // Like the other LocalSend apps since 1.18.
            quick_save: QuickSave::Favorites,
            receive_pin: String::new(),
            auto_finish: false,
            save_to_history: true,
            verify_checksums: true,
            send_mode: SendMode::Single,
            create_checksums: false,
            share_via_link_auto_accept: false,
            receive_via_link_auto_accept: false,
            show_tray_icon: true,
            minimize_to_tray: false,
            locale: None,
            advanced: false,
            save_window_size: true,
            window_width: DEFAULT_WINDOW_SIZE.0,
            window_height: DEFAULT_WINDOW_SIZE.1,
            window_maximized: false,
            last_version: String::new(),
        }
    }
}

impl Settings {
    /// Reads `settings.toml` in `dir`. A missing file yields `None`, so the
    /// caller can migrate or create the defaults.
    pub fn load(dir: &Path) -> anyhow::Result<Option<Self>> {
        let path = dir.join("settings.toml");
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let mut settings: Settings = toml::from_str(&text)
                    .with_context(|| format!("Invalid settings file: {}", path.display()))?;
                if settings.alias.trim().is_empty() {
                    settings.alias = util::random_alias();
                }
                Ok(Some(settings))
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(err).context(format!("Could not read {}", path.display())),
        }
    }

    pub fn save(&self, dir: &Path) -> anyhow::Result<()> {
        let path = dir.join("settings.toml");
        let text = toml::to_string_pretty(self)?;
        util::write_atomic(&path, text.as_bytes())
            .with_context(|| format!("Could not write {}", path.display()))
    }

    pub fn destination_dir(&self) -> PathBuf {
        match &self.destination {
            Some(path) if !path.as_os_str().is_empty() => path.clone(),
            _ => dirs::download_dir()
                .or_else(|| dirs::home_dir().map(|home| home.join("Downloads")))
                .unwrap_or_else(|| PathBuf::from(".")),
        }
    }

    pub fn multicast_group(&self) -> Ipv4Addr {
        self.multicast_group
            .trim()
            .parse()
            .unwrap_or(DEFAULT_MULTICAST_GROUP)
    }

    pub fn interface_filter(&self) -> InterfaceFilter {
        let list = |patterns: &Vec<String>| {
            let patterns: Vec<String> = patterns
                .iter()
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect();
            (!patterns.is_empty()).then_some(patterns)
        };
        InterfaceFilter {
            whitelist: list(&self.network_whitelist),
            blacklist: list(&self.network_blacklist),
        }
    }

    pub fn discovery_timeout(&self) -> Duration {
        Duration::from_millis(self.discovery_timeout_ms.clamp(100, 10_000))
    }

    pub fn pin(&self) -> Option<String> {
        let pin = self.receive_pin.trim();
        (!pin.is_empty()).then(|| pin.to_string())
    }

    /// Whether a change from `self` to `other` needs the server and the
    /// discovery to be restarted.
    pub fn network_differs(&self, other: &Settings) -> bool {
        self.alias != other.alias
            || self.device_type != other.device_type
            || self.device_model != other.device_model
            || self.port != other.port
            || self.multicast_group != other.multicast_group
            || self.https != other.https
            || self.network_whitelist != other.network_whitelist
            || self.network_blacklist != other.network_blacklist
            || self.discovery_timeout_ms != other.discovery_timeout_ms
            || self.receive_pin != other.receive_pin
            || self.verify_checksums != other.verify_checksums
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_missing_keys_with_defaults() {
        let settings: Settings =
            toml::from_str("alias = \"Desk\"\nport = 1234\nquick_save = \"favorites\"").unwrap();
        assert_eq!(settings.alias, "Desk");
        assert_eq!(settings.port, 1234);
        assert_eq!(settings.quick_save, QuickSave::Favorites);
        assert!(settings.https);
        assert_eq!(settings.multicast_group(), DEFAULT_MULTICAST_GROUP);
    }

    #[test]
    fn round_trips() {
        let settings = Settings::default();
        let text = toml::to_string_pretty(&settings).unwrap();
        assert_eq!(toml::from_str::<Settings>(&text).unwrap(), settings);
    }

    #[test]
    fn empty_filters_are_disabled() {
        let settings = Settings {
            network_whitelist: vec![" ".to_string()],
            network_blacklist: vec!["10.*".to_string()],
            ..Settings::default()
        };
        let filter = settings.interface_filter();
        assert!(filter.whitelist.is_none());
        assert_eq!(filter.blacklist, Some(vec!["10.*".to_string()]));
    }
}
