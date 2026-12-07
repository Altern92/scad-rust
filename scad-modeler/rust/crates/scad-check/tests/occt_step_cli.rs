#![cfg(feature = "occt")]

use opencascade::primitives::Shape;
use std::{fs, process::Command};

// OpenCASCADE is not thread-safe: tests that build shapes in this process take this lock
// (two at once crashed the test binary with SIGSEGV on macOS CI).
static OCCT: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
}

#[test]
fn nist_ap242_gvp_are_checked_against_occt_mesh() -> Result<(), Box<dyn std::error::Error>> {
    let _occt = OCCT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = std::env::temp_dir().join(format!("scad-step-nist-gvp-{}", std::process::id()));
    fs::create_dir_all(&temp)?;
    let source = include_str!("fixtures/pmi/nist_ctc_01_asme1_ap242-e1.stp");
    let step = temp.join("nist.step");
    fs::write(&step, source)?;
    let output = cli()
        .args(["import-step", "--step"])
        .arg(&step)
        .arg("--output")
        .arg(temp.join("nist.stl"))
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stdout}\n{stderr}");
    for metric in ["volume", "area", "centroid"] {
        let line = stdout
            .lines()
            .find(|line| line.contains(&format!("gvp {metric}")))
            .unwrap_or_else(|| panic!("missing gvp {metric} line:\n{stdout}"));
        assert!(line.contains("PASS") || line.contains("FAIL"), "{line}");
        assert!(
            line.contains("declared") && line.contains("computed"),
            "{line}"
        );
        eprintln!("NIST {line}");
    }

    let _ = fs::remove_dir_all(temp);
    Ok(())
}

#[test]
fn nist_ap242_gvp_volume_five_percent_high_fails() -> Result<(), Box<dyn std::error::Error>> {
    let _occt = OCCT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp =
        std::env::temp_dir().join(format!("scad-step-nist-gvp-wrong-{}", std::process::id()));
    fs::create_dir_all(&temp)?;
    let source = include_str!("fixtures/pmi/nist_ctc_01_asme1_ap242-e1.stp");
    let wrong = temp.join("nist-wrong.step");
    fs::write(
        &wrong,
        source.replace(
            "VOLUME_MEASURE(14644822.6361138)",
            "VOLUME_MEASURE(15377063.76791949)",
        ),
    )?;
    let rejected = cli()
        .args(["import-step", "--step"])
        .arg(&wrong)
        .arg("--output")
        .arg(temp.join("nist-wrong.stl"))
        .output()?;
    let rejected_output = format!(
        "{}\n{}",
        String::from_utf8_lossy(&rejected.stdout),
        String::from_utf8_lossy(&rejected.stderr)
    );
    assert_eq!(rejected.status.code(), Some(3), "{rejected_output}");
    assert!(
        rejected_output.contains("FAIL gvp volume"),
        "{rejected_output}"
    );
    let _ = fs::remove_dir_all(temp);
    Ok(())
}

#[test]
fn hidden_occt_command_is_not_in_help() -> Result<(), Box<dyn std::error::Error>> {
    let output = cli().arg("--help").output()?;
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(!help.contains("__occt-tessellate"));
    Ok(())
}

#[test]
fn occt_timeout_is_inconclusive_and_reaps_child() -> Result<(), Box<dyn std::error::Error>> {
    let _occt = OCCT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = std::env::temp_dir().join(format!("scad-check-occt-timeout-{}", std::process::id()));
    fs::create_dir_all(&temp)?;
    let step = temp.join("sphere.step");
    Shape::sphere(10.0).build().write_step(&step)?;
    let output = cli()
        .env("SCAD_OCCT_TIMEOUT_S", "0")
        .args(["import-step", "--step"])
        .arg(&step)
        .arg("--output")
        .arg(temp.join("sphere.stl"))
        .output()?;
    assert_eq!(output.status.code(), Some(5));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("INCONCLUSIVE")
            && stderr.contains("sphere.step")
            && stderr.contains("0 seconds"),
        "{stderr}"
    );
    let _ = fs::remove_dir_all(temp);
    Ok(())
}

#[test]
fn occt_step_commands_handle_foreign_shapes_and_failures() -> Result<(), Box<dyn std::error::Error>>
{
    let _occt = OCCT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = std::env::temp_dir().join(format!("scad-check-occt-cli-{}", std::process::id()));
    fs::create_dir_all(&temp)?;

    let sphere_step = temp.join("sphere.step");
    let sphere_stl = temp.join("sphere.stl");
    Shape::sphere(10.0).build().write_step(&sphere_step)?;
    assert_eq!(
        cli()
            .args(["import-step", "--step"])
            .arg(&sphere_step)
            .arg("--output")
            .arg(&sphere_stl)
            .status()?
            .code(),
        Some(0)
    );
    assert_eq!(
        cli()
            .args(["check-step", "--step"])
            .arg(&sphere_step)
            .arg("--stl")
            .arg(&sphere_stl)
            .status()?
            .code(),
        Some(0)
    );

    let cone_step = temp.join("cone.step");
    let cone_stl = temp.join("cone.stl");
    Shape::cone()
        .bottom_radius(10.0)
        .top_radius(0.0)
        .height(20.0)
        .build()
        .write_step(&cone_step)?;
    assert_eq!(
        cli()
            .args(["import-step", "--step"])
            .arg(&cone_step)
            .arg("--output")
            .arg(&cone_stl)
            .status()?
            .code(),
        Some(0)
    );
    assert_eq!(
        cli()
            .args(["check-step", "--step"])
            .arg(&cone_step)
            .arg("--stl")
            .arg(&cone_stl)
            .status()?
            .code(),
        Some(0)
    );

    let mismatched_stl = temp.join("different.stl");
    Shape::sphere(2.0).build().write_stl(&mismatched_stl)?;
    assert_eq!(
        cli()
            .args(["check-step", "--step"])
            .arg(&sphere_step)
            .arg("--stl")
            .arg(&mismatched_stl)
            .status()?
            .code(),
        Some(3)
    );

    let garbage = temp.join("garbage.step");
    fs::write(&garbage, "not a STEP document")?;
    assert_eq!(
        cli()
            .args(["import-step", "--step"])
            .arg(&garbage)
            .arg("--output")
            .arg(temp.join("garbage.stl"))
            .status()?
            .code(),
        Some(3)
    );
    assert_eq!(
        cli()
            .args(["check-step", "--step"])
            .arg(&garbage)
            .arg("--stl")
            .arg(&sphere_stl)
            .status()?
            .code(),
        Some(3)
    );

    let _ = fs::remove_dir_all(temp);
    Ok(())
}

#[test]
fn occt_check_step_rejects_a_sphere_with_wrong_analytic_volume()
-> Result<(), Box<dyn std::error::Error>> {
    let _occt = OCCT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = std::env::temp_dir().join(format!(
        "scad-check-occt-sphere-volume-{}",
        std::process::id()
    ));
    fs::create_dir_all(&temp)?;
    let sphere_step = temp.join("sphere.step");
    let wrong_sphere_stl = temp.join("wrong-sphere.stl");
    Shape::sphere(10.0).build().write_step(&sphere_step)?;
    Shape::sphere(2.0).build().write_stl(&wrong_sphere_stl)?;
    let checked = cli()
        .args(["check-step", "--step"])
        .arg(&sphere_step)
        .arg("--stl")
        .arg(&wrong_sphere_stl)
        .output()?;
    assert_eq!(
        checked.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    let _ = fs::remove_dir_all(temp);
    Ok(())
}
