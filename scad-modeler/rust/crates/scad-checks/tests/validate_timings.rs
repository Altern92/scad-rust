use scad_checks::{receipt_sign, validate};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf, process::Command};

fn gate_has_valid_timing(gate: &Value) -> bool {
    ["wall_s", "render_s"].iter().all(|field| {
        gate.get(field)
            .and_then(Value::as_f64)
            .is_some_and(|seconds| seconds.is_finite() && seconds >= 0.0)
    })
}

#[test]
fn per_gate_timing_requires_wall_and_render_seconds() {
    assert!(gate_has_valid_timing(
        &serde_json::json!({"wall_s": 1.0, "render_s": 0.25})
    ));
    assert!(!gate_has_valid_timing(&serde_json::json!({"wall_s": 1.0})));
}

fn openscad_available() -> bool {
    let exe = PathBuf::from(std::env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into()));
    let output = Command::new(exe).arg("--version").output();
    let banner = output.is_ok_and(|output| {
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
        .contains("OpenSCAD")
    });
    if !banner && std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() == Ok("1") {
        assert!(
            banner,
            "SCAD_TEST_REQUIRE_TOOLS=1 but OpenSCAD version banner was not found"
        );
    }
    banner
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        if entry.file_name() == "build" {
            continue;
        }
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Every cache key under `build/.cache`: a render record's first line, a verdict record's `key`.
fn cache_keys(dir: &std::path::Path, out: &mut std::collections::BTreeMap<String, String>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            cache_keys(&path, out);
            continue;
        }
        // Render records are `.cache/<name>.stl`, verdict records `.cache/verdict/*.json`.
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if ext != "stl" && ext != "json" {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap_or_default();
        let key = serde_json::from_str::<Value>(&text).map_or_else(
            |_| text.lines().next().unwrap_or_default().to_owned(),
            |record| record["key"].as_str().unwrap_or_default().to_owned(),
        );
        out.insert(path.display().to_string(), key);
    }
}

fn normalized_receipt_digest(path: &std::path::Path) -> String {
    let bytes = fs::read(path).unwrap_or_default();
    let mut receipt: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    if let Some(object) = receipt.as_object_mut() {
        object.remove("hmac");
        object.remove("when");
    }
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&receipt).unwrap_or_default())
    )
}

#[test]
fn gear_reduction_timings_cover_announced_gates_and_do_not_change_receipts() {
    if !openscad_available() {
        eprintln!("SKIP validate timing integration: OpenSCAD version banner unavailable");
        return;
    }
    let example =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../examples/gear_reduction");
    let scratch =
        std::env::temp_dir().join(format!("scad-validate-timings-{}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch);
    // Validate a copy: behavior evidence is written under the project even with a build override.
    let project = scratch.join("project");
    copy_dir(&example, &project).unwrap_or_else(|error| panic!("copy example: {error}"));
    let build = project.join("build/override");
    let run = || {
        validate::run_with_options(&project, None, &[], Some(&build), false)
            .unwrap_or_else(|error| panic!("validate: {error}"))
    };

    let first = run();
    let first_json = first.json.unwrap_or_default();
    let timings = &first_json["timings"];
    assert!(
        timings.is_object(),
        "validate result must include timings: {first_json:#}"
    );
    let announced: Vec<_> = first
        .lines
        .iter()
        .filter_map(|line| line.strip_prefix("CHECK_RESULT "))
        .filter_map(|line| line.split_once('=').map(|(name, _)| name))
        .collect();
    let gates = timings["gates"].as_object().expect("timings.gates object");
    for gate in announced {
        let timing = gates
            .get(gate)
            .unwrap_or_else(|| panic!("announced gate {gate} has no timing"));
        assert!(
            gate_has_valid_timing(timing),
            "gate {gate} lacks valid wall_s/render_s timing: {timing}"
        );
    }
    let sum: f64 = gates
        .values()
        .map(|v| v["wall_s"].as_f64().unwrap_or_default())
        .sum();
    let total = timings["total_s"].as_f64().expect("numeric total_s");
    assert!(
        (sum - total).abs() <= total * 0.05 + 0.05,
        "gate sum {sum:.3}s differs from total {total:.3}s"
    );
    let first_records = first_json["records"].clone();
    let first_digest = normalized_receipt_digest(&build.join(".validation_state.json"));
    let first_timings = timings.clone();
    let mut first_keys = std::collections::BTreeMap::new();
    cache_keys(&build.join(".cache"), &mut first_keys);
    assert!(
        first_keys.keys().any(|path| path.contains("verdict"))
            && first_keys.values().all(|key| !key.is_empty()),
        "render and verdict cache keys expected: {first_keys:#?}"
    );

    let second = run();
    let second_json = second.json.unwrap_or_default();
    let second_digest = normalized_receipt_digest(&build.join(".validation_state.json"));
    assert_eq!(
        first_records, second_json["records"],
        "identical inputs must produce identical records"
    );
    assert_eq!(
        first_digest, second_digest,
        "timings must not change the normalized signed receipt digest"
    );
    // AC-R8.3: timing never enters a cache key; a timing-dependent key would be rewritten here.
    // Known exception (AC-R8.3 stays partial): the params.scad preflight renders a wrapper from a
    // fresh scratch directory, so `.analytic_check.stl`'s key changes on every run.
    let mut second_keys = std::collections::BTreeMap::new();
    cache_keys(&build.join(".cache"), &mut second_keys);
    let preflight = |keys: &mut std::collections::BTreeMap<String, String>| {
        keys.retain(|path, _| !path.ends_with(".analytic_check.stl"));
    };
    preflight(&mut first_keys);
    preflight(&mut second_keys);
    assert!(first_keys.len() > 1, "{first_keys:#?}");
    assert_eq!(
        first_keys, second_keys,
        "cache keys must not depend on timing"
    );
    assert_ne!(
        first_timings, second_json["timings"],
        "the two runs should report distinct elapsed timings"
    );
    let receipt: Value =
        serde_json::from_slice(&fs::read(build.join(".validation_state.json")).unwrap_or_default())
            .unwrap_or_default();
    assert!(
        receipt.get("timings").is_none(),
        "signed receipt must exclude timings"
    );
    assert!(
        receipt_sign::verify(&receipt),
        "signed receipt remains valid"
    );
    let _ = fs::remove_dir_all(scratch);
}
