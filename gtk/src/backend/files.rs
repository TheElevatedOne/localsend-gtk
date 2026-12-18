//! Turning the selection into protocol-v2 file offers.

use bytes::Bytes;
use localsend::model::transfer::{FileDto, FileMetadata};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;

/// Largest text sent as a message (embedded in the request as a preview).
/// Longer text is sent as a `.txt` file instead.
pub const MAX_MESSAGE_BYTES: usize = 64_000;

/// One entry of the send selection.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// A file, or a directory that is sent with everything inside.
    Path(PathBuf),
    /// A text message.
    Text(String),
}

impl Item {
    pub fn label(&self) -> String {
        match self {
            Item::Path(path) => path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string()),
            Item::Text(text) => {
                let line = text.lines().next().unwrap_or("");
                let mut short: String = line.chars().take(60).collect();
                if short.len() < text.len() {
                    short.push('…');
                }
                short
            }
        }
    }
}

/// Where the content of an outgoing file comes from.
#[derive(Clone)]
pub enum FileSource {
    Path(PathBuf),
    Bytes(Bytes),
}

/// The files of a transfer, keyed by file ID, in a stable order.
#[derive(Clone, Default)]
pub struct Offer {
    pub files: HashMap<String, FileDto>,
    pub sources: HashMap<String, FileSource>,
    pub order: Vec<String>,
    /// Paths that could not be read, with the reason.
    pub skipped: Vec<(PathBuf, String)>,
}

impl Offer {
    /// A single text whose content travels in the request itself.
    pub fn is_message(&self) -> bool {
        self.files.len() == 1 && self.files.values().all(|file| file.preview.is_some())
    }

    fn push(&mut self, file: FileDto, source: FileSource) {
        self.order.push(file.id.clone());
        self.sources.insert(file.id.clone(), source);
        self.files.insert(file.id.clone(), file);
    }
}

/// Expands the selection: directories recursively (file names then carry the
/// directory, rooted at the selected folder), texts as messages.
pub fn build_offer(items: &[Item]) -> Offer {
    let mut offer = Offer::default();
    for item in items {
        match item {
            Item::Text(text) => {
                let id = uuid::Uuid::new_v4().to_string();
                let preview = (text.len() <= MAX_MESSAGE_BYTES).then(|| text.clone());
                offer.push(
                    FileDto {
                        id: id.clone(),
                        file_name: format!("{id}.txt"),
                        size: text.len() as u64,
                        file_type: "text/plain".to_string(),
                        sha256: None,
                        preview,
                        metadata: None,
                    },
                    FileSource::Bytes(Bytes::from(text.clone().into_bytes())),
                );
            }
            Item::Path(path) => {
                for collected in collect_path(path) {
                    let (path, file_name) = match collected {
                        Ok(collected) => collected,
                        Err(skipped) => {
                            offer.skipped.push(skipped);
                            continue;
                        }
                    };
                    let metadata = match std::fs::metadata(&path) {
                        Ok(metadata) if metadata.is_file() => metadata,
                        Ok(_) => {
                            offer.skipped.push((path, "not a regular file".to_string()));
                            continue;
                        }
                        Err(err) => {
                            offer.skipped.push((path, err.to_string()));
                            continue;
                        }
                    };
                    let id = uuid::Uuid::new_v4().to_string();
                    offer.push(
                        FileDto {
                            id: id.clone(),
                            file_name,
                            size: metadata.len(),
                            file_type: mime_guess::from_path(&path)
                                .first_or_octet_stream()
                                .to_string(),
                            sha256: None,
                            preview: None,
                            metadata: FileMetadata::from_fs_metadata(&metadata),
                        },
                        FileSource::Path(path),
                    );
                }
            }
        }
    }
    // A text among other files is a file like any other: the receiver only
    // shows a message for a request that is a single text.
    if offer.files.len() > 1 {
        for file in offer.files.values_mut() {
            file.preview = None;
        }
    }
    offer
}

type CollectedPath = Result<(PathBuf, String), (PathBuf, String)>;

/// Expands a file or directory into local paths and protocol-v2 file names.
/// Directory names include the selected root so receivers can reconstruct it.
fn collect_path(path: &Path) -> Vec<CollectedPath> {
    let metadata = match path.metadata() {
        Ok(metadata) => metadata,
        Err(error) => return vec![Err((path.to_path_buf(), error.to_string()))],
    };
    if metadata.is_file() {
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "unnamed".to_string());
        return vec![Ok((path.to_path_buf(), file_name))];
    }
    if !metadata.is_dir() {
        return vec![Err((
            path.to_path_buf(),
            "not a regular file or directory".to_string(),
        ))];
    }
    let root_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .or_else(|| {
            path.canonicalize()
                .ok()?
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
        });
    let Some(root_name) = root_name else {
        return vec![Err((
            path.to_path_buf(),
            "directory has no transferable name".to_string(),
        ))];
    };

    WalkDir::new(path)
        .min_depth(1)
        .sort_by_file_name()
        .into_iter()
        .filter_map(|entry| match entry {
            Ok(entry) if entry.file_type().is_file() => {
                let relative = match entry.path().strip_prefix(path) {
                    Ok(relative) => relative,
                    Err(error) => {
                        return Some(Err((entry.path().to_path_buf(), error.to_string())));
                    }
                };
                let file_name = std::iter::once(root_name.clone())
                    .chain(
                        relative
                            .components()
                            .filter_map(|component| match component {
                                Component::Normal(name) => {
                                    Some(name.to_string_lossy().into_owned())
                                }
                                _ => None,
                            }),
                    )
                    .collect::<Vec<_>>()
                    .join("/");
                Some(Ok((entry.path().to_path_buf(), file_name)))
            }
            Ok(_) => None,
            Err(error) => Some(Err((
                error.path().unwrap_or(path).to_path_buf(),
                error.to_string(),
            ))),
        })
        .collect()
}

/// The total size of the selection, without building the offer.
pub fn selection_size(items: &[Item]) -> u64 {
    items
        .iter()
        .map(|item| match item {
            Item::Text(text) => text.len() as u64,
            Item::Path(path) if path.is_dir() => WalkDir::new(path)
                .into_iter()
                .filter_map(Result::ok)
                .filter(|entry| entry.file_type().is_file())
                .filter_map(|entry| entry.metadata().ok())
                .map(|metadata| metadata.len())
                .sum(),
            Item::Path(path) => std::fs::metadata(path)
                .map(|metadata| metadata.len())
                .unwrap_or(0),
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_a_directory_with_its_root() {
        let base = std::env::temp_dir().join(format!("localsend-gtk-offer-{}", std::process::id()));
        let root = base.join("Album");
        std::fs::create_dir_all(root.join("raw")).unwrap();
        std::fs::write(root.join("a.jpg"), "aa").unwrap();
        std::fs::write(root.join("raw").join("b.cr2"), "bbb").unwrap();

        let offer = build_offer(&[Item::Path(root.clone())]);
        let mut names: Vec<&str> = offer
            .files
            .values()
            .map(|file| file.file_name.as_str())
            .collect();
        names.sort();
        assert_eq!(names, ["Album/a.jpg", "Album/raw/b.cr2"]);
        assert_eq!(offer.files.values().map(|file| file.size).sum::<u64>(), 5);
        assert_eq!(selection_size(&[Item::Path(root)]), 5);
        assert!(!offer.is_message());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_single_short_text_is_a_message() {
        let offer = build_offer(&[Item::Text("hello".into())]);
        assert!(offer.is_message());
        let offer = build_offer(&[Item::Text("a".repeat(MAX_MESSAGE_BYTES + 1))]);
        assert!(!offer.is_message());
        let offer = build_offer(&[Item::Text("one".into()), Item::Text("two".into())]);
        assert!(!offer.is_message());
        assert_eq!(offer.files.len(), 2);
    }
}
