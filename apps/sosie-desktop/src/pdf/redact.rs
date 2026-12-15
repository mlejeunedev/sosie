//! Writing a redacted copy of a PDF, layout kept.
//!
//! The glyphs of a masked value are **removed** from the drawing instructions,
//! not covered: nothing is left to select under the box. The glyphs around them
//! do not move. What else could hold a value (metadata, outline, comments, form
//! fields, links, attachments, scripts, accessibility text) is dropped by
//! rebuilding the catalog and the pages from the keys needed to draw them.
//!
//! The copy is then read again ([`verify`]): it must hold exactly the glyphs
//! that were kept, at the same place, and none of the masked values. Otherwise
//! there is no copy.

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, bail, ensure};
use pdf_extract::content::{Content, Operation};
use pdf_extract::{Dictionary, Document as Pdf, Object, ObjectId, Stream, StringFormat};

use super::{Glyph, Layout, MAX_DEPTH, PageLayout, clean, fresh_name, inherited, load, resolve};
use crate::document::{Edit, apply};

/// A masked stretch of one line, in the coordinates of its glyphs.
#[derive(Debug, Clone)]
struct Mark {
    dir: (f64, f64),
    x0: f64,
    x1: f64,
    y: f64,
    size: f64,
    /// Drawn in the box; empty for the other lines of a value cut in two.
    label: String,
    /// Width the label may take without running into the next word.
    room: f64,
}

impl Mark {
    fn same_baseline(&self, g: &Glyph, tolerance: f64) -> bool {
        g.dir.0 * self.dir.0 + g.dir.1 * self.dir.1 > 0.99
            && (g.y - self.y).abs() < tolerance * self.size
    }
}

/// What changes on a page.
#[derive(Default)]
struct PageEdits {
    removed: HashSet<u32>,
    marks: Vec<Mark>,
}

pub(super) fn redact(
    bytes: &[u8],
    layout: &Layout,
    paragraphs: &[String],
    edits: &[Vec<Edit>],
) -> Result<Vec<u8>> {
    let mut pages: Vec<PageEdits> = layout.pages.iter().map(|_| PageEdits::default()).collect();
    for ((text, map), edits) in paragraphs.iter().zip(&layout.paragraphs).zip(edits) {
        for edit in edits {
            let ids = map.between(text, edit.start..edit.end);
            mark(
                &layout.pages[map.page],
                &ids,
                &edit.replacement,
                &mut pages[map.page],
            )?;
        }
    }

    let mut pdf = load(bytes)?;
    let mut kept_forms = HashSet::new();
    let mut new_pages = Vec::with_capacity(pages.len());
    for (page, changes) in layout.pages.iter().zip(&pages) {
        new_pages.push(rewrite_page(&mut pdf, page, changes, &mut kept_forms)?);
    }
    rebuild(&mut pdf, new_pages, &kept_forms)?;
    let mut out = Vec::new();
    pdf.save_to(&mut out).context("écriture du PDF")?;

    verify(&out, layout, &pages, paragraphs, edits)
        .context("contrôle de la copie PDF (essayez une copie .docx)")?;
    Ok(out)
}

/// The stretches covered by the glyphs `ids` of a page, one per line.
fn stretches(page: &PageLayout, ids: &[u32]) -> Vec<Mark> {
    let mut marks: Vec<Mark> = Vec::new();
    for &id in ids {
        let g = &page.glyphs[id as usize];
        let end = g.x + g.advance.max(0.);
        match marks.last_mut() {
            Some(m) if m.same_baseline(g, 0.5) && g.x > m.x1 - 0.5 * m.size => {
                m.x1 = m.x1.max(end);
                m.size = m.size.max(g.size);
            }
            _ => marks.push(Mark {
                dir: g.dir,
                x0: g.x,
                x1: end,
                y: g.y,
                size: g.size,
                label: String::new(),
                room: 0.,
            }),
        }
    }
    marks
}

/// [`stretches`] as rectangles (`x0, y0, x1, y1`) in the coordinates of the page.
pub(super) fn boxes(page: &PageLayout, ids: &[u32]) -> Vec<[f64; 4]> {
    stretches(page, ids)
        .into_iter()
        .map(|m| {
            let (dx, dy) = m.dir;
            let corner = |x: f64, y: f64| (x * dx + y * dy, x * dy - y * dx);
            let a = corner(m.x0, m.y + 0.22 * m.size);
            let b = corner(m.x1, m.y - 0.78 * m.size);
            [a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)]
        })
        .collect()
}

/// Marks the glyphs `ids` of a page for removal, with whatever else is drawn at
/// the same place: doubled letters, shadows, unreadable glyphs.
fn mark(page: &PageLayout, ids: &[u32], label: &str, out: &mut PageEdits) -> Result<()> {
    let mut marks = stretches(page, ids);
    let widest = marks
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| (a.x1 - a.x0).total_cmp(&(b.x1 - b.x0)))
        .map(|(i, _)| i)
        .context("donnée introuvable dans la page")?;
    marks[widest].label = printable(label);

    out.removed.extend(ids);
    for m in &mut marks {
        // Up to the next word, or to the right edge of the text of the page.
        let (mut next, mut right) = (f64::INFINITY, m.x1);
        for (id, g) in page.glyphs.iter().enumerate() {
            if !m.same_baseline(g, f64::INFINITY) {
                continue;
            }
            let center = g.x + g.advance.max(0.) / 2.;
            if m.same_baseline(g, 0.35) && center > m.x0 && center < m.x1 {
                out.removed.insert(id as u32);
            } else if !g.text.trim().is_empty() {
                right = right.max(g.x + g.advance);
                if m.same_baseline(g, 0.8) && center >= m.x1 {
                    next = next.min(g.x - 0.15 * m.size);
                }
            }
        }
        m.room = next.min(right).max(m.x1) - m.x0;
    }
    out.marks.append(&mut marks);
    Ok(())
}

// ---------------------------------------------------------------------------
// Removing glyphs
// ---------------------------------------------------------------------------

/// Walks the drawing instructions of a page in the order the glyphs were read.
struct Rewriter<'a> {
    pdf: &'a mut Pdf,
    /// Glyphs drawn by each shown string.
    strings: &'a [u32],
    /// For a string, the glyphs to remove and the move replacing each of them.
    remove: HashMap<u32, HashMap<u32, f64>>,
    next: u32,
    /// Forms drawn as they are somewhere.
    kept_forms: &'a mut HashSet<ObjectId>,
    /// `q` minus `Q` at the end of the page, and its lowest value.
    depth: (i64, i64),
}

/// The page as a new object, its masked glyphs removed and the labels drawn.
fn rewrite_page(
    pdf: &mut Pdf,
    page: &PageLayout,
    changes: &PageEdits,
    kept_forms: &mut HashSet<ObjectId>,
) -> Result<ObjectId> {
    const KEPT: &[&[u8]] = &[
        b"MediaBox",
        b"CropBox",
        b"BleedBox",
        b"TrimBox",
        b"ArtBox",
        b"Rotate",
        b"UserUnit",
        b"Group",
    ];
    let mut dict = Dictionary::new();
    dict.set("Type", Object::Name(b"Page".to_vec()));
    for key in KEPT {
        if let Some(value) = inherited(pdf, page.id, key) {
            dict.set(*key, value);
        }
    }
    let resources = match inherited(pdf, page.id, b"Resources") {
        Some(Object::Dictionary(d)) => d,
        _ => Dictionary::new(),
    };

    let mut remove: HashMap<u32, HashMap<u32, f64>> = HashMap::new();
    for &id in &changes.removed {
        let g = &page.glyphs[id as usize];
        ensure!(g.shift.is_finite(), "texte non modifiable");
        remove.entry(g.string).or_default().insert(g.index, g.shift);
    }
    let content = pdf.get_page_content(page.id)?;
    let mut rewriter = Rewriter {
        pdf,
        strings: &page.strings,
        remove,
        next: 0,
        kept_forms,
        depth: (0, 0),
    };
    let rewritten = rewriter.stream(&content, &resources, 0)?;
    ensure!(
        rewriter.next as usize == page.strings.len(),
        "structure de page non prise en charge"
    );
    let (net, lowest) = rewriter.depth;
    let (content, mut resources) = rewritten.unwrap_or((content, resources));

    // Whatever state the page leaves behind, the labels start from a clean one.
    let before = 1 - lowest;
    let mut all = b"q\n".repeat(before as usize);
    all.extend(content);
    all.push(b'\n');
    all.extend(b"Q\n".repeat((before + net) as usize));
    if !changes.marks.is_empty() {
        let mut fonts = match resolve(pdf, &resources, b"Font") {
            Some(Object::Dictionary(d)) => d.clone(),
            _ => Dictionary::new(),
        };
        let name = fresh_name(&fonts, "SosieF");
        let mut font = Dictionary::new();
        for (key, value) in [
            ("Type", "Font"),
            ("Subtype", "Type1"),
            ("BaseFont", "Helvetica"),
            ("Encoding", "WinAnsiEncoding"),
        ] {
            font.set(key, Object::Name(value.into()));
        }
        fonts.set(name.clone(), pdf.add_object(font));
        resources.set("Font", fonts);
        all.extend(encode(draw_marks(&changes.marks, &name))?);
    }
    dict.set("Resources", resources);
    dict.set(
        "Contents",
        pdf.add_object(compressed(Dictionary::new(), all)),
    );
    Ok(pdf.add_object(dict))
}

fn compressed(dict: Dictionary, content: Vec<u8>) -> Stream {
    let mut stream = Stream::new(dict, content);
    // Left as is when it does not shrink.
    let _ = stream.compress();
    stream
}

impl Rewriter<'_> {
    /// The instructions without the masked glyphs, and the resources they need.
    /// `None` when nothing changes.
    fn stream(
        &mut self,
        content: &[u8],
        resources: &Dictionary,
        depth: usize,
    ) -> Result<Option<(Vec<u8>, Dictionary)>> {
        ensure!(depth < MAX_DEPTH, "structure de page trop profonde");
        let decoded = Content::decode_strict(content)?;
        let mut resources = resources.clone();
        let mut changed = false;
        let mut out = Vec::with_capacity(decoded.operations.len());
        for mut op in decoded.operations {
            match op.operator.as_str() {
                "q" | "Q" if depth == 0 => {
                    self.depth.0 += if op.operator == "q" { 1 } else { -1 };
                    self.depth.1 = self.depth.1.min(self.depth.0);
                }
                "Tj" | "'" if !op.operands.is_empty() => {
                    if let Some(array) = self.show(&op.operands[0])? {
                        changed = true;
                        if op.operator == "'" {
                            out.push(Operation::new("T*", vec![]));
                        }
                        op = Operation::new("TJ", vec![array.into()]);
                    }
                }
                "\"" if op.operands.len() == 3 => {
                    if let Some(array) = self.show(&op.operands[2])? {
                        changed = true;
                        out.push(Operation::new("Tw", vec![op.operands[0].clone()]));
                        out.push(Operation::new("Tc", vec![op.operands[1].clone()]));
                        out.push(Operation::new("T*", vec![]));
                        op = Operation::new("TJ", vec![array.into()]);
                    }
                }
                "TJ" => {
                    if let Some(Object::Array(items)) = op.operands.first() {
                        let mut array = Vec::with_capacity(items.len());
                        for item in items {
                            match self.show(item)? {
                                Some(parts) => {
                                    changed = true;
                                    array.extend(parts);
                                }
                                None => array.push(item.clone()),
                            }
                        }
                        op.operands = vec![array.into()];
                    }
                }
                "BDC" => {
                    // Replacement text for screen readers and copy-paste.
                    if let Some(Object::Dictionary(d)) = op.operands.get_mut(1) {
                        for key in HIDDEN_TEXT {
                            changed |= d.remove(key).is_some();
                        }
                    }
                }
                "Do" => {
                    if let Some(name) = self.form(&op, &mut resources, depth)? {
                        changed = true;
                        op.operands = vec![Object::Name(name)];
                    }
                }
                _ => {}
            }
            out.push(op);
        }
        if changed {
            Ok(Some((encode(out)?, resources)))
        } else {
            Ok(None)
        }
    }

    /// A shown string as a `TJ` array without its masked glyphs: each one is
    /// replaced by a move of the same width. `None` when it is untouched.
    fn show(&mut self, string: &Object) -> Result<Option<Vec<Object>>> {
        let Object::String(bytes, format) = string else {
            return Ok(None);
        };
        let ordinal = self.next;
        self.next += 1;
        let Some(remove) = self.remove.get(&ordinal) else {
            return Ok(None);
        };
        // Bytes per glyph: 1 for simple fonts, usually 2 for the others.
        let glyphs = self.strings.get(ordinal as usize).copied().unwrap_or(0) as usize;
        ensure!(
            glyphs > 0 && bytes.len().is_multiple_of(glyphs),
            "police non prise en charge"
        );
        let mut array = Vec::new();
        let mut kept: Vec<u8> = Vec::new();
        let mut shift = 0.;
        for (i, code) in bytes.chunks(bytes.len() / glyphs).enumerate() {
            if let Some(s) = remove.get(&(i as u32)) {
                if !kept.is_empty() {
                    array.push(Object::String(std::mem::take(&mut kept), *format));
                }
                shift += s;
            } else {
                if shift != 0. {
                    array.push(Object::Real(shift as f32));
                    shift = 0.;
                }
                kept.extend(code);
            }
        }
        if !kept.is_empty() {
            array.push(Object::String(kept, *format));
        }
        if shift != 0. {
            array.push(Object::Real(shift as f32));
        }
        Ok(Some(array))
    }

    /// A form (letterhead, stamp…) drawn by `Do`. When it holds masked glyphs,
    /// draws a copy of its own: the form may be shared. Returns the new name.
    fn form(
        &mut self,
        op: &Operation,
        resources: &mut Dictionary,
        depth: usize,
    ) -> Result<Option<Vec<u8>>> {
        let name = op.operands.first().context("Do").map(Object::as_name)??;
        let Some(Object::Dictionary(forms)) = resolve(self.pdf, resources, b"XObject") else {
            bail!("structure de page non prise en charge");
        };
        let mut forms = forms.clone();
        let id = forms.get(name).and_then(Object::as_reference)?;
        let form = self.pdf.get_object(id).and_then(Object::as_stream)?;
        if matches!(
            form.dict.get(b"Subtype").and_then(Object::as_name),
            Ok(b"Image")
        ) {
            return Ok(None);
        }
        let mut dict = form.dict.clone();
        let content = form
            .decompressed_content()
            .unwrap_or_else(|_| form.content.clone());
        let own = match resolve(self.pdf, &dict, b"Resources") {
            Some(Object::Dictionary(d)) => d.clone(),
            _ => resources.clone(),
        };
        let Some((content, own)) = self.stream(&content, &own, depth + 1)? else {
            self.kept_forms.insert(id);
            return Ok(None);
        };
        for key in [&b"Filter"[..], b"DecodeParms", b"Length"] {
            dict.remove(key);
        }
        dict.set("Resources", own);
        let new = self.pdf.add_object(compressed(dict, content));
        self.kept_forms.insert(new);
        let name = fresh_name(&forms, "SosieX");
        forms.set(name.clone(), new);
        resources.set("XObject", forms);
        Ok(Some(name))
    }
}

/// [`Content::encode`], with inline images, which it does not write back.
fn encode(operations: Vec<Operation>) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    for mut op in operations {
        if op.operator == "BI" {
            let Some(Object::Stream(image)) = op.operands.pop() else {
                bail!("image intégrée non prise en charge");
            };
            out.extend(b"BI ");
            let keys = image
                .dict
                .iter()
                .flat_map(|(k, v)| [Object::Name(k.clone()), v.clone()])
                .collect();
            let operations = vec![Operation::new("ID", keys)];
            out.extend(Content { operations }.encode()?);
            out.push(b' ');
            out.extend(&image.content);
            out.extend(b"\nEI\n");
        } else {
            let operations = vec![op];
            out.extend(Content { operations }.encode()?);
            out.push(b'\n');
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Drawing labels
// ---------------------------------------------------------------------------

/// Widths of Helvetica, `' '..='~'`, in thousandths of the font size.
#[rustfmt::skip]
const HELVETICA: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278,
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556,
    1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778,
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556,
    333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556,
    556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

fn text_width(text: &str) -> f64 {
    use unicode_normalization::UnicodeNormalization;
    text.chars()
        .map(|c| {
            // An accented letter is as wide as the plain one.
            let base = c.nfd().next().unwrap_or(c) as usize;
            let width = base.checked_sub(32).and_then(|i| HELVETICA.get(i));
            f64::from(width.copied().unwrap_or(1000)) / 1000.
        })
        .sum()
}

/// One byte per character in the encoding of the label font.
fn winansi(c: char) -> Option<u8> {
    let mut buffer = [0; 4];
    let (bytes, _, unknown) = encoding_rs::WINDOWS_1252.encode(c.encode_utf8(&mut buffer));
    (!unknown && bytes.len() == 1 && !c.is_control()).then(|| bytes[0])
}

fn printable(label: &str) -> String {
    label
        .chars()
        .map(|c| if winansi(c).is_some() { c } else { '?' })
        .collect()
}

fn draw_marks(marks: &[Mark], font: &[u8]) -> Vec<Operation> {
    let real = |v: f64| Object::Real(v as f32);
    let mut out = Vec::new();
    for m in marks {
        let (dx, dy) = m.dir;
        let pad = 0.1 * m.size;
        let natural = text_width(&m.label);
        let size = (0.85 * m.size).min((m.room - 2. * pad).max(0.1) / natural.max(0.01));
        let width = if m.label.is_empty() {
            m.x1 - m.x0
        } else {
            (m.x1 - m.x0).max(natural * size + 2. * pad)
        };
        out.push(Operation::new("q", vec![]));
        // Origin at the start of the baseline, along the direction of the text.
        let origin = (m.x0 * dx + m.y * dy, m.x0 * dy - m.y * dx);
        out.push(Operation::new(
            "cm",
            [dx, dy, -dy, dx, origin.0, origin.1].map(real).to_vec(),
        ));
        out.push(Operation::new("g", vec![real(0.88)]));
        out.push(Operation::new(
            "re",
            [0., -0.22 * m.size, width, m.size].map(real).to_vec(),
        ));
        out.push(Operation::new("f", vec![]));
        if !m.label.is_empty() {
            let text = m.label.chars().filter_map(winansi).collect();
            out.push(Operation::new("BT", vec![]));
            out.push(Operation::new("g", vec![real(0.1)]));
            out.push(Operation::new(
                "Tf",
                vec![Object::Name(font.to_vec()), real(size)],
            ));
            out.push(Operation::new(
                "Td",
                vec![real((width - natural * size) / 2.), real(0.)],
            ));
            out.push(Operation::new(
                "Tj",
                vec![Object::String(text, StringFormat::Literal)],
            ));
            out.push(Operation::new("ET", vec![]));
        }
        out.push(Operation::new("Q", vec![]));
    }
    out
}

// ---------------------------------------------------------------------------
// Everything but the pages
// ---------------------------------------------------------------------------

/// Text a reader does not see on the page.
const HIDDEN_TEXT: &[&[u8]] = &[b"ActualText", b"Alt", b"E"];

/// A new catalog and page tree: only what draws the pages stays reachable, and
/// only that is written.
fn rebuild(pdf: &mut Pdf, pages: Vec<ObjectId>, kept_forms: &HashSet<ObjectId>) -> Result<()> {
    let old = pdf.catalog()?.clone();
    let tree = pdf.new_object_id();
    for id in &pages {
        pdf.get_object_mut(*id)?.as_dict_mut()?.set("Parent", tree);
    }
    let mut node = Dictionary::new();
    node.set("Type", Object::Name(b"Pages".to_vec()));
    node.set("Count", pages.len() as i64);
    node.set(
        "Kids",
        pages.into_iter().map(Object::from).collect::<Vec<_>>(),
    );
    pdf.objects.insert(tree, node.into());
    let mut catalog = Dictionary::new();
    catalog.set("Type", Object::Name(b"Catalog".to_vec()));
    catalog.set("Pages", tree);
    // Which layers are visible, and the language of the document.
    for key in [&b"OCProperties"[..], b"Lang"] {
        if let Ok(value) = old.get(key) {
            catalog.set(key, value.clone());
        }
    }
    let root = pdf.add_object(catalog);
    pdf.trailer = Dictionary::new();
    pdf.trailer.set("Root", root);

    // Scrub what is reachable, drop the rest.
    let mut seen = HashSet::from([root]);
    let mut queue = vec![root];
    while let Some(id) = queue.pop() {
        let Some(object) = pdf.objects.get_mut(&id) else {
            continue;
        };
        scrub(object);
        if let Object::Stream(stream) = object
            && !kept_forms.contains(&id)
        {
            drop_text(stream);
        }
        references(object, &mut |r| {
            if seen.insert(r) {
                queue.push(r);
            }
        });
    }
    pdf.objects.retain(|id, _| seen.contains(id));
    Ok(())
}

fn scrub(object: &mut Object) {
    let dict = match object {
        Object::Array(items) => return items.iter_mut().for_each(scrub),
        Object::Dictionary(dict) => dict,
        Object::Stream(stream) => &mut stream.dict,
        _ => return,
    };
    for key in [&b"Metadata"[..], b"PieceInfo", b"AF", b"ActualText", b"Alt"] {
        dict.remove(key);
    }
    dict.iter_mut().for_each(|(_, value)| scrub(value));
}

fn references(object: &Object, found: &mut impl FnMut(ObjectId)) {
    match object {
        Object::Reference(id) => found(*id),
        Object::Array(items) => items.iter().for_each(|o| references(o, found)),
        Object::Dictionary(dict) => dict.iter().for_each(|(_, o)| references(o, found)),
        Object::Stream(stream) => stream.dict.iter().for_each(|(_, o)| references(o, found)),
        _ => {}
    }
}

/// A form or pattern that was not read with the pages (the original of a
/// rewritten form, an unused one, a mask): its text was never analyzed.
fn drop_text(stream: &mut Stream) {
    let is_form = matches!(
        stream.dict.get(b"Subtype").and_then(Object::as_name),
        Ok(b"Form")
    );
    if !is_form && !stream.dict.has(b"PatternType") {
        return;
    }
    let content = stream
        .decompressed_content()
        .unwrap_or_else(|_| stream.content.clone());
    let shows = |op: &Operation| matches!(op.operator.as_str(), "Tj" | "TJ" | "'" | "\"");
    let without = match Content::decode_strict(&content) {
        Ok(c) if !c.operations.iter().any(shows) => return,
        Ok(c) => encode(c.operations.into_iter().filter(|o| !shows(o)).collect()),
        Err(e) => Err(e.into()),
    };
    stream.dict.remove(b"Filter");
    stream.dict.remove(b"DecodeParms");
    stream.set_content(without.unwrap_or_default());
}

// ---------------------------------------------------------------------------
// Reading the copy again
// ---------------------------------------------------------------------------

/// `text` without its spaces: they depend on the layout.
fn squeeze(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

fn verify(
    copy: &[u8],
    layout: &Layout,
    changes: &[PageEdits],
    paragraphs: &[String],
    edits: &[Vec<Edit>],
) -> Result<()> {
    let read = super::parse_layout(copy)?;
    ensure!(
        read.layout.pages.len() == layout.pages.len(),
        "nombre de pages différent"
    );

    // Exactly the kept glyphs, where they were, then the labels.
    for (i, ((before, after), changes)) in layout
        .pages
        .iter()
        .zip(&read.layout.pages)
        .zip(changes)
        .enumerate()
    {
        let kept: Vec<&Glyph> = (0u32..)
            .zip(&before.glyphs)
            .filter(|(id, _)| !changes.removed.contains(id))
            .map(|(_, g)| g)
            .collect();
        let same = kept.len() <= after.glyphs.len()
            && kept.iter().zip(&after.glyphs).all(|(a, b)| {
                let near = |a: f64, b: f64| !a.is_finite() || (a - b).abs() < 0.5;
                a.text == b.text && near(a.x, b.x) && near(a.y, b.y)
            });
        ensure!(same, "page {} : le texte conservé a changé", i + 1);
        let labels: String = changes
            .marks
            .iter()
            .map(|m| squeeze(&clean(&m.label)))
            .collect();
        let drawn: String = after.glyphs[kept.len()..]
            .iter()
            .map(|g| squeeze(&g.text))
            .collect();
        ensure!(labels == drawn, "page {} : texte inattendu", i + 1);
    }

    // None of the masked values, on the pages or in what surrounds them.
    let all = |texts: &mut dyn Iterator<Item = String>| -> String {
        texts.map(|t| squeeze(&t) + "\n").collect()
    };
    let expected = all(&mut paragraphs.iter().zip(edits).map(|(p, e)| apply(p, e)));
    let found = all(&mut read.paragraphs.iter().cloned());
    let pdf = load(copy)?;
    let mut strings = Vec::new();
    for object in pdf.objects.values() {
        collect_strings(object, &mut strings);
    }
    let strings = all(&mut strings.into_iter());
    for (text, edits) in paragraphs.iter().zip(edits) {
        for edit in edits {
            let value = squeeze(&text[edit.start..edit.end]);
            // Shorter values appear by chance; the glyphs were checked above.
            if value.chars().count() >= 4
                && !expected.contains(&value)
                && (found.contains(&value) || strings.contains(&value))
            {
                bail!("une donnée masquée est encore présente");
            }
        }
    }
    Ok(())
}

/// Text strings of the dictionaries, in both encodings of PDF.
fn collect_strings(object: &Object, out: &mut Vec<String>) {
    match object {
        Object::String(bytes, _) => out.push(match bytes.strip_prefix(b"\xFE\xFF") {
            Some(utf16) => encoding_rs::UTF_16BE.decode(utf16).0.into_owned(),
            None => encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned(),
        }),
        Object::Array(items) => items.iter().for_each(|o| collect_strings(o, out)),
        Object::Dictionary(dict) => dict.iter().for_each(|(_, o)| collect_strings(o, out)),
        Object::Stream(stream) => stream
            .dict
            .iter()
            .for_each(|(_, o)| collect_strings(o, out)),
        _ => {}
    }
}
