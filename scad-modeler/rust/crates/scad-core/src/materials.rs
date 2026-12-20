//! Sourced, read-only material profiles and their trust-boundary validation.
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq)]
pub struct MaterialProfile {
    pub id: String,
    pub material: String,
    pub evidence: String,
    pub symmetry: String,
    pub process: String,
    pub source: String,
    pub doi: String,
    pub url: String,
    pub checked_by: String,
    pub e1: Option<f64>,
    pub e2: Option<f64>,
    pub e3: Option<f64>,
    pub nu12: Option<f64>,
    pub nu23: Option<f64>,
    pub nu31: Option<f64>,
    pub g12: Option<f64>,
    pub g13: Option<f64>,
    pub g23: Option<f64>,
    pub alpha_1_per_k: Option<f64>,
    pub alpha_2_per_k: Option<f64>,
    pub alpha_3_per_k: Option<f64>,
    pub values: toml::Table,
}

fn numeric(table: &toml::Table, key: &str) -> Option<f64> {
    table.get(key).and_then(toml::Value::as_float).or_else(|| {
        table
            .get(key)
            .and_then(toml::Value::as_integer)
            .map(|v| v as f64)
    })
}

fn validate_numeric_values(id: &str, value: &toml::Value, path: &str) -> Result<(), String> {
    match value {
        toml::Value::Table(table) => {
            for (key, child) in table {
                let path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                validate_numeric_values(id, child, &path)?;
            }
        }
        toml::Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                validate_numeric_values(id, child, &format!("{path}[{index}]"))?;
            }
        }
        toml::Value::Float(n)
            if (path.starts_with('E')
                || path.starts_with('G')
                || path.starts_with("Ec")
                || path.contains("strength")
                || path.contains("yield"))
                && (!n.is_finite() || *n <= 0.0) =>
        {
            return Err(format!("{id}: {path} must be finite and positive"));
        }
        toml::Value::Integer(n)
            if (path.starts_with('E')
                || path.starts_with('G')
                || path.starts_with("Ec")
                || path.contains("strength")
                || path.contains("yield"))
                && *n <= 0 =>
        {
            return Err(format!("{id}: {path} must be finite and positive"));
        }
        _ => {}
    }
    Ok(())
}

impl MaterialProfile {
    pub fn positive_definite_status(&self) -> Result<&'static str, String> {
        if matches!(
            self.symmetry.as_str(),
            "in_plane_only" | "per_axis_compression"
        ) {
            return Ok("partial: not a full stiffness matrix");
        }
        let num = |key: &str| numeric(&self.values, key);
        let e1 = num("E1").ok_or_else(|| format!("{}: missing E1 for PD check", self.id))?;
        let e2 = num("E2").ok_or_else(|| format!("{}: missing E2 for PD check", self.id))?;
        let e3 = if self.symmetry == "transversely_isotropic" {
            e2
        } else {
            num("E3").ok_or_else(|| format!("{}: missing E3 for PD check", self.id))?
        };
        let n12 = num("nu12").ok_or_else(|| format!("{}: missing nu12 for PD check", self.id))?;
        let n23 = num("nu23").ok_or_else(|| format!("{}: missing nu23 for PD check", self.id))?;
        let n31 = if self.symmetry == "transversely_isotropic" {
            n12
        } else {
            num("nu31").ok_or_else(|| format!("{}: missing nu31 for PD check", self.id))?
        };
        let (g23, g13, g12) = if self.symmetry == "transversely_isotropic" {
            (
                e2 / (2.0 * (1.0 + n23)),
                num("G12").ok_or_else(|| format!("{}: missing G12", self.id))?,
                num("G12").ok_or_else(|| format!("{}: missing G12", self.id))?,
            )
        } else {
            (
                num("G23").ok_or_else(|| format!("{}: missing G23", self.id))?,
                num("G13").ok_or_else(|| format!("{}: missing G13", self.id))?,
                num("G12").ok_or_else(|| format!("{}: missing G12", self.id))?,
            )
        };
        let mut a = [[0.0; 6]; 6];
        a[0][0] = 1.0 / e1;
        a[1][1] = 1.0 / e2;
        a[2][2] = 1.0 / e3;
        a[0][1] = -n12 / e1;
        a[1][0] = -n12 / e1;
        // nu31 is the minor ratio for loading along 3: nu13 = nu31 * E1 / E3.
        let s13 = if self.symmetry == "transversely_isotropic" {
            -n12 / e1 // The source assumes nu13 = nu12 in the isotropic 2-3 plane.
        } else {
            -n31 / e3
        };
        a[0][2] = s13;
        a[2][0] = s13;
        a[1][2] = -n23 / e2;
        a[2][1] = -n23 / e2;
        a[3][3] = 1.0 / g23;
        a[4][4] = 1.0 / g13;
        a[5][5] = 1.0 / g12;
        for i in 0..6 {
            let d = a[i][i] - (0..i).map(|k| a[i][k] * a[i][k]).sum::<f64>();
            if !d.is_finite() || d <= 0.0 {
                return Err(format!("{}: positive-definite check failed", self.id));
            }
            a[i][i] = d.sqrt();
            for j in i + 1..6 {
                a[j][i] = (a[j][i] - (0..i).map(|k| a[j][k] * a[i][k]).sum::<f64>()) / a[i][i];
            }
        }
        Ok("positive definite")
    }
}

pub fn load_materials(text: &str) -> Result<Vec<MaterialProfile>, String> {
    let root: toml::Value =
        toml::from_str(text).map_err(|e| format!("invalid materials TOML: {e}"))?;
    let rows = root
        .get("profile")
        .and_then(toml::Value::as_array)
        .ok_or("missing profile array")?;
    let mut ids = BTreeSet::new();
    let mut out = Vec::new();
    for row in rows {
        let t = row.as_table().ok_or("profile must be a table")?;
        let required = |key: &str| {
            t.get(key)
                .and_then(toml::Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
                .ok_or_else(|| format!("missing {key}"))
        };
        let id = required("id")?;
        if !ids.insert(id.clone()) {
            return Err(format!("duplicate id {id}"));
        }
        let evidence = required("evidence")?;
        if !matches!(evidence.as_str(), "measured" | "computed") {
            return Err(format!("{id}: unknown evidence {evidence}"));
        }
        let symmetry = required("symmetry")?;
        if !matches!(
            symmetry.as_str(),
            "orthotropic" | "transversely_isotropic" | "in_plane_only" | "per_axis_compression"
        ) {
            return Err(format!("{id}: unknown symmetry {symmetry}"));
        }
        let has_uncertainty = t.iter().any(|(key, value)| {
            key.ends_with("_sd")
                || (key == "uncertainty" && value.as_str().is_some_and(|s| !s.trim().is_empty()))
        });
        if !has_uncertainty {
            return Err(format!(
                "{id}: missing uncertainty (give *_sd values or an uncertainty note)"
            ));
        }
        let profile = MaterialProfile {
            id: id.clone(),
            material: required("material")?,
            evidence,
            symmetry,
            process: required("process")?,
            source: required("source")?,
            doi: required("doi")?,
            url: required("url")?,
            checked_by: required("checked_by")?,
            e1: None,
            e2: None,
            e3: None,
            nu12: None,
            nu23: None,
            nu31: None,
            g12: None,
            g13: None,
            g23: None,
            alpha_1_per_k: None,
            alpha_2_per_k: None,
            alpha_3_per_k: None,
            values: t.clone(),
        };
        validate_numeric_values(&id, row, "")?;
        let num = |key: &str| numeric(t, key);
        if profile.symmetry == "transversely_isotropic"
            && let Some(v) = num("nu23")
            && (!v.is_finite() || v.abs() >= 0.5)
        {
            return Err(format!(
                "{id}: nu23 must have |nu| < 0.5 for the isotropic plane"
            ));
        }
        let mut profile = profile;
        profile.e1 = num("E1");
        profile.e2 = num("E2");
        profile.e3 = num("E3");
        profile.nu12 = num("nu12");
        profile.nu23 = num("nu23");
        profile.nu31 = num("nu31");
        profile.g12 = num("G12");
        profile.g13 = num("G13");
        profile.g23 = num("G23");
        for key in ["alpha_1_per_k", "alpha_2_per_k", "alpha_3_per_k"] {
            if let Some(value) = num(key)
                && (!value.is_finite() || value < 0.0)
            {
                return Err(format!("{id}: {key} must be finite and nonnegative"));
            }
        }
        profile.alpha_1_per_k = num("alpha_1_per_k");
        profile.alpha_2_per_k = num("alpha_2_per_k");
        profile.alpha_3_per_k = num("alpha_3_per_k");
        profile.positive_definite_status()?;
        out.push(profile);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    const DATA: &str = include_str!("../../../../materials/materials.toml");
    #[test]
    fn shipped_profiles_and_rve_minor_are_valid() {
        let p = load_materials(DATA).unwrap();
        assert_eq!(p.len(), 6);
        let matsika = p
            .iter()
            .find(|profile| profile.id == "pla_matsika_klossa_2024_cte")
            .unwrap();
        assert_eq!(matsika.alpha_1_per_k, Some(96e-6));
        assert_eq!(matsika.alpha_2_per_k, Some(99e-6));
        let issabayeva = p
            .iter()
            .find(|profile| profile.id == "pla_issabayeva_2023_cte")
            .unwrap();
        assert_eq!(issabayeva.alpha_1_per_k, Some(71.37e-6));
        assert_eq!(issabayeva.alpha_2_per_k, Some(69.9e-6));
        assert_eq!(issabayeva.alpha_3_per_k, Some(74.36e-6));
        assert_eq!(
            p[0].positive_definite_status().unwrap(),
            "positive definite"
        );
        let rve = p
            .iter()
            .find(|profile| profile.id == "pla_bartosiak2023_rve")
            .unwrap();
        assert_eq!(rve.positive_definite_status().unwrap(), "positive definite");
        let n12 = 0.28_f64;
        let n21 = n12 * 2900.0 / 3500.0;
        let n23 = 0.35_f64;
        let n32 = n23 * 3100.0 / 2900.0;
        let n31 = 0.35_f64;
        let n13 = n31 * 3500.0 / 3100.0;
        let minor = 1.0 - n12 * n21 - n23 * n32 - n31 * n13 - 2.0 * n21 * n32 * n13;
        assert!((minor - 0.597).abs() < 0.002, "{minor}");
    }
    #[test]
    fn missing_doi_is_rejected_at_load_boundary() {
        let src = DATA.replace("doi = \"10.1016/j.matdes.2017.03.051\"\n", "");
        assert!(load_materials(&src).unwrap_err().contains("doi"));
    }

    #[test]
    fn duplicate_profile_id_is_rejected_at_load_boundary() {
        let src = DATA.replace(
            "id = \"pla_bartosiak2023_rve\"",
            "id = \"pla_song2017_machined_ud\"",
        );
        assert!(load_materials(&src).unwrap_err().contains("duplicate id"));
    }

    #[test]
    fn unknown_evidence_is_rejected_at_load_boundary() {
        let src = DATA.replace("evidence = \"computed\"", "evidence = \"guessed\"");
        assert!(
            load_materials(&src)
                .unwrap_err()
                .contains("unknown evidence")
        );
    }

    #[test]
    fn negative_modulus_is_rejected_at_load_boundary() {
        let src = DATA.replace("E1 = 3500.0", "E1 = -1.0");
        assert!(load_materials(&src).unwrap_err().contains("E1"));
    }

    #[test]
    fn negative_thermal_expansion_is_rejected_at_load_boundary() {
        let bad = DATA.replace("alpha_1_per_k = 0.000096", "alpha_1_per_k = -0.000096");
        assert!(load_materials(&bad).unwrap_err().contains("alpha_1_per_k"));
    }

    #[test]
    fn every_loaded_material_value_has_uncertainty_or_states_it_is_unknown() {
        let src = DATA.replace(
            "uncertainty = \"computed RVE model; the source reports no uncertainty\"\n",
            "",
        );
        assert_ne!(src, DATA);
        let err = load_materials(&src).unwrap_err();
        assert!(
            err.contains("pla_bartosiak2023_rve") && err.contains("missing uncertainty"),
            "{err}"
        );
    }

    #[test]
    fn measured_profile_without_sd_values_is_rejected_at_load_boundary() {
        let src = DATA
            .replace("E1_sd = 80.0\n", "")
            .replace("E2_sd = 130.0\n", "")
            .replace("strength_tension_sd = { dir1 = 8.0, dir2 = 8.0 }\n", "");
        assert_ne!(src, DATA);
        let err = load_materials(&src).unwrap_err();
        assert!(
            err.contains("pla_bartosiak2023_flat_asprinted") && err.contains("missing uncertainty"),
            "{err}"
        );
    }

    #[test]
    fn non_pd_rve_is_rejected_by_loader() {
        let bad = DATA.replace("nu12 = 0.28", "nu12 = 0.9");
        let err = load_materials(&bad).unwrap_err();
        assert!(
            err.contains("pla_bartosiak2023_rve") && err.contains("positive-definite"),
            "{err}"
        );
    }
}
