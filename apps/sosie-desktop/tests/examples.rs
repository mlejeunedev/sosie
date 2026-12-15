//! End to end on the example documents (`fixtures/exemples/documents`), rules
//! only: open, detect, export, reopen the copy and check that no personal
//! value is left.

use std::path::{Path, PathBuf};

use sosie::text::Lang;
use sosie_desktop::document::Document;
use sosie_desktop::pdf::render::{Area, Bitmap, Pages};
use sosie_desktop::session::{self, Session};

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/exemples/documents")
        .join(name)
}

fn round_trip(name: &str, secrets: &[&str]) -> Vec<String> {
    let session = Session::analyze(Document::open(&example(name)).unwrap(), None).unwrap();
    let dir = std::env::temp_dir().join("sosie-desktop-examples");
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join(name);
    session
        .export(session::labels(Lang::Fr), &out, None)
        .unwrap();
    let copy = Document::open(&out).unwrap();
    assert_eq!(copy.paragraphs.len(), session.document.paragraphs.len());
    let text = copy.paragraphs.join("\n");
    for secret in secrets {
        assert!(!text.contains(secret), "`{secret}` left in {name}:\n{text}");
    }
    copy.paragraphs
}

#[test]
fn french_letter() {
    let paragraphs = round_trip(
        "reclamation_fr.txt",
        &[
            "Claire Martin",
            "Martin a été",
            "12 rue de la Paix",
            "FR76 3000",
            "06 12 34 56 78",
            "claire.martin@exemple.fr",
            "Julien Moreau",
            "73282932000074",
        ],
    );
    assert!(paragraphs.iter().any(|p| p.contains("[PERSONNE_1]")));
}

#[test]
fn english_word_document() {
    let paragraphs = round_trip(
        "hr_note_en.docx",
        &[
            "+44 20 7946 0958",
            "emily.carter@example.co.uk",
            "GB82 WEST",
            "221B Baker Street",
            "Robert Hughes",
        ],
    );
    assert!(paragraphs.iter().any(|p| p.contains("[EMAIL_1]")));
}

#[test]
fn french_excel_csv() {
    let path = example("clients_fr.csv");
    let original = std::fs::read(&path).unwrap();
    let doc = Document::open(&path).unwrap();
    let session = Session::analyze(doc, None).unwrap();
    let (edits, _) = session.edits(session::labels(Lang::Fr));
    let out = session.document.render(&edits).unwrap();

    // Same layout: Windows-1252, `;`, CRLF, same number of lines.
    let text: String = out.iter().map(|&b| b as char).collect();
    let lines: Vec<&str> = text.split("\r\n").collect();
    assert_eq!(lines.len(), original.split(|&b| b == b'\n').count());
    assert_eq!(
        lines[0],
        "id;client;email;telephone;ville;commentaire;montant"
    );
    assert!(lines[1].starts_with("1;[PERSONNE_1];[EMAIL_1];[TELEPHONE_1];[LIEU_1];"));
    // The same client gets the same labels on every row; amounts are untouched.
    assert!(lines[4].starts_with("4;[PERSONNE_1];[EMAIL_1];[TELEPHONE_1];[LIEU_1];"));
    assert!(lines[1].ends_with(";125,40"));
    for secret in [
        "Rousseau",
        "helene.rousseau",
        "06 12 34 56 78",
        "Paul Girard",
        "compta@exemple.fr",
        "Lyon",
    ] {
        assert!(!text.contains(secret), "{secret} left in the CSV");
    }
}

#[test]
fn french_pdf() {
    let doc = Document::open(&example("reclamation_fr.pdf")).unwrap();
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    assert!(
        doc.default_output()
            .ends_with("reclamation_fr.anonymized.pdf")
    );
    // Wrapped lines are joined, addresses and table rows keep their layout.
    assert!(
        doc.paragraphs
            .iter()
            .any(|p| p.contains("deux fois de la même somme sur son compte"))
    );
    assert!(doc.paragraphs[0].starts_with("Claire Martin\n12 rue de la Paix\n"));
    assert!(
        doc.paragraphs
            .iter()
            .any(|p| p.starts_with("M. Paul Girard\t01 44 55 66 77\t"))
    );

    let session = Session::analyze(doc, None).unwrap();
    let dir = std::env::temp_dir().join("sosie-desktop-examples-pdf");
    std::fs::create_dir_all(&dir).unwrap();
    let mode = || session::labels(Lang::Fr);
    for name in ["copy.pdf", "copy.docx", "copy.md", "copy.txt"] {
        let out = dir.join(name);
        session.export(mode(), &out, None).unwrap();
        let text = Document::open(&out).unwrap().paragraphs.join("\n");
        assert!(text.contains("[PERSONNE_1]"), "{name}:\n{text}");
        for secret in [
            "Martin",
            "12 rue de la Paix",
            "FR76 3000",
            "06 12 34 56 78",
            "@",
            "Julien Moreau",
            "732 829 320",
            "Rousseau",
            "Girard",
        ] {
            assert!(!text.contains(secret), "`{secret}` left in {name}:\n{text}");
        }
    }
    assert!(session.export(mode(), &dir.join("copy.odt"), None).is_err());
}

#[test]
fn pdf_preview_highlights_the_values_where_they_are_drawn() {
    let doc = Document::open(&example("reclamation_fr.pdf")).unwrap();
    let pages = doc.pdf().unwrap().pages().unwrap();
    assert_eq!(pages.len(), 2);
    let session = Session::analyze(doc, None).unwrap();
    let (edits, _) = session.edits(session::labels(Lang::Fr));
    let copy = Pages::open(&session.document.render(&edits).unwrap()).unwrap();

    let mut seen = 0;
    for page in 0..pages.len() {
        let before = pages.draw(page, 1200.).unwrap();
        let after = copy.draw(page, 1200.).unwrap();
        assert_eq!((before.width, before.height), (after.width, after.height));
        // The darkest and lightest pixels inside an area.
        let range = |b: &Bitmap, a: &Area| {
            let (w, h) = (b.width as f32, b.height as f32);
            let rows = (a.top * h) as u32 + 2..((a.top + a.height) * h) as u32 - 2;
            let columns = (a.left * w) as u32 + 2..((a.left + a.width) * w) as u32 - 2;
            rows.flat_map(|y| columns.clone().map(move |x| (x, y)))
                .map(|(x, y)| b.bgra[((y * b.width + x) * 4) as usize])
                .fold((255, 0), |(min, max), v| (v.min(min), v.max(max)))
        };
        for (_, area) in session.highlights(page, &pages) {
            seen += 1;
            // Text on paper, then a label in a gray box.
            let (dark, light) = range(&before, &area);
            assert!(dark < 100 && light > 250, "{area:?}");
            let (dark, light) = range(&after, &area);
            assert!(dark < 200 && light < 240, "{area:?}");
        }
    }
    let occurrences: usize = session.entries.iter().map(|e| e.occurrences).sum();
    assert_eq!(seen, occurrences);
}
