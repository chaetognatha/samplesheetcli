use indexmap::IndexMap;

// ---------------------------------------------------------------------------
// Delimiter — the separator character used in flat table formats
// ---------------------------------------------------------------------------

/// The character used to separate fields in a flat (CSV-style) table.
///
/// This is defined as a first-class type so that dialect definitions are
/// easy to find, compare, and extend in one place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delimiter {
    /// Standard comma-separated values (CSV)
    Comma,
    /// Tab-separated values (TSV)
    Tab,
    /// Semicolon-separated values — common in locales where comma is the
    /// decimal separator (e.g. European spreadsheet exports)
    Semicolon,
}

impl Delimiter {
    /// The actual byte used as the separator when reading/writing.
    pub fn as_byte(self) -> u8 {
        match self {
            Delimiter::Comma => b',',
            Delimiter::Tab => b'\t',
            Delimiter::Semicolon => b';',
        }
    }

    /// Human-readable name, used in error messages and the TUI.
    pub fn label(self) -> &'static str {
        match self {
            Delimiter::Comma => "comma (,)",
            Delimiter::Tab => "tab (\\t)",
            Delimiter::Semicolon => "semicolon (;)",
        }
    }

    /// Try to guess the delimiter by counting occurrences of each candidate
    /// in the first line of `input`.  Returns the one with the highest count,
    /// or `None` if the input is empty.
    pub fn sniff(input: &str) -> Option<Delimiter> {
        let first_line = input.lines().next()?;
        let candidates = [
            (
                Delimiter::Comma,
                first_line.chars().filter(|&c| c == ',').count(),
            ),
            (
                Delimiter::Tab,
                first_line.chars().filter(|&c| c == '\t').count(),
            ),
            (
                Delimiter::Semicolon,
                first_line.chars().filter(|&c| c == ';').count(),
            ),
        ];
        candidates
            .iter()
            .max_by_key(|(_, count)| *count)
            .filter(|(_, count)| *count > 0)
            .map(|(d, _)| *d)
    }
}

impl std::fmt::Display for Delimiter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

// ---------------------------------------------------------------------------
// CsvDialect — a complete description of a flat table variant
//
// All flat-table formats (nf-core CSV, TSV, semicolon-separated) are
// instances of this struct.  Adding a new dialect means adding one constant
// here — no other code needs to change.
// ---------------------------------------------------------------------------

/// A full description of a flat-table CSV-style format.
///
/// Dialect constants are defined below. They are the single source of truth
/// for how each format is parsed and written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CsvDialect {
    /// Display name shown in the TUI and error messages.
    pub name: &'static str,
    /// Field separator.
    pub delimiter: Delimiter,
    /// The character used as the decimal point in numeric fields.
    /// `'.'` for English-locale files, `','` for many European locales
    /// (note: when decimal_sep is `','` the delimiter must not also be `','`).
    pub decimal_sep: char,
    /// Whether fields may be enclosed in double-quotes to include the
    /// delimiter or newlines inside a cell value.
    pub quoting: bool,
}

// ---------------------------------------------------------------------------
// Known dialect constants
// ---------------------------------------------------------------------------

/// Standard RFC 4180 CSV — comma separated, dot decimal, quoting allowed.
/// Used by nf-core samplesheets and most bioinformatics tools.
pub const DIALECT_CSV: CsvDialect = CsvDialect {
    name: "CSV",
    delimiter: Delimiter::Comma,
    decimal_sep: '.',
    quoting: true,
};

/// Tab-separated values — no quoting ambiguity since tab rarely appears in
/// biological data.  Dot decimal separator.
pub const DIALECT_TSV: CsvDialect = CsvDialect {
    name: "TSV",
    delimiter: Delimiter::Tab,
    decimal_sep: '.',
    quoting: true,
};

/// Semicolon-separated values — common in European spreadsheet exports where
/// comma is the decimal separator.
pub const DIALECT_SEMICOLON: CsvDialect = CsvDialect {
    name: "Semicolon-CSV",
    delimiter: Delimiter::Semicolon,
    decimal_sep: ',',
    quoting: true,
};

// ---------------------------------------------------------------------------
// Format — which top-level format a Sheet was parsed from
// ---------------------------------------------------------------------------

/// The top-level format of a parsed samplesheet.
///
/// `FlatTable` wraps a [`CsvDialect`] so that the writer can reproduce the
/// exact delimiter and quoting rules used when the file was loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Illumina BCL Convert v2 — section-based stacked table format.
    IlluminaV2,
    /// Any flat single-table format, described by its dialect.
    /// nf-core CSV, TSV, and semicolon-CSV all map to this variant.
    FlatTable(CsvDialect),
}

impl Format {
    /// Convenience constructor — standard nf-core / CSV format.
    #[allow(dead_code)]
    pub fn nfcore() -> Self {
        Format::FlatTable(DIALECT_CSV)
    }

    /// Return the dialect for flat-table formats, or `None` for section-based
    /// formats like Illumina v2.
    pub fn dialect(self) -> Option<CsvDialect> {
        match self {
            Format::FlatTable(d) => Some(d),
            _ => None,
        }
    }

    /// Human-readable label for display in the TUI status bar.
    pub fn label(self) -> String {
        match self {
            Format::IlluminaV2 => "Illumina v2".to_string(),
            Format::FlatTable(d) => d.name.to_string(),
        }
    }
}

impl std::fmt::Display for Format {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label())
    }
}

// ---------------------------------------------------------------------------
// Section types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum SectionKind {
    /// A conventional horizontal table: first row is a header, subsequent
    /// rows are records aligned to those columns.
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    /// A vertical key-value store: no header row, each row is one (key, value)
    /// pair.  Found in Illumina v2 sections like [Header] and [BCLConvert_Settings].
    KeyValue { entries: Vec<(String, String)> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub name: String,
    pub kind: SectionKind,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    pub format: Format,
    pub sections: IndexMap<String, Section>,
}

// ---------------------------------------------------------------------------
// Parser trait
// ---------------------------------------------------------------------------

pub trait Parser {
    fn parse(input: &str) -> anyhow::Result<Sheet>;
    fn write(sheet: &Sheet) -> anyhow::Result<String>;
}

// ---------------------------------------------------------------------------
// Generic flat-table parser/writer (shared by all CsvDialect formats)
// ---------------------------------------------------------------------------

/// Parse `input` as a single horizontal table using the given dialect.
///
/// Returns an error if:
/// - The input is empty
/// - The first row (header) is empty
/// - Any data row cannot be parsed
///
/// Produces a `Sheet` with a single `Table` section named `"data"`.
pub fn parse_flat_table(input: &str, dialect: CsvDialect) -> anyhow::Result<Sheet> {
    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(true)
        .delimiter(dialect.delimiter.as_byte())
        .quoting(dialect.quoting)
        .from_reader(input.as_bytes());

    let headers: Vec<String> = rdr
        .headers()
        .map_err(|e| anyhow::anyhow!("could not read header row: {}", e))?
        .iter()
        .map(|h| h.to_string())
        .collect();

    if headers.is_empty() {
        anyhow::bail!("header row is empty — cannot parse as a flat table");
    }

    let mut rows: Vec<Vec<String>> = Vec::new();
    for result in rdr.records() {
        let record = result.map_err(|e| anyhow::anyhow!("error reading row: {}", e))?;
        rows.push(record.iter().map(|f| f.to_string()).collect());
    }

    let section = Section {
        name: "data".to_string(),
        kind: SectionKind::Table { headers, rows },
    };
    let mut sections = IndexMap::new();
    sections.insert("data".to_string(), section);

    Ok(Sheet {
        format: Format::FlatTable(dialect),
        sections,
    })
}

/// Write a `Sheet` that was parsed from a flat-table dialect back to a string.
///
/// Reads the dialect from `sheet.format`; panics if called on an IlluminaV2 sheet.
pub fn write_flat_table(sheet: &Sheet) -> anyhow::Result<String> {
    let dialect = sheet
        .format
        .dialect()
        .ok_or_else(|| anyhow::anyhow!("write_flat_table called on a non-FlatTable sheet"))?;

    let section = sheet
        .sections
        .get("data")
        .ok_or_else(|| anyhow::anyhow!("flat-table sheet is missing the 'data' section"))?;

    let (headers, rows) = match &section.kind {
        SectionKind::Table { headers, rows } => (headers, rows),
        SectionKind::KeyValue { .. } => {
            anyhow::bail!("flat-table 'data' section must be a Table, not KeyValue");
        }
    };

    let mut wtr = csv::WriterBuilder::new()
        .has_headers(false)
        .delimiter(dialect.delimiter.as_byte())
        .from_writer(Vec::new());

    wtr.write_record(headers)?;
    for row in rows {
        wtr.write_record(row)?;
    }
    wtr.flush()?;

    let bytes = wtr.into_inner()?;
    Ok(String::from_utf8(bytes)?)
}

// ---------------------------------------------------------------------------
// Auto-detection
// ---------------------------------------------------------------------------

/// The outcome of [`auto_detect`].
#[derive(Debug)]
pub enum DetectResult {
    /// Confident match — format is known and the sheet was parsed successfully.
    Detected(Sheet),
    /// The file looks like a flat table but we could not determine the
    /// delimiter automatically.  The caller should ask the user to pick one
    /// and then call [`parse_flat_table`] directly.
    AmbiguousDelimiter,
    /// Neither Illumina v2 nor any flat-table dialect could parse the file.
    #[allow(dead_code)]
    Unknown,
}

/// Try to automatically detect the format of `input` and parse it.
///
/// Detection order:
/// 1. **Illumina v2** — look for a line starting with `[BCLConvert_Settings]`
///    (mandatory section in Illumina v2).  If found, parse as Illumina v2.
/// 2. **Flat table with sniffed delimiter** — use [`Delimiter::sniff`] on the
///    first line.  If a dominant delimiter is found, try to parse with that
///    dialect.  On success, return the sheet.
/// 3. **Ambiguous** — return [`DetectResult::AmbiguousDelimiter`] so the
///    caller can prompt the user.
pub fn auto_detect(input: &str) -> DetectResult {
    // -----------------------------------------------------------------------
    // Step 1 — Illumina v2
    // -----------------------------------------------------------------------
    let looks_like_illumina = input.lines().any(|l| {
        l.trim_end_matches(',')
            .trim()
            .eq_ignore_ascii_case("[BCLConvert_Settings]")
    });

    if looks_like_illumina {
        match illumina::IlluminaV2Parser::parse(input) {
            Ok(sheet) => return DetectResult::Detected(sheet),
            // If the parse fails despite the marker being present, fall
            // through — an error will surface when we try other formats.
            Err(_) => {}
        }
    }

    // -----------------------------------------------------------------------
    // Step 2 — Flat table: sniff the delimiter from the first line
    // -----------------------------------------------------------------------
    match Delimiter::sniff(input) {
        Some(delim) => {
            let dialect = match delim {
                Delimiter::Comma => DIALECT_CSV,
                Delimiter::Tab => DIALECT_TSV,
                Delimiter::Semicolon => DIALECT_SEMICOLON,
            };
            match parse_flat_table(input, dialect) {
                Ok(sheet) => DetectResult::Detected(sheet),
                // Sniffed a delimiter but parsing still failed — treat as
                // ambiguous so the caller can ask the user.
                Err(_) => DetectResult::AmbiguousDelimiter,
            }
        }
        // Could not sniff any delimiter at all
        None => DetectResult::AmbiguousDelimiter,
    }
}

// ---------------------------------------------------------------------------
// Sub-modules
// ---------------------------------------------------------------------------

pub mod illumina;
pub mod nfcore;

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::illumina::IlluminaV2Parser;

    fn manifest_dir() -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    }

    // -----------------------------------------------------------------------
    // Round-trip tests
    // -----------------------------------------------------------------------

    #[test]
    fn illumina_v2_round_trip() {
        let path = manifest_dir()
            .join("data")
            .join("illumina")
            .join("v2")
            .join("SampleSheet.csv");
        let original = std::fs::read_to_string(&path).expect("read SampleSheet.csv");
        let sheet = IlluminaV2Parser::parse(&original).expect("parse");
        let written = IlluminaV2Parser::write(&sheet).expect("write");
        assert_eq!(original, written, "Illumina v2 round-trip failed");
    }

    #[test]
    fn nfcore_round_trip() {
        let path = manifest_dir()
            .join("data")
            .join("nf-core")
            .join("samplesheet.csv");
        let original = std::fs::read_to_string(&path).expect("read samplesheet.csv");
        let sheet = parse_flat_table(&original, DIALECT_CSV).expect("parse");
        let written = write_flat_table(&sheet).expect("write");
        assert_eq!(original, written, "nf-core round-trip failed");
    }

    // -----------------------------------------------------------------------
    // Delimiter sniffing
    // -----------------------------------------------------------------------

    #[test]
    fn sniff_comma() {
        assert_eq!(Delimiter::sniff("a,b,c\n1,2,3"), Some(Delimiter::Comma));
    }

    #[test]
    fn sniff_tab() {
        assert_eq!(Delimiter::sniff("a\tb\tc\n1\t2\t3"), Some(Delimiter::Tab));
    }

    #[test]
    fn sniff_semicolon() {
        assert_eq!(Delimiter::sniff("a;b;c\n1;2;3"), Some(Delimiter::Semicolon));
    }

    #[test]
    fn sniff_empty() {
        assert_eq!(Delimiter::sniff(""), None);
    }

    // -----------------------------------------------------------------------
    // Auto-detection
    // -----------------------------------------------------------------------

    #[test]
    fn auto_detect_illumina_v2() {
        let path = manifest_dir()
            .join("data")
            .join("illumina")
            .join("v2")
            .join("SampleSheet.csv");
        let content = std::fs::read_to_string(&path).expect("read");
        match auto_detect(&content) {
            DetectResult::Detected(sheet) => {
                assert_eq!(sheet.format, Format::IlluminaV2);
            }
            other => panic!("expected Detected(IlluminaV2), got {:?}", other),
        }
    }

    #[test]
    fn auto_detect_nfcore_csv() {
        let path = manifest_dir()
            .join("data")
            .join("nf-core")
            .join("samplesheet.csv");
        let content = std::fs::read_to_string(&path).expect("read");
        match auto_detect(&content) {
            DetectResult::Detected(sheet) => {
                assert!(matches!(sheet.format, Format::FlatTable(_)));
            }
            other => panic!("expected Detected(FlatTable), got {:?}", other),
        }
    }

    #[test]
    fn auto_detect_tsv() {
        let tsv = "sample\tfastq_1\tfastq_2\nSample_A\tfile_R1.fastq.gz\tfile_R2.fastq.gz\n";
        match auto_detect(tsv) {
            DetectResult::Detected(sheet) => {
                assert_eq!(sheet.format, Format::FlatTable(DIALECT_TSV));
            }
            other => panic!("expected Detected(FlatTable TSV), got {:?}", other),
        }
    }

    #[test]
    fn format_label() {
        assert_eq!(Format::IlluminaV2.label(), "Illumina v2");
        assert_eq!(Format::FlatTable(DIALECT_CSV).label(), "CSV");
        assert_eq!(Format::FlatTable(DIALECT_TSV).label(), "TSV");
        assert_eq!(
            Format::FlatTable(DIALECT_SEMICOLON).label(),
            "Semicolon-CSV"
        );
    }
}
