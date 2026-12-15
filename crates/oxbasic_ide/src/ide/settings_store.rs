//! The editor's own settings, kept between runs: whether word wrap is on. A
//! small JSON file in the user's application-support folder, beside the recent
//! projects. A file that is missing or unreadable means the defaults, and a
//! write that fails is ignored, so a setting never stops the IDE from starting.

use std::path::{Path, PathBuf};

/// What is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Settings {
    pub word_wrap: bool,
    /// Whether the designer shows relative-positioning dimension guides.
    pub show_anchor_guides: bool,
}

/// The file the settings are kept in:
/// `~/Library/Application Support/OxidizedBASIC/settings.json`, and a file of
/// their own per test run so a test never touches the user's.
pub fn default_file() -> PathBuf {
    if cfg!(test) {
        // every IDE a test makes gets a file of its own, so one test turning a
        // setting on cannot reach another's
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        return std::env::temp_dir().join("oxide-test-recent").join(format!(
            "settings-{}-{}.json",
            std::process::id(),
            n
        ));
    }
    let base = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|h| h.join("Library").join("Application Support"))
        .unwrap_or_else(std::env::temp_dir);
    base.join("OxidizedBASIC").join("settings.json")
}

/// The settings stored in `file`; the defaults when it is missing or broken.
pub fn load(file: &Path) -> Settings {
    let Ok(text) = std::fs::read_to_string(file) else {
        return Settings::default();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Settings::default();
    };
    Settings {
        word_wrap: value
            .get("word_wrap")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        show_anchor_guides: value
            .get("show_anchor_guides")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
    }
}

/// Store `settings` in `file`, creating its folder; returns whether it was written.
pub fn save(file: &Path, settings: &Settings) -> bool {
    if let Some(dir) = file.parent() {
        if std::fs::create_dir_all(dir).is_err() {
            return false;
        }
    }
    let value = serde_json::json!({
        "word_wrap": settings.word_wrap,
        "show_anchor_guides": settings.show_anchor_guides,
    });
    let Ok(text) = serde_json::to_string_pretty(&value) else {
        return false;
    };
    std::fs::write(file, text).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(tag: &str) -> PathBuf {
        std::env::temp_dir()
            .join("oxide-test-settings")
            .join(format!("{}-{}.json", tag, std::process::id()))
    }

    #[test]
    fn a_saved_setting_loads_back() {
        let f = file("roundtrip");
        let settings = Settings {
            word_wrap: true,
            show_anchor_guides: true,
        };
        assert!(save(&f, &settings));
        assert_eq!(load(&f), settings);
        let settings = Settings {
            word_wrap: false,
            show_anchor_guides: false,
        };
        assert!(save(&f, &settings));
        assert_eq!(load(&f), settings);
    }

    #[test]
    fn a_missing_or_broken_file_gives_the_defaults() {
        assert_eq!(load(&file("missing")), Settings::default());
        let f = file("broken");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, "not json at all").unwrap();
        assert_eq!(load(&f), Settings::default());
        std::fs::write(&f, "{\"word_wrap\": \"yes\"}").unwrap();
        assert_eq!(
            load(&f),
            Settings::default(),
            "a value of the wrong type is ignored"
        );
    }

    #[test]
    fn older_settings_default_anchor_guides_to_hidden() {
        let f = file("old-settings");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, r#"{"word_wrap":true}"#).unwrap();
        assert_eq!(
            load(&f),
            Settings {
                word_wrap: true,
                show_anchor_guides: false,
            }
        );
    }

    #[test]
    fn saving_creates_the_folder() {
        let f = std::env::temp_dir()
            .join("oxide-test-settings")
            .join(format!("new-folder-{}", std::process::id()))
            .join("settings.json");
        let _ = std::fs::remove_dir_all(f.parent().unwrap());
        assert!(save(
            &f,
            &Settings {
                word_wrap: true,
                show_anchor_guides: false,
            }
        ));
        assert!(f.exists());
    }
}
