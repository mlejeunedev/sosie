//! Reading and rewriting documents: plain text / Markdown, Word (DOCX), CSV and
//! the text of PDF files.
//!
//! A [`Document`] exposes its text as paragraphs. Detection works on those
//! strings; the replacements come back as [`Edit`]s (byte ranges of a
//! paragraph) and [`Document::write`] applies them to a copy of the original
//! file, keeping everything else as it was.
//!
//! In a DOCX, the text of a paragraph is split into runs (`<w:r><w:t>…`) by
//! formatting, spell checking or revisions: `Jean Dupont` may be `Je` + `an
//! Dupont`. Each paragraph keeps the position of its text nodes, so a
//! replacement spanning several runs goes into the first one and the rest of
//! the original text is removed from the others: the formatting of the
//! surrounding text is kept.
//!
//! The copy of a PDF is a redacted PDF (see [`crate::pdf`]) or, depending on the
//! name chosen for it, a new Word, Markdown or text file with the text alone.

use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use quick_xml::events::{BytesStart, BytesText, Event};
use quick_xml::{Reader, Writer};

use crate::pdf;
use crate::table::{self, Table};

/// The formats the app reads and writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// `.txt`, `.md`, `.markdown`: UTF-8 text, paragraphs separated by a blank line.
    Text,
    /// `.docx`: Word (Office Open XML).
    Docx,
    /// `.csv`, `.tsv`: one paragraph per cell, row after row (see [`Document::table`]).
    Csv,
    /// `.pdf` with a text layer: exported as `.pdf`, `.docx`, `.md` or `.txt`.
    Pdf,
}

impl Format {
    pub fn of(path: &Path) -> Option<Format> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "txt" | "md" | "markdown" | "text" => Some(Format::Text),
            "docx" => Some(Format::Docx),
            "csv" | "tsv" => Some(Format::Csv),
            "pdf" => Some(Format::Pdf),
            _ => None,
        }
    }
}

/// A replacement in a paragraph: `paragraph[start..end]` becomes `replacement`.
#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
}

/// An opened document.
pub struct Document {
    pub path: PathBuf,
    pub format: Format,
    /// The text, paragraph by paragraph, in reading order.
    pub paragraphs: Vec<String>,
    /// What could not be read (scanned pages of a PDF…), to show to the user.
    pub warnings: Vec<String>,
    source: Source,
}

enum Source {
    /// The separator between paragraphs (`\n\n` or `\r\n\r\n`).
    Text {
        separator: &'static str,
    },
    Docx(Docx),
    Csv(Table),
    Pdf(Arc<pdf::Source>),
}

impl Document {
    /// Opens a supported file. Refuses other formats with a clear message.
    pub fn open(path: &Path) -> Result<Document> {
        let format = Format::of(path).with_context(|| {
            format!(
                "unsupported format: {} (supported: .txt, .md, .docx, .csv, .pdf)",
                path.display()
            )
        })?;
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        Self::from_bytes(path, format, bytes)
    }

    pub fn from_bytes(path: &Path, format: Format, bytes: Vec<u8>) -> Result<Document> {
        let mut warnings = Vec::new();
        let (paragraphs, source) = match format {
            Format::Text => {
                let text = String::from_utf8(bytes)
                    .map_err(|_| anyhow::anyhow!("{} is not UTF-8 text", path.display()))?;
                let separator = if text.contains("\r\n") {
                    "\r\n\r\n"
                } else {
                    "\n\n"
                };
                let paragraphs = text.split(separator).map(str::to_string).collect();
                (paragraphs, Source::Text { separator })
            }
            Format::Docx => {
                let docx = Docx::parse(bytes)
                    .with_context(|| format!("reading the Word document {}", path.display()))?;
                let paragraphs = docx.paragraphs().map(|p| p.text.clone()).collect();
                (paragraphs, Source::Docx(docx))
            }
            Format::Csv => {
                let tsv = path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("tsv"));
                let (cells, table) = table::parse(&bytes, tsv)
                    .with_context(|| format!("reading the CSV file {}", path.display()))?;
                (cells, Source::Csv(table))
            }
            Format::Pdf => {
                let text = pdf::parse(bytes)?;
                warnings = text.warnings;
                (text.paragraphs, Source::Pdf(Arc::new(text.source)))
            }
        };
        Ok(Document {
            path: path.to_path_buf(),
            format,
            paragraphs,
            warnings,
            source,
        })
    }

    /// The file contents with `edits` applied (one list per paragraph, sorted
    /// and non-overlapping).
    pub fn render(&self, edits: &[Vec<Edit>]) -> Result<Vec<u8>> {
        let edited = self.edited(edits)?;
        match &self.source {
            Source::Text { separator } => Ok(edited.join(separator).into_bytes()),
            Source::Docx(docx) => docx.render(edits),
            Source::Csv(table) => table::write(&edited, table),
            Source::Pdf(pdf) => pdf.redact(&self.paragraphs, edits),
        }
    }

    /// The paragraphs with `edits` applied.
    fn edited(&self, edits: &[Vec<Edit>]) -> Result<Vec<String>> {
        if edits.len() != self.paragraphs.len() {
            bail!(
                "{} edit lists for {} paragraphs",
                edits.len(),
                self.paragraphs.len()
            );
        }
        Ok(self
            .paragraphs
            .iter()
            .zip(edits)
            .map(|(p, e)| apply(p, e))
            .collect())
    }

    /// The copy of a PDF, in the format of the name chosen for it.
    fn render_pdf_as(&self, edits: &[Vec<Edit>], out: &Path) -> Result<Vec<u8>> {
        let ext = out
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase());
        match ext.as_deref() {
            Some("pdf") => self.render(edits),
            Some("docx") => new_docx(&self.edited(edits)?),
            Some("txt" | "text") => Ok((self.edited(edits)?.join("\n\n") + "\n").into_bytes()),
            Some("md" | "markdown") => {
                // Two trailing spaces: a line break kept inside a paragraph.
                let parts: Vec<String> = self
                    .edited(edits)?
                    .iter()
                    .map(|p| p.replace('\n', "  \n"))
                    .collect();
                Ok((parts.join("\n\n") + "\n").into_bytes())
            }
            _ => bail!("la copie d'un PDF s'enregistre en .pdf, .docx, .md ou .txt"),
        }
    }

    /// The rows and columns of a CSV document.
    pub fn table(&self) -> Option<&Table> {
        match &self.source {
            Source::Csv(table) => Some(table),
            _ => None,
        }
    }

    /// The pages behind the text of a PDF.
    pub fn pdf(&self) -> Option<&Arc<pdf::Source>> {
        match &self.source {
            Source::Pdf(pdf) => Some(pdf),
            _ => None,
        }
    }

    /// Why this PDF cannot be copied as a PDF, if so.
    pub fn pdf_refusal(&self) -> Option<&str> {
        match &self.source {
            Source::Pdf(pdf) => pdf.refusal.as_deref(),
            _ => None,
        }
    }

    /// Writes the edited copy to `out` (never over the original).
    pub fn write(&self, edits: &[Vec<Edit>], out: &Path) -> Result<()> {
        if same_file(&self.path, out) {
            bail!(
                "refusing to overwrite the original document {}",
                out.display()
            );
        }
        let bytes = match self.source {
            Source::Pdf(_) => self.render_pdf_as(edits, out)?,
            _ => self.render(edits)?,
        };
        std::fs::write(out, bytes).with_context(|| format!("writing {}", out.display()))
    }

    /// The suggested output path: `report.docx` -> `report.anonymized.docx`
    /// (a Word document for a PDF that cannot be redacted).
    pub fn default_output(&self) -> PathBuf {
        let stem = self
            .path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "document".into());
        let ext = match self.format {
            Format::Pdf if self.pdf_refusal().is_some() => "docx".into(),
            _ => self
                .path
                .extension()
                .map(|e| e.to_string_lossy().into_owned())
                .unwrap_or_else(|| "txt".into()),
        };
        self.path.with_file_name(format!("{stem}.anonymized.{ext}"))
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// `text` with sorted, non-overlapping `edits` applied.
pub fn apply(text: &str, edits: &[Edit]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for e in edits {
        if e.start < at || e.end > text.len() {
            continue;
        }
        out.push_str(&text[at..e.start]);
        out.push_str(&e.replacement);
        at = e.end;
    }
    out.push_str(&text[at..]);
    out
}

// ---------------------------------------------------------------------------
// DOCX
// ---------------------------------------------------------------------------

/// Parts of a DOCX holding text a reader sees.
fn is_text_part(name: &str) -> bool {
    let Some(file) = name.strip_prefix("word/") else {
        return false;
    };
    matches!(
        file,
        "document.xml" | "footnotes.xml" | "endnotes.xml" | "comments.xml"
    ) || ((file.starts_with("header") || file.starts_with("footer"))
        && file.ends_with(".xml")
        && !file.contains('/'))
}

/// A run of a paragraph's text: a `<w:t>` (editable) or a tab / line break
/// (kept as is).
#[derive(Debug, Clone)]
struct Piece {
    start: usize,
    end: usize,
    /// Ordinal of the `<w:t>`/`<w:delText>` node in its part; `None` for tabs and breaks.
    node: Option<usize>,
}

#[derive(Debug, Clone)]
struct Paragraph {
    text: String,
    pieces: Vec<Piece>,
}

struct Part {
    name: String,
    xml: String,
    paragraphs: Vec<Paragraph>,
}

struct Docx {
    original: Vec<u8>,
    parts: Vec<Part>,
}

/// `w:t`, `w:delText` (text of a deleted revision: still in the file).
fn is_text_node(name: &str) -> bool {
    matches!(name, "w:t" | "w:delText")
}

/// The text of a `&name;` reference.
fn resolve_ref(name: &str) -> Option<String> {
    let c = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        _ => {
            let num = name.strip_prefix('#')?;
            let code = match num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => num.parse().ok()?,
            };
            char::from_u32(code)?
        }
    };
    Some(c.to_string())
}

impl Docx {
    fn parse(original: Vec<u8>) -> Result<Docx> {
        let mut archive = zip::ZipArchive::new(Cursor::new(&original)).context("not a ZIP file")?;
        let mut parts = Vec::new();
        let mut names: Vec<String> = archive
            .file_names()
            .map(|n| n.map(|n| n.into_owned()))
            .collect::<Result<_, _>>()?;
        if !names.iter().any(|n| n == "word/document.xml") {
            bail!("no word/document.xml: not a Word document");
        }
        // Body first, then headers, footers, notes and comments.
        names.sort_by_key(|n| (n != "word/document.xml", n.clone()));
        for name in names.into_iter().filter(|n| is_text_part(n)) {
            let mut xml = String::new();
            archive
                .by_name(&name)?
                .read_to_string(&mut xml)
                .with_context(|| format!("{name} is not UTF-8"))?;
            let paragraphs = parse_paragraphs(&xml).with_context(|| format!("parsing {name}"))?;
            parts.push(Part {
                name,
                xml,
                paragraphs,
            });
        }
        Ok(Docx { original, parts })
    }

    fn paragraphs(&self) -> impl Iterator<Item = &Paragraph> {
        self.parts.iter().flat_map(|p| &p.paragraphs)
    }

    fn render(&self, edits: &[Vec<Edit>]) -> Result<Vec<u8>> {
        let mut rewritten: HashMap<&str, Vec<u8>> = HashMap::new();
        let mut offset = 0;
        for part in &self.parts {
            let n = part.paragraphs.len();
            let part_edits = &edits[offset..offset + n];
            offset += n;
            rewritten.insert(&part.name, rewrite_part(part, part_edits)?);
        }

        let mut archive = zip::ZipArchive::new(Cursor::new(&self.original))?;
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for i in 0..archive.len() {
            let file = archive.by_index_raw(i)?;
            let name = file.name()?.into_owned();
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            if let Some(bytes) = rewritten.get(name.as_str()) {
                drop(file);
                out.start_file(name.as_str(), options)?;
                out.write_all(bytes)?;
            } else if name == "docProps/core.xml" || name == "docProps/app.xml" {
                drop(file);
                let mut xml = String::new();
                archive.by_index(i)?.read_to_string(&mut xml)?;
                out.start_file(name.as_str(), options)?;
                out.write_all(&clear_metadata(&xml)?)?;
            } else {
                out.raw_copy_file(file)?;
            }
        }
        Ok(out.finish()?.into_inner())
    }
}

/// The paragraphs (`<w:p>`) of a part, nested ones (text boxes) included, in
/// document order of their start.
fn parse_paragraphs(xml: &str) -> Result<Vec<Paragraph>> {
    let mut reader = Reader::from_str(xml);
    let mut paragraphs: Vec<Paragraph> = Vec::new();
    // Indices in `paragraphs` of the open `<w:p>`, innermost last.
    let mut open: Vec<usize> = Vec::new();
    let mut node = 0usize;
    let mut in_text: Option<usize> = None; // ordinal of the open text node

    let push = |paragraphs: &mut Vec<Paragraph>, open: &[usize], s: &str, node: Option<usize>| {
        if let Some(&p) = open.last() {
            let para = &mut paragraphs[p];
            // Consecutive pieces of the same node are one piece.
            if let (Some(last), Some(_)) = (para.pieces.last_mut(), node)
                && last.node == node
                && last.end == para.text.len()
            {
                para.text.push_str(s);
                last.end = para.text.len();
                return;
            }
            let start = para.text.len();
            para.text.push_str(s);
            para.pieces.push(Piece {
                start,
                end: para.text.len(),
                node,
            });
        }
    };

    loop {
        match reader.read_event()? {
            Event::Start(e) => match e.name().as_ref() {
                "w:p" => {
                    paragraphs.push(Paragraph {
                        text: String::new(),
                        pieces: Vec::new(),
                    });
                    open.push(paragraphs.len() - 1);
                }
                name if is_text_node(name) => {
                    in_text = Some(node);
                    // An empty node still takes its ordinal.
                    push(&mut paragraphs, &open, "", Some(node));
                    node += 1;
                }
                _ => {}
            },
            Event::Empty(e) => match e.name().as_ref() {
                "w:p" => paragraphs.push(Paragraph {
                    text: String::new(),
                    pieces: Vec::new(),
                }),
                "w:tab" => push(&mut paragraphs, &open, "\t", None),
                "w:br" | "w:cr" => push(&mut paragraphs, &open, "\n", None),
                name if is_text_node(name) => node += 1,
                _ => {}
            },
            Event::Text(t) if in_text.is_some() => {
                push(&mut paragraphs, &open, &t.xml10_content(), in_text);
            }
            Event::GeneralRef(r) if in_text.is_some() => {
                let s = resolve_ref(&r).unwrap_or_default();
                push(&mut paragraphs, &open, &s, in_text);
            }
            Event::CData(c) if in_text.is_some() => {
                push(&mut paragraphs, &open, &c.xml10_content(), in_text);
            }
            Event::End(e) => match e.name().as_ref() {
                "w:p" => {
                    open.pop();
                }
                name if is_text_node(name) => in_text = None,
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    // Drop empty pieces created for empty nodes (kept their ordinal only).
    for p in &mut paragraphs {
        p.pieces.retain(|piece| piece.end > piece.start);
    }
    Ok(paragraphs)
}

/// The new content of every text node touched by `edits`.
fn node_texts(paragraphs: &[Paragraph], edits: &[Vec<Edit>]) -> HashMap<usize, String> {
    let mut out = HashMap::new();
    for (para, edits) in paragraphs.iter().zip(edits) {
        if edits.is_empty() {
            continue;
        }
        for piece in &para.pieces {
            let Some(node) = piece.node else { continue };
            let mut text = String::new();
            let mut at = piece.start;
            for e in edits {
                if e.end <= piece.start || e.start >= piece.end {
                    // An edit starting in a tab/break before this node lands here.
                    continue;
                }
                let from = e.start.max(piece.start);
                text.push_str(&para.text[at.min(from)..from]);
                // The replacement goes where the edited text starts.
                if e.start >= piece.start || starts_in_fixed_piece(para, e.start, piece.start) {
                    text.push_str(&e.replacement);
                }
                at = e.end.min(piece.end);
            }
            text.push_str(&para.text[at.min(piece.end)..piece.end]);
            out.insert(node, text);
        }
    }
    out
}

/// The edit starts in a tab or break piece and `piece_start` is the first
/// editable piece after it.
fn starts_in_fixed_piece(para: &Paragraph, edit_start: usize, piece_start: usize) -> bool {
    para.pieces.iter().any(|p| {
        p.node.is_none() && p.start <= edit_start && edit_start < p.end && p.end == piece_start
    })
}

/// `xml:space="preserve"` on a text node, so leading/trailing spaces of a
/// replacement survive.
fn preserve_space(e: &BytesStart) -> BytesStart<'static> {
    let mut out = e.to_owned();
    let has = e
        .attributes()
        .flatten()
        .any(|a| a.key.as_ref() == "xml:space");
    if !has {
        out.push_attribute(("xml:space", "preserve"));
    }
    out
}

/// Authors of comments and revisions (`w:author`, `w:initials`) are people too.
fn anonymize_authors(e: &BytesStart) -> Option<BytesStart<'static>> {
    let attrs: Vec<_> = e.attributes().flatten().collect();
    if !attrs
        .iter()
        .any(|a| matches!(a.key.as_ref(), "w:author" | "w:initials"))
    {
        return None;
    }
    let mut out = BytesStart::new(e.name().as_ref().to_string());
    for a in attrs {
        let key = a.key.as_ref().to_string();
        let value = match a.key.as_ref() {
            "w:author" => "Sosie".to_string(),
            "w:initials" => "S".to_string(),
            _ => a.value.into_owned(),
        };
        out.push_attribute(quick_xml::events::attributes::Attribute {
            key: quick_xml::name::QName(&key),
            value: std::borrow::Cow::Owned(value),
        });
    }
    Some(out.into_owned())
}

fn rewrite_part(part: &Part, edits: &[Vec<Edit>]) -> Result<Vec<u8>> {
    let texts = node_texts(&part.paragraphs, edits);
    let mut reader = Reader::from_str(&part.xml);
    let mut writer = Writer::new(Vec::with_capacity(part.xml.len()));
    let mut node = 0usize;
    let mut replacing: Option<String> = None;
    loop {
        let event = reader.read_event()?;
        match &event {
            Event::Start(e) if is_text_node(e.name().as_ref()) => {
                let current = node;
                node += 1;
                if let Some(text) = texts.get(&current) {
                    replacing = Some(text.clone());
                    writer.write_event(Event::Start(preserve_space(e)))?;
                    continue;
                }
            }
            Event::Empty(e) if is_text_node(e.name().as_ref()) => node += 1,
            Event::Text(_) | Event::GeneralRef(_) | Event::CData(_) if replacing.is_some() => {
                continue;
            }
            Event::End(e) if is_text_node(e.name().as_ref()) => {
                if let Some(text) = replacing.take() {
                    writer.write_event(Event::Text(BytesText::new(&text)))?;
                }
            }
            Event::Start(e) => {
                if let Some(anon) = anonymize_authors(e) {
                    writer.write_event(Event::Start(anon))?;
                    continue;
                }
            }
            Event::Empty(e) => {
                if let Some(anon) = anonymize_authors(e) {
                    writer.write_event(Event::Empty(anon))?;
                    continue;
                }
            }
            Event::Eof => break,
            _ => {}
        }
        writer.write_event(event)?;
    }
    Ok(writer.into_inner())
}

/// Empties the author fields of `docProps/core.xml` and `docProps/app.xml`
/// (creator, last modified by, manager, company).
fn clear_metadata(xml: &str) -> Result<Vec<u8>> {
    const PERSONAL: &[&str] = &["dc:creator", "cp:lastModifiedBy", "Manager", "Company"];
    let mut reader = Reader::from_str(xml);
    let mut writer = Writer::new(Vec::with_capacity(xml.len()));
    let mut skipping = false;
    loop {
        let event = reader.read_event()?;
        match &event {
            Event::Start(e) if PERSONAL.contains(&e.name().as_ref()) => skipping = true,
            Event::End(e) if PERSONAL.contains(&e.name().as_ref()) => skipping = false,
            Event::Text(_) | Event::GeneralRef(_) | Event::CData(_) if skipping => continue,
            Event::Eof => break,
            _ => {}
        }
        writer.write_event(event)?;
    }
    Ok(writer.into_inner())
}

/// A new Word document with these paragraphs (line breaks and tabs kept).
fn new_docx(paragraphs: &[String]) -> Result<Vec<u8>> {
    const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
    const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
    let mut body = String::new();
    for paragraph in paragraphs {
        body.push_str("<w:p><w:r>");
        for (i, line) in paragraph.split('\n').enumerate() {
            if i > 0 {
                body.push_str("<w:br/>");
            }
            for (j, text) in line.split('\t').enumerate() {
                if j > 0 {
                    body.push_str("<w:tab/>");
                }
                body.push_str(r#"<w:t xml:space="preserve">"#);
                body.push_str(&quick_xml::escape::escape(text));
                body.push_str("</w:t>");
            }
        }
        body.push_str("</w:r></w:p>");
    }
    let files = [
        (
            "[Content_Types].xml",
            format!(
                r#"{HEAD}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#
            ),
        ),
        (
            "_rels/.rels",
            format!(
                r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#
            ),
        ),
        (
            "word/_rels/document.xml.rels",
            format!(
                r#"{HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#
            ),
        ),
        (
            "word/styles.xml",
            format!(
                r#"{HEAD}<w:styles {W}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:cs="Calibri"/><w:sz w:val="22"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style></w:styles>"#
            ),
        ),
        (
            "word/document.xml",
            format!(
                r#"{HEAD}<w:document {W}><w:body>{body}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1417" w:right="1417" w:bottom="1417" w:left="1417" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr></w:body></w:document>"#
            ),
        ),
    ];
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, content) in files {
        out.start_file(name, options)?;
        out.write_all(content.as_bytes())?;
    }
    Ok(out.finish()?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A minimal DOCX: `[Content_Types].xml`, the body and the metadata.
    pub(crate) fn docx(body: &str) -> Vec<u8> {
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        let files = [
            (
                "[Content_Types].xml",
                r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_string(),
            ),
            (
                "word/document.xml",
                format!(
                    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>"#
                ),
            ),
            (
                "docProps/core.xml",
                r#"<?xml version="1.0"?><cp:coreProperties xmlns:cp="c" xmlns:dc="d"><dc:creator>Jean Dupont</dc:creator><cp:lastModifiedBy>Jean Dupont</cp:lastModifiedBy><dc:title>Lettre</dc:title></cp:coreProperties>"#.to_string(),
            ),
        ];
        for (name, content) in files {
            out.start_file(name, options).unwrap();
            out.write_all(content.as_bytes()).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    fn read_part(bytes: &[u8], name: &str) -> String {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut s = String::new();
        archive
            .by_name(name)
            .unwrap()
            .read_to_string(&mut s)
            .unwrap();
        s
    }

    fn edit(text: &str, needle: &str, replacement: &str) -> Edit {
        let start = text.find(needle).unwrap();
        Edit {
            start,
            end: start + needle.len(),
            replacement: replacement.into(),
        }
    }

    #[test]
    fn text_paragraphs_round_trip() {
        let doc = Document::from_bytes(
            Path::new("a.txt"),
            Format::Text,
            b"Bonjour Jean Dupont,\n\nMerci.\n".to_vec(),
        )
        .unwrap();
        assert_eq!(doc.paragraphs, ["Bonjour Jean Dupont,", "Merci.\n"]);
        let edits = vec![
            vec![edit(&doc.paragraphs[0], "Jean Dupont", "[PERSONNE_1]")],
            vec![],
        ];
        assert_eq!(
            doc.render(&edits).unwrap(),
            b"Bonjour [PERSONNE_1],\n\nMerci.\n"
        );
    }

    #[test]
    fn docx_entity_split_across_runs_keeps_formatting() {
        // `Jean Dupont` is split in two runs, the second one bold.
        let body = r#"<w:p><w:r><w:t xml:space="preserve">Bonjour Je</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>an Dupont</w:t></w:r><w:r><w:t>, à bientôt &amp; merci.</w:t></w:r></w:p><w:p><w:r><w:t>Signé</w:t><w:tab/><w:t>J. D.</w:t></w:r></w:p>"#;
        let doc = Document::from_bytes(Path::new("a.docx"), Format::Docx, docx(body)).unwrap();
        assert_eq!(
            doc.paragraphs,
            ["Bonjour Jean Dupont, à bientôt & merci.", "Signé\tJ. D."]
        );

        let edits = vec![
            vec![edit(&doc.paragraphs[0], "Jean Dupont", "[PERSONNE_1]")],
            vec![],
        ];
        let out = doc.render(&edits).unwrap();
        let xml = read_part(&out, "word/document.xml");
        assert!(
            xml.contains(r#"<w:t xml:space="preserve">Bonjour [PERSONNE_1]</w:t>"#),
            "{xml}"
        );
        // The bold run is emptied, the formatting element is untouched.
        assert!(
            xml.contains(r#"<w:rPr><w:b/></w:rPr><w:t xml:space="preserve"></w:t>"#),
            "{xml}"
        );
        assert!(xml.contains("à bientôt &amp; merci."), "{xml}");

        // The copy opens again with the new text, and the author is gone.
        let again = Document::from_bytes(Path::new("b.docx"), Format::Docx, out.clone()).unwrap();
        assert_eq!(
            again.paragraphs[0],
            "Bonjour [PERSONNE_1], à bientôt & merci."
        );
        let core = read_part(&out, "docProps/core.xml");
        assert!(!core.contains("Jean Dupont"), "{core}");
        assert!(core.contains("<dc:title>Lettre</dc:title>"), "{core}");
    }

    #[test]
    fn docx_revision_authors_are_anonymized() {
        let body = r#"<w:p><w:ins w:id="1" w:author="Claire Martin" w:date="2024-01-01T00:00:00Z"><w:r><w:t>ajout</w:t></w:r></w:ins><w:del w:id="2" w:author="Claire Martin"><w:r><w:delText>claire@exemple.fr</w:delText></w:r></w:del></w:p>"#;
        let doc = Document::from_bytes(Path::new("a.docx"), Format::Docx, docx(body)).unwrap();
        // Deleted text is still in the file: it is analyzed too.
        assert_eq!(doc.paragraphs, ["ajoutclaire@exemple.fr"]);
        let edits = vec![vec![edit(
            &doc.paragraphs[0],
            "claire@exemple.fr",
            "[EMAIL_1]",
        )]];
        let xml = read_part(&doc.render(&edits).unwrap(), "word/document.xml");
        assert!(!xml.contains("Claire Martin"), "{xml}");
        assert!(!xml.contains("claire@exemple.fr"), "{xml}");
        assert!(xml.contains(r#"w:author="Sosie""#), "{xml}");
    }

    #[test]
    fn new_docx_reads_back() {
        let paragraphs = ["A & B <c>\tLyon".to_string(), "ligne 1\nligne 2".into()];
        let bytes = new_docx(&paragraphs).unwrap();
        let doc = Document::from_bytes(Path::new("a.docx"), Format::Docx, bytes).unwrap();
        assert_eq!(doc.paragraphs, paragraphs);
    }

    #[test]
    fn refuses_unknown_formats_and_overwriting() {
        assert!(Document::open(Path::new("photo.png")).is_err());
        let dir = std::env::temp_dir().join("sosie-desktop-test-overwrite");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        std::fs::write(&path, "x").unwrap();
        let doc = Document::open(&path).unwrap();
        assert!(doc.write(&[vec![]], &path).is_err());
        assert_eq!(doc.default_output(), dir.join("a.anonymized.txt"));
    }
}
