use crate::scad_render::{RenderError, Scratch, general_six};
use regex::Regex;
use scad_core::{ExitMap, Outcome, Verdict};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 4,
    degraded: None,
    usage: 2,
    extra: &[],
};

pub(crate) static IDENTIFIER: LazyLock<Regex> =
    LazyLock::new(|| crate::static_regex(r"^\s*([A-Za-z_$][\w$]*)\s*\("));

type Matrix = [[f64; 4]; 4];
const IDENTITY: Matrix = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

struct Node<'a> {
    name: &'a str,
    args: BTreeMap<&'a str, Value>,
    children: Vec<Node<'a>>,
}

fn parse_arguments(source: &str) -> BTreeMap<&str, Value> {
    let mut depth = 0;
    let mut arguments = BTreeMap::new();
    for argument in source.split(|ch| match ch {
        '(' | '[' | '{' => {
            depth += 1;
            false
        }
        ')' | ']' | '}' => {
            depth -= 1;
            false
        }
        ',' => depth == 0,
        _ => false,
    }) {
        let argument = argument.trim();
        if argument.is_empty() {
            continue;
        }
        let (key, value) = argument.split_once('=').unwrap_or((argument, ""));
        let value = value.trim().replace("true", "1").replace("false", "0");
        arguments.insert(
            key.trim(),
            serde_json::from_str(&value).unwrap_or(Value::String(value)),
        );
    }
    arguments
}

fn closing_parenthesis(source: &str, open: usize) -> Result<usize, String> {
    let mut depth = 0;
    for (offset, ch) in source.as_bytes().iter().copied().enumerate().skip(open) {
        match ch {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Ok(offset);
                }
            }
            _ => {}
        }
    }
    Err(format!("unbalanced ( at {open}"))
}

fn parse<'a>(source: &'a str, cursor: &mut usize, depth: usize) -> Result<Vec<Node<'a>>, String> {
    if depth > 512 {
        return Err("CSG nesting exceeds 512 levels".into());
    }
    let mut nodes = Vec::new();
    loop {
        let text = source[*cursor..].trim_start_matches([' ', '\t', '\r', '\n', ';']);
        *cursor = source.len() - text.len();
        if text.is_empty() || text.starts_with('}') {
            return Ok(nodes);
        }
        let Some(parts) = IDENTIFIER.captures(text) else {
            let prefix: String = text.chars().take(40).collect();
            return Err(format!("unexpected CSG text at {cursor}: {prefix:?}"));
        };
        let name = parts.get(1).map_or("", |part| part.as_str());
        let open = *cursor + parts.get(0).map_or(0, |part| part.end() - 1);
        let close = closing_parenthesis(source, open)?;
        let raw = &source[open + 1..close];
        let args = if name == "multmatrix" && raw.trim_start().starts_with('[') {
            let matrix: Value = serde_json::from_str(raw).map_err(|error| error.to_string())?;
            BTreeMap::from([("m", matrix)])
        } else {
            parse_arguments(raw)
        };
        let tail = source[close + 1..].trim_start_matches([' ', '\t', '\r', '\n']);
        *cursor = source.len() - tail.len();
        let children = if tail.starts_with('{') {
            *cursor += 1;
            let children = parse(source, cursor, depth + 1)?;
            if *cursor < source.len() {
                *cursor += 1;
            }
            children
        } else {
            Vec::new()
        };
        nodes.push(Node {
            name,
            args,
            children,
        });
    }
}

fn transform(matrix: &Value) -> Result<Matrix, String> {
    let mut result = [[0.0; 4]; 4];
    for (row, values) in result.iter_mut().enumerate() {
        for (column, value) in values.iter_mut().enumerate() {
            *value = scad_core::num::finite(&matrix[row][column], "multmatrix value in CSG")?;
        }
    }
    Ok(result)
}

fn multiply(left: Matrix, right: Matrix) -> Matrix {
    std::array::from_fn(|row| {
        std::array::from_fn(|column| (0..4).map(|i| left[row][i] * right[i][column]).sum())
    })
}

fn apply_z(matrix: Matrix, z: f64) -> [f64; 3] {
    std::array::from_fn(|row| matrix[row][2] * z + matrix[row][3])
}

fn numeric(args: &BTreeMap<&str, Value>, name: &str) -> Result<f64, String> {
    let Some(value) = args.get(name) else {
        return Ok(1.0);
    };
    scad_core::num::finite(value, name)
        .ok()
        .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
        .ok_or_else(|| format!("invalid cylinder value for {name}: {value}"))
}

struct Segment {
    start: [f64; 3],
    end: [f64; 3],
    diameter: f64,
}

fn walk(
    nodes: &[Node<'_>],
    matrix: Matrix,
    cut: bool,
    found: &mut Vec<Segment>,
) -> Result<(), String> {
    for node in nodes {
        match node.name {
            "multmatrix" => {
                let composed = match node.args.get("m").or_else(|| node.args.get("")) {
                    Some(values) => multiply(matrix, transform(values)?),
                    None => matrix,
                };
                walk(&node.children, composed, cut, found)?;
            }
            "difference" => {
                for (index, child) in node.children.iter().enumerate() {
                    walk(
                        std::slice::from_ref(child),
                        matrix,
                        cut ^ (index > 0),
                        found,
                    )?;
                }
            }
            "cylinder" if cut => {
                let height = numeric(&node.args, "h")?;
                let radius = numeric(&node.args, "r1")?;
                if (radius - numeric(&node.args, "r2")?).abs() > 1e-9 {
                    continue;
                }
                let centered = node
                    .args
                    .get("center")
                    .and_then(|v| scad_core::num::finite(v, "center").ok())
                    == Some(1.0);
                let origin = if centered { -height / 2.0 } else { 0.0 };
                let inset = 0.05_f64.min(height / 4.0);
                found.push(Segment {
                    start: apply_z(matrix, origin + inset),
                    end: apply_z(matrix, origin + height - inset),
                    diameter: 2.0 * radius,
                });
            }
            "cylinder" => {}
            _ => walk(&node.children, matrix, cut, found)?,
        }
    }
    Ok(())
}

fn round_six(value: f64) -> f64 {
    format!("{value:.6}").parse().unwrap_or(value)
}

fn candidates_from_csg(source: &str, part: &str) -> Result<Vec<Value>, String> {
    let tree = parse(source, &mut 0, 0)?;
    let mut found = Vec::new();
    walk(&tree, IDENTITY, false, &mut found)?;
    Ok(found
        .into_iter()
        .enumerate()
        .map(|(index, segment)| {
            json!({
                "name": format!("{part}_bore{}_d{}", index + 1, general_six(segment.diameter)),
                "part": part,
                "start": segment.start.map(round_six),
                "end": segment.end.map(round_six),
                "diameter": round_six(segment.diameter),
                "step_mm": 0.25
            })
        })
        .collect())
}

fn export_csg(scad: &Path) -> Result<String, String> {
    let scratch = Scratch::new().map_err(|error| error.to_string())?;
    let csg = scratch.join("part.csg");
    scratch
        .render(scad, &csg, None, Duration::from_secs(300))
        .map_err(|error| match error {
            RenderError::Io(error) => error.to_string(),
            RenderError::TimedOut => {
                format!("OpenSCAD timed out exporting CSG for {}", scad.display())
            }
            RenderError::Failed(stderr) => format!(
                "openscad could not export CSG for {}: {stderr}",
                scad.display()
            ),
        })?;
    fs::read_to_string(csg).map_err(|error| error.to_string())
}

fn bore_error(message: String) -> Outcome {
    Outcome::new(Verdict::Fail, Vec::new()).with_stderr(vec![format!("ERROR: {message}")])
}

pub fn run(paths: &[PathBuf], part: Option<&str>) -> Outcome {
    let part = part.filter(|part| !part.is_empty());
    if part.is_some() && paths.len() > 1 {
        return bore_error("--part works with a single --scad".into());
    }
    let mut output = Vec::new();
    for path in paths {
        if !path.is_file() {
            return bore_error(format!("file not found: {}", path.display()));
        }
        let name = part.unwrap_or_else(|| {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("")
        });
        match export_csg(path).and_then(|csg| candidates_from_csg(&csg, name)) {
            Ok(candidates) => output.extend(candidates),
            Err(error) => return bore_error(error),
        }
    }
    let pretty = match serde_json::to_string_pretty(&output) {
        Ok(pretty) => pretty,
        Err(error) => return bore_error(error.to_string()),
    };
    let mut ascii = String::with_capacity(pretty.len());
    for ch in pretty.chars() {
        if ch.is_ascii() {
            ascii.push(ch);
        } else {
            use std::fmt::Write;
            let mut units = [0; 2];
            for unit in ch.encode_utf16(&mut units) {
                let _ = write!(ascii, "\\u{unit:04x}");
            }
        }
    }
    let lines = ascii
        .lines()
        .map(|line| {
            let indentation = line.len() - line.trim_start_matches(' ').len();
            line[indentation / 2..].to_owned()
        })
        .collect();
    Outcome::new(
        if output.is_empty() {
            Verdict::Done
        } else {
            scad_core::Checked::new(output.len()).map_or(Verdict::Done, Verdict::Passed)
        },
        lines,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_counts_the_cylindrical_bores_it_extracts() {
        let openscad = std::env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
        let banner = std::process::Command::new(&openscad)
            .arg("--version")
            .output()
            .ok()
            .is_some_and(|output| {
                String::from_utf8_lossy(&output.stdout).contains("OpenSCAD")
                    || String::from_utf8_lossy(&output.stderr).contains("OpenSCAD")
            });
        if !banner {
            assert_ne!(
                std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref(),
                Ok("1"),
                "OpenSCAD is required"
            );
            eprintln!("SKIP bore_candidates count test: OpenSCAD version banner unavailable");
            return;
        }
        let root = std::env::temp_dir().join(format!(
            "bore-candidates-count-{}",
            scad_core::unique_suffix()
        ));
        assert!(std::fs::create_dir_all(&root).is_ok());
        let scad = root.join("panel.scad");
        assert!(std::fs::write(&scad, "difference() { cube([20,10,10]); translate([5,5,0]) cylinder(h=10,r=2); translate([15,5,0]) cylinder(h=10,r=2); }").is_ok());
        let outcome = run(std::slice::from_ref(&scad), None);
        assert_eq!(
            outcome.verdict,
            scad_core::Checked::new(2).map_or(Verdict::Done, Verdict::Passed)
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn bore_candidates_follow_difference_polarity_and_skip_tapers() -> Result<(), String> {
        let source = "difference() { cube(size = [10, 10, 10]);
            multmatrix([[1,0,0,5],[0,1,0,2],[0,0,1,1],[0,0,0,1]]) {
                cylinder(h=8, r1=2.5, r2=2.5, center=true); }
            cylinder(h=8, r1=2, r2=3);
            difference() { cube(); cylinder(h=6, r1=2, r2=2); }
        }";
        let expected = vec![
            json!({"name":"panel_bore1_d5", "part":"panel", "start":[5.0,2.0,-2.95],
                                   "end":[5.0,2.0,4.95], "diameter":5.0, "step_mm":0.25}),
        ];
        assert_eq!(candidates_from_csg(source, "panel")?, expected);
        Ok(())
    }

    #[test]
    fn bore_candidates_reject_a_missing_input_with_usage_exit() {
        let result = run(&[PathBuf::from("not-found-bore-fixture.scad")], None);
        assert_eq!(EXIT_MAP.code_for(&result.verdict), 4);
        assert_eq!(
            result.stderr_lines,
            ["ERROR: file not found: not-found-bore-fixture.scad"]
        );
    }
}
