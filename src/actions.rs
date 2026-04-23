// ---------------------------------------------------------------------------
// actions.rs — pure data-mutation helpers operating on Sheet
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Sequence operations
// ---------------------------------------------------------------------------

/// Compute the reverse complement of a DNA sequence.
///
/// Accepts A, T, C, G (upper or lower case). Returns an error listing any
/// invalid characters found if the string contains anything else.
pub fn reverse_complement(seq: &str) -> Result<String, String> {
    let invalid: Vec<char> = seq
        .chars()
        .filter(|c| !matches!(c.to_ascii_uppercase(), 'A' | 'T' | 'C' | 'G'))
        .collect();

    if !invalid.is_empty() {
        // Deduplicate while preserving order for a tidy error message
        let mut unique: Vec<char> = Vec::new();
        for c in invalid {
            if !unique.contains(&c) {
                unique.push(c);
            }
        }
        return Err(format!(
            "invalid nucleotide character(s) for reverse complement: {}",
            unique
                .iter()
                .map(|c| format!("'{}'", c))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }

    let rc: String = seq
        .chars()
        .rev()
        .map(|c| match c.to_ascii_uppercase() {
            'A' => {
                if c.is_uppercase() {
                    'T'
                } else {
                    't'
                }
            }
            'T' => {
                if c.is_uppercase() {
                    'A'
                } else {
                    'a'
                }
            }
            'C' => {
                if c.is_uppercase() {
                    'G'
                } else {
                    'g'
                }
            }
            'G' => {
                if c.is_uppercase() {
                    'C'
                } else {
                    'c'
                }
            }
            _ => unreachable!(),
        })
        .collect();

    Ok(rc)
}

/// Apply reverse complement to every cell in `selection`, writing results
/// back into the sheet.
///
/// Returns `Ok(n)` where n is the number of cells transformed, or an error
/// string describing which cells contained invalid characters.
pub fn rev_comp_cells(
    sheet: &mut Sheet,
    section: &str,
    selection: &[(usize, usize)],
) -> Result<usize, String> {
    // First pass: validate all cells so we don't partially mutate on error.
    let mut results: Vec<((usize, usize), String)> = Vec::new();
    let mut errors: Vec<String> = Vec::new();

    for &(row, col) in selection {
        let val = get_cell(sheet, section, row, col);
        match reverse_complement(&val) {
            Ok(rc) => results.push(((row, col), rc)),
            Err(e) => errors.push(format!("row {}, col {}: {}", row, col, e)),
        }
    }

    if !errors.is_empty() {
        return Err(errors.join(" | "));
    }

    for ((row, col), rc) in results {
        set_cell(sheet, section, row, col, rc);
    }

    Ok(selection.len())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_reverse_complement_basic() {
        assert_eq!(reverse_complement("ATCG").unwrap(), "CGAT");
        assert_eq!(reverse_complement("AAAA").unwrap(), "TTTT");
        assert_eq!(reverse_complement("GCGC").unwrap(), "GCGC");
    }

    #[test]
    fn test_reverse_complement_preserves_case() {
        assert_eq!(reverse_complement("atcg").unwrap(), "cgat");
    }

    #[test]
    fn test_reverse_complement_invalid() {
        let err = reverse_complement("ATXG").unwrap_err();
        assert!(err.contains("'X'"), "error was: {}", err);
    }

    #[test]
    fn test_reverse_complement_multiple_invalid() {
        let err = reverse_complement("XYZATCG").unwrap_err();
        assert!(err.contains("'X'") && err.contains("'Y'") && err.contains("'Z'"));
    }
}

use crate::parser::{Section, SectionKind, Sheet};

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Get a mutable reference to a section by name, panicking with a clear
/// message if it doesn't exist.
fn get_section_mut<'a>(sheet: &'a mut Sheet, section: &str) -> &'a mut Section {
    sheet
        .sections
        .get_mut(section)
        .unwrap_or_else(|| panic!("section '{}' not found in sheet", section))
}

fn get_section<'a>(sheet: &'a Sheet, section: &str) -> &'a Section {
    sheet
        .sections
        .get(section)
        .unwrap_or_else(|| panic!("section '{}' not found in sheet", section))
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Return the string value at (row, col) in the given section.
///
/// For `Table` sections:
///   - row 0 is the *first data row* (NOT the header row).
///   - col is the column index.
///
/// For `KeyValue` sections:
///   - col 0 → key (read-only by convention, but readable).
///   - col 1 → value.
pub fn get_cell(sheet: &Sheet, section: &str, row: usize, col: usize) -> String {
    let sec = get_section(sheet, section);
    match &sec.kind {
        SectionKind::Table { rows, .. } => rows
            .get(row)
            .and_then(|r| r.get(col))
            .cloned()
            .unwrap_or_default(),
        SectionKind::KeyValue { entries } => {
            if let Some((key, val)) = entries.get(row) {
                match col {
                    0 => key.clone(),
                    1 => val.clone(),
                    _ => String::new(),
                }
            } else {
                String::new()
            }
        }
    }
}

/// Overwrite the value at (row, col) in the given section.
///
/// For `Table` sections the cell at `rows[row][col]` is updated; the row is
/// extended with empty strings if needed.
///
/// For `KeyValue` sections only col 1 (value) is writable; col 0 (key) is
/// silently ignored.
pub fn set_cell(sheet: &mut Sheet, section: &str, row: usize, col: usize, value: String) {
    let sec = get_section_mut(sheet, section);
    match &mut sec.kind {
        SectionKind::Table { rows, headers } => {
            // Extend the rows vector if needed
            while rows.len() <= row {
                rows.push(vec![String::new(); headers.len()]);
            }
            let r = &mut rows[row];
            // Extend the row if needed
            while r.len() <= col {
                r.push(String::new());
            }
            r[col] = value;
        }
        SectionKind::KeyValue { entries } => {
            // col 0 is the key — read-only, never modified
            if col != 1 {
                return;
            }
            if let Some((_, val)) = entries.get_mut(row) {
                *val = value;
            }
        }
    }
}

/// Clear every cell in `selection` (a slice of (row, col) pairs).
///
/// For `KeyValue` sections, col 0 cells are skipped silently.
pub fn clear_cells(sheet: &mut Sheet, section: &str, selection: &[(usize, usize)]) {
    for &(row, col) in selection {
        // Skip key column in KeyValue sections — checked inside set_cell
        let sec = get_section(sheet, section);
        if matches!(&sec.kind, SectionKind::KeyValue { .. }) && col == 0 {
            continue;
        }
        set_cell(sheet, section, row, col, String::new());
    }
}

/// Copy the values of all cells in `selection` and return them as a 2-D
/// grid (rows of columns), preserving the bounding-box shape.
///
/// The returned `Vec<Vec<String>>` is indexed by [offset_row][offset_col]
/// relative to the top-left cell in the selection.  Empty cells not
/// explicitly in the selection are represented as empty strings.
pub fn yank_cells(sheet: &Sheet, section: &str, selection: &[(usize, usize)]) -> Vec<Vec<String>> {
    if selection.is_empty() {
        return vec![];
    }

    // Compute bounding box
    let min_row = selection.iter().map(|&(r, _)| r).min().unwrap();
    let max_row = selection.iter().map(|&(r, _)| r).max().unwrap();
    let min_col = selection.iter().map(|&(_, c)| c).min().unwrap();
    let max_col = selection.iter().map(|&(_, c)| c).max().unwrap();

    let height = max_row - min_row + 1;
    let width = max_col - min_col + 1;

    let mut grid: Vec<Vec<String>> = vec![vec![String::new(); width]; height];

    for &(row, col) in selection {
        let value = get_cell(sheet, section, row, col);
        grid[row - min_row][col - min_col] = value;
    }

    grid
}

/// Paste `clipboard` (a 2-D grid) into the sheet starting at
/// (`start_row`, `start_col`).  Each sub-vec is a row; each element a column.
///
/// For `KeyValue` sections, col 0 is never written.
pub fn paste_cells(
    sheet: &mut Sheet,
    section: &str,
    start_row: usize,
    start_col: usize,
    clipboard: &[Vec<String>],
) {
    for (dr, row) in clipboard.iter().enumerate() {
        for (dc, value) in row.iter().enumerate() {
            let target_row = start_row + dr;
            let target_col = start_col + dc;
            // Guard: skip key column in KeyValue sections
            {
                let sec = get_section(sheet, section);
                if matches!(&sec.kind, SectionKind::KeyValue { .. }) && target_col == 0 {
                    continue;
                }
            }
            set_cell(sheet, section, target_row, target_col, value.clone());
        }
    }
}

/// Return the number of data rows in a section.
///
/// For `Table` sections this is `rows.len()` (header is not counted).
/// For `KeyValue` sections this is `entries.len()`.
pub fn section_row_count(sheet: &Sheet, section: &str) -> usize {
    let sec = get_section(sheet, section);
    match &sec.kind {
        SectionKind::Table { rows, .. } => rows.len(),
        SectionKind::KeyValue { entries } => entries.len(),
    }
}

/// Return the number of columns in a section.
///
/// For `Table` sections this is `headers.len()` (or the max row width if
/// that's larger — defensive).
/// For `KeyValue` sections this is always 2 (key + value).
pub fn section_col_count(sheet: &Sheet, section: &str) -> usize {
    let sec = get_section(sheet, section);
    match &sec.kind {
        SectionKind::Table { headers, rows } => {
            let from_headers = headers.len();
            let from_rows = rows.iter().map(|r| r.len()).max().unwrap_or(0);
            from_headers.max(from_rows).max(1)
        }
        SectionKind::KeyValue { .. } => 2,
    }
}

/// Build a flat selection list for a rectangular region defined by two
/// corners (inclusive on both ends).  The corners can be in any order.
pub fn rect_selection(r0: usize, c0: usize, r1: usize, c1: usize) -> Vec<(usize, usize)> {
    let min_r = r0.min(r1);
    let max_r = r0.max(r1);
    let min_c = c0.min(c1);
    let max_c = c0.max(c1);

    let mut sel = Vec::new();
    for r in min_r..=max_r {
        for c in min_c..=max_c {
            sel.push((r, c));
        }
    }
    sel
}
