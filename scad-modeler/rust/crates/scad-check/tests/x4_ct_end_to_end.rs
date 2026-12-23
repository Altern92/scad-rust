#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

#[test]
fn nist_ammt_x4_surface_registers_and_compares_to_cad() {
    // The dataset is opt-in data, not a tool: ci-full's X4 step sets SCAD_X4_DIR; plain REQUIRE_TOOLS runs skip.
    let Some(data_dir) = std::env::var_os("SCAD_X4_DIR").map(PathBuf::from) else {
        eprintln!("SKIP NIST AMMT X4 end-to-end: SCAD_X4_DIR is unset");
        return;
    };
    let cad = data_dir.join("OverhangPart_9x5x5mm.STL");
    let surface = data_dir.join("surface/OverhangPartX4 Part1 Surface_cleaned.stl");
    if !cad.is_file() || !surface.is_file() {
        skip_unavailable("NIST AMMT X4 meshes are missing; run bench/x4/fetch.sh")
            .unwrap_or_else(|error| panic!("{error}"));
        return;
    }
    let scratch = std::env::temp_dir().join(format!("x4-ct-e2e-{}", std::process::id()));
    fs::create_dir_all(&scratch).unwrap();
    let ingest_record = scratch.join("ingest.json");
    let register_record = scratch.join("register.json");
    let deviation_record = scratch.join("deviation.json");
    let conformance_record = scratch.join("conformance.json");
    let sidecar = scratch.join("deviation.ply");
    let transform = scratch.join("transform.json");

    let ingest = cli()
        .args(["scan-info", "--json"])
        .arg(&surface)
        .arg("--result-json")
        .arg(&ingest_record)
        .output()
        .unwrap();
    assert_eq!(
        ingest.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&ingest.stderr)
    );
    assert_record(&ingest_record, "metrology.scan_ingest");
    let ingest_json: Value = serde_json::from_slice(&ingest.stdout).unwrap();
    assert_eq!(ingest_json["format"], "STL");
    assert_eq!(ingest_json["declared_count"], 25_680_288);
    assert!(ingest_json["loaded_count"].as_u64().unwrap() > 6);

    let register = cli()
        .args(["scan-register", "--scan"])
        .arg(&surface)
        .arg("--nominal")
        .arg(&cad)
        .args(["--json", "--max-match-mm", "3.0", "--result-json"])
        .arg(&register_record)
        .output()
        .unwrap();
    assert!(
        matches!(register.status.code(), Some(0 | 5)),
        "{}",
        String::from_utf8_lossy(&register.stderr)
    );
    let registered = read_result(&register_record);
    assert_eq!(registered["records"].as_array().unwrap().len(), 1);
    let registration_verdict = registered["records"][0]["verdict"].as_str().unwrap();
    assert!(matches!(registration_verdict, "PASS" | "INCONCLUSIVE"));
    assert_eq!(registered["records"][0]["id"], "metrology.icp");
    assert_eq!(registered["records"][0]["resolve"]["coarse_start"], true);
    assert!(
        registered["records"][0]["resolve"]["condition_number"].is_number()
            || registration_verdict == "INCONCLUSIVE"
    );
    if registered["records"][0]["resolve"]["converged"] == false {
        assert!(
            registered["records"][0]["resolve"]["diagnostic"]
                .as_str()
                .is_some_and(|diagnostic| !diagnostic.is_empty())
        );
    }
    let register_json: Value = serde_json::from_slice(&register.stdout).unwrap_or(Value::Null);
    if register_json["transform"].is_object() {
        fs::write(
            &transform,
            serde_json::to_vec(&register_json["transform"]).unwrap(),
        )
        .unwrap();
    } else {
        assert_eq!(
            registration_verdict, "INCONCLUSIVE",
            "failed registration must be recorded as inconclusive"
        );
        fs::write(
            &transform,
            r#"{"rotation":[[1,0,0],[0,1,0],[0,0,1]],"translation_mm":[0,0,0]}"#,
        )
        .unwrap();
    }

    let deviation = cli()
        .args(["scan-deviation", "--nominal"])
        .arg(&cad)
        .arg("--scan")
        .arg(&surface)
        .arg("--transform")
        .arg(&transform)
        .args([
            "--max-match-mm",
            "3.0",
            "--tolerance-band",
            "0.1",
            "--sampling-radius",
            "0.1",
            "--sample-points",
            "5000",
            "--out",
        ])
        .arg(&sidecar)
        .args(["--json", "--result-json"])
        .arg(&deviation_record)
        .output()
        .unwrap();
    assert!(
        matches!(deviation.status.code(), Some(0 | 3 | 5)),
        "{}",
        String::from_utf8_lossy(&deviation.stderr)
    );
    assert_record(&deviation_record, "metrology.deviation");
    assert!(sidecar.is_file());
    let deviation_result = read_result(&deviation_record);
    assert_eq!(
        deviation_result["records"][0]["resolve"]["sidecar"]["sha256"],
        hash_file(&sidecar)
    );
    let deviation_json: Value = serde_json::from_slice(&deviation.stdout).unwrap();
    assert!(deviation_json["p99_mm"].is_number());
    assert!(deviation_json["analyzed_points"].as_u64().unwrap() <= 5_000);

    let p99 = deviation_json["p99_mm"].as_f64().unwrap();
    let conformance = cli()
        .args(["conformance", "--value"])
        .arg(p99.to_string())
        .args([
            "--lower",
            "-0.1",
            "--upper",
            "0.1",
            "--u",
            "registration=0.02",
            "--json",
            "--result-json",
        ])
        .arg(&conformance_record)
        .output()
        .unwrap();
    assert!(
        matches!(conformance.status.code(), Some(0 | 3 | 5)),
        "{}",
        String::from_utf8_lossy(&conformance.stderr)
    );
    let conformance_result = read_result(&conformance_record);
    assert!(!conformance_result["records"].as_array().unwrap().is_empty());
    let pipeline_records = [
        read_result(&ingest_record),
        registered,
        conformance_result,
        deviation_result,
    ]
    .into_iter()
    .flat_map(|stage| stage["records"].as_array().unwrap().clone())
    .collect::<Vec<_>>();
    assert_eq!(pipeline_records.len(), 4);
    assert_eq!(
        pipeline_records.last().unwrap()["id"],
        "metrology.deviation"
    );
    let _ = fs::remove_dir_all(scratch);
}

fn skip_unavailable(reason: &str) -> Result<(), String> {
    skip_unavailable_with_policy(
        std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() == Ok("1"),
        reason,
    )
}

#[test]
fn missing_x4_data_is_an_error_when_tools_are_required() {
    let error = skip_unavailable_with_policy(true, "X4 mesh missing").unwrap_err();
    assert!(error.contains("SCAD_TEST_REQUIRE_TOOLS=1"));
    assert!(skip_unavailable_with_policy(false, "X4 mesh missing").is_ok());
}

fn skip_unavailable_with_policy(require_tools: bool, reason: &str) -> Result<(), String> {
    if require_tools {
        return Err(format!("SCAD_TEST_REQUIRE_TOOLS=1 but {reason}"));
    }
    eprintln!("SKIP NIST AMMT X4 end-to-end: {reason}");
    Ok(())
}

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
}

fn read_result(path: &std::path::Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn hash_file(path: &std::path::Path) -> String {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut input = fs::File::open(path).unwrap();
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = input.read(&mut buffer).unwrap();
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    format!("{:x}", hasher.finalize())
}

fn assert_record(path: &std::path::Path, id: &str) {
    let result = read_result(path);
    assert_eq!(result["records"].as_array().unwrap().len(), 1);
    assert_eq!(result["records"][0]["id"], id);
}
