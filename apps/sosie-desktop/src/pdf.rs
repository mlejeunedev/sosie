//! Reading the text of a PDF.
//!
//! A PDF holds glyphs at positions, not paragraphs. [`parse`] puts them back
//! together: glyphs into lines, then lines into paragraphs. Lines wrapped by
//! the layout are joined again, so that a name cut at the end of a line is
//! seen whole by the detection.
//!
//! Only the text is read: what cannot be (scanned pages, form fields, broken
//! fonts) is reported in [`Extracted::warnings`], never dropped silently. The
//! messages are in French: the app shows them as they are.
//!
//! Every character keeps the glyph it comes from, so that [`Source::redact`] can
//! remove it from a copy of the PDF.

mod redact;
pub mod render;

use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};

use anyhow::{Result, bail};
use pdf_extract::content::{Content, Operation};
use pdf_extract::{
    Dictionary, Document as Pdf, MediaBox, Object, ObjectId, OutputDev, OutputError, Stream,
    Transform, output_doc_page,
};
use unicode_normalization::char::compose;

use crate::document::Edit;

/// The text of a PDF, and what is missing from it.
pub struct Extracted {
    pub paragraphs: Vec<String>,
    pub warnings: Vec<String>,
    pub source: Source,
}

/// What a redacted PDF is made from.
pub struct Source {
    bytes: Vec<u8>,
    layout: Layout,
    /// Why there can be no redacted PDF: some of its text could not be read,
    /// and would stay visible.
    pub refusal: Option<String>,
}

impl Source {
    /// The PDF with `edits` applied to its paragraphs: same pages, the masked
    /// text removed and labels drawn in its place.
    pub fn redact(&self, paragraphs: &[String], edits: &[Vec<Edit>]) -> Result<Vec<u8>> {
        if let Some(why) = &self.refusal {
            bail!("{why}");
        }
        catch_unwind(AssertUnwindSafe(|| {
            redact::redact(&self.bytes, &self.layout, paragraphs, edits)
        }))
        .unwrap_or_else(|_| bail!("ce PDF ne peut pas être réécrit ; essayez une copie .docx"))
    }
}

impl Source {
    /// The page (from 0) a paragraph is drawn on.
    pub fn page_of(&self, paragraph: usize) -> Option<usize> {
        self.layout.paragraphs.get(paragraph).map(|p| p.page)
    }

    /// Where `text[range]` is drawn, `text` being the paragraph itself: one
    /// rectangle per line, in the coordinates of the page.
    pub fn boxes(&self, paragraph: usize, text: &str, range: Range<usize>) -> Vec<[f64; 4]> {
        let Some(map) = self.layout.paragraphs.get(paragraph) else {
            return Vec::new();
        };
        redact::boxes(&self.layout.pages[map.page], &map.between(text, range))
    }

    /// The pages of the original.
    pub fn pages(&self) -> Result<render::Pages> {
        let pages = render::Pages::open(&self.bytes)?;
        if pages.len() != self.layout.pages.len() {
            bail!("aperçu du PDF impossible");
        }
        Ok(pages)
    }
}

/// Where the text of the paragraphs is drawn.
struct Layout {
    pages: Vec<PageLayout>,
    paragraphs: Vec<ParagraphLayout>,
}

struct PageLayout {
    id: ObjectId,
    glyphs: Vec<Glyph>,
    /// Glyphs drawn by each shown string, in drawing order.
    strings: Vec<u32>,
}

struct ParagraphLayout {
    /// Index in [`Layout::pages`].
    page: usize,
    /// The glyph of each character.
    glyphs: Vec<u32>,
}

impl ParagraphLayout {
    /// The glyphs drawing `text[range]`, `text` being the paragraph itself.
    fn between(&self, text: &str, range: Range<usize>) -> Vec<u32> {
        text.char_indices()
            .zip(&self.glyphs)
            .filter(|((at, _), id)| range.contains(at) && **id != NO_GLYPH)
            .map(|(_, id)| *id)
            .collect()
    }
}

/// The glyph of a character that is not drawn (a space between two lines).
const NO_GLYPH: u32 = u32::MAX;

/// Forms may be nested; a document where they go deeper is broken or hostile.
const MAX_DEPTH: usize = 16;

/// Above this share of undecodable glyphs, or this many in a row, a page is
/// reported.
const LOST_SHARE: f64 = 0.05;
const LOST_RUN: usize = 3;

fn load(bytes: &[u8]) -> Result<Pdf> {
    // The PDF crates panic on some malformed files: a bad document must not
    // take the app down.
    let loaded = catch_unwind(|| {
        let mut pdf = Pdf::load_mem(bytes)?;
        if pdf.is_encrypted() {
            // Many PDFs only restrict printing or copying: they open without a password.
            pdf.decrypt("")?;
        }
        Ok::<_, pdf_extract::Error>(pdf)
    });
    match loaded {
        Ok(Ok(pdf)) => Ok(pdf),
        Ok(Err(pdf_extract::Error::Decryption(_) | pdf_extract::Error::InvalidPassword)) => {
            bail!("ce PDF est protégé par un mot de passe")
        }
        _ => bail!("fichier PDF illisible ou endommagé"),
    }
}

/// The text of a document, and the pages (numbers) with something to report.
struct Reading {
    paragraphs: Vec<String>,
    layout: Layout,
    empty: Vec<u32>,
    failed: Vec<u32>,
    garbled: Vec<u32>,
    images: Vec<u32>,
    annotations: bool,
}

fn parse_layout(bytes: &[u8]) -> Result<Reading> {
    let mut pdf = load(bytes)?;
    let mut reading = Reading {
        paragraphs: Vec::new(),
        layout: Layout {
            pages: Vec::new(),
            paragraphs: Vec::new(),
        },
        empty: Vec::new(),
        failed: Vec::new(),
        garbled: Vec::new(),
        images: Vec::new(),
        annotations: catch_unwind(AssertUnwindSafe(|| has_annotations(&pdf))).unwrap_or(false),
    };
    let pages = pdf.get_pages();
    let scans: Vec<Scan> = pages.values().map(|&id| Scan::page(&pdf, id)).collect();
    let shallow: Vec<ObjectId> = pages
        .values()
        .zip(&scans)
        .filter(|(_, scan)| !scan.too_deep)
        .map(|(id, _)| *id)
        .collect();
    let prepared = catch_unwind(AssertUnwindSafe(|| prepare(&mut pdf, &shallow))).is_ok();

    for (index, ((number, id), scan)) in pages.into_iter().zip(scans).enumerate() {
        if scan.images {
            reading.images.push(number);
        }
        let mut page = Page::default();
        // Endless nesting would overflow the stack: such a page is not read.
        let complete = prepared
            && !scan.too_deep
            && matches!(
                catch_unwind(AssertUnwindSafe(|| output_doc_page(
                    &pdf, &mut page, number
                ))),
                Ok(Ok(()))
            )
            && !scan.broken;
        let garbled = page.lost as f64 > LOST_SHARE * page.glyphs.len() as f64
            || page.longest_lost_run >= LOST_RUN;
        let (found, glyphs, strings) = page.into_paragraphs();
        let readable = found
            .iter()
            .any(|p| p.text.chars().any(char::is_alphanumeric));
        // A page that fails half-way keeps the text read so far, and is reported.
        if !complete {
            reading.failed.push(number);
        }
        if garbled {
            reading.garbled.push(number);
        } else if !readable && complete {
            reading.empty.push(number);
        }
        reading.layout.pages.push(PageLayout {
            id,
            glyphs,
            strings,
        });
        if readable {
            for p in found {
                reading.paragraphs.push(p.text);
                reading.layout.paragraphs.push(ParagraphLayout {
                    page: index,
                    glyphs: p.glyphs,
                });
            }
        }
    }
    Ok(reading)
}

pub fn parse(bytes: Vec<u8>) -> Result<Extracted> {
    let Reading {
        paragraphs,
        layout,
        empty,
        failed,
        garbled,
        images,
        annotations,
    } = parse_layout(&bytes)?;

    if paragraphs.is_empty() {
        if !garbled.is_empty() {
            bail!(
                "le texte de ce PDF est illisible : ses polices ne disent pas quelles lettres elles dessinent"
            );
        }
        if !failed.is_empty() {
            bail!("fichier PDF illisible ou endommagé");
        }
        bail!(
            "ce PDF ne contient pas de texte : c'est sans doute un scan ou une image \
             (la reconnaissance de caractères n'est pas prise en charge)"
        );
    }

    let mut warnings = Vec::new();
    if !empty.is_empty() {
        warnings.push(format!(
            "Aucun texte trouvé (page vide, image ou scan) : {}. \
             Une copie PDF garde ces pages telles quelles.",
            page_list(&empty)
        ));
    }
    // Pages already listed as scans are not repeated.
    let images: Vec<u32> = images.into_iter().filter(|p| !empty.contains(p)).collect();
    if !images.is_empty() {
        warnings.push(format!(
            "Images non analysées, conservées dans une copie PDF (logo, signature, photo) : {}. \
             Vérifiez qu'elles ne montrent rien de personnel.",
            page_list(&images)
        ));
    }
    if !failed.is_empty() {
        warnings.push(format!(
            "Lecture incomplète, du texte peut manquer : {}.",
            page_list(&failed)
        ));
    }
    if !garbled.is_empty() {
        warnings.push(format!(
            "Caractères illisibles, du texte peut manquer : {}.",
            page_list(&garbled)
        ));
    }
    if annotations {
        warnings.push(
            "Les champs de formulaire remplis et les commentaires ne sont pas repris.".to_string(),
        );
    }
    let mut unread = failed;
    unread.extend(garbled);
    unread.sort_unstable();
    unread.dedup();
    let refusal = (!unread.is_empty()).then(|| {
        format!(
            "pas de copie PDF possible : du texte illisible y resterait visible ({}). \
             Enregistrez la copie en .docx, .md ou .txt",
            page_list(&unread)
        )
    });
    Ok(Extracted {
        paragraphs,
        warnings,
        source: Source {
            bytes,
            layout,
            refusal,
        },
    })
}

/// `page 2`, `pages 2, 5`, and at most ten numbers.
fn page_list(pages: &[u32]) -> String {
    const SHOWN: usize = 10;
    let numbers: Vec<String> = pages.iter().take(SHOWN).map(u32::to_string).collect();
    let numbers = numbers.join(", ");
    match pages.len() {
        1 => format!("page {numbers}"),
        n if n > SHOWN => format!("pages {numbers}… ({n} au total)"),
        _ => format!("pages {numbers}"),
    }
}

/// An attribute of a page, its own or the one of its parents, references
/// followed.
fn inherited(pdf: &Pdf, page: ObjectId, key: &[u8]) -> Option<Object> {
    let mut node = pdf.get_dictionary(page).ok()?;
    for _ in 0..64 {
        if let Some(value) = resolve(pdf, node, key) {
            return Some(value.clone());
        }
        node = match resolve(pdf, node, b"Parent")? {
            Object::Dictionary(d) => d,
            _ => return None,
        };
    }
    None
}

/// A first look at the instructions of a page and of the forms it draws.
#[derive(Default)]
struct Scan {
    images: bool,
    /// Instructions that cannot be parsed: `pdf-extract` would stop there
    /// without a word.
    broken: bool,
    too_deep: bool,
}

impl Scan {
    fn page(pdf: &Pdf, id: ObjectId) -> Scan {
        let mut scan = Scan::default();
        let resources = match inherited(pdf, id, b"Resources") {
            Some(Object::Dictionary(d)) => d,
            _ => Dictionary::new(),
        };
        match pdf.get_page_content(id) {
            Ok(content) => scan.stream(pdf, &content, &resources, 0),
            Err(_) => scan.broken = true,
        }
        scan
    }

    fn stream(&mut self, pdf: &Pdf, content: &[u8], resources: &Dictionary, depth: usize) {
        if depth >= MAX_DEPTH {
            self.too_deep = true;
        }
        if self.too_deep {
            return;
        }
        let Ok(decoded) = Content::decode_strict(content) else {
            self.broken = true;
            return;
        };
        for op in decoded.operations {
            if op.operator == "BI" {
                self.images = true;
            }
            if op.operator != "Do" {
                continue;
            }
            let form = match (op.operands.first(), resolve(pdf, resources, b"XObject")) {
                (Some(Object::Name(name)), Some(Object::Dictionary(d))) => resolve(pdf, d, name),
                _ => None,
            };
            let Some(Object::Stream(form)) = form else {
                continue;
            };
            if matches!(
                form.dict.get(b"Subtype").and_then(Object::as_name),
                Ok(b"Image")
            ) {
                self.images = true;
                continue;
            }
            let content = form
                .decompressed_content()
                .unwrap_or_else(|_| form.content.clone());
            match resolve(pdf, &form.dict, b"Resources") {
                Some(Object::Dictionary(own)) => self.stream(pdf, &content, own, depth + 1),
                _ => self.stream(pdf, &content, resources, depth + 1),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Around the gaps of pdf-extract
// ---------------------------------------------------------------------------

/// Works around three limits of `pdf-extract`: it interprets the bytes of
/// images as drawing instructions, ignores the text shown by the `'` and `"`
/// operators, and reads a form as if it were drawn at the origin of the page.
/// Glyphs must keep their order: see `redact::Rewriter`.
fn prepare(pdf: &mut Pdf, pages: &[ObjectId]) {
    for object in pdf.objects.values_mut() {
        if let Object::Stream(stream) = object
            && matches!(
                stream.dict.get(b"Subtype").and_then(Object::as_name),
                Ok(b"Image")
            )
        {
            stream.dict.remove(b"Filter");
            stream.set_content(Vec::new());
        }
    }
    for &id in pages {
        let resources = match inherited(pdf, id, b"Resources") {
            Some(Object::Dictionary(d)) => d,
            _ => Dictionary::new(),
        };
        if let Ok(content) = pdf.get_page_content(id)
            && let Some((content, resources)) = flatten(pdf, &content, &resources, IDENTITY, 0)
        {
            // A stream of its own: several pages may share the original one.
            let new = pdf.add_object(Stream::new(Dictionary::new(), content));
            if let Ok(page) = pdf.get_object_mut(id).and_then(Object::as_dict_mut) {
                page.set("Contents", new);
                page.set("Resources", resources);
            }
        }
    }
}

type Matrix = [f64; 6];
const IDENTITY: Matrix = [1., 0., 0., 1., 0., 0.];

/// `a`, then `b`.
fn multiply(a: Matrix, b: Matrix) -> Matrix {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
        a[4] * b[0] + a[5] * b[2] + b[4],
        a[4] * b[1] + a[5] * b[3] + b[5],
    ]
}

fn matrix(pdf: &Pdf, values: &[Object]) -> Option<Matrix> {
    let mut out = IDENTITY;
    if values.len() != out.len() {
        return None;
    }
    for (slot, value) in out.iter_mut().zip(values) {
        *slot = match pdf.dereference(value).ok()?.1 {
            Object::Integer(i) => *i as f64,
            Object::Real(r) => f64::from(*r),
            _ => return None,
        };
    }
    Some(out)
}

/// Instructions `pdf-extract` reads right: `'` is `T*` then `Tj`, `"` also sets
/// the word and character spacing first, and each form is a copy that starts by
/// moving to where it is drawn. `None` when there is nothing to change.
fn flatten(
    pdf: &mut Pdf,
    content: &[u8],
    resources: &Dictionary,
    start: Matrix,
    depth: usize,
) -> Option<(Vec<u8>, Dictionary)> {
    if depth >= MAX_DEPTH {
        return None;
    }
    let decoded = Content::decode(content).ok()?;
    let mut resources = resources.clone();
    let mut changed = false;
    let mut ctm = start;
    let mut stack = Vec::new();
    let mut operations = Vec::with_capacity(decoded.operations.len());
    if start != IDENTITY {
        changed = true;
        let start = start.map(|v| Object::Real(v as f32)).to_vec();
        operations.push(Operation::new("cm", start));
    }
    for mut op in decoded.operations {
        match op.operator.as_str() {
            "q" => stack.push(ctm),
            "Q" => ctm = stack.pop().unwrap_or(ctm),
            "cm" => {
                if let Some(m) = matrix(pdf, &op.operands) {
                    ctm = multiply(m, ctm);
                }
            }
            "'" => {
                changed = true;
                operations.push(Operation::new("T*", vec![]));
                op.operator = "Tj".into();
            }
            "\"" if op.operands.len() == 3 => {
                changed = true;
                let text = op.operands.split_off(2);
                let spacing = op.operands.split_off(1);
                operations.push(Operation::new("Tw", op.operands));
                operations.push(Operation::new("Tc", spacing));
                operations.push(Operation::new("T*", vec![]));
                op = Operation::new("Tj", text);
            }
            "Do" => {
                if let Some(name) = flatten_form(pdf, &op, &mut resources, ctm, depth) {
                    changed = true;
                    op.operands = vec![Object::Name(name)];
                }
            }
            // An inline image: not needed, and not written back faithfully.
            "BI" => continue,
            _ => {}
        }
        operations.push(op);
    }
    if !changed {
        return None;
    }
    Some((Content { operations }.encode().ok()?, resources))
}

/// The name of a copy of the form drawn by `op`, placed by `ctm`.
fn flatten_form(
    pdf: &mut Pdf,
    op: &Operation,
    resources: &mut Dictionary,
    ctm: Matrix,
    depth: usize,
) -> Option<Vec<u8>> {
    let name = op.operands.first()?.as_name().ok()?;
    let Some(Object::Dictionary(forms)) = resolve(pdf, resources, b"XObject") else {
        return None;
    };
    let mut forms = forms.clone();
    let Some(Object::Stream(form)) = resolve(pdf, &forms, name) else {
        return None;
    };
    if matches!(
        form.dict.get(b"Subtype").and_then(Object::as_name),
        Ok(b"Image")
    ) {
        return None;
    }
    let content = form
        .decompressed_content()
        .unwrap_or_else(|_| form.content.clone());
    let own = match resolve(pdf, &form.dict, b"Resources") {
        Some(Object::Dictionary(d)) => d.clone(),
        _ => resources.clone(),
    };
    let placed = match resolve(pdf, &form.dict, b"Matrix") {
        Some(Object::Array(m)) => multiply(matrix(pdf, m).unwrap_or(IDENTITY), ctm),
        _ => ctm,
    };
    let (content, own) = flatten(pdf, &content, &own, placed, depth + 1)?;
    let mut dict = Dictionary::new();
    dict.set("Subtype", Object::Name(b"Form".to_vec()));
    dict.set("Resources", own);
    let new = pdf.add_object(Stream::new(dict, content));
    let name = fresh_name(&forms, "SosieX");
    forms.set(name.clone(), new);
    resources.set("XObject", forms);
    Some(name)
}

/// A resource name not used yet.
fn fresh_name(names: &Dictionary, prefix: &str) -> Vec<u8> {
    (0..)
        .map(|i| format!("{prefix}{i}").into_bytes())
        .find(|n| !names.has(n))
        .unwrap_or_default()
}

fn resolve<'a>(pdf: &'a Pdf, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    let (_, object) = pdf.dereference(dict.get(key).ok()?).ok()?;
    Some(object)
}

/// Filled form fields and comments: text a reader sees, outside the pages'
/// content.
fn has_annotations(pdf: &Pdf) -> bool {
    let filled = |dict: &Dictionary, key: &[u8]| match resolve(pdf, dict, key) {
        Some(Object::String(s, _)) => !s.is_empty(),
        Some(Object::Stream(_)) => true,
        _ => false,
    };
    let is_filled = |a: &Dictionary| match a.get(b"Subtype").and_then(Object::as_name) {
        // The value may be on the parent, for a field shown several times.
        Ok(b"Widget") => {
            filled(a, b"V")
                || matches!(
                    resolve(pdf, a, b"Parent"),
                    Some(Object::Dictionary(p)) if filled(p, b"V")
                )
        }
        Ok(b"Link") => false,
        _ => filled(a, b"Contents"),
    };
    pdf.get_pages().into_values().any(|id| {
        let Ok(page) = pdf.get_dictionary(id) else {
            return false;
        };
        let Some(Object::Array(annotations)) = resolve(pdf, page, b"Annots") else {
            return false;
        };
        annotations
            .iter()
            .any(|a| matches!(pdf.dereference(a), Ok((_, Object::Dictionary(a))) if is_filled(a)))
    })
}

// ---------------------------------------------------------------------------
// Glyphs -> lines
// ---------------------------------------------------------------------------

/// A glyph as drawn: where, and by which instruction.
#[derive(Debug, Clone)]
struct Glyph {
    /// Its characters, possibly none when they are unknown.
    text: String,
    dir: (f64, f64),
    x: f64,
    y: f64,
    advance: f64,
    size: f64,
    /// Ordinal of the shown string on the page, and position in it.
    string: u32,
    index: u32,
    /// The `TJ` move as wide as the glyph.
    shift: f64,
}

/// Characters with the glyph each one comes from.
#[derive(Debug, Clone, Default)]
struct Text {
    text: String,
    glyphs: Vec<u32>,
}

impl Text {
    fn push(&mut self, c: char, glyph: u32) {
        // An accent drawn on its own joins its letter: `e` + `´` is `é`.
        if let Some(composed) = self.text.chars().next_back().and_then(|p| compose(p, c)) {
            self.text.pop();
            self.text.push(composed);
            return;
        }
        self.text.push(c);
        self.glyphs.push(glyph);
    }

    fn push_str(&mut self, s: &str, glyph: u32) {
        s.chars().for_each(|c| self.push(c, glyph));
    }

    fn pop(&mut self) {
        self.text.pop();
        self.glyphs.pop();
    }

    fn append(&mut self, other: &Text) {
        self.text.push_str(&other.text);
        self.glyphs.extend(&other.glyphs);
    }

    fn trim_end(&mut self) {
        self.text.truncate(self.text.trim_end().len());
        self.glyphs.truncate(self.text.chars().count());
    }

    fn remove_all(&mut self, unwanted: char) {
        let mut chars = self.text.chars();
        self.glyphs.retain(|_| chars.next() != Some(unwanted));
        self.text.retain(|c| c != unwanted);
    }
}

/// Glyphs on one baseline. Positions follow the direction of the text, so a
/// rotated page reads like any other: `x` along the line, `y` downwards.
#[derive(Debug, Clone)]
struct Line {
    text: Text,
    dir: (f64, f64),
    x0: f64,
    /// Where the next glyph is expected.
    x1: f64,
    /// End of the last visible glyph: some lines are padded with spaces.
    ink: f64,
    y: f64,
    size: f64,
}

#[derive(Default)]
struct Page {
    lines: Vec<Line>,
    /// Last glyph of the last line (text, x), to skip the ones drawn twice
    /// (simulated bold).
    last: Option<(String, f64)>,
    glyphs: Vec<Glyph>,
    strings: Vec<u32>,
    /// Glyphs whose character is unknown.
    lost: usize,
    lost_run: usize,
    longest_lost_run: usize,
}

/// The readable form of a glyph: ligatures split, special spaces made plain,
/// private-use and control characters removed.
fn clean(glyph: &str) -> String {
    let mut out = String::new();
    for c in glyph.chars() {
        match c {
            '\u{FB00}' => out.push_str("ff"),
            '\u{FB01}' => out.push_str("fi"),
            '\u{FB02}' => out.push_str("fl"),
            '\u{FB03}' => out.push_str("ffi"),
            '\u{FB04}' => out.push_str("ffl"),
            '\u{FB05}' | '\u{FB06}' => out.push_str("st"),
            // Word's Symbol and Wingdings fonts: bullets, ticks, arrows.
            '\u{F020}' => out.push(' '),
            '\u{F021}'..='\u{F0FF}' => out.push('•'),
            c if c.is_whitespace() => out.push(' '),
            // Typographic hyphens: the rules expect the plain one.
            '\u{2010}' | '\u{2011}' => out.push('-'),
            // Zero-width characters would hide a value from the rules.
            '\u{200B}'..='\u{200F}' | '\u{2060}' | '\u{FEFF}' => {}
            '\u{FFFD}' | '\u{FFFE}' | '\u{FFFF}' | '\u{E000}'..='\u{F8FF}' => {}
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

impl Page {
    /// Adds the glyph `id` to the lines.
    fn place(&mut self, id: u32) {
        let Glyph {
            text,
            dir,
            x,
            y,
            advance,
            size,
            ..
        } = self.glyphs[id as usize].clone();
        let end = x + advance.max(0.);
        let same_line = self.lines.last().is_some_and(|l| {
            let size = l.size.max(size);
            l.dir.0 * dir.0 + l.dir.1 * dir.1 > 0.99
                && (y - l.y).abs() < 0.5 * size
                && x > l.x1 - 0.5 * size
        });
        if !same_line {
            // A line never starts with a space.
            if text.trim().is_empty() {
                return;
            }
            let mut line = Text::default();
            line.push_str(&text, id);
            self.lines.push(Line {
                text: line,
                dir,
                x0: x,
                x1: end,
                ink: end,
                y,
                size,
            });
            self.last = Some((text, x));
            return;
        }
        let Some(line) = self.lines.last_mut() else {
            return;
        };
        if self
            .last
            .as_ref()
            .is_some_and(|(t, at)| *t == text && (x - at).abs() < 0.1 * size)
        {
            return;
        }
        let gap = x - line.x1;
        if gap > 2. * size {
            // A table cell or an aligned block.
            line.text.trim_end();
            line.text.push('\t', NO_GLYPH);
        } else if gap > 0.15 * size && !line.text.text.ends_with([' ', '\t']) {
            line.text.push(' ', NO_GLYPH);
        }
        if text != " " || !line.text.text.ends_with([' ', '\t']) {
            line.text.push_str(&text, id);
        }
        line.x1 = line.x1.max(end);
        if text != " " {
            line.ink = line.x1;
        }
        // The size of a superscript or of small capitals is not the line's.
        line.size = line.size.max(size);
        self.last = Some((text, x));
    }
}

impl OutputDev for Page {
    fn begin_page(
        &mut self,
        _: u32,
        _: &MediaBox,
        _: Option<(f64, f64, f64, f64)>,
    ) -> Result<(), OutputError> {
        Ok(())
    }

    fn end_page(&mut self) -> Result<(), OutputError> {
        Ok(())
    }

    fn output_character(
        &mut self,
        trm: &Transform,
        width: f64,
        spacing: f64,
        font_size: f64,
        char: &str,
    ) -> Result<(), OutputError> {
        let text = clean(char);
        let along = trm.m11.hypot(trm.m12);
        let size = font_size.abs() * trm.m21.hypot(trm.m22);
        // A negative font size draws in the opposite direction.
        let sign = font_size.signum();
        let dir = (sign * trm.m11 / along, sign * trm.m12 / along);
        let string = self.strings.len().saturating_sub(1) as u32;
        let index = self.strings.last().copied().unwrap_or(0);
        if let Some(count) = self.strings.last_mut() {
            *count += 1;
        }
        let placed = along > 0. && size > 0. && along.is_finite() && size.is_finite();
        if text.is_empty() || !placed {
            self.lost += 1;
            self.lost_run += 1;
            self.longest_lost_run = self.longest_lost_run.max(self.lost_run);
        } else {
            self.lost_run = 0;
        }
        let readable = placed && !text.is_empty();
        self.glyphs.push(Glyph {
            text,
            dir,
            x: trm.m31 * dir.0 + trm.m32 * dir.1,
            y: trm.m31 * dir.1 - trm.m32 * dir.0,
            advance: (width * font_size.abs() + sign * spacing) * along,
            size,
            string,
            index,
            shift: -1000. * (width + spacing / font_size),
        });
        if readable {
            self.place(self.glyphs.len() as u32 - 1);
        }
        Ok(())
    }

    fn begin_word(&mut self) -> Result<(), OutputError> {
        self.strings.push(0);
        Ok(())
    }

    fn end_word(&mut self) -> Result<(), OutputError> {
        Ok(())
    }

    fn end_line(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Lines -> paragraphs
// ---------------------------------------------------------------------------

/// How a line follows the previous one.
#[derive(Debug, PartialEq)]
enum Break {
    /// Same sentence, wrapped by the layout.
    Wrap,
    /// Same block, new line: address, signature, list.
    Line,
    Paragraph,
}

impl Page {
    /// The paragraphs, then the glyphs and strings of the page.
    fn into_paragraphs(self) -> (Vec<Text>, Vec<Glyph>, Vec<u32>) {
        let mut lines: Vec<Line> = Vec::with_capacity(self.lines.len());
        for mut line in self.lines {
            line.text.trim_end();
            // A line drawn twice (simulated bold, shadow).
            let twice = lines.iter().rev().take(5).any(|l| {
                l.text.text == line.text.text
                    && (l.x0 - line.x0).abs() < 0.2 * line.size
                    && (l.y - line.y).abs() < 0.2 * line.size
            });
            if !twice && !line.text.text.is_empty() {
                lines.push(line);
            }
        }

        let mut paragraphs: Vec<Text> = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let how = match i.checked_sub(1) {
                Some(p) => line_break(&lines[p], line, &lines),
                None => Break::Paragraph,
            };
            match (how, paragraphs.last_mut()) {
                (Break::Wrap, Some(p)) => join_wrapped(p, &line.text),
                (Break::Line, Some(p)) => {
                    p.push('\n', NO_GLYPH);
                    p.append(&line.text);
                }
                _ => paragraphs.push(line.text.clone()),
            }
        }
        // Soft hyphens left inside words would hide a value from the rules.
        for p in &mut paragraphs {
            p.remove_all('\u{AD}');
        }
        (paragraphs, self.glyphs, self.strings)
    }
}

fn starts_list_item(text: &str) -> bool {
    let Some((first, _)) = text.split_once([' ', '\t']) else {
        return false;
    };
    matches!(first, "•" | "‣" | "▪" | "◦" | "●" | "-" | "–" | "—" | "*")
        || first
            .strip_suffix(['.', ')'])
            .is_some_and(|n| n.len() <= 2 && n.chars().all(|c| c.is_ascii_alphanumeric()))
}

fn line_break(prev: &Line, line: &Line, all: &[Line]) -> Break {
    let size = prev.size.max(line.size);
    let gap = line.y - prev.y;
    let same_dir = |l: &Line| l.dir.0 * line.dir.0 + l.dir.1 * line.dir.1 > 0.99;
    if !same_dir(prev) || gap < -0.5 * size || size > 1.15 * prev.size.min(line.size) {
        return Break::Paragraph;
    }

    // Wrapped when the first word would not have fitted on the previous line.
    let column = |l: &&Line| same_dir(l) && (l.x0 - line.x0).abs() < 3. * size;
    let right = all
        .iter()
        .filter(column)
        .map(|l| l.ink)
        .fold(prev.ink, f64::max);
    let lowercase = line
        .text
        .text
        .chars()
        .next()
        .is_some_and(char::is_lowercase);
    let word = line.text.text.split_whitespace().next().unwrap_or_default();
    let word_width =
        (line.ink - line.x0) * word.chars().count() as f64 / line.text.text.chars().count() as f64;
    // The width of the word is an estimate: allow for two more characters.
    let full = prev.ink + 0.25 * size + word_width + size > right;
    // In a narrow block (address, signature), the longest line is not a full one.
    let wide = right - line.x0.min(prev.x0) > 18. * size;
    let aligned = (prev.x0 - line.x0).abs() < 4. * size;
    let wrapped = gap > 0.5 * size
        && full
        && (wide || lowercase)
        && aligned
        && !prev.text.text.contains('\t')
        && !line.text.text.contains('\t')
        && !starts_list_item(&line.text.text);

    if gap <= 1.75 * size {
        if wrapped { Break::Wrap } else { Break::Line }
    } else if gap <= 2.6 * size && wrapped && lowercase {
        // Double-spaced text.
        Break::Wrap
    } else {
        Break::Paragraph
    }
}

/// Joins a wrapped line. A word hyphenated by the layout (`rembour-` +
/// `sement`) is made whole; `Jean-` + `Pierre` keeps its hyphen.
fn join_wrapped(paragraph: &mut Text, next: &Text) {
    if paragraph.text.ends_with('\u{AD}') {
        paragraph.pop();
    } else if let Some(before) = paragraph.text.strip_suffix('-') {
        let last = before.split_whitespace().next_back().unwrap_or_default();
        let first = next.text.split_whitespace().next().unwrap_or_default();
        let is_word =
            |w: &str| w.len() > 1 && w.chars().all(|c| c.is_alphabetic() || ".,;:)".contains(c));
        if last.is_empty() {
            // A dash on its own.
            paragraph.push(' ', NO_GLYPH);
        } else if is_word(last) && is_word(first) && first.starts_with(char::is_lowercase) {
            paragraph.pop();
        }
    } else {
        paragraph.push(' ', NO_GLYPH);
    }
    paragraph.append(next);
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdf_extract::{StringFormat, dictionary};

    /// A PDF with one page per content stream (Helvetica as `/F1`).
    fn pdf(pages: &[&str]) -> Pdf {
        let mut doc = Pdf::with_version("1.5");
        let tree = doc.new_object_id();
        let font = doc.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
            "Encoding" => "WinAnsiEncoding",
        });
        let kids: Vec<Object> = pages
            .iter()
            .map(|content| {
                let content =
                    doc.add_object(Stream::new(dictionary! {}, content.as_bytes().to_vec()));
                doc.add_object(dictionary! {
                    "Type" => "Page", "Parent" => tree, "Contents" => content,
                    "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
                    "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
                })
                .into()
            })
            .collect();
        let count = kids.len() as i64;
        doc.objects.insert(
            tree,
            dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => count }.into(),
        );
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => tree });
        doc.trailer.set("Root", catalog);
        doc
    }

    fn save(mut doc: Pdf) -> Vec<u8> {
        let mut bytes = Vec::new();
        doc.save_to(&mut bytes).unwrap();
        bytes
    }

    fn read(pages: &[&str]) -> Extracted {
        parse(save(pdf(pages))).unwrap()
    }

    #[test]
    fn wrapped_lines_are_joined_and_short_ones_kept() {
        let page = "BT /F1 12 Tf 14 TL 50 700 Td \
            (Je vous prie de bien vouloir noter que la demande de madame Claire) Tj T* \
            (Martin a bien ete transmise au service concerne, qui procedera au rembour-) Tj T* \
            (sement dans les meilleurs delais.) Tj \
            0 -40 Td (Claire Martin) Tj T* (12 rue de la Paix) Tj T* (75002 Paris) Tj ET";
        assert_eq!(
            read(&[page]).paragraphs,
            [
                "Je vous prie de bien vouloir noter que la demande de madame Claire Martin a bien \
                 ete transmise au service concerne, qui procedera au remboursement dans les \
                 meilleurs delais.",
                "Claire Martin\n12 rue de la Paix\n75002 Paris",
            ]
        );
    }

    #[test]
    fn spacing_tells_words_kerning_and_cells_apart() {
        // Kerning (40), a space made of a move (-300), a table cell (-4000).
        let page = "BT /F1 12 Tf 50 700 Td [(Du) 40 (pont) -300 (Jean) -4000 (Lyon)] TJ ET";
        assert_eq!(read(&[page]).paragraphs, ["Dupont Jean\tLyon"]);
        // Letter-spaced text stays one word.
        let page = "BT /F1 12 Tf 4 Tc 50 700 Td (Dupont) Tj ET";
        assert_eq!(read(&[page]).paragraphs, ["Dupont"]);
    }

    #[test]
    fn rotated_and_doubled_text() {
        let page = "BT /F1 12 Tf 0 1 -1 0 300 100 Tm (Claire Martin) Tj ET";
        assert_eq!(read(&[page]).paragraphs, ["Claire Martin"]);
        let page = "BT /F1 12 Tf 50 700 Td (Claire Martin) Tj ET \
                    BT /F1 12 Tf 50.3 700 Td (Claire Martin) Tj ET";
        assert_eq!(read(&[page]).paragraphs, ["Claire Martin"]);
    }

    #[test]
    fn quote_operators_show_text() {
        let page = "BT /F1 12 Tf 14 TL 50 700 Td (Nom) Tj (Claire Martin) ' 0 0 (Paris) \" ET";
        assert_eq!(read(&[page]).paragraphs, ["Nom\nClaire Martin\nParis"]);
    }

    #[test]
    fn a_page_without_text_is_reported() {
        let text = "BT /F1 12 Tf 50 700 Td (Bonjour) Tj ET";
        let found = read(&[text, "0 0 100 100 re f", text]);
        assert_eq!(found.paragraphs, ["Bonjour", "Bonjour"]);
        assert_eq!(found.warnings.len(), 1);
        assert!(found.warnings[0].contains("page 2"), "{:?}", found.warnings);
        assert!(read(&[text]).warnings.is_empty());
    }

    #[test]
    fn a_broken_page_is_reported_not_fatal() {
        let text = "BT /F1 12 Tf 50 700 Td (Bonjour) Tj ET";
        // No font selected: pdf-extract panics.
        let found = read(&[text, "BT 50 700 Td (Perdu) Tj ET"]);
        assert_eq!(found.paragraphs, ["Bonjour"]);
        assert!(found.warnings[0].contains("page 2"), "{:?}", found.warnings);
    }

    #[test]
    fn filled_fields_are_reported() {
        let mut doc = pdf(&["BT /F1 12 Tf 50 700 Td (Nom :) Tj ET"]);
        let field = doc.add_object(dictionary! {
            "Type" => "Annot", "Subtype" => "Widget", "FT" => "Tx",
            "V" => Object::String(b"Claire Martin".to_vec(), StringFormat::Literal),
        });
        let page = doc.get_pages()[&1];
        doc.get_object_mut(page)
            .and_then(Object::as_dict_mut)
            .unwrap()
            .set("Annots", vec![field.into()]);
        let found = parse(save(doc)).unwrap();
        assert_eq!(found.warnings.len(), 1);
        assert!(found.warnings[0].contains("formulaire"));
    }

    #[test]
    fn scans_and_broken_files_are_refused() {
        let scan = parse(save(pdf(&["0 0 100 100 re f"]))).err().unwrap();
        assert!(scan.to_string().contains("scan"), "{scan}");
        assert!(parse(b"not a pdf".to_vec()).is_err());
        assert!(parse(b"%PDF-1.5\n%%EOF".to_vec()).is_err());
    }

    #[test]
    fn hyphens() {
        let join = |a: &str, b: &str| {
            let text = |s: &str| {
                let mut t = Text::default();
                t.push_str(s, 0);
                t
            };
            let mut s = text(a);
            join_wrapped(&mut s, &text(b));
            assert_eq!(s.glyphs.len(), s.text.chars().count());
            s.text
        };
        assert_eq!(join("le rembour-", "sement."), "le remboursement.");
        assert_eq!(join("M. Jean-", "Pierre Leroy"), "M. Jean-Pierre Leroy");
        assert_eq!(join("jean-", "paul@exemple.fr"), "jean-paul@exemple.fr");
        assert_eq!(join("Madame", "Martin"), "Madame Martin");
    }

    /// Masks `values` in a PDF; the copy, and what is read from it.
    fn redacted(doc: Pdf, values: &[(&str, &str)]) -> (Vec<u8>, Extracted) {
        let found = parse(save(doc)).unwrap();
        let edits: Vec<Vec<Edit>> = found
            .paragraphs
            .iter()
            .map(|p| {
                let mut edits: Vec<Edit> = values
                    .iter()
                    .flat_map(|(value, label)| {
                        p.match_indices(value).map(|(start, _)| Edit {
                            start,
                            end: start + value.len(),
                            replacement: label.to_string(),
                        })
                    })
                    .collect();
                edits.sort_by_key(|e| e.start);
                edits
            })
            .collect();
        assert!(edits.iter().any(|e| !e.is_empty()));
        let copy = found.source.redact(&found.paragraphs, &edits).unwrap();
        let again = parse(copy.clone()).unwrap();
        (copy, again)
    }

    /// Every string and decoded stream of a file.
    fn raw(bytes: &[u8]) -> String {
        let pdf = load(bytes).unwrap();
        let mut out = format!("{:?}", pdf.trailer);
        for object in pdf.objects.values() {
            out.push_str(&format!("{object:?}"));
            if let Object::Stream(s) = object {
                let content = s.decompressed_content().unwrap_or(s.content.clone());
                out.push_str(&String::from_utf8_lossy(&content));
            }
        }
        out
    }

    #[test]
    fn redaction_removes_the_glyphs_and_moves_nothing() {
        let page = "BT /F1 12 Tf 14 TL 50 700 Td [(Mme Mar) 20 (tin habite)] TJ \
                    (chez M. Martin a Paris) ' 0 0 (Martin) \" ET";
        let (copy, again) = redacted(pdf(&[page]), &[("Martin", "[PERSONNE_1]")]);
        let text = again.paragraphs.join("\n");
        assert_eq!(text.matches("[PERSONNE_1]").count(), 3, "{text}");
        assert!(
            text.contains("habite") && text.contains("chez M."),
            "{text}"
        );
        // Not even in pieces in the drawing instructions.
        let raw = raw(&copy);
        assert!(!raw.contains("Mar") && !raw.contains("tin"), "{raw}");
    }

    #[test]
    fn redaction_drops_what_is_not_on_the_page() {
        let mut doc = pdf(&[
            "/Span <</ActualText (Claire Martin)>> BDC BT /F1 12 Tf 50 700 Td \
             (Claire Martin, bonjour) Tj ET EMC",
        ]);
        let value = || Object::string_literal("Claire Martin");
        let info = doc.add_object(dictionary! { "Author" => value() });
        doc.trailer.set("Info", info);
        let comment = doc.add_object(dictionary! {
            "Type" => "Annot", "Subtype" => "Text", "Contents" => value(),
        });
        let page = doc.get_pages()[&1];
        let page = doc
            .get_object_mut(page)
            .and_then(Object::as_dict_mut)
            .unwrap();
        page.set("Annots", vec![comment.into()]);
        let outline = doc.add_object(dictionary! { "Title" => value() });
        doc.catalog_mut().unwrap().set("Outlines", outline);
        let (copy, again) = redacted(doc, &[("Claire Martin", "[PERSONNE_1]")]);
        assert!(again.paragraphs.join(" ").contains(", bonjour"));
        assert!(!raw(&copy).contains("Martin"));
    }

    #[test]
    fn redaction_in_a_form_drawn_elsewhere() {
        // A footer shared by two pages, moved and scaled by its own matrix and
        // by the page.
        let page = "q 1 0 0 1 100 50 cm /Fm Do Q";
        let mut doc = pdf(&[page, page]);
        let pages: Vec<ObjectId> = doc.get_pages().into_values().collect();
        let own = inherited(&doc, pages[0], b"Resources").unwrap();
        let form = doc.add_object(Stream::new(
            dictionary! {
                "Type" => "XObject", "Subtype" => "Form", "Resources" => own,
                "BBox" => vec![0.into(), 0.into(), 600.into(), 100.into()],
                "Matrix" => vec![2.into(), 0.into(), 0.into(), 2.into(), 10.into(), 20.into()],
            },
            b"BT /F1 6 Tf 5 5 Td (Suivi par Claire Martin) Tj ET".to_vec(),
        ));
        for id in pages {
            let page = doc
                .get_object_mut(id)
                .and_then(Object::as_dict_mut)
                .unwrap();
            page.set(
                "Resources",
                dictionary! { "XObject" => dictionary! { "Fm" => form } },
            );
        }
        let before = parse(save(doc.clone())).unwrap();
        let first = &before.source.layout.pages[0].glyphs[0];
        assert_eq!((first.x, first.y, first.size), (120., -80., 12.));

        let (copy, again) = redacted(doc, &[("Claire Martin", "[PERSONNE_1]")]);
        assert!(!raw(&copy).contains("Martin"));
        for (before, after) in before
            .source
            .layout
            .pages
            .iter()
            .zip(&again.source.layout.pages)
        {
            // The label is where the name was: on its baseline, after `par `.
            let name = &before.glyphs["Suivi par ".len()];
            let label = after.glyphs.iter().find(|g| g.text == "[").unwrap();
            assert!((label.y - name.y).abs() < 0.1);
            assert!(label.x >= name.x && label.x < name.x + 20.);
        }
    }

    #[test]
    fn no_pdf_copy_when_text_could_not_be_read() {
        let found = read(&[
            "BT /F1 12 Tf 50 700 Td (Bonjour) Tj ET",
            "BT 50 700 Td (Perdu) Tj ET",
        ]);
        assert!(found.source.refusal.is_some());
        assert!(found.source.redact(&found.paragraphs, &[vec![]]).is_err());
    }
}
