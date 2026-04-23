use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, ValueEnum};

mod actions;
mod app;
mod macro_runner;
mod modes;
mod parser;
mod ui;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    #[value(name = "illuminav2")]
    IlluminaV2,
    #[value(name = "nfcore")]
    NfCore,
}

#[derive(Debug, Parser)]
#[command(name = "ssedit", about = "A TUI samplesheet editor")]
struct Cli {
    /// The samplesheet file to edit
    file: PathBuf,

    /// Format of the samplesheet
    #[arg(long, value_name = "FORMAT")]
    format: Format,

    /// Optional path to a .ssmacro script file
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

    // Parse the sheet regardless of mode
    let content = std::fs::read_to_string(&cli.file)
        .with_context(|| format!("failed to read {}", cli.file.display()))?;

    let mut sheet = match cli.format {
        Format::IlluminaV2 => {
            use parser::Parser as ParserTrait;
            parser::illumina::IlluminaV2Parser::parse(&content)
                .with_context(|| format!("failed to parse {} as Illumina v2", cli.file.display()))?
        }
        Format::NfCore => {
            use parser::Parser as ParserTrait;
            parser::nfcore::NfCoreParser::parse(&content)
                .with_context(|| format!("failed to parse {} as nf-core", cli.file.display()))?
        }
    };

    if let Some(script) = &cli.macro_script {
        // Validate the script file exists too
        anyhow::ensure!(
            script.exists(),
            "macro script not found: {}",
            script.display()
        );

        let script = std::fs::read_to_string(script)
            .with_context(|| format!("failed to read macro script {}", script.display()))?;

        let output = match &cli.macro_output {
            Some(target) => macro_runner::MacroOutput::from_str(target),
            None => macro_runner::MacroOutput::Stdout,
        };

        macro_runner::run_macro(&mut sheet, &script, &cli.file, &output)?;
        return Ok(());
    }

    app::App::run(sheet, &cli.file)?;
    Ok(())
}
