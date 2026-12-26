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
    pub non_finite: Option<String>,
}
const MIN_EXTRUSION_MM: f64 = 0.1;
#[derive(Clone, Copy, Debug, PartialEq)]
enum Feature {
    Support,
    Bridge,
    Other,
}

pub fn parse(text: &str) -> Metrics {
    // Layers are the distinct Z heights that carry extrusion: layer-change comments differ per slicer and
    // travel Z-hops move Z without printing, so neither is counted.
    // Z in mm at 0.1 um resolution: far inside i64 for any printer.
    #[allow(clippy::cast_possible_truncation)]
    let key = |z: f64| (z * 1e4).round() as i64;
    let mut m = Metrics::default();
    let (mut z, mut e, mut absolute) = (0.0, 0.0, true);
    let mut feature = Feature::Other;
    let (mut last_x, mut last_y) = (0.0, 0.0);
    let mut support_z = std::collections::BTreeSet::new();
    let mut bboxes: std::collections::BTreeMap<i64, (f64, Option<[f64; 4]>)> = Default::default();
    let mut bridge: Option<(f64, f64)> = None;
    for line in text.lines() {
        let l = line.trim();
        let lower = l.to_ascii_lowercase();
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
        }
        // Prusa/Orca ";Z:0.2" and Bambu "; Z_HEIGHT: 0.2" announce the layer height before its Z move.
        if let Some((label, v)) = [(";Z:", "z:"), ("; Z_HEIGHT:", " z_height:")]
            .iter()
            .find_map(|(label, prefix)| {
                lower
                    .strip_prefix(';')?
                    .strip_prefix(prefix)
                    .map(|v| (*label, v))
            })
            && let Ok(value) = v.trim().parse::<f64>()
        {
            if value.is_finite() {
                z = value;
            } else {
                m.non_finite
                    .get_or_insert_with(|| format!("{label}{}", v.trim()));
            }
        }
        for token in l.split(';').next().unwrap_or("").split_ascii_whitespace() {
            let Some(value) = token.get(1..) else {
                continue;
            };
            if value.parse::<f64>().is_ok_and(|number| !number.is_finite()) {
                m.non_finite.get_or_insert_with(|| token.to_owned());
            }
        }
        if l.eq_ignore_ascii_case("M82") {
            absolute = true;
        } else if l.eq_ignore_ascii_case("M83") {
            absolute = false;
        }
        if let Some(rest) = l.strip_prefix("G92") {
            if let Some(v) = word(rest, 'E', &mut m.non_finite) {
                e = v;
            }
            continue;
        }
        let code = l.split(';').next().unwrap_or("");
        if !(code.starts_with("G0") || code.starts_with("G1")) {
            continue;
        }
        if let Some(next_z) = word(code, 'Z', &mut m.non_finite) {
            z = next_z;
        }
        let (x, y) = (
            word(code, 'X', &mut m.non_finite),
            word(code, 'Y', &mut m.non_finite),
        );
        let (nx, ny) = (x.unwrap_or(last_x), y.unwrap_or(last_y));
        let delta = match (code.starts_with("G1"), word(code, 'E', &mut m.non_finite)) {
            (true, Some(ne)) if absolute => {
                let d = ne - e;
                e = ne;
                d
            }
            (true, Some(ne)) => ne,
            _ => 0.0,
        };
        // E without X/Y is a retract/unretract, not printed material.
        if delta > 0.0 && (x.is_some() || y.is_some()) {
            m.total_mm += delta;
            if feature == Feature::Support {
                m.support_mm += delta;
                support_z.insert(key(z));
            }
            if feature == Feature::Bridge {
                // A bridge line spans the gap in one straight move; zigzag connectors are separate moves.
                let len = (nx - last_x).hypot(ny - last_y);
                if bridge.is_none_or(|(best, _)| len > best) {
                    bridge = Some((len, z));
                }
            }
            let slot = bboxes.entry(key(z)).or_insert((z, None));
            for (px, py) in [(last_x, last_y), (nx, ny)] {
                slot.1 = Some(match slot.1 {
                    Some(b) => [b[0].min(px), b[1].min(py), b[2].max(px), b[3].max(py)],
                    None => [px, py, px, py],
                });
            }
        }
        (last_x, last_y) = (nx, ny);
    }
    let layers: Vec<i64> = bboxes.keys().copied().collect();
    let layer_of = |z: f64| layers.binary_search(&key(z)).map_or(0, |i| i + 1);
    m.support_layers = support_z.len();
    m.support_sources = support_z
        .into_iter()
        .map(|k| {
            (
                layers.binary_search(&k).map_or(0, |i| i + 1),
                k as f64 / 1e4,
            )
        })
        .collect();
    m.longest_bridge = bridge.map(|(len, z)| (len, layer_of(z), z));
    if let Some((_, (z, b))) = bboxes.into_iter().next() {
        m.first_height = Some(z);
        m.first_bbox = b;
    }
    m
}
fn word(line: &str, key: char, non_finite: &mut Option<String>) -> Option<f64> {
    line.split_ascii_whitespace().find_map(|word| {
        let value = word.strip_prefix(key)?;
        let number = value.parse::<f64>().ok()?;
        if !number.is_finite() {
            non_finite.get_or_insert_with(|| word.to_owned());
            None
        } else {
            Some(number)
        }
    })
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
    if let Some(word) = &metrics.non_finite {
        return usage(format!("G-code contains non-finite numeric word {word}"));
    }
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
    let mut judged = 0usize;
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
        judged += 1;
        lines.push(format!(
            "longest bridge: {len:.3} mm, layer {layer}, Z {z:.3} mm"
        ));
        if len > p.bridge_max_mm {
            fail.push(format!("bridge {len:.3} mm exceeds {:.3} mm at layer {layer}, Z {z:.3}; Hint: shorten the span or add support",p.bridge_max_mm));
        }
    }
    if let Some(z) = metrics.first_height {
        judged += 1;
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
        judged += 1;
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
                if footprint > 0.0 {
                    judged += 1;
                    if area < footprint * 0.5 {
                        fail.push("first-layer bbox is under 50% of the STL bottom footprint; Hint: reorient the part so it sits on the plate".into());
                    }
                }
            }
            Err(error) => return usage(format!("{}: {error}", path.display())),
        }
    }
    judged += 1;
    let verdict = if !fail.is_empty() {
        Verdict::Fail
    } else if metrics.total_mm < MIN_EXTRUSION_MM {
        Verdict::Degraded("G-code has no extrusion moves".into())
    } else {
        scad_core::Checked::new(judged).map_or(Verdict::Done, Verdict::Pass)
    };
    if metrics.total_mm < MIN_EXTRUSION_MM && fail.is_empty() {
        lines.push(
            "DEGRADED: G-code contains no extrusion moves; feature checks are not verified.".into(),
        );
    }
    if !fail.is_empty() {
        lines.extend(fail);
    }
    let mut records = Vec::new();
    if let Some((len, _, _)) = metrics.longest_bridge {
        let judged = if len > p.bridge_max_mm {
            scad_core::record::Judged::Fail
        } else {
            scad_core::record::Judged::Pass
        };
        let _ = scad_core::record::push(&record(len, p.bridge_max_mm, file, judged), &mut records);
    }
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
    bridge_mm: f64,
    limit_mm: f64,
    path: &Path,
    verdict: scad_core::record::Judged,
) -> scad_core::record::Record {
    use scad_core::record::{EvidenceClass, Record};
    let mut r = Record::new(
        "check-gcode longest bridge",
        "check-gcode",
        env!("CARGO_PKG_VERSION"),
        verdict,
        EvidenceClass::Estimated,
    );
    r.measured = Some(scad_core::record::Measured {
        value: bridge_mm,
        unit: "mm".into(),
        uncertainty: None,
        limit: limit_mm,
        sense: scad_core::record::Sense::AtMost,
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
    fn non_finite_words_and_comment_heights_are_rejected() {
        for text in [
            ";TYPE:Bridge\nM83\nG1 X1 Y0 ENaN",
            ";TYPE:Bridge\nM83\nG1 X1 Y0 E1 Zinf",
            ";TYPE:Bridge\nM83\nG1 X1 Y0 E1 Fnan",
            ";TYPE:Bridge\nG92 E-infinity",
            ";TYPE:Bridge\n;Z:nan",
            ";TYPE:Bridge\n; Z_HEIGHT: infinity",
        ] {
            assert!(parse(text).non_finite.is_some(), "{text}");
        }
        let metrics = parse(";TYPE:Bridge\nM83\nG1 X1 Y0 E1");
        assert_eq!(metrics.non_finite, None);
    }

    #[test]
    fn typed_gcode_without_extrusion_is_degraded_and_not_pass() {
        let root = std::env::temp_dir().join(format!("gcode-empty-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&root).unwrap();
        let gcode = root.join("empty.gcode");
        fs::write(&gcode, ";TYPE:Outer wall\nG0 X10 Y10\n").unwrap();
        let outcome = run(&gcode, None, None, None);
        assert_eq!(EXIT_MAP.code_for(&outcome.verdict), 2);
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.contains("no extrusion moves"))
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn pass_count_is_the_number_of_gcode_limits_compared() {
        let root = std::env::temp_dir().join(format!("gcode-count-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&root).unwrap();
        let gcode = root.join("count.gcode");
        fs::write(&gcode, ";TYPE:Bridge\nM83\nG1 Z0.2\nG1 X1 E1\nG1 X2 E1\n").unwrap();
        let outcome = run(&gcode, None, None, None);
        assert_eq!(
            outcome.verdict,
            Verdict::Pass(scad_core::Checked::new(3).unwrap())
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn sub_tenth_millimeter_extrusion_is_degraded() {
        let root = std::env::temp_dir().join(format!("gcode-tiny-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&root).unwrap();
        let gcode = root.join("tiny.gcode");
        fs::write(&gcode, ";TYPE:Outer wall\n;Z:0.2\nM83\nG1 X1 E0.00001\n").unwrap();
        let outcome = run(&gcode, None, None, None);
        assert_eq!(EXIT_MAP.code_for(&outcome.verdict), 2);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn non_finite_gcode_numeric_word_is_usage_error() {
        let root = std::env::temp_dir().join(format!("gcode-nan-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&root).unwrap();
        let gcode = root.join("nan.gcode");
        fs::write(&gcode, ";TYPE:Bridge\n;Z:NaN\nG92 E0\n").unwrap();
        let outcome = run(&gcode, None, None, None);
        assert_eq!(EXIT_MAP.code_for(&outcome.verdict), 4);
        assert!(outcome.lines.is_empty());
        assert!(
            outcome
                .stderr_lines
                .iter()
                .any(|line| line.contains("non-finite"))
        );
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn bridge_span_is_the_longest_single_move_not_the_zigzag_sum() {
        // Three 4 mm bridge lines joined by 0.4 mm connectors: span 4 mm, not 12.8 mm.
        let zigzag = parse(
            ";TYPE:Bridge\nM83\nG1 X4 Y0 E1\nG1 X4 Y0.4 E0.1\nG1 X0 Y0.4 E1\nG1 X0 Y0.8 E0.1\nG1 X4 Y0.8 E1",
        );
        assert!((zigzag.longest_bridge.unwrap().0 - 4.0).abs() < 1e-9);
        let long = parse(";TYPE:Bridge\nM83\nG1 X6 Y0 E1");
        assert!((long.longest_bridge.unwrap().0 - 6.0).abs() < 1e-9);
    }

    #[test]
    fn layers_follow_extrusion_z_not_comments_or_z_hops() {
        // Bambu-style: a layer comment plus a Z move, and a travel Z-hop on the first layer.
        let m = parse(
            "; CHANGE_LAYER\n;LAYER_CHANGE\n;TYPE:Outer wall\nM83\nG1 Z0.2\nG1 X0 Y0 E0.1\nG1 X10 Y0 E1\nG1 Z0.6\nG0 X10 Y10\nG1 Z0.2\nG1 X0 Y10 E1\n; CHANGE_LAYER\nG1 Z0.4\n;TYPE:Bridge\nG1 X5 Y10 E1",
        );
        assert_eq!(m.first_height, Some(0.2));
        assert_eq!(m.first_bbox, Some([0.0, 0.0, 10.0, 10.0]));
        assert_eq!(m.longest_bridge.map(|b| b.1), Some(2));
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

    #[test]
    fn stl_bottom_footprint_accepts_exactly_half_and_rejects_below_half() {
        let root = std::env::temp_dir().join(format!(
            "gcode-half-footprint-{}",
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(&root).unwrap();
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
        scad_mesh::write_stl(&mut bytes, &mesh).unwrap();
        fs::write(&stl, bytes).unwrap();
        let gcode = root.join("part.gcode");
        fs::write(
            &gcode,
            ";LAYER_CHANGE\n;Z:0.2\n;TYPE:First layer\nM82\nG1 X0 Y0 E0.2\nG1 X5 Y10 E0.3\n",
        )
        .unwrap();
        assert!(run(&gcode, None, None, Some(&stl)).verdict.is_pass());
        fs::write(
            &gcode,
            ";LAYER_CHANGE\n;Z:0.2\n;TYPE:First layer\nM82\nG1 X0 Y0 E0.2\nG1 X4 Y10 E0.3\n",
        )
        .unwrap();
        let failed = run(&gcode, None, None, Some(&stl));
        assert_eq!(EXIT_MAP.code_for(&failed.verdict), 3);
        assert!(failed.lines.iter().any(|line| line.contains("under 50%")));
        let _ = fs::remove_dir_all(root);
    }
}
