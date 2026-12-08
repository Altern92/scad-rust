//! Checks sliced G-code features against a manufacturing profile.
use scad_core::{ExitMap, Outcome, Verdict};
use std::{fs, path::Path};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(2),
    usage: 4,
    extra: &[],
};

#[derive(Clone, Debug, Default)]
pub struct Metrics {
    pub support_mm: f64,
    pub total_mm: f64,
    pub support_layers: usize,
    pub support_sources: Vec<(usize, f64)>,
    pub longest_bridge: Option<(f64, usize, f64)>,
    pub first_height: Option<f64>,
    pub first_bbox: Option<[f64; 4]>,
    pub has_types: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Feature {
    Support,
    Bridge,
    Other,
}

pub fn parse(text: &str) -> Metrics {
    let mut m = Metrics::default();
    let mut z = 0.0;
    let mut layer = 0usize;
    let mut feature = Feature::Other;
    let mut absolute = true;
    let mut e = 0.0;
    let mut first_z = None;
    let mut bbox: Option<[f64; 4]> = None;
    let (mut run, mut run_layer, mut run_z) = (0.0, None, 0.0);
    let (mut last_x, mut last_y) = (0.0, 0.0);
    let mut first_layer = false;
    let mut support_seen = std::collections::BTreeMap::new();
    for line in text.lines() {
        let l = line.trim();
        let lower = l.to_ascii_lowercase();
        if lower.contains("layer_change") || lower.contains("change_layer") {
            layer += 1;
            run = 0.0;
            if layer > 1 {
                first_layer = false;
            }
        }
        if lower.starts_with(";z:")
            && let Ok(v) = l[3..].trim().parse::<f64>()
        {
            z = v;
        }
        if (l.starts_with("G0") || l.starts_with("G1"))
            && let Some(next_z) = word(l, 'Z')
            && (next_z - z).abs() > 1e-9
        {
            if z > 0.0 {
                layer += 1;
            }
            z = next_z;
            run = 0.0;
            run_layer = None;
        }
        if lower.starts_with(";type:") || lower.starts_with("; feature:") {
            m.has_types = true;
            let name = l
                .split_once(':')
                .map(|x| x.1.trim().to_ascii_lowercase())
                .unwrap_or_default();
            feature = if name.contains("support") {
                Feature::Support
            } else if name.contains("bridge") {
                Feature::Bridge
            } else {
                Feature::Other
            };
            first_layer = name.contains("first layer");
            run = 0.0;
        }
        if l.eq_ignore_ascii_case("M82") {
            absolute = true;
        } else if l.eq_ignore_ascii_case("M83") {
            absolute = false;
        }
        if let Some(rest) = l.strip_prefix("G92") {
            if let Some(v) = word(rest, 'E') {
                e = v;
            }
            continue;
        }
        if !(l.starts_with("G1 ") || l.starts_with("G1\t")) {
            continue;
        }
        let (x, y, new_e) = (word(l, 'X'), word(l, 'Y'), word(l, 'E'));
        let Some(ne) = new_e else {
            run = 0.0;
            continue;
        };
        let delta = if absolute {
            (ne - e).max(0.0)
        } else {
            ne.max(0.0)
        };
        e = if absolute { ne } else { e + delta };
        if delta <= 0.0 {
            run = 0.0;
            continue;
        }
        m.total_mm += delta;
        if feature == Feature::Support {
            m.support_mm += delta;
            support_seen.insert(layer, z);
        }
        if feature == Feature::Bridge {
            let nx = x.unwrap_or(last_x);
            let ny = y.unwrap_or(last_y);
            // Contiguous extrusion displacement is the bridge span; omitted axes keep zero here.
            let len = (nx - last_x).hypot(ny - last_y);
            run += len;
            if run_layer.is_none() {
                run_layer = Some(layer);
                run_z = z;
            }
            if m.longest_bridge.is_none_or(|v| run > v.0) {
                m.longest_bridge = Some((run, run_layer.unwrap_or(layer), run_z));
            }
        } else {
            run = 0.0;
            run_layer = None;
        }
        if first_layer || layer <= 1 {
            first_z.get_or_insert(z);
            if let (Some(x), Some(y)) = (x, y) {
                bbox = Some(match bbox {
                    Some(b) => [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)],
                    None => [x, y, x, y],
                });
            }
        }
        if let Some(v) = x {
            last_x = v;
        }
        if let Some(v) = y {
            last_y = v;
        }
    }
    m.support_layers = support_seen.len();
    m.support_sources = support_seen.into_iter().collect();
    m.first_height = first_z;
    m.first_bbox = bbox;
    m
}
fn word(line: &str, key: char) -> Option<f64> {
    line.split_ascii_whitespace()
        .filter_map(|s| s.strip_prefix(key))
        .find_map(|s| s.parse().ok())
}

pub fn run(
    file: &Path,
    profile_id: Option<&str>,
    profile_file: Option<&Path>,
    stl: Option<&Path>,
) -> Outcome {
    let text = match fs::read_to_string(file) {
        Ok(s) => s,
        Err(e) => return usage(format!("{}: {e}", file.display())),
    };
    let metrics = parse(&text);
    if !metrics.has_types {
        return Outcome::new(
            Verdict::Degraded("G-code has no recognized feature type comments".into()),
            vec!["NOT CHECKED: G-code has no ;TYPE: or ;FEATURE: comments".into()],
        );
    }
    let profiles = match profile_file {
        Some(p) => fs::read_to_string(p)
            .map_err(|e| e.to_string())
            .and_then(|s| scad_core::manufacturing_profiles::load_manufacturing_profiles(&s)),
        None => scad_core::manufacturing_profiles::builtin_manufacturing_profiles(),
    };
    let profiles = match profiles {
        Ok(v) => v,
        Err(e) => return usage(e),
    };
    let id = profile_id.unwrap_or("fdm_generic");
    let Some(p) = profiles.iter().find(|p| p.id == id) else {
        return usage(format!("unknown profile {id}"));
    };
    let mut fail = Vec::new();
    let mut lines = vec![format!(
        "support extrusion: {:.3} mm / {:.3} mm total ({:.1}%), source layer/Z {:?}",
        metrics.support_mm,
        metrics.total_mm,
        if metrics.total_mm > 0.0 {
            100.0 * metrics.support_mm / metrics.total_mm
        } else {
            0.0
        },
        metrics.support_sources
    )];
    if let Some((len, layer, z)) = metrics.longest_bridge {
        lines.push(format!(
            "longest bridge: {len:.3} mm, layer {layer}, Z {z:.3} mm"
        ));
        if len > p.bridge_max_mm {
            fail.push(format!("bridge {len:.3} mm exceeds {:.3} mm at layer {layer}, Z {z:.3}; Hint: shorten the span or add support",p.bridge_max_mm));
        }
    }
    if let Some(z) = metrics.first_height {
        lines.push(format!(
            "first layer height: {z:.3} mm, source layer 1 Z {z:.3} mm"
        ));
        if !(p.layer_mm * 0.5..=p.layer_mm * 1.5).contains(&z) {
            fail.push(format!("first layer height {z:.3} mm outside {:.3}–{:.3} mm; Hint: check first-layer settings",p.layer_mm*0.5,p.layer_mm*1.5));
        }
    }
    if let Some(b) = metrics.first_bbox {
        lines.push(format!(
            "first layer XY bbox: {:.3},{:.3} to {:.3},{:.3} mm, source layer 1 Z {:.3} mm",
            b[0],
            b[1],
            b[2],
            b[3],
            metrics.first_height.unwrap_or(0.0)
        ));
    }
    if metrics.support_mm > 0.0 {
        lines.push(format!(
            "support present: {:.3} mm across {} layer(s)",
            metrics.support_mm, metrics.support_layers
        ));
        if !p.support_allowed {
            fail.push(
                "support is forbidden by profile; Hint: reorient the part or revise the profile"
                    .into(),
            );
        }
    }
    if let (Some(path), Some(bbox)) = (stl, metrics.first_bbox) {
        match bottom_footprint(path) {
            Ok((width, depth)) => {
                let area = (bbox[2] - bbox[0]).max(0.0) * (bbox[3] - bbox[1]).max(0.0);
                let footprint = width * depth;
                lines.push(format!(
                    "first layer footprint: {:.1}% of STL bottom footprint ({:.3} mm² / {:.3} mm²)",
                    if footprint > 0.0 {
                        area * 100.0 / footprint
                    } else {
                        0.0
                    },
                    area,
                    footprint
                ));
                if footprint > 0.0 && area < footprint * 0.5 {
                    fail.push("first-layer bbox is under 50% of the STL bottom footprint; Hint: reorient the part so it sits on the plate".into());
                }
            }
            Err(error) => return usage(format!("{}: {error}", path.display())),
        }
    }
    let verdict = if fail.is_empty() {
        Verdict::Pass
    } else {
        Verdict::Fail
    };
    if !fail.is_empty() {
        lines.extend(fail);
    }
    let rec = record(
        &metrics,
        file,
        if verdict == Verdict::Pass {
            scad_core::record::Judged::Pass
        } else {
            scad_core::record::Judged::Fail
        },
    );
    let mut records = Vec::new();
    let _ = scad_core::record::push(&rec, &mut records);
    Outcome {
        json: Some(serde_json::json!({"records":records})),
        ..Outcome::new(verdict, lines)
    }
}

fn bottom_footprint(path: &Path) -> Result<(f64, f64), String> {
    let mesh = scad_mesh::load(path).map_err(|e| e.to_string())?;
    let min_z = mesh
        .vertices
        .iter()
        .map(|p| p[2])
        .fold(f64::INFINITY, f64::min);
    let mut bounds: Option<[f64; 4]> = None;
    for face in &mesh.faces {
        let points = face
            .iter()
            .map(|i| mesh.vertices[*i as usize])
            .collect::<Vec<_>>();
        if points.iter().any(|p| (p[2] - min_z).abs() <= 1e-6) {
            for p in points.iter().filter(|p| (p[2] - min_z).abs() <= 1e-6) {
                bounds = Some(match bounds {
                    Some(b) => [
                        b[0].min(p[0]),
                        b[1].min(p[1]),
                        b[2].max(p[0]),
                        b[3].max(p[1]),
                    ],
                    None => [p[0], p[1], p[0], p[1]],
                });
            }
        }
    }
    let b = bounds.ok_or("STL has no measurable bottom footprint")?;
    Ok((b[2] - b[0], b[3] - b[1]))
}
fn record(
    m: &Metrics,
    path: &Path,
    verdict: scad_core::record::Judged,
) -> scad_core::record::Record {
    use scad_core::record::{EvidenceClass, Record};
    let mut r = Record::new(
        "check-gcode extrusion",
        "check-gcode",
        env!("CARGO_PKG_VERSION"),
        verdict,
        EvidenceClass::Estimated,
    );
    r.measured = Some(scad_core::record::Measured {
        value: m.support_mm,
        unit: "mm filament".into(),
        uncertainty: None,
        limit: 0.0,
        sense: scad_core::record::Sense::AtLeast,
    });
    r.derived_from.solver = Some(format!("G-code parser; {}", path.display()));
    r
}
fn usage(s: String) -> Outcome {
    Outcome::new(Verdict::Usage(s.clone()), vec![]).with_stderr(vec![format!("ERROR: {s}")])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn abs_and_relative_support_extrusion_match() {
        let a = parse(";TYPE:Support\nM82\nG1 X1 Y0 E1\nG1 X2 Y0 E2");
        let b = parse(";TYPE:Support\nM83\nG1 X1 Y0 E1\nG1 X2 Y0 E1");
        assert_eq!(a.support_mm, b.support_mm);
    }
    #[test]
    fn missing_types_is_degraded_even_if_no_support_data() {
        let m = parse("G1 X1 Y1 E1");
        assert!(!m.has_types);
    }
    #[test]
    fn bridge_runs_measure_xy_and_split_resets() {
        let a = parse(";TYPE:Bridge\nM83\nG1 X6 Y0 E1\n;TYPE:Wall\nG1 X6 Y1 E1");
        let b = parse(
            ";TYPE:Bridge\nM83\nG1 X3 Y0 E1\n;TYPE:Wall\nG1 X3 Y1 E1\n;TYPE:Bridge\nG1 X6 Y1 E1",
        );
        assert!(a.longest_bridge.unwrap().0 > b.longest_bridge.unwrap().0);
    }

    #[test]
    fn stl_bottom_footprint_rejects_a_small_first_layer_bbox() {
        let root = std::env::temp_dir().join(format!("gcode-footprint-{}", std::process::id()));
        let _ = fs::create_dir_all(&root);
        let stl = root.join("part.stl");
        let mesh = scad_mesh::Mesh {
            vertices: vec![
                [0.0, 0.0, 0.0],
                [10.0, 0.0, 0.0],
                [10.0, 10.0, 0.0],
                [0.0, 10.0, 0.0],
                [0.0, 0.0, 1.0],
                [10.0, 0.0, 1.0],
                [10.0, 10.0, 1.0],
                [0.0, 10.0, 1.0],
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
        let mut bytes = Vec::new();
        assert!(scad_mesh::write_stl(&mut bytes, &mesh).is_ok());
        assert!(fs::write(&stl, bytes).is_ok());
        let gcode = root.join("part.gcode");
        assert!(
            fs::write(
                &gcode,
                ";LAYER_CHANGE\n;Z:0.2\n;TYPE:First layer\nM82\nG1 X0 Y0 E0.2\nG1 X2 Y2 E0.3\n"
            )
            .is_ok()
        );
        let result = run(&gcode, None, None, Some(&stl));
        assert_eq!(EXIT_MAP.code_for(&result.verdict), 3);
        assert!(
            result
                .lines
                .iter()
                .any(|line| line.contains("under 50%") && line.contains("reorient"))
        );
        let _ = fs::remove_dir_all(root);
    }
}
