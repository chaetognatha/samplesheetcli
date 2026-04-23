// ---------------------------------------------------------------------------
// main.rs — entry point, CLI parsing, format detection, mode dispatch
// ---------------------------------------------------------------------------

use std::io::{self, Write};
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, ValueEnum};

mod actions;
mod app;
mod macro_runner;
mod modes;
mod parser;
mod ui;

/// The format flag values accepted on the command line.
///
/// `Auto` is the default and triggers format detection logic.
/// The others force a specific parser without detection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Default)]
pub enum FormatArg {
    /// Automatically detect the format (default)
    #[default]
    Auto,
    /// Illumina BCL Convert v2 section-based format
    #[value(name = "illuminav2")]
    IlluminaV2,
    /// nf-core standard CSV samplesheet
    #[value(name = "nfcore")]
    NfCore,
    /// Tab-separated values (TSV)
    #[value(name = "tsv")]
    Tsv,
    /// Semicolon-separated values
    #[value(name = "csv-semicolon")]
    CsvSemicolon,
}

#[derive(Debug, Parser)]
#[command(
    name = "ssedit",
    about = "A TUI samplesheet editor for bioinformatics",
    long_about = "\
A vim-inspired TUI editor for bioinformatics samplesheets.

Supports Illumina v2 section-based samplesheets and flat-table formats
(CSV, TSV, semicolon-separated). Use --format auto (the default) to let
the application detect the format automatically."
)]
struct Cli {
    /// The samplesheet file to open
    file: PathBuf,

    /// Format of the samplesheet.
    /// Defaults to 'auto', which detects Illumina v2 first, then tries
    /// common flat-table delimiters.
    #[arg(long, value_name = "FORMAT", default_value = "auto")]
    format: FormatArg,

    /// Optional path to a .ssmacro script file for headless execution
    #[arg(long, value_name = "FILE")]
    macro_script: Option<PathBuf>,

    /// Output target for macro mode: "stdout" or a file path
    #[arg(long, value_name = "TARGET")]
    macro_output: Option<String>,
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    anyhow::ensure!(cli.file.exists(), "file not found: {}", cli.file.display());
    anyhow::ensure!(
        cli.file.is_file(),
        "path is not a file: {}",
        cli.file.display()
    );

    let content = std::fs::read_to_string(&cli.file)
        .with_context(|| format!("failed to read {}", cli.file.display()))?;

    let mut sheet = resolve_format(&cli.format, &content, &cli.file)?;

    // ------------------------------------------------------------------
    // Macro mode — headless execution, no TUI
    // ------------------------------------------------------------------
    if let Some(script_path) = &cli.macro_script {
        anyhow::ensure!(
            script_path.exists(),
            "macro script not found: {}",
            script_path.display()
        );

        let script = std::fs::read_to_string(script_path)
            .with_context(|| format!("failed to read macro script {}", script_path.display()))?;

        let output = match &cli.macro_output {
            Some(target) => macro_runner::MacroOutput::from_str(target),
            None => macro_runner::MacroOutput::Stdout,
        };

        macro_runner::run_macro(&mut sheet, &script, &cli.file, &output)?;
        return Ok(());
    }

    // ------------------------------------------------------------------
    // TUI mode
    // ------------------------------------------------------------------
    app::App::run(sheet, &cli.file)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Format resolution
// ---------------------------------------------------------------------------

/// Resolve the format argument to a parsed [`parser::Sheet`].
///
/// For `Auto`, runs detection logic:
/// 1. Check for Illumina v2 (`[BCLConvert_Settings]` marker)
/// 2. Sniff the delimiter from the first line and try to parse
/// 3. If ambiguous, interactively ask the user to choose a delimiter
/// 4. If all else fails, exit with a clear error message
fn resolve_format(arg: &FormatArg, content: &str, path: &PathBuf) -> Result<parser::Sheet> {
    use parser::{DIALECT_CSV, DIALECT_SEMICOLON, DIALECT_TSV, Parser as ParserTrait};

    match arg {
        // ------------------------------------------------------------------
        // Explicit formats — parse directly, report format-specific errors
        // ------------------------------------------------------------------
        FormatArg::IlluminaV2 => parser::illumina::IlluminaV2Parser::parse(content)
            .with_context(|| format!("failed to parse '{}' as Illumina v2", path.display())),

        FormatArg::NfCore => parser::parse_flat_table(content, DIALECT_CSV)
            .with_context(|| format!("failed to parse '{}' as nf-core CSV", path.display())),

        FormatArg::Tsv => parser::parse_flat_table(content, DIALECT_TSV)
            .with_context(|| format!("failed to parse '{}' as TSV", path.display())),

        FormatArg::CsvSemicolon => parser::parse_flat_table(content, DIALECT_SEMICOLON)
            .with_context(|| {
                format!(
                    "failed to parse '{}' as semicolon-separated CSV",
                    path.display()
                )
            }),

        // ------------------------------------------------------------------
        // Auto-detection
        // ------------------------------------------------------------------
        FormatArg::Auto => {
            use parser::DetectResult;

            match parser::auto_detect(content) {
                DetectResult::Detected(sheet) => {
                    eprintln!(
                        "ssedit: detected format '{}' for '{}'",
                        sheet.format,
                        path.display()
                    );
                    Ok(sheet)
                }

                DetectResult::AmbiguousDelimiter => {
                    // The file didn't match Illumina v2 and we couldn't
                    // confidently sniff a delimiter.  Ask the user.
                    let dialect = prompt_delimiter(path)?;
                    parser::parse_flat_table(content, dialect).with_context(|| {
                        format!(
                            "failed to parse '{}' with delimiter '{}'",
                            path.display(),
                            dialect.delimiter
                        )
                    })
                }

                DetectResult::Unknown => {
                    anyhow::bail!(
                        "unable to detect the format of '{}'.\n\
                        \n\
                        Tried:\n\
                          - Illumina v2 (no [BCLConvert_Settings] section found)\n\
                          - CSV  (comma-separated)\n\
                          - TSV  (tab-separated)\n\
                          - Semicolon-CSV  (semicolon-separated)\n\
                        \n\
                        Please specify the format explicitly with --format <FORMAT>.\n\
                        Run with --help to see available formats.",
                        path.display()
                    )
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Interactive delimiter prompt
// ---------------------------------------------------------------------------

/// Print a prompt to stderr and read a single character from stdin to let the
/// user choose which delimiter to try.
///
/// Returns a [`parser::CsvDialect`] matching the user's choice, or exits with
/// exit code 1 if stdin is not a terminal or the user's input is unrecognised
/// after three attempts.
fn prompt_delimiter(path: &PathBuf) -> Result<parser::CsvDialect> {
    use parser::{DIALECT_CSV, DIALECT_SEMICOLON, DIALECT_TSV};

    let stderr = io::stderr();
    let mut attempts = 0u8;

    loop {
        attempts += 1;
        if attempts > 3 {
            anyhow::bail!(
                "unable to parse '{}': unrecognised delimiter after 3 attempts.\n\
                Please specify the format explicitly with --format <FORMAT>.",
                path.display()
            );
        }

        eprint!(
            "\nssedit: could not automatically detect the delimiter in '{}'.\n\
            Please choose the field separator:\n\
            \n\
              [1]  Comma       (,)   — standard CSV\n\
              [2]  Tab         (\\t)  — TSV\n\
              [3]  Semicolon   (;)   — European CSV\n\
            \n\
            Enter 1, 2, or 3: ",
            path.display()
        );
        let _ = stderr.lock().flush();

        let mut line = String::new();
        match io::stdin().read_line(&mut line) {
            Ok(0) => {
                // EOF — stdin is not a terminal (e.g. piped). Give up.
                anyhow::bail!(
                    "unable to parse '{}': could not detect delimiter and stdin is not \
                    a terminal.\nPlease specify the format with --format <FORMAT>.",
                    path.display()
                );
            }
            Err(e) => {
                anyhow::bail!("error reading from stdin: {}", e);
            }
            Ok(_) => {}
        }

        match line.trim() {
            "1" => return Ok(DIALECT_CSV),
            "2" => return Ok(DIALECT_TSV),
            "3" => return Ok(DIALECT_SEMICOLON),
            other => {
                eprintln!(
                    "ssedit: unrecognised choice '{}' — please enter 1, 2, or 3.",
                    other
                );
            }
        }
    }
}
