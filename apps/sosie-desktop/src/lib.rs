//! Offline document anonymization: the logic of the `sosie-desktop` app,
//! independent of its UI (see `main.rs`) and tested headless.
//!
//! - [`document`]: read `.txt`/`.md`/`.docx`/`.csv`/`.pdf`, write an edited copy;
//! - [`pdf`]: the text of a PDF, its redacted copy, and its pages for the preview;
//! - [`table`]: CSV layout (delimiter, encoding, rows);
//! - [`session`]: detection (sosie rules + NER), user decisions, export;
//! - [`model`]: where the NER model is looked for on disk;
//! - [`platform`]: wording and opened files, per system;
//! - [`settings`]: preferences kept between launches (appearance).
//!
//! Nothing here touches the network. Plan: `docs/ROADMAP_IA.md`, phase 4.

pub mod document;
pub mod model;
pub mod pdf;
pub mod platform;
pub mod session;
pub mod settings;
pub mod table;
