use regex::Regex;
use scad_core::{ExitMap, Outcome, Verdict, markers};
use scad_geom2d::Ring;
use scad_mesh::Mesh;
use std::{fs, path::Path, sync::LazyLock};

fn general_six(value: f64) -> String {
    let mut formatted = format!("{value:.6}");
    while formatted.contains('.') && formatted.ends_with('0') {
        formatted.pop();
    }
    if formatted.ends_with('.') {
        formatted.pop();
    }
    formatted
}

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("none", 0)],
};

static DECLARATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^\s*//\s*EXPECTED_HOLE\s*:\s*\[\s*([0-9.eE+\-]+)\s*,\s*([0-9.eE+\-]+)\s*,\s*([0-9.eE+\-]+)\s*,\s*["']?([XYZxyz])["']?\s*,\s*([0-9.eE+\-]+)\s*\]"#)
        .unwrap_or_else(|error| panic!("invalid EXPECTED_HOLE pattern: {error}"))
});

struct Hole {
    xyz: [f64; 3],
    axis: usize,
    diameter: f64,
    line: usize,
}

impl Hole {
    fn parse(capture: regex::Captures<'_>, line: usize) -> Option<Self> {
        let (_, [x, y, z, axis, d]) = capture.extract();
        let axis = match axis {
            "X" | "x" => 0,
            "Y" | "y" => 1,
            _ => 2,
        };
        Some(Self {
            xyz: [x.parse().ok()?, y.parse().ok()?, z.parse().ok()?],
            axis,
            diameter: d.parse().ok()?,
            line,
        })
    }

    fn label(&self, scad: &Path) -> String {
        let xyz = self.xyz.map(general_six).join(", ");
        let basename = scad
            .file_name()
            .and_then(|part| part.to_str())
            .unwrap_or_default();
        let axis = ['X', 'Y', 'Z'][self.axis];
        format!(
            "Ø{} on {axis} at ({xyz}) [{basename}:{}]",
            general_six(self.diameter),
            self.line
        )
    }
}

pub(crate) fn containing_contour(
    loops: &[Ring],
    probe: [f64; 2],
) -> Result<(&Ring, usize), &'static str> {
    let polygon = loops
        .iter()
        .filter(|ring| ring.contains(probe))
        .min_by(|a, b| a.area().total_cmp(&b.area()))
        .ok_or("no closed contour encloses that point -- check the coordinates and that the axis is right")?;
    let representative = polygon
        .interior_point()
        .ok_or("the section produced no closed contours")?;
    let depth = loops
        .iter()
        .filter(|ring| ring.area() > polygon.area() && ring.contains(representative))
        .count();
    Ok((polygon, depth))
}

fn measure(mesh: &Mesh, hole: &Hole) -> Result<[f64; 3], &'static str> {
    let mut normal = [0.0; 3];
    normal[hole.axis] = 1.0;
    let axis = match hole.axis {
        0 => [1, 2],
        1 => [0, 2],
        _ => [0, 1],
    };
    let section = mesh
        .section(hole.xyz, normal)
        .ok_or("the cutting plane does not intersect the mesh")?;
    let loops: Vec<_> = section
        .closed
        .into_iter()
        .filter_map(|points| {
            Ring::new(
                points
                    .into_iter()
                    .map(|point| [point[axis[0]], point[axis[1]]])
                    .collect(),
            )
        })
        .collect();
    if loops.is_empty() {
        return Err("the section produced no closed contours");
    }
    let probe = [hole.xyz[axis[0]], hole.xyz[axis[1]]];
    let (polygon, depth) = containing_contour(&loops, probe)?;
    if depth % 2 == 0 {
        return Err(
            "the contour around that point is material (a pin or boss outline), not a cavity -- no hole there",
        );
    }
    let center = polygon.centroid();
    let offset = (center[0] - probe[0]).hypot(center[1] - probe[1]);
    Ok([
        2.0 * polygon.edge_distance(center),
        2.0 * polygon.farthest_vertex_distance(center),
        offset,
    ])
}

fn usage(message: String) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), Vec::new()).with_stderr(vec![message])
}

pub fn run(stl: &Path, scad: &Path, tolerance: f64) -> Outcome {
    run_impl(stl, scad, tolerance, None)
}

/// Evaluate declared holes using a mesh already loaded by the caller.
pub(crate) fn run_with_mesh(stl: &Path, scad: &Path, tolerance: f64, mesh: &Mesh) -> Outcome {
    run_impl(stl, scad, tolerance, Some(mesh))
}

fn run_impl(stl: &Path, scad: &Path, tolerance: f64, supplied_mesh: Option<&Mesh>) -> Outcome {
    for path in [stl, scad] {
        if !path.is_file() {
            return usage(format!("ERROR: file not found: {}", path.display()));
        }
    }
    let malformed = match markers::unparsed(scad, "EXPECTED_HOLE", &DECLARATION) {
        Ok(lines) => lines,
        Err(error) => {
            return usage(format!(
                "ERROR: cannot read SCAD file {}: {error}",
                scad.display()
            ));
        }
    };
    if !malformed.is_empty() {
        return Outcome::new(Verdict::Fail, malformed.into_iter().map(|line| format!(
            "FAIL: cannot read declaration `{line}` in {} -- write it as the documented form (numbers, not placeholders); an unreadable declaration is not a measured one -- Hint: write the EXPECTED_HOLE declaration with literal numbers",
            scad.display()
        )).collect());
    }
    let source = match fs::read_to_string(scad) {
        Ok(source) => source.replace("\r\n", "\n").replace('\r', "\n"),
        Err(error) => {
            return usage(format!(
                "ERROR: cannot read SCAD file {}: {error}",
                scad.display()
            ));
        }
    };
    let mut holes = Vec::new();
    for (index, line) in source.lines().enumerate() {
        if let Some(capture) = DECLARATION.captures(line) {
            let Some(hole) = Hole::parse(capture, index + 1) else {
                return Outcome::new(Verdict::Fail, Vec::new()).with_stderr(vec![format!(
                    "ERROR: invalid hole coordinate in {}:{}",
                    scad.display(),
                    index + 1
                )]);
            };
            holes.push(hole);
        }
    }
    if holes.is_empty() {
        return Outcome::new(
            Verdict::NotApplicable("none".into()),
            vec![format!(
                "WARNING: no '// EXPECTED_HOLE: [x, y, z, \"Z\", d]' line in {}; skipping.",
                scad.display()
            )],
        );
    }
    let loaded_mesh;
    let mesh = if let Some(mesh) = supplied_mesh {
        mesh
    } else {
        loaded_mesh = match scad_mesh::load(stl) {
            Ok(mesh) if !mesh.faces.is_empty() => mesh,
            Ok(_) => return usage(format!("ERROR: STL is empty or invalid: {}", stl.display())),
            Err(error) => return usage(format!("ERROR: cannot load mesh {}: {error}", stl.display())),
        };
        &loaded_mesh
    };
    let mut stdout = Vec::new();
    let mut failures = Vec::new();
    let mut unmeasured = Vec::new();
    for hole in &holes {
        let label = hole.label(scad);
        let [flats, corners, offset] = match measure(mesh, hole) {
            Ok(values) => values,
            Err(reason) => {
                unmeasured.push(format!("  - {label}: {reason}"));
                continue;
            }
        };
        let expected = hole.diameter;
        let difference = flats - expected;
        let roundness_limit = flats / 30.0_f64.to_radians().cos() + tolerance;
        if corners > roundness_limit {
            failures.push(format!(
                "  - {label}: not round: across corners {corners:.3} mm vs across flats {flats:.3} mm (ratio {:.2} > 1.155, a hexagon) -- a slot or oval, a pin or bearing is free along it -- Hint: make the hole round in the part's .scad, or declare the slot some other way",
                corners / flats
            ));
            continue;
        }
        if difference.abs() > tolerance || offset > tolerance {
            let off_note = if offset > tolerance {
                format!("; axis offset {offset:.3} mm > tol {tolerance:.3} mm")
            } else {
                String::new()
            };
            let hint = if difference.abs() > tolerance
                && difference < 0.0
                && corners != 0.0
                && corners > expected - tolerance
            {
                format!(
                    "  -> Hint: across corners is {corners:.3} mm, so this is inscribed-polygon undersizing, not a wrong parameter. Use true_hole_d() or set $fa/$fs finer."
                )
            } else {
                " -- Hint: fix the hole diameter/position in the part's .scad, or correct the EXPECTED_HOLE declaration".to_owned()
            };
            failures.push(format!("  - {label}: across-flats {flats:.3} mm, expected {expected:.3} mm (off by {difference:+.3} mm, tol {tolerance:.3} mm){off_note}{hint}"));
        } else {
            stdout.push(format!(
                "  OK: {label} -- across-flats {flats:.3} mm (across corners {corners:.3} mm)"
            ));
        }
    }
    if !unmeasured.is_empty() {
        stdout.push("ERROR: declared holes that could not be measured:".into());
        stdout.extend(unmeasured);
        return Outcome::new(Verdict::Usage("unmeasured hole".into()), stdout);
    }
    if !failures.is_empty() {
        let name = stl
            .file_name()
            .and_then(|part| part.to_str())
            .unwrap_or_default();
        stdout.push(format!("FAIL: {name} hole geometry:"));
        stdout.extend(failures);
        return Outcome::new(Verdict::Fail, stdout);
    }
    stdout.push(format!(
        "OK: {} declared hole(s) within {tolerance:?} mm across-flats.",
        holes.len()
    ));
    Outcome::new(Verdict::Pass, stdout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn features_missing_stl_returns_usage() {
        let result = run(
            Path::new("/tmp/scad-features-missing.stl"),
            Path::new("/tmp/scad-features-missing.scad"),
            0.05,
        );
        assert!(matches!(result.verdict, Verdict::Usage(_)));
    }
}
