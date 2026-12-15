//! What changes from one system to another: wording, shortcut hints, and files
//! handed over by the system.

use std::path::PathBuf;

/// The machine, as named in "nothing leaves …".
pub const DEVICE: &str = if cfg!(target_os = "macos") {
    "ce Mac"
} else {
    "cet ordinateur"
};

/// Tooltip of the button that shows the exported copy.
pub const REVEAL: &str = if cfg!(target_os = "macos") {
    "Afficher dans le Finder"
} else if cfg!(target_os = "windows") {
    "Afficher dans l'Explorateur"
} else {
    "Afficher dans le gestionnaire de fichiers"
};

/// Key bindings, in GPUI's syntax: Cmd on macOS, Ctrl elsewhere. (GPUI's
/// `secondary-` alias panics in `KeyBinding::new`.)
pub mod keys {
    macro_rules! key {
        ($key:literal) => {
            if cfg!(target_os = "macos") {
                concat!("cmd-", $key)
            } else {
                concat!("ctrl-", $key)
            }
        };
    }
    pub const OPEN: &str = key!("o");
    pub const CLOSE: &str = key!("w");
    pub const EXPORT: &str = key!("e");
    pub const QUIT: &str = key!("q");
}

/// How the shortcut on `key` is written: `⌘O` on macOS, `Ctrl+O` elsewhere.
pub fn shortcut(key: char) -> String {
    if cfg!(target_os = "macos") {
        format!("⌘{key}")
    } else {
        format!("Ctrl+{key}")
    }
}

/// The path behind a `file://` URL, as macOS sends for "Open with" and for a
/// document dropped on the Dock icon. Any other URL is ignored.
pub fn file_from_url(url: &str) -> Option<PathBuf> {
    let url = url::Url::parse(url).ok()?;
    (url.scheme() == "file")
        .then(|| url.to_file_path().ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_bindings_are_accepted_by_gpui() {
        for key in [keys::OPEN, keys::CLOSE, keys::EXPORT, keys::QUIT] {
            assert!(gpui_kit::Keystroke::parse(key).is_ok(), "{key}");
        }
    }

    #[test]
    fn file_urls_are_decoded_and_others_ignored() {
        #[cfg(not(windows))]
        assert_eq!(
            file_from_url("file:///tmp/R%C3%A9clamation%20n%C2%B01.pdf"),
            Some(PathBuf::from("/tmp/Réclamation n°1.pdf"))
        );
        #[cfg(windows)]
        assert_eq!(
            file_from_url("file:///C:/R%C3%A9clamation%20n%C2%B01.pdf"),
            Some(PathBuf::from("C:\\Réclamation n°1.pdf"))
        );
        assert_eq!(file_from_url("https://example.com/a.pdf"), None);
        assert_eq!(file_from_url("pas une url"), None);
    }
}
