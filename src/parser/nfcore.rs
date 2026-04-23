// ---------------------------------------------------------------------------
// parser/nfcore.rs — nf-core samplesheet parser (CSV dialect)
//
// nf-core samplesheets are standard RFC 4180 CSV files with a header row.
// This module is a thin shim over the generic parse_flat_table/write_flat_table
// functions defined in parser/mod.rs, using the DIALECT_CSV constant.
//
// Keeping this as a named module means the rest of the codebase can refer to
// "nf-core format" explicitly rather than just "CSV", and it is easy to add
// nf-core-specific validation here in future (e.g. checking for required
// columns like `sample`, `fastq_1`, `strandedness`).
// ---------------------------------------------------------------------------

use super::{DIALECT_CSV, Parser, Sheet, parse_flat_table, write_flat_table};

#[allow(dead_code)]
pub struct NfCoreParser;

impl Parser for NfCoreParser {
    fn parse(input: &str) -> anyhow::Result<Sheet> {
        parse_flat_table(input, DIALECT_CSV)
    }

    fn write(sheet: &Sheet) -> anyhow::Result<String> {
        write_flat_table(sheet)
    }
}
