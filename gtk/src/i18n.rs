//! Translations. The files in `data/i18n` are the upstream app's (Slang JSON,
//! copied by `packaging/update-translations.sh`); `gtk-en.json` holds the
//! strings only this app has, in English.
//!
//! A key is the path into the JSON (`sendTab.title`). List items are
//! `key.0`, `key.1`, …; plural forms are `key.one`, `key.other`. Values may
//! link to other keys (`@:general.off`) and take `{name}` parameters.

use include_dir::{Dir, include_dir};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{LazyLock, RwLock};

static FILES: Dir = include_dir!("$CARGO_MANIFEST_DIR/data/i18n");

/// Locale code (the file name) and the language's own name, as upstream
/// lists them.
pub const LOCALES: [(&str, &str); 59] = [
    ("en", "English"),
    ("ar", "العربية"),
    ("az", "Azərbaycanca"),
    ("be", "Беларуская"),
    ("bg", "Български"),
    ("bn", "বাংলা"),
    ("ca", "Català"),
    ("cs", "Česky"),
    ("da", "Dansk"),
    ("de", "Deutsch"),
    ("el", "Ελληνικά"),
    ("et", "Eesti keel"),
    ("eu", "Euskara"),
    ("fa", "فارسی"),
    ("fi", "Suomi"),
    ("fr", "Français"),
    ("ga", "Gaeilge"),
    ("gl", "Galego"),
    ("gu", "ગુજરાતી"),
    ("he", "עברית"),
    ("hi", "हिन्दी"),
    ("hu", "Magyar"),
    ("hy", "Հայերեն"),
    ("id", "Bahasa Indonesia"),
    ("it", "Italiano"),
    ("ja", "日本語"),
    ("km", "ភាសាខ្មែរ"),
    ("ko", "한국어"),
    ("ky", "Кыргызча"),
    ("lo", "ລາວ"),
    ("ml", "മലയാളം"),
    ("mn", "Монгол"),
    ("ms", "Bahasa Melayu"),
    ("ne", "नेपाली"),
    ("nl", "Nederlands"),
    ("pl", "Polski"),
    ("ro", "Română"),
    ("ru", "Русский"),
    ("si", "සිංහල"),
    ("sk", "Slovenčina"),
    ("sl", "Slovenščina"),
    ("sr", "Srpski (latinica)"),
    ("sv", "Svenska"),
    ("ta", "தமிழ்"),
    ("th", "ไทย"),
    ("tr", "Türkçe"),
    ("uk", "Українська"),
    ("ur", "اردو"),
    ("uz", "Oʻzbekcha"),
    ("vi", "Tiếng Việt"),
    ("en-IN", "English (India)"),
    ("es-ES", "Español"),
    ("fil-PH", "Filipino"),
    ("pt-BR", "Português (Brasil)"),
    ("pt-PT", "Português (Portugal)"),
    ("sr-Cyrl", "Српски (ћирилица)"),
    ("zh-CN", "简体中文"),
    ("zh-HK", "繁體中文 (香港)"),
    ("zh-TW", "繁體中文 (台灣)"),
];

const RIGHT_TO_LEFT: [&str; 4] = ["ar", "fa", "he", "ur"];

type Catalog = HashMap<String, String>;

struct State {
    locale: &'static str,
    current: Catalog,
    english: Catalog,
}

static STATE: LazyLock<RwLock<State>> = LazyLock::new(|| {
    let mut english = load("en");
    english.extend(load("gtk-en"));
    RwLock::new(State {
        locale: "en",
        current: Catalog::new(),
        english,
    })
});

/// Slang puts modifiers behind a key: `minutesUnit(plural, param=m)`.
fn plain_key(key: &str) -> &str {
    key.split('(').next().unwrap_or(key)
}

fn flatten(prefix: &str, value: &Value, out: &mut Catalog) {
    let join = |part: &str| match prefix.is_empty() {
        true => part.to_string(),
        false => format!("{prefix}.{part}"),
    };
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                // "@info" entries are notes for translators.
                if !key.starts_with('@') {
                    flatten(&join(plain_key(key)), value, out);
                }
            }
        }
        Value::Array(items) => {
            for (index, value) in items.iter().enumerate() {
                flatten(&join(&index.to_string()), value, out);
            }
        }
        Value::String(text) => {
            out.insert(prefix.to_string(), text.clone());
        }
        _ => {}
    }
}

fn load(name: &str) -> Catalog {
    let mut catalog = Catalog::new();
    let parsed = FILES
        .get_file(format!("{name}.json"))
        .and_then(|file| serde_json::from_slice::<Value>(file.contents()).ok());
    match parsed {
        Some(value) => flatten("", &value, &mut catalog),
        None => tracing::warn!("No translation file for {name}"),
    }
    catalog
}

/// The locale for the system's language list (`glib::language_names`:
/// `sk_SK.UTF-8`, `sk_SK`, `sk`, `C`), English when nothing matches.
pub fn match_locale<S: AsRef<str>>(names: &[S]) -> &'static str {
    for name in names {
        let name = name.as_ref();
        let name = name.split(['.', '@']).next().unwrap_or(name);
        let wanted = name.replace('_', "-").to_lowercase();
        if wanted.is_empty() || wanted == "c" || wanted == "posix" {
            continue;
        }
        if let Some((code, _)) = LOCALES
            .iter()
            .find(|(code, _)| code.to_lowercase() == wanted)
        {
            return code;
        }
        let language = wanted.split('-').next().unwrap_or(&wanted);
        let same_language = |code: &str| code.to_lowercase().split('-').next() == Some(language);
        if let Some((code, _)) = LOCALES.iter().find(|(code, _)| same_language(code)) {
            return code;
        }
    }
    "en"
}

/// Switches the language: a code of `LOCALES`, or `None` for the system's.
pub fn set_locale(code: Option<&str>) {
    let locale = match code.and_then(|code| LOCALES.iter().find(|(known, _)| *known == code)) {
        Some((code, _)) => code,
        None => {
            let names: Vec<String> = gtk::glib::language_names()
                .iter()
                .map(|name| name.to_string())
                .collect();
            match_locale(&names)
        }
    };
    let current = match locale {
        "en" => Catalog::new(),
        _ => load(locale),
    };
    let mut state = STATE
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    state.locale = locale;
    state.current = current;
}

/// The active locale code.
pub fn locale() -> &'static str {
    STATE
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .locale
}

pub fn is_right_to_left() -> bool {
    RIGHT_TO_LEFT.contains(&locale())
}

impl State {
    fn raw(&self, key: &str) -> Option<&str> {
        self.current
            .get(key)
            .or_else(|| self.english.get(key))
            .map(String::as_str)
    }

    /// The text of a key with its `@:links` replaced.
    fn text(&self, key: &str, depth: u8) -> Option<String> {
        let raw = self.raw(key)?;
        if depth > 4 || !raw.contains("@:") {
            return Some(raw.to_string());
        }
        let parent = key.rsplit_once('.').map(|(parent, _)| parent).unwrap_or("");
        let mut out = String::new();
        let mut rest = raw;
        while let Some(at) = rest.find("@:") {
            out.push_str(&rest[..at]);
            let link = &rest[at + 2..];
            let end = link
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_'))
                .unwrap_or(link.len());
            // A sentence's full stop is not part of the path.
            let path = link[..end].trim_end_matches('.');
            let target = match path.strip_prefix('.') {
                Some(sibling) => format!("{parent}.{sibling}"),
                None => path.to_string(),
            };
            // A link to a plural stands for its general form.
            let linked = self
                .text(&target, depth + 1)
                .or_else(|| self.text(&format!("{target}.other"), depth + 1));
            match linked {
                Some(text) => out.push_str(&text),
                None => out.push_str(&rest[at..at + 2 + path.len()]),
            }
            rest = &link[path.len()..];
        }
        out.push_str(rest);
        Some(out)
    }
}

/// The translation of `key`; the key itself when it is unknown.
pub fn tr(key: &str) -> String {
    let state = STATE
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    state.text(key, 0).unwrap_or_else(|| {
        tracing::warn!("Missing translation: {key}");
        key.to_string()
    })
}

/// `tr` with `{name}` parameters filled in.
pub fn tr_args(key: &str, args: &[(&str, &str)]) -> String {
    let mut text = tr(key);
    for (name, value) in args {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text
}

/// The plural form of `key` for `count` (`key.one`, `key.two`, `key.other`),
/// with `{n}` filled in. The files only use these three forms.
pub fn tr_plural(key: &str, count: usize) -> String {
    let form = {
        let state = STATE
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let wanted = match count {
            0 => "zero",
            1 => "one",
            2 => "two",
            _ => "other",
        };
        match state.raw(&format!("{key}.{wanted}")) {
            Some(_) => wanted,
            None => "other",
        }
    };
    tr_args(&format!("{key}.{form}"), &[("n", &count.to_string())])
}

/// The items of a list (`key.0`, `key.1`, …).
pub fn tr_list(key: &str) -> Vec<String> {
    let state = STATE
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    (0..)
        .map_while(|index| state.text(&format!("{key}.{index}"), 0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_locale_has_a_file_that_parses() {
        for (code, _) in LOCALES {
            assert!(!load(code).is_empty(), "{code}");
        }
        let files = FILES.files().count();
        assert_eq!(files, LOCALES.len() + 1, "a file without a LOCALES entry");
    }

    #[test]
    fn links_parameters_plurals_and_lists() {
        assert_eq!(tr("receiveTab.quickSave.off"), "Off");
        assert_eq!(tr("settingsTab.receive.requirePin"), "Require PIN");
        assert_eq!(
            tr_args("sendTab.selection.files", &[("files", "3")]),
            "Files: 3"
        );
        assert_eq!(
            tr_plural("receivePage.subTitle", 1),
            "wants to send you a file"
        );
        assert_eq!(
            tr_plural("receivePage.subTitle", 4),
            "wants to send you 4 files"
        );
        assert_eq!(tr_list("aboutPage.description").len(), 2);
        assert_eq!(tr("progressPage.remainingTime.hours"), "{h}h {m}m");
        assert_eq!(tr("no.such.key"), "no.such.key");
    }

    #[test]
    fn system_locales_are_matched() {
        assert_eq!(match_locale(&["sk_SK.UTF-8", "sk_SK", "sk", "C"]), "sk");
        assert_eq!(match_locale(&["pt_BR.UTF-8"]), "pt-BR");
        assert_eq!(match_locale(&["es_MX"]), "es-ES");
        assert_eq!(match_locale(&["zh_TW"]), "zh-TW");
        assert_eq!(match_locale(&["C", "POSIX"]), "en");
        assert_eq!(match_locale(&["xx_YY"]), "en");
    }

    /// Every key the sources pass to `tr*("…")` exists in English.
    #[test]
    fn used_keys_exist() {
        let state = STATE.read().unwrap();
        let mut missing = Vec::new();
        for entry in walkdir::WalkDir::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src")) {
            let entry = entry.unwrap();
            if entry.path().extension().is_none_or(|ext| ext != "rs")
                || entry.path().ends_with("i18n.rs")
            {
                continue;
            }
            let source = std::fs::read_to_string(entry.path()).unwrap();
            for call in ["tr", "tr_args", "tr_plural", "tr_list"] {
                let open = format!("{call}(");
                for (at, _) in source.match_indices(&open) {
                    // Not `from_str(` and the like.
                    let before = source[..at].chars().next_back();
                    if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    // A literal key, possibly on the next line.
                    let Some(rest) = source[at + open.len()..].trim_start().strip_prefix('"')
                    else {
                        continue;
                    };
                    let key = &rest[..rest.find('"').unwrap()];
                    let found = match call {
                        "tr_plural" => state.raw(&format!("{key}.other")).is_some(),
                        "tr_list" => state.raw(&format!("{key}.0")).is_some(),
                        _ => state.raw(key).is_some(),
                    };
                    if !found {
                        missing.push(format!("{}: {key}", entry.path().display()));
                    }
                }
            }
        }
        assert!(missing.is_empty(), "{missing:#?}");
    }
}
