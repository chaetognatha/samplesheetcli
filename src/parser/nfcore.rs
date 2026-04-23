use indexmap::IndexMap;

use crate::Format;

use super::{Parser, Section, SectionKind, Sheet};

// ---------------------------------------------------------------------------
// Public entry point
// ---------------------------------------------------------------------------

pub struct NfCoreParser;

impl Parser for NfCoreParser {
    fn parse(input: &str) -> anyhow::Result<Sheet> {
        parse_nfcore(input)
    }

    fn write(sheet: &Sheet) -> anyhow::Result<String> {
        write_nfcore(sheet)
    }
}

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

fn parse_nfcore(input: &str) -> anyhow::Result<Sheet> {
    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(true)
        .from_reader(input.as_bytes());

    let headers: Vec<String> = rdr.headers()?.iter().map(|h| h.to_string()).collect();

    let mut rows: Vec<Vec<String>> = Vec::new();

    for result in rdr.records() {
        let record = result?;
        let row: Vec<String> = record.iter().map(|f| f.to_string()).collect();
        rows.push(row);
    }

    let section = Section {
        name: "data".to_string(),
        kind: SectionKind::Table { headers, rows },
    };

    let mut sections = IndexMap::new();
    sections.insert("data".to_string(), section);

    Ok(Sheet {
        format: Format::NfCore,
        sections,
    })
}

// ---------------------------------------------------------------------------
// Writer
// ---------------------------------------------------------------------------

fn write_nfcore(sheet: &Sheet) -> anyhow::Result<String> {
    let section = sheet
        .sections
        .get("data")
        .ok_or_else(|| anyhow::anyhow!("nf-core sheet missing 'data' section"))?;

    let (headers, rows) = match &section.kind {
        SectionKind::Table { headers, rows } => (headers, rows),
        SectionKind::KeyValue { .. } => {
            anyhow::bail!("nf-core 'data' section must be a Table");
        }
    };

    let mut wtr = csv::WriterBuilder::new()
        .has_headers(false)
        .from_writer(Vec::new());

    // Write headers
    wtr.write_record(headers)?;

    // Write data rows
    for row in rows {
        wtr.write_record(row)?;
    }

    wtr.flush()?;
    let bytes = wtr.into_inner()?;
    let output = String::from_utf8(bytes)?;

    Ok(output)
}
