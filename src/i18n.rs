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

/// Aviso vindo de um núcleo nosso: traduz a frase e mantém o prefixo e o código do erro.
pub fn core_message(message: &str) -> String {
    let (prefix, body) = ["Xbox 360: ", "Xbox: "]
        .iter()
        .find_map(|p| message.strip_prefix(p).map(|rest| (*p, rest)))
        .unwrap_or(("", message));
    let code = body.find("(0x").and_then(|i| {
        let code = &body[i + 1..][..body[i + 1..].find(')')?];
        Some((body.replacen(code, "{}", 1), code))
    });
    match code {
        Some((template, code)) => format!("{prefix}{}", text(&template, &[&code])),
        None => format!("{prefix}{}", tr(body)),
    }
}

/// Nome e explicação de uma opção do Xenia Edge; `@Categoria` dá o nome da categoria.
/// Em inglês o próprio emulador já traz o texto.
pub fn xenia(key: &str) -> Option<(&'static str, &'static str)> {
    static OPTIONS: OnceLock<HashMap<&'static str, [&'static str; 4]>> = OnceLock::new();
    let first = match current() {
        Language::Portuguese => 0,
        Language::Spanish => 2,
        Language::English => return None,
    };
    let fields = OPTIONS
        .get_or_init(|| {
            include_str!("../assets/locales/xenia.txt")
                .lines()
                .filter(|line| !line.starts_with('#'))
                .filter_map(|line| {
                    let mut f = line.split('|').map(str::trim);
                    Some((f.next()?, [f.next()?, f.next()?, f.next()?, f.next()?]))
                })
                .collect()
        })
        .get(key)?;
    Some((fields[first], fields[first + 1]))
}

#[cfg(test)]
pub static LANGUAGE_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_messages_keep_prefix_and_code() {
        let _guard = LANGUAGE_TEST.lock().unwrap();
        set_language(LanguageChoice::English);
        assert_eq!(core_message("Xbox 360: O jogo terminou."), "Xbox 360: The game ended.");
        assert_eq!(core_message("O jogo não abriu (0x80000001)."), "The game did not open (0x80000001).");
        assert_eq!(core_message("Xbox: unknown"), "Xbox: unknown");
        set_language(LanguageChoice::Portuguese);
    }

    #[test]
    fn every_xenia_option_and_category_is_translated() {
        let _guard = LANGUAGE_TEST.lock().unwrap();
        let template: toml_edit::DocumentMut = include_str!("../assets/xenia-edge.config.toml").trim_start_matches('\u{feff}').parse().unwrap();
        fn visit(table: &toml_edit::Table, prefix: &str) {
            for (name, item) in table.iter() {
                if let Some(nested) = item.as_table() {
                    let full = if prefix.is_empty() { name.to_owned() } else { format!("{prefix}.{name}") };
                    assert!(xenia(&format!("@{full}")).is_some_and(|(n, _)| !n.is_empty()), "categoria {full}");
                    visit(nested, &full);
                } else {
                    assert!(xenia(name).is_some_and(|(n, h)| !n.is_empty() && !h.is_empty()), "opção {name}");
                }
            }
        }
        for language in [LanguageChoice::Spanish, LanguageChoice::Portuguese] {
            set_language(language);
            visit(template.as_table(), "");
        }
    }

    /// Todo texto fixo passado a tr()/text() existe nos catálogos.
    #[test]
    fn interface_texts_are_in_the_catalogues() {
        let en: HashMap<String, String> = toml::from_str(include_str!("../assets/locales/en.toml")).unwrap();
        fn sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() { sources(&path, out) } else if path.extension().is_some_and(|e| e == "rs") { out.push(path) }
            }
        }
        let mut files = vec![];
        sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let mut missing = vec![];
        for file in files {
            let code = std::fs::read_to_string(&file).unwrap();
            let code = code.split("#[cfg(test)]").next().unwrap();
            for call in ["tr(\"", "localized(\"", "i18n::text(\""] {
                for (at, _) in code.match_indices(call) {
                    let before = code[..at].chars().next_back().unwrap_or(' ');
                    if before.is_alphanumeric() || before == '_' { continue }
                    let rest = &code[at + call.len()..];
                    let key = &rest[..rest.find('"').unwrap()];
                    if !en.contains_key(&key.replace("\\n", "\n")) { missing.push(format!("{}: {key}", file.display())) }
                }
            }
        }
        for system in crate::systems::SYSTEMS { if system.maker == "Vários" && !en.contains_key("Vários") { missing.push("Vários".into()) } }
        assert!(missing.is_empty(), "sem tradução: {missing:#?}");
    }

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
