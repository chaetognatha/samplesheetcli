use indexmap::IndexMap;

use super::Format;

use super::{Parser, Section, SectionKind, Sheet};

// ---------------------------------------------------------------------------
// Public entry point
// ---------------------------------------------------------------------------

pub struct IlluminaV2Parser;

impl Parser for IlluminaV2Parser {
    fn parse(input: &str) -> anyhow::Result<Sheet> {
        parse_illumina_v2(input)
    }

    fn write(sheet: &Sheet) -> anyhow::Result<String> {
        write_illumina_v2(sheet)
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Returns `Some("SectionName")` if the line is a section header like `[Header],,,,`
fn section_name(line: &str) -> Option<&str> {
    let trimmed = line.trim_end_matches(',').trim();
    if trimmed.starts_with('[') && trimmed.ends_with(']') {
        Some(&trimmed[1..trimmed.len() - 1])
    } else {
        None
    }
}

/// Split a raw CSV line into fields, stripping trailing empty fields.
fn split_fields(line: &str) -> Vec<String> {
    // Use the csv crate's reader to handle quoting correctly.
    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(false)
        .from_reader(line.as_bytes());

    let record = match rdr.records().next() {
        Some(Ok(r)) => r,
        _ => return vec![],
    };

    let mut fields: Vec<String> = record.iter().map(|f| f.to_string()).collect();

    // Strip trailing empty fields
    while fields
        .last()
        .map(|s: &String| s.is_empty())
        .unwrap_or(false)
    {
        fields.pop();
    }

    fields
}

/// Count the number of comma-separated columns in a raw line (including empty
/// trailing fields), i.e. the number of commas + 1.
fn count_raw_columns(line: &str) -> usize {
    // We count commas not inside quotes. For the Illumina format this is always
    // simple (no quoting), but we do it properly anyway.
    let mut in_quote = false;
    let mut commas = 0usize;
    for ch in line.chars() {
        match ch {
            '"' => in_quote = !in_quote,
            ',' if !in_quote => commas += 1,
            _ => {}
        }
    }
    commas + 1
}

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

fn parse_illumina_v2(input: &str) -> anyhow::Result<Sheet> {
    // We parse line-by-line, collecting sections.
    // Blank lines are separators; they delimit sections in the output.

    // First pass: determine the global column width so we can reproduce it in
    // the writer.  We store this on the sheet via a dedicated section so the
    // writer can retrieve it without extra fields on Sheet.
    let global_cols = input
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(count_raw_columns)
        .max()
        .unwrap_or(1);

    let mut sections: IndexMap<String, Section> = IndexMap::new();

    // We also need to remember the *order* of sections and blank-line groups
    // so the writer can reproduce the exact layout.  We record them as a
    // sequence of events in a hidden `__meta__` section later.  But actually
    // the IndexMap preserves insertion order, so we just need to track where
    // blank lines appeared.  We encode that as pseudo-sections named
    // `__blank_N__`.

    let mut current_name: Option<String> = None;
    let mut current_lines: Vec<String> = Vec::new();
    let mut blank_counter = 0usize;

    let flush = |name: &str,
                 lines: &[String],
                 sections: &mut IndexMap<String, Section>,
                 _global_cols: usize|
     -> anyhow::Result<()> {
        // Decide: Table or KeyValue?
        // Named data sections are Tables, others are KeyValue.
        // More precisely: if the name ends with `_Data` OR the first content
        // row has 3+ non-empty fields and they look like identifiers (no
        // numeric-only first field), treat as Table.
        let is_table = is_table_section(name, lines);

        let kind = if is_table {
            let mut iter = lines.iter();
            let headers = iter.next().map(|l| split_fields(l)).unwrap_or_default();
            let rows = iter.map(|l| split_fields(l)).collect();
            SectionKind::Table { headers, rows }
        } else {
            let entries = lines
                .iter()
                .map(|l| {
                    let fields = split_fields(l);
                    let key = fields.get(0).cloned().unwrap_or_default();
                    let val = fields.get(1).cloned().unwrap_or_default();
                    (key, val)
                })
                .collect();
            SectionKind::KeyValue { entries }
        };

        sections.insert(
            name.to_string(),
            Section {
                name: name.to_string(),
                kind,
            },
        );
        Ok(())
    };

    for line in input.lines() {
        if let Some(name) = section_name(line) {
            // Flush previous section if any
            if let Some(prev_name) = current_name.take() {
                flush(&prev_name, &current_lines, &mut sections, global_cols)?;
                current_lines.clear();
            }
            current_name = Some(name.to_string());
        } else if line.trim_matches(',').trim().is_empty() {
            // Blank line — flush current section and record blank
            if let Some(prev_name) = current_name.take() {
                flush(&prev_name, &current_lines, &mut sections, global_cols)?;
                current_lines.clear();
            }
            // Record the blank line as a pseudo-section so the writer can
            // reproduce the exact structure.
            let blank_key = format!("__blank_{}__", blank_counter);
            blank_counter += 1;
            sections.insert(
                blank_key.clone(),
                Section {
                    name: blank_key,
                    kind: SectionKind::KeyValue {
                        entries: vec![("__blank__".to_string(), "".to_string())],
                    },
                },
            );
        } else if current_name.is_some() {
            current_lines.push(line.to_string());
        }
    }

    // Flush last section
    if let Some(prev_name) = current_name.take() {
        flush(&prev_name, &current_lines, &mut sections, global_cols)?;
    }

    // Store global column width in a hidden meta section
    sections.insert(
        "__meta__".to_string(),
        Section {
            name: "__meta__".to_string(),
            kind: SectionKind::KeyValue {
                entries: vec![("__col_width__".to_string(), global_cols.to_string())],
            },
        },
    );

    Ok(Sheet {
        format: Format::IlluminaV2,
        sections,
    })
}

/// Decide whether a section should be a Table or KeyValue.
///
/// The rule is purely structural and applies to all Illumina v2 sections:
///
/// - If any row in the section has **more than 2 non-empty fields**, the
///   section is a `Table` (it cannot be expressed as simple key:value pairs).
/// - Otherwise (every row has at most 2 non-empty fields) it is `KeyValue`.
///
/// This matches the Illumina v2 spec intent: any section whose name ends with
/// `_Data` will naturally have many columns and therefore classify as a Table,
/// while settings/metadata sections like `[Header]`, `[Reads]`, and
/// `[BCLConvert_Settings]` always use two-column key:value rows. Crucially,
/// any custom application section follows the same rule automatically without
/// needing to be named in the code.
fn is_table_section(_name: &str, lines: &[String]) -> bool {
    // Empty sections default to KeyValue — nothing to display either way.
    if lines.is_empty() {
        return false;
    }
    // If any row has more than 2 non-empty fields, this must be a Table.
    lines.iter().any(|line| {
        let fields = split_fields(line);
        let non_empty = fields.iter().filter(|f| !f.is_empty()).count();
        non_empty > 2
    })
}

// ---------------------------------------------------------------------------
// Writer
// ---------------------------------------------------------------------------

fn write_illumina_v2(sheet: &Sheet) -> anyhow::Result<String> {
    // Retrieve global column width from hidden meta section
    let col_width = sheet
        .sections
        .get("__meta__")
        .and_then(|s| {
            if let SectionKind::KeyValue { entries } = &s.kind {
                entries
                    .iter()
                    .find(|(k, _)| k == "__col_width__")
                    .and_then(|(_, v)| v.parse::<usize>().ok())
            } else {
                None
            }
        })
        .unwrap_or(7);

    let trailing_commas = ",".repeat(col_width.saturating_sub(1));

    let mut out = String::new();

    for (key, section) in &sheet.sections {
        // Skip hidden meta sections
        if key.starts_with("__meta__") {
            continue;
        }

        // Blank pseudo-section
        if key.starts_with("__blank_") && key.ends_with("__") {
            out.push_str(&trailing_commas);
            out.push('\n');
            continue;
        }

        // Section header line
        out.push('[');
        out.push_str(&section.name);
        out.push(']');
        out.push_str(&trailing_commas);
        out.push('\n');

        match &section.kind {
            SectionKind::KeyValue { entries } => {
                for (k, v) in entries {
                    if k == "__blank__" {
                        continue; // should not appear here
                    }
                    // key,value + padding
                    let row_str = format!("{},{}", k, v);
                    out.push_str(&row_str);
                    // Pad to col_width columns
                    let current_cols = count_raw_columns(&row_str);
                    if col_width > current_cols {
                        out.push_str(&",".repeat(col_width - current_cols));
                    }
                    out.push('\n');
                }
            }
            SectionKind::Table { headers, rows } => {
                // Headers row — no trailing comma padding (Illumina Data
                // sections use the exact column count)
                out.push_str(&headers.join(","));
                out.push('\n');
                for row in rows {
                    out.push_str(&row.join(","));
                    out.push('\n');
                }
            }
        }
    }

    Ok(out)
}
