// ---------------------------------------------------------------------------
// macro_runner.rs — headless macro execution engine
// ---------------------------------------------------------------------------

use std::path::{Path, PathBuf};

use anyhow::{Context, anyhow, bail};

use crate::Format;
use crate::actions::{clear_cells, section_col_count, section_row_count, set_cell};
use crate::parser::{Section, SectionKind, Sheet};

// ---------------------------------------------------------------------------
// Output target
// ---------------------------------------------------------------------------

pub enum MacroOutput {
    Stdout,
    File(PathBuf),
}

impl MacroOutput {
    /// Parse a CLI string into a `MacroOutput`.
    /// The string "stdout" (case-insensitive) maps to `Stdout`; anything else
    /// is treated as a file path.
    pub fn from_str(s: &str) -> Self {
        if s.eq_ignore_ascii_case("stdout") {
            MacroOutput::Stdout
        } else {
            MacroOutput::File(PathBuf::from(s))
        }
    }
}

// ---------------------------------------------------------------------------
// Instruction set
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum MacroInstruction {
    /// `section <name>`
    Section(String),
    /// `goto <col_name_or_index> <row>`
    Goto { col: String, row: usize },
    /// `select-col <col_name_or_index>`
    SelectCol(String),
    /// `select-row <row_index>`
    SelectRow(usize),
    /// `set <value>` — value is everything after "set "
    Set(String),
    /// `clear`
    Clear,
    /// `write`
    Write,
    /// Blank lines and `#`-prefixed lines
    Comment,
}

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

/// Parse a `.ssmacro` script into a `Vec<MacroInstruction>`.
pub fn parse_script(script: &str) -> anyhow::Result<Vec<MacroInstruction>> {
    let mut instructions = Vec::new();

    for (line_no, raw_line) in script.lines().enumerate() {
        let line = raw_line.trim();

        // Blank lines and comments
        if line.is_empty() || line.starts_with('#') {
            instructions.push(MacroInstruction::Comment);
            continue;
        }

        let instr = if let Some(rest) = line.strip_prefix("section ") {
            let name = rest.trim();
            if name.is_empty() {
                bail!("line {}: `section` requires a name", line_no + 1);
            }
            MacroInstruction::Section(name.to_string())
        } else if let Some(rest) = line.strip_prefix("goto ") {
            // goto <col> <row>
            let parts: Vec<&str> = rest.splitn(2, ' ').collect();
            if parts.len() != 2 {
                bail!(
                    "line {}: `goto` requires two arguments: <col> <row>",
                    line_no + 1
                );
            }
            let col = parts[0].trim().to_string();
            let row: usize = parts[1].trim().parse().with_context(|| {
                format!(
                    "line {}: `goto` row argument is not a valid usize: '{}'",
                    line_no + 1,
                    parts[1].trim()
                )
            })?;
            MacroInstruction::Goto { col, row }
        } else if let Some(rest) = line.strip_prefix("select-col ") {
            let col = rest.trim();
            if col.is_empty() {
                bail!(
                    "line {}: `select-col` requires a column argument",
                    line_no + 1
                );
            }
            MacroInstruction::SelectCol(col.to_string())
        } else if let Some(rest) = line.strip_prefix("select-row ") {
            let row: usize = rest.trim().parse().with_context(|| {
                format!(
                    "line {}: `select-row` argument is not a valid usize: '{}'",
                    line_no + 1,
                    rest.trim()
                )
            })?;
            MacroInstruction::SelectRow(row)
        } else if let Some(rest) = line.strip_prefix("set ") {
            // Everything after "set " is the value (may include spaces)
            MacroInstruction::Set(rest.to_string())
        } else if line == "clear" {
            MacroInstruction::Clear
        } else if line == "write" {
            MacroInstruction::Write
        } else {
            bail!("line {}: unrecognised instruction: '{}'", line_no + 1, line);
        };

        instructions.push(instr);
    }

    Ok(instructions)
}

// ---------------------------------------------------------------------------
// Column resolution helper
// ---------------------------------------------------------------------------

/// Resolve a column specifier (name or index string) to a zero-based column
/// index within `section`.
///
/// Resolution order:
/// 1. For `Table` sections: case-insensitive match against headers.
/// 2. For `KeyValue` sections: "key" → 0, "value" or "1" → 1, "0" → 0.
/// 3. Fall back to parsing `col_spec` as a `usize`.
fn resolve_col(section: &Section, col_spec: &str) -> anyhow::Result<usize> {
    match &section.kind {
        SectionKind::Table { headers, .. } => {
            // Case-insensitive header match
            if let Some(idx) = headers
                .iter()
                .position(|h| h.eq_ignore_ascii_case(col_spec))
            {
                return Ok(idx);
            }
            // Numeric fallback
            col_spec.parse::<usize>().with_context(|| {
                format!(
                    "column '{}' not found in headers {:?} and is not a numeric index",
                    col_spec, headers
                )
            })
        }
        SectionKind::KeyValue { .. } => {
            let lower = col_spec.to_ascii_lowercase();
            match lower.as_str() {
                "key" | "0" => Ok(0),
                "value" | "1" => Ok(1),
                _ => col_spec.parse::<usize>().with_context(|| {
                    format!(
                        "column '{}' is not valid for a KeyValue section (use 'key'/'0' or 'value'/'1')",
                        col_spec
                    )
                }),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Execution engine
// ---------------------------------------------------------------------------

/// Run a parsed macro script against `sheet`.
///
/// After all instructions execute the final sheet is serialised and written
/// to `output`.  The `source_path` is used by the `Write` instruction to
/// overwrite the original file in-place.
pub fn run_macro(
    sheet: &mut Sheet,
    script: &str,
    source_path: &Path,
    output: &MacroOutput,
) -> anyhow::Result<()> {
    let instructions = parse_script(script)?;

    // Runner state
    let mut active_section: String = sheet.sections.keys().next().cloned().unwrap_or_default();
    let mut cursor: (usize, usize) = (0, 0); // (row, col)
    let mut selection: Vec<(usize, usize)> = Vec::new();

    for instr in &instructions {
        match instr {
            MacroInstruction::Comment => {
                // no-op
            }

            MacroInstruction::Section(name) => {
                if !sheet.sections.contains_key(name.as_str()) {
                    bail!("section '{}' not found in sheet", name);
                }
                active_section = name.clone();
                cursor = (0, 0);
                selection.clear();
            }

            MacroInstruction::Goto { col, row } => {
                let sec = sheet
                    .sections
                    .get(&active_section)
                    .ok_or_else(|| anyhow!("active section '{}' not found", active_section))?;

                let col_idx = resolve_col(sec, col)?;

                let row_count = section_row_count(sheet, &active_section);
                let col_count = section_col_count(sheet, &active_section);

                if *row >= row_count {
                    bail!(
                        "goto: row {} is out of bounds (section '{}' has {} rows)",
                        row,
                        active_section,
                        row_count
                    );
                }
                if col_idx >= col_count {
                    bail!(
                        "goto: col index {} is out of bounds (section '{}' has {} cols)",
                        col_idx,
                        active_section,
                        col_count
                    );
                }

                cursor = (*row, col_idx);
                selection.clear();
            }

            MacroInstruction::SelectCol(col) => {
                let sec = sheet
                    .sections
                    .get(&active_section)
                    .ok_or_else(|| anyhow!("active section '{}' not found", active_section))?;

                let col_idx = resolve_col(sec, col)?;

                let row_count = section_row_count(sheet, &active_section);

                selection = (0..row_count).map(|r| (r, col_idx)).collect();
                cursor = (0, col_idx);
            }

            MacroInstruction::SelectRow(row) => {
                let col_count = section_col_count(sheet, &active_section);
                let row_count = section_row_count(sheet, &active_section);

                if *row >= row_count {
                    bail!(
                        "select-row: row {} is out of bounds (section '{}' has {} rows)",
                        row,
                        active_section,
                        row_count
                    );
                }

                selection = (0..col_count).map(|c| (*row, c)).collect();
                cursor = (*row, 0);
            }

            MacroInstruction::Set(value) => {
                if selection.is_empty() {
                    set_cell(sheet, &active_section, cursor.0, cursor.1, value.clone());
                } else {
                    // Clone to avoid borrow conflict
                    let cells: Vec<(usize, usize)> = selection.clone();
                    for (row, col) in cells {
                        set_cell(sheet, &active_section, row, col, value.clone());
                    }
                }
            }

            MacroInstruction::Clear => {
                if selection.is_empty() {
                    let cells = vec![(cursor.0, cursor.1)];
                    clear_cells(sheet, &active_section, &cells);
                } else {
                    let cells: Vec<(usize, usize)> = selection.clone();
                    clear_cells(sheet, &active_section, &cells);
                }
            }

            MacroInstruction::Write => {
                let serialised = serialise_sheet(sheet)?;
                std::fs::write(source_path, &serialised).with_context(|| {
                    format!("failed to write sheet to {}", source_path.display())
                })?;
            }
        }
    }

    // After all instructions, write the final sheet to the output target.
    let serialised = serialise_sheet(sheet)?;
    match output {
        MacroOutput::Stdout => {
            print!("{}", serialised);
        }
        MacroOutput::File(path) => {
            std::fs::write(path, &serialised)
                .with_context(|| format!("failed to write output to {}", path.display()))?;
        }
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Serialisation helper
// ---------------------------------------------------------------------------

fn serialise_sheet(sheet: &Sheet) -> anyhow::Result<String> {
    use crate::parser::Parser as ParserTrait;
    use crate::parser::illumina::IlluminaV2Parser;
    use crate::parser::nfcore::NfCoreParser;

    match sheet.format {
        Format::IlluminaV2 => IlluminaV2Parser::write(sheet),
        Format::NfCore => NfCoreParser::write(sheet),
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::get_cell;
    use crate::parser::Parser as ParserTrait;
    use crate::parser::nfcore::NfCoreParser;

    fn manifest_dir() -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    }

    #[test]
    fn test_parse_script_basic() {
        let script = "# a comment\nsection data\ngoto strandedness 0\nset forward\nclear\nwrite";
        let instrs = parse_script(script).expect("parse should succeed");
        assert_eq!(
            instrs,
            vec![
                MacroInstruction::Comment,
                MacroInstruction::Section("data".to_string()),
                MacroInstruction::Goto {
                    col: "strandedness".to_string(),
                    row: 0
                },
                MacroInstruction::Set("forward".to_string()),
                MacroInstruction::Clear,
                MacroInstruction::Write,
            ]
        );
    }

    #[test]
    fn test_parse_script_select_col_row() {
        let script = "select-col myCol\nselect-row 3";
        let instrs = parse_script(script).expect("parse should succeed");
        assert_eq!(
            instrs,
            vec![
                MacroInstruction::SelectCol("myCol".to_string()),
                MacroInstruction::SelectRow(3),
            ]
        );
    }

    #[test]
    fn test_parse_script_unknown_instruction() {
        let result = parse_script("frobnicate stuff");
        assert!(result.is_err());
        let msg = result.unwrap_err().to_string();
        assert!(msg.contains("unrecognised instruction"), "got: {}", msg);
    }

    #[test]
    fn test_set_strandedness_forward_for_all_rows() {
        // 1. Parse the nf-core samplesheet
        let path = manifest_dir()
            .join("data")
            .join("nf-core")
            .join("samplesheet.csv");

        let content =
            std::fs::read_to_string(&path).expect("failed to read nf-core samplesheet.csv");

        let mut sheet = NfCoreParser::parse(&content).expect("parse failed");

        // 2. Build the script
        let script = "\
# set strandedness to forward for all rows
section data
select-col strandedness
set forward
";

        // 3. Run the macro (output to stdout — we don't care about the output here)
        let output = MacroOutput::Stdout;
        run_macro(&mut sheet, script, &path, &output).expect("macro run failed");

        // 4. Assert every value in the strandedness column is "forward"
        let row_count = section_row_count(&sheet, "data");
        assert!(row_count > 0, "expected at least one data row");

        // Find the strandedness column index
        let sec = sheet.sections.get("data").expect("data section missing");
        let col_idx = resolve_col(sec, "strandedness").expect("strandedness col not found");

        for row in 0..row_count {
            let val = get_cell(&sheet, "data", row, col_idx);
            assert_eq!(
                val, "forward",
                "row {}: expected 'forward', got '{}'",
                row, val
            );
        }
    }

    #[test]
    fn test_resolve_col_table_case_insensitive() {
        use crate::parser::{Section, SectionKind};

        let sec = Section {
            name: "data".to_string(),
            kind: SectionKind::Table {
                headers: vec![
                    "Sample".to_string(),
                    "Fastq_1".to_string(),
                    "Strandedness".to_string(),
                ],
                rows: vec![],
            },
        };

        assert_eq!(resolve_col(&sec, "sample").unwrap(), 0);
        assert_eq!(resolve_col(&sec, "FASTQ_1").unwrap(), 1);
        assert_eq!(resolve_col(&sec, "strandedness").unwrap(), 2);
        // Numeric fallback
        assert_eq!(resolve_col(&sec, "2").unwrap(), 2);
        // Unknown name
        assert!(resolve_col(&sec, "unknown").is_err());
    }

    #[test]
    fn test_resolve_col_keyvalue() {
        use crate::parser::{Section, SectionKind};

        let sec = Section {
            name: "header".to_string(),
            kind: SectionKind::KeyValue {
                entries: vec![("Experiment".to_string(), "MyExp".to_string())],
            },
        };

        assert_eq!(resolve_col(&sec, "key").unwrap(), 0);
        assert_eq!(resolve_col(&sec, "0").unwrap(), 0);
        assert_eq!(resolve_col(&sec, "value").unwrap(), 1);
        assert_eq!(resolve_col(&sec, "1").unwrap(), 1);
        assert_eq!(resolve_col(&sec, "Value").unwrap(), 1); // case-insensitive
        assert!(resolve_col(&sec, "unknown").is_err());
    }

    #[test]
    fn test_goto_sets_cursor() {
        let path = manifest_dir()
            .join("data")
            .join("nf-core")
            .join("samplesheet.csv");

        let content = std::fs::read_to_string(&path).unwrap();
        let mut sheet = NfCoreParser::parse(&content).unwrap();

        let script = "section data\ngoto strandedness 2\nset reverse\n";
        let output = MacroOutput::Stdout;
        run_macro(&mut sheet, script, &path, &output).unwrap();

        // Only row 2 should have changed
        let row_count = section_row_count(&sheet, "data");
        let sec = sheet.sections.get("data").unwrap();
        let col_idx = resolve_col(sec, "strandedness").unwrap();

        for row in 0..row_count {
            let val = get_cell(&sheet, "data", row, col_idx);
            if row == 2 {
                assert_eq!(val, "reverse", "row 2 should be 'reverse'");
            } else {
                // All other rows unchanged (original value "auto")
                assert_eq!(val, "auto", "row {} should still be 'auto'", row);
            }
        }
    }

    #[test]
    fn test_clear_selection() {
        let path = manifest_dir()
            .join("data")
            .join("nf-core")
            .join("samplesheet.csv");

        let content = std::fs::read_to_string(&path).unwrap();
        let mut sheet = NfCoreParser::parse(&content).unwrap();

        // select-row 0 picks the entire first row; clear empties all cells in it
        let script = "section data\nselect-row 0\nclear\n";
        let output = MacroOutput::Stdout;
        run_macro(&mut sheet, script, &path, &output).unwrap();

        let col_count = section_col_count(&sheet, "data");
        for col in 0..col_count {
            let val = get_cell(&sheet, "data", 0, col);
            assert_eq!(val, "", "col {} in row 0 should be cleared", col);
        }
    }
}
