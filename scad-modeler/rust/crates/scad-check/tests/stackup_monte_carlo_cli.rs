#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{fs, path::PathBuf, process::Command};

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "scad-mc-cli-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run(dir: &Scratch, gap: f64, min: f64) -> (i32, String) {
    fs::write(dir.0.join("stackup.json"), format!(r#"{{"chains":[{{"name":"mc","method":"monte_carlo","seed":7,"samples":10000,"max_scrap_rate":0.01,"min_gap_mm":{min},"links":[{{"name":"housing","nominal_mm":20.3,"sign":1,"tol_mm":0.1,"dist":{{"dist":"normal","mean_offset_mm":0,"sd_mm":0.001,"source":"test"}}}},{{"name":"spacer","nominal_mm":{},"sign":-1,"tol_mm":0.2,"dist":{{"dist":"normal","mean_offset_mm":0,"sd_mm":0.001,"source":"test"}}}}]}}]}}"#, 20.3-gap)).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["check-stackup", "--project-dir"])
        .arg(&dir.0)
        .env("SCAD_RECEIPT_KEY", dir.0.join("throwaway-receipt.key"))
        .env("SCAD_MODELER_LOG_DIR", dir.0.join("log"))
        .output()
        .unwrap();
    (
        output.status.code().unwrap_or(-1),
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
    )
}

#[test]
fn monte_carlo_worst_case_exit_is_inconclusive_unless_the_worst_case_holds() {
    let dir = Scratch::new();
    let (code, text) = run(&dir, 0.3, 0.05);
    assert_eq!(code, 5, "{text}");
    assert!(
        text.contains(
            "worst case 0.000 .. 0.600 leaves [0.05, inf]: most assemblies fit, not every one"
        ),
        "{text}"
    );

    let (code, text) = run(&dir, 1.0, 0.05);
    assert_eq!(code, 0, "{text}");
}
