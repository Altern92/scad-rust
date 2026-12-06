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

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NutData {
    pub standard: String,
    pub size: String,
    pub d: f64,
    pub s: f64,
    pub e_min: f64,
    pub m_max: f64,
    pub source: String,
    pub source_url: String,
    pub source_status: String,
    pub accessed: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SocketHeadCapScrewData {
    pub standard: String,
    pub size: String,
    pub d: f64,
    pub dk: f64,
    pub k_max: f64,
    pub s: f64,
    pub t_min: f64,
    pub source: String,
    pub source_url: String,
    pub source_status: String,
    pub accessed: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RegistryData {
    pub bearings: Vec<BearingData>,
    pub nuts: Vec<NutData>,
    pub socket_head_cap_screws: Vec<SocketHeadCapScrewData>,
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

fn provenance(
    entry: &toml::Value,
    owner: &str,
) -> Result<(String, String, String, String), String> {
    let source = string(entry, "source")?;
    let source_url = string(entry, "source_url")?;
    let source_status = string(entry, "source_status")?;
    if source_status != "primary" && source_status != "secondary" {
        return Err(format!(
            "{owner} source_status must be `primary` or `secondary`"
        ));
    }
    let accessed = string(entry, "accessed")?;
    Ok((source, source_url, source_status, accessed))
}

fn parse_bearings(root: &toml::Value) -> Result<Vec<BearingData>, String> {
    let Some(entries) = root.get("bearing").and_then(toml::Value::as_array) else {
        return Ok(Vec::new());
    };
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
            let (source, source_url, source_status, accessed) =
                provenance(entry, &format!("bearing `{id}`"))?;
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

fn parse_nuts(root: &toml::Value) -> Result<Vec<NutData>, String> {
    let Some(entries) = root.get("nut").and_then(toml::Value::as_array) else {
        return Ok(Vec::new());
    };
    let mut keys = HashSet::new();
    let mut rows = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let context = format!("nut entry {}", index + 1);
        let result = (|| {
            let standard = string(entry, "standard")?;
            let size = string(entry, "size")?;
            if !keys.insert((standard.clone(), size.clone())) {
                return Err(format!("duplicate standard+size `{standard}` `{size}`"));
            }
            let d = dimension(entry, "d")?;
            let s = dimension(entry, "s")?;
            let e_min = dimension(entry, "e_min")?;
            let m_max = dimension(entry, "m_max")?;
            let (source, source_url, source_status, accessed) =
                provenance(entry, &format!("nut `{standard}` `{size}`"))?;
            Ok(NutData {
                standard,
                size,
                d,
                s,
                e_min,
                m_max,
                source,
                source_url,
                source_status,
                accessed,
            })
        })();
        rows.push(result.map_err(|error| format!("{context}: {error}"))?);
    }
    rows.sort_by(|a, b| (&a.standard, &a.size).cmp(&(&b.standard, &b.size)));
    Ok(rows)
}

fn parse_screws(root: &toml::Value) -> Result<Vec<SocketHeadCapScrewData>, String> {
    let Some(entries) = root
        .get("socket_head_cap_screw")
        .and_then(toml::Value::as_array)
    else {
        return Ok(Vec::new());
    };
    let mut keys = HashSet::new();
    let mut rows = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let context = format!("socket_head_cap_screw entry {}", index + 1);
        let result = (|| {
            let standard = string(entry, "standard")?;
            let size = string(entry, "size")?;
            if !keys.insert((standard.clone(), size.clone())) {
                return Err(format!("duplicate standard+size `{standard}` `{size}`"));
            }
            let d = dimension(entry, "d")?;
            let dk = dimension(entry, "dk")?;
            let k_max = dimension(entry, "k_max")?;
            let s = dimension(entry, "s")?;
            let t_min = dimension(entry, "t_min")?;
            let (source, source_url, source_status, accessed) = provenance(
                entry,
                &format!("socket_head_cap_screw `{standard}` `{size}`"),
            )?;
            Ok(SocketHeadCapScrewData {
                standard,
                size,
                d,
                dk,
                k_max,
                s,
                t_min,
                source,
                source_url,
                source_status,
                accessed,
            })
        })();
        rows.push(result.map_err(|error| format!("{context}: {error}"))?);
    }
    rows.sort_by(|a, b| (&a.standard, &a.size).cmp(&(&b.standard, &b.size)));
    Ok(rows)
}

pub(crate) fn parse_registry_str(text: &str) -> Result<RegistryData, String> {
    let root: toml::Value =
        toml::from_str(text).map_err(|error| format!("invalid component TOML: {error}"))?;
    Ok(RegistryData {
        bearings: parse_bearings(&root)?,
        nuts: parse_nuts(&root)?,
        socket_head_cap_screws: parse_screws(&root)?,
    })
}

pub(crate) fn parse_registry_file(path: &Path) -> Result<RegistryData, String> {
    let contents = fs::read_to_string(path)
        .map_err(|error| format!("component registry {}: {error}", path.display()))?;
    parse_registry_str(&contents).map_err(|error| format!("{}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::{parse_registry_file, parse_registry_str};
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
    const NUT: &str = "[[nut]]\nstandard='DIN 934'\nsize='M3'\nd=3\ns=5.5\ne_min=6.01\nm_max=2.4\nsource='Bossard'\nsource_url='https://example.test/nut'\nsource_status='primary'\naccessed='2026-12-06'\n";
    const SCREW: &str = "[[socket_head_cap_screw]]\nstandard='ISO 4762'\nsize='M3'\nd=3\ndk=5.5\nk_max=3\ns=2.5\nt_min=1.3\nsource='Bossard'\nsource_url='https://example.test/screw'\nsource_status='primary'\naccessed='2026-12-06'\n";

    #[test]
    fn parses_sourced_fastener_tables() {
        let registry = parse_registry_str(&format!("{NUT}{SCREW}")).unwrap();
        assert_eq!(registry.nuts[0].s, 5.5);
        assert_eq!(registry.socket_head_cap_screws[0].s, 2.5);
    }
    #[test]
    fn rejects_missing_nut_and_screw_fields() {
        for (row, fields) in [
            (
                NUT,
                &[
                    "standard",
                    "size",
                    "d",
                    "s",
                    "e_min",
                    "m_max",
                    "source",
                    "source_url",
                    "source_status",
                    "accessed",
                ][..],
            ),
            (
                SCREW,
                &[
                    "standard",
                    "size",
                    "d",
                    "dk",
                    "k_max",
                    "s",
                    "t_min",
                    "source",
                    "source_url",
                    "source_status",
                    "accessed",
                ][..],
            ),
        ] {
            for field in fields {
                let bad = row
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
    }
    #[test]
    fn rejects_nonpositive_fastener_dimensions_unknown_sources_and_duplicates() {
        for bad in [
            NUT.replace("s=5.5", "s=0"),
            SCREW.replace("dk=5.5", "dk=-1"),
            NUT.replace("source_status='primary'", "source_status='claimed'"),
            SCREW.replace("source_status='primary'", "source_status='claimed'"),
            format!("{NUT}{NUT}"),
            format!("{SCREW}{SCREW}"),
        ] {
            assert!(
                parse_bad(&bad).contains(if bad.contains("claimed") {
                    "source_status must"
                } else if bad.contains("duplicate")
                    || bad.matches("[[nut]]").count() == 2
                    || bad.matches("[[socket_head_cap_screw]]").count() == 2
                {
                    "duplicate standard+size"
                } else {
                    "positive and finite"
                }),
                "{bad}"
            );
        }
    }
    #[test]
    fn rejects_bearing_fields_and_source_status_as_before() {
        assert!(
            parse_bad(&ENTRY.replace("source_status='primary'", "source_status='claimed'"))
                .contains("source_status must")
        );
        assert!(parse_bad(&ENTRY.replace("d=8.0", "d=0")).contains("positive and finite"));
    }

    #[test]
    fn keeps_bearing_refusal_coverage_for_missing_fields_bad_geometry_and_duplicates() {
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
        for (field, original, replacement) in [
            ("d", "d=8.0", "d=0"),
            ("D", "D=22.0", "D=-1"),
            ("B", "B=7.0", "B=inf"),
        ] {
            assert!(
                parse_bad(&ENTRY.replace(original, replacement)).contains("positive and finite"),
                "{field}"
            );
        }
        assert!(parse_bad(&ENTRY.replace("D=22.0", "D=8.0")).contains("D > d"));
        assert!(parse_bad(&format!("{ENTRY}{ENTRY}")).contains("duplicate bearing id"));
    }
}
