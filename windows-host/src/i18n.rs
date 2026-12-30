//! Localization support (English / Japanese) for the Windows host tray GUI.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    En,
    Ja,
}

impl Language {
    pub fn from_code(s: &str) -> Option<Self> {
        let normalized = s.trim().to_ascii_lowercase();
        match normalized.as_str() {
            "en" | "english" => Some(Self::En),
            "ja" | "jp" | "japanese" => Some(Self::Ja),
            _ if normalized.starts_with("en-") || normalized.starts_with("en_") => Some(Self::En),
            _ if normalized.starts_with("ja-") || normalized.starts_with("ja_") => Some(Self::Ja),
            _ => None,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Ja => "ja",
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Ja,
            _ => Self::En,
        }
    }

    fn to_u8(self) -> u8 {
        match self {
            Self::En => 0,
            Self::Ja => 1,
        }
    }

    #[cfg(windows)]
    pub fn detect_system() -> Self {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        const LANG_JAPANESE: u16 = 0x11;
        let lang_id = unsafe { GetUserDefaultUILanguage() };
        if (lang_id & 0x03FF) == LANG_JAPANESE {
            Self::Ja
        } else {
            Self::En
        }
    }

    #[cfg(not(windows))]
    pub fn detect_system() -> Self {
        for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(val) = std::env::var(var) {
                let lower = val.trim().to_ascii_lowercase();
                if lower.starts_with("ja") {
                    return Self::Ja;
                }
                if !lower.is_empty() && lower != "c" && lower != "posix" {
                    return Self::En;
                }
            }
        }
        Self::En
    }
}

static CURRENT_LANG: AtomicU8 = AtomicU8::new(0);

pub fn current_language() -> Language {
    Language::from_u8(CURRENT_LANG.load(Ordering::Acquire))
}

pub fn set_language(lang: Language) {
    CURRENT_LANG.store(lang.to_u8(), Ordering::Release);
}

pub fn language_config_path() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("Annex").join("language.txt")
}

pub fn load_language_from_path(path: &Path) -> Option<Language> {
    let content = std::fs::read_to_string(path).ok()?;
    Language::from_code(&content)
}

pub fn save_language_to_path(path: &Path, lang: Language) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, lang.code())
}

pub fn load_saved_language() -> Option<Language> {
    load_language_from_path(&language_config_path())
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn save_language(lang: Language) -> std::io::Result<()> {
    save_language_to_path(&language_config_path(), lang)
}

pub fn resolve_initial_language_with(
    cli: Option<Language>,
    env_val: Option<&str>,
    saved: Option<Language>,
    system: Language,
) -> Language {
    if let Some(lang) = cli {
        return lang;
    }
    if let Some(lang) = env_val.and_then(Language::from_code) {
        return lang;
    }
    if let Some(lang) = saved {
        return lang;
    }
    system
}

pub fn resolve_initial_language(cli: Option<Language>, env_val: Option<&str>) -> Language {
    resolve_initial_language_with(cli, env_val, load_saved_language(), Language::detect_system())
}

pub fn status_idle_usb(lang: Language) -> String {
    match lang {
        Language::En => "Annex Display Host — Waiting (USB-C)".to_string(),
        Language::Ja => "Annex Display Host — 待機中 (USB-C)".to_string(),
    }
}

pub fn status_idle_wifi(lang: Language, pin: &str) -> String {
    match lang {
        Language::En => format!("Annex Display Host — Waiting (Wi-Fi PIN: {pin})"),
        Language::Ja => format!("Annex Display Host — 待機中 (Wi-Fi PIN: {pin})"),
    }
}

pub fn status_connected(lang: Language, transport: &str) -> String {
    match lang {
        Language::En => format!("Annex Display Host — Connected ({transport})"),
        Language::Ja => format!("Annex Display Host — {transport} 接続中"),
    }
}

pub fn menu_toggle_wifi(lang: Language) -> &'static str {
    match lang {
        Language::En => "Allow Wi-Fi Connections (LAN / PIN Auth)",
        Language::Ja => "Wi-Fi 接続を許可 (LAN / PIN 認証)",
    }
}

pub fn menu_copy_pin(lang: Language, pin: &str) -> String {
    match lang {
        Language::En => format!("Wi-Fi PIN: {pin} (Click to copy)"),
        Language::Ja => format!("Wi-Fi PIN: {pin} (クリックでコピー)"),
    }
}

pub fn menu_regen_pin(lang: Language) -> &'static str {
    match lang {
        Language::En => "Regenerate Wi-Fi PIN",
        Language::Ja => "Wi-Fi PIN を再生成",
    }
}

pub fn menu_rescue_windows(lang: Language) -> &'static str {
    match lang {
        Language::En => "Move Windows to Primary Display",
        Language::Ja => "ウィンドウをメイン画面に戻す",
    }
}

pub fn menu_open_log(lang: Language) -> &'static str {
    match lang {
        Language::En => "Open Log",
        Language::Ja => "ログを開く",
    }
}

pub fn menu_display_settings(lang: Language) -> &'static str {
    match lang {
        Language::En => "Open Display Settings",
        Language::Ja => "ディスプレイ設定を開く",
    }
}

/// Always bilingual so users can find the language switcher regardless of current language.
pub fn menu_language() -> &'static str {
    "Language / 言語"
}

pub fn menu_lang_en() -> &'static str {
    "English"
}

pub fn menu_lang_ja() -> &'static str {
    "日本語"
}

pub fn menu_exit(lang: Language) -> &'static str {
    match lang {
        Language::En => "Exit",
        Language::Ja => "終了",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_code_accepts_common_variants() {
        assert_eq!(Language::from_code("en"), Some(Language::En));
        assert_eq!(Language::from_code("EN-US"), Some(Language::En));
        assert_eq!(Language::from_code("en_gb"), Some(Language::En));
        assert_eq!(Language::from_code(" English "), Some(Language::En));

        assert_eq!(Language::from_code("ja"), Some(Language::Ja));
        assert_eq!(Language::from_code("ja-JP"), Some(Language::Ja));
        assert_eq!(Language::from_code("JA_JP"), Some(Language::Ja));
        assert_eq!(Language::from_code("jp"), Some(Language::Ja));
        assert_eq!(Language::from_code("japanese"), Some(Language::Ja));

        assert_eq!(Language::from_code("fr"), None);
        assert_eq!(Language::from_code(""), None);
    }

    #[test]
    fn resolve_initial_language_precedence() {
        // CLI wins over everything
        assert_eq!(
            resolve_initial_language_with(
                Some(Language::En),
                Some("ja"),
                Some(Language::Ja),
                Language::Ja
            ),
            Language::En
        );
        // Env wins over saved & system
        assert_eq!(
            resolve_initial_language_with(None, Some("ja-JP"), Some(Language::En), Language::En),
            Language::Ja
        );
        // Invalid env falls through to saved
        assert_eq!(
            resolve_initial_language_with(None, Some("invalid"), Some(Language::Ja), Language::En),
            Language::Ja
        );
        // Saved wins over system
        assert_eq!(
            resolve_initial_language_with(None, None, Some(Language::En), Language::Ja),
            Language::En
        );
        // System fallback when nothing else is set
        assert_eq!(
            resolve_initial_language_with(None, None, None, Language::Ja),
            Language::Ja
        );
        assert_eq!(
            resolve_initial_language_with(None, None, None, Language::En),
            Language::En
        );
    }

    #[test]
    fn save_and_load_language_round_trip() {
        let unique = format!(
            "annex_i18n_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let dir = std::env::temp_dir().join(unique);
        let path = dir.join("language.txt");

        assert_eq!(load_language_from_path(&path), None);

        save_language_to_path(&path, Language::Ja).unwrap();
        assert_eq!(load_language_from_path(&path), Some(Language::Ja));

        save_language_to_path(&path, Language::En).unwrap();
        assert_eq!(load_language_from_path(&path), Some(Language::En));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn set_and_get_current_language() {
        let prev = current_language();
        set_language(Language::Ja);
        assert_eq!(current_language(), Language::Ja);
        set_language(Language::En);
        assert_eq!(current_language(), Language::En);
        set_language(prev);
    }

    #[test]
    fn localized_strings_are_distinct_and_formatted() {
        assert_eq!(status_idle_usb(Language::En), "Annex Display Host — Waiting (USB-C)");
        assert_eq!(status_idle_usb(Language::Ja), "Annex Display Host — 待機中 (USB-C)");
        assert!(status_idle_wifi(Language::En, "123456").contains("123456"));
        assert!(status_idle_wifi(Language::Ja, "123456").contains("123456"));
        assert_ne!(
            status_connected(Language::En, "USB-C"),
            status_connected(Language::Ja, "USB-C")
        );
        assert_ne!(menu_toggle_wifi(Language::En), menu_toggle_wifi(Language::Ja));
        assert_ne!(
            menu_copy_pin(Language::En, "654321"),
            menu_copy_pin(Language::Ja, "654321")
        );
        assert_ne!(menu_regen_pin(Language::En), menu_regen_pin(Language::Ja));
        assert_ne!(
            menu_rescue_windows(Language::En),
            menu_rescue_windows(Language::Ja)
        );
        assert_ne!(menu_open_log(Language::En), menu_open_log(Language::Ja));
        assert_ne!(
            menu_display_settings(Language::En),
            menu_display_settings(Language::Ja)
        );
        assert_ne!(menu_exit(Language::En), menu_exit(Language::Ja));
        assert_eq!(menu_language(), "Language / 言語");
        assert_eq!(menu_lang_en(), "English");
        assert_eq!(menu_lang_ja(), "日本語");
    }
}
