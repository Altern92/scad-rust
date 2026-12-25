use scad_core::{ExitMap, Outcome, Verdict};
use scad_mesh::{Mesh, boolean::intersection};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(2),
    usage: 4,
    extra: &[],
};

struct Exemption {
    pair: [String; 2],
    reason: String,
}

fn json_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        other => other.to_string(),
    }
}

fn read_exemptions(path: Option<&Path>) -> Result<Vec<Exemption>, String> {
    let Some(path) = path else {
        return Ok(Vec::new());
    };
    let error = |cause: &dyn std::fmt::Display| {
        format!("ERROR: cannot read exempt file {}: {cause}", path.display())
    };
    let bytes = fs::read(path).map_err(|e| error(&e))?;
    let doc: Value = serde_json::from_slice(&bytes).map_err(|e| error(&e))?;
    let entries = match &doc {
        Value::Object(fields) => match fields.get("exempt") {
            Some(value) => value.as_array().map(Vec::as_slice),
            None => Some(&[][..]),
        },
        value => value.as_array().map(Vec::as_slice),
    }.ok_or_else(|| format!(
        "ERROR: {} must contain a JSON list of exemptions, or an object with an \"exempt\" list.",
        path.display()
    ))?;
    entries
        .iter()
        .map(|entry| {
            let pair = entry
                .get("pair")
                .and_then(Value::as_array)
                .and_then(|values| <&[Value; 2]>::try_from(values.as_slice()).ok())
                .ok_or_else(|| {
                    format!("ERROR: exempt entry missing a 2-element 'pair': {entry}")
                })?;
            let pair = pair.each_ref().map(|value| json_text(value).to_lowercase());
            let reason = entry
                .get("reason")
                .map_or_else(|| "declared fusion".into(), json_text);
            Ok(Exemption { pair, reason })
        })
        .collect()
}

fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn find_exemption<'a>(rules: &'a [Exemption], left: &str, right: &str) -> Option<&'a Exemption> {
    let feature = |name: &str| {
        let stem = Path::new(name)
            .file_stem()
            .and_then(|value| value.to_str())
            .unwrap_or(name);
        stem.rsplit("__").next().unwrap_or(stem).to_lowercase()
    };
    let a = feature(left);
    let b = feature(right);
    rules.iter().find(|rule| {
        let [first, second] = &rule.pair;
        (&a == first && &b == second) || (&a == second && &b == first)
    })
}

fn overlap_volume(left: &Mesh, right: &Mesh) -> Option<f64> {
    let overlap = intersection(left, right).ok()?;
    if overlap.faces.is_empty() {
        return Some(0.0);
    }
    let volume = overlap.metrics().volume;
    (volume.abs() < 1.0 || overlap.topology().is_volume).then_some(volume)
}

fn usage(message: String) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), Vec::new()).with_stderr(vec![message])
}

pub fn run(paths: &[PathBuf], max_overlap: f64, exempt: Option<&Path>) -> Outcome {
    if paths.len() < 2 {
        return usage("Need at least 2 sub-feature STLs to check for overlap.".into());
    }
    let exemptions = match read_exemptions(exempt) {
        Ok(entries) => entries,
        Err(message) => return usage(message),
    };
    let mut meshes = Vec::with_capacity(paths.len());
    for path in paths {
        let mesh = match scad_mesh::load(path) {
            Ok(mesh) => mesh,
            Err(e) => return usage(format!("ERROR: cannot load {}: {e}", path.display())),
        };
        if mesh.faces.is_empty() {
            return usage(format!("ERROR: {} contains no geometry.", path.display()));
        }
        meshes.push((name(path), mesh));
    }

    let mut lines = Vec::new();
    let mut failures = Vec::new();
    let mut degraded = false;
    let mut judged_pairs = 0usize;
    for (index, (a, left)) in meshes.iter().enumerate() {
        for (b, right) in &meshes[index + 1..] {
            let pair = format!("{a} <-> {b}");
            let Some(volume) = overlap_volume(left, right) else {
                lines.push(format!("  UNVERIFIED: {pair} -- no mesh boolean engine available to measure overlap (build with the Rust Manifold backend enabled)"));
                degraded = true;
                continue;
            };
            judged_pairs = judged_pairs.saturating_add(1);
            if volume <= max_overlap {
                continue;
            }
            if let Some(rule) = find_exemption(&exemptions, a, b) {
                lines.push(format!(
                    "  OK (exempt, {}): {pair}, overlap {volume:.2} mm^3",
                    rule.reason
                ));
            } else {
                failures.push(format!("  - UNINTENDED SUB-FEATURE OVERLAP: {pair}, {volume:.2} mm^3 (threshold {max_overlap:.2} mm^3) -- Hint: reposition or resize one sub-feature, or declare an intentional fusion with --exempt"));
            }
        }
    }

    if !failures.is_empty() {
        lines.push("FAIL:".into());
        lines.extend(failures);
        lines.push("Fix at the source -- reposition or resize the offending sub-feature. If the overlap is an intentional fusion (e.g. a boss meant to blend into a tower), declare it with --exempt instead of raising --max-overlap-mm3 to silence a real one.".into());
        return Outcome::new(Verdict::Fail, lines);
    }
    if degraded {
        lines.push("DEGRADED: no un-exempted overlap found, but some pairs could not be measured. Treat as not checked.".into());
        return Outcome::new(Verdict::Degraded("unmeasured overlap".into()), lines);
    }
    lines.push(format!(
        "OK: no unintended overlap among {} sub-features (threshold {max_overlap:.2} mm^3).",
        paths.len()
    ));
    Outcome::new(judged_pass(judged_pairs), lines)
}

fn judged_pass(count: usize) -> Verdict {
    scad_core::Checked::new(count).map_or(Verdict::Done, Verdict::Passed)
}

#[cfg(test)]
mod tests {
    use super::{EXIT_MAP, run};
    use scad_core::{Checked, Verdict};
    use scad_mesh::Mesh;
    use std::{fs, path::PathBuf};

    #[test]
    fn three_disjoint_subfeatures_pin_three_compared_pairs() {
        let root =
            std::env::temp_dir().join(format!("subfeature-count-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&root).unwrap();
        let paths: Vec<PathBuf> = (0..3)
            .map(|i| {
                let path = root.join(format!("{i}.stl"));
                let x = i as f64 * 3.0;
                let mesh = Mesh {
                    vertices: vec![
                        [x, 0., 0.],
                        [x + 1., 0., 0.],
                        [x + 1., 1., 0.],
                        [x, 1., 0.],
                        [x, 0., 1.],
                        [x + 1., 0., 1.],
                        [x + 1., 1., 1.],
                        [x, 1., 1.],
                    ],
                    faces: vec![
                        [0, 2, 1],
                        [0, 3, 2],
                        [4, 5, 6],
                        [4, 6, 7],
                        [0, 1, 5],
                        [0, 5, 4],
                        [1, 2, 6],
                        [1, 6, 5],
                        [2, 3, 7],
                        [2, 7, 6],
                        [3, 0, 4],
                        [3, 4, 7],
                    ],
                };
                scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), &mesh).unwrap();
                path
            })
            .collect();
        let outcome = run(&paths, 0.1, None);
        assert_eq!(outcome.verdict, Verdict::Passed(Checked::new(3).unwrap())); // 3 choose 2 sub-feature pairs
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn missing_pair_is_usage_error() {
        let outcome = run(&[], 0.5, None);
        assert_eq!(EXIT_MAP.code_for(&outcome.verdict), 4);
        assert_eq!(
            outcome.stderr_lines,
            ["Need at least 2 sub-feature STLs to check for overlap."]
        );
    }
}
