#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Command;

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(args)
        .output()
        .expect("run scad-check")
}

fn tube(outer: f64, inner: Option<f64>, n: usize) -> scad_mesh::Mesh {
    let radii: Vec<f64> = inner.map_or_else(|| vec![outer], |r| vec![outer, r]);
    let rings = radii.len();
    let mut vertices = Vec::new();
    for z in [0.0, 10.0] {
        for radius in &radii {
            for i in 0..n {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                vertices.push([radius * a.cos(), radius * a.sin(), z]);
            }
        }
    }
    let mut faces = Vec::new();
    for ring in 0..rings {
        for i in 0..n {
            let j = (i + 1) % n;
            let idx = |level: usize, k: usize| {
                u32::try_from(level * rings * n + ring * n + k).unwrap_or(0)
            };
            faces.extend([
                [idx(0, i), idx(0, j), idx(1, j)],
                [idx(0, i), idx(1, j), idx(1, i)],
            ]);
        }
    }
    scad_mesh::Mesh { vertices, faces }
}

#[test]
fn clap_usage_exit_codes_match_contract() {
    assert_eq!(run(&["--help"]).status.code(), Some(0));
    assert_eq!(run(&["--version"]).status.code(), Some(0));
    assert_eq!(run(&["--unknown-flag"]).status.code(), Some(4));
    assert_eq!(run(&[]).status.code(), Some(4));
}

#[test]
fn result_json_is_written_for_every_verdict_and_leaves_stdout_unchanged() {
    let dir = std::env::temp_dir().join(format!("scad-result-json-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("r.json");
    let dir_s = dir.to_str().unwrap();
    let out_s = out.to_str().unwrap();
    for args in [vec!["check-fits", "--project-dir", dir_s], vec!["version"]] {
        let plain = run(&args);
        let mut flagged_args = args.clone();
        flagged_args.extend(["--result-json", out_s]);
        let flagged = run(&flagged_args);
        assert_eq!(plain.stdout, flagged.stdout, "{args:?}");
        assert_eq!(plain.status.code(), flagged.status.code(), "{args:?}");
        let doc: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
        assert_eq!(doc["schema_version"], "1.3");
        assert_eq!(doc["command"], args[0]);
        assert_eq!(doc["exit_code"], plain.status.code().unwrap());
        assert!(doc["records"].is_array());
        std::fs::remove_file(&out).unwrap();
    }
    // check-fits with no positioned STLs is not checked: INCONCLUSIVE, exit 2.
    let skipped = run(&["--result-json", out_s, "check-fits", "--project-dir", dir_s]);
    assert_eq!(skipped.status.code(), Some(2));
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(doc["verdict"], "INCONCLUSIVE");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unwritable_result_json_path_is_a_usage_error() {
    let missing =
        std::env::temp_dir().join(format!("scad-no-such-dir-{}/r.json", std::process::id()));
    let output = run(&["version", "--result-json", missing.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--result-json"));
}

#[test]
fn explicitly_missing_check_fits_paths_are_usage_errors() {
    let dir = std::env::temp_dir().join(format!(
        "scad-missing-fit-paths-{}",
        scad_core::unique_suffix()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let missing = dir.join("absent.json");
    assert_eq!(
        run(&[
            "check-fits",
            "--project-dir",
            dir.to_str().unwrap(),
            "--joints",
            missing.to_str().unwrap()
        ])
        .status
        .code(),
        Some(4)
    );
    assert_eq!(
        run(&[
            "check-fits",
            "--project-dir",
            dir.to_str().unwrap(),
            "--positioned",
            missing.to_str().unwrap()
        ])
        .status
        .code(),
        Some(4)
    );
    // A missing implicit project default keeps the historical no-fits exit code.
    std::fs::create_dir_all(dir.join("build/positioned")).unwrap();
    let mesh = scad_mesh::Mesh {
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
    };
    scad_mesh::write_stl(
        &mut std::fs::File::create(dir.join("build/positioned/peg.stl")).unwrap(),
        &mesh,
    )
    .unwrap();
    assert_eq!(
        run(&["check-fits", "--project-dir", dir.to_str().unwrap()])
            .status
            .code(),
        Some(2)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn check_fits_hollow_peg_cli_exit_is_three() {
    let dir = std::env::temp_dir().join(format!(
        "scad-fit-hollow-cli-{}",
        scad_core::unique_suffix()
    ));
    let positioned = dir.join("build/positioned");
    std::fs::create_dir_all(&positioned).unwrap();
    for (name, mesh) in [
        ("hole", tube(20.0, Some(11.1), 96)),
        ("peg", tube(12.0, Some(11.0), 96)),
    ] {
        scad_mesh::write_stl(
            &mut std::fs::File::create(positioned.join(format!("{name}.stl"))).unwrap(),
            &mesh,
        )
        .unwrap();
    }
    std::fs::write(dir.join("joints.json"), r#"{"contacts":[{"pair":["peg","hole"],"fit":{"peg":"peg","hole":"hole","clearance_mm":0.2,"axis":[0,0,1],"at":[0,0,5]}}]}"#).unwrap();
    assert_eq!(
        run(&["check-fits", "--project-dir", dir.to_str().unwrap()])
            .status
            .code(),
        Some(3)
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn explicit_assembly_positioned_path_and_fit_without_pair_are_usage_errors() {
    let dir = std::env::temp_dir().join(format!(
        "scad-explicit-usage-{}",
        scad_core::unique_suffix()
    ));
    std::fs::create_dir_all(dir.join("build/positioned")).unwrap();
    let mesh = scad_mesh::Mesh {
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
    };
    scad_mesh::write_stl(
        &mut std::fs::File::create(dir.join("build/positioned/peg.stl")).unwrap(),
        &mesh,
    )
    .unwrap();
    let missing = dir.join("build/positoned");
    assert_eq!(
        run(&[
            "check-assembly-sequence",
            "--project-dir",
            dir.to_str().unwrap(),
            "--positioned",
            missing.to_str().unwrap()
        ])
        .status
        .code(),
        Some(4)
    );
    std::fs::write(
        dir.join("joints.json"),
        r#"{"contacts":[{"fit":{"peg":"peg","hole":"hole"}}]}"#,
    )
    .unwrap();
    assert_eq!(
        run(&[
            "check-fits",
            "--project-dir",
            dir.to_str().unwrap(),
            "--joints",
            dir.join("joints.json").to_str().unwrap()
        ])
        .status
        .code(),
        Some(4)
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn printability_wall_subsampling_reaches_inconclusive_exit() {
    let dir = std::env::temp_dir().join(format!(
        "scad-wall-subsample-{}",
        scad_core::unique_suffix()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let stl = dir.join("cube.stl");
    let mesh = scad_mesh::Mesh {
        vertices: vec![
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [10.0, 10.0, 0.0],
            [0.0, 10.0, 0.0],
            [0.0, 0.0, 10.0],
            [10.0, 0.0, 10.0],
            [10.0, 10.0, 10.0],
            [0.0, 10.0, 10.0],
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
    let mut file = std::fs::File::create(&stl).unwrap();
    scad_mesh::write_stl(&mut file, &mesh).unwrap();
    let output = run(&[
        "check-printability",
        "--stl",
        stl.to_str().unwrap(),
        "--min-wall",
        "0.1",
        "--wall-samples",
        "1",
    ]);
    assert_eq!(
        output.status.code(),
        Some(5),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    std::fs::remove_dir_all(dir).unwrap();
}

// G2: stl-extent (argv bypass) accepts --result-json; data.extents carries the numbers, stdout
// stays byte-identical, and a partial failure keeps the files measured before it.
#[test]
fn stl_extent_result_json_has_extents_and_same_stdout() {
    let dir = std::env::temp_dir().join(format!("scad-stl-extent-json-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let stl = dir.join("tri.stl");
    std::fs::write(
        &stl,
        "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 2 0 0\nvertex 0 3 4\nendloop\nendfacet\nendsolid t\n",
    )
    .unwrap();
    let out = dir.join("r.json");
    let (stl_s, out_s) = (stl.to_str().unwrap(), out.to_str().unwrap());
    let plain = run(&["stl-extent", stl_s]);
    let flagged = run(&["stl-extent", stl_s, "--result-json", out_s]);
    assert_eq!(plain.stdout, flagged.stdout);
    assert_eq!(plain.status.code(), Some(0));
    assert_eq!(flagged.status.code(), Some(0));
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../../../schema/result.schema.json")).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    assert!(validator.is_valid(&doc), "{doc:#}");
    assert_eq!(doc["command"], "stl-extent");
    assert_eq!(doc["verdict"], "PASS");
    let e = &doc["data"]["extents"][0];
    assert_eq!(
        (
            e["path"].as_str(),
            e["x"].as_f64(),
            e["y"].as_f64(),
            e["z"].as_f64()
        ),
        (Some(stl_s), Some(2.0), Some(3.0), Some(4.0))
    );
    // `=` form, then a missing second file: FAIL exit 3 with the first file's extents kept.
    let missing = dir.join("missing.stl");
    let failed = run(&[
        "stl-extent",
        &format!("--result-json={out_s}"),
        stl_s,
        missing.to_str().unwrap(),
    ]);
    assert_eq!(failed.status.code(), Some(3));
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(doc["verdict"], "FAIL");
    assert_eq!(doc["data"]["extents"].as_array().map(Vec::len), Some(1));
    // Commands without measurements carry no data key.
    run(&["version", "--result-json", out_s]);
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert!(doc.get("data").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn orient_print_bed_and_best_axis_round_trip_through_check_printability() {
    let stl = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../scad-mesh/tests/fixtures/rounded_pocket_plate.stl"
    );
    // The 40 x 30 x 8 mm plate fits no orientation on a 10 mm bed: every candidate FAILs.
    assert_eq!(
        run(&["orient-print", "--stl", stl, "--bed", "10,10,10"])
            .status
            .code(),
        Some(3)
    );
    assert_eq!(
        run(&["orient-print", "--stl", stl, "--bed", "10,10"])
            .status
            .code(),
        Some(4)
    );
    assert_eq!(
        run(&["orient-print", "--stl", stl, "--profile", "nope"])
            .status
            .code(),
        Some(4)
    );
    let found = run(&["orient-print", "--stl", stl, "--bed", "100,100,100"]);
    assert_eq!(found.status.code(), Some(0));
    let stdout = String::from_utf8(found.stdout).unwrap();
    let axis = stdout
        .lines()
        .find_map(|line| line.strip_prefix("BEST "))
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap();
    let again = run(&[
        "check-printability",
        "--stl",
        stl,
        axis,
        "--profile",
        "fdm_generic",
        "--bed",
        "100",
        "100",
        "100",
    ]);
    assert_eq!(again.status.code(), Some(0), "{axis}");
}
