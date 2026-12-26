use regex::Regex;
use scad_core::{ExitMap, Outcome, Verdict};
use scad_mesh::{Mesh, Metrics};
use std::{fs, path::Path, sync::LazyLock};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[],
};

const MAX_BODIES_SHOWN: usize = 20;
const THIN_EDGE: f64 = 0.001;
const SLIVER_CAVITY_EXTENT: f64 = 0.01;

pub(crate) static EXPECTED_BODIES: LazyLock<Regex> =
    LazyLock::new(|| crate::static_regex(r"^\s*//\s*EXPECTED_BODIES\s*:\s*([0-9]+)"));
pub(crate) static EXPECTED_CAVITIES: LazyLock<Regex> =
    LazyLock::new(|| crate::static_regex(r"^\s*//\s*EXPECTED_CAVITIES:\s*([0-9]+)"));

fn declared<'a>(source: &'a str, pattern: &Regex, default: &'a str) -> &'a str {
    let value = source
        .lines()
        .find_map(|line| pattern.captures(line)?.get(1).map(|m| m.as_str()));
    let Some(value) = value else { return default };
    let value = value.trim_start_matches('0');
    if value.is_empty() { "0" } else { value }
}

fn py_float(value: f64) -> String {
    let rendered = format!("{value:?}");
    if let Some((digits, exponent)) = rendered.split_once('e')
        && let Ok(exponent) = exponent.parse::<i32>()
    {
        return format!("{digits}e{exponent:+03}");
    }
    rendered
}

fn vector(values: [f64; 3]) -> String {
    values.map(py_float).join(", ")
}

fn size(bounds: [[f64; 3]; 2]) -> [f64; 3] {
    std::array::from_fn(|axis| bounds[1][axis] - bounds[0][axis])
}

fn void_summary(voids: &[Metrics]) -> (String, usize) {
    let mut slivers = 0;
    let mut rounded: Vec<_> = voids
        .iter()
        .filter_map(|metrics| metrics.bounds)
        .filter_map(|bounds| {
            let extents = size(bounds);
            if extents.into_iter().fold(0.0, f64::max) < SLIVER_CAVITY_EXTENT {
                slivers += 1;
                None
            } else {
                Some(extents.map(|value| format!("{value:.3}").parse::<f64>().unwrap_or(value)))
            }
        })
        .collect();
    rounded.sort_by(|a, b| {
        a.iter()
            .zip(b)
            .map(|(left, right)| left.total_cmp(right))
            .find(|ordering| !ordering.is_eq())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    rounded.dedup();
    let tuples: Vec<_> = rounded
        .into_iter()
        .map(|value| format!("({})", vector(value)))
        .collect();
    (format!("[{}]", tuples.join(", ")), slivers)
}

fn cavity_sizes(voids: &[Metrics]) -> String {
    let (sizes, slivers) = void_summary(voids);
    let summary = format!("{slivers} sliver cavity/cavities < 0.01 mm");
    match (slivers, sizes.as_str()) {
        (0, _) => sizes,
        (_, "[]") => summary,
        _ => format!("{sizes}; {summary}"),
    }
}

fn usage(message: String) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), Vec::new()).with_stderr(vec![message])
}

fn body(actual: usize) -> &'static str {
    if actual == 1 { "body" } else { "bodies" }
}

fn evaluate(
    mesh: &Mesh,
    name: &str,
    expected: &str,
    expected_voids: &str,
    source_available: bool,
) -> Outcome {
    let mut material = Vec::new();
    let mut voids = Vec::new();
    let mut degenerate = 0;
    for part in mesh.split() {
        let measurements = part.metrics();
        if measurements.volume > 0.0 {
            material.push((measurements, part.topology().is_volume));
        } else if measurements.volume < 0.0 {
            voids.push(measurements);
        } else {
            degenerate += 1;
        }
    }
    let actual = material.len();
    if actual.to_string() != expected {
        let mut lines = vec![format!(
            "FAIL: {name} has {actual} disconnected {}, expected {expected}:",
            body(actual)
        )];
        for (index, (metrics, valid_volume)) in material.iter().take(MAX_BODIES_SHOWN).enumerate() {
            if let Some(bounds) = metrics.bounds {
                let [min, max] = bounds.map(vector);
                let volume = if *valid_volume {
                    py_float(metrics.volume)
                } else {
                    "n/a".into()
                };
                lines.push(format!(
                    "  - body {index}: bounds [[{min}], [{max}]], size [{}], volume {volume}",
                    vector(size(bounds))
                ));
            }
        }
        if actual > MAX_BODIES_SHOWN {
            lines.push(format!(
                "  - ... and {} more material components",
                actual - MAX_BODIES_SHOWN
            ));
        }
        if degenerate > 0 {
            lines.push(format!("  - NOTE: {degenerate} further component(s) are degenerate (zero or undefined volume) -- usually an unbounded pattern or a failed boolean, not separate printable pieces; prefer fixing the geometry over declaring EXPECTED_BODIES)"));
        }
        if source_available {
            lines.push(format!("  -> Hint: if this is intentional, declare it: // EXPECTED_BODIES: {actual}. If not, something doesn't physically touch what it should -- check the geometry that changed most recently."));
        } else {
            lines.push("  -> Hint: this mesh has no source file in which to declare expected bodies; if the pieces should touch, fix the mesh where they meet.".into());
        }
        return Outcome::new(Verdict::Fail, lines);
    }

    let mut lines = vec![format!(
        "OK: {name} is {actual} connected {} (expected {expected}).",
        body(actual)
    )];
    let thin_edges: Vec<_> = mesh
        .unique_edge_lengths()
        .into_iter()
        .filter(|length| *length < THIN_EDGE)
        .collect();
    if let Some(shortest) = thin_edges.iter().copied().min_by(f64::total_cmp) {
        lines.push(format!("     note: DEGENERATE GEOMETRY -- shortest edge {shortest:.6} mm, {} edge(s) below {THIN_EDGE} mm. Measurements that cast rays (printability wall/overhang) read nonsense across such a sliver, and a slicer may too. Usually a boolean that produced a zero-area face; find it before trusting any thin-wall number.", thin_edges.len()));
    }
    if !voids.is_empty() || expected_voids != "0" {
        let count = voids.len();
        let sizes = cavity_sizes(&voids);
        if count.to_string() != expected_voids {
            let hint = if source_available {
                format!("Hint: declare // EXPECTED_CAVITIES: {count}.")
            } else {
                "Hint: this mesh has no source file in which to declare expected cavities.".into()
            };
            lines.push(format!("FAIL: {name} has {count} enclosed internal cavity/cavities (size(s) {sizes}), declared {expected_voids}. Intended (magnet or nut pocket, air gap)? {hint} If not, a hole does not reach the surface or two shells were left apart."));
            return Outcome::new(Verdict::Fail, lines);
        }
        lines.push(format!(
            "     note: {count} declared enclosed cavity/cavities (size(s) {sizes})."
        ));
    }
    let judged = 1 + usize::from(expected_voids != "0" || !voids.is_empty());
    Outcome::new(judged_pass(judged), lines)
}

pub fn run(stl: &Path, scad: Option<&Path>) -> Outcome {
    run_impl(stl, scad, None)
}

/// Evaluate connectivity using a mesh already loaded by the caller.
pub(crate) fn run_with_mesh(stl: &Path, scad: &Path, mesh: &Mesh) -> Outcome {
    run_impl(stl, Some(scad), Some(mesh))
}

fn run_impl(stl: &Path, scad: Option<&Path>, supplied_mesh: Option<&Mesh>) -> Outcome {
    if !stl.is_file() {
        return usage(format!("ERROR: file not found: {}", stl.display()));
    }
    let text = match scad {
        Some(scad) => {
            if !scad.is_file() {
                return usage(format!("ERROR: file not found: {}", scad.display()));
            }
            match fs::read_to_string(scad) {
                Ok(text) => text.replace("\r\n", "\n").replace('\r', "\n"),
                Err(error) => {
                    return usage(format!(
                        "ERROR: cannot read SCAD file {}: {error}",
                        scad.display()
                    ));
                }
            }
        }
        None => String::new(),
    };
    let expected = declared(&text, &EXPECTED_BODIES, "1");
    let loaded_mesh;
    let mesh = if let Some(mesh) = supplied_mesh {
        mesh
    } else {
        loaded_mesh = match scad_mesh::load(stl) {
            Ok(mesh) if !mesh.faces.is_empty() => mesh,
            Ok(_) => return usage(format!("ERROR: STL is empty or invalid: {}", stl.display())),
            Err(error) => {
                return usage(format!(
                    "ERROR: cannot load mesh {}: {error}",
                    stl.display()
                ));
            }
        };
        &loaded_mesh
    };
    let basename = stl
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    evaluate(
        mesh,
        basename,
        expected,
        declared(&text, &EXPECTED_CAVITIES, "0"),
        scad.is_some(),
    )
}

fn judged_pass(count: usize) -> Verdict {
    scad_core::Checked::new(count).map_or(Verdict::Done, Verdict::Pass)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit_cube() -> Mesh {
        Mesh {
            vertices: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 1.0],
                [1.0, 1.0, 1.0],
                [0.0, 1.0, 1.0],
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
        }
    }

    fn cube_with_enclosed_void() -> Mesh {
        let outer = unit_cube();
        let mut vertices = outer.vertices.clone();
        vertices.extend(outer.vertices.iter().map(|point| {
            [
                0.25 + point[0] * 0.5,
                0.25 + point[1] * 0.5,
                0.25 + point[2] * 0.5,
            ]
        }));
        let mut faces = outer.faces.clone();
        faces.extend(
            outer
                .faces
                .iter()
                .map(|face| [face[0] + 8, face[2] + 8, face[1] + 8]),
        );
        Mesh { vertices, faces }
    }

    #[test]
    fn solid_mesh_pass_counts_only_the_judged_body_check() {
        let outcome = evaluate(&unit_cube(), "cube.stl", "1", "0", true);
        assert_eq!(
            outcome.verdict,
            Verdict::Pass(scad_core::Checked::new(1).unwrap())
        );
        assert!(outcome.lines[0].starts_with("OK:"));
    }

    #[test]
    fn matching_enclosed_void_counts_the_cavity_judgment() {
        let outcome = evaluate(&cube_with_enclosed_void(), "hollow.stl", "1", "1", true);
        assert_eq!(
            outcome.verdict,
            Verdict::Pass(scad_core::Checked::new(2).unwrap())
        );
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.contains("declared enclosed cavity"))
        );
    }

    #[test]
    fn sliver_cavities_are_summarized_by_count() {
        let metrics = |bounds| Metrics {
            bounds: Some(bounds),
            area: 0.0,
            volume: 0.0,
            center_mass: None,
        };
        let voids = [
            metrics([[0.0, 0.0, 0.0], [0.009, 0.004, 0.002]]),
            metrics([[0.0, 0.0, 0.0], [1.0, 0.5, 0.25]]),
        ];
        let rendered = cavity_sizes(&voids);
        assert_eq!(
            rendered,
            "[(1.0, 0.5, 0.25)]; 1 sliver cavity/cavities < 0.01 mm"
        );
        assert!(!rendered.contains("0.009"));
        assert_eq!(
            cavity_sizes(&voids[..1]),
            "1 sliver cavity/cavities < 0.01 mm"
        );
    }

    #[test]
    fn missing_input_returns_usage_verdict_and_exit_code() {
        let outcome = run(Path::new("missing.stl"), Some(Path::new("missing.scad")));
        assert!(matches!(outcome.verdict, Verdict::Usage(_)));
        assert_eq!(EXIT_MAP.usage, 4);
        assert_eq!(EXIT_MAP.degraded, None);
        assert!(outcome.stderr_lines[0].contains("file not found"));
    }
}
