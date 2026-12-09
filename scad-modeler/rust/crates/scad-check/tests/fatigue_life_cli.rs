#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Command;

fn run(dir: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["check-metal-strength", "--project-dir", dir])
        .output()
        .expect("run scad-check")
}

fn write_case(dir: &std::path::Path, body: &str) {
    std::fs::write(
        dir.join("metal_loads.json"),
        format!("{{\"cases\":[{body}]}}"),
    )
    .expect("write metal_loads.json");
}

#[test]
fn fatigue_life_cli_pass_fail_and_usage_exit_codes() {
    let dir = std::env::temp_dir().join(format!("scad-fatigue-life-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pass = r#"{"name":"duty","type":"fatigue_life","material":"steel","Se_mpa":250,"Sut_mpa":600,"Sy_mpa":500,"f":0.9,"kt":1,"blocks":[{"sigma_a_mpa":300,"sigma_m_mpa":0,"cycles":1000},{"sigma_a_mpa":200,"sigma_m_mpa":150,"cycles":5000}],"required_repetitions":50,"life_factor":1}"#;
    write_case(&dir, pass);
    let out = run(dir.to_str().unwrap());
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).contains("life_repetitions"));
    write_case(
        &dir,
        &pass.replace("\"required_repetitions\":50", "\"required_repetitions\":80"),
    );
    assert_eq!(run(dir.to_str().unwrap()).status.code(), Some(3));
    let high_sut_without_f = pass
        .replace("\"Sut_mpa\":600", "\"Sut_mpa\":900")
        .replace(",\"f\":0.9", "");
    write_case(&dir, &high_sut_without_f);
    let usage = run(dir.to_str().unwrap());
    assert_eq!(usage.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&usage.stderr).contains("f"));
    let axial_without_f = pass.replace("\"f\":0.9,", "").replace(
        "\"material\":\"steel\",",
        "\"material\":\"steel\",\"loading\":\"axial\",",
    );
    write_case(&dir, &axial_without_f);
    let axial_usage = run(dir.to_str().unwrap());
    assert_eq!(axial_usage.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&axial_usage.stderr).contains("explicitly for axial"));
    let torsion = pass.replace(
        "\"material\":\"steel\",",
        "\"material\":\"steel\",\"loading\":\"torsion\",",
    );
    write_case(&dir, &torsion);
    let torsion_usage = run(dir.to_str().unwrap());
    assert_eq!(torsion_usage.status.code(), Some(4));
    assert!(
        String::from_utf8_lossy(&torsion_usage.stderr)
            .contains("von Mises equivalent stresses with loading bending")
    );
    let _ = std::fs::remove_dir_all(dir);
}
