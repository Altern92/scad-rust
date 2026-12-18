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

#[test]
fn closed_stdout_keeps_the_commands_own_exit_code() {
    // The reader is gone before the first write, as with `scad-check ... | head` after head exits.
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["list", "--exit-map"])
        .stdout(writer)
        .stderr(std::process::Stdio::piped())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "stderr: {stderr}");
    assert!(!stderr.contains("CRASH"), "stderr: {stderr}");
}

#[test]
fn closed_stderr_keeps_the_usage_exit_code() {
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["check-dimensions", "--no-such-flag"])
        .stderr(writer)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(4));
}
