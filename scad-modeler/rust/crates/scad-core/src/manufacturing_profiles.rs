//! Versioned manufacturing thresholds used by `check-printability`.
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq)]
pub struct ManufacturingProfile {
    pub id: String,
    pub process: String,
    pub version: String,
    pub source: String,
    pub bridge_max_mm: f64,
    pub min_region_mm2: f64,
    pub drain_hole_mm: f64,
    pub inplace_gap_mm: f64,
    pub overhang_deg: f64,
    pub min_wall_mm: f64,
    pub layer_mm: f64,
    pub nozzle_d_mm: f64,
    pub baseplate_eps_mm: f64,
    pub support_allowed: bool,
}

const KEYS: &[&str] = &[
    "process",
    "version",
    "source",
    "bridge_max_mm",
    "min_region_mm2",
    "drain_hole_mm",
    "inplace_gap_mm",
    "overhang_deg",
    "min_wall_mm",
    "layer_mm",
    "nozzle_d_mm",
    "baseplate_eps_mm",
    "support_allowed",
];

pub fn load_manufacturing_profiles(text: &str) -> Result<Vec<ManufacturingProfile>, String> {
    let root: toml::Value =
        toml::from_str(text).map_err(|e| format!("invalid manufacturing profiles TOML: {e}"))?;
    let table = root.as_table().ok_or("profiles must be a table")?;
    let mut ids = BTreeSet::new();
    let mut profiles = Vec::new();
    for (id, value) in table {
        if !ids.insert(id.clone()) {
            return Err(format!("duplicate id {id}"));
        }
        let fields = value
            .as_table()
            .ok_or_else(|| format!("{id}: profile must be a table"))?;
        for key in fields.keys() {
            if !KEYS.contains(&key.as_str()) {
                return Err(format!("{id}: unknown key {key}"));
            }
        }
        let string = |key: &str| {
            fields
                .get(key)
                .and_then(toml::Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
                .ok_or_else(|| format!("{id}: missing or invalid key {key}"))
        };
        let number = |key: &str| {
            let value = fields.get(key).and_then(toml::Value::as_float).or_else(|| {
                fields
                    .get(key)
                    .and_then(toml::Value::as_integer)
                    .map(|n| n as f64)
            });
            value
                .filter(|v| v.is_finite() && *v > 0.0)
                .ok_or_else(|| format!("{id}: missing or non-positive key {key}"))
        };
        let process = string("process")?;
        if !matches!(process.as_str(), "fdm" | "sla" | "sls") {
            return Err(format!("{id}: unknown process key process ({process})"));
        }
        let version = string("version")?;
        if version.split('.').count() != 3 || version.split('.').any(|p| p.parse::<u64>().is_err())
        {
            return Err(format!("{id}: invalid semver key version"));
        }
        let support_allowed = match fields.get("support_allowed") {
            None => true,
            Some(toml::Value::Boolean(value)) => *value,
            Some(_) => {
                return Err(format!(
                    "{id}: invalid key support_allowed (expected boolean)"
                ));
            }
        };
        profiles.push(ManufacturingProfile {
            id: id.clone(),
            process,
            version,
            source: string("source")?,
            bridge_max_mm: number("bridge_max_mm")?,
            min_region_mm2: number("min_region_mm2")?,
            drain_hole_mm: number("drain_hole_mm")?,
            inplace_gap_mm: number("inplace_gap_mm")?,
            overhang_deg: number("overhang_deg")?,
            min_wall_mm: number("min_wall_mm")?,
            layer_mm: number("layer_mm")?,
            nozzle_d_mm: number("nozzle_d_mm")?,
            baseplate_eps_mm: number("baseplate_eps_mm")?,
            support_allowed,
        });
    }
    if profiles.is_empty() {
        return Err("no manufacturing profiles found".into());
    }
    Ok(profiles)
}

pub fn builtin_manufacturing_profiles() -> Result<Vec<ManufacturingProfile>, String> {
    load_manufacturing_profiles(include_str!("../../../../profiles/manufacturing.toml"))
}

#[cfg(test)]
mod tests {
    use super::*;
    const DATA: &str = include_str!("../../../../profiles/manufacturing.toml");
    #[test]
    fn builtin_profiles_match_printability_defaults() {
        let profiles = load_manufacturing_profiles(DATA).unwrap();
        assert_eq!(profiles.len(), 3);
        for profile in &profiles {
            assert!(profile.support_allowed);
            assert_eq!(profile.bridge_max_mm, 5.0);
            assert_eq!(profile.min_region_mm2, 1.0);
            assert_eq!(profile.drain_hole_mm, 3.5);
            assert_eq!(profile.overhang_deg, 45.0);
            assert_eq!(profile.min_wall_mm, 0.8);
            assert_eq!(profile.layer_mm, 0.2);
            assert_eq!(profile.nozzle_d_mm, 0.4);
            assert_eq!(profile.baseplate_eps_mm, 0.05);
        }
        for (id, gap) in [
            ("fdm_generic", 0.5),
            ("sla_generic", 0.5),
            ("sls_generic", 0.6),
        ] {
            assert_eq!(
                profiles.iter().find(|p| p.id == id).unwrap().inplace_gap_mm,
                gap
            );
        }
    }
    #[test]
    fn malformed_profiles_name_the_invalid_key() {
        let cases = [
            (DATA.replace("min_wall_mm = 0.8\n", ""), "min_wall_mm"),
            (
                DATA.replace("min_wall_mm = 0.8", "mystery = 0.8\nmin_wall_mm = 0.8"),
                "mystery",
            ),
            (
                DATA.replace("min_wall_mm = 0.8", "min_wall_mm = -0.8"),
                "min_wall_mm",
            ),
            (
                DATA.replace("process = \"fdm\"", "process = \"cnc\""),
                "process",
            ),
        ];
        for (text, key) in cases {
            assert!(
                load_manufacturing_profiles(&text)
                    .unwrap_err()
                    .contains(key)
            );
        }
        assert!(
            load_manufacturing_profiles(&DATA.replace(
                "bridge_max_mm = 5.0",
                "bridge_max_mm = 5.0\nsupport_allowed = \"yes\""
            ))
            .unwrap_err()
            .contains("support_allowed")
        );
    }

    #[test]
    fn duplicate_profile_tables_are_rejected() {
        let text = format!("{DATA}\n[fdm_generic]\nprocess = \"fdm\"\n");
        assert!(
            load_manufacturing_profiles(&text)
                .unwrap_err()
                .contains("fdm_generic")
        );
    }
}
