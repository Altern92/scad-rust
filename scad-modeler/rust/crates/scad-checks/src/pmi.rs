//! Minimal Part 21 semantic PMI inspection.
//!
//! This intentionally reads entity instances and references only; it does not interpret
//! presentation geometry or tolerance-zone geometry.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Entity {
    pub id: u64,
    pub kinds: Vec<String>,
    pub body: String,
}

#[derive(Clone, Debug, Default)]
pub struct Part21 {
    pub entities: BTreeMap<u64, Entity>,
}

pub fn parse(input: &str) -> Result<Part21, String> {
    let text = strip_strings(input);
    let mut entities = BTreeMap::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'#' {
            i += 1;
            continue;
        }
        let start = i + 1;
        let mut end = start;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        if end == start {
            i += 1;
            continue;
        }
        let Ok(id) = text[start..end].parse::<u64>() else {
            return Err("invalid instance id".into());
        };
        let Some(eq) = text[end..].find('=') else {
            i = end;
            continue;
        };
        let begin = end + eq + 1;
        let Some(semi) = text[begin..].find(';') else {
            return Err(format!("#${id} unterminated instance"));
        };
        let body = text[begin..begin + semi].trim().to_owned();
        let kinds = body
            .split(|c: char| !c.is_ascii_uppercase() && !c.is_ascii_digit() && c != '_')
            .filter(|s| {
                s.ends_with("_TOLERANCE")
                    || matches!(
                        *s,
                        "DATUM"
                            | "DATUM_FEATURE"
                            | "DATUM_SYSTEM"
                            | "DIMENSIONAL_SIZE"
                            | "DIMENSIONAL_LOCATION"
                    )
            })
            .map(str::to_owned)
            .collect();
        if entities.insert(id, Entity { id, kinds, body }).is_some() {
            return Err(format!("duplicate #{id}"));
        }
        i = begin + semi + 1;
    }
    let parsed = Part21 { entities };
    for entity in parsed
        .entities
        .values()
        .filter(|e| e.kinds.iter().any(|k| k.ends_with("_TOLERANCE")))
    {
        for id in references(&entity.body) {
            if !parsed.entities.contains_key(&id) {
                return Err(format!("#{} references missing #{id}", entity.id));
            }
        }
    }
    Ok(parsed)
}

pub fn read(path: &Path) -> Result<Part21, String> {
    let source = fs::read_to_string(path).map_err(|e| e.to_string())?;
    parse(&source)
}

fn references(text: &str) -> Vec<u64> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' {
            let s = i + 1;
            i = s;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i > s
                && let Ok(n) = text[s..i].parse()
            {
                out.push(n);
            }
        } else {
            i += 1;
        }
    }
    out
}

fn strip_strings(input: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        if c == '\'' {
            if quoted && chars.peek() == Some(&'\'') {
                result.push(' ');
                let _ = chars.next();
            } else {
                quoted = !quoted;
                result.push(' ');
            }
        } else {
            result.push(if quoted { ' ' } else { c });
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::parse;
    #[test]
    fn reads_simple_complex_instances_and_ignores_refs_in_strings() {
        let p =
            parse("#1=FOO('text #77'); #2=(GEOMETRIC_TOLERANCE() POSITION_TOLERANCE());").unwrap();
        assert_eq!(
            p.entities[&2].kinds,
            ["GEOMETRIC_TOLERANCE", "POSITION_TOLERANCE"]
        );
    }
    #[test]
    fn dangling_reference_in_tolerance_is_rejected() {
        assert!(
            parse("#1=POSITION_TOLERANCE(#88);")
                .unwrap_err()
                .contains("missing #88")
        );
    }
    #[test]
    fn parses_empty_file_as_no_semantic_instances() {
        assert!(parse("DATA; ENDSEC;").unwrap().entities.is_empty());
    }
}
