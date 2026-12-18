#![allow(clippy::cast_possible_truncation, clippy::unwrap_used)]

use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        Self::named("scad-native-test")
    }

    fn named(prefix: &str) -> Self {
        let stamp = scad_core::unique_suffix();
        let project = env::temp_dir().join(format!("{prefix}-{}-{stamp}", std::process::id()));
        fs::create_dir_all(project.join("parts")).unwrap();
        Self(project)
    }

    fn binary(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
        command
            .current_dir(&self.0)
            .env("SCAD_RECEIPT_KEY", self.0.join("receipt.key"))
            .env("SCAD_MODELER_LOG_DIR", self.0.join("log"))
            .env("SCAD_PYTHON", self.0.join("missing-python"))
            .env_remove("BUILD_DIR")
            .env_remove("SCAD_GEOMETRY_STATS")
            .env_remove("BACKEND");
        command
    }

    fn read_receipt(&self) -> Value {
        serde_json::from_slice(&fs::read(self.0.join("build/.validation_state.json")).unwrap())
            .unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn openscad_available() -> bool {
    let exe = std::env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let banner = Command::new(exe)
        .arg("--version")
        .output()
        .is_ok_and(|output| {
            format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
            .contains("OpenSCAD")
        });
    assert!(
        banner || std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
        "SCAD_TEST_REQUIRE_TOOLS=1 but OpenSCAD version banner was not found"
    );
    banner
}

#[cfg(unix)]
#[test]
fn validate_refuses_a_symlinked_build_directory_with_usage_exit_four() {
    use std::os::unix::fs::symlink;
    let project = Project::named("scad-build-symlink");
    let outside = project.0.with_extension("outside");
    fs::create_dir_all(&outside).unwrap();
    symlink(&outside, project.0.join("build")).unwrap();
    let output = project
        .binary()
        .args(["validate", "--all"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("build directory"));
    assert!(fs::read_dir(&outside).unwrap().next().is_none());
    let absolute_override = project
        .binary()
        .env("BUILD_DIR", &outside)
        .args(["validate", "--all"])
        .output()
        .unwrap();
    assert_eq!(
        absolute_override.status.code(),
        Some(4),
        "{absolute_override:?}"
    );
    assert!(fs::read_dir(&outside).unwrap().next().is_none());
    fs::remove_dir_all(outside).unwrap();
}

#[cfg(unix)]
#[test]
fn validate_refuses_an_inside_project_symlinked_build_directory() {
    use std::os::unix::fs::symlink;
    let project = Project::named("scad-build-inside-symlink");
    fs::create_dir_all(project.0.join("parts")).unwrap();
    symlink("parts", project.0.join("build")).unwrap();
    let output = project
        .binary()
        .args(["validate", "--all"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("build directory"));
    assert!(
        fs::read_dir(project.0.join("parts"))
            .unwrap()
            .next()
            .is_none()
    );
}

#[cfg(unix)]
#[test]
fn validate_refuses_symlinked_build_children_with_usage_exit_four() {
    use std::os::unix::fs::symlink;
    let project = Project::named("scad-build-child-symlink");
    let outside = project.0.with_extension("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::create_dir_all(project.0.join("build")).unwrap();
    for child in [".cache", "verdict", "positioned", "variants"] {
        symlink(&outside, project.0.join("build").join(child)).unwrap();
        let output = project
            .binary()
            .args(["validate", "--all"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(4), "{child}: {output:?}");
        assert!(fs::read_dir(&outside).unwrap().next().is_none(), "{child}");
        fs::remove_file(project.0.join("build").join(child)).unwrap();
    }
    fs::remove_dir_all(outside).unwrap();
}

#[test]
fn validate_refuses_parent_components_before_writing_outside_the_project() {
    let project = Project::named("scad-build-parent-component");
    let outside_name = format!(
        "{}-escape",
        project.0.file_name().unwrap().to_string_lossy()
    );
    let outside = project.0.parent().unwrap().join(&outside_name);
    assert!(!outside.exists());
    let output = project
        .binary()
        .env("BUILD_DIR", format!("build/../../{outside_name}"))
        .args(["validate", "--all"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(4), "{output:?}");
    assert!(!outside.exists());
}

#[test]
fn validate_output_is_identical_for_one_and_four_render_workers() {
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let has_version_banner =
        Command::new(&openscad)
            .arg("--version")
            .output()
            .is_ok_and(|output| {
                format!(
                    "{}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                )
                .contains("OpenSCAD")
            });
    if !has_version_banner {
        if env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() == Ok("1") {
            panic!("SCAD_TEST_REQUIRE_TOOLS=1 but OpenSCAD version banner was not found");
        }
        eprintln!("SKIP render worker comparison: OpenSCAD version banner unavailable");
        return;
    }
    let project = Project::new();
    fs::write(project.0.join("parts/alpha.scad"), "cube(10);\n").unwrap();
    fs::write(
        project.0.join("parts/beta.scad"),
        "translate([12,0,0]) cube(8);\n",
    )
    .unwrap();
    let run = |jobs: &str| {
        project
            .binary()
            .env("OPENSCAD", &openscad)
            .env("SCAD_RENDER_JOBS", jobs)
            // both runs must render; a cache hit on the second run would change its output
            .env("SCAD_NO_CACHE", "1")
            .args(["validate", "--all"])
            .output()
            .unwrap()
    };
    let sequential = run("1");
    let parallel = run("4");
    assert_eq!(sequential.status.code(), parallel.status.code());
    let without_timings = |output: &Output| {
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter(|line| !line.starts_with("TIMINGS: "))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(without_timings(&sequential), without_timings(&parallel));
}

#[test]
fn validate_keeps_wear_fail_when_a_sibling_item_is_malformed() {
    if !openscad_available() {
        return;
    }
    let project = Project::new();
    fs::write(project.0.join("parts/part.scad"), "cube(1);\n").unwrap();
    fs::write(
        project.0.join("wear.json"),
        r#"{"items":[{"id":"bad-pv","material":"igus_iglidur_g_v0_steel_dry_20c","counterface":"steel shaft","lubrication":"dry","motion":"rotating","process":"moulded","projected_area_mm2":100,"speed_m_s":1,"ambient_C":20,"load_N":60},{"id":"bad-item","material":"igus_iglidur_g_v0_steel_dry_20c","counterface":"steel shaft","lubrication":"dry","motion":"diagonal","process":"moulded","projected_area_mm2":100,"speed_m_s":1,"ambient_C":20,"load_N":1}]}"#,
    )
    .unwrap();

    let output = project
        .binary()
        .args(["validate", "--all"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stdout}\n{stderr}");
    assert!(stdout.contains("FAIL wear bad-pv"), "{stdout}");
    assert!(stdout.contains("CHECK_RESULT wear=FAIL"), "{stdout}");
    assert!(
        stderr.contains("wear.json item 1") && stderr.contains("motion"),
        "{stderr}"
    );
}

#[test]
#[cfg(unix)]
fn validate_define_is_forwarded_to_every_render_and_bad_values_are_usage_errors() {
    let project = Project::new();
    let (stub, mesh) = stub_openscad(&project);
    let log = project.0.join("openscad-args.log");
    let wrapper = project.0.join("openscad-wrapper");
    fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
            log.display(),
            stub.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    let mut permissions = fs::metadata(&wrapper).unwrap().permissions();
    permissions.set_mode(0o700);
    fs::set_permissions(&wrapper, permissions).unwrap();
    fs::write(project.0.join("parts/part.scad"), "cube(1);").unwrap();
    let _output = project
        .binary()
        .env("OPENSCAD", &wrapper)
        .env("FAKE_MESH", mesh)
        .env("SCAD_NO_CACHE", "1")
        .args(["validate", "--define", "wall=1.2"])
        .output()
        .unwrap();
    let args = fs::read_to_string(&log).unwrap();
    let renders: Vec<&str> = args.lines().filter(|line| line.contains("-o ")).collect();
    assert!(!renders.is_empty(), "{args}");
    // Every render, not just one, must carry the define.
    assert!(
        renders.iter().all(|line| line.contains("-D wall=1.2")),
        "{args}"
    );
    let invalid = project
        .binary()
        .args(["validate", "--define", "wall=1+2"])
        .output()
        .unwrap();
    assert_eq!(invalid.status.code(), Some(5));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("quoted string"));
}

/// A stub OpenSCAD that copies a 1 mm cube STL to every `-o` target.
#[cfg(unix)]
fn stub_openscad(project: &Project) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let mesh = project.0.join("mesh.stl");
    let v = |x: u8, y: u8, z: u8| format!("vertex {x} {y} {z}\n");
    let corners = [
        (0, 0, 0),
        (1, 0, 0),
        (1, 1, 0),
        (0, 1, 0),
        (0, 0, 1),
        (1, 0, 1),
        (1, 1, 1),
        (0, 1, 1),
    ];
    let faces = [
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
    ];
    let mut stl = String::from("solid cube\n");
    for face in faces {
        stl.push_str("facet normal 0 0 1\nouter loop\n");
        for index in face {
            let (x, y, z) = corners[index];
            stl.push_str(&v(x, y, z));
        }
        stl.push_str("endloop\nendfacet\n");
    }
    stl.push_str("endsolid cube\n");
    fs::write(&mesh, stl).unwrap();
    let fake = project.0.join("openscad-stub");
    fs::write(&fake, "#!/bin/sh\n[ -n \"$OPENSCAD_CALLED\" ] && touch \"$OPENSCAD_CALLED\"\nif [ \"$1\" = \"--version\" ]; then echo 'OpenSCAD version records-test'; exit 0; fi\nout=\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-o\" ]; then out=$2; shift 2; else shift; fi; done\ncase \"$out\" in *.csg) [ \"$FAKE_CSG_FAIL\" = 1 ] && exit 1; printf '%s\\n' \"${FAKE_CSG:-cube(1);}\" > \"$out\" ;; *) cp \"$FAKE_MESH\" \"$out\" ;; esac\n").unwrap();
    let mut permissions = fs::metadata(&fake).unwrap().permissions();
    permissions.set_mode(0o700);
    fs::set_permissions(&fake, permissions).unwrap();
    (fake, mesh)
}

#[test]
#[cfg(unix)]
fn validate_budget_checks_csg_depth_boolean_count_and_rendered_triangles() {
    for (limit, csg, expected) in [
        (
            "csg_nesting_depth",
            "union() { group() { cube(1); } }",
            "csg_nesting_depth limit 1",
        ),
        (
            "boolean_operations",
            "union() { difference() { cube(1); cube(1); } }",
            "boolean_operations limit 1",
        ),
    ] {
        let project = Project::new();
        let (fake, mesh) = stub_openscad(&project);
        fs::write(project.0.join("parts/a.scad"), "cube(1);").unwrap();
        fs::write(project.0.join("budget.json"), format!(r#"{{"{limit}":1}}"#)).unwrap();
        let output = project
            .binary()
            .env("OPENSCAD", &fake)
            .env("FAKE_MESH", &mesh)
            .env("FAKE_CSG", csg)
            .args(["validate", "--all"])
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(2), "{stdout}");
        assert!(
            stdout.contains("CHECK_RESULT budget=INCONCLUSIVE")
                && stdout.contains(expected)
                && stdout.contains("measured count 2"),
            "{stdout}"
        );
        assert!(!project.0.join("build/a.stl").exists());
        fs::write(
            project.0.join("budget.json"),
            format!(r#"{{"{limit}":100}}"#),
        )
        .unwrap();
        let raised = project
            .binary()
            .env("OPENSCAD", &fake)
            .env("FAKE_MESH", &mesh)
            .env("FAKE_CSG", csg)
            .args(["validate", "--all"])
            .output()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&raised.stdout).contains("CHECK_RESULT budget=PASS"),
            "{}",
            String::from_utf8_lossy(&raised.stdout)
        );
    }

    let project = Project::new();
    let (fake, mesh) = stub_openscad(&project);
    fs::write(project.0.join("parts/a.scad"), "cube(1);").unwrap();
    fs::write(project.0.join("budget.json"), r#"{"stl_triangles":1}"#).unwrap();
    let output = project
        .binary()
        .env("OPENSCAD", &fake)
        .env("FAKE_MESH", &mesh)
        .args(["validate", "--all"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(2), "{stdout}");
    assert!(
        stdout.contains("CHECK_RESULT budget=INCONCLUSIVE")
            && stdout.contains("stl_triangles limit 1")
            && stdout.contains("measured count 12"),
        "{stdout}"
    );
    assert!(project.0.join("build/a.stl").is_file());
    fs::write(project.0.join("budget.json"), r#"{"stl_triangles":100}"#).unwrap();
    let raised = project
        .binary()
        .env("OPENSCAD", &fake)
        .env("FAKE_MESH", &mesh)
        .args(["validate", "--all"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&raised.stdout).contains("CHECK_RESULT budget=PASS"),
        "{}",
        String::from_utf8_lossy(&raised.stdout)
    );
}

#[test]
#[cfg(unix)]
fn validate_budget_stops_on_parts_and_json_depth_before_render() {
    let project = Project::new();
    let (fake, mesh) = stub_openscad(&project);
    let called = project.0.join("openscad-called");
    fs::write(project.0.join("parts/a.scad"), "cube(1);").unwrap();
    fs::write(project.0.join("parts/b.scad"), "cube(1);").unwrap();
    let run = || {
        project
            .binary()
            .env("OPENSCAD", &fake)
            .env("FAKE_MESH", &mesh)
            .env("OPENSCAD_CALLED", &called)
            .env("SCAD_NO_CACHE", "1")
            .args(["validate", "--all"])
            .output()
            .unwrap()
    };
    fs::write(project.0.join("budget.json"), r#"{"parts":1}"#).unwrap();
    let parts = run();
    let stdout = String::from_utf8_lossy(&parts.stdout);
    assert_eq!(parts.status.code(), Some(2), "{stdout}");
    assert!(
        stdout.contains("CHECK_RESULT budget=INCONCLUSIVE")
            && stdout.contains("parts limit 1")
            && stdout.contains("measured count 2"),
        "{stdout}"
    );
    assert!(!project.0.join("build/a.stl").exists() && !project.0.join("build/b.stl").exists());
    assert!(
        !called.exists(),
        "OpenSCAD ran before the parts limit check"
    );

    fs::write(project.0.join("budget.json"), r#"{"json_nesting_depth":1}"#).unwrap();
    fs::write(project.0.join("joints.json"), r#"{"contacts":[{}]}"#).unwrap();
    let depth = run();
    let stdout = String::from_utf8_lossy(&depth.stdout);
    assert_eq!(depth.status.code(), Some(2), "{stdout}");
    assert!(
        stdout.contains("CHECK_RESULT budget=INCONCLUSIVE")
            && stdout.contains("json_nesting_depth limit 1")
            && stdout.contains("measured count 2"),
        "{stdout}"
    );
    assert!(!project.0.join("build/a.stl").exists() && !project.0.join("build/b.stl").exists());
    assert!(!called.exists(), "OpenSCAD ran before the JSON depth check");

    fs::write(
        project.0.join("budget.json"),
        r#"{"parts":2,"json_nesting_depth":10}"#,
    )
    .unwrap();
    let raised = run();
    let stdout = String::from_utf8_lossy(&raised.stdout);
    assert!(stdout.contains("CHECK_RESULT budget=PASS"), "{stdout}");
}

#[test]
#[cfg(unix)]
fn validate_budget_counts_motion_range_before_csg_export() {
    let project = Project::new();
    let (fake, mesh) = stub_openscad(&project);
    fs::write(project.0.join("parts/a.scad"), "cube(1);").unwrap();
    fs::write(
        project.0.join("joints.json"),
        r#"{"motion":[{"range_deg":[0,10],"step_deg":2}]}"#,
    )
    .unwrap();
    fs::write(project.0.join("budget.json"), r#"{"motion_samples":5}"#).unwrap();
    let output = project
        .binary()
        .env("OPENSCAD", &fake)
        .env("FAKE_MESH", &mesh)
        .args(["validate", "--all"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(2), "{stdout}");
    assert!(
        stdout.contains("motion_samples limit 5") && stdout.contains("measured count 6"),
        "{stdout}"
    );
    assert!(!project.0.join("build/a.stl").exists());
    fs::write(project.0.join("budget.json"), r#"{"motion_samples":10}"#).unwrap();
    let raised = project
        .binary()
        .env("OPENSCAD", &fake)
        .env("FAKE_MESH", &mesh)
        .args(["validate", "--all"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&raised.stdout).contains("CHECK_RESULT budget=PASS"),
        "{}",
        String::from_utf8_lossy(&raised.stdout)
    );
}

#[test]
#[cfg(unix)]
fn validate_csg_missing_data_does_not_hide_a_rendered_fail() {
    let project = Project::new();
    let (fake, mesh) = stub_openscad(&project);
    fs::write(
        project.0.join("parts/a.scad"),
        "// EXPECTED_BBOX: [5, 5, 5]\ncube(1);",
    )
    .unwrap();
    let output = project
        .binary()
        .env("OPENSCAD", &fake)
        .env("FAKE_MESH", &mesh)
        .env("FAKE_CSG_FAIL", "1")
        .args(["validate", "--all"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{stdout}");
    assert!(
        stdout.contains("CHECK_RESULT budget=INCONCLUSIVE"),
        "{stdout}"
    );
    assert!(stdout.contains("CHECK_RESULT dimensions=FAIL"), "{stdout}");
}

#[test]
#[cfg(unix)]
fn validate_rejects_invalid_budget_json_as_usage_without_check_result() {
    use std::os::unix::fs::PermissionsExt;
    let project = Project::new();
    let fake = project.0.join("openscad-version-only");
    fs::write(&fake, "#!/bin/sh\necho 'OpenSCAD version budget-test'\n").unwrap();
    let mut permissions = fs::metadata(&fake).unwrap().permissions();
    permissions.set_mode(0o700);
    fs::set_permissions(&fake, permissions).unwrap();
    for (json, reason) in [
        ("[]", "expected an object"),
        (r#"{"other":1}"#, "unknown key"),
        (r#"{"parts":0}"#, "positive integer"),
        (r#"{"parts":-1}"#, "positive integer"),
        (r#"{"parts":1.5}"#, "positive integer"),
        (r#"{"parts":"2"}"#, "positive integer"),
    ] {
        fs::write(project.0.join("budget.json"), json).unwrap();
        let output = project
            .binary()
            .env("OPENSCAD", &fake)
            .args(["validate", "--all"])
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(5),
            "{json}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(reason),
            "{json}: expected {reason}; {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!String::from_utf8_lossy(&output.stdout).contains("CHECK_RESULT budget="));
    }
}

// AC-7: validate --all --result-json writes a schema-valid envelope with a record for every
// CHECK_RESULT line. The TIMINGS line is the only expected difference between runs.
#[test]
#[cfg(unix)]
fn validate_result_json_has_one_record_per_check_result_line_and_same_stdout() {
    let project = Project::new();
    let (fake, mesh) = stub_openscad(&project);
    fs::write(
        project.0.join("parts/rec_part.scad"),
        "// EXPECTED_BBOX: [1, 1, 1]\n// EXPECTED_THROUGH_HOLES: 0\ncube(1);\n",
    )
    .unwrap();
    // AC-R50.1: every record names the libs.lock hash; a comment-only lock pins no library.
    let lock = b"# no pinned libraries\n";
    fs::write(project.0.join("libs.lock"), lock).unwrap();
    let lock_sha = format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(lock));
    let out = project.0.join("result.json");
    let run = |extra: &[&std::ffi::OsStr]| {
        project
            .binary()
            .env("OPENSCAD", &fake)
            .env("FAKE_MESH", &mesh)
            .env("SCAD_NO_CACHE", "1")
            .args(["validate", "--all"])
            .args(extra)
            .output()
            .unwrap()
    };
    let plain = run(&[]);
    let flagged = run(&["--result-json".as_ref(), out.as_os_str()]);
    assert_eq!(plain.status.code(), flagged.status.code());
    assert_eq!(
        String::from_utf8_lossy(&plain.stdout)
            .lines()
            .filter(|line| !line.starts_with("TIMINGS: "))
            .collect::<Vec<_>>(),
        String::from_utf8_lossy(&flagged.stdout)
            .lines()
            .filter(|line| !line.starts_with("TIMINGS: "))
            .collect::<Vec<_>>()
    );
    let doc: Value = serde_json::from_slice(&fs::read(&out).unwrap()).unwrap();
    let schema: Value =
        serde_json::from_str(include_str!("../../../../schema/result.schema.json")).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    let errors: Vec<String> = validator.iter_errors(&doc).map(|e| e.to_string()).collect();
    assert!(errors.is_empty(), "{errors:?}");
    assert!(doc["timings"]["gates"].is_object());
    let stdout = String::from_utf8_lossy(&flagged.stdout);
    let lines: Vec<(&str, &str)> = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("CHECK_RESULT ")?.split_once('='))
        .collect();
    let records = doc["records"].as_array().unwrap();
    assert!(lines.len() > 10, "{stdout}");
    // A checker may write several records for one line (dimensions: one per axis), in line order.
    let mut groups: Vec<&str> = records.iter().filter_map(|r| r["check"].as_str()).collect();
    groups.dedup();
    let checks: Vec<&str> = lines.iter().map(|(check, _)| *check).collect();
    assert_eq!(groups, checks, "{doc:#}");
    for (check, status) in &lines {
        let record = records
            .iter()
            .find(|record| record["id"] == format!("validate {check}"))
            .unwrap_or_else(|| panic!("missing CHECK_RESULT record for {check}: {doc:#}"));
        let want = if *status == "SKIP" {
            "NOT_APPLICABLE"
        } else {
            status
        };
        assert_eq!(record["verdict"], want, "{record:#}");
    }
    for record in records {
        assert_eq!(
            record["environment"]["openscad"],
            "OpenSCAD version records-test"
        );
        assert_eq!(
            record["environment"]["libs_lock_sha256"], lock_sha,
            "{record:#}"
        );
        assert_eq!(record["environment"]["os"], std::env::consts::OS);
        assert_eq!(record["environment"]["arch"], std::env::consts::ARCH);
        assert!(record["verdict"].is_string() && record["evidence_class"].is_string());
        // #109 item 1: the binary version plus this build's identity, not the bare version.
        let version = record["checker_version"].as_str().unwrap();
        assert!(
            version.starts_with(concat!(env!("CARGO_PKG_VERSION"), "+")) && version.len() > 8,
            "{version}"
        );
    }
    let geometry = &records
        .iter()
        .find(|record| record["check"] == "dimensions")
        .unwrap()["derived_from"]["geometry"][0];
    assert_eq!(geometry["path"], "build/rec_part.stl", "{doc:#}");
    let dimensions: Vec<_> = records
        .iter()
        .filter(|r| r["check"] == "dimensions" && r["id"] != "validate dimensions")
        .collect();
    assert_eq!(dimensions.len(), 3, "{doc:#}");
    for r in dimensions {
        assert_eq!(r["evidence_class"], "BOUNDED", "{r:#}");
        // AC-R50.1: value with uncertainty, limit and the input geometry hash.
        assert!(r["measured"]["value"].is_f64(), "{r:#}");
        assert!(r["measured"]["limit"].is_f64(), "{r:#}");
        assert!(r["measured"]["uncertainty"].is_object(), "{r:#}");
        assert_eq!(
            r["derived_from"]["geometry"][0]["sha256"]
                .as_str()
                .map(str::len),
            Some(64),
            "{r:#}"
        );
        assert_eq!(
            r["derived_from"]["geometry"][0]["path"],
            "build/rec_part.stl"
        );
        assert_eq!(
            r["derived_from"]["requirement_source"]["name"],
            "parts/rec_part.scad"
        );
    }
    assert_eq!(doc["command"], "validate");
}

#[test]
#[cfg(unix)]
fn validate_reuses_render_and_per_checker_verdict_caches() {
    use std::os::unix::fs::PermissionsExt;
    let project = Project::new();
    let mesh = project.0.join("mesh.stl");
    let vertices = [
        [0., 0., 0.],
        [1., 0., 0.],
        [1., 1., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [1., 0., 1.],
        [1., 1., 1.],
        [0., 1., 1.],
    ];
    let faces = [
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
    ];
    let mut stl = String::from("solid cube\n");
    for face in faces {
        stl.push_str("facet normal 0 0 1\nouter loop\n");
        for index in face {
            let [x, y, z] = vertices[index];
            stl.push_str(&format!("vertex {x} {y} {z}\n"));
        }
        stl.push_str("endloop\nendfacet\n");
    }
    stl.push_str("endsolid cube\n");
    fs::write(&mesh, stl).unwrap();
    let fake = project.0.join("openscad-stub");
    fs::write(&fake, "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'OpenSCAD version cache-test'; exit 0; fi\nout=\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-o\" ]; then out=$2; shift 2; else shift; fi; done\ncase \"$out\" in *.csg) echo 'cube(1);' > \"$out\" ;; *) cp \"$FAKE_MESH\" \"$out\"; [ -n \"$FAKE_EDIT\" ] && echo 'W=3;' > \"$FAKE_EDIT\" ;; esac\nexit 0\n") .unwrap();
    let mut permissions = fs::metadata(&fake).unwrap().permissions();
    permissions.set_mode(0o700);
    fs::set_permissions(&fake, permissions).unwrap();
    fs::write(
        project.0.join("parts/cache_part.scad"),
        "// EXPECTED_BBOX: [1, 1, 1]\n// EXPECTED_THROUGH_HOLES: 0\ninclude <../dims.scad>\ncube(1);\n",
    )
    .unwrap();
    fs::write(project.0.join("dims.scad"), "W=1;\n").unwrap();
    let run = || {
        project
            .binary()
            .env("OPENSCAD", &fake)
            .env("FAKE_MESH", &mesh)
            .args(["validate", "--all"])
            .output()
            .unwrap()
    };
    let first = run();
    let first_out = String::from_utf8_lossy(&first.stdout);
    assert!(!first_out.contains("CACHED:"), "{first_out}");
    let second = run();
    let second_out = String::from_utf8_lossy(&second.stdout);
    assert_eq!(first.status.code(), second.status.code(), "{second_out}");
    assert!(
        second_out
            .contains("CACHED: build/cache_part.stl (inputs unchanged since its last render)"),
        "{second_out}"
    );
    assert!(
        second_out.contains("VERDICT CACHED: check_connectivity.py on build/cache_part.stl"),
        "{second_out}"
    );
    assert!(
        second_out.contains("render: 1 of 1 renders reused from cache"),
        "{second_out}"
    );
    fs::write(project.0.join("dims.scad"), "W=2;\n").unwrap();
    let include_edit = run();
    let include_out = String::from_utf8_lossy(&include_edit.stdout);
    assert!(!include_out.contains("CACHED:"), "{include_out}");
    assert!(
        include_out.contains("render: 0 of 1 renders reused from cache"),
        "{include_out}"
    );
    fs::remove_file(project.0.join("build/cache_part.stl")).unwrap();
    let deleted_stl = run();
    let deleted_out = String::from_utf8_lossy(&deleted_stl.stdout);
    assert!(
        !deleted_out.contains("CACHED: build/cache_part.stl"),
        "{deleted_out}"
    );
    // An include edited while OpenSCAD renders (W=4 -> W=3) must not store the mesh under the
    // key computed before the render: restoring W=4 has to render again.
    fs::write(project.0.join("dims.scad"), "W=4;\n").unwrap();
    let edited = project
        .binary()
        .env("OPENSCAD", &fake)
        .env("FAKE_MESH", &mesh)
        .env("FAKE_EDIT", project.0.join("dims.scad"))
        .args(["validate", "--all"])
        .output()
        .unwrap();
    let edited_out = String::from_utf8_lossy(&edited.stdout);
    assert!(
        !edited_out.contains("CACHED: build/cache_part.stl"),
        "{edited_out}"
    );
    fs::write(project.0.join("dims.scad"), "W=4;\n").unwrap();
    let restored = run();
    let restored_out = String::from_utf8_lossy(&restored.stdout);
    assert!(
        !restored_out.contains("CACHED: build/cache_part.stl"),
        "a render whose inputs changed mid-run was stored: {restored_out}"
    );
    let warm = run();
    let warm_out = String::from_utf8_lossy(&warm.stdout);
    assert!(
        warm_out.contains("VERDICT CACHED: check_connectivity.py on build/cache_part.stl"),
        "{warm_out}"
    );
    // A different OpenSCAD binary (new version banner, or same banner but other bytes) on a warm
    // cache must miss both the render and the verdict caches.
    for (name, banner) in [
        ("openscad-other-version", "OpenSCAD version cache-test-2"),
        ("openscad-same-banner", "OpenSCAD version cache-test"),
    ] {
        let other = project.0.join(name);
        let script = fs::read_to_string(&fake)
            .unwrap()
            .replace("OpenSCAD version cache-test", banner)
            + "# other build\n";
        fs::write(&other, script).unwrap();
        fs::set_permissions(&other, fs::Permissions::from_mode(0o700)).unwrap();
        let swapped = project
            .binary()
            .env("OPENSCAD", &other)
            .env("FAKE_MESH", &mesh)
            .args(["validate", "--all"])
            .output()
            .unwrap();
        let swapped_out = String::from_utf8_lossy(&swapped.stdout);
        assert!(!swapped_out.contains("CACHED:"), "{name}: {swapped_out}");
        assert!(
            swapped_out.contains("render: 0 of 1 renders reused from cache"),
            "{name}: {swapped_out}"
        );
    }
    // An edited `use<>` library reached through a called module is a miss end to end.
    fs::write(project.0.join("lib.scad"), "module body() { cube(1); }\n").unwrap();
    fs::write(
        project.0.join("parts/cache_part.scad"),
        "// EXPECTED_BBOX: [1, 1, 1]\n// EXPECTED_THROUGH_HOLES: 0\ninclude <../dims.scad>\nuse <../lib.scad>\nbody();\n",
    )
    .unwrap();
    run();
    let warm_use = run();
    let warm_use_out = String::from_utf8_lossy(&warm_use.stdout);
    assert!(
        warm_use_out.contains("render: 1 of 1 renders reused from cache"),
        "{warm_use_out}"
    );
    fs::write(project.0.join("lib.scad"), "module body() { cube(2); }\n").unwrap();
    let use_edit = run();
    let use_out = String::from_utf8_lossy(&use_edit.stdout);
    assert!(!use_out.contains("CACHED:"), "{use_out}");
    assert!(
        use_out.contains("render: 0 of 1 renders reused from cache"),
        "{use_out}"
    );
}

/// ASCII STL of an axis-aligned cube with edge `size`, outward winding.
#[cfg(unix)]
fn cube_stl(size: f64) -> String {
    let v = |i: usize| {
        let bits = [
            [0, 0, 0],
            [1, 0, 0],
            [1, 1, 0],
            [0, 1, 0],
            [0, 0, 1],
            [1, 0, 1],
            [1, 1, 1],
            [0, 1, 1],
        ][i];
        bits.map(|b| f64::from(b) * size)
    };
    let faces = [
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
    ];
    let mut stl = String::from("solid cube\n");
    for face in faces {
        stl.push_str("facet normal 0 0 1\nouter loop\n");
        for index in face {
            let [x, y, z] = v(index);
            stl.push_str(&format!("vertex {x} {y} {z}\n"));
        }
        stl.push_str("endloop\nendfacet\n");
    }
    stl + "endsolid cube\n"
}

// AC-R9.3: after a warm run that reuses verdicts, a changed input mesh or a changed OpenSCAD
// version makes the affected checks recompute: no render and no checker verdict is reused.
#[test]
#[cfg(unix)]
fn changed_input_mesh_or_openscad_version_reuses_no_cached_verdict() {
    use std::os::unix::fs::PermissionsExt;
    let project = Project::new();
    let mesh = project.0.join("mesh.stl");
    fs::write(&mesh, cube_stl(1.0)).unwrap();
    let fake = project.0.join("openscad-stub");
    fs::write(&fake, "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"OpenSCAD version $FAKE_VERSION\"; exit 0; fi\nout=\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-o\" ]; then out=$2; shift 2; else shift; fi; done\ncase \"$out\" in *.csg) echo 'cube(1);' > \"$out\" ;; *) cp \"$FAKE_MESH\" \"$out\" ;; esac\nexit 0\n").unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(
        project.0.join("parts/cache_part.scad"),
        "// EXPECTED_BBOX: [1, 1, 1]\n// EXPECTED_THROUGH_HOLES: 0\ncube(1);\n",
    )
    .unwrap();
    let run = |version: &str| {
        let output = project
            .binary()
            .env("OPENSCAD", &fake)
            .env("FAKE_MESH", &mesh)
            .env("FAKE_VERSION", version)
            .args(["validate", "--all"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let check_result = |out: &str, check: &str| {
        out.lines()
            .find_map(|line| line.strip_prefix(&format!("CHECK_RESULT {check}=")))
            .map(str::to_owned)
    };
    run("v1");
    let warm = run("v1");
    assert!(
        warm.contains("CACHED: build/cache_part.stl")
            && warm.contains("VERDICT CACHED: check_connectivity.py on build/cache_part.stl"),
        "control: an unchanged project must reuse: {warm}"
    );
    assert_eq!(
        check_result(&warm, "dimensions").as_deref(),
        Some("PASS"),
        "{warm}"
    );

    // Changed OpenSCAD version: the render is redone and no verdict comes from the cache.
    let new_tool = run("v2");
    assert!(!new_tool.contains("CACHED:"), "{new_tool}");
    assert!(
        new_tool.contains("render: 0 of 1 renders reused from cache"),
        "{new_tool}"
    );

    // Changed input mesh: the built STL is replaced by a 2 mm cube (and OpenSCAD now yields one).
    // The declared 1 mm bbox fails, so a reused dimensions PASS would be visible here.
    fs::write(&mesh, cube_stl(2.0)).unwrap();
    fs::write(project.0.join("build/cache_part.stl"), cube_stl(2.0)).unwrap();
    let new_mesh = run("v2");
    assert!(!new_mesh.contains("VERDICT CACHED"), "{new_mesh}");
    assert_eq!(
        check_result(&new_mesh, "dimensions").as_deref(),
        Some("FAIL"),
        "{new_mesh}"
    );
}

#[test]
#[cfg(unix)]
fn validate_uses_positioned_stls_for_fasteners_without_assembly() {
    let project = Project::new();
    fs::create_dir_all(project.0.join("build/positioned")).unwrap();
    fs::write(
        project.0.join("parts/blk.scad"),
        "// NO_BBOX: test block\n// NO_THROUGH_HOLES_CHECK: test block\n// NO_JOINT: test block\n// NO_RETENTION: test block\ncube(4);\n",
    )
    .unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/fixtures/fasteners_mount_unfastened_fail/fasteners.json");
    fs::copy(fixture, project.0.join("fasteners.json")).unwrap();
    // Both meshes are valid but sit well away from the declared screw path.
    let vertices = [
        [100., 100., 100.],
        [101., 100., 100.],
        [101., 101., 100.],
        [100., 101., 100.],
        [100., 100., 101.],
        [101., 100., 101.],
        [101., 101., 101.],
        [100., 101., 101.],
    ];
    let faces = [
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
    ];
    let mut stl = String::from("solid block\n");
    for face in faces {
        stl.push_str(" facet normal 0 0 1\n  outer loop\n");
        for index in face {
            let [x, y, z] = vertices[index];
            stl.push_str(&format!("   vertex {x} {y} {z}\n"));
        }
        stl.push_str("  endloop\n endfacet\n");
    }
    stl.push_str("endsolid block\n");
    fs::write(project.0.join("build/positioned/leg.stl"), &stl).unwrap();
    fs::write(project.0.join("build/positioned/plate.stl"), &stl).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let fake = project.0.join("openscad");
        fs::write(
            &fake,
            "#!/bin/sh\n[ \"$1\" = \"--version\" ] && { echo 'OpenSCAD version 2021.01'; exit 0; }\nout=\nwhile [ $# -gt 0 ]; do if [ \"$1\" = \"-o\" ]; then out=$2; shift 2; else shift; fi; done\ncase \"$out\" in *.csg) echo 'cube(1);' > \"$out\"; exit 0 ;; esac\nexit 1\n",
        )
        .unwrap();
        let mut permissions = fs::metadata(&fake).unwrap().permissions();
        permissions.set_mode(0o700);
        fs::set_permissions(&fake, permissions).unwrap();
    }

    let mut command = project.binary();
    command.args(["validate", "--all"]);
    #[cfg(unix)]
    command.env("OPENSCAD", project.0.join("openscad"));
    let output = command.output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stdout}\n{stderr}");
    assert!(
        stdout.contains("CHECK_RESULT fasteners=FAIL")
            && stdout.contains(
                "FAIL mount leg -> plate: no declared fastener goes through it into plate"
            ),
        "{stdout}\n{stderr}"
    );
}

#[cfg(unix)]
#[test]
fn validate_reports_cli_render_timeout_and_non_pass_exit() {
    use std::os::unix::fs::PermissionsExt;

    let project = Project::new();
    let fake = project.0.join("slow-openscad");
    fs::write(
        &fake,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'OpenSCAD version 2021.01'; exit 0; fi\nexec sleep 30\n",
    )
    .unwrap();
    let mut permissions = fs::metadata(&fake).unwrap().permissions();
    permissions.set_mode(0o700);
    fs::set_permissions(&fake, permissions).unwrap();
    fs::write(project.0.join("parts/slow.scad"), "cube(10);\n").unwrap();

    let output = project
        .binary()
        .env("OPENSCAD", &fake)
        .env("SCAD_RENDER_TIMEOUT_S", "1")
        .args(["validate", "--all"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stdout.contains("timed out after 1 seconds")
            || stderr.contains("timed out after 1 seconds"),
        "stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        output.status.code() == Some(1)
            && stdout.contains("CHECK_RESULT budget=INCONCLUSIVE")
            && stdout.contains("CHECK_RESULT render=FAIL"),
        "exit code: {:?}\n{stdout}\n{stderr}",
        output.status.code()
    );
}

fn verify_success(output: &Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    stdout.into_owned()
}

#[test]
fn single_receipt_records_only_the_target_and_its_includes() {
    if !openscad_available() {
        return;
    }
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let project = Project::new();
    for (name, source) in [
        ("params.scad", "size = 10;\n"),
        ("layout.scad", "LAYOUT = [];\n"),
        ("parts/other.scad", "cube(25);\n"),
        (
            "parts/shape.scad",
            "include <../params.scad>\n// EXPECTED_BBOX: [10, 10, 10]\n// NO_THROUGH_HOLES_CHECK: solid block\ncube(size);\n",
        ),
    ] {
        fs::write(project.0.join(name), source).unwrap();
    }
    let output = project
        .binary()
        .env("OPENSCAD", &openscad)
        .args(["validate", "parts/shape.scad"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("CHECK_RESULT dimensions=PASS"), "{stdout}");
    assert!(stdout.contains("CHECK_RESULT step=SKIP"), "{stdout}");
    let receipt = project.read_receipt();
    let mut keys: Vec<_> = receipt["sources"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    keys.sort();
    assert_eq!(keys, ["params.scad", "parts/shape.scad"]);
}

#[test]
fn example_gear_reduction_validates_in_a_path_with_spaces() {
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    if !openscad_available() {
        return;
    }
    if env::var_os("SCAD_TEST_BOSL2").is_none() {
        assert!(
            env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
            "SCAD_TEST_REQUIRE_TOOLS=1 but SCAD_TEST_BOSL2 is unavailable"
        );
        eprintln!("SKIP gear reduction: SCAD_TEST_BOSL2 unavailable");
        return;
    }
    let project = Project::named("Spaced gear example");
    let result_json = project.0.join("result.json");
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/gear_reduction");
    let sources = [
        "assembly.scad",
        "layout.scad",
        "params.scad",
        "parts/pinion.scad",
        "parts/spur.scad",
    ];
    for path in sources
        .into_iter()
        .chain(["behavior.json", "joints.json", "calculations.md"])
    {
        fs::copy(example.join(path), project.0.join(path)).unwrap();
    }
    let result = project
        .binary()
        .env("OPENSCAD", openscad)
        .args(["validate", "--all", "--result-json"])
        .arg(&result_json)
        .output()
        .unwrap();
    let stdout = verify_success(&result);
    for term in [
        "CHECK_RESULT analytic_bounds=PASS",
        "CHECK_RESULT dimensions=PASS",
        "CHECK_RESULT collisions=PASS",
        "CHECK_RESULT mechanics=PASS",
        "38.845 mm",
        "continuous conservative advancement: 1 pair(s)",
        "0.139 mm",
        "signed distance",
    ] {
        assert!(stdout.contains(term), "missing {term}: {stdout}");
    }
    let receipt = project.read_receipt();
    let source_hashes = receipt["sources"].as_object().unwrap();
    assert!(
        source_hashes.len() >= sources.len(),
        "receipt must include the rendered project sources and any resolved library files: {source_hashes:?}"
    );
    for path in sources {
        assert_eq!(source_hashes[path].as_str().unwrap().len(), 64);
    }
    let result: Value = serde_json::from_slice(&fs::read(result_json).unwrap()).unwrap();
    let contacts: Vec<_> = result["records"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|record| record["check"] == "joint-contact")
        .collect();
    assert!(!contacts.is_empty(), "{result:#}");
    assert!(contacts.iter().all(|record| {
        record["evidence_class"] == "MEASURED" && record["measured"]["value"].is_number()
    }));
}

#[test]
fn warm_gear_reduction_reuses_assembly_verdicts_and_preserves_records() {
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let has_version_banner =
        Command::new(&openscad)
            .arg("--version")
            .output()
            .is_ok_and(|output| {
                format!(
                    "{}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                )
                .contains("OpenSCAD")
            });
    if !has_version_banner || env::var_os("SCAD_TEST_BOSL2").is_none() {
        if env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() == Ok("1") {
            panic!("SCAD_TEST_REQUIRE_TOOLS=1 but OpenSCAD version banner or BOSL2 is unavailable");
        }
        eprintln!("SKIP assembly verdict cache: OpenSCAD version banner or BOSL2 unavailable");
        return;
    }
    let project = Project::named("gear-assembly-verdict-cache");
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/gear_reduction");
    for path in [
        "assembly.scad",
        "layout.scad",
        "params.scad",
        "parts/pinion.scad",
        "parts/spur.scad",
        "behavior.json",
        "joints.json",
        "calculations.md",
    ] {
        fs::copy(example.join(path), project.0.join(path)).unwrap();
    }
    let cold_json = project.0.join("cold.json");
    let cold = project
        .binary()
        .env("OPENSCAD", &openscad)
        .args(["validate", "--all", "--result-json"])
        .arg(&cold_json)
        .output()
        .unwrap();
    verify_success(&cold);
    let cold_result: Value = serde_json::from_slice(&fs::read(&cold_json).unwrap()).unwrap();

    let warm_json = project.0.join("warm.json");
    let warm = project
        .binary()
        .env("OPENSCAD", &openscad)
        .args(["validate", "--all", "--result-json"])
        .arg(&warm_json)
        .output()
        .unwrap();
    let warm_stdout = verify_success(&warm);
    for check in [
        "collisions",
        "contact_geometry",
        "assembly_sequence",
        "motion_sweep",
    ] {
        assert!(
            warm_stdout.contains(&format!("VERDICT CACHED: {check} (assembly)")),
            "warm run did not reuse {check}: {warm_stdout}"
        );
    }
    let warm_result: Value = serde_json::from_slice(&fs::read(warm_json).unwrap()).unwrap();
    assert_eq!(cold_result["records"], warm_result["records"]);
    // Writing a library pin reruns the sweep (it renders BOSL2 gears) but not the collision check.
    assert!(!project.0.join("libs.lock").exists());
    let lock = project
        .binary()
        .env("OPENSCAD", &openscad)
        .args(["env-gate", "--write-lock"])
        .output()
        .unwrap();
    verify_success(&lock);
    assert!(project.0.join("libs.lock").is_file());
    let relocked = project
        .binary()
        .env("OPENSCAD", &openscad)
        .args(["validate", "--all"])
        .output()
        .unwrap();
    let relocked_stdout = verify_success(&relocked);
    assert!(
        !relocked_stdout.contains("VERDICT CACHED: motion_sweep (assembly)"),
        "libs.lock change reused the sweep: {relocked_stdout}"
    );
    assert!(
        relocked_stdout.contains("VERDICT CACHED: collisions (assembly)"),
        "libs.lock change should not rerun collisions: {relocked_stdout}"
    );

    // A forged/stale key on every assembly entry must cause all four computations to rerun.
    let verdict_dir = project.0.join("build/.cache/verdict");
    for check in [
        "collisions",
        "contact_geometry",
        "assembly_sequence",
        "motion_sweep",
    ] {
        let entry = verdict_dir.join(format!("{check}_assembly.json"));
        let mut value: Value = serde_json::from_slice(&fs::read(&entry).unwrap()).unwrap();
        value["key"] = Value::String("attacker-controlled-wrong-key".into());
        fs::write(entry, serde_json::to_vec(&value).unwrap()).unwrap();
    }
    let rejected = project
        .binary()
        .env("OPENSCAD", &openscad)
        .args(["validate", "--all"])
        .output()
        .unwrap();
    let rejected_stdout = verify_success(&rejected);
    for check in [
        "collisions",
        "contact_geometry",
        "assembly_sequence",
        "motion_sweep",
    ] {
        assert!(
            !rejected_stdout.contains(&format!("VERDICT CACHED: {check} (assembly)")),
            "a stale {check} key was used: {rejected_stdout}"
        );
    }
}

/// #109 item 4: the motion sweep renders BOSL2 gears, so the resolved BOSL2 files are in its key.
#[test]
fn motion_sweep_cache_misses_when_the_resolved_bosl2_changes() {
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let home = env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let installed = env::var_os("OPENSCADPATH")
        .into_iter()
        .flat_map(|paths| env::split_paths(&paths).collect::<Vec<_>>())
        .chain([
            home.join("Documents/OpenSCAD/libraries"),
            home.join(".local/share/OpenSCAD/libraries"),
            PathBuf::from("/usr/share/openscad/libraries"),
        ])
        .map(|root| root.join("BOSL2"))
        .find(|dir| dir.join("gears.scad").is_file());
    let (Some(installed), Some(_)) = (installed, env::var_os("SCAD_TEST_BOSL2")) else {
        assert!(
            env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
            "SCAD_TEST_REQUIRE_TOOLS=1 but BOSL2 is unavailable"
        );
        eprintln!("SKIP motion BOSL2 identity: BOSL2 or SCAD_TEST_BOSL2 unavailable");
        return;
    };
    let project = Project::named("motion-bosl2-identity");
    let library = project.0.join("lib");
    fs::create_dir_all(library.join("BOSL2")).unwrap();
    for entry in fs::read_dir(&installed).unwrap().flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "scad") {
            fs::copy(&path, library.join("BOSL2").join(entry.file_name())).unwrap();
        }
    }
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/gear_reduction");
    for path in [
        "assembly.scad",
        "layout.scad",
        "params.scad",
        "parts/pinion.scad",
        "parts/spur.scad",
        "behavior.json",
        "joints.json",
        "calculations.md",
    ] {
        fs::copy(example.join(path), project.0.join(path)).unwrap();
    }
    let run = || {
        let output = project
            .binary()
            .env("OPENSCAD", &openscad)
            .env("OPENSCADPATH", &library)
            .args(["validate", "--all"])
            .output()
            .unwrap();
        verify_success(&output)
    };
    run();
    let warm = run();
    assert!(
        warm.contains("VERDICT CACHED: motion_sweep (assembly)"),
        "warm run did not reuse the sweep: {warm}"
    );
    let gears = library.join("BOSL2/gears.scad");
    let mut text = fs::read_to_string(&gears).unwrap();
    text.push_str("\n// local edit\n");
    fs::write(&gears, text).unwrap();
    let edited = run();
    assert!(
        !edited.contains("VERDICT CACHED: motion_sweep (assembly)"),
        "a changed BOSL2 gears.scad reused the sweep: {edited}"
    );
    assert!(
        edited.contains("VERDICT CACHED: collisions (assembly)"),
        "BOSL2 is no collisions input: {edited}"
    );
}

fn validate_snapshot(output: &Output, result_path: &Path) -> Value {
    assert!(
        output.status.code().is_some(),
        "validate process terminated: {output:?}"
    );
    serde_json::from_slice(&fs::read(result_path).unwrap()).unwrap()
}

fn changed_checks(
    before: &Value,
    after: &Value,
    before_stdout: &str,
    after_stdout: &str,
) -> std::collections::BTreeSet<String> {
    let statuses = |stdout: &str| -> std::collections::BTreeMap<String, String> {
        stdout
            .lines()
            .filter_map(|line| {
                let (check, verdict) = line.strip_prefix("CHECK_RESULT ")?.split_once('=')?;
                Some((check.to_owned(), verdict.to_owned()))
            })
            .collect()
    };
    let mut changed = std::collections::BTreeSet::new();
    let old_status = statuses(before_stdout);
    let new_status = statuses(after_stdout);
    for check in old_status.keys().chain(new_status.keys()) {
        if old_status.get(check) != new_status.get(check) {
            changed.insert(check.clone());
        }
    }
    let records_by_check = |doc: &Value| -> std::collections::BTreeMap<String, Vec<Value>> {
        let mut map: std::collections::BTreeMap<String, Vec<Value>> =
            std::collections::BTreeMap::new();
        if let Some(records) = doc["records"].as_array() {
            for record in records {
                if let Some(check) = record["check"].as_str() {
                    // Records carry the tool's id; validate runs these tools under other stage names.
                    let stage = match check {
                        "motion-sweep" => "mechanics",
                        "joint-graph" => "joints",
                        "joint-contact" => "joints",
                        "assembly-insertion" => "assembly_sequence",
                        other => other,
                    };
                    map.entry(stage.to_owned())
                        .or_default()
                        .push(record.clone());
                }
            }
        }
        map
    };
    let old_records = records_by_check(before);
    let new_records = records_by_check(after);
    for check in old_records.keys().chain(new_records.keys()) {
        if old_records.get(check) != new_records.get(check) {
            changed.insert(check.clone());
        }
    }
    changed
}

fn planned_checks(
    stdout: &str,
) -> (
    std::collections::BTreeSet<String>,
    std::collections::BTreeSet<String>,
) {
    let mut rerun = std::collections::BTreeSet::new();
    let mut reuse = std::collections::BTreeSet::new();
    for line in stdout.lines() {
        let Some(line) = line.strip_prefix("  ") else {
            continue;
        };
        if let Some(check) = line.strip_prefix("RERUN ") {
            rerun.insert(check.split_whitespace().next().unwrap().to_owned());
        } else if let Some(check) = line.strip_prefix("REUSE ") {
            reuse.insert(check.to_owned());
        }
    }
    (rerun, reuse)
}

fn soundness_holds(
    changed: &std::collections::BTreeSet<String>,
    rerun: &std::collections::BTreeSet<String>,
) -> bool {
    changed.is_subset(rerun)
}

fn rerun_set_from_input_maps(
    prior: &serde_json::Map<String, Value>,
    current: &serde_json::Map<String, Value>,
) -> std::collections::BTreeSet<String> {
    prior
        .keys()
        .chain(current.keys())
        .filter(|check| prior.get(*check) != current.get(*check))
        .cloned()
        .collect()
}

#[test]
fn since_plan_never_misses_changed_gear_reduction_checks() {
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    if !openscad_available() {
        return;
    }
    if env::var_os("SCAD_TEST_BOSL2").is_none() {
        assert!(
            env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
            "SCAD_TEST_REQUIRE_TOOLS=1 but SCAD_TEST_BOSL2 is unavailable"
        );
        eprintln!("SKIP incremental plan soundness test: SCAD_TEST_BOSL2 is missing");
        return;
    }
    let project = Project::named("incremental gear reduction");
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/gear_reduction");
    fn copy_tree(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let dest = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_tree(&entry.path(), &dest);
            } else {
                fs::copy(entry.path(), dest).unwrap();
            }
        }
    }
    copy_tree(&example, &project.0);
    fs::write(project.0.join("limits.lock"), "{\"limits_locked\":true}\n").unwrap();
    let baseline_result = project.0.join("baseline.json");
    let run_full = |result: &Path| {
        project
            .binary()
            .env("OPENSCAD", &openscad)
            .env("SCAD_NO_CACHE", "1")
            .args(["validate", "--all", "--result-json"])
            .arg(result)
            .output()
            .unwrap()
    };
    let baseline_output = run_full(&baseline_result);
    let baseline = validate_snapshot(&baseline_output, &baseline_result);
    let baseline_stdout = String::from_utf8_lossy(&baseline_output.stdout).into_owned();
    let edits = [
        (
            "parts/pinion.scad",
            "thickness=gear_thickness,",
            "thickness=gear_thickness+0.1,",
        ),
        ("joints.json", "0.05", "0.04"),
        ("limits.lock", "true", "true "),
    ];
    for (index, (relative, from, to)) in edits.into_iter().enumerate() {
        let path = project.0.join(relative);
        let original = fs::read(&path).unwrap();
        let original_text = String::from_utf8(original.clone()).unwrap();
        assert!(
            original_text.contains(from),
            "fixture no longer contains {from} in {relative}"
        );
        fs::write(&path, original_text.replacen(from, to, 1)).unwrap();
        let after_path = project.0.join(format!("after-{index}.json"));
        let after_output = run_full(&after_path);
        let after = validate_snapshot(&after_output, &after_path);
        let after_stdout = String::from_utf8_lossy(&after_output.stdout).into_owned();
        let changed = changed_checks(&baseline, &after, &baseline_stdout, &after_stdout);
        let plan_output = project
            .binary()
            .env("OPENSCAD", &openscad)
            .env("SCAD_NO_CACHE", "1")
            .args(["validate", "--all", "--since"])
            .arg(&baseline_result)
            .arg("--plan")
            .output()
            .unwrap();
        let plan_stdout = String::from_utf8_lossy(&plan_output.stdout).into_owned();
        let (rerun, _) = planned_checks(&plan_stdout);
        assert!(
            soundness_holds(&changed, &rerun),
            "edit {relative}: missed {:?}; plan was {plan_stdout}",
            changed.difference(&rerun).collect::<Vec<_>>()
        );

        // Negative control: if a changed input is absent from both per-check maps, the
        // planner reuses that check and this same soundness assertion detects the miss.
        let Some(changed_check) = changed.iter().next() else {
            fs::write(path, original).unwrap();
            continue;
        };
        let current_inputs = after["inputs"][changed_check].as_object().unwrap();
        let baseline_inputs = baseline["inputs"][changed_check].as_object().unwrap();
        let mut broken_old = baseline_inputs.clone();
        let mut broken_new = current_inputs.clone();
        let changed_input = broken_old
            .iter()
            .find_map(|(key, old_hash)| {
                (broken_new.get(key) != Some(old_hash)).then(|| key.clone())
            })
            .or_else(|| {
                broken_new
                    .keys()
                    .find(|key| !broken_old.contains_key(*key))
                    .cloned()
            })
            .expect("the edited fixture input must appear in this check's map");
        // Isolate this edited dependency and model the collector omitting it from both maps.
        // The plan then reuses this check, and the same soundness predicate must reject it.
        broken_old.retain(|key, _| key == &changed_input);
        broken_new.retain(|key, _| key == &changed_input);
        broken_old.remove(&changed_input);
        broken_new.remove(&changed_input);
        assert_eq!(
            broken_old, broken_new,
            "negative control should make the edited dependency invisible"
        );
        let mut negative_old = serde_json::Map::new();
        let mut negative_new = serde_json::Map::new();
        negative_old.insert(changed_check.clone(), Value::Object(broken_old));
        negative_new.insert(changed_check.clone(), Value::Object(broken_new));
        let negative_rerun = rerun_set_from_input_maps(&negative_old, &negative_new);
        let mut negative_changed = changed.clone();
        negative_changed.insert(changed_check.clone());
        assert!(
            !soundness_holds(&negative_changed, &negative_rerun),
            "negative control failed to expose omitted input for {changed_check}"
        );
        fs::write(path, original).unwrap();
    }
}

#[test]
fn shared_assembly_bounds_are_allowed_for_distinct_solid_geometry() {
    if !openscad_available() {
        return;
    }
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let project = Project::new();
    for (name, source) in [
        (
            "parts/housing.scad",
            "// NO_BBOX: test fixture\n// NO_THROUGH_HOLES_CHECK: test fixture\ncube(10);",
        ),
        (
            "parts/insert.scad",
            "// NO_BBOX: test fixture\n// NO_THROUGH_HOLES_CHECK: test fixture\ncube(2);",
        ),
    ] {
        fs::write(project.0.join(name), source).unwrap();
    }
    let scene = r#"
MODE = "assembly";
PART = "";
function requested(name) = MODE != "part" || PART == name;
if (requested("housing")) {
    difference() {
        cube(10);
        translate([2, 2, -1]) cube([6, 6, 12]);
    }
}
if (requested("insert")) translate([4, 4, 4]) cube(2);
"#;
    let assembly = project.0.join("assembly.scad");
    fs::write(&assembly, scene).unwrap();
    let validate = || {
        let output = project
            .binary()
            .env("OPENSCAD", &openscad)
            .args(["validate", "--all"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let report = validate();
    assert!(report.contains("CHECK_RESULT collisions=PASS"), "{report}");
    fs::write(
        &assembly,
        scene.replace(
            "if (requested(\"insert\"))",
            "if (requested(\"insert\") || PART == \"housing\")",
        ),
    )
    .unwrap();
    let report = validate();
    assert!(
        report.contains("MODE/PART switch did not take effect"),
        "{report}"
    );
    assert!(
        report.contains("CHECK_RESULT collisions=INCONCLUSIVE"),
        "{report}"
    );
}

#[test]
fn mixed_step_part_participates_in_placement_collision_and_source_freshness() {
    if !openscad_available() {
        return;
    }
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let project = Project::named("scad-native-Mišrus modelis");
    fs::write(
        project.0.join("params.scad"),
        "assert(10 > 0, \"positive test width\");\n",
    )
    .unwrap();
    verify_success(
        &project
            .binary()
            .args([
                "export-step",
                "--box-mm",
                "10",
                "10",
                "10",
                "--output",
                "parts/stock.step",
            ])
            .output()
            .unwrap(),
    );
    fs::write(
        project.0.join("parts/native.scad"),
        r#"
// STEP_SOURCE: stock.step
// EXPECTED_BBOX: [10, 10, 10]
// EXPECTED_THROUGH_HOLES: 0
module native() { import(str(SCAD_STEP_DIR, "/native.stl")); }
native();
"#,
    )
    .unwrap();
    fs::write(
        project.0.join("parts/block.scad"),
        r#"
// EXPECTED_BBOX: [10, 10, 10]
// EXPECTED_THROUGH_HOLES: 0
module block() { cube(10); }
block();
"#,
    )
    .unwrap();
    let assembly = r#"
use <parts/native.scad>
use <parts/block.scad>
MODE = "assembly";
PART = "";
if (MODE != "part" || PART == "native") native();
if (MODE != "part" || PART == "block") translate([12, 0, 0]) block();
"#;
    let assembly_path = project.0.join("assembly.scad");
    fs::write(&assembly_path, assembly).unwrap();
    let run = || {
        project
            .binary()
            .env("OPENSCAD", &openscad)
            .args(["validate", "--all"])
            .output()
            .unwrap()
    };
    let clear = run();
    let output = String::from_utf8_lossy(&clear.stdout);
    assert!(
        output.contains("CHECK_RESULT analytic_bounds=PASS"),
        "{output}"
    );
    assert!(
        output.contains("CHECK_RESULT step=PASS"),
        "{output}\n{}",
        String::from_utf8_lossy(&clear.stderr)
    );
    assert!(output.contains("CHECK_RESULT collisions=PASS"), "{output}");
    assert!(project.0.join("build/positioned/native.stl").is_file());
    assert!(project.read_receipt()["sources"]["parts/stock.step"].is_string());

    fs::write(&assembly_path, assembly.replace("[12, 0, 0]", "[9, 0, 0]")).unwrap();
    let overlap = run();
    let output = String::from_utf8_lossy(&overlap.stdout);
    assert!(output.contains("CHECK_RESULT step=PASS"), "{output}");
    assert!(output.contains("CHECK_RESULT collisions=FAIL"), "{output}");

    fs::remove_file(project.0.join("parts/stock.step")).unwrap();
    let missing = run();
    let output = String::from_utf8_lossy(&missing.stdout);
    assert!(output.contains("CHECK_RESULT step=FAIL"), "{output}");
    assert!(!output.contains("CHECK_RESULT collisions=PASS"), "{output}");
    assert!(!project.0.join("build/step/native.stl").exists());
    assert!(!project.0.join("build/positioned/native.stl").exists());
    assert!(project.read_receipt().get("rendered_stls").is_none());
}

#[test]
fn validate_shares_the_mesh_index_and_keeps_printability_advisory() {
    if !openscad_available() {
        return;
    }
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let project = Project::new();
    fs::write(
        project.0.join("parts/ring.scad"),
        r#"
// EXPECTED_BBOX: [20, 20, 20]
// EXPECTED_THROUGH_HOLES: 1
// EXPECTED_HOLE: [10, 10, 10, "Z", 6]
difference() {
    cube(20);
    translate([10, 10, -1]) cylinder(h=22, d=6, $fn=96);
}
"#,
    )
    .unwrap();
    fs::write(
        project.0.join("bores.json"),
        r#"[
{"name":"axial","part":"ring","start":[10,10,-1],"end":[10,10,21],"diameter":5.5}
]"#,
    )
    .unwrap();
    let measured = project
        .binary()
        .env("OPENSCAD", &openscad)
        .env("SCAD_GEOMETRY_STATS", "1")
        .args(["validate", "--all"])
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&measured.stdout);
    assert!(output.contains("CHECK_RESULT dimensions=PASS"), "{output}");
    assert!(output.contains("CHECK_RESULT features=PASS"), "{output}");
    assert!(
        output.contains("CHECK_RESULT connectivity=PASS"),
        "{output}"
    );
    assert!(
        output.contains("CHECK_RESULT bore_reachability=PASS"),
        "{output}"
    );
    assert!(
        output.contains("CHECK_RESULT printability=ADVISORY"),
        "{output}"
    );
    assert!(!output.contains("Build volume: part "), "{output}");
    let stats = output
        .lines()
        .find(|line| line.starts_with("GEOMETRY_STATS "))
        .expect("geometry stats");
    assert!(stats.ends_with("bvh_builds=1"), "{stats}");
    let default = project
        .binary()
        .env("OPENSCAD", &openscad)
        .args(["validate", "--all"])
        .output()
        .unwrap();
    let default_output = String::from_utf8_lossy(&default.stdout);
    assert!(
        !default_output.contains("GEOMETRY_STATS"),
        "{default_output}"
    );
    assert_eq!(
        output
            .lines()
            .filter(|line| line.starts_with("CHECK_RESULT "))
            .collect::<Vec<_>>(),
        default_output
            .lines()
            .filter(|line| line.starts_with("CHECK_RESULT "))
            .collect::<Vec<_>>()
    );
    assert_eq!(measured.status.code(), default.status.code());
}

#[test]
fn a_missing_positioned_part_prevents_collisions_from_passing() {
    if !openscad_available() {
        return;
    }
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let project = Project::new();
    for part in ["a", "b", "c"] {
        fs::write(
            project.0.join(format!("parts/{part}.scad")),
            "// EXPECTED_BBOX: [10, 10, 10]\n// NO_THROUGH_HOLES_CHECK: solid block\ncube(10);\n",
        )
        .unwrap();
    }
    fs::write(
        project.0.join("assembly.scad"),
        r#"MODE = "assembly";
PART = "";
if (MODE != "part" || PART == "a") cube(10);
if (MODE != "part" || PART == "b") translate([20, 0, 0]) cube(10);
if (MODE != "part") translate([40, 0, 0]) cube(10);
"#,
    )
    .unwrap();
    let output = project
        .binary()
        .env("OPENSCAD", &openscad)
        .args(["validate", "--all"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        project.0.join("build/positioned/a.stl").is_file(),
        "{stdout}"
    );
    assert!(
        project.0.join("build/positioned/b.stl").is_file(),
        "{stdout}"
    );
    assert!(
        stdout.contains("CHECK_RESULT collisions=INCONCLUSIVE"),
        "{stdout}"
    );
    assert!(!stdout.contains("CHECK_RESULT collisions=PASS"), "{stdout}");
    assert!(
        stdout.contains("positioned render failed or was empty for: c"),
        "{stdout}"
    );
}

#[test]
fn native_validation_renders_checks_and_preserves_a_signed_project_receipt() {
    if !openscad_available() {
        return;
    }
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let project = Project::new();
    let part = project.0.join("parts/test.part.scad");
    fs::write(&part, "// EXPECTED_BBOX: [10, 10, 10]\n// NO_THROUGH_HOLES_CHECK: solid block\n// NO_JOINT: independent coupon\n// NO_RETENTION: independent coupon\ncube(10);\n").unwrap();
    fs::write(project.0.join("fixture.json"), "{}").unwrap();
    fs::write(project.0.join("params.scad"), "fixture_size = 10;\n").unwrap();
    let all = project
        .binary()
        .env("OPENSCAD", &openscad)
        .args(["validate", "--all"])
        .output()
        .unwrap();
    let stdout = verify_success(&all);
    for line in [
        "CHECK_RESULT render=PASS",
        "CHECK_RESULT dimensions=PASS",
        "CHECK_RESULT connectivity=PASS",
        "COVERAGE:",
    ] {
        assert!(stdout.contains(line), "missing {line}: {stdout}");
    }
    assert!(!stdout.contains("CHECK_RESULT fea="), "{stdout}");
    assert!(project.0.join("build/test.part.stl").is_file());
    let original = project.read_receipt();
    assert_eq!(original["schema"], 2);
    assert_eq!(original["mode"], "--all");
    assert!(original["sources"]["parts/test.part.scad"].is_string());
    assert!(original["declarations"]["fixture.json"].is_string());
    assert_eq!(original["checks"]["dimensions"]["status"], "PASS");
    assert!(original["checks"]["dimensions"]["version"].is_string());

    let updated = fs::read_to_string(&part).unwrap() + "// edited after full validation\n";
    fs::write(&part, updated).unwrap();
    let single = project
        .binary()
        .env("OPENSCAD", &openscad)
        .args(["validate", "test.part"])
        .output()
        .unwrap();
    verify_success(&single);
    let receipt = project.read_receipt();
    assert_eq!(receipt["mode"], "--all");
    assert_eq!(receipt["last_single"]["mode"], "test.part");
    assert_eq!(receipt["last_single"]["schema"], 2);
    assert!(receipt["last_single"]["sources"]["params.scad"].is_string());
    assert_eq!(receipt["declarations"], original["declarations"]);
    assert_eq!(receipt["sources"], original["sources"]);
    assert_eq!(receipt["when"], original["when"]);
    assert_eq!(receipt["verdict"], original["verdict"]);
    let single_hash = &receipt["last_single"]["sources"]["parts/test.part.scad"];
    assert!(single_hash.is_string());
    assert_ne!(single_hash, &original["sources"]["parts/test.part.scad"]);
    let verified = project
        .binary()
        .args(["receipt-sign", "verify"])
        .arg(Path::new("build/.validation_state.json"))
        .output()
        .unwrap();
    verify_success(&verified);

    fs::write(
        project.0.join("rules.yaml"),
        r#"rules:
  - id: NATIVE
    rule: Part dimensions pass
    applies: always
    kind: auto
    gate: scad-check validate --all
    success_pattern: CHECK_RESULT dimensions=PASS
"#,
    )
    .unwrap();
    let rules = project
        .binary()
        .env("OPENSCAD", &openscad)
        .args(["check-rules", "--manifest", "rules.yaml"])
        .output()
        .unwrap();
    assert!(verify_success(&rules).contains("[PASS  ] NATIVE"));

    let unsigned = project
        .binary()
        .env("OPENSCAD", &openscad)
        .env("SCAD_RECEIPT_KEY", &project.0)
        .args(["validate", "--all"])
        .output()
        .unwrap();
    assert_eq!(unsigned.status.code(), Some(2));
    let stdout = String::from_utf8_lossy(&unsigned.stdout);
    assert!(
        stdout.contains("CHECK_RESULT receipt=INCONCLUSIVE") && stdout.contains("NOT VERIFIED:")
    );

    let wrong_dimensions = fs::read_to_string(&part)
        .unwrap()
        .replace("[10, 10, 10]", "[5, 10, 10]");
    fs::write(&part, wrong_dimensions).unwrap();
    let failed = project
        .binary()
        .env("OPENSCAD", &openscad)
        .args(["validate", "--all"])
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&failed.stdout);
    assert!(stdout.contains("CHECK_RESULT connectivity=PASS"));
    assert!(stdout.contains("CHECK_RESULT dimensions=FAIL"));
    assert_eq!(project.read_receipt()["verdict"], "FAIL");
}

#[test]
fn removing_the_assembly_invalidates_positioned_meshes_for_full_validation() {
    if !openscad_available() {
        return;
    }
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let project = Project::new();
    for part in ["a", "b"] {
        fs::write(
            project.0.join(format!("parts/{part}.scad")),
            "// EXPECTED_BBOX: [10, 10, 10]\n// NO_THROUGH_HOLES_CHECK: solid block\ncube(10);\n",
        )
        .unwrap();
    }
    let assembly = project.0.join("assembly.scad");
    fs::write(
        &assembly,
        r#"MODE = "assembly";
PART = "";
if (MODE != "part" || PART == "a") cube(10);
if (MODE != "part" || PART == "b") translate([20, 0, 0]) cube(10);
"#,
    )
    .unwrap();
    fs::write(
        project.0.join("relations.json"),
        r#"{"relations":[{"type":"parallel","parts":["a","b"],"normals":[[0,0,1],[0,0,1]]}]}"#,
    )
    .unwrap();
    let run = || {
        let output = project
            .binary()
            .env("OPENSCAD", &openscad)
            .args(["validate", "--all"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let before = run();
    assert!(before.contains("CHECK_RESULT relations=PASS"), "{before}");
    fs::remove_file(assembly).unwrap();
    fs::write(project.0.join("fasteners.json"), "[]").unwrap();
    fs::write(
        project.0.join("loads.json"),
        r#"{"cases":[{"type":"column","part":"a"}]}"#,
    )
    .unwrap();
    let after = run();
    for check in ["fasteners", "strength", "relations"] {
        assert!(
            after.contains(&format!("CHECK_RESULT {check}=INCONCLUSIVE")),
            "{after}"
        );
        assert!(
            !after.contains(&format!("CHECK_RESULT {check}=PASS")),
            "{after}"
        );
    }
    assert!(project.0.join("build/positioned/a.stl").is_file());
}

#[test]
fn behavior_detects_overlap_between_nested_non_joint_bodies() {
    if !openscad_available() {
        return;
    }
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let project = Project::new();
    fs::write(
        project.0.join("assembly.scad"),
        r#"PART = "";
if (PART == "shell") cube(10);
if (PART == "inner") translate([2, 2, 2]) cube(2);
if (PART == "link") {
  translate([10, 0, 0]) cube(1);
  translate([4, 2, 2]) cube(1);
}
"#,
    )
    .unwrap();
    fs::write(
        project.0.join("behavior.json"),
        r#"{
          "bodies":{
            "shell":{"render":[{"PART":"shell"}]},
            "inner":{"render":[{"PART":"inner"}]},
            "link":{"render":[{"PART":"link"}]}
          },
          "joints":[
            {"a":"shell","b":"link","max_gap":0,"max_overlap_mm3":1,"derivation":"fixture"},
            {"a":"inner","b":"link","max_gap":0}
          ]
        }"#,
    )
    .unwrap();
    let output = project
        .binary()
        .env("OPENSCAD", &openscad)
        .args(["check-behavior"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("shell <-> inner: interfere 8.00 mm3"),
        "{stdout}"
    );
}

#[test]
fn rejected_intersection_blocks_static_and_motion_clearance() {
    fn write_tetrahedron(path: &Path, origin: f64, size: f64, reversed: bool) {
        let mut bytes = vec![0; 80];
        bytes.extend(4_u32.to_le_bytes());
        let mut vertices = [[origin; 3]; 4];
        for axis in 0..3 {
            vertices[axis + 1][axis] += size;
        }
        for mut face in [[0, 2, 1], [3, 0, 1], [3, 1, 2], [3, 2, 0]] {
            if reversed {
                face.swap(1, 2);
            }
            bytes.extend([0; 12]);
            for index in face {
                for coordinate in vertices[index] {
                    bytes.extend((coordinate as f32).to_le_bytes());
                }
            }
            bytes.extend([0; 2]);
        }
        fs::write(path, bytes).unwrap();
    }

    let project = Project::new();
    let outer = project.0.join("outer.stl");
    write_tetrahedron(&outer, 0.0, 10.0, true);
    write_tetrahedron(&project.0.join("inner.stl"), 1.0, 1.0, false);
    fs::write(
        project.0.join("joints.json"),
        r#"{"motion":[{"id":"slide","range_deg":[0,0],"drivers":[{"part":"inner","type":"prismatic","axis":[1,0,0]}]}],"static":["outer"]}"#,
    )
    .unwrap();
    let static_check = || {
        project
            .binary()
            .args(["check-collisions", "outer.stl", "inner.stl"])
            .output()
            .unwrap()
    };
    let motion_check = || {
        project
            .binary()
            .args([
                "motion-sweep",
                "--joints",
                "joints.json",
                "--json",
                "motion.json",
                "outer.stl",
                "inner.stl",
            ])
            .output()
            .unwrap()
    };

    let result = static_check();
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert_eq!(result.status.code(), Some(2), "{stdout}");
    assert!(stdout.contains("UNVERIFIED overlap"), "{stdout}");
    let result = motion_check();
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert_eq!(result.status.code(), Some(2), "{stdout}");
    assert!(
        stdout.contains("INCONCLUSIVE: motion 'slide' at t=0.00"),
        "{stdout}"
    );
    let report: Value =
        serde_json::from_slice(&fs::read(project.0.join("motion.json")).unwrap()).unwrap();
    assert_eq!(report["pass"], false);
    assert_eq!(report["motions"][0]["status"], "INCONCLUSIVE");

    write_tetrahedron(&outer, 0.0, 10.0, false);
    assert_eq!(static_check().status.code(), Some(3));
    assert_eq!(motion_check().status.code(), Some(3));
}

#[test]
fn bore_rule_requires_current_sources_declarations_and_signed_stls() {
    if !openscad_available() {
        return;
    }
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let project = Project::new();
    let source = project.0.join("parts/part.scad");
    let declaration = project.0.join("bores.json");
    let stl = project.0.join("geometry/part.stl");
    let part = r#"// EXPECTED_BBOX: [20, 20, 20]
// EXPECTED_THROUGH_HOLES: 1
difference() {
  cube([20,20,20]);
  translate([-1,10,10]) rotate([0,90,0]) cylinder(d=8,h=22,$fn=64);
}
"#;
    let bores = r#"[{"name":"bore","part":"part","start":[-5,10,10],"end":[18,10,10]}]"#;
    fs::write(&source, part).unwrap();
    fs::write(&declaration, bores).unwrap();
    fs::write(
        project.0.join("bore-rules.yaml"),
        r#"rules:
  - id: BORE
    rule: Bore is open
    applies: file_exists:bores.json
    kind: auto
    gate: "scad-check check-bore-reachability --bores {project_dir}/bores.json {project_dir}/build/*.stl"
"#,
    )
    .unwrap();
    let run = |args: &[&str]| {
        project
            .binary()
            .env("OPENSCAD", &openscad)
            .env("BUILD_DIR", "geometry")
            .args(args)
            .output()
            .unwrap()
    };
    let validate = || run(&["validate", "--all"]);
    let rules = || run(&["check-rules", "--manifest", "bore-rules.yaml"]);
    let assert_unverified = |expected: &str| {
        let output = rules();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(3), "{stdout}");
        assert!(stdout.contains("[INCONC] BORE"), "{stdout}");
        assert!(stdout.contains(expected), "{stdout}");
    };

    assert_unverified("no validation artifacts");
    validate();
    assert!(verify_success(&rules()).contains("[PASS  ] BORE"));
    fs::write(
        project.0.join("geometry/old.stl"),
        "invalid unused artifact",
    )
    .unwrap();
    assert!(verify_success(&rules()).contains("[PASS  ] BORE"));

    let mesh = fs::read(&stl).unwrap();
    fs::write(&stl, [mesh.as_slice(), b"changed"].concat()).unwrap();
    assert_unverified("an STL changed or disappeared");
    fs::write(&stl, mesh).unwrap();
    fs::write(&declaration, format!("{bores}\n")).unwrap();
    assert_unverified("project declarations changed");
    fs::write(&declaration, bores).unwrap();

    fs::write(&source, format!("{part}// edited source\n")).unwrap();
    assert_unverified("SCAD sources changed");
    run(&["validate", "part"]);
    assert_unverified("SCAD sources changed");
    validate();
    assert!(verify_success(&rules()).contains("[PASS  ] BORE"));
}

#[test]
fn bore_diameter_rejects_an_obstruction_between_probe_rays() {
    if !openscad_available() {
        return;
    }
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let project = Project::new();
    let source = project.0.join("part.scad");
    let declaration = project.0.join("bores.json");
    let base = r#"difference() {
  translate([-10,-10,0]) cube([20,20,20]);
  translate([0,0,-1]) cylinder(r=5.1,h=22,$fn=128);
}
"#;
    fs::write(
        declaration,
        r#"[{"name":"bore","part":"part","start":[0,0,-2],"end":[0,0,18],"diameter":10}]"#,
    )
    .unwrap();
    let measure = |scad: &str| {
        fs::write(&source, scad).unwrap();
        let render = Command::new(&openscad)
            .current_dir(&project.0)
            .args(["--backend=Manifold", "-o", "part.stl", "part.scad"])
            .output()
            .unwrap();
        assert!(
            render.status.success(),
            "{}",
            String::from_utf8_lossy(&render.stderr)
        );
        project
            .binary()
            .args([
                "check-bore-reachability",
                "--bores",
                "bores.json",
                "part.stl",
            ])
            .output()
            .unwrap()
    };
    verify_success(&measure(base));
    let rib = format!("{base}rotate([0,0,11.25]) translate([4.75,-0.10,7]) cube([1,0.2,1]);\n");
    let output = measure(&rib);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(3), "{stdout}");
    assert!(
        stdout.contains("3D gauge of declared diameter 10 mm intersects")
            && stdout.contains("mm^3 of material between the probe rays"),
        "{stdout}"
    );
}

#[test]
fn validation_does_not_use_stale_weld_meshes() {
    if !openscad_available() {
        return;
    }
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let project = Project::new();
    fs::write(
        project.0.join("parts/current.scad"),
        "// EXPECTED_BBOX: [10, 10, 10]\n// NO_THROUGH_HOLES_CHECK: solid block\ncube(10);\n",
    )
    .unwrap();
    fs::create_dir(project.0.join("build")).unwrap();
    fs::write(project.0.join("build/stale.stl"), "old invalid STL").unwrap();
    fs::write(
        project.0.join("dfm.json"),
        r#"{"parts":{"joint":{"process":"weld","parts":["stale"],"point":[0,0,0],"torch_dir":[0,0,1],"torch_diameter_mm":2,"torch_length_mm":10,"standoff_mm":1}}}"#,
    )
    .unwrap();
    let result = project
        .binary()
        .env("OPENSCAD", openscad)
        .args(["validate", "--all"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert_eq!(result.status.code(), Some(2), "{stdout}");
    assert!(stdout.contains("CHECK_RESULT dfm=INCONCLUSIVE"), "{stdout}");
    assert!(
        stdout.contains("stale.stl was rendered by this run"),
        "{stdout}"
    );
}

#[test]
fn missing_openscad_exits_before_writing_a_receipt() {
    let project = Project::new();
    let output = project
        .binary()
        .env("OPENSCAD", project.0.join("nonexistent-openscad"))
        .args(["validate", "--all"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(5));
    assert!(String::from_utf8_lossy(&output.stdout).contains("CHECK_RESULT env=FAIL"));
    assert!(!project.0.join("build/.validation_state.json").exists());
}

/// AGENTS.md points new projects at examples/minimal_fit; this keeps it clean and proves each rule AGENTS.md
/// states is load-bearing (dropping any one of them makes validate fail).
#[test]
fn example_minimal_fit_is_clean_and_each_agents_md_rule_is_load_bearing() {
    if !openscad_available() {
        return;
    }
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/minimal_fit");
    let files = [
        "params.scad",
        "assembly.scad",
        "joints.json",
        "behavior.json",
        "parts/peg.scad",
        "parts/hole.scad",
    ];
    // (rule, file, from, to): None for `from` deletes the file.
    let run = |mutation: Option<(&str, Option<&str>, &str)>| {
        let project = Project::named("minimal-fit");
        for path in files {
            fs::copy(example.join(path), project.0.join(path)).unwrap();
        }
        if let Some((path, from, to)) = mutation {
            let target = project.0.join(path);
            match from {
                Some(from) => {
                    let text = fs::read_to_string(&target).unwrap();
                    assert!(text.contains(from), "{path} lacks {from:?}");
                    fs::write(&target, text.replacen(from, to, 1)).unwrap();
                }
                None => fs::remove_file(&target).unwrap(),
            }
        }
        let out = project
            .binary()
            .env("OPENSCAD", &openscad)
            .env("SCAD_NO_CACHE", "1")
            .args(["validate", "--all"])
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    };
    let (code, stdout) = run(None);
    assert_eq!(code, Some(0), "{stdout}");
    assert!(stdout.contains(", 0 failed,"), "{stdout}");
    assert!(stdout.contains("CHECK_RESULT fits=PASS"), "{stdout}");
    for (rule, mutation, failing) in [
        (
            "a part file renders on its own",
            ("parts/peg.scad", Some("\npeg();"), ""),
            "render=FAIL",
        ),
        (
            "retention is declared",
            ("parts/peg.scad", Some("// NO_RETENTION"), "// retention"),
            "joints=FAIL",
        ),
        (
            "two printable parts need behavior.json",
            ("behavior.json", None, ""),
            "behavior=FAIL",
        ),
        (
            "size checks are declared",
            ("parts/peg.scad", Some("// NO_BBOX"), "// bbox"),
            "declarations=FAIL",
        ),
        // clearance_mm is diametral: a radial reading (gap = clearance) doubles the measured clearance.
        (
            "clearance_mm is diametral",
            ("params.scad", Some("0.25"), "0.50"),
            "fits=FAIL",
        ),
    ] {
        let (code, stdout) = run(Some(mutation));
        assert_ne!(code, Some(0), "{rule}: {stdout}");
        assert!(
            stdout.contains(&format!("CHECK_RESULT {failing}")),
            "{rule}: {stdout}"
        );
    }
}

#[test]
fn h3_cache_attacks_recompute_after_a_changed_declaration_mesh_or_tool() {
    // AC-R7.2 / AC-R9.2: each H3 script edits one input after a warm, cached run and requires a
    // fresh verdict (declaration, include chain, -D value, cached mesh swap, OpenSCAD binary).
    if !openscad_available() {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures");
    for fixture in [
        "cache_attack_declaration",
        "cache_attack_include_chain",
        "cache_attack_define",
        "cache_attack_corrupt_entry",
        "cache_attack_openscad_binary",
    ] {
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

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn every_example_passes_the_joint_overlap_rule_with_default_or_derived_limits() {
    // AC-R54.2: each examples/* project with behavior.json passes check-behavior's joint-overlap
    // rule; a declared max_overlap_mm3 above the 0.01 mm3 default must carry a derivation.
    if !openscad_available() {
        return;
    }
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples");
    let behavior = |dir: &Path| {
        let out = Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .current_dir(dir)
            .arg("check-behavior")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        (out.status.code(), text)
    };
    let mut checked = 0;
    for entry in fs::read_dir(&examples).unwrap().flatten() {
        let file = entry.path().join("behavior.json");
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        let doc: Value = serde_json::from_str(&text).unwrap();
        for joint in doc["joints"].as_array().unwrap() {
            if let Some(limit) = joint.get("max_overlap_mm3") {
                let limit = limit.as_f64().unwrap();
                assert!(limit >= 0.0, "{}: {joint}", file.display());
                assert!(
                    limit <= 0.01
                        || joint["derivation"]
                            .as_str()
                            .is_some_and(|d| !d.trim().is_empty()),
                    "{}: underived {joint}",
                    file.display()
                );
            }
        }
        let project = Project::named("example-overlap");
        copy_tree(&entry.path(), &project.0);
        let (code, out) = behavior(&project.0);
        assert_eq!(code, Some(0), "{}: {out}", entry.path().display());
        assert!(
            out.contains("MOVES: PASS") && !out.contains("interpenetrate"),
            "{out}"
        );
        checked += 1;
    }
    assert!(checked >= 2, "only {checked} examples have behavior.json");
    // Failure paths on minimal_fit: an oversize peg interpenetrates; an underived limit is a usage error.
    let project = Project::named("example-overlap-neg");
    copy_tree(&examples.join("minimal_fit"), &project.0);
    fs::write(project.0.join("params.scad"), "fit_gap = -0.5;\n").unwrap();
    let (code, out) = behavior(&project.0);
    assert_ne!(code, Some(0), "{out}");
    assert!(out.contains("interpenetrate"), "{out}");
    fs::write(project.0.join("params.scad"), "fit_gap = 0.25;\n").unwrap();
    let path = project.0.join("behavior.json");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        text.replacen(
            "\"max_gap\":0.3",
            "\"max_gap\":0.3,\"max_overlap_mm3\":5",
            1,
        ),
    )
    .unwrap();
    let (code, out) = behavior(&project.0);
    assert_eq!(code, Some(4), "{out}");
    assert!(out.contains("derivation"), "{out}");
}
