use std::{collections::HashSet, fs, path::Path};

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BearingData {
    pub id: String,
    pub d: f64,
    pub outer_diameter: f64,
    pub width: f64,
    pub source: String,
    pub source_url: String,
    pub source_status: String,
    pub accessed: String,
}

fn field<'a>(entry: &'a toml::Value, key: &str) -> Result<&'a toml::Value, String> {
    entry
        .get(key)
        .ok_or_else(|| format!("missing required field `{key}`"))
}

fn string(entry: &toml::Value, key: &str) -> Result<String, String> {
    field(entry, key)?
        .as_str()
        .filter(|value| !value.trim().is_empty())
        .map(str::to_owned)
        .ok_or_else(|| format!("field `{key}` must be a non-empty string"))
}

#[allow(clippy::cast_precision_loss)]
fn dimension(entry: &toml::Value, key: &str) -> Result<f64, String> {
    let value = field(entry, key)?;
    let number = value
        .as_float()
        .or_else(|| value.as_integer().map(|integer| integer as f64))
        .ok_or_else(|| format!("field `{key}` must be a number"))?;
    if !number.is_finite() || number <= 0.0 {
        return Err(format!("field `{key}` must be positive and finite"));
    }
    Ok(number)
}

pub(crate) fn parse_registry_str(text: &str) -> Result<Vec<BearingData>, String> {
    let root: toml::Value =
        toml::from_str(text).map_err(|error| format!("invalid component TOML: {error}"))?;
    let entries = root
        .get("bearing")
        .and_then(toml::Value::as_array)
        .ok_or_else(|| "component file must contain [[bearing]] entries".to_owned())?;
    let mut ids = HashSet::new();
    let mut bearings = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let context = format!("bearing entry {}", index + 1);
        let result = (|| {
            let id = string(entry, "id")?;
            if !ids.insert(id.clone()) {
                return Err(format!("duplicate bearing id `{id}`"));
            }
            let d = dimension(entry, "d")?;
            let outer_diameter = dimension(entry, "D")?;
            let width = dimension(entry, "B")?;
            if outer_diameter <= d {
                return Err(format!("bearing `{id}` requires D > d"));
            }
            let source = string(entry, "source")?;
            let source_url = string(entry, "source_url")?;
            let source_status = string(entry, "source_status")?;
            if source_status != "primary" && source_status != "secondary" {
                return Err(format!(
                    "bearing `{id}` source_status must be `primary` or `secondary`"
                ));
            }
            let accessed = string(entry, "accessed")?;
            Ok(BearingData {
                id,
                d,
                outer_diameter,
                width,
                source,
                source_url,
                source_status,
                accessed,
            })
        })();
        bearings.push(result.map_err(|error| format!("{context}: {error}"))?);
    }
    bearings.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(bearings)
}

pub(crate) fn parse_registry_file(path: &Path) -> Result<Vec<BearingData>, String> {
    let contents = fs::read_to_string(path)
        .map_err(|error| format!("component registry {}: {error}", path.display()))?;
    parse_registry_str(&contents).map_err(|error| format!("{}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::parse_registry_file;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn parse_bad(contents: &str) -> String {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path: PathBuf = std::env::temp_dir().join(format!(
            "scad-component-registry-{}-{id}.toml",
            std::process::id()
        ));
        fs::write(&path, contents).expect("write temporary registry");
        let error = parse_registry_file(&path).expect_err("invalid registry must be rejected");
        let _ = fs::remove_file(path);
        error
    }

    const ENTRY: &str = "[[bearing]]\nid='608'\nd=8.0\nD=22.0\nB=7.0\nsource='SKF'\nsource_url='https://example.test/608'\nsource_status='primary'\naccessed='2026-12-06'\n";

    #[test]
    fn rejects_each_missing_required_field() {
        for field in [
            "id",
            "d",
            "D",
            "B",
            "source",
            "source_url",
            "source_status",
            "accessed",
        ] {
            let bad = ENTRY
                .lines()
                .filter(|line| !line.starts_with(&format!("{field}=")))
                .collect::<Vec<_>>()
                .join("\n");
            assert!(
                parse_bad(&bad).contains("missing required field"),
                "{field}"
            );
        }
    }

    #[test]
    fn rejects_non_positive_and_non_finite_dimensions() {
        for (field, value) in [("d", "0.0"), ("D", "-1.0"), ("B", "inf")] {
            let bad = ENTRY.replace(
                &format!(
                    "{field}={}",
                    match field {
                        "d" => "8.0",
                        "D" => "22.0",
                        _ => "7.0",
                    }
                ),
                &format!("{field}={value}"),
            );
            assert!(
                parse_bad(&bad).contains("positive and finite"),
                "{field}={value}"
            );
        }
    }

    #[test]
    fn rejects_outer_diameter_not_larger_than_bore() {
        let bad = ENTRY.replace("D=22.0", "D=8.0");
        assert!(parse_bad(&bad).contains("D > d"));
    }

    #[test]
    fn rejects_duplicate_ids() {
        let bad = format!("{ENTRY}\n{ENTRY}");
        assert!(parse_bad(&bad).contains("duplicate bearing id"));
    }

    #[test]
    fn rejects_unrecognized_source_status() {
        let bad = ENTRY.replace("source_status='primary'", "source_status='claimed'");
        assert!(parse_bad(&bad).contains("source_status must be `primary` or `secondary`"));
    }
}
