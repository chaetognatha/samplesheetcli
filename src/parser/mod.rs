use indexmap::IndexMap;

use crate::Format;

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum SectionKind {
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    KeyValue {
        entries: Vec<(String, String)>,
    },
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
    use crate::parser::nfcore::NfCoreParser;

    fn manifest_dir() -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    }

    #[test]
    fn illumina_v2_round_trip() {
        let path = manifest_dir()
            .join("data")
            .join("illumina")
            .join("v2")
            .join("SampleSheet.csv");

        let original =
            std::fs::read_to_string(&path).expect("failed to read illumina SampleSheet.csv");

        let sheet = IlluminaV2Parser::parse(&original).expect("parse failed");

        let written = IlluminaV2Parser::write(&sheet).expect("write failed");

        assert_eq!(
            original, written,
            "Illumina v2 round-trip failed.\n\nOriginal:\n{}\n\nWritten:\n{}",
            original, written
        );
    }

    #[test]
    fn nfcore_round_trip() {
        let path = manifest_dir()
            .join("data")
            .join("nf-core")
            .join("samplesheet.csv");

        let original =
            std::fs::read_to_string(&path).expect("failed to read nf-core samplesheet.csv");

        let sheet = NfCoreParser::parse(&original).expect("parse failed");

        let written = NfCoreParser::write(&sheet).expect("write failed");

        assert_eq!(
            original, written,
            "nf-core round-trip failed.\n\nOriginal:\n{}\n\nWritten:\n{}",
            original, written
        );
    }
}
