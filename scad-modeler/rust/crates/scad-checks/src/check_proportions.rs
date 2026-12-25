use regex::Regex;
use scad_core::{Checked, ExitMap, Outcome, Verdict};
use scad_mesh::{Mesh, Point};
use std::{fs, path::Path, sync::LazyLock};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("input", 1), ("none", 0)],
};

const TERM: &str = r"(x|y|z|w_[xy]@(?:0?\.[0-9]+|1(?:\.0*)?))";
pub(crate) static DECLARATION: LazyLock<Regex> = LazyLock::new(|| {
    crate::static_regex(&format!(
        r"(?m)^[ \t]*//[ \t]*PROPORTION[ \t]*:[ \t]*{TERM}\s*/\s*{TERM}\s*=\s*([0-9.]+)\s*(?:\+-|±)\s*([0-9.]+)"
    ))
});
pub(crate) static ANY: LazyLock<Regex> =
    LazyLock::new(|| crate::static_regex(r"(?m)^[ \t]*//[ \t]*PROPORTION[ \t]*:(.*)$"));

fn apply_section(mesh: &Mesh, term: &str, bounds: [Point; 2]) -> Option<f64> {
    let [low, high] = bounds;
    let extent: Point = std::array::from_fn(|i| high[i] - low[i]);
    match term {
        "x" => return Some(extent[0]),
        "y" => return Some(extent[1]),
        "z" => return Some(extent[2]),
        _ => {}
    }
    let (axis, fractional) = term.split_once('@')?;
    let axis = if axis == "w_x" { 0 } else { 1 };
    let fractional: f64 = fractional.parse().ok()?;
    let z = (low[2] + fractional * extent[2])
        .max(low[2] + 1e-6)
        .min(high[2] - 1e-6);
    let section = mesh.section([0.0, 0.0, z], [0.0, 0.0, 1.0])?;
    let mut values = section
        .closed
        .iter()
        .chain(&section.open)
        .flatten()
        .map(|point| point[axis]);
    let first = values.next()?;
    let (low, high) = values.fold((first, first), |(low, high), value| {
        (low.min(value), high.max(value))
    });
    Some(high - low)
}

fn quoted(value: &str) -> String {
    let delimiter = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut rendered = String::from(delimiter);
    for ch in value.chars() {
        if ch == delimiter || ch == '\\' {
            rendered.push('\\');
            rendered.push(ch);
        } else if ch.is_control() {
            rendered.extend(ch.escape_debug());
        } else {
            rendered.push(ch);
        }
    }
    rendered.push(delimiter);
    rendered
}

fn input_error(error: impl std::fmt::Display) -> Outcome {
    Outcome::new(Verdict::Inconclusive("input".into()), Vec::new())
        .with_stderr(vec![format!("ERROR: {error}")])
}

pub fn run(scad: &Path, stl: &Path) -> Outcome {
    for path in [scad, stl] {
        if !path.is_file() {
            let message = format!("ERROR: file not found: {}", path.display());
            return Outcome::new(Verdict::Usage(message.clone()), Vec::new())
                .with_stderr(vec![message]);
        }
    }
    let data = match fs::read(scad) {
        Ok(data) => data,
        Err(error) => return input_error(error),
    };
    let text = String::from_utf8_lossy(&data)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let declarations: Vec<_> = DECLARATION
        .captures_iter(&text)
        .map(|capture| capture.extract::<4>().1)
        .collect();
    let all: Vec<_> = ANY
        .captures_iter(&text)
        .map(|capture| capture.extract::<1>().1[0])
        .collect();
    if declarations.len() != all.len() {
        let broken: Vec<_> = all
            .into_iter()
            .filter(|line| !DECLARATION.is_match(&format!("// PROPORTION:{line}")))
            .map(|line| quoted(line.trim()))
            .collect();
        return Outcome::new(
            Verdict::Fail,
            vec![format!(
                "FAIL: proportions, unreadable line(s): [{}] -- form: `// PROPORTION: z/x = 2.6 +- 0.05` -- Hint: rewrite the line in that form",
                broken.join(", ")
            )],
        );
    }
    if declarations.is_empty() {
        return Outcome::new(
            Verdict::NotApplicable("none".into()),
            vec![format!(
                "SKIP: proportions, {} declares no // PROPORTION:",
                scad.display()
            )],
        );
    }
    let mesh = match scad_mesh::load(stl) {
        Ok(mesh) => mesh,
        Err(error) => return input_error(error),
    };
    let bounds = match mesh.metrics().bounds {
        Some(bounds) => bounds,
        None => return input_error("STL has no referenced vertices"),
    };
    let mut failures = Vec::new();
    let mut successes = Vec::new();
    let mut judged = 0usize;
    for [numerator, denominator, value, tolerance] in declarations {
        let label = format!("{numerator}/{denominator} = {value} +- {tolerance}");
        let measured =
            apply_section(&mesh, numerator, bounds).zip(apply_section(&mesh, denominator, bounds));
        let Some((numerator, denominator)) =
            measured.filter(|(_, denominator)| *denominator != 0.0)
        else {
            failures.push(format!(
                "FAIL: proportions, {}: {label}: slice hits no material -- Hint: use axes (x/y/z) that cross the part, or fix the part so material is there",
                scad.display()
            ));
            continue;
        };
        let (Ok(value), Ok(tolerance)) = (value.parse::<f64>(), tolerance.parse::<f64>()) else {
            return input_error("invalid numeric value in ratio declaration");
        };
        // 400 digits parse as infinity, and an infinite tolerance would pass every ratio.
        if !(value.is_finite() && tolerance.is_finite()) {
            return input_error("a value in the ratio declaration is too large");
        }
        let ratio = numerator / denominator;
        judged += 1;
        let line = format!("{label}: measured {ratio:.3}");
        if (ratio - value).abs() <= tolerance {
            successes.push(line);
        } else {
            failures.push(format!("FAIL: proportions, {}: {line} -- Hint: change the part's dimensions, or correct the declared ratio", scad.display()));
        }
    }
    if failures.is_empty() {
        Outcome::new(
            Checked::new(judged).map_or(Verdict::Done, Verdict::Passed),
            vec![format!(
                "PASS: proportions, {}: {}",
                scad.display(),
                successes.join("; ")
            )],
        )
    } else {
        Outcome::new(Verdict::Fail, failures)
    }
}

#[cfg(test)]
mod tests {
    use super::{EXIT_MAP, run};
    use std::path::Path;

    #[test]
    fn missing_source_is_usage_error() {
        let scad = Path::new("unavailable/proportions.scad");
        let output = run(scad, Path::new("model.stl"));
        assert_eq!(EXIT_MAP.code_for(&output.verdict), 4);
        assert_eq!(
            output.stderr_lines,
            ["ERROR: file not found: unavailable/proportions.scad"]
        );
    }

    #[test]
    fn real_check_counts_each_ratio_comparison() {
        let dir = std::env::temp_dir().join(format!("proportions-count-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (scad, mesh) = (dir.join("box.scad"), dir.join("box.stl"));
        let at = |i: usize| [i & 1, (i >> 1) & 1, i >> 2].map(|bit| bit as f64 * 10.0);
        let mut stl = String::from("solid box\n");
        for quad in [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ] {
            for corners in [[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]] {
                stl.push_str("facet normal 0 0 0\nouter loop\n");
                for [x, y, z] in corners.map(at) {
                    stl.push_str(&format!("vertex {x} {} {z}\n", y * 2.0));
                }
                stl.push_str("endloop\nendfacet\n");
            }
        }
        stl.push_str("endsolid box\n");
        std::fs::write(&mesh, stl).unwrap();
        std::fs::write(
            &scad,
            "// PROPORTION: x/y = 0.5 +- 0.01\n// PROPORTION: z/x = 1 +- 0.01\n",
        )
        .unwrap();
        let out = run(&scad, &mesh);
        assert_eq!(
            out.verdict,
            scad_core::Verdict::Passed(scad_core::Checked::new(2).unwrap())
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_tolerance_that_overflows_to_infinity_is_an_input_error_not_a_pass() {
        // A box 10 x 20 x 10 mm: x/y = 0.5.
        let at = |i: usize| [i & 1, (i >> 1) & 1, i >> 2].map(|bit| bit as f64 * 10.0);
        let mut stl = String::from("solid box\n");
        for quad in [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ] {
            for corners in [[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]] {
                stl.push_str("facet normal 0 0 0\nouter loop\n");
                for [x, y, z] in corners.map(at) {
                    stl.push_str(&format!("vertex {x} {} {z}\n", y * 2.0));
                }
                stl.push_str("endloop\nendfacet\n");
            }
        }
        stl.push_str("endsolid box\n");
        let dir = std::env::temp_dir().join(format!("proportions-overflow-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (scad, mesh) = (dir.join("box.scad"), dir.join("box.stl"));
        std::fs::write(&mesh, stl).unwrap();
        for (tolerance, exit) in [("0.01".to_owned(), 0), ("9".repeat(400), 1)] {
            std::fs::write(&scad, format!("// PROPORTION: x/y = 0.5 +- {tolerance}\n")).unwrap();
            let output = run(&scad, &mesh);
            assert_eq!(EXIT_MAP.code_for(&output.verdict), exit, "{output:?}");
        }
        std::fs::write(
            &scad,
            format!("// PROPORTION: x/y = 9 +- {}\n", "9".repeat(400)),
        )
        .unwrap();
        assert_eq!(EXIT_MAP.code_for(&run(&scad, &mesh).verdict), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
