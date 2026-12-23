//! One-time import of the settings of the former Flutter app, so that an
//! update keeps the device name, the identity (other devices' favorites keep
//! matching) and the favorites.
//!
//! The Flutter app kept everything in `shared_preferences.json` below
//! `$XDG_DATA_HOME/org.localsend.localsend_app`, keys prefixed with
//! `flutter.ls_`.

use crate::config::{DeviceKind, QuickSave, SendMode, Settings};
use crate::identity::Identity;
use crate::store::Favorite;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

pub struct Imported {
    pub settings: Settings,
    pub identity: Option<Identity>,
    pub favorites: Vec<Favorite>,
    /// The preferences are from a version before 1.18: its "What's new"
    /// was never shown.
    pub whats_new: bool,
}

pub fn flutter_preferences_path() -> Option<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| dirs::home_dir().map(|home| home.join(".local/share")))?;
    Some(
        data.join("org.localsend.localsend_app")
            .join("shared_preferences.json"),
    )
}

/// Reads the Flutter app's preferences; `None` when there are none or they
/// cannot be parsed.
pub fn import(path: &Path) -> Option<Imported> {
    let text = std::fs::read_to_string(path).ok()?;
    let Value::Object(prefs) = serde_json::from_str::<Value>(&text).ok()? else {
        return None;
    };
    Some(import_from(&prefs))
}

fn import_from(prefs: &Map<String, Value>) -> Imported {
    let get = |key: &str| prefs.get(&format!("flutter.ls_{key}"));
    let string = |key: &str| get(key).and_then(Value::as_str).map(str::to_string);
    let boolean = |key: &str| get(key).and_then(Value::as_bool);
    let strings = |key: &str| {
        get(key).and_then(Value::as_array).map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
    };

    let mut settings = Settings::default();
    if let Some(alias) = string("alias").filter(|alias| !alias.trim().is_empty()) {
        settings.alias = alias;
    }
    if let Some(port) = get("port")
        .and_then(Value::as_u64)
        .and_then(|port| u16::try_from(port).ok())
    {
        settings.port = port;
    }
    if let Some(group) = string("multicast_group") {
        settings.multicast_group = group;
    }
    // Storage version 3 (1.18) turned encryption back on for everyone: it no
    // longer slows transfers down. Older preferences get the same.
    let version = get("version").and_then(Value::as_u64).unwrap_or(1);
    if let Some(https) = boolean("https")
        && version >= 3
    {
        settings.https = https;
    }
    if let Some(destination) = string("destination").filter(|path| !path.is_empty()) {
        settings.destination = Some(PathBuf::from(destination));
    }
    settings.quick_save = match get("quick_save") {
        Some(Value::String(mode)) if mode == "on" => QuickSave::On,
        Some(Value::String(mode)) if mode == "off" => QuickSave::Off,
        Some(Value::Bool(true)) => QuickSave::On,
        // "paired", and what the upstream app migrates everything else to.
        _ => QuickSave::Favorites,
    };
    if let Some(pin) = string("receive_pin") {
        settings.receive_pin = pin;
    }
    settings.auto_finish = boolean("auto_finish").unwrap_or(settings.auto_finish);
    settings.minimize_to_tray = boolean("minimize_to_tray").unwrap_or(settings.minimize_to_tray);
    settings.save_to_history = boolean("save_to_history").unwrap_or(settings.save_to_history);
    settings.verify_checksums = boolean("verify_checksums").unwrap_or(settings.verify_checksums);
    settings.create_checksums = boolean("create_checksums").unwrap_or(settings.create_checksums);
    settings.share_via_link_auto_accept =
        boolean("share_via_link_auto_accept").unwrap_or(settings.share_via_link_auto_accept);
    settings.receive_via_link_auto_accept =
        boolean("receive_via_link_auto_accept").unwrap_or(settings.receive_via_link_auto_accept);
    settings.device_type = match string("device_type").as_deref() {
        Some("mobile") => DeviceKind::Mobile,
        Some("web") => DeviceKind::Web,
        Some("headless") => DeviceKind::Headless,
        Some("server") => DeviceKind::Server,
        _ => DeviceKind::Desktop,
    };
    if let Some(model) = string("device_model").filter(|model| !model.is_empty()) {
        settings.device_model = model;
    }
    if let Some(timeout) = get("timeout").and_then(Value::as_u64) {
        settings.discovery_timeout_ms = timeout;
    }
    settings.locale =
        string("locale").filter(|code| crate::i18n::LOCALES.iter().any(|(known, _)| known == code));
    settings.advanced = boolean("advanced_settings").unwrap_or(settings.advanced);
    settings.save_window_size =
        boolean("save_window_placement").unwrap_or(settings.save_window_size);
    settings.network_whitelist = strings("network_whitelist").unwrap_or_default();
    settings.network_blacklist = strings("network_blacklist").unwrap_or_default();
    settings.send_mode = match string("send_mode").as_deref() {
        Some("multiple") => SendMode::Multiple,
        _ => SendMode::Single,
    };

    let identity = string("security_context")
        .and_then(|json| serde_json::from_str::<Value>(&json).ok())
        .and_then(|context| {
            let cert = context.get("certificate")?.as_str()?;
            let key = context.get("privateKey")?.as_str()?;
            Identity::from_pem(&format!("{cert}\n{key}")).ok()
        });

    let favorites = strings("favorites")
        .unwrap_or_default()
        .iter()
        .filter_map(|json| serde_json::from_str::<Value>(json).ok())
        .filter_map(|favorite| {
            Some(Favorite {
                id: favorite.get("id")?.as_str()?.to_string(),
                fingerprint: favorite.get("fingerprint")?.as_str()?.to_string(),
                ip: favorite.get("ip")?.as_str()?.to_string(),
                port: u16::try_from(favorite.get("port")?.as_u64()?).ok()?,
                alias: favorite.get("alias")?.as_str()?.to_string(),
                custom_alias: favorite
                    .get("customAlias")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            })
        })
        .collect();

    Imported {
        settings,
        identity,
        favorites,
        whats_new: get("whats_new").is_none(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_the_flutter_preferences() {
        let prefs: Value = serde_json::json!({
            "flutter.ls_alias": "Smart Pear",
            "flutter.ls_port": 53318,
            "flutter.ls_version": 4,
            "flutter.ls_https": false,
            "flutter.ls_locale": "pt-BR",
            "flutter.ls_whats_new": "1.18.0",
            "flutter.ls_quick_save": "paired",
            "flutter.ls_device_type": "headless",
            "flutter.ls_network_blacklist": ["10.*"],
            "flutter.ls_favorites": [
                "{\"id\":\"x\",\"fingerprint\":\"FP\",\"ip\":\"192.168.0.2\",\"port\":53317,\"alias\":\"Phone\",\"customAlias\":true}",
                "not json"
            ],
        });
        let imported = import_from(prefs.as_object().unwrap());
        assert_eq!(imported.settings.alias, "Smart Pear");
        assert_eq!(imported.settings.port, 53318);
        assert!(!imported.settings.https);
        assert_eq!(imported.settings.quick_save, QuickSave::Favorites);
        assert_eq!(imported.settings.device_type, DeviceKind::Headless);
        assert_eq!(
            imported.settings.network_blacklist,
            vec!["10.*".to_string()]
        );
        assert_eq!(imported.favorites.len(), 1);
        assert!(imported.favorites[0].custom_alias);
        assert!(imported.identity.is_none());
        assert_eq!(imported.settings.locale.as_deref(), Some("pt-BR"));
        assert!(!imported.whats_new);
    }

    /// Preferences from before 1.18 are brought to what 1.18 migrated them to.
    #[test]
    fn old_preferences_get_the_new_defaults() {
        let prefs: Value = serde_json::json!({
            "flutter.ls_https": false,
            "flutter.ls_quick_save": false,
            "flutter.ls_quick_save_from_favorites": false,
            "flutter.ls_locale": "xx",
        });
        let imported = import_from(prefs.as_object().unwrap());
        assert!(imported.settings.https);
        assert_eq!(imported.settings.quick_save, QuickSave::Favorites);
        assert_eq!(imported.settings.locale, None);
        assert!(imported.whats_new);
    }
}
