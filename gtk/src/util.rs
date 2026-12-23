//! Small helpers shared by the backend and the UI.

use localsend::util::filename;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    match unit {
        0 => format!("{bytes} B"),
        _ => format!("{value:.1} {}", UNITS[unit]),
    }
}

pub fn format_duration(duration: Duration) -> String {
    let secs = duration.as_secs();
    let (h, m, s) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Sanitizes a remote string for a single line: line breaks and tabs become
/// spaces, every other control character is removed.
pub fn single_line(s: &str) -> String {
    s.chars()
        .filter_map(|c| match c {
            '\t' | '\n' | '\r' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

/// Sanitizes a multi-line remote string: line breaks and tabs are kept
/// (`\r\n` and lone `\r` become `\n`), every other control character is removed.
pub fn multi_line(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push('\n');
            }
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Where a received file is written: `file_name` (untrusted, may carry the
/// directories of a folder transfer) below `dir`.
///
/// Every path segment is sanitized for the local filesystem and `.`/`..`
/// segments are dropped, so the result never leaves `dir`. Directories are
/// kept, like the other LocalSend apps do. A file that already exists is not
/// overwritten: ` (1)`, ` (2)`, … is appended before the extension.
pub fn receive_path(dir: &Path, file_name: &str) -> PathBuf {
    let rules = filename::Rules::current();
    let mut segments: Vec<String> = file_name
        .split(['/', '\\'])
        .filter(|segment| !segment.is_empty() && *segment != "." && *segment != "..")
        .map(|segment| filename::sanitize(segment, rules))
        .filter(|segment| !segment.is_empty())
        .collect();
    let name = segments.pop().unwrap_or_else(|| "unnamed".to_string());
    let parent = segments
        .iter()
        .fold(dir.to_path_buf(), |path, segment| path.join(segment));
    unique_path(&parent, &name)
}

/// A path in `dir` for `name` that does not exist yet, appending ` (1)`,
/// ` (2)`, … before the extension on collisions.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (name, String::new()),
    };
    (1..)
        .map(|i| dir.join(format!("{stem} ({i}){extension}")))
        .find(|candidate| !candidate.exists())
        .unwrap()
}

/// Estimates the transfer speed from cumulative byte counts, smoothed with an
/// exponential moving average.
pub struct SpeedMeter {
    last_bytes: u64,
    last_time: Instant,
    ema: f64,
}

impl SpeedMeter {
    pub fn new() -> Self {
        Self {
            last_bytes: 0,
            last_time: Instant::now(),
            ema: 0.0,
        }
    }

    pub fn update(&mut self, bytes_now: u64) -> f64 {
        let now = Instant::now();
        let dt = now.duration_since(self.last_time).as_secs_f64();
        if dt < 0.1 {
            return self.ema;
        }
        let instantaneous = bytes_now.saturating_sub(self.last_bytes) as f64 / dt;
        self.ema = match self.ema {
            0.0 => instantaneous,
            ema => ema * 0.7 + instantaneous * 0.3,
        };
        self.last_bytes = bytes_now;
        self.last_time = now;
        self.ema
    }
}

/// A random device name like "Cute Tomato", the way the other LocalSend
/// apps name a new installation, in the app's language.
pub fn random_alias() -> String {
    let adjectives = crate::i18n::tr_list("aliasGenerator.adjectives");
    let fruits = crate::i18n::tr_list("aliasGenerator.fruits");
    if adjectives.is_empty() || fruits.is_empty() {
        return "LocalSend".to_string();
    }
    let bytes = uuid::Uuid::new_v4().into_bytes();
    let adjective = &adjectives[usize::from(bytes[0]) % adjectives.len()];
    let fruit = &fruits[usize::from(bytes[1]) % fruits.len()];
    crate::i18n::tr_args(
        "aliasGenerator.combination",
        &[("adjective", adjective), ("fruit", fruit)],
    )
}

/// The system host name, without a `.local` suffix.
pub fn host_name() -> String {
    gtk::glib::host_name()
        .trim_end_matches(".local")
        .to_string()
}

/// The directory holding the app's files: `$XDG_CONFIG_HOME/localsend`, or
/// `~/.config/localsend`.
pub fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        // The XDG spec says to ignore relative paths.
        .filter(|path| path.is_absolute())
        .or_else(|| dirs::home_dir().map(|home| home.join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("localsend")
}

/// Writes `contents` to `path` through a temporary file, so a crash cannot
/// leave a truncated file behind.
pub fn write_atomic(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    std::fs::write(&temp, contents)?;
    std::fs::rename(&temp, path)
}

/// The last octet of an IPv4 address, shown as `#42` like the other apps.
pub fn hashtag(host: &str) -> Option<String> {
    let ip: std::net::Ipv4Addr = host.parse().ok()?;
    Some(format!("#{}", ip.octets()[3]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_folders_but_never_leaves_the_destination() {
        let dir =
            std::env::temp_dir().join(format!("localsend-gtk-receive-path-{}", std::process::id()));
        assert_eq!(
            receive_path(&dir, "photos/2026/cat.jpg"),
            dir.join("photos").join("2026").join("cat.jpg")
        );
        assert_eq!(
            receive_path(&dir, "../../etc/passwd"),
            dir.join("etc").join("passwd")
        );
        assert_eq!(
            receive_path(&dir, "/abs/file.txt"),
            dir.join("abs").join("file.txt")
        );
        assert_eq!(receive_path(&dir, ".."), dir.join("unnamed"));
    }

    #[test]
    fn appends_a_counter_on_collisions() {
        let dir = std::env::temp_dir().join(format!("localsend-gtk-unique-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        std::fs::write(dir.join("a (1).txt"), "x").unwrap();
        assert_eq!(unique_path(&dir, "a.txt"), dir.join("a (2).txt"));
        assert_eq!(unique_path(&dir, "b"), dir.join("b"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn formats_sizes_and_durations() {
        assert_eq!(format_bytes(999), "999 B");
        assert_eq!(format_bytes(1_500_000), "1.5 MB");
        assert_eq!(format_duration(Duration::from_secs(75)), "1:15");
        assert_eq!(format_duration(Duration::from_secs(3720)), "1h 2m");
    }

    #[test]
    fn sanitizes_remote_strings() {
        assert_eq!(single_line("a\r\nb\u{1b}[31m"), "a  b[31m");
        assert_eq!(multi_line("a\r\nb\rc"), "a\nb\nc");
    }

    #[test]
    fn hashtags_ipv4_only() {
        assert_eq!(hashtag("192.168.1.42").as_deref(), Some("#42"));
        assert_eq!(hashtag("fe80::1%3"), None);
    }
}

pub fn protocol_name(protocol: localsend::model::discovery::ProtocolType) -> &'static str {
    match protocol {
        localsend::model::discovery::ProtocolType::Https => "HTTPS",
        localsend::model::discovery::ProtocolType::Http => "HTTP",
    }
}

/// The time of day of a Unix timestamp, in the local time zone.
pub fn format_time(unix: i64) -> String {
    gtk::glib::DateTime::from_unix_local(unix)
        .and_then(|time| time.format("%H:%M:%S"))
        .map(|text| text.to_string())
        .unwrap_or_default()
}

pub fn unix_seconds(time: std::time::SystemTime) -> i64 {
    time.duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

/// What two devices compare to verify each other, the way the other
/// LocalSend apps compute it: both fingerprints sorted and joined (the
/// text), and the first 128 bits of its SHA-256 as 16 digits in the base of
/// the icon alphabet.
pub fn verification(own: &str, peer: &str, alphabet: usize) -> (String, Vec<usize>) {
    let mut fingerprints = [own, peer];
    fingerprints.sort_unstable();
    let combined = fingerprints.concat();
    let digest = localsend::crypto::hash::sha256(combined.as_bytes());
    let mut value = digest
        .iter()
        .take(16)
        .fold(0u128, |value, byte| (value << 8) | u128::from(*byte));
    let base = alphabet.max(2) as u128;
    let length = (128.0 * 2f64.ln() / (base as f64).ln()).ceil() as usize;
    let mut digits = vec![0; length];
    for digit in digits.iter_mut().rev() {
        *digit = (value % base) as usize;
        value /= base;
    }
    (combined, digits)
}

/// `name` with its base name replaced, keeping the folder and the extension:
/// `photos/a.jpg` with `7` is `photos/7.jpg`.
pub fn with_base_name(name: &str, base: &str) -> String {
    let (folder, file) = match name.rfind('/') {
        Some(at) => name.split_at(at + 1),
        None => ("", name),
    };
    let extension = match file.rfind('.') {
        Some(at) if at > 0 => &file[at..],
        _ => "",
    };
    format!("{folder}{base}{extension}")
}

/// The last component of a file name the sender gave (it may be a path).
pub fn base_name(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

#[cfg(test)]
mod parity_tests {
    use super::*;

    /// The values of an independent implementation of the upstream app's
    /// `fingerprintToIcons` (SHA-256, the first 128 bits in base 260).
    #[test]
    fn verification_matches_the_other_apps() {
        let (own, peer) = ("A".repeat(64), "B".repeat(64));
        let expected = vec![
            79, 192, 52, 147, 59, 43, 210, 221, 172, 249, 17, 13, 130, 110, 134, 165,
        ];
        let (combined, digits) = verification(&own, &peer, 260);
        assert_eq!(combined, format!("{own}{peer}"));
        assert_eq!(digits, expected);
        // Both sides compute the same, whoever is "own".
        assert_eq!(verification(&peer, &own, 260).1, expected);
    }

    #[test]
    fn base_names_keep_folder_and_extension() {
        assert_eq!(with_base_name("photos/a.jpg", "7"), "photos/7.jpg");
        assert_eq!(with_base_name("a.tar.gz", "x"), "x.gz");
        assert_eq!(with_base_name(".hidden", "x"), "x");
        assert_eq!(with_base_name("plain", "x"), "x");
        assert_eq!(base_name("a/b/c.txt"), "c.txt");
    }
}
