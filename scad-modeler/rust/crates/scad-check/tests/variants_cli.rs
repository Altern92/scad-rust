#![allow(clippy::unwrap_used)]

use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        Self::create(false)
    }

    fn with_declaration_markers() -> Self {
        Self::create(true)
    }

    fn create(declaration_markers: bool) -> Self {
        let path = env::temp_dir().join(format!(
            "scad-variants-cli-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(path.join("parts")).unwrap();
        let markers = if declaration_markers {
            "// NO_BBOX: minimal CLI fixture\n// NO_THROUGH_HOLES_CHECK: minimal CLI fixture\n// NO_RETENTION: minimal CLI fixture\n"
        } else {
            ""
        };
        fs::write(
            path.join("parts/part.scad"),
            format!("{markers}cube([x, 2, 2]);\n"),
        )
        .unwrap();
        fs::write(
            path.join("ranges.json"),
            json!({
                "params": {"x": {"min": 2.0, "max": 6.0}},
                "max_variants": 8
            })
            .to_string(),
        )
        .unwrap();
        Self(path)
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
        command
            .current_dir(&self.0)
            .env("SCAD_RECEIPT_KEY", self.0.join("receipt.key"))
            .env("SCAD_MODELER_LOG_DIR", self.0.join("log"))
            .env("SCAD_NO_CACHE", "1");
        command
    }

    fn sample(&self, seed: u64, budget: usize, output: &Path) -> Output {
        self.command()
            .args([
                "variants",
                "--project",
                self.0.to_str().unwrap(),
                "--sample",
                "lhs",
                "--ranges",
                self.0.join("ranges.json").to_str().unwrap(),
                "--seed",
                &seed.to_string(),
                "--budget",
                &budget.to_string(),
                "--out",
                output.to_str().unwrap(),
            ])
            .output()
            .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn variant_projection(report: &Value) -> Vec<Value> {
    report["variants"]
        .as_array()
        .unwrap()
        .iter()
        .map(|variant| {
            json!({
                "overrides": variant["overrides"],
                "bucket": variant["bucket"],
                "reason": variant["reason"],
            })
        })
        .collect()
}

#[test]
fn cli_seed_repeats_variant_list_and_verdicts_and_changes_with_seed() {
    // Every sampled variant is rendered: without OpenSCAD, variants stops with a usage error and writes no --out.
    let openscad = std::env::var_os("OPENSCAD")
        .filter(|exe| !exe.is_empty())
        .is_some()
        || std::env::var_os("PATH").is_some_and(|path| {
            std::env::split_paths(&path).any(|dir| dir.join("openscad").is_file())
        });
    if !openscad {
        assert_ne!(
            std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref(),
            Ok("1"),
            "OpenSCAD required"
        );
        return;
    }
    let fixture = Fixture::new();
    let a_path = fixture.0.join("a.json");
    let b_path = fixture.0.join("b.json");
    let c_path = fixture.0.join("c.json");
    let a = fixture.sample(1234, 4, &a_path);
    let b = fixture.sample(1234, 4, &b_path);
    let c = fixture.sample(1235, 4, &c_path);
    assert_eq!(a.status.code(), b.status.code());
    assert_eq!(b.status.code(), c.status.code());
    let a: Value = serde_json::from_slice(&fs::read(a_path).unwrap()).unwrap();
    let b: Value = serde_json::from_slice(&fs::read(b_path).unwrap()).unwrap();
    let c: Value = serde_json::from_slice(&fs::read(c_path).unwrap()).unwrap();
    assert_eq!(variant_projection(&a), variant_projection(&b));
    assert_ne!(a["variants"], c["variants"]);
    assert_eq!(a["sampler"], "lhs");
    assert_eq!(a["seed"], 1234);
    assert_eq!(a["budget"], 4);
}

#[cfg(unix)]
#[test]
fn cli_pass_variant_is_exit_zero() {
    let openscad = std::env::var_os("OPENSCAD").is_some()
        || std::env::var_os("PATH").is_some_and(|path| {
            std::env::split_paths(&path).any(|dir| dir.join("openscad").is_file())
        });
    if !openscad {
        assert_ne!(std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref(), Ok("1"));
        return;
    }
    let fixture = Fixture::with_declaration_markers();
    let report_path = fixture.0.join("pass.json");
    let output = fixture.sample(1234, 1, &report_path);
    let report: Value = serde_json::from_slice(&fs::read(report_path).unwrap()).unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert_eq!(report["summary"]["pass"], 1, "{report:#}");
    assert_eq!(report["variants"][0]["bucket"], "PASS", "{report:#}");
}

#[test]
fn cli_rejects_bad_sampler_arguments_with_usage_exit() {
    let fixture = Fixture::new();
    let run = |args: &[&str]| fixture.command().args(args).output().unwrap();
    let project = fixture.0.to_str().unwrap();
    let ranges = fixture.0.join("ranges.json");
    let ranges = ranges.to_str().unwrap();
    for args in [
        vec![
            "variants",
            "--project",
            project,
            "--grid",
            ranges,
            "--sample",
            "lhs",
            "--seed",
            "1",
            "--budget",
            "1",
            "--ranges",
            ranges,
        ],
        vec![
            "variants",
            "--project",
            project,
            "--sample",
            "lhs",
            "--seed",
            "1",
            "--budget",
            "1",
        ],
        vec![
            "variants",
            "--project",
            project,
            "--sample",
            "lhs",
            "--ranges",
            ranges,
            "--seed",
            "1",
            "--budget",
            "0",
        ],
        vec![
            "variants",
            "--project",
            project,
            "--sample",
            "lhs",
            "--ranges",
            ranges,
            "--seed",
            "1",
            "--budget",
            "9",
        ],
    ] {
        assert_eq!(run(&args).status.code(), Some(4), "args={args:?}");
    }
}

#[test]
fn cli_keeps_invalid_define_and_project_spec_errors_as_usage() {
    let fixture = Fixture::new();
    let bad_name = fixture.0.join("bad-name.json");
    fs::write(
        &bad_name,
        json!({"params": {"bad name": {"min": 1, "max": 2}}, "max_variants": 1}).to_string(),
    )
    .unwrap();
    let args = [
        "variants",
        "--project",
        fixture.0.to_str().unwrap(),
        "--sample",
        "lhs",
        "--ranges",
        bad_name.to_str().unwrap(),
        "--seed",
        "1",
        "--budget",
        "1",
    ];
    assert_eq!(
        fixture.command().args(args).output().unwrap().status.code(),
        Some(4)
    );

    fs::write(fixture.0.join("budget.json"), r#"{"parts":0}"#).unwrap();
    let output = fixture
        .command()
        .args([
            "variants",
            "--project",
            fixture.0.to_str().unwrap(),
            "--sample",
            "lhs",
            "--ranges",
            fixture.0.join("ranges.json").to_str().unwrap(),
            "--seed",
            "1",
            "--budget",
            "1",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(4));
}

#[test]
fn rust_drives_clock_skew_and_corrupt_cache_attack_fixtures() {
    let openscad = std::env::var_os("OPENSCAD").or_else(|| {
        std::env::var_os("PATH").and_then(|path| {
            std::env::split_paths(&path)
                .map(|dir| dir.join("openscad"))
                .find(|path| path.is_file())
                .map(Into::into)
        })
    });
    let Some(openscad) = openscad else {
        assert_ne!(std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref(), Ok("1"));
        return;
    };
    let version = Command::new(&openscad).arg("--version").output().unwrap();
    let banner = String::from_utf8_lossy(&version.stdout).to_string()
        + &String::from_utf8_lossy(&version.stderr);
    if !banner.contains("OpenSCAD") {
        assert_ne!(std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref(), Ok("1"));
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures");
    for fixture in ["cache_attack_clock_skew", "cache_attack_corrupt_entry"] {
        let output = Command::new("bash")
            .arg(root.join(fixture).join("run_test.sh"))
            .current_dir(&root)
            .env("SCAD_CHECK_BIN", env!("CARGO_BIN_EXE_scad-check"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{fixture} failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains(fixture));
    }
}

#[test]
fn grid_with_no_passing_variant_exits_three() {
    let openscad = std::env::var_os("OPENSCAD").is_some()
        || std::env::var_os("PATH").is_some_and(|path| {
            std::env::split_paths(&path).any(|dir| dir.join("openscad").is_file())
        });
    if !openscad {
        assert_ne!(std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref(), Ok("1"));
        return;
    }
    let fixture = Fixture::new();
    let grid = fixture.0.join("grid.json");
    fs::write(
        &grid,
        json!({"params":{"x":[-1.0,-2.0]},"max_variants":2}).to_string(),
    )
    .unwrap();
    let report_path = fixture.0.join("grid-report.json");
    let output = fixture
        .command()
        .args([
            "variants",
            "--project",
            fixture.0.to_str().unwrap(),
            "--grid",
            grid.to_str().unwrap(),
            "--out",
            report_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&fs::read(report_path).unwrap()).unwrap();
    assert_eq!(
        output.status.code(),
        Some(3),
        "{}\n{report:#}",
        String::from_utf8_lossy(&output.stdout),
    );
    assert_eq!(report["summary"]["pass"], 0);
    assert!(
        report["variants"]
            .as_array()
            .unwrap()
            .iter()
            .all(|variant| variant["bucket"] != "PASS")
    );
    assert!(
        report["variants"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["bucket"] == "REJECTED")
    );
}

#[cfg(unix)]
#[test]
fn cli_lists_solver_crash_as_provisional_with_reason_not_pass() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::with_declaration_markers();
    let fake_openscad = fixture.0.join("fake-openscad-crash");
    fs::write(
        &fake_openscad,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'OpenSCAD version 2021.01'; exit 0; fi\necho 'injected solver crash' >&2\nexit 17\n",
    )
    .unwrap();
    fs::set_permissions(&fake_openscad, fs::Permissions::from_mode(0o755)).unwrap();
    let report_path = fixture.0.join("crash.json");
    let result_path = fixture.0.join("result.json");
    let output = fixture
        .command()
        .env("OPENSCAD", &fake_openscad)
        .args([
            "variants",
            "--project",
            fixture.0.to_str().unwrap(),
            "--sample",
            "lhs",
            "--ranges",
            fixture.0.join("ranges.json").to_str().unwrap(),
            "--seed",
            "5",
            "--budget",
            "1",
            "--out",
            report_path.to_str().unwrap(),
            "--result-json",
            result_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let result: Value = serde_json::from_slice(&fs::read(result_path).unwrap()).unwrap();
    let report: Value = serde_json::from_slice(&fs::read(report_path).unwrap()).unwrap();
    assert_eq!(output.status.code(), Some(5), "{result:#}\n{report:#}");
    assert_eq!(result["verdict"], "INCONCLUSIVE");
    assert_eq!(report["summary"]["rejected"], 0);
    let variant = &report["variants"][0];
    assert_eq!(variant["bucket"], "PROVISIONAL");
    assert!(
        variant["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("injected solver crash")),
        "{report:#}"
    );
}

#[cfg(unix)]
#[test]
fn cli_keeps_stl_render_crash_rejected_with_tool_failure_reason() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::with_declaration_markers();
    let fake_openscad = fixture.0.join("fake-openscad-crash");
    fs::write(
        &fake_openscad,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'OpenSCAD version 2021.01'; exit 0; fi\nout=\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-o\" ]; then shift; out=$1; fi; shift; done\ncase \"$out\" in *.csg) echo 'cube();' > \"$out\"; exit 0;; esac\necho 'injected STL render crash' >&2\nexit 17\n",
    )
    .unwrap();
    fs::set_permissions(&fake_openscad, fs::Permissions::from_mode(0o755)).unwrap();
    let report_path = fixture.0.join("crash.json");
    let result_path = fixture.0.join("result.json");
    let output = fixture
        .command()
        .env("OPENSCAD", &fake_openscad)
        .args([
            "variants",
            "--project",
            fixture.0.to_str().unwrap(),
            "--sample",
            "lhs",
            "--ranges",
            fixture.0.join("ranges.json").to_str().unwrap(),
            "--seed",
            "5",
            "--budget",
            "1",
            "--out",
            report_path.to_str().unwrap(),
            "--result-json",
            result_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let result: Value = serde_json::from_slice(&fs::read(result_path).unwrap()).unwrap();
    let report: Value = serde_json::from_slice(&fs::read(report_path).unwrap()).unwrap();
    // 2.x contract (CHANGELOG 2.0.0): a crash in the STL render stays REJECTED, exit 3;
    // only the reason names the tool failure instead of a design rejection.
    assert_eq!(output.status.code(), Some(3), "{result:#}\n{report:#}");
    let variant = &report["variants"][0];
    assert_eq!(variant["bucket"], "REJECTED");
    assert!(
        variant["reason"]
            .as_str()
            .is_some_and(|reason| reason.starts_with("OpenSCAD tool failure:")
                && !reason.contains("VARIANT_REJECTED")),
        "{report:#}"
    );
}

#[cfg(unix)]
#[test]
fn cli_lists_render_timeout_as_provisional_with_reason_not_pass() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::with_declaration_markers();
    let fake_openscad = fixture.0.join("fake-openscad");
    fs::write(
        &fake_openscad,
        r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo 'OpenSCAD version 2021.01'; exit 0; fi
out=
while [ "$#" -gt 0 ]; do
  if [ "$1" = "-o" ]; then shift; out=$1; fi
  shift
done
case "$out" in
  *.csg) sleep 10 ;;
  *) cat > "$out" <<'STL'
solid cube
 facet normal 0 0 -1
  outer loop
   vertex 0 0 0
   vertex 1 1 0
   vertex 1 0 0
  endloop
 endfacet
 facet normal 0 0 -1
  outer loop
   vertex 0 0 0
   vertex 0 1 0
   vertex 1 1 0
  endloop
 endfacet
 facet normal 0 0 1
  outer loop
   vertex 0 0 1
   vertex 1 0 1
   vertex 1 1 1
  endloop
 endfacet
 facet normal 0 0 1
  outer loop
   vertex 0 0 1
   vertex 1 1 1
   vertex 0 1 1
  endloop
 endfacet
 facet normal 0 -1 0
  outer loop
   vertex 0 0 0
   vertex 1 0 0
   vertex 1 0 1
  endloop
 endfacet
 facet normal 0 -1 0
  outer loop
   vertex 0 0 0
   vertex 1 0 1
   vertex 0 0 1
  endloop
 endfacet
 facet normal 0 1 0
  outer loop
   vertex 0 1 0
   vertex 1 1 1
   vertex 1 1 0
  endloop
 endfacet
 facet normal 0 1 0
  outer loop
   vertex 0 1 0
   vertex 0 1 1
   vertex 1 1 1
  endloop
 endfacet
 facet normal -1 0 0
  outer loop
   vertex 0 0 0
   vertex 0 0 1
   vertex 0 1 1
  endloop
 endfacet
 facet normal -1 0 0
  outer loop
   vertex 0 0 0
   vertex 0 1 1
   vertex 0 1 0
  endloop
 endfacet
 facet normal 1 0 0
  outer loop
   vertex 1 0 0
   vertex 1 1 1
   vertex 1 0 1
  endloop
 endfacet
 facet normal 1 0 0
  outer loop
   vertex 1 0 0
   vertex 1 1 0
   vertex 1 1 1
  endloop
 endfacet
endsolid cube
STL
    ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&fake_openscad, fs::Permissions::from_mode(0o755)).unwrap();
    let report_path = fixture.0.join("crash.json");
    let result_path = fixture.0.join("result.json");
    let output = fixture
        .command()
        .env("OPENSCAD", &fake_openscad)
        .env("SCAD_RENDER_TIMEOUT_S", "1")
        .args([
            "variants",
            "--project",
            fixture.0.to_str().unwrap(),
            "--sample",
            "lhs",
            "--ranges",
            fixture.0.join("ranges.json").to_str().unwrap(),
            "--seed",
            "5",
            "--budget",
            "1",
            "--out",
            report_path.to_str().unwrap(),
            "--result-json",
            result_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let result: Value = serde_json::from_slice(&fs::read(result_path).unwrap()).unwrap();
    let report: Value = serde_json::from_slice(&fs::read(report_path).unwrap()).unwrap();
    assert_eq!(output.status.code(), Some(5), "{result:#}\n{report:#}");
    assert_eq!(result["verdict"], "INCONCLUSIVE");
    let variant = &report["variants"][0];
    assert_eq!(report["summary"]["pass"], 0);
    assert_eq!(variant["bucket"], "PROVISIONAL");
    assert!(
        variant["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("timed out"))
    );
    assert_ne!(variant["bucket"], "PASS");
}

#[test]
fn variant_approval_refuses_provisional_crash_without_writing_approval_files() {
    let fixture = Fixture::new();
    let report = json!({"sampler":"lhs","seed":5,"budget":1,"summary":{"pass":0,"provisional":1,"rejected":0,"total":1},"variants":[{"id":"001","overrides":{"x":3.0},"bucket":"PROVISIONAL","reason":"injected solver crash"}]});
    fs::create_dir_all(fixture.0.join("build/variants")).unwrap();
    fs::write(
        fixture.0.join("build/variants/report.json"),
        report.to_string(),
    )
    .unwrap();
    let output = fixture
        .command()
        .args([
            "approval",
            "approve",
            "--variant",
            "001",
            "--quote",
            "reviewed variant carefully",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(5));
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(message.contains("injected solver crash"), "{message}");
    assert!(!fixture.0.join("requirements.lock").exists());
    assert!(!fixture.0.join("approved.json").exists());
}

#[test]
fn variant_approval_verify_names_tampered_locked_fields() {
    let fixture = Fixture::new();
    let original = json!({"model_hash":"expected-hash","parameters":{"x":3.0},"verdicts":{"render":{"status":"PASS"}}});
    fs::write(
        fixture.0.join("requirements.lock"),
        json!({"variant_approval":original}).to_string(),
    )
    .unwrap();
    for (changed, expected) in [
        (
            json!({"model_hash":"changed","parameters":{"x":3.0},"verdicts":{"render":{"status":"PASS"}}}),
            "model_hash",
        ),
        (
            json!({"model_hash":"expected-hash","parameters":{"x":4.0},"verdicts":{"render":{"status":"PASS"}}}),
            "parameters.x",
        ),
        (
            json!({"model_hash":"expected-hash","parameters":{"x":3.0},"verdicts":{"render":{"status":"FAIL"}}}),
            "verdicts",
        ),
    ] {
        fs::write(fixture.0.join("approved.json"), changed.to_string()).unwrap();
        let output = fixture
            .command()
            .args([
                "approval",
                "verify",
                "--project-dir",
                fixture.0.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(3));
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(expected),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn variant_approval_refusal_preserves_existing_approval_bytes() {
    let fixture = Fixture::new();
    fs::create_dir_all(fixture.0.join("build/variants")).unwrap();
    fs::write(
        fixture.0.join("build/variants/report.json"),
        json!({"variants":[{"id":"001","bucket":"PROVISIONAL","reason":"inconclusive rerun"}]})
            .to_string(),
    )
    .unwrap();
    let lock_before = b"{\"requirement_approval\":{\"status\":\"APPROVED\"}}";
    let approved_before = b"signed approval bytes";
    fs::write(fixture.0.join("requirements.lock"), lock_before).unwrap();
    fs::write(fixture.0.join("approved.json"), approved_before).unwrap();
    let output = fixture
        .command()
        .args([
            "approval",
            "approve",
            "--variant",
            "001",
            "--quote",
            "reviewed variant carefully",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(5));
    assert_eq!(
        fs::read(fixture.0.join("requirements.lock")).unwrap(),
        lock_before
    );
    assert_eq!(
        fs::read(fixture.0.join("approved.json")).unwrap(),
        approved_before
    );
}

#[test]
fn cli_requirement_coverage_and_evidence_gate_prevent_false_pass() {
    let openscad = std::env::var_os("OPENSCAD")
        .filter(|exe| !exe.is_empty())
        .is_some()
        || std::env::var_os("PATH").is_some_and(|path| {
            std::env::split_paths(&path).any(|dir| dir.join("openscad").is_file())
        });
    if !openscad {
        assert_ne!(
            std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref(),
            Ok("1"),
            "OpenSCAD required"
        );
        return;
    }
    let fixture = Fixture::with_declaration_markers();
    fs::write(fixture.0.join("scad_tests.json"), json!({
        "schema": 1,
        "requirements": [{"id":"REQ-DIM","require":"part is rendered","select":{"check":"render"},"min_evidence":"PROVEN"}]
    }).to_string()).unwrap();
    let grid = fixture.0.join("grid.json");
    let report_path = fixture.0.join("report.json");
    fs::write(
        &grid,
        json!({"params":{"x":[2.0,3.0]},"max_variants":2}).to_string(),
    )
    .unwrap();
    let output = fixture
        .command()
        .args([
            "variants",
            "--project",
            fixture.0.to_str().unwrap(),
            "--grid",
            grid.to_str().unwrap(),
            "--out",
            report_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let report: Value = serde_json::from_slice(&fs::read(report_path).unwrap()).unwrap();
    assert_eq!(report["variants"].as_array().unwrap().len(), 2);
    for variant in report["variants"].as_array().unwrap() {
        assert_eq!(variant["coverage"][0]["id"], "REQ-DIM");
        assert_eq!(
            variant["coverage"][0]["verdict"], "PASS",
            "records: {}",
            variant["records"]
        );
        assert!(
            !variant["coverage"][0]["records"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_ne!(variant["bucket"], "PASS");
    }
    assert_eq!(output.status.code(), Some(5));
    assert_eq!(report["summary"]["provisional"], 2);
    assert_eq!(report["summary"]["rejected"], 0);
}
