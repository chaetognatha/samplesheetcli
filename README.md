# Samplesheetcli

This project is a bit of a swiss army knife for working with samplesheets in sequencing bioinformatics

Many tasks depend on samplesheets - often in non-standard format but loosely based on CSV formats

To begin with, this application will support nf-core (CSV) samplesheets and illumina samplesheet v2

---

# Stacked Table Parsing

A core concept in this application is the idea of a **stacked table file**: a single file that contains multiple logically separate tables, delimited by section markers. Rather than treating the whole file as one flat CSV, the parser walks through the file and picks each table apart individually according to format-specific rules.

## Section types

Not all sections in a stacked table file are the same shape. This application distinguishes between two types:

### Horizontal table (`TableSection`)

A conventional spreadsheet-oriented table. The first row is a header, and every subsequent row is a data record with values aligned to those columns.

Example — `[BCLConvert_Data]` in an Illumina v2 samplesheet:

```
Lane,Sample_ID,Index,Index2,Sample_Project
1,Sample_A,CGGAACCCAA,GATTCGAGGA,Project_1
2,Sample_B,TCTTACTTGC,TGACCTCTAG,Project_2
```

This is rendered in the TUI as a scrollable grid where each column is named and each row is a record.

### Vertical key-value table (`KeyValueSection`)

A two-column table where each row is a single setting expressed as a key and a value. There is no header row — the left column is always the key, the right column is always the value.

Example — `[BCLConvert_Settings]` in an Illumina v2 samplesheet:

```
SoftwareVersion,4.3.16
OverrideCycles,Y28;I10;I10;Y90
FastqCompressionFormat,gzip
```

This is rendered differently in the TUI: as a two-column property list rather than a generic grid, making it easier to read and edit individual settings without the visual noise of a wide table.

## How the parser works

When loading a stacked table file the parser:

1. Reads the file line by line
2. Detects section marker lines (e.g. `[SectionName]`) and uses them to split the file into named sections
3. For each section, inspects the content to classify it as either a `TableSection` or a `KeyValueSection` based on its structure: if any row in the section contains more than 2 non-empty fields it cannot be expressed as key:value pairs and is classified as a `Table`; otherwise it is classified as `KeyValue`. This rule is purely data-driven — no section names are hardcoded, so custom application sections are handled correctly automatically
4. Parses the content of each section independently as a mini-CSV
5. Assembles all sections in order into a `Sheet`, preserving the original file structure so it can be round-tripped cleanly on write

Blank lines between sections are preserved as separators so that the written output is diff-clean against the original.

---

# Macro Interface

As well as being an interactive TUI editor, the application supports a **macro interface** for scripted, non-interactive use. This makes it possible to automate edits to samplesheets from shell scripts, pipelines, or other tools — without ever opening the TUI.

## How it works

Macros are a sequence of instructions that mirror the interactive commands available in the TUI. The application reads the macro, replays the instructions against the in-memory `Sheet`, and then either writes the result to a file or dumps the final screen state to stdout.

## Input — `--macro-script <file>`

A macro script is a plain text file where each line is one instruction. The instruction set maps directly onto the TUI command vocabulary:

```
# Navigate to the BCLConvert_Data section
section BCLConvert_Data

# Move to row 1, column Sample_ID
goto Sample_ID 1

# Overwrite the value
set Sample_A_renamed

# Select all cells in the Sample_Project column and set them to a new value
select-col Sample_Project
set Project_X

# Save
write
```

Lines beginning with `#` are treated as comments and ignored.

## Output — `--macro-output <file|stdout>`

After all instructions have been applied, the application writes the final state to the specified target:

- `--macro-output stdout` — prints the rendered final screen to stdout (useful for piping or inspecting results in CI)
- `--macro-output <file>` — writes the output to the given file path

## Usage examples

Run a macro script and print the result to stdout:

```
ssedit --format illuminav2 SampleSheet.csv --macro-script anonymise.ssmacro --macro-output stdout
```

Run a macro script and write the modified samplesheet to a new file:

```
ssedit --format illuminav2 SampleSheet.csv --macro-script fix_projects.ssmacro --macro-output SampleSheet_fixed.csv
```

## Design notes

- When `--macro-script` is provided the TUI is **never opened** — the application runs headlessly
- Macro execution is strict: an unknown instruction or an out-of-bounds navigation causes the application to exit with a non-zero status and a descriptive error message on stderr
- The macro instruction set is intentionally minimal and maps 1:1 onto `actions.rs` operations so that interactive and scripted behaviour share the same code path

---


`ssedit --format illuminav2 <SampleSheet.csv>`

This opens the interface which is inspired by vim

you start in the normal mode
hjkl moves cursor

v - visual mode lets you select multiple cells in a column or row

i - insert mode, used on single cell lets you edit the text in the cell, used with multiple selected cells it will edit all at the same time (copying whatever you write to all marked cells)

c - clears cell first, then moves to insert mode (for overwriting cell content)

x - cut cuts single cell content or multiple selected cells

y - copy cell/cells

p - paste/put puts values in cells under cursor

ESC - resets the mode to normal mode

: - command mode, lets you write commands that control the program

:w - write/save buffert

:q - quit

:wq - write and quit

# Inspired by

This project is inspired by (of course) vim 
but also by https://github.com/maaslalani/sheets 
which is an excellent csv editor for the terminal with vim-bindings
and a much more mature project than this :)
