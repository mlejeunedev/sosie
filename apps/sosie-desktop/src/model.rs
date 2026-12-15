//! Locating the NER model. It is never downloaded by the app: it ships inside
//! the bundle, or a developer points to it.

use std::path::{Path, PathBuf};

/// Environment variable naming a model directory, checked first.
pub const ENV: &str = "SOSIE_NER_MODEL";

/// A model directory holds these three files.
pub fn is_model_dir(dir: &Path) -> bool {
    ["config.json", "model.safetensors", "tokenizer.json"]
        .iter()
        .all(|f| dir.join(f).is_file())
}

/// Candidate directories, in order: `$SOSIE_NER_MODEL`, the app bundle
/// (`Contents/Resources/ner-model` on macOS), `ner-model/` next to the
/// executable, then the workspace's `models/` (development).
pub fn candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(dir) = std::env::var_os(ENV) {
        out.push(PathBuf::from(dir));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(bin) = exe.parent()
    {
        out.push(bin.join("../Resources/ner-model"));
        out.push(bin.join("ner-model"));
        // target/{debug,release}/sosie-desktop -> workspace root
        if let Some(root) = bin.parent().and_then(Path::parent) {
            out.push(root.join("models/xlmr-ner-hrl"));
            out.push(root.join("models/distilbert-ner-hrl"));
        }
    }
    out.push(PathBuf::from("models/xlmr-ner-hrl"));
    out
}

/// The first candidate holding a model.
pub fn locate() -> Option<PathBuf> {
    candidates().into_iter().find(|d| is_model_dir(d))
}
