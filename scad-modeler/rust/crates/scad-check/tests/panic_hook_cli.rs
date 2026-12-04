use std::process::Command;

#[test]
fn panic_exits_one_with_crash_location() {
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .arg("list")
        .env("SCAD_TEST_PANIC", "1")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "stderr: {stderr}");
    assert!(
        stderr
            .lines()
            .any(|line| line.starts_with("CRASH: ") && line.contains("main.rs:")),
        "stderr: {stderr}"
    );
}

#[test]
fn panic_trigger_needs_exact_value() {
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["list", "--exit-map"])
        .env("SCAD_TEST_PANIC", "0")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
}
