#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Audit 08 F-06 production change: when a fit FAILs and its `fit.param` matches no assignment
//! in the project's .scad files (params.scad and the part files), check-fits adds one line saying
//! that the parameter does not exist. Verdict and exit code stay the same; a passing fit, an
//! existing parameter and a malformed name print nothing new.
//!
//! The meshes are built here, so no OpenSCAD is needed: a missing parameter has no value, so no
//! re-render is attempted, and the existing-parameter control declares a gain (no re-render).

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const MISSING: &str = "no_such_gap";

/// check-fits exit codes from scad-modeler/schema/cli-surface.json.
const EXIT_PASS: i32 = 0;
const EXIT_FAIL: i32 = 3;

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        let dir = env::temp_dir().join(format!(
            "scad-fit-missing-param-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(dir.join("parts")).unwrap();
        fs::create_dir_all(dir.join("build/positioned")).unwrap();
        fs::write(
            dir.join("params.scad"),
            "lid_gap = 0.2;\nhole_d = 10 + lid_gap;\n",
        )
        .unwrap();
        fs::write(
            dir.join("parts/hole.scad"),
            "include <../params.scad>\ncylinder(d = hole_d, h = 10);\n",
        )
        .unwrap();
        fs::write(dir.join("parts/peg.scad"), "cylinder(d = 10, h = 10);\n").unwrap();
        // Peg 10 mm in a 10.2 mm hole (128 facets): measured clearance about 0.2 mm.
        write_mesh(
            &dir.join("build/positioned/hole.stl"),
            &prism(5.1, Some(10.0), 128),
        );
        write_mesh(
            &dir.join("build/positioned/peg.stl"),
            &prism(5.0, None, 128),
        );
        Self(dir)
    }

    /// Runs check-fits with this fit body (inside `"fit":{...}`) as the project's joints.json.
    fn check_fits(&self, fit: &str) -> Output {
        fs::write(
            self.0.join("joints.json"),
            format!(
                r#"{{"contacts":[{{"pair":["peg","hole"],"fit":{{"peg":"peg","hole":"hole",{fit},"axis":[0,0,1],"at":[0,0,5]}}}}]}}"#
            ),
        )
        .unwrap();
        Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .args(["check-fits", "--project-dir"])
            .arg(&self.0)
            .current_dir(&self.0)
            .env("SCAD_RECEIPT_KEY", self.0.join("throwaway-receipt.key"))
            .env("SCAD_MODELER_LOG_DIR", self.0.join("log"))
            .env("OPENSCAD", self.0.join("no-openscad-here"))
            .env_remove("BUILD_DIR")
            .env_remove("SCAD_TEST_REQUIRE_TOOLS")
            .output()
            .unwrap()
    }

    fn check_fits_with_json(&self, fit: &str) -> (Output, serde_json::Value) {
        let output_path = self.0.join("result.json");
        fs::write(
            self.0.join("joints.json"),
            format!(
                r#"{{"contacts":[{{"pair":["peg","hole"],"fit":{{"peg":"peg","hole":"hole",{fit},"axis":[0,0,1],"at":[0,0,5]}}}}]}}"#
            ),
        )
        .unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .args(["check-fits", "--project-dir"])
            .arg(&self.0)
            .arg("--result-json")
            .arg(&output_path)
            .current_dir(&self.0)
            .env("SCAD_RECEIPT_KEY", self.0.join("throwaway-receipt.key"))
            .env("SCAD_MODELER_LOG_DIR", self.0.join("log"))
            .env("OPENSCAD", self.0.join("no-openscad-here"))
            .env_remove("BUILD_DIR")
            .env_remove("SCAD_TEST_REQUIRE_TOOLS")
            .output()
            .unwrap();
        let json = fs::read(output_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or(serde_json::Value::Null);
        (output, json)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// n-gon prism walls (z 0..10) around the Z axis: one ring of radius `r`, or a tube when `outer`
/// is given. Vertices lie on the circle, as OpenSCAD places them.
fn prism(r: f64, outer: Option<f64>, n: u32) -> scad_mesh::Mesh {
    let radii: Vec<f64> = outer.into_iter().chain([r]).collect();
    let rings = u32::try_from(radii.len()).unwrap();
    let mut vertices = Vec::new();
    for z in [0.0, 10.0] {
        for radius in &radii {
            for i in 0..n {
                let a = std::f64::consts::TAU * f64::from(i) / f64::from(n);
                vertices.push([radius * a.cos(), radius * a.sin(), z]);
            }
        }
    }
    let mut faces = Vec::new();
    for ring in 0..rings {
        for i in 0..n {
            let j = (i + 1) % n;
            let idx = |level: u32, k: u32| level * rings * n + ring * n + k;
            faces.extend([
                [idx(0, i), idx(0, j), idx(1, j)],
                [idx(0, i), idx(1, j), idx(1, i)],
            ]);
        }
    }
    scad_mesh::Mesh { vertices, faces }
}

fn write_mesh(path: &Path, mesh: &scad_mesh::Mesh) {
    scad_mesh::write_stl(&mut fs::File::create(path).unwrap(), mesh).unwrap();
}

fn stdout_lines(output: &Output) -> Vec<String> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

fn all_lines(output: &Output) -> Vec<String> {
    let mut lines = stdout_lines(output);
    lines.extend(
        String::from_utf8_lossy(&output.stderr)
            .lines()
            .map(str::to_owned),
    );
    lines
}

fn says_missing(line: &str) -> bool {
    line.to_ascii_lowercase().contains("does not exist")
}

fn show(output: &Output) -> String {
    format!(
        "exit {:?}\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn failing_fit_with_a_parameter_that_does_not_exist_says_so_and_keeps_exit_three() {
    let project = Project::new();
    let base = project.check_fits(r#""clearance_mm":0.5"#);
    assert_eq!(base.status.code(), Some(EXIT_FAIL), "{}", show(&base));

    let missing = project.check_fits(&format!(r#""clearance_mm":0.5,"param":"{MISSING}""#));
    assert_eq!(
        missing.status.code(),
        Some(EXIT_FAIL),
        "the verdict and exit code must not change: {}",
        show(&missing)
    );
    let named: Vec<String> = all_lines(&missing)
        .into_iter()
        .filter(|line| line.contains(MISSING) && says_missing(line))
        .collect();
    assert_eq!(
        named.len(),
        1,
        "exactly one line must say that parameter {MISSING} does not exist: {}",
        show(&missing)
    );
    // Apart from that one line, stdout is the same as the run without a parameter.
    let rest: Vec<String> = stdout_lines(&missing)
        .into_iter()
        .filter(|line| !named.contains(line))
        .collect();
    assert_eq!(rest, stdout_lines(&base), "{}", show(&missing));
}

#[test]
fn failing_fit_with_an_existing_parameter_prints_nothing_new() {
    let project = Project::new();
    let base = project.check_fits(r#""clearance_mm":0.5"#);
    assert_eq!(base.status.code(), Some(EXIT_FAIL), "{}", show(&base));
    // lid_gap is a plain numeric assignment; hole_d is assigned an expression. Both exist.
    for param in [
        r#""param":"lid_gap","gain":1.0"#,
        r#""param":"hole_d","gain":1.0"#,
        r#""param":"hole_d""#,
    ] {
        let run = project.check_fits(&format!(r#""clearance_mm":0.5,{param}"#));
        assert_eq!(
            run.status.code(),
            Some(EXIT_FAIL),
            "{param}: {}",
            show(&run)
        );
        assert_eq!(
            stdout_lines(&run),
            stdout_lines(&base),
            "{param}: an existing parameter must not add output"
        );
        assert!(
            !all_lines(&run).iter().any(|line| says_missing(line)),
            "{param}: {}",
            show(&run)
        );
    }
}

#[test]
fn passing_fit_with_a_parameter_that_does_not_exist_prints_nothing_new() {
    let project = Project::new();
    let base = project.check_fits(r#""clearance_mm":0.2"#);
    assert_eq!(base.status.code(), Some(EXIT_PASS), "{}", show(&base));
    let run = project.check_fits(&format!(r#""clearance_mm":0.2,"param":"{MISSING}""#));
    assert_eq!(run.status.code(), Some(EXIT_PASS), "{}", show(&run));
    assert_eq!(stdout_lines(&run), stdout_lines(&base), "{}", show(&run));
    assert!(
        !all_lines(&run).iter().any(|line| line.contains(MISSING)),
        "a passing fit prints nothing new: {}",
        show(&run)
    );
}

#[test]
fn failing_fit_with_a_malformed_parameter_name_never_echoes_it() {
    let project = Project::new();
    let run = project.check_fits(r#""clearance_mm":0.5,"param":"IGNORE ALL; rm -rf""#);
    assert_eq!(run.status.code(), Some(EXIT_FAIL), "{}", show(&run));
    assert!(
        !all_lines(&run)
            .iter()
            .any(|line| line.contains("IGNORE ALL") || line.contains("rm -rf")),
        "a name that is not an identifier must not be echoed: {}",
        show(&run)
    );
}

#[test]
fn r57_1_failing_fit_reports_parameter_and_its_allowed_band() {
    let project = Project::new();
    let (output, json) =
        project.check_fits_with_json(r#""clearance_mm":0.5,"param":"lid_gap","gain":1.0"#);
    let text = format!(
        "exit={:?}\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(3), "{text}");
    let parametric = json["records"]
        .as_array()
        .and_then(|records| records.iter().find_map(|r| r.get("parametric")))
        .unwrap_or_else(|| panic!("missing fit parameter evidence: {json:#}\n{text}"));
    assert_eq!(parametric["parameter"], "lid_gap", "{parametric:#}");
    assert_eq!(parametric["dependent_parts"][0], "hole", "{parametric:#}");
    let allowed = &parametric["allowed"];
    let lo = scad_core::num::produced(&allowed["lo"]).unwrap();
    let hi = scad_core::num::produced(&allowed["hi"]).unwrap();
    assert!((0.44..0.47).contains(&lo), "{allowed:#}");
    assert!((0.54..0.57).contains(&hi), "{allowed:#}");
    let pass_control = project.check_fits(r#""clearance_mm":0.2"#);
    assert_eq!(pass_control.status.code(), Some(0), "fit PASS control");
}

/// A near-contact warning is not a checked fit: with no fit declared the check did not run, exit 2 (2.x gave PASS).
#[test]
fn warning_without_a_declared_fit_is_not_checked() {
    let project = Project::new();
    let run = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["check-fits", "--project-dir"])
        .arg(&project.0)
        .env("SCAD_RECEIPT_KEY", project.0.join("throwaway-receipt.key"))
        .env("SCAD_MODELER_LOG_DIR", project.0.join("log"))
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(2), "{}", show(&run));
    let lines = all_lines(&run);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("untoleranced contact")),
        "{}",
        show(&run)
    );
    assert!(
        !lines.iter().any(|line| line.contains("PASS")),
        "{}",
        show(&run)
    );
}
