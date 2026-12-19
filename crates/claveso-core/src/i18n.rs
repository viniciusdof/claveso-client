//! Interface languages and translated text shared by every frontend.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Language the interface is shown in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Locale {
    /// English.
    #[default]
    #[serde(rename = "en")]
    En,
    /// Brazilian Portuguese.
    #[serde(rename = "pt-BR")]
    PtBr,
}

impl Locale {
    /// Every supported language, in display order.
    pub const ALL: [Self; 2] = [Self::En, Self::PtBr];

    /// Returns the BCP 47 id stored in `config.toml`.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::PtBr => "pt-BR",
        }
    }

    /// Returns the language's own name, shown untranslated in pickers.
    #[must_use]
    pub const fn native_name(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::PtBr => "Português (Brasil)",
        }
    }

    /// Picks the first supported language from OS preferences such as `pt_BR.UTF-8` or `en-US`.
    #[must_use]
    pub fn negotiate<I>(preferences: I) -> Option<Self>
    where
        I: IntoIterator,
        I::Item: AsRef<str>,
    {
        preferences.into_iter().find_map(|tag| {
            let tag = normalize(tag.as_ref());
            Self::ALL
                .into_iter()
                .find(|locale| locale.id().eq_ignore_ascii_case(&tag))
                .or_else(|| {
                    Self::ALL
                        .into_iter()
                        .find(|locale| primary(locale.id()).eq_ignore_ascii_case(primary(&tag)))
                })
        })
    }

    /// Looks up `key`, falling back to English and then to the key itself.
    #[must_use]
    pub fn t(self, key: &str) -> Text {
        Text {
            template: rust_i18n::t!(key, locale = self.id()).into_owned(),
            args: Vec::new(),
        }
    }

    /// Looks up the `key.one` or `key.other` plural form and fills `%{count}`.
    #[must_use]
    pub fn count(self, key: &str, count: impl fmt::Display) -> Text {
        let count = count.to_string();
        let form = if count == "1" { "one" } else { "other" };
        self.t(&format!("{key}.{form}")).arg("count", count)
    }
}

fn normalize(tag: &str) -> String {
    let end = tag.find(['.', '@']).unwrap_or(tag.len());
    tag[..end].trim().replace('_', "-")
}

fn primary(tag: &str) -> &str {
    tag.split('-').next().unwrap_or(tag)
}

/// Translated template whose `%{name}` placeholders are filled once, so values never expand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    template: String,
    args: Vec<(String, String)>,
}

impl Text {
    /// Fills the `%{name}` placeholder with `value`.
    #[must_use]
    pub fn arg(mut self, name: &str, value: impl fmt::Display) -> Self {
        self.args.push((name.to_owned(), value.to_string()));
        self
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut rest = self.template.as_str();
        while let Some(start) = rest.find("%{") {
            let Some(length) = rest[start..].find('}') else {
                break;
            };
            let name = &rest[start + 2..start + length];
            f.write_str(&rest[..start])?;
            match self.args.iter().rev().find(|(arg, _)| arg == name) {
                Some((_, value)) => f.write_str(value)?,
                None => f.write_str(&rest[start..=start + length])?,
            }
            rest = &rest[start + length + 1..];
        }
        f.write_str(rest)
    }
}

impl From<Text> for String {
    fn from(text: Text) -> Self {
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use super::*;

    fn keys(locale: Locale) -> BTreeSet<String> {
        crate::_rust_i18n_backend()
            .messages_for_locale(locale.id())
            .unwrap_or_default()
            .into_iter()
            .map(|(key, _)| key.into_owned())
            .collect()
    }

    fn sources(dir: &Path, found: &mut Vec<(String, String)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                sources(&path, found);
            } else if path.extension().is_some_and(|ext| ext == "rs")
                && let Ok(text) = std::fs::read_to_string(&path)
            {
                found.push((path.display().to_string(), text));
            }
        }
    }

    fn used_keys() -> BTreeSet<(String, String)> {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files = Vec::new();
        sources(&crates, &mut files);
        let mut used = BTreeSet::new();
        for (path, text) in files {
            if path.ends_with("i18n.rs") {
                continue;
            }
            for (call, plural) in [(".t(\"", false), (".count(\"", true)] {
                for (at, _) in text.match_indices(call) {
                    let rest = &text[at + call.len()..];
                    let Some(end) = rest.find('"') else { continue };
                    let key = &rest[..end];
                    if plural {
                        used.insert((path.clone(), format!("{key}.one")));
                        used.insert((path.clone(), format!("{key}.other")));
                    } else {
                        used.insert((path.clone(), key.to_owned()));
                    }
                }
            }
        }
        used
    }

    #[test]
    fn every_locale_translates_the_same_keys() {
        let english = keys(Locale::En);
        assert!(!english.is_empty());
        for locale in Locale::ALL {
            let translated = keys(locale);
            let missing: Vec<_> = english.difference(&translated).collect();
            let extra: Vec<_> = translated.difference(&english).collect();
            assert!(missing.is_empty(), "{} lacks {missing:?}", locale.id());
            assert!(extra.is_empty(), "{} has unknown {extra:?}", locale.id());
        }
    }

    #[test]
    fn every_key_in_use_is_translated() {
        let english = keys(Locale::En);
        let used = used_keys();
        assert!(!used.is_empty());
        let unknown: Vec<_> = used
            .into_iter()
            .filter(|(_, key)| !english.contains(key))
            .collect();
        assert!(unknown.is_empty(), "untranslated keys: {unknown:?}");
    }

    #[test]
    fn os_preferences_pick_the_best_supported_locale() {
        let pick = |tags: &[&str]| Locale::negotiate(tags.iter().copied());
        assert_eq!(pick(&["pt_BR.UTF-8"]), Some(Locale::PtBr));
        assert_eq!(pick(&["pt-PT"]), Some(Locale::PtBr));
        assert_eq!(pick(&["en-US", "pt-BR"]), Some(Locale::En));
        assert_eq!(pick(&["de-DE", "pt"]), Some(Locale::PtBr));
        assert_eq!(pick(&["en_GB@euro"]), Some(Locale::En));
        assert_eq!(pick(&["de", "C", "POSIX", ""]), None);
        assert_eq!(pick(&[]), None);
    }

    #[test]
    fn placeholders_are_filled_once() {
        let text = Text {
            template: "Delete %{name}? %{missing} <%{count}>".to_owned(),
            args: Vec::new(),
        };
        let filled = text.arg("name", "%{count}").arg("count", 2);
        assert_eq!(filled.to_string(), "Delete %{count}? %{missing} <2>");
    }

    #[test]
    fn counts_pick_the_plural_form() {
        for locale in Locale::ALL {
            let one = locale
                .count("settings.pending_listens", 1_usize)
                .to_string();
            let many = locale.count("settings.pending_listens", 2_i64).to_string();
            assert!(one.starts_with("1 ") && many.starts_with("2 ") && one != many);
        }
    }

    #[test]
    fn locale_ids_roundtrip_through_serde() -> Result<(), serde_json::Error> {
        for locale in Locale::ALL {
            let json = serde_json::to_string(&locale)?;
            assert_eq!(json, format!("\"{}\"", locale.id()));
            assert_eq!(serde_json::from_str::<Locale>(&json)?, locale);
        }
        assert!(serde_json::from_str::<Locale>("\"xx\"").is_err());
        Ok(())
    }

    #[test]
    fn translations_follow_the_locale() {
        assert_eq!(Locale::En.t("settings.language").to_string(), "Language");
        assert_eq!(Locale::PtBr.t("settings.language").to_string(), "Idioma");
        assert_eq!(
            Locale::PtBr
                .t("settings.language_system")
                .arg("language", Locale::En.native_name())
                .to_string(),
            "Sistema (English)"
        );
    }
}
