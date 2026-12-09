use serde_json::Value;
use std::{fs, process::Command};

#[test]
fn compare_cli_emits_a_validation_record_and_keeps_usage_errors_at_four() {
    let dir = std::env::temp_dir().join(format!("scad-compare-cli-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let result = dir.join("result.json");
    let reference = dir.join("ref.csv");
    let spec = dir.join("compare.json");
    let output = dir.join("out.json");
    fs::write(&result, r#"{"records":[{"id":"stress","verdict":"PASS","evidence_class":"MEASURED","measured":{"value":10.0,"unit":"MPa"},"resolve":{"reduction":"ip_vm_max","frame":"global"},"derived_from":{"geometry":[{"path":"part.stl","sha256":"abcdef","repaired":false}]}}]}"#).unwrap();
    fs::write(&reference, "key,value,unit,u\nsolver_stress,10,MPa,0\n").unwrap();
    fs::write(&spec, r#"[{"record_id":"stress","reference_key":"solver_stress","unit":"MPa","tol_abs":1,"tol_rel":0,"mode":"code_to_code","u_num":0,"u_input":0,"k":2,"reduction":"ip_vm_max"}]"#).unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .args(["compare", "--result"])
            .arg(&result)
            .arg("--reference")
            .arg(&reference)
            .arg("--spec")
            .arg(&spec)
            .arg("--result-json")
            .arg(&output)
            .output()
            .unwrap()
    };
    let ok = run();
    assert_eq!(
        ok.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let document: Value = serde_json::from_slice(&fs::read(&output).unwrap()).unwrap();
    assert_eq!(document["records"][0]["id"], "compare:stress");
    assert_eq!(document["records"][0]["verdict"], "PASS");
    fs::write(
        &result,
        fs::read_to_string(&result).unwrap().replace("MPa", "kg"),
    )
    .unwrap();
    let bad = run();
    assert_eq!(bad.status.code(), Some(4));
    let _ = fs::remove_dir_all(dir);
}
