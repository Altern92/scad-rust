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

static EXPECTED_BODIES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*//\s*EXPECTED_BODIES\s*:\s*([0-9]+)")
        .unwrap_or_else(|error| panic!("invalid body count expression: {error}"))
});
static EXPECTED_CAVITIES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*//\s*EXPECTED_CAVITIES:\s*([0-9]+)")
        .unwrap_or_else(|error| panic!("invalid cavity count expression: {error}"))
});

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

fn void_sizes(voids: Vec<Metrics>) -> String {
    let mut rounded: Vec<_> = voids
        .into_iter()
        .filter_map(|metrics| metrics.bounds)
        .map(|bounds| {
            size(bounds).map(|value| format!("{value:.3}").parse::<f64>().unwrap_or(value))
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
    format!("[{}]", tuples.join(", "))
}

fn usage(message: String) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), Vec::new()).with_stderr(vec![message])
}

fn body(actual: usize) -> &'static str {
    if actual == 1 { "body" } else { "bodies" }
}

fn evaluate(mesh: &Mesh, name: &str, expected: &str, expected_voids: &str) -> Outcome {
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
        lines.push(format!("  -> Hint: if this is intentional, declare it: // EXPECTED_BODIES: {actual}. If not, something doesn't physically touch what it should -- check the geometry that changed most recently."));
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
        let sizes = void_sizes(voids);
        if count.to_string() != expected_voids {
            lines.push(format!("FAIL: {name} has {count} enclosed internal cavity/cavities (size(s) {sizes}), declared {expected_voids}. Intended (magnet or nut pocket, air gap)? Hint: declare // EXPECTED_CAVITIES: {count}. If not, a hole does not reach the surface or two shells were left apart."));
            return Outcome::new(Verdict::Fail, lines);
        }
        lines.push(format!(
            "     note: {count} declared enclosed cavity/cavities (size(s) {sizes})."
        ));
    }
    Outcome::new(Verdict::Pass, lines)
}

pub fn run(stl: &Path, scad: &Path) -> Outcome {
    run_impl(stl, scad, None)
}

/// Evaluate connectivity using a mesh already loaded by the caller.
pub(crate) fn run_with_mesh(stl: &Path, scad: &Path, mesh: &Mesh) -> Outcome {
    run_impl(stl, scad, Some(mesh))
}

fn run_impl(stl: &Path, scad: &Path, supplied_mesh: Option<&Mesh>) -> Outcome {
    for path in [stl, scad] {
        if !path.is_file() {
            return usage(format!("ERROR: file not found: {}", path.display()));
        }
    }
    let text = match fs::read_to_string(scad) {
        Ok(text) => text.replace("\r\n", "\n").replace('\r', "\n"),
        Err(error) => {
            return usage(format!(
                "ERROR: cannot read SCAD file {}: {error}",
                scad.display()
            ));
        }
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
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_input_returns_usage_verdict_and_exit_code() {
        let outcome = run(Path::new("missing.stl"), Path::new("missing.scad"));
        assert!(matches!(outcome.verdict, Verdict::Usage(_)));
        assert_eq!(EXIT_MAP.usage, 4);
        assert_eq!(EXIT_MAP.degraded, None);
        assert!(outcome.stderr_lines[0].contains("file not found"));
    }
}
