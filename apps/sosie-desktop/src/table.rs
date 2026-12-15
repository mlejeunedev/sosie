//! CSV files: one cell per paragraph of the [`crate::document::Document`],
//! row after row.
//!
//! What a spreadsheet export looks like is kept on the way back: the delimiter
//! (`;` from a French Excel, `,`, tab), the line ending, and the encoding
//! (UTF-8 with or without BOM, or Windows-1252, which Excel still uses for
//! "CSV (separated by semicolons)").

use std::ops::Range;

use anyhow::{Context, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8 { bom: bool },
    Windows1252,
}

/// The layout of a CSV file, and where each row's cells are among the
/// document's paragraphs.
#[derive(Debug, Clone)]
pub struct Table {
    pub delimiter: u8,
    pub crlf: bool,
    pub encoding: Encoding,
    /// Paragraph indices of each row, the header row first.
    pub rows: Vec<Range<usize>>,
    /// Width of the widest row.
    pub columns: usize,
}

impl Table {
    /// The paragraph index of `(row, column)`, if that row has the cell.
    pub fn cell(&self, row: usize, column: usize) -> Option<usize> {
        let r = self.rows.get(row)?;
        (column < r.len()).then(|| r.start + column)
    }

    /// `(row, column)` of a paragraph index.
    pub fn position(&self, paragraph: usize) -> Option<(usize, usize)> {
        let row = self.rows.partition_point(|r| r.end <= paragraph);
        let r = self.rows.get(row)?;
        r.contains(&paragraph).then(|| (row, paragraph - r.start))
    }
}

fn decode(bytes: &[u8]) -> (String, Encoding) {
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        return (
            String::from_utf8_lossy(rest).into_owned(),
            Encoding::Utf8 { bom: true },
        );
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => (s.to_string(), Encoding::Utf8 { bom: false }),
        Err(_) => {
            let (text, _, _) = encoding_rs::WINDOWS_1252.decode(bytes);
            (text.into_owned(), Encoding::Windows1252)
        }
    }
}

fn encode(text: &str, encoding: Encoding) -> Vec<u8> {
    match encoding {
        Encoding::Utf8 { bom } => {
            let mut out = if bom {
                b"\xEF\xBB\xBF".to_vec()
            } else {
                Vec::new()
            };
            out.extend_from_slice(text.as_bytes());
            out
        }
        // Characters outside Windows-1252 become numeric references (`&#…;`),
        // never a silent loss; labels and fakes are plain Latin.
        Encoding::Windows1252 => encoding_rs::WINDOWS_1252.encode(text).0.into_owned(),
    }
}

/// The delimiter of the first line: the most frequent of `;`, `,`, tab and `|`
/// outside quotes. `.tsv` files are tab-separated whatever their content.
fn sniff_delimiter(text: &str, tsv: bool) -> u8 {
    if tsv {
        return b'\t';
    }
    let first = text.lines().next().unwrap_or("");
    let mut counts = [(b';', 0), (b',', 0), (b'\t', 0), (b'|', 0)];
    let mut quoted = false;
    for c in first.bytes() {
        if c == b'"' {
            quoted = !quoted;
        } else if !quoted && let Some(e) = counts.iter_mut().find(|(d, _)| *d == c) {
            e.1 += 1;
        }
    }
    counts
        .iter()
        .max_by_key(|(_, n)| *n)
        .filter(|(_, n)| *n > 0)
        .map_or(b',', |(d, _)| *d)
}

/// Parses a CSV file into its cells (row-major) and layout.
pub fn parse(bytes: &[u8], tsv: bool) -> Result<(Vec<String>, Table)> {
    let (text, encoding) = decode(bytes);
    let delimiter = sniff_delimiter(&text, tsv);
    let crlf = text.contains("\r\n");
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes());
    let mut cells = Vec::new();
    let mut rows = Vec::new();
    let mut columns = 0;
    for (i, record) in reader.records().enumerate() {
        let record = record.with_context(|| format!("line {} of the CSV file", i + 1))?;
        let start = cells.len();
        cells.extend(record.iter().map(str::to_string));
        columns = columns.max(record.len());
        rows.push(start..cells.len());
    }
    Ok((
        cells,
        Table {
            delimiter,
            crlf,
            encoding,
            rows,
            columns,
        },
    ))
}

/// Writes `cells` back with the layout of `table`.
pub fn write(cells: &[String], table: &Table) -> Result<Vec<u8>> {
    let mut writer = csv::WriterBuilder::new()
        .delimiter(table.delimiter)
        .flexible(true)
        .terminator(if table.crlf {
            csv::Terminator::CRLF
        } else {
            csv::Terminator::Any(b'\n')
        })
        .from_writer(Vec::new());
    for row in &table.rows {
        writer.write_record(&cells[row.clone()])?;
    }
    let text = String::from_utf8(writer.into_inner().context("writing the CSV file")?)?;
    Ok(encode(&text, table.encoding))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn french_excel_export_round_trips() {
        // Windows-1252, `;`, CRLF, a quoted cell with the delimiter inside.
        let mut bytes = b"nom;ville;note\r\n".to_vec();
        bytes.extend_from_slice(b"H\xe9l\xe8ne Dupont;Besan\xe7on;\"rappeler; urgent\"\r\n");
        let (cells, table) = parse(&bytes, false).unwrap();
        assert_eq!(table.delimiter, b';');
        assert_eq!(table.encoding, Encoding::Windows1252);
        assert_eq!(cells[3], "Hélène Dupont");
        assert_eq!(cells[5], "rappeler; urgent");
        assert_eq!(table.position(4), Some((1, 1)));
        assert_eq!(table.cell(1, 2), Some(5));
        assert_eq!(write(&cells, &table).unwrap(), bytes);
    }

    #[test]
    fn utf8_bom_comma_and_ragged_rows() {
        let bytes = "\u{feff}a,b\n1,2,3\n4\n".as_bytes();
        let (cells, table) = parse(bytes, false).unwrap();
        assert_eq!(table.encoding, Encoding::Utf8 { bom: true });
        assert_eq!(table.columns, 3);
        assert_eq!(table.cell(2, 1), None);
        assert_eq!(write(&cells, &table).unwrap(), bytes);
    }

    #[test]
    fn tsv_is_tab_separated() {
        let (cells, table) = parse(b"a;b\tc\n", true).unwrap();
        assert_eq!(table.delimiter, b'\t');
        assert_eq!(cells, ["a;b", "c"]);
    }
}
