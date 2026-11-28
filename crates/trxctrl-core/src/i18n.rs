//! Translations (spec chapter 12).
//!
//! Language files use a simple subset of the Fluent syntax:
//!
//! ```text
//! # comment
//! language-name = Deutsch
//! status-running = Läuft
//! profile-copy = Kopie von { $name }
//! ```
//!
//! English and German are built in. Additional languages – or corrections
//! to the built-in ones – can be placed as `<code>.ftl` into
//! `<config dir>/TrxCtrl/locales/` without changing the program (spec L-4).
//! Missing keys fall back to English (spec L-2).

use std::collections::HashMap;
use std::path::PathBuf;

const BUILTIN: &[(&str, &str)] =
    &[("en", include_str!("../locales/en.ftl")), ("de", include_str!("../locales/de.ftl"))];

pub const DEFAULT_LANGUAGE: &str = "en";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageInfo {
    pub code: String,
    /// Name of the language in that language (`language-name`).
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct I18n {
    code: String,
    messages: HashMap<String, String>,
    fallback: HashMap<String, String>,
}

impl I18n {
    /// Load a language; unknown codes give English.
    pub fn new(code: &str) -> I18n {
        let code = code.trim().to_ascii_lowercase();
        let fallback = load(DEFAULT_LANGUAGE);
        let messages = if code == DEFAULT_LANGUAGE { fallback.clone() } else { load(&code) };
        I18n { code, messages, fallback }
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    /// Translated text for `key`; the key itself if it is unknown.
    pub fn t<'a>(&'a self, key: &'a str) -> &'a str {
        self.messages.get(key).or_else(|| self.fallback.get(key)).map(String::as_str).unwrap_or(key)
    }

    /// All texts of this language (missing ones in English), e.g. for the web page.
    pub fn all(&self) -> HashMap<String, String> {
        let mut m = self.fallback.clone();
        m.extend(self.messages.iter().map(|(k, v)| (k.clone(), v.clone())));
        m
    }

    /// Translated text with arguments: `{ $name }` is replaced by the value of `name`.
    pub fn tf(&self, key: &str, args: &[(&str, &str)]) -> String {
        let mut text = self.t(key).to_string();
        for (name, value) in args {
            for pattern in [format!("{{ ${name} }}"), format!("{{${name}}}")] {
                text = text.replace(&pattern, value);
            }
        }
        text
    }

    /// All available languages: built-in plus files in the locales directory.
    pub fn available() -> Vec<LanguageInfo> {
        let mut codes: Vec<String> = BUILTIN.iter().map(|(c, _)| c.to_string()).collect();
        if let Some(dir) = external_dir() {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for e in entries.flatten() {
                    let p = e.path();
                    if p.extension().is_some_and(|x| x == "ftl") {
                        if let Some(stem) = p.file_stem() {
                            let c = stem.to_string_lossy().to_ascii_lowercase();
                            if !codes.contains(&c) {
                                codes.push(c);
                            }
                        }
                    }
                }
            }
        }
        codes
            .into_iter()
            .map(|code| {
                let name = load(&code).get("language-name").cloned().unwrap_or_else(|| code.clone());
                LanguageInfo { code, name }
            })
            .collect()
    }
}

fn external_dir() -> Option<PathBuf> {
    crate::paths::config_dir().map(|d| d.join("locales"))
}

/// Built-in messages of `code`, overridden by an external file if present.
fn load(code: &str) -> HashMap<String, String> {
    let mut map = BUILTIN.iter().find(|(c, _)| *c == code).map(|(_, src)| parse(src)).unwrap_or_default();
    if let Some(dir) = external_dir() {
        if let Ok(src) = std::fs::read_to_string(dir.join(format!("{code}.ftl"))) {
            map.extend(parse(&src));
        }
    }
    map
}

/// Parse `key = value` lines. Indented lines continue the previous value.
pub fn parse(src: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut last: Option<String> = None;
    for line in src.lines() {
        if line.trim_start().starts_with('#') || line.trim().is_empty() {
            last = None;
            continue;
        }
        if line.starts_with([' ', '\t']) {
            if let Some(k) = &last {
                let v: &mut String = map.entry(k.clone()).or_default();
                if !v.is_empty() {
                    v.push('\n');
                }
                v.push_str(line.trim());
            }
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let k = k.trim().to_string();
            map.insert(k.clone(), v.trim().to_string());
            last = Some(k);
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_languages_have_the_same_keys() {
        let en = parse(BUILTIN[0].1);
        for (code, src) in &BUILTIN[1..] {
            let other = parse(src);
            let mut missing: Vec<_> = en.keys().filter(|k| !other.contains_key(*k)).collect();
            missing.sort();
            assert!(missing.is_empty(), "{code}: missing {missing:?}");
            let mut extra: Vec<_> = other.keys().filter(|k| !en.contains_key(*k)).collect();
            extra.sort();
            assert!(extra.is_empty(), "{code}: unknown keys {extra:?}");
        }
    }

    #[test]
    fn lookup_and_arguments() {
        let src = "# c\nhello = Hallo { $name }!\nmulti = first\n  second\n";
        let m = parse(src);
        assert_eq!(m["multi"], "first\nsecond");
        let i = I18n { code: "x".into(), messages: m, fallback: HashMap::new() };
        assert_eq!(i.tf("hello", &[("name", "Welt")]), "Hallo Welt!");
        assert_eq!(i.t("unknown-key"), "unknown-key");
    }

    #[test]
    fn fallback_to_english() {
        let de = I18n::new("de");
        assert_eq!(de.t("language-name"), "Deutsch");
        let xx = I18n::new("xx");
        assert_eq!(xx.t("language-name"), "English");
    }
}
