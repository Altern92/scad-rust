#![allow(clippy::unwrap_used)]
use std::{fs, process::Command};
fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(args)
        .output()
        .unwrap()
}
const FIX: &str = "../scad-checks/tests/fixtures/gcode/";
#[test]
fn exit_contract_fixtures_and_profile_override() {
    let pass = run(&[
        "check-gcode",
        "--gcode",
        &format!("{}pass_bambu.gcode", FIX),
    ]);
    assert_eq!(
        pass.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&pass.stderr)
    );
    let missing = run(&["check-gcode", "--gcode", &format!("{}no_types.gcode", FIX)]);
    assert_eq!(missing.status.code(), Some(2));
    let bad_layer = run(&[
        "check-gcode",
        "--gcode",
        &format!("{}bad_first_prusa.gcode", FIX),
    ]);
    assert_eq!(bad_layer.status.code(), Some(3));
    let bridge = run(&[
        "check-gcode",
        "--gcode",
        &format!("{}long_bridge_orca.gcode", FIX),
    ]);
    assert_eq!(bridge.status.code(), Some(3));
    let stdout = String::from_utf8_lossy(&bridge.stdout);
    assert!(stdout.contains("layer 1") && stdout.contains("8.000 mm"));
    let split_path = std::env::temp_dir().join(format!("gcode-split-{}.gcode", std::process::id()));
    fs::write(&split_path, ";LAYER_CHANGE\n;Z:0.2\n;TYPE:Bridge\nM83\nG1 X4 Y0 E0.3\n;TYPE:External perimeter\nG1 X4 Y1 E0.1\n;TYPE:Bridge\nG1 X8 Y1 E0.3\n").unwrap();
    let split = run(&["check-gcode", "--gcode", split_path.to_str().unwrap()]);
    assert_eq!(
        split.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&split.stdout)
    );
    let root = std::env::temp_dir().join(format!("gcode-profile-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let p = include_str!("../../../../profiles/manufacturing.toml")
        .replace("bridge_max_mm = 5.0", "bridge_max_mm = 10.0");
    let profile = root.join("profile.toml");
    fs::write(&profile, p).unwrap();
    let override_output = run(&[
        "check-gcode",
        "--gcode",
        &format!("{}long_bridge_orca.gcode", FIX),
        "--profile",
        "fdm_generic",
        "--profile-file",
        profile.to_str().unwrap(),
    ]);
    assert_eq!(
        override_output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&override_output.stderr)
    );
    let forbid_support = root.join("no-support.toml");
    let restricted = include_str!("../../../../profiles/manufacturing.toml").replace(
        "bridge_max_mm = 5.0",
        "bridge_max_mm = 5.0\nsupport_allowed = false",
    );
    fs::write(&forbid_support, restricted).unwrap();
    let support_output = run(&[
        "check-gcode",
        "--gcode",
        &format!("{}pass_bambu.gcode", FIX),
        "--profile",
        "fdm_generic",
        "--profile-file",
        forbid_support.to_str().unwrap(),
    ]);
    assert_eq!(support_output.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&support_output.stdout).contains("support is forbidden"));
    let result_file = root.join("result.json");
    let result = run(&[
        "check-gcode",
        "--gcode",
        &format!("{}pass_bambu.gcode", FIX),
        "--result-json",
        result_file.to_str().unwrap(),
    ]);
    assert_eq!(result.status.code(), Some(0));
    let envelope: serde_json::Value =
        serde_json::from_slice(&fs::read(result_file).unwrap()).unwrap();
    assert!(!envelope["records"].as_array().unwrap().is_empty());
    let usage = run(&["check-gcode"]);
    assert_eq!(usage.status.code(), Some(4));
    let _ = fs::remove_dir_all(root);
    let _ = fs::remove_file(split_path);
}
