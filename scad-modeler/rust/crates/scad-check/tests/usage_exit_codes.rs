#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Command;

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(args)
        .output()
        .expect("run scad-check")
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
        assert_eq!(doc["schema_version"], "0.2");
        assert_eq!(doc["command"], args[0]);
        assert_eq!(doc["exit_code"], plain.status.code().unwrap());
        assert!(doc["records"].is_array());
        std::fs::remove_file(&out).unwrap();
    }
    // check-fits with no positioned STLs is not checked: INCONCLUSIVE, exit 0.
    run(&["--result-json", out_s, "check-fits", "--project-dir", dir_s]);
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
