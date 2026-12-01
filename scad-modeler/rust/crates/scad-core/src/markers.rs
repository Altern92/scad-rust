//! Declarations and opt-outs used by the SCAD validation gates.

use regex::Regex;
use std::{fs, io, path::Path};

/// Known declaration names. Value parsing belongs to the checker consuming it.
pub const DECLARATIONS: [&str; 15] = [
    "EXPECTED_BBOX",
    "EXPECTED_HOLE",
    "PROPORTION",
    "EXPECTED_THROUGH_HOLES",
    "SILHOUETTE",
    NO_JOINT,
    "MARGIN_EXCLUDES_OK",
    "EXPECTED_BODIES",
    "EXPECTED_CAVITIES",
    "EXPECTED_BBOX_TOL",
    PREVIEW_FILE,
    NO_RETENTION,
    "NO_THROUGH_HOLES_CHECK",
    "NO_BBOX",
    LIBRARY_FILE,
];

pub const PREVIEW_FILE: &str = "PREVIEW_FILE";
pub const LIBRARY_FILE: &str = "LIBRARY_FILE";
pub const NO_JOINT: &str = "NO_JOINT";
pub const NO_RETENTION: &str = "NO_RETENTION";

// Python re's word category for these boundaries is alphanumeric or underscore.
// Rust regex's \w would also admit combining marks.
const WORD_END: &str = r"(?:[^\p{L}\p{N}_]|$)";
const SPACE: &str = r"\s\x1c-\x1f";

/// Build a matcher for a literal declaration name. All named declarations end
/// in a word character. The bare form is used by the preview opt-out.
pub fn marker(name: &str, reason: bool) -> Result<Regex, regex::Error> {
    let name = regex::escape(name);
    let tail = if reason {
        format!(r"[ \t]*:[ \t]*[^{SPACE}]")
    } else {
        WORD_END.to_owned()
    };
    Regex::new(&format!(r"(?m)^[ \t]*//[ \t]*{name}{tail}"))
}

/// Read declarations the broad shell check sees but the value parser cannot
/// interpret. Match the oracle's universal newlines and lossy UTF-8 decoding.
pub fn unparsed(path: &Path, name: &str, strict: &Regex) -> io::Result<Vec<String>> {
    let bytes = fs::read(path)?;
    unparsed_lines(&String::from_utf8_lossy(&bytes), name, strict).map_err(io::Error::other)
}

fn unparsed_lines(text: &str, name: &str, strict: &Regex) -> Result<Vec<String>, regex::Error> {
    let name = regex::escape(name);
    let loose = Regex::new(&format!(r"^[{SPACE}]*//[{SPACE}]*{name}{WORD_END}"))?;
    Ok(text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .split_inclusive('\n')
        .filter(|line| {
            loose.is_match(line) && !strict.find(line).is_some_and(|value| value.start() == 0)
        })
        .map(|line| {
            line.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
                .to_owned()
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn markers_match_python_oracle() -> Result<(), Box<dyn std::error::Error>> {
        let rows: Value = serde_json::from_str(include_str!("markers_oracle.json"))?;
        for row in rows.as_array().ok_or("oracle rows must be an array")? {
            let name = row["name"].as_str().ok_or("missing name")?;
            let input = row["input"].as_str().ok_or("missing input")?;
            let reason = row["reason"].as_bool().ok_or("missing reason rule")?;
            let accepted = row["accepted"].as_bool().ok_or("missing expected result")?;
            assert_eq!(marker(name, reason)?.is_match(input), accepted, "{input:?}");
        }
        Ok(())
    }

    #[test]
    fn markers_detect_declarations_with_unparseable_values() -> Result<(), regex::Error> {
        let strict = Regex::new(r"^[ \t]*//[ \t]*EXPECTED_BBOX:[ \t]*\[[0-9, \t]+\]")?;
        let text = "  // EXPECTED_BBOX: [L, W, H]\r\n// EXPECTED_BBOX: [1, 2, 3]\r// EXPECTED_BBOX_TOL: 1\n// EXPECTED_BBOX\n";
        assert_eq!(
            unparsed_lines(text, "EXPECTED_BBOX", &strict)?,
            ["// EXPECTED_BBOX: [L, W, H]", "// EXPECTED_BBOX"],
        );
        Ok(())
    }
}
