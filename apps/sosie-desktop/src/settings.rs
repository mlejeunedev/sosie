//! User preferences kept between launches: for now, the appearance. Stored as
//! `key=value` lines in the user's configuration folder; an unreadable file
//! just gives the defaults.

use std::path::{Path, PathBuf};

/// Light or dark look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    /// Follow the system, and its changes.
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::System, Appearance::Light, Appearance::Dark];

    fn key(self) -> &'static str {
        match self {
            Appearance::System => "system",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub appearance: Appearance,
}

impl Settings {
    /// `~/Library/Application Support/Sosie` on macOS, `%APPDATA%\Sosie` on
    /// Windows, `$XDG_CONFIG_HOME/sosie` (or `~/.config/sosie`) elsewhere.
    pub fn dir() -> Option<PathBuf> {
        let env = |k: &str| {
            std::env::var_os(k)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        if cfg!(target_os = "macos") {
            env("HOME").map(|h| h.join("Library/Application Support/Sosie"))
        } else if cfg!(windows) {
            env("APPDATA").map(|d| d.join("Sosie"))
        } else {
            env("XDG_CONFIG_HOME")
                .or_else(|| env("HOME").map(|h| h.join(".config")))
                .map(|d| d.join("sosie"))
        }
    }

    pub fn load() -> Settings {
        Self::dir()
            .map(|d| Self::load_from(&d.join("settings.txt")))
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let dir = Self::dir().ok_or_else(|| std::io::Error::other("no configuration folder"))?;
        self.save_to(&dir.join("settings.txt"))
    }

    pub fn load_from(path: &Path) -> Settings {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let mut settings = Settings::default();
        for line in text.lines() {
            if let Some((key, value)) = line.split_once('=')
                && key.trim() == "appearance"
                && let Some(a) = Appearance::ALL
                    .into_iter()
                    .find(|a| a.key() == value.trim())
            {
                settings.appearance = a;
            }
        }
        settings
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, format!("appearance={}\n", self.appearance.key()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appearance_survives_a_restart_and_bad_files_give_defaults() {
        let dir = std::env::temp_dir().join(format!("sosie-settings-{}", std::process::id()));
        let path = dir.join("nested/settings.txt");
        assert_eq!(Settings::load_from(&path), Settings::default());
        for appearance in Appearance::ALL {
            Settings { appearance }.save_to(&path).unwrap();
            assert_eq!(Settings::load_from(&path).appearance, appearance);
        }
        std::fs::write(&path, "appearance=violet\nother=1\n").unwrap();
        assert_eq!(Settings::load_from(&path), Settings::default());
        std::fs::remove_dir_all(&dir).ok();
    }
}
