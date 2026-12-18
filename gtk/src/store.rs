//! Machine-written JSON files: `favorites.json` and `history.json`.

use crate::util;
use anyhow::Context;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// A device the user marked as favorite. Favorites are probed by address on
/// every scan, and Quick Save can be limited to them.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Favorite {
    pub id: String,
    /// Certificate fingerprint; empty for a favorite added by address that
    /// has not been reached yet.
    pub fingerprint: String,
    pub ip: String,
    pub port: u16,
    pub alias: String,
    /// The alias was entered by the user, so it is not replaced by the
    /// device's own alias.
    #[serde(default)]
    pub custom_alias: bool,
}

/// A received file or message.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct HistoryEntry {
    pub id: String,
    /// The file name, or the text of a message.
    pub file_name: String,
    pub path: Option<PathBuf>,
    #[serde(default)]
    pub is_message: bool,
    pub file_size: u64,
    pub sender_alias: String,
    /// Seconds since the Unix epoch.
    pub timestamp: i64,
}

/// Maximum number of history entries kept.
const MAX_HISTORY: usize = 200;

/// A JSON list persisted in one file.
pub struct JsonList<T> {
    path: PathBuf,
    pub items: Vec<T>,
}

impl<T: Serialize + DeserializeOwned> JsonList<T> {
    pub fn load(dir: &Path, name: &str) -> anyhow::Result<Self> {
        let path = dir.join(name);
        let items = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text)
                .with_context(|| format!("Invalid file: {}", path.display()))?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(err) => return Err(err).context(format!("Could not read {}", path.display())),
        };
        Ok(Self { path, items })
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let text = serde_json::to_string_pretty(&self.items)?;
        util::write_atomic(&self.path, text.as_bytes())
            .with_context(|| format!("Could not write {}", self.path.display()))
    }
}

impl JsonList<Favorite> {
    pub fn by_fingerprint(&self, fingerprint: &str) -> Option<&Favorite> {
        self.items.iter().find(|favorite| {
            !favorite.fingerprint.is_empty() && favorite.fingerprint == fingerprint
        })
    }

    pub fn contains_fingerprint(&self, fingerprint: &str) -> bool {
        self.by_fingerprint(fingerprint).is_some()
    }
}

impl JsonList<HistoryEntry> {
    /// Adds an entry at the top, dropping the oldest beyond the limit.
    pub fn push(&mut self, entry: HistoryEntry) {
        self.items.insert(0, entry);
        self.items.truncate(MAX_HISTORY);
    }
}

pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn favorites_round_trip() {
        let dir = std::env::temp_dir().join(format!("localsend-gtk-store-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut list = JsonList::<Favorite>::load(&dir, "favorites.json").unwrap();
        assert!(list.items.is_empty());
        list.items.push(Favorite {
            id: "1".into(),
            fingerprint: "AB".into(),
            ip: "192.168.1.2".into(),
            port: 53317,
            alias: "Phone".into(),
            custom_alias: false,
        });
        list.save().unwrap();
        let list = JsonList::<Favorite>::load(&dir, "favorites.json").unwrap();
        assert!(list.contains_fingerprint("AB"));
        assert!(!list.contains_fingerprint(""));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
