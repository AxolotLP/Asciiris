//! Interface texts. Every language is a file in `lang/`, English comes first and is the fallback.
use std::path::PathBuf;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

macro_rules! texts {
    ($($key:ident)*) => {
        pub struct Texts { $(pub $key: String),* }

        impl Texts {
            /// Reads `key = text` lines, "\n" stands for a line break
            fn parse(file: &str) -> Self {
                let get = |key: &str| {
                    file.lines()
                        .filter_map(|l| l.split_once(" = "))
                        .find(|(k, _)| *k == key)
                        .unwrap_or_else(|| panic!("missing text: {key}"))
                        .1
                        .replace("\\n", "\n")
                };
                Self { $($key: get(stringify!($key))),* }
            }

            #[cfg(test)]
            fn all(&self) -> Vec<(&'static str, &str)> {
                vec![$((stringify!($key), self.$key.as_str())),*]
            }
        }
    };
}

texts! {
    language columns columns_hint charset cs_standard cs_detailed cs_blocks cs_binary
    cs_own color c_original c_bw c_green c_amber c_own shade
    background black white brightness contrast reset_hint auto invert
    show_original reset copy_text preview cancel open release copied
    err_save filter_all source test_picture open_video videos starting size
    mirror cam_on cam_off cam_hint photo record record_stop saving
    saved_as fullscreen setup_text setup_ok setup_failed err_source err_camera retry
    menu_add menu_added
}

/// Code, native name, texts
pub const LANGUAGES: [(&str, &str, &str); 20] = [
    ("en", "English", include_str!("../lang/en.txt")),
    ("de", "Deutsch", include_str!("../lang/de.txt")),
    ("fr", "Français", include_str!("../lang/fr.txt")),
    ("es", "Español", include_str!("../lang/es.txt")),
    ("it", "Italiano", include_str!("../lang/it.txt")),
    ("pt", "Português", include_str!("../lang/pt.txt")),
    ("nl", "Nederlands", include_str!("../lang/nl.txt")),
    ("pl", "Polski", include_str!("../lang/pl.txt")),
    ("ro", "Română", include_str!("../lang/ro.txt")),
    ("cs", "Čeština", include_str!("../lang/cs.txt")),
    ("hu", "Magyar", include_str!("../lang/hu.txt")),
    ("sv", "Svenska", include_str!("../lang/sv.txt")),
    ("da", "Dansk", include_str!("../lang/da.txt")),
    ("nb", "Norsk", include_str!("../lang/nb.txt")),
    ("fi", "Suomi", include_str!("../lang/fi.txt")),
    ("el", "Ελληνικά", include_str!("../lang/el.txt")),
    ("uk", "Українська", include_str!("../lang/uk.txt")),
    ("ru", "Русский", include_str!("../lang/ru.txt")),
    ("bg", "Български", include_str!("../lang/bg.txt")),
    ("tr", "Türkçe", include_str!("../lang/tr.txt")),
];

static ALL: LazyLock<Vec<Texts>> =
    LazyLock::new(|| LANGUAGES.iter().map(|l| Texts::parse(l.2)).collect());
static CURRENT: AtomicUsize = AtomicUsize::new(0);

/// Texts of the selected language
pub fn texts() -> &'static Texts {
    &ALL[CURRENT.load(Relaxed)]
}

pub fn current() -> usize {
    CURRENT.load(Relaxed)
}

pub fn set(index: usize) {
    CURRENT.store(index.min(LANGUAGES.len() - 1), Relaxed);
}

fn find(locale: &str) -> Option<usize> {
    let code = locale.trim().split(['_', '-', '.', '@']).next()?;
    let code = if matches!(code, "no" | "nn") {
        "nb"
    } else {
        code
    };
    LANGUAGES.iter().position(|l| l.0 == code)
}

fn file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(std::env::home_dir()?.join(".config")))?;
    Some(base.join("asciiris/language"))
}

/// Uses the saved language, otherwise the one of the system
pub fn load() {
    let saved = file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|s| find(&s));
    let system = || {
        let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()))?;
        find(&locale)
    };
    set(saved.or_else(system).unwrap_or(0));
}

pub fn save() {
    if let Some(f) = file() {
        // Not being able to remember the language is no reason to bother the user
        _ = f.parent().map(std::fs::create_dir_all);
        _ = std::fs::write(f, LANGUAGES[current()].0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete() {
        let marks = |s: &str| ["{name}", "\n"].map(|m| s.matches(m).count());
        for (lang, texts) in LANGUAGES.iter().zip(ALL.iter()) {
            assert_eq!(lang.2.lines().count(), texts.all().len(), "{}", lang.0);
            for ((key, text), (_, english)) in texts.all().iter().zip(ALL[0].all()) {
                assert!(!text.trim().is_empty(), "{} {key}", lang.0);
                assert_eq!(marks(text), marks(english), "{} {key}", lang.0);
            }
        }
    }

    #[test]
    fn locales() {
        let code = |l| find(l).map(|i| LANGUAGES[i].0);
        assert_eq!(code("de_AT.UTF-8"), Some("de"));
        assert_eq!(code("en-GB\n"), Some("en"));
        assert_eq!(code("C.UTF-8"), None);
    }
}
