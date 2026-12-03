use scad_core::{ExitMap, Outcome, Verdict};
use scad_mesh::{Containment, Point};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    f64::consts::TAU,
    fs,
    path::{Path, PathBuf},
};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[],
};

struct Attachment {
    name: String,
    part: String,
    point: Point,
    feature: String,
    min_material: Option<f64>,
}

fn number(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| value.as_str()?.parse().ok())
}

fn parse_point(value: &Value) -> Option<Point> {
    let [x, y, z] = <&[Value; 3]>::try_from(value.as_array()?.as_slice()).ok()?;
    Some([number(x)?, number(y)?, number(z)?])
}

fn python_string(value: &str) -> String {
    let delimiter = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut result = String::from(delimiter);
    for ch in value.chars() {
        if ch == delimiter || ch == '\\' {
            result.push('\\');
        }
        if ch.is_control() {
            result.extend(ch.escape_debug());
        } else {
            result.push(ch);
        }
    }
    result.push(delimiter);
    result
}

fn read_attachments(path: &Path) -> Result<Vec<Attachment>, String> {
    let error = |cause: &dyn std::fmt::Display| {
        format!(
            "ERROR: cannot read attachments file {}: {cause}",
            path.display()
        )
    };
    let bytes = fs::read(path).map_err(|cause| error(&cause))?;
    let doc: Value = serde_json::from_slice(&bytes).map_err(|cause| error(&cause))?;
    let entries = doc
        .as_array()
        .filter(|entries| !entries.is_empty())
        .ok_or_else(|| {
            format!(
                "ERROR: {} must be a non-empty JSON list of attachment entries",
                path.display()
            )
        })?;
    entries
        .iter()
        .enumerate()
        .map(|(idx, entry)| {
            let Some(fields) = entry.as_object() else {
                return Err(format!(
                    "ERROR: entry {idx} in {} is not an object",
                    path.display()
                ));
            };
            for key in ["name", "part", "at"] {
                if !fields.contains_key(key) {
                    return Err(format!(
                        "ERROR: entry {idx} in {} is missing required key '{key}'",
                        path.display()
                    ));
                }
            }
            let name = fields["name"].as_str().unwrap_or_default().to_owned();
            let part = fields["part"]
                .as_str()
                .ok_or_else(|| format!("ERROR: entry {idx} ({name}): 'part' must be a string"))?
                .to_owned();
            let point = parse_point(&fields["at"])
                .ok_or_else(|| format!("ERROR: entry {idx} ({name}): 'at' must be [x, y, z]"))?;
            let feature = fields
                .get("feature")
                .and_then(Value::as_str)
                .unwrap_or("attachment")
                .to_owned();
            let min_material = fields
                .get("min_material_mm")
                .and_then(number)
                .filter(|value| *value != 0.0);
            Ok(Attachment {
                name,
                part,
                point,
                feature,
                min_material,
            })
        })
        .collect()
}

fn solid_ring(mesh: &Containment, [x, y, z]: Point, radius: f64) -> usize {
    (0..6)
        .flat_map(|sample| {
            let (dy, dx) = (TAU * f64::from(sample) / 6.0).sin_cos();
            let (dx, dy) = (dx * radius, dy * radius);
            [
                [x + dx, y + dy, z],
                [x + dx, y, z + dy],
                [x, y + dx, z + dy],
            ]
        })
        .filter(|&point| mesh.contains(point))
        .count()
}

fn usage(message: String, lines: Vec<String>) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), lines).with_stderr(vec![message])
}

pub fn run(attachments: &Path, stls: &[PathBuf]) -> Outcome {
    run_with_assets(attachments, stls, None)
}

pub(crate) fn run_with_assets(attachments: &Path, stls: &[PathBuf], assets: Option<&crate::mesh_assets::MeshAssets>) -> Outcome {
    let entries = match read_attachments(attachments) {
        Ok(entries) => entries,
        Err(error) => return usage(error, vec![]),
    };
    let mut meshes = BTreeMap::new();
    let mut order = Vec::new();
    for path in stls {
        if !path.is_file() {
            return usage(format!("ERROR: STL not found: {}", path.display()), vec![]);
        }
        let decoded;
        let mesh = if let Some(mesh) = assets.and_then(|assets| assets.get(path)) {
            mesh
        } else {
            decoded = match scad_mesh::load(path) {
                Ok(mesh) => mesh,
                Err(error) => return usage(format!("ERROR: cannot load mesh {}: {error}", path.display()), vec![]),
            };
            &decoded
        };
        let Some(index) = Containment::new(mesh) else {
            return usage(
                format!("ERROR: STL is empty or invalid: {}", path.display()),
                vec![],
            );
        };
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if !meshes.contains_key(&name) {
            order.push(name.clone());
        }
        let metrics = mesh.metrics();
        let bare = metrics.bounds.and_then(|[low, high]| {
            let bbox: f64 = low.into_iter().zip(high).map(|(a, b)| b - a).product();
            (mesh.topology().is_volume && metrics.volume >= 0.995 * bbox)
                .then_some((metrics.volume, bbox))
        });
        meshes.insert(name, (index, bare));
    }

    let mut lines = Vec::new();
    let mut failures = Vec::new();
    for entry in &entries {
        let part = entry.part.to_lowercase();
        let matches: Vec<_> = order
            .iter()
            .filter(|name| {
                Path::new(name)
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .is_some_and(|stem| stem.to_lowercase() == part)
            })
            .collect();
        let (name, (index, bare)) = match matches.as_slice() {
            [name] => (*name, &meshes[*name]),
            [] => {
                return usage(
                    format!(
                        "ERROR: no input STL matches part {} (declared by attachment {})",
                        python_string(&entry.part),
                        python_string(&entry.name)
                    ),
                    lines,
                );
            }
            several => {
                let names: Vec<_> = several.iter().map(|name| python_string(name)).collect();
                return usage(
                    format!(
                        "ERROR: part {} (attachment {}) matches multiple STLs: [{}]",
                        python_string(&entry.part),
                        python_string(&entry.name),
                        names.join(", ")
                    ),
                    lines,
                );
            }
        };
        let inside = index.contains(entry.point);
        let mut detail = if inside {
            "material present"
        } else {
            "EMPTY SPACE"
        }
        .to_owned();
        let ring = entry.min_material.filter(|_| inside).map(|width| {
            let radius = width / 2.0;
            let result = solid_ring(index, entry.point, radius);
            detail.push_str(&format!(", ring {result}/18 solid at r={radius:.2}mm"));
            result
        });
        let bare = bare.filter(|_| inside);
        if let Some((volume, bbox)) = bare {
            detail.push_str(&format!("; but {name} is a bare block ({volume:.0} of {bbox:.0} mm3 bounding box): no boss, hole or flange anywhere -- Hint: model the attachment feature the fastener goes through"));
        }
        let point = format!("{:?}", entry.point);
        let status = if !inside {
            failures.push(format!("  - {} ({name}): no material at {point} -- the attachment feature is missing, was removed, or has drifted. A fastener cannot go through air.", entry.name));
            "FAIL"
        } else if bare.is_some() || ring.is_some_and(|solid| solid < 9) {
            let solid = ring.map_or_else(|| "None".to_owned(), |count| count.to_string());
            failures.push(format!("  - {} ({name}): material at {point} is too thin (ring only {solid} solid samples) -- likely a sliver, not a usable boss.", entry.name));
            "FAIL"
        } else {
            "PASS"
        };
        let hint = if !inside {
            " -- Hint: model the missing feature in the part, or correct the declared point in attachments.json (wrong coordinate system?)"
        } else if status == "FAIL" {
            " -- Hint: thicken the boss around the point, or lower min_material in attachments.json if the smaller ring is really enough"
        } else {
            ""
        };
        lines.push(format!(
            "{status}: {} [{}] on {name} at {point} -- {detail}{hint}",
            entry.name, entry.feature
        ));
    }
    lines.push(String::new());
    if failures.is_empty() {
        lines.push(format!(
            "OK: all {} declared attachment point(s) have material.",
            entries.len()
        ));
        Outcome::new(Verdict::Pass, lines)
    } else {
        lines.push(format!(
            "{} of {} declared attachment point(s) have a problem:",
            failures.len(),
            entries.len()
        ));
        lines.extend(failures);
        lines.push("Fix by modelling the feature, or correct the declared point if it was written in the wrong coordinate system -- do not delete the declaration to make this pass.".into());
        Outcome::new(Verdict::Fail, lines)
    }
}

#[cfg(test)]
mod tests {
    use super::{EXIT_MAP, run};
    use std::path::Path;

    #[test]
    fn missing_declaration_is_usage_error() {
        let output = run(Path::new("unavailable/attachments.json"), &[]);
        assert_eq!(EXIT_MAP.code_for(&output.verdict), 4);
        assert!(output.stderr_lines[0].contains("cannot read attachments file"));
    }
}
