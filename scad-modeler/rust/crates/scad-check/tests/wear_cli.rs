#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Command;

fn run(project: &std::path::Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["check-wear", "--project-dir"])
        .arg(project)
        .output()
        .expect("run scad-check")
}

#[test]
fn check_wear_cli_maps_fail_inconclusive_and_pass() {
    let dir = std::env::temp_dir().join(format!("scad-wear-cli-{}", scad_core::unique_suffix()));
    std::fs::create_dir_all(&dir).unwrap();
    let prefix = r#"{"items":[{"id":"bearing","material":"igus_iglidur_g_v0_steel_dry_20c","counterface":"steel shaft","lubrication":"dry","motion":"rotating","process":"moulded","projected_area_mm2":100,"speed_m_s":0.5,"ambient_C":20,"life_h":100,"max_wear_mm":0.1,"load_N":"#;
    let fail = format!("{prefix}120}}]}}");
    std::fs::write(dir.join("wear.json"), &fail).unwrap();
    let out = run(&dir);
    assert_eq!(out.status.code(), Some(3));
    assert!(
        String::from_utf8_lossy(&out.stdout)
            .contains("https://www.igus.eu/info/plain-bearings-iglidur-gv0-material-data")
    );

    let inconclusive = r#"{"items":[{"id":"bearing","material":"rtp_800_pom_1018_steel_pv70","counterface":"1018 C steel","lubrication":"dry","motion":"rotating","process":"moulded","projected_area_mm2":100,"speed_m_s":0.5,"ambient_C":20,"life_h":1,"max_wear_mm":0.1,"load_N":80}]}"#;
    std::fs::write(dir.join("wear.json"), inconclusive).unwrap();
    assert_eq!(run(&dir).status.code(), Some(5));

    let pass = r#"{"items":[{"id":"bearing","material":"igus_iglidur_g_v0_steel_dry_20c","counterface":"steel shaft","lubrication":"dry","motion":"rotating","process":"moulded","projected_area_mm2":100,"speed_m_s":0.5,"ambient_C":20,"load_N":50}]}"#;
    std::fs::write(dir.join("wear.json"), pass).unwrap();
    assert_eq!(run(&dir).status.code(), Some(0));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn malformed_item_reports_index_and_does_not_hide_fail_line() {
    let dir = std::env::temp_dir().join(format!(
        "scad-wear-mixed-cli-{}",
        scad_core::unique_suffix()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let input = r#"{"items":[{"id":"bad-pv","material":"igus_iglidur_g_v0_steel_dry_20c","counterface":"steel shaft","lubrication":"dry","motion":"rotating","process":"moulded","projected_area_mm2":100,"speed_m_s":1,"ambient_C":20,"load_N":60},{"id":"bad-item","material":"igus_iglidur_g_v0_steel_dry_20c","counterface":"steel shaft","lubrication":"dry","motion":"diagonal","process":"moulded","projected_area_mm2":100,"speed_m_s":1,"ambient_C":20,"load_N":1}]}"#;
    std::fs::write(dir.join("wear.json"), input).unwrap();
    let out = run(&dir);
    let _ = std::fs::remove_dir_all(dir);
    assert_eq!(out.status.code(), Some(3));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stdout.contains("FAIL wear bad-pv"), "{stdout}");
    assert!(
        stderr.contains("item 1") && stderr.contains("motion"),
        "{stderr}"
    );
}
