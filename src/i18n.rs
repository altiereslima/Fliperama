use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LanguageChoice {
    #[default]
    System,
    Portuguese,
    English,
    Spanish,
}

impl LanguageChoice {
    pub const ALL: [Self; 4] = [Self::System, Self::Portuguese, Self::English, Self::Spanish];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => tr("Idioma do sistema"),
            Self::Portuguese => "Português (Brasil)",
            Self::English => "English",
            Self::Spanish => "Español",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Portuguese,
    English,
    Spanish,
}

impl Language {
    pub fn libretro_id(self) -> u32 {
        match self {
            Self::Portuguese => crate::libretro::ffi::LANGUAGE_PORTUGUESE_BRAZIL,
            Self::English => 0,
            Self::Spanish => 3,
        }
    }
}

static ACTIVE: AtomicU8 = AtomicU8::new(Language::Portuguese as u8);
static ENGLISH: OnceLock<HashMap<String, String>> = OnceLock::new();
static SPANISH: OnceLock<HashMap<String, String>> = OnceLock::new();

fn system_language() -> Language {
    #[cfg(windows)]
    {
        // A parte primária do LANGID agrupa as variantes regionais do Windows.
        let lang_id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
        match lang_id & 0x03ff {
            0x16 => Language::Portuguese,
            0x0a => Language::Spanish,
            _ => Language::English,
        }
    }
    #[cfg(not(windows))]
    {
        Language::English
    }
}

pub fn set_language(choice: LanguageChoice) {
    let language = match choice {
        LanguageChoice::System => system_language(),
        LanguageChoice::Portuguese => Language::Portuguese,
        LanguageChoice::English => Language::English,
        LanguageChoice::Spanish => Language::Spanish,
    };
    ACTIVE.store(language as u8, Ordering::Relaxed);
}

pub fn current() -> Language {
    match ACTIVE.load(Ordering::Relaxed) {
        code if code == Language::English as u8 => Language::English,
        code if code == Language::Spanish as u8 => Language::Spanish,
        _ => Language::Portuguese,
    }
}

pub fn tr(text: &str) -> &str {
    let (catalog, data) = match current() {
        Language::Portuguese => return text,
        Language::English => (&ENGLISH, include_str!("../assets/locales/en.toml")),
        Language::Spanish => (&SPANISH, include_str!("../assets/locales/es.toml")),
    };
    catalog
        .get_or_init(|| toml::from_str(data).expect("catálogo de interface inválido"))
        .get(text)
        .map(String::as_str)
        .unwrap_or(text)
}

pub fn text(template: &str, values: &[&dyn std::fmt::Display]) -> String {
    let mut parts = tr(template).split("{}");
    let mut result = parts.next().unwrap_or_default().to_owned();
    for (part, value) in parts.zip(values) {
        use std::fmt::Write;
        let _ = write!(result, "{value}");
        result.push_str(part);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogues_share_keys_and_placeholder_counts() {
        let en: HashMap<String, String> = toml::from_str(include_str!("../assets/locales/en.toml")).unwrap();
        let es: HashMap<String, String> = toml::from_str(include_str!("../assets/locales/es.toml")).unwrap();
        assert_eq!(en.len(), es.len());
        for (key, translation) in en {
            for text in [&translation, &es[&key]] {
                assert_eq!(text.matches("{}").count(), key.matches("{}").count(), "{key}");
            }
        }
    }
}
